"""report.py의 summary.json과 모델 카드의 글자 오류율로 속도, 전사 정확도, 전성비의 Pareto frontier를 찾고 그림을 그린다.
usage: pareto.py <summary.json> <outdir>   (ALLOW_PLUGGED=1이면 충전 중에 잰 값도 쓴다: 그림 배치 확인용)"""
import json, os, sys

import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib import font_manager
from matplotlib.patches import FancyBboxPatch, Rectangle
from matplotlib.transforms import IdentityTransform

INK, INK2, BASE, GRID = "#191919", "#666666", "#c2c2c2", "#e7e7e7"
ACCENT, MUTED = "#257de0", "#bdbdbd"
DEVICES = [("cpu", "CPU"), ("npu", "NPU"), ("vulkan", "GPU (Vulkan)"), ("gpu-GPUOpenCL", "GPU (OpenCL)")]
SHORT_DEVICE = {"cpu": "CPU", "npu": "NPU", "vulkan": "Vulkan", "gpu-GPUOpenCL": "OpenCL"}
SHORT_MODEL = {"nano-q8_0": "Nano", "2b-q8_0": "Cohere Transcribe 2 Q8_0", "2b-q4_k_m": "Cohere Transcribe 2 Q4_K_M",
               "whisper-large-v3-turbo-q8_0": "Whisper", "qwen3-asr-0.6b-q8_0": "Qwen3-ASR 0.6B", "qwen3-asr-1.7b-q8_0": "Qwen3-ASR 1.7B"}
# FLEURS 한국어 글자 오류율(%). Cohere Transcribe 2 모델 카드의 언어별 표에서 옮겼다.
# Whisper large-v3-turbo는 표에 없어 whisper-large-v3의 값을 쓴다.
CER = {"nano-q8_0": 2.67, "2b-q8_0": 2.28, "2b-q4_k_m": 2.28, "whisper-large-v3-turbo-q8_0": 2.69,
       "qwen3-asr-0.6b-q8_0": 3.28, "qwen3-asr-1.7b-q8_0": 2.67}
# transcribe.cpp의 catalog/에 실린 Q8_0 GGUF의 FLEURS 한국어 글자 오류율(%). Q4_K_M은 값이 없다.
CER_CATALOG = {"nano-q8_0": 4.77, "2b-q8_0": 4.05, "whisper-large-v3-turbo-q8_0": 5.24,
               "qwen3-asr-0.6b-q8_0": 5.82, "qwen3-asr-1.7b-q8_0": 4.60}
DPI = 160

names = {f.name for f in font_manager.fontManager.ttflist}
plt.rcParams["font.family"] = next(n for n in ("Pretendard", "Malgun Gothic", "sans-serif") if n in names or n == "sans-serif")
plt.rcParams["axes.unicode_minus"] = False

models = json.load(open(sys.argv[1], encoding="utf-8"))
outdir = sys.argv[2]
os.makedirs(outdir, exist_ok=True)
allow_plugged = os.environ.get("ALLOW_PLUGGED") == "1"


def valid(c):
    """전사 결과가 맞고 요청한 장치에서 실행된 측정인지 여부."""
    if "rtf" not in c or c.get("netJPerAudioMin") is None:
        return False
    if c["plugged"] and not allow_plugged:
        return False
    if c["device"] != "cpu" and c["backend"].upper() == "CPU":
        return False
    return all(c[k]["sim"] >= 0.9 for k in ("clip0", "clip1") if k in c)


def reason(m, did):
    c = next((c for c in m["combos"] if c["device"] == did), None)
    if c is None:
        return "지원하지 않음" if did == "npu" else "측정하지 않음"
    if "rtf" not in c:
        if "opened on CPU" not in c["result"]:
            return "실행하지 못함"
        return "실행 오류" if "backend error" in c["result"] else "결과가 틀려 쓰지 않음"
    if c["plugged"] and not allow_plugged:
        return "충전 중이라 쓰지 않음"
    return "결과가 틀려 쓰지 않음"


rows = []
for m in models:
    for c in m["combos"]:
        if valid(c):
            rows.append(dict(model=m["id"], name=m["name"], device=c["device"], label=f"{SHORT_MODEL[m['id']]} / {SHORT_DEVICE[c['device']]}",
                             sec=c["rtf"] * 60, joule=c["netJPerAudioMin"], gross=c["jPerAudioMin"], cer=CER[m["id"]],
                             cerCatalog=CER_CATALOG.get(m["id"]),
                             enc=c["clip1"]["enc"], dec=c["clip1"]["dec"], skin=c["temps"]["start"]["skin"], skinEnd=c["temps"]["end"]["skin"],
                             workW=c["workW"], idleW=c["idleW"], rtf=c["rtf"], rss=c["peakRss"]))


def frontier(points, keys):
    """다른 점보다 모든 축에서 나쁘거나 같고 한 축 이상에서 나쁜 점을 뺀 나머지."""
    keep = []
    for p in points:
        dominated = any(all(q[k] <= p[k] for k in keys) and any(q[k] < p[k] for k in keys) for q in points if q is not p)
        if not dominated:
            keep.append(p)
    return keep


front = frontier(rows, ("sec", "joule", "cer"))
# 모델마다 가장 빠른 실행 장치. 그림에서 이름을 붙이는 점.
for mid in {r["model"] for r in rows}:
    mine = [r for r in rows if r["model"] == mid]
    for r in mine:
        r["best"] = r is min(mine, key=lambda q: q["sec"])
        r["bestEnergy"] = r is min(mine, key=lambda q: q["joule"])
front_gross = frontier(rows, ("sec", "gross", "cer"))
front_catalog = frontier([r for r in rows if r["cerCatalog"] is not None], ("sec", "joule", "cerCatalog"))
for r in rows:
    r["front"] = r in front
    r["frontGross"] = r in front_gross
json.dump(rows, open(os.path.join(outdir, "pareto.json"), "w", encoding="utf-8"), ensure_ascii=False, indent=1)

sys.stdout.reconfigure(encoding="utf-8")
print("| 모델 | 실행 장치 | 음성 1분 전사 시간 | 실시간 대비 | 전사 중 전력 | 쉴 때 전력 | 음성 1분당 에너지 | 쉴 때 전력 포함 | 21.5초 음성의 encoder, decoder 시간 |")
print("|---|---|---:|---:|---:|---:|---:|---:|---:|")
for m in models:
    for did, dname in DEVICES:
        r = next((r for r in rows if r["model"] == m["id"] and r["device"] == did), None)
        if r is None:
            why = reason(m, did)
            if why != "측정하지 않음":
                print(f"| {m['name']} | {dname} | {why} | | | | | | |")
            continue
        print(f"| {r['name']} | {dname} | {r['sec']:.1f}초 | {1 / r['rtf']:.1f}배 | {r['workW']:.2f} W | {r['idleW']:.2f} W | "
              f"{r['joule']:.1f} J | {r['gross']:.1f} J | {r['enc']:,} ms, {r['dec']:,} ms |")
print("\nfrontier:", ", ".join(r["label"] for r in front))
print("frontier(전체 에너지 기준):", ", ".join(r["label"] for r in front_gross))
print("frontier(catalog의 글자 오류율 기준, Q4_K_M 제외):", ", ".join(r["label"] for r in front_catalog))
print(f"시작 온도 {min(r['skin'] for r in rows)}~{max(r['skin'] for r in rows)}도, 끝 온도 {min(r['skinEnd'] for r in rows)}~{max(r['skinEnd'] for r in rows)}도, "
      f"쉴 때 전력 {min(r['idleW'] for r in rows):.2f}~{max(r['idleW'] for r in rows):.2f} W")
print("\n| 모델 | 가장 빠른 실행 장치 | 음성 1분 전사 시간 | 음성 1분당 에너지 | 글자 오류율(모델 카드) | 글자 오류율(catalog) | frontier |")
print("|---|---|---:|---:|---:|---:|---|")
for r in sorted((r for r in rows if r["best"]), key=lambda r: r["sec"]):
    cat = f"{r['cerCatalog']:.2f}%" if r["cerCatalog"] is not None else "값 없음"
    print(f"| {r['name']} | {dict(DEVICES)[r['device']]}{'' if r['bestEnergy'] else ' (에너지는 다른 장치가 적음)'} | {r['sec']:.1f}초 | {r['joule']:.1f} J | "
          f"{r['cer']:.2f}% | {cat} | {'O' if r['front'] else ''} |")


def bars(path, title, subtitle, key, fmt):
    cols = 3
    nrows = -(-len(models) // cols)
    fig = plt.figure(figsize=(12.6, 1.5 + 2.35 * nrows), dpi=DPI, facecolor="white")
    h = fig.get_figheight()
    fig.text(0.035, 1 - 0.30 / h, title, fontsize=15, fontweight="bold", color=INK, va="top")
    fig.text(0.035, 1 - 0.68 / h, subtitle, fontsize=10.5, color=INK2, va="top")
    top, bottom = 1 - 1.25 / h, 0.25 / h
    left, right, wgap, hgap = 0.035, 0.985, 0.03, 0.55 / h
    pw = (right - left - wgap * (cols - 1)) / cols
    ph = (top - bottom - hgap * (nrows - 1)) / nrows
    label_w, value_w = 0.34, 0.30
    marks = []
    for i, m in enumerate(models):
        r, c = divmod(i, cols)
        x0 = left + c * (pw + wgap)
        y0 = top - (r + 1) * ph - r * hgap
        ax = fig.add_axes([x0 + pw * label_w, y0, pw * (1 - label_w), ph * 0.80])
        fig.text(x0, y0 + ph * 0.93, m["name"], fontsize=11.5, fontweight="bold", color=INK, va="center")
        vals = {r_["device"]: r_[key] for r_ in rows if r_["model"] == m["id"]}
        best = min(vals, key=vals.get) if vals else None
        vmax = max(list(vals.values()) or [1])
        ax.set_xlim(0, vmax / (1 - value_w))
        ax.set_ylim(len(DEVICES) - 0.5, -0.5)
        for k, (did, dname) in enumerate(DEVICES):
            ax.text(-0.03, k, dname, transform=ax.get_yaxis_transform(), ha="right", va="center", fontsize=10, color=INK)
            if did not in vals:
                ax.text(0.02, k, reason(m, did), transform=ax.get_yaxis_transform(), ha="left", va="center", fontsize=9.5, color=INK2)
                continue
            v = vals[did]
            marks.append((ax, k, max(v, 0), ACCENT if did == best else MUTED))
            ax.annotate(fmt(v), (max(v, 0), k), xytext=(6, 0), textcoords="offset points", ha="left", va="center", fontsize=10,
                        color=INK, fontweight="bold" if did == best else "normal")
        ax.axvline(0, color=BASE, linewidth=1)
        ax.set_xticks([]); ax.set_yticks([])
        for sp in ax.spines.values():
            sp.set_visible(False)
    fig.canvas.draw()
    thick, radius = 20 * DPI / 160, 4 * DPI / 160
    for ax, k, v, color in marks:
        (xa, yc), (xb, _) = ax.transData.transform([(0, k), (v, k)])
        w = max(xb - xa, 2.0)
        rr = min(radius, w / 2)
        fig.add_artist(FancyBboxPatch((xa, yc - thick / 2), w, thick, boxstyle=f"round,pad=0,rounding_size={rr}",
                                      transform=IdentityTransform(), facecolor=color, edgecolor="none", zorder=3))
        fig.add_artist(Rectangle((xa, yc - thick / 2), min(w, rr + 1), thick, transform=IdentityTransform(),
                                 facecolor=color, edgecolor="none", zorder=3))
    fig.savefig(path, dpi=DPI, facecolor="white")
    plt.close(fig)
    print("saved", path)


sec_fmt = lambda v: f"{v:.1f}초" if v < 100 else f"{v:.0f}초"
j_fmt = lambda v: f"{v:.1f} J" if v < 100 else f"{v:.0f} J"
bars(os.path.join(outdir, "fig_speed.png"), "Galaxy S25에서 음성 1분을 전사하는 데 걸리는 시간",
     "막대가 짧을수록 빠름. 파란 막대는 그 모델에서 가장 빠른 실행 장치. 막대 길이의 눈금은 모델마다 다름.", "sec", sec_fmt)
bars(os.path.join(outdir, "fig_energy.png"), "Galaxy S25에서 음성 1분을 전사하는 데 쓰는 에너지",
     "쉴 때의 전력을 뺀 값. 막대가 짧을수록 전성비가 좋음. 파란 막대는 그 모델에서 에너지를 가장 적게 쓰는 실행 장치. 눈금은 모델마다 다름.",
     "joule", j_fmt)


def scatter(path, offsets):
    fig = plt.figure(figsize=(11.2, 7.4), dpi=DPI, facecolor="white")
    h = fig.get_figheight()
    fig.text(0.05, 1 - 0.30 / h, "속도, 전성비, 전사 정확도의 Pareto frontier", fontsize=15, fontweight="bold", color=INK, va="top")
    fig.text(0.05, 1 - 0.68 / h, "왼쪽 아래일수록 빠르고 에너지를 적게 씀. 파란 점은 세 축 모두에서 더 나은 조합이 없는 조합. 괄호는 모델 카드의 한국어 글자 오류율.",
             fontsize=10.5, color=INK2, va="top")
    fig.text(0.05, 1 - 0.98 / h, "이름을 붙인 점은 모델마다 가장 빠른 실행 장치로 실행한 조합. 이름이 없는 작은 점은 그 밖의 조합.",
             fontsize=10.5, color=INK2, va="top")
    ax = fig.add_axes([0.085, 0.105, 0.885, 1 - 0.105 - 1.55 / h])
    ax.set_xscale("log"); ax.set_yscale("log")
    for r in sorted(rows, key=lambda r: (r["front"], r["best"])):
        color = ACCENT if r["front"] else (INK2 if r["best"] else MUTED)
        size = 110 if r["front"] else (90 if r["best"] else 64)
        ax.scatter([r["sec"]], [r["joule"]], s=size, color=color, edgecolors="white", linewidths=2, zorder=5 if r["best"] else 3)
        if not r["best"]:
            continue
        dx, dy = offsets.get(r["label"], (10, 0))
        ax.annotate(f"{r['label']} ({r['cer']:.2f}%)", (r["sec"], r["joule"]), xytext=(dx, dy), textcoords="offset points",
                    ha="left" if dx >= 0 else "right", va="center", fontsize=10.5,
                    color=INK, fontweight="bold" if r["front"] else "normal", zorder=6)
    ax.grid(True, which="major", color=GRID, linewidth=0.8)
    ax.grid(False, which="minor")
    ax.set_axisbelow(True)
    for side in ("top", "right"):
        ax.spines[side].set_visible(False)
    for side in ("left", "bottom"):
        ax.spines[side].set_color(BASE)
    ax.tick_params(colors=INK2, labelsize=10, length=0, which="both")
    from matplotlib.ticker import FuncFormatter, NullFormatter
    num = FuncFormatter(lambda v, _: f"{v:g}")
    ax.xaxis.set_major_formatter(num); ax.yaxis.set_major_formatter(num)
    ax.xaxis.set_minor_formatter(NullFormatter()); ax.yaxis.set_minor_formatter(NullFormatter())
    xs, ys = [r["sec"] for r in rows], [r["joule"] for r in rows]
    ax.set_xticks([t for t in (1, 2, 5, 10, 20, 50, 100, 200, 500) if min(xs) / 1.6 <= t <= max(xs) * 1.6])
    ax.set_yticks([t for t in (5, 10, 20, 50, 100, 200, 500, 1000) if min(ys) / 1.6 <= t <= max(ys) * 1.6])
    ax.set_xlim(min(xs) / 1.25, max(xs) * 1.25); ax.set_ylim(min(ys) / 1.25, max(ys) * 1.25)
    ax.set_xlabel("음성 1분을 전사하는 데 걸리는 시간(초, log 눈금)", fontsize=10.5, color=INK2, labelpad=8)
    ax.set_ylabel("음성 1분을 전사하는 데 쓰는 에너지(J, log 눈금)", fontsize=10.5, color=INK2, labelpad=8)
    fig.savefig(path, dpi=DPI, facecolor="white")
    plt.close(fig)
    print("saved", path)


offsets = {}
off_path = os.path.join(outdir, "offsets.json")
if os.path.isfile(off_path):
    offsets = {k: tuple(v) for k, v in json.load(open(off_path, encoding="utf-8")).items()}
scatter(os.path.join(outdir, "fig_pareto.png"), offsets)
