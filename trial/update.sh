#!/bin/bash
# 러너의 에뮬레이터에서 멈춘 설치와 묻는 설치를 흉내 낸다. 기다리는 시간은 20초로 줄인 빌드다.
P=dev.verbatim.demo; D=$1; A="adb -s emulator-5554"; bad=0
dump() { $A exec-out uiautomator dump /dev/tty 2>/dev/null | tr '>' '\n'; }
tap() { local r; for _ in 1 2 3; do r=$(dump | grep -iE "(text|content-desc)=\"$1\"" | tail -1 | grep -oE 'bounds="[^"]*"' | tr -cs '0-9' ' '); read -r l t rr b <<< "$r"; [ -n "$b" ] && break; sleep 2; done; [ -n "$b" ] || { echo "no <$1>"; return 1; }; $A shell input tap $(((l+rr)/2)) $(((t+b)/2)); }
ver() { $A shell dumpsys package $P | grep versionName | head -1 | tr -d ' \r'; }
focus() { $A shell dumpsys window | grep mCurrentFocus | sed 's/.* //' | tr -d '}\r'; }
line() { dump | grep -oE '(text|content-desc)="Version [^"]*"' | head -1; }
wrong() { echo "WRONG $1"; bad=1; $A exec-out screencap -p > "failed-$2.png"; dump | grep -oE '(text|content-desc)="[^"]{1,90}"' | head -20; }
want() { local now; now=$(ver); echo "$1: $now"; [ "$now" = "versionName=$2" ] || wrong "expected $2" "$1"; }
says() { local now; now=$(line); echo "$1: $now"; echo "$now" | grep -q "$2" || wrong "expected <$2>" "$1"; }
logs() { $A logcat -d -s 'Verbatim:*' | grep -iE 'update|panic' | tail -${1:-4}; }
notes() { $A shell dumpsys notification --noredact | grep -A25 "pkg=$P" | grep 'android.title=' | tr -d ' \r'; }
opens() { $A shell am start -n $P/.Settings > /dev/null 2>&1; sleep 8; $A shell am start -n $P/.Settings > /dev/null 2>&1; sleep 4; for _ in 1 2 3; do $A shell input swipe 500 1700 500 400 200; sleep 1; done; sleep 2; tap 'About[^"]*'; sleep 3; }
run() { $A shell "cmd jobscheduler run -f $P 1" | tail -1; }
asleep() { $A shell input keyevent HOME; sleep 1; $A shell input keyevent SLEEP; sleep 5; }
awake() { $A shell input keyevent WAKEUP; sleep 1; $A shell wm dismiss-keyguard; sleep 2; }
python3 updserver.py "$D" mode.txt server.log & echo -n new > mode.txt; sleep 2
echo "Android $($A shell getprop ro.build.version.release)"

echo "== the app is opened while a process of its own waits for the system"
$A install "$D/stuck.apk" | tail -1; $A shell pm grant $P android.permission.POST_NOTIFICATIONS; $A shell appops set $P REQUEST_INSTALL_PACKAGES allow
opens; tap 'Auto-update[^"]*'; sleep 3; $A shell svc wifi enable; sleep 8; asleep; sleep 5
old=$($A shell pidof $P); $A shell am kill $P; sleep 3; echo "process before: $old, after the kill: $($A shell pidof $P)"
$A logcat -c; run; sleep 8; echo "process of the job: $($A shell pidof $P)"; $A shell input keyevent WAKEUP; $A shell wm dismiss-keyguard; $A shell am start -n $P/.Settings > /dev/null 2>&1; sleep 4; logs
$A logcat -d -s 'Verbatim:*' | grep -q 'given up, InUse' || wrong "it goes on while the app is open" opened; opens; says opened-ready 'ready to install'
tap 'Update'; sleep 10; says opened-again 'Installing'; sleep 20; says opened-again-after 'ready to install'
$A logcat -d | grep -E 'FATAL EXCEPTION|Fatal signal|panicked' | head -3
echo "== plain: by itself and by the user"
awake; $A install -r -d "$D/plain.apk" | tail -1; $A shell pm clear $P > /dev/null; $A shell appops set $P REQUEST_INSTALL_PACKAGES allow
opens; tap 'Check for updates'; sleep 6; tap 'Update'; sleep 25; want plain-user 0.23.1
$A install -r -d "$D/plain.apk" | tail -1; opens; tap 'Auto-update[^"]*'; sleep 3; asleep; run; sleep 30; want plain-auto 0.23.1
exit $bad
