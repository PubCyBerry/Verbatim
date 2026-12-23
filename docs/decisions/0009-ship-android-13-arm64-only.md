---
type: Decision
title: Android 13 이상의 arm64-v8a 기기에만 배포
description: 배포하는 APK의 최소 버전을 Android 13(API 33)으로 올리고 arm64-v8a 라이브러리만 넣기로 한 결정과 그 영향
status: accepted
date: 2026-12-23
tags: [android, release, build]
---

# Android 13 이상의 arm64-v8a 기기에만 배포

## 맥락과 문제

v0.6.1까지의 APK는 Android 9(API 28) 이상에 설치할 수 있고, arm64-v8a와 x86_64 라이브러리를 함께 담는다.
앱은 Galaxy S25에서 쓰려고 만들고, x86_64는 에뮬레이터에서 시험할 때만 쓴다.
사용자는 앱과 추론 엔진을 직접 만들어 최적화하기로 하면서 호환 범위를 Android 13 이상, arm64-v8a로 정했다.

## 결정 요인

- 사용자가 정한 호환 범위
- Android 버전마다 다른 API를 나눠 부르는 코드의 양
- APK의 크기
- 에뮬레이터에서 시험할 수 있는지

## 검토한 선택지

- Android 13 이상의 arm64-v8a
- Android 9 이상의 arm64-v8a와 x86_64

## 결정

고른 선택지: "Android 13 이상의 arm64-v8a". 이유: 사용자가 정한 호환 범위이고, 최적화하고 확인할 대상을 이 범위로 좁힌다.

- 최소 버전은 API 33이다.
- `cargo xtask apk`은 arm64-v8a만 넣는다. 에뮬레이터에서 시험할 APK는 `cargo xtask apk x86_64`로 따로 빌드하고 배포하지 않는다.

### 결과

- 좋은 점: API 33보다 낮은 버전을 위한 분기가 없어짐
- 좋은 점: 배포하는 APK에 쓰이지 않는 x86_64 라이브러리가 들어가지 않음
- 나쁜 점: Android 9부터 12까지의 기기에서 쓰던 사람은 새 버전으로 올릴 수 없음
- 나쁜 점: x86_64 기기에는 설치할 수 없음
- 중립: 에뮬레이터에서 시험하는 APK와 배포하는 APK가 달라서, arm64-v8a에서만 실행되는 코드는 arm64 기기에서 따로 확인해야 함

### 확인 방법

`cargo xtask apk`으로 만든 APK에 `aapt2 dump badging`을 실행하면 최소 버전이 33이고 `native-code`가 `arm64-v8a` 하나다.

## 선택지별 장단점

### Android 13 이상의 arm64-v8a

- 좋은 점: 시험해야 하는 Android 버전과 ABI가 줄어듦
- 나쁜 점: 설치할 수 있는 기기가 줄어듦

### Android 9 이상의 arm64-v8a와 x86_64

- 좋은 점: APK 하나를 기기와 에뮬레이터에 모두 설치할 수 있음
- 나쁜 점: 알림 권한, 화면 여백, foreground service를 다루는 코드를 버전마다 나눠야 함

## 같이 보기

- [ADR-0003](0003-bundle-qnn-runtime.md)
- [ADR-0007](0007-replace-tauri-kotlin-and-gradle.md)
