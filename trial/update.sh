#!/bin/bash
# 러너의 에뮬레이터에서 낮은 버전을 높은 버전으로 올려 본다. update.sh <APK 폴더>
P=dev.verbatim.demo; D=$1; A="adb -s emulator-5554"; bad=0
dump() { $A exec-out uiautomator dump /dev/tty 2>/dev/null | tr '>' '\n'; }
tap() { local r; r=$(dump | grep -E "(text|content-desc)=\"$1\"" | tail -1 | grep -oE 'bounds="[^"]*"' | tr -cs '0-9' ' '); read -r l t rr b <<< "$r"; [ -n "$b" ] || { echo "no <$1>"; return 1; }; $A shell input tap $(((l+rr)/2)) $(((t+b)/2)); }
ver() { $A shell dumpsys package $P | grep versionName | head -1 | tr -d ' \r'; }
want() { local now; now=$(ver); echo "$1: $now"; [ "$now" = "versionName=$2" ] || { echo "WRONG, expected $2"; bad=1; $A exec-out screencap -p > "failed-$1.png"; dump | grep -oE 'text="[^"]{1,80}"' | head -20; }; }
logs() { $A logcat -d -s 'Verbatim:*' | grep -iE 'update|panic' | tail -5; }
opens() { $A shell am start -n $P/.Settings > /dev/null 2>&1; sleep 8; $A shell am start -n $P/.Settings > /dev/null 2>&1; sleep 4; for _ in 1 2 3; do $A shell input swipe 500 1700 500 400 200; sleep 1; done; sleep 2; tap 'About[^"]*'; sleep 3; }
run() { $A shell "cmd jobscheduler run -f $P 1" | tail -1; }
python3 updserver.py "$D" mode.txt server.log & echo -n new > mode.txt; sleep 2
echo "Android $($A shell getprop ro.build.version.release)"
$A install "$D/verbatim-0.23.0-release.apk" | tail -1; $A shell pm grant $P android.permission.POST_NOTIFICATIONS
echo "== asks once, then installs"
opens; tap 'Check for updates'; sleep 6; tap 'Update'; sleep 8; $A shell dumpsys window | grep mCurrentFocus
tap 'Allow from this source'; sleep 3; $A shell input keyevent BACK; sleep 25; want allowed 0.23.1; logs
$A shell dumpsys notification --noredact | grep 'android.title=.*0.23.1'
echo "== does not ask again"
$A install -r -d "$D/verbatim-0.23.0-release.apk" | tail -1; opens; tap 'Check for updates'; sleep 6; tap 'Update'; sleep 25; want again 0.23.1; logs
echo "== by itself"
$A install -r -d "$D/verbatim-0.23.0-release.apk" | tail -1; opens; tap 'Auto-update[^"]*'; sleep 3; $A shell svc wifi enable; sleep 8
run; sleep 6; want awake 0.23.0
$A shell input keyevent HOME; $A shell input keyevent SLEEP; sleep 5; $A logcat -c; run; sleep 30; want asleep 0.23.1; logs
cut -c1-120 server.log | tail -8
exit $bad
