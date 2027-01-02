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

echo "== stuck: no answer ever comes"
$A install "$D/stuck.apk" | tail -1; $A shell pm grant $P android.permission.POST_NOTIFICATIONS; $A shell appops set $P REQUEST_INSTALL_PACKAGES allow
opens; tap 'Check for updates'; sleep 6; tap 'Update'; sleep 12; says stuck-during 'Installing'; sleep 20; says stuck-after 'ready to install'; logs
echo "sessions left: $($A shell dumpsys package $P | grep -c 'Session ')"
echo "-- it can be pressed again"; tap 'Update'; sleep 10; says stuck-again 'Installing'; sleep 20; says stuck-again-after 'ready to install'
echo "-- and is offered after a restart"; $A shell am force-stop $P; opens; says stuck-restart 'ready to install'

echo "== by itself, and the phone is picked up while the system works"
tap 'Auto-update[^"]*'; sleep 3; $A shell svc wifi enable; sleep 8; asleep; $A logcat -c; run; sleep 7; $A shell input keyevent WAKEUP; sleep 3
logs; $A logcat -d -s 'Verbatim:*' | grep -q 'given up, InUse' || wrong "it goes on while the phone is used" picked-up; n=$(notes); [ -z "$n" ] || wrong "it told: $n" picked-notice
echo "picked-up sessions: $($A shell dumpsys package $P | grep -c 'Session ')"; $A shell wm dismiss-keyguard; opens; says picked-ready 'ready to install'
echo "== by itself, stuck"
asleep; $A logcat -c; run; sleep 45; want stuck-auto 0.23.0; logs; notes
echo "-- the next day it does not try again"; $A logcat -c; n=$(wc -l < server.log); run; sleep 12; logs; notes; echo "requests: $(($(wc -l < server.log) - n))"

echo "== asks: the system wants an answer"
awake; $A install -r -d "$D/asks.apk" | tail -1; $A shell pm clear $P > /dev/null; $A shell pm grant $P android.permission.POST_NOTIFICATIONS; $A shell appops set $P REQUEST_INSTALL_PACKAGES allow
opens; tap 'Auto-update[^"]*'; sleep 3; asleep; $A logcat -c; run; sleep 25; want asks-auto 0.23.0; logs; notes
awake; f=$(focus); echo "no window by itself: $f"; echo "$f" | grep -q packageinstaller && wrong "a window was opened" asks-window
opens; says asks-ready 'ready to install'
echo "-- left without an answer"; tap 'Update'; sleep 9; f=$(focus); echo "asked: $f"; echo "$f" | grep -q packageinstaller || wrong "it does not ask" asks-dialog
sleep 22; f=$(focus); echo "after giving up: $f"; echo "$f" | grep -q packageinstaller && { $A shell input keyevent BACK; sleep 3; }; says asks-gaveup 'ready to install'
echo "-- refused"; tap 'Update'; sleep 9; tap 'cancel'; sleep 4; says asks-refused 'ready to install'
echo "-- accepted"; tap 'Update'; sleep 9; tap 'update'; sleep 25; want asks-accepted 0.23.1; logs; notes
echo "== plain: permission once, then by itself"
$A install -r -d "$D/plain.apk" | tail -1; $A shell pm clear $P > /dev/null; $A shell pm grant $P android.permission.POST_NOTIFICATIONS; $A shell appops set $P REQUEST_INSTALL_PACKAGES default
opens; tap 'Check for updates'; sleep 6; tap 'Update'; sleep 8; echo "asked: $(focus)"; tap 'Allow from this source'; sleep 3; $A shell input keyevent BACK; sleep 25; want plain-user 0.23.1; logs
$A install -r -d "$D/plain.apk" | tail -1; opens; tap 'Auto-update[^"]*'; sleep 3; asleep; $A logcat -c; run; sleep 30; want plain-auto 0.23.1; logs
echo "== busy: someone starts to talk while the file is copied"
awake; $A install -r -d "$D/busy.apk" | tail -1; $A shell pm clear $P > /dev/null; $A shell appops set $P REQUEST_INSTALL_PACKAGES allow
opens; tap 'Check for updates'; sleep 6; tap 'Update'; sleep 14; says busy 'Not installed while'; want busy-version 0.23.0; logs
echo "sessions left: $($A shell dumpsys package $P | grep -c 'Session ')"
cut -c1-90 server.log | tail -12
exit $bad
