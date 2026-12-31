---
type: Decision
title: 앱과 개발 도구를 Rust와 Tauri 2로 작성
description: Kotlin 앱과 C++ JNI, Python과 PowerShell 도구를 Rust 하나로 바꾸고 Android에서는 Tauri 2로 실행하기로 한 결정과 그 범위
status: superseded by ADR-0011
date: 2026-12-22
tags: [rust, tauri, android]
---

# 앱과 개발 도구를 Rust와 Tauri 2로 작성

## 맥락과 문제

앱은 Kotlin(Jetpack Compose)과 C++ JNI로, 빌드와 NPU 변환과 측정에 쓰는 도구는 Python, PowerShell, bash로 작성되어 있다.
같은 저장소에서 언어 다섯 가지를 쓰므로, 모델 목록이나 받기 규칙처럼 앱과 도구가 함께 쓰는 내용을 각각 작성해야 한다.
사용자는 Java와 Kotlin 없이 Rust만 써서 다시 작성하기로 했다.
Android가 요구하는 Java 클래스와 이미 쓰고 있는 C++ 라이브러리를 어떻게 다룰지 정해야 한다.

## 결정 요인

- 저장소에 Java와 Kotlin 코드를 두지 않음
- 화면을 잠그거나 앱을 백그라운드로 보내도 받아쓰기가 이어짐
- v0.6.1 위에 덮어 설치하고, 받아 둔 모델과 설정을 이어받음

## 검토한 선택지

- Rust와 Tauri 2
- Kotlin과 C++ JNI 유지

## 결정

고른 선택지: "Rust와 Tauri 2". 이유: 위의 결정 요인을 모두 만족한다.

| 부분 | 방법 |
| --- | --- |
| 화면 | Leptos로 작성해 WASM으로 빌드하고 WebView에서 실행. HTML과 CSS는 파일 하나씩만 손으로 작성 |
| Android API | Rust에서 JNI로 호출 |
| Android가 이름으로 찾는 클래스(foreground service 등) | xtask가 클래스 파일을 직접 만들고 메서드의 내용은 Rust 함수로 작성 |
| Android 프로젝트(activity, Gradle 설정) | 저장소에 두지 않고 빌드할 때 `cargo tauri android init`으로 생성 |
| transcribe.cpp | 소스를 Rust로 옮기지 않고 C API를 호출([ADR-0001](0001-use-transcribe-cpp.md)) |
| 빌드와 측정과 변환 도구 | Rust로 작성(`xtask/`, `tools/`). Qualcomm의 변환 도구는 Python 프로그램이라 Docker 컨테이너에서 그대로 실행 |

### 결과

- 좋은 점: 앱, 화면, 도구가 같은 형식과 규칙을 `core/`에서 가져다 씀
- 좋은 점: 제어부와 엔진을 PC에서 실행하고 시험할 수 있음
- 나쁜 점: Tauri의 Android 라이브러리와 빌드할 때 생성되는 activity는 Kotlin이라 APK에 Kotlin 코드가 들어감
- 나쁜 점: 화면을 그리는 WebView가 앱 프로세스 밖에서 메모리를 더 씀
- 나쁜 점: 백그라운드 동작이 Tauri가 공개하지 않은 부분(생성된 `Rust` 클래스의 `onStart`, `onStop`, `onNewIntent`)에 의존하므로, Tauri의 버전을 올릴 때마다 다시 확인해야 함
- 중립: QNN runtime을 빼고 빌드하는 옵션과 QNN header를 받는 스크립트([ADR-0003](0003-bundle-qnn-runtime.md))는 없어지고, header는 `cargo xtask setup`이 받음

### 확인 방법

- `git ls-files '*.kt' '*.java' '*.py'`의 출력이 비어 있다.
- 빌드 방법은 [빌드](../development/building.md)에, 시험 결과는 [검증 결과](../development/verification.md)에 있다.

## 선택지별 장단점

### Rust와 Tauri 2

- 좋은 점: 화면을 HTML과 CSS로 그리므로 PC의 브라우저에서도 확인할 수 있음
- 나쁜 점: Android의 새 기능을 쓰려면 JNI 호출을 직접 작성해야 함

### Kotlin과 C++ JNI 유지

- 좋은 점: Android의 API와 화면 구성 요소를 그대로 사용
- 나쁜 점: 앱과 도구가 함께 쓰는 내용을 언어마다 따로 작성

## 같이 보기

- [ADR-0011](0011-draw-screens-without-webview.md): 화면을 WebView 없이 그리고 Tauri 2를 빼, 이 기록을 대체한 결정
- [ADR-0007](0007-replace-tauri-kotlin-and-gradle.md): 이 기록에서 Android 프로젝트를 만드는 방법과 APK에 Kotlin 코드가 들어가는 것을 바꾼 결정
