---
type: Decision
title: Tauri의 Kotlin 클래스를 직접 쓴 DEX로 대체하고 Gradle 제거
description: wry와 tauri가 이름으로 찾는 Kotlin 클래스를 native 메서드만 있는 클래스로 대신하고 APK를 xtask가 직접 묶기로 한 결정과 그 범위
status: accepted
date: 2026-12-23
tags: [tauri, android, build]
---

# Tauri의 Kotlin 클래스를 직접 쓴 DEX로 대체하고 Gradle 제거

## 맥락과 문제

[ADR-0004](0004-rewrite-in-rust-with-tauri.md)에 따라 저장소에는 Java와 Kotlin 코드가 없다.
그러나 빌드할 때 Tauri가 activity와 WebView를 다루는 Kotlin 소스를 만들고 Gradle이 컴파일하므로, APK에는 그 코드와 함께 Kotlin 표준 라이브러리, AndroidX, Material 라이브러리가 들어간다.
사용자는 Java와 Kotlin을 쓰지 않는 원칙을 빌드 결과에도 적용하기로 했다.

## 결정 요인

- APK의 DEX에 이 저장소가 만든 클래스만 있음
- Tauri 2의 Rust 코드를 고치지 않고 그대로 사용
- 앱의 동작이 달라지지 않음
- 빌드 시간과 APK의 크기

## 검토한 선택지

- 같은 이름의 클래스를 직접 만들어 대신함
- wry, tao, tauri의 소스를 patch로 고침
- Tauri를 쓰지 않고 WebView를 직접 다룸

## 결정

고른 선택지: "같은 이름의 클래스를 직접 만들어 대신함". 이유: wry, tao, tauri의 Rust 코드는 클래스와 메서드를 실행 중에 이름과 형식으로 찾으므로, 이름과 형식이 같으면 crate의 소스를 고치지 않아도 된다.

| 부분 | 방법 |
| --- | --- |
| 클래스의 목록 | `xtask/src/class.rs`의 표. 앱이 쓰는 메서드만 있음 |
| DEX | `xtask/src/dex.rs`가 직접 작성. 클래스 파일과 `d8`을 거치지 않음 |
| 메서드의 내용 | Rust 함수(`app/src/platform/android/activity.rs`) |
| 화면이 앱에 보내는 메시지 | AndroidX의 WebMessageListener 대신 WebView의 `addJavascriptInterface` |
| Tauri의 초기화 스크립트 | AndroidX의 document start script 대신 wry가 HTML에 넣음 |
| 뒤로 가기 | `OnBackInvokedCallback`이 받아 `Event::Back`으로 화면에 전달 |
| 테마 | 시스템의 `Theme.Material` |
| APK | xtask가 cargo로 라이브러리를 만들고, `aapt2`로 리소스를 만들고, zip으로 묶어 `apksigner`로 서명 |
| QNN 라이브러리 | xtask가 Maven에서 받아 SHA-256을 확인 |

### 결과

- 좋은 점: APK에서 Kotlin 표준 라이브러리, AndroidX, Material이 없어짐
- 좋은 점: 빌드에 Gradle과 tauri-cli가 필요 없음
- 나쁜 점: wry와 tauri가 공개하지 않은 약속에 의존하므로, 버전을 올릴 때마다 두 crate의 Kotlin 소스에서 달라진 것을 확인해야 함
- 나쁜 점: 앱이 쓰지 않는 Tauri의 기능(쿠키, 경로 plugin, 스크립트의 실행 결과, 새 activity 열기, 파일 고르기 등)과 `localStorage`는 부르면 실패함
- 나쁜 점: 메시지를 받는 WebView의 함수가 끝날 때까지 화면의 JavaScript가 멈추므로, 받은 메시지는 다른 스레드에서 처리해야 함
- 중립: `apksigner`가 Java 프로그램이라 빌드하는 PC에는 JDK가 필요함

### 확인 방법

- `dexdump`로 본 `classes.dex`의 클래스가 `xtask/src/class.rs`의 표와 같다.
- `cargo xtask apk`이 Gradle 없이 끝난다.
- Tauri의 버전을 올리면 [README](../../README.md#자동-시험)의 자동 시험과 함께 화면 표시, 뒤로 가기, 백그라운드 받아쓰기, 최근 앱에서 지운 뒤 다시 열기를 확인한다.

## 선택지별 장단점

### wry, tao, tauri의 소스를 patch로 고침

- 좋은 점: 필요 없는 JNI 호출까지 없앨 수 있음
- 나쁜 점: 버전을 올릴 때마다 세 crate의 patch를 다시 맞춰야 함

### Tauri를 쓰지 않고 WebView를 직접 다룸

- 좋은 점: 공개되지 않은 약속에 의존하지 않음
- 나쁜 점: Tauri 2를 쓰기로 한 결정과 맞지 않고, PC에서 실행하는 창과 메시지 형식을 새로 만들어야 함

## 같이 보기

- [ADR-0003](0003-bundle-qnn-runtime.md)
- [ADR-0004](0004-rewrite-in-rust-with-tauri.md)
- [ADR-0011](0011-draw-screens-without-webview.md): Tauri 2를 빼, 이 기록에서 wry와 tauri가 찾는 클래스와 WebView를 다루는 부분을 없앤 결정. DEX를 직접 쓰고 Gradle 없이 묶는 것은 그대로임
