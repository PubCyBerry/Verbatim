---
type: Guide
title: 빌드
description: 빌드에 필요한 것, 명령, 모델로 하는 시험, APK를 묶는 순서, 서명 키
---

# 빌드

앱을 빌드하고 PC에서 시험하는 방법을 설명합니다.

필요한 것은 다음과 같습니다.

| 항목 | 내용 |
|---|---|
| Rust | [rustup](https://rustup.rs). 버전과 target은 `rust-toolchain.toml`에 있고 `cargo`를 처음 실행할 때 설치됨 |
| JDK | 17. APK에 서명하는 데 필요. `JAVA_HOME`에 경로 지정 |
| Android SDK | Platform 36, Build-Tools 36.0.0, NDK 28.2.13676358. `ANDROID_HOME`과 `NDK_HOME`에 경로 지정. 지정하지 않으면 `.toolchain/android-sdk`에서 찾음 |
| PC용 C 컴파일러 | xtask와 시험을 빌드하는 데 필요. Windows는 Visual Studio의 MSVC, Linux는 gcc나 clang |
| Linux에서 더 필요한 것 | libclang |

```bash
cargo xtask setup         # 빌드에 필요한 도구를 받음
cargo xtask setup --sdk   # 위의 일에 더해 Android SDK도 .toolchain/android-sdk에 설치(Windows). 설치하면 SDK의 license에 동의하는 것
cargo xtask apk           # target/apk/verbatim-<버전>-release.apk
```

| 명령 | 역할 |
|---|---|
| `cargo xtask apk x86_64` | 에뮬레이터에서 시험할 APK 빌드. 배포하는 APK에는 arm64-v8a만 넣음 |
| `VERBATIM_LABEL=<이름> cargo xtask apk` | 시험판 빌드. adb로 [기록을 꺼내는](autotest.md) `.Export`가 들어감. 공개하는 APK는 이 환경 변수 없이 만듦 |
| `cargo xtask windows` | Windows에서 `target/windows/verbatim-<버전>-windows-x64.zip` 빌드. C 런타임을 실행 파일에 넣음 |
| `cargo xtask model <id>...` | 모델을 `models/`에 받기. id는 [자동 시험](autotest.md)의 `--es model` 값과 같음 |
| `cargo xtask preview` | 앱의 화면(`screen/`)을 PC의 Chrome에서 열기. 사용법은 [tools/preview/README.md](../../tools/preview/README.md) |
| `cargo run -p verbatim-app -- autotest=ko-10s model=nano-q8_0` | PC에서 창 없이 [자동 시험](autotest.md)을 실행하고, 끝나면 종료. 값은 `이름=값`으로 주고, `models/`의 모델을 씀. 마이크는 없음 |
| `cargo test --workspace` | 모델 파일이 필요 없는 시험 |
| `cargo test --release -p verbatim-engine -p verbatim-app -- --ignored --test-threads 1` | `models/`의 모델 파일로 전사하는 시험 |
| `cargo test --release -p verbatim-nn --test reference -- --ignored --test-threads 1` | `nn/`으로 계산한 Cohere Transcribe 2의 중간값과 글을 `models/nn-ref/`의 기준값과 비교하는 시험. 기준값은 transcribe.cpp의 결과이고, 없으면 실패함. 새로 만들려면 transcribe.cpp를 지우기 전의 커밋이 필요함 |
| `bash scripts/shaders.sh --check` | `nn/src/gpu/shaders/`의 HLSL을 다시 컴파일해 저장소의 DXIL과 같은지 보는 검사. `--check`를 빼면 DXIL을 새로 만듦. Windows의 Git Bash와 스크립트에 적힌 버전의 Windows SDK 필요 |
| `cargo test --release -p verbatim-nn --test qwen -- --ignored --test-threads 1` | Qwen3-ASR로 같은 비교를 하는 시험 |
| `cargo test --release -p verbatim-nn --test bundle -- --ignored --test-threads 1` | 언어 모델 네 개를 받은 GGUF로 열 때와 바꾼 파일로 열 때의 답이 같은지 확인하는 시험. 모델 파일이 `models/`에 있어야 함 |
| `cargo test --release -p verbatim-nn --test chat -- --ignored --test-threads 1` | 언어 모델의 대화 형식이 공식 형식과 같은 토큰이 되는지, 초안이나 도중에 멈춘 것이 답을 바꾸지 않는지, 고르는 토큰이 transformers와 같은지 확인하는 시험. 저장해 둔 지시문의 상태로 시작해도 답이 같은지도 봄. `models/`에 언어 모델 네 개의 GGUF가, `models/nn-ref/`에 기준값이 있어야 함 |
| `cargo test --release -p verbatim-nn --test lfm3 -- --ignored --test-threads 1` | LFM3에 토큰을 넣는 순서나 앞의 질문이 결과를 바꾸지 않는지 확인하는 시험. 모델 파일이 `models/lfm3/`에 있어야 함 |
| `cargo test --release -p verbatim-nn --test gemma4 -- --ignored --test-threads 1` | Gemma 4 E2B로 같은 것을 확인하고, 대화를 토큰으로 바꾼 결과를 원본과 비교하는 시험. 모델 파일이 `models/gemma-4-E2B-gguf/`에 있어야 함 |
| `cargo test --release -p verbatim-nn --test raon1 -- --ignored --test-threads 1` | Raon-1 nano의 답과, 대화를 토큰으로 바꾼 결과를 제작사의 구현과 비교하는 시험. 모델 파일이 `models/raon-1-nano-gguf/`에, 기준값이 `models/npu-raon1-ref/`에 있어야 함 |
| `cargo test --release -p verbatim-nn --test whisper -- --ignored --test-threads 1` | Whisper로 `reference`와 같은 비교를 하는 시험. 기준값은 `models/nn-ref/whisper/`에 있음 |
| `cargo test --release -p verbatim-nn --test tiny -- --ignored` | TinyASR의 음성 특징, encoder의 출력, 토큰을 원래 구현의 것과 비교하는 시험. 기준값과 압축을 푼 모델 파일이 `models/tiny-ref/`에 있어야 함 |
| `cargo test --release -p verbatim-nn --test diar -- --ignored` | 화자 구분을 `models/nn-ref/diar/`의 기준값과 비교하는 시험. 기준값은 다시 만들 수 없음 |

`cargo xtask apk`은 다음 순서로 빌드합니다.

```mermaid
flowchart LR
    app["app, screen, core, engine, nn<br/>Rust -> libverbatim.so"] --> zip["묶기"]
    class["xtask/src/class.rs<br/>-> classes.dex"] --> zip
    res["app/android<br/>aapt2 -> 리소스"] --> zip
    qnn["QNN 라이브러리<br/>Maven"] --> zip
    zip --> sign["서명<br/>target/apk"]
```

저장소와 APK에는 Java와 Kotlin 코드가 없습니다. activity와 서비스처럼 Android가 이름으로 찾아 쓰는 클래스는 `xtask/src/class.rs`의 표에 있고, xtask가 이 표로 DEX를 직접 만듭니다. 메서드의 내용은 Rust 함수(`app/src/platform/android/`)입니다. 이유와 범위는 [Tauri의 Kotlin 클래스를 직접 쓴 DEX로 대체하고 Gradle 제거](../decisions/0007-replace-tauri-kotlin-and-gradle.md)에 있습니다.

NPU 실행 코드는 Qualcomm의 QNN C API header에서 Rust 정의를 만들어 컴파일합니다. header는 Qualcomm의 license를 따르는 파일이라 저장소에 두지 않고, `setup`이 Qualcomm AI Runtime SDK의 압축 파일에서 header 부분(2.5 MB)만 받아 `.toolchain/qnn/include`에 둡니다. 실행 중에 쓰는 QNN 라이브러리는 `cargo xtask apk`이 Maven에서 받습니다.

버전은 저장소 루트의 `version.txt`에서 읽습니다.

release APK의 서명 키는 `.signing/signing.properties`로 지정합니다. 이 파일이 없으면 시험용 키로 서명합니다. `.signing/`은 저장소에 올리지 않습니다.

```properties
storeFile=verbatim.keystore
storePassword=...
keyAlias=...
keyPassword=...
```
