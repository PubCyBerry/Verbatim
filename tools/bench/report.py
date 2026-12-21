"""run.sh의 결과를 모델과 실행 장치 조합별로 요약한다. usage: report.py <benchdir> [<benchdir> ...] <out.json>

같은 조합이 여러 폴더에 있으면 속도와 전력은 측정별 값의 평균을, 음성별 시간은 전사를 모두 모은 중앙값을 쓴다.

전력은 앱이 읽은 배터리 전류(약 0.3초마다 갱신)에 스크립트가 읽은 전압(3초 간격)을 곱해 시간에 대해 적분한다.
쉬는 구간의 전력은 앞부분의 여파를 빼려고 마지막 IDLE_TAIL초만 쓴다."""
import json, os, re, sys

MODELS = [
    ("nano-q8_0", "Cohere Transcribe 2 Nano Q8_0"),
    ("2b-q8_0", "Cohere Transcribe 2 Q8_0"),
    ("2b-q4_k_m", "Cohere Transcribe 2 Q4_K_M"),
    ("whisper-large-v3-turbo-q8_0", "Whisper large-v3-turbo Q8_0"),
    ("qwen3-asr-0.6b-q8_0", "Qwen3-ASR 0.6B Q8_0"),
    ("qwen3-asr-1.7b-q8_0", "Qwen3-ASR 1.7B Q8_0"),
]
DEVICES = [("cpu", "CPU"), ("npu", "NPU"), ("vulkan", "GPU (Vulkan)"), ("gpu-GPUOpenCL", "GPU (OpenCL)")]
REFERENCES = [
    "에어로스미스는 투어 콘서트에 남아 있는 공연들을 취소했다",
    "미국 지질조사국 천문지질학팀 및 아리조나주 플래그스태프의 노던 아리조나 대학 소속인 글렌 쿠싱은 이러한 열적 거동은 일정한 온도를 "
    "유지하는 지구의 큰 동굴만큼 안정적이지는 않지만 지표면의 깊은 구멍에 일치한다고 말했습니다",
]
IDLE_TAIL = 10.0


def letters(s):
    return "".join(c for c in s if c.isalnum())


def similarity(a, b):
    x, y = letters(a), letters(b)
    if not max(len(x), len(y)):
        return 1.0
    prev = list(range(len(y) + 1))
    for i in range(1, len(x) + 1):
        cur = [i] + [0] * len(y)
        for j in range(1, len(y) + 1):
            cur[j] = min(prev[j - 1] + (x[i - 1] != y[j - 1]), prev[j] + 1, cur[j - 1] + 1)
        prev = cur
    return 1 - prev[-1] / max(len(x), len(y))


def field(line, key, cast=float):
    m = re.search(r"\b" + key + r"=(-?[\d.]+|\S+)", line)
    return cast(m.group(1).rstrip("sMB")) if m else None


def step_mean(points, t0, t1):
    """값이 다음 점까지 유지된다고 보고 [t0, t1] 구간의 시간 평균을 구한다. points는 (t, value)의 정렬된 목록."""
    if not points or t1 <= t0:
        return None
    total = 0.0
    for i, (t, v) in enumerate(points):
        a = max(t, t0)
        b = min(points[i + 1][0] if i + 1 < len(points) else t1, t1)
        if i == 0 and t > t0:
            a = t0
        if b > a:
            total += v * (b - a)
    return total / (t1 - t0)


def interp(points, t):
    if not points:
        return None
    if t <= points[0][0]:
        return points[0][1]
    for (ta, va), (tb, vb) in zip(points, points[1:]):
        if t <= tb:
            return va + (vb - va) * (t - ta) / (tb - ta) if tb > ta else vb
    return points[-1][1]


def load(d, tag):
    path = os.path.join(d, tag + ".txt")
    if not os.path.isfile(path) or not os.path.getsize(path):
        return None
    text = open(path, encoding="utf-8", errors="replace").read()
    begin = re.search(r"BENCH_BEGIN .*", text)
    end = re.search(r"BENCH_END .*", text)
    if not begin or not end:
        return None
    b, e = begin.group(0), end.group(0)
    runs = []
    for m in re.finditer(r"BENCH_RUN round=(\d+) clip=(\d+) status=(\d+) audio=([\d.]+)s wall=([\d.]+)s mel=(\d+) enc=(\d+) dec=(\d+) text=(.*)", text):
        runs.append(dict(round=int(m[1]), clip=int(m[2]), status=int(m[3]), audio=float(m[4]), wall=float(m[5]),
                         enc=int(m[7]), dec=int(m[8]), text=m[9].strip()))
    cur = []   # (초, A)
    for m in re.finditer(r"BENCH_SAMPLES (.*)", text):
        for s in m[1].split(";"):
            t, ua, mv, cc = s.split(",")
            cur.append((int(t) / 1000.0, abs(int(ua)) / 1e6, int(mv) / 1000.0, int(cc)))
    boot, idle_s, work_s = field(e, "bootMs"), field(e, "idleMs") / 1000.0, field(e, "workMs") / 1000.0
    volts = []   # (초, V): 스크립트가 읽은 값
    pwr = os.path.join(d, tag + ".pwr")
    if os.path.isfile(pwr):
        for line in open(pwr):
            p = line.split()
            if len(p) >= 4 and p[0] == "PWR":
                volts.append((float(p[1]) - boot / 1000.0, int(p[3]) / 1000.0))
    ext = bool(volts) and any(0 <= t <= idle_s + work_s for t, _ in volts)
    power = [(t, a * (interp(volts, t) if ext else v)) for t, a, v, _ in cur]
    amps = [(t, a) for t, a, _, _ in cur]
    t_work0, t_work1 = idle_s, idle_s + work_s
    idle_w = step_mean(power, max(0.0, t_work0 - IDLE_TAIL), t_work0) if idle_s >= 3 else None
    work_w = step_mean(power, t_work0, t_work1)
    audio = sum(r["audio"] for r in runs)
    wall = sum(r["wall"] for r in runs)
    out = dict(backend=field(b, "backend", str), loadMs=field(b, "loadMs", int), plugged=field(b, "plugged", str) == "true" or field(e, "plugged", str) == "true",
               thermal=[field(b, "thermal", int), field(e, "thermal", int)], rounds=field(e, "rounds", int), runs=len(runs),
               audio=round(audio, 2), wall=round(wall, 3), rtf=round(wall / audio, 4) if audio else None,
               idleSec=idle_s, workSec=round(work_s, 2), idleW=idle_w, workW=work_w, workA=step_mean(amps, t_work0, t_work1),
               voltage="script" if ext else "app", samples=len(cur), peakRss=field(e, "peakRss", int))
    out.update(clips(runs))
    return out, runs


def clips(runs):
    """음성별로 전사 시간이 중앙값인 전사의 시간과, 가장 낮은 유사도."""
    out = {}
    for k in (0, 1):
        ks = [r for r in runs if r["clip"] == k]
        if ks:
            ks_sorted = sorted(ks, key=lambda r: r["wall"])
            med = ks_sorted[len(ks_sorted) // 2]
            out[f"clip{k}"] = dict(audio=med["audio"], wall=med["wall"], enc=med["enc"], dec=med["dec"], n=len(ks),
                                   sim=round(min(similarity(r["text"], REFERENCES[k]) for r in ks), 3), text=ks[0]["text"])
    return out


def temps(index_path):
    out = {}
    if not os.path.isfile(index_path):
        return out
    for line in open(index_path, encoding="utf-8"):
        m = re.match(r"(\S+)__(\S+) (start|end) (.*)", line.strip())
        if not m:
            continue
        rest = m.group(4)
        vals = dict(kv.split("=", 1) for kv in rest.split() if "=" in kv and not kv.startswith("result"))
        rec = {"skin": float(vals.get("SKIN", "nan")), "bat": float(vals.get("BAT", "nan")), "status": int(vals.get("status", -1)),
               "level": int(vals.get("level", -1)), "waited": int(vals.get("waited", "0s").rstrip("s"))}
        r = re.search(r"result=(.*?) status=", rest)
        if r:
            rec["result"] = r.group(1)
        out.setdefault((m.group(1), m.group(2)), {})[m.group(3)] = rec
    return out


def measure(d, T, mid, did, dname):
    """폴더 하나에 있는 조합의 측정값과 전사 목록. 재지 않은 조합이면 None."""
    t = T.get((mid, did))
    if t is None:
        return None
    c = dict(device=did, name=dname, temps=t, result=t.get("end", {}).get("result", "running"))
    data = load(d, f"{mid}__{did}")
    log_path = os.path.join(d, f"{mid}__{did}.log")
    if not data and os.path.isfile(log_path):
        # 측정 스크립트가 실패 기록을 놓쳐 시간 초과로 적은 경우 로그에서 실패 이유를 찾는다.
        fail = [l for l in open(log_path, encoding="utf-8", errors="replace") if "AUTOTEST_FAIL" in l]
        if fail:
            c["result"] = "fail " + fail[-1][fail[-1].index("AUTOTEST_FAIL"):].strip()
    if not data:
        return c, []
    c.update(data[0])
    if c.get("idleW") is not None and c.get("workW") is not None and c["audio"]:
        c["netW"] = c["workW"] - c["idleW"]
        c["jPerAudioMin"] = c["workW"] * c["workSec"] / c["audio"] * 60      # 화면 등 기본 소비 포함
        c["netJPerAudioMin"] = c["netW"] * c["workSec"] / c["audio"] * 60    # 쉴 때의 전력을 뺀 값
    return c, data[1]


def average(found):
    """같은 조합을 여러 번 잰 값을 하나로 합친다. 실패한 측정은 성공한 측정이 있으면 뺀다."""
    found = [f for f in found if "rtf" in f[0]] or found[:1]
    cs = [c for c, _ in found]
    out = dict(cs[0])
    if "rtf" in out:
        for k in ("rtf", "idleW", "workW", "netW", "jPerAudioMin", "netJPerAudioMin"):
            values = [c.get(k) for c in cs]
            out[k] = None if None in values else sum(values) / len(values)
        out.update(clips([r for _, runs in found for r in runs]))
        out.update(times=len(cs), rounds=sum(c["rounds"] for c in cs), runs=sum(c["runs"] for c in cs),
                   plugged=any(c["plugged"] for c in cs), peakRss=max(c["peakRss"] for c in cs),
                   skinStart=[c["temps"]["start"]["skin"] for c in cs], skinEnd=[c["temps"]["end"]["skin"] for c in cs])
    return out


def main():
    dirs, out_path = sys.argv[1:-1], sys.argv[-1]
    T = {d: temps(os.path.join(d, "index.txt")) for d in dirs}
    result = []
    for mid, mname in MODELS:
        combos = []
        for did, dname in DEVICES:
            found = [m for m in (measure(d, T[d], mid, did, dname) for d in dirs) if m]
            if found:
                combos.append(average(found))
        if combos:
            result.append(dict(id=mid, name=mname, combos=combos))
    json.dump(result, open(out_path, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
    sys.stdout.reconfigure(encoding="utf-8")
    f = lambda v, fmt: format(v, fmt) if v is not None else "-"
    for m in result:
        print(f"\n## {m['name']}")
        print("device        backend load  rnd  rtf    5.4s wall(enc/dec)   21.5s wall(enc/dec)   idleW workW  netW  J/min net   sim       rss  skin      st  V")
        for c in m["combos"]:
            if "rtf" not in c:
                print(f"{c['name']:13s} {c['result'][:110]}")
                continue
            cell = lambda k: (f"{c[k]['wall']:6.2f} ({c[k]['enc']:5d}/{c[k]['dec']:5d})" if k in c else " " * 20)
            sims = "/".join(f"{c[k]['sim']:.2f}" for k in ("clip0", "clip1") if k in c)
            t = c["temps"]
            tt = f"{t['start']['skin']:.1f}>{t['end']['skin']:.1f} {t['start']['status']}>{t['end']['status']}" if "end" in t else ""
            print(f"{c['name']:13s} {c['backend']:7s} {c['loadMs']:5d} {c['rounds']:3d} {c['rtf']:6.3f} {cell('clip0')} {cell('clip1')} "
                  f"{f(c.get('idleW'), '5.2f')} {f(c.get('workW'), '5.2f')} {f(c.get('netW'), '5.2f')} {f(c.get('jPerAudioMin'), '5.1f')} {f(c.get('netJPerAudioMin'), '5.1f')} "
                  f"{sims:9s} {c['peakRss']:5d} {tt} {c['voltage']}{' PLUGGED' if c['plugged'] else ''}")


main()
