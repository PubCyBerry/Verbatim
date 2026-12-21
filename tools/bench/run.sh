#!/usr/bin/env bash
# 기기에서 모델과 실행 장치 조합마다 전사 시간과 전력을 잰다.
# usage: run.sh <adb serial> <outdir> <model> <device> [<device> ...]
# 조합마다 앱을 끝내고 SKIN 온도가 GATE 이하로 내려가기를 기다린 뒤(MINWAIT초 이상, 최대 MAXWAIT초) 앱의 성능 측정을 실행한다.
# 앱은 IDLESEC초 동안 쉬면서 전력을 재고, 내장 음성 두 개를 MINSEC초 이상 쉬지 않고 번갈아 전사한다.
# 충전 중이면 전력을 잴 수 없으므로 멈춘다(ALLOW_CHARGING=1이면 계속한다).
ADB="${ADB:-$(dirname "$0")/../../.toolchain/android-sdk/platform-tools/adb.exe}"
[ $# -ge 4 ] || { sed -n 2,7p "$0"; exit 2; }
D="$1"; shift
export MSYS_NO_PATHCONV=1
GATE="${GATE:-36.5}"; MINWAIT="${MINWAIT:-0}"; MAXWAIT="${MAXWAIT:-480}"; MINLEVEL="${MINLEVEL:-20}"; MINSEC="${MINSEC:-60}"; IDLESEC="${IDLESEC:-15}"
REPORT="/sdcard/Android/data/dev.verbatim.demo/files/bench/last.txt"
out="$1"; model="$2"; shift 2; mkdir -p "$out"
a() { "$ADB" -s "$D" "$@"; }
temps() {
  a shell "dumpsys thermalservice; dumpsys battery" 2>/dev/null | tr -d '\r' | awk '
    /Current temperatures from HAL/ {on=1} /Current cooling/ {on=0}
    on && /mName=(SKIN|BAT|AP),/ { match($0, /mValue=[0-9.]+/); v=substr($0, RSTART+7, RLENGTH-7); match($0, /mName=[A-Z]+/); n=substr($0, RSTART+6, RLENGTH-6); printf "%s=%s ", n, v }
    /^Thermal Status:/ { printf "status=%s ", $3 }
    /^  level:/ { printf "level=%s ", $2 }
    /^  (AC|USB|Wireless) powered: true/ { plugged=1 }
    END { printf "plugged=%d\n", plugged }'
}
locked() { a shell "dumpsys window | grep -m1 isKeyguardShowing" 2>/dev/null | grep -q "isKeyguardShowing=true"; }
cool() {
  local t0 s miss=0 n=0
  t0=$(date +%s)
  while :; do
    # 화면이 오래 꺼져 있으면 기기가 잠기므로 100초마다 깨운다.
    n=$((n + 1)); [ $((n % 5)) -eq 0 ] && a shell cmd input keyevent 224
    s=$(temps | grep -o 'SKIN=[0-9.]*' | cut -d= -f2)
    if [ -z "$s" ]; then miss=$((miss + 1)); [ $miss -ge 6 ] && break; sleep 10; continue; fi
    awk -v s="$s" -v g="$GATE" 'BEGIN{exit !(s <= g)}' && [ $(( $(date +%s) - t0 )) -ge "$MINWAIT" ] && break
    [ $(( $(date +%s) - t0 )) -ge "$MAXWAIT" ] && break
    sleep 20
  done
  echo $(( $(date +%s) - t0 ))
}
common="--ei threads 8 --ez words false --ez diarize false --ez partials false --es language ko"
for device in "$@"; do
  tag="${model}__$(echo "$device" | tr ':' '-')"
  a shell am force-stop dev.verbatim.demo
  now=$(temps)
  level=$(echo "$now" | grep -o 'level=[0-9]*' | cut -d= -f2)
  if [ -z "$level" ]; then echo "$tag ABORT no-connection" | tee -a "$out/index.txt"; exit 3; fi
  if [ "$level" -lt "$MINLEVEL" ]; then echo "$tag ABORT battery=$level" | tee -a "$out/index.txt"; exit 4; fi
  if echo "$now" | grep -q 'plugged=1' && [ "${ALLOW_CHARGING:-0}" != 1 ]; then echo "$tag ABORT charging" | tee -a "$out/index.txt"; exit 5; fi
  waited=$(cool)
  a shell cmd input keyevent 224
  # 잠금 화면 뒤에서는 앱이 제한된 상태로 실행되므로 측정하지 않는다.
  if locked; then echo "$tag ABORT locked" | tee -a "$out/index.txt"; exit 7; fi
  echo "$tag start waited=${waited}s $(temps)" | tee -a "$out/index.txt"
  re=""; [ "$device" != cpu ] && [ "${RECHECK:-0}" = 1 ] && re="--ez recheck true"
  a shell "rm -f $REPORT; logcat -c"
  a shell am start -n dev.verbatim.demo/.MainActivity --ei bench "$MINSEC" --ei benchIdle "$IDLESEC" --es model "$model" --es device "$device" $common $re >/dev/null 2>&1
  : > "$out/$tag.pwr"
  result=timeout
  for i in $(seq 1 170); do
    sleep 3
    # 전압은 앱이 읽는 값보다 여기서 읽는 값이 더 자주 바뀐다. 시각은 부팅 뒤 흐른 초.
    line=$(a shell "cmd input keyevent 224; echo PWR \$(cut -d' ' -f1 /proc/uptime) \$(dumpsys battery | grep -E '^  voltage:|current now|^  Charge counter' | tr -dc '0-9\n-' | tr '\n' ' '); [ -f $REPORT ] && echo DONE; logcat -d -s 'Verbatim:E' 'AndroidRuntime:E' 'libc:F' | grep -m1 -oE 'AUTOTEST_FAIL.*|FATAL EXCEPTION|Fatal signal'" 2>/dev/null | tr -d '\r')
    echo "$line" | grep '^PWR' >> "$out/$tag.pwr"
    if echo "$line" | grep -q '^DONE'; then result=ok; break; fi
    if echo "$line" | grep -q 'AUTOTEST_FAIL\|FATAL EXCEPTION\|Fatal signal'; then result="fail $(echo "$line" | grep -m1 'AUTOTEST_FAIL\|FATAL\|Fatal' | cut -c1-120)"; break; fi
  done
  end=$(temps)
  kg=0; locked && kg=1
  a shell "cat $REPORT" 2>/dev/null | tr -d '\r' > "$out/$tag.txt"
  a logcat -d -s 'Verbatim:*' 'verbatim-npu:*' 'verbatim-native:*' 'AndroidRuntime:E' 'libc:F' 2>&1 | grep -v "^-----" | grep -v "BENCH_SAMPLES" | cut -c32-600 > "$out/$tag.log"
  echo "$tag end result=$result $end locked=$kg" | tee -a "$out/index.txt"
  a shell am force-stop dev.verbatim.demo
  if [ $kg = 1 ]; then echo "$tag ABORT locked" | tee -a "$out/index.txt"; exit 7; fi
done
