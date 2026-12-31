#!/usr/bin/env bash
# CI에서 Android SDK 패키지와 NDK를 설치한다. 내려받은 파일이 깨졌으면 지우고 두 번까지 다시 받는다.
set -uo pipefail
sdkmanager=$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager
ndk=$ANDROID_HOME/ndk/28.2.13676358
tools=$ANDROID_HOME/build-tools/36.0.0
platform=$ANDROID_HOME/platforms/android-36

# 압축을 풀다가 끊긴 것은 폴더만 있을 수 있으므로 실행해 본다.
works() {
  [ -s "$platform/android.jar" ] && "$tools/aapt2" version > /dev/null 2>&1 &&
    "$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/clang" --version > /dev/null 2>&1
}

yes | "$sdkmanager" --licenses > /dev/null 2>&1
for try in 1 2 3; do
  # 진행률은 줄마다 새로 찍혀 로그를 채운다.
  "$sdkmanager" --install "platforms;android-36" "build-tools;36.0.0" "ndk;28.2.13676358" 2>&1 | grep -v '^\[' || true
  if works; then
    [ -z "${GITHUB_ENV:-}" ] || echo "NDK_HOME=$ndk" >> "$GITHUB_ENV"
    exit 0
  fi
  echo "::warning::the Android SDK packages are broken after try $try"
  rm -rf "$ndk" "$tools" "$platform" "$ANDROID_HOME/.temp" "$ANDROID_HOME/.downloadIntermediates"
  sleep $((try * 10))
done
exit 1
