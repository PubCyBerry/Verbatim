# Verbatim

Galaxy S25에서 Cohere Transcribe 2를 온디바이스로 실행하는 받아쓰기 데모 앱입니다. 마이크 입력을 Silero VAD로 구간 분할하고, 구간마다 transcribe.cpp로 전사해 화면에 이어 붙입니다. 음성은 기기 밖으로 나가지 않으며, 네트워크는 모델 파일을 처음 받을 때만 씁니다.

| 말하는 중 (중간 결과) | 구간 확정 후 (최종 결과) |
|---|---|
| <img src="docs/screen-streaming.png" width="300"> | <img src="docs/screen-final.png" width="300"> |

화면은 x86_64 에뮬레이터에서 내장 샘플 음성을 재생해 얻은 것입니다.

## 처리 과정

```mermaid
flowchart LR
    mic["마이크<br/>16 kHz mono float"] --> vad["Silero VAD v6.2<br/>32 ms 프레임마다 음성 확률"]
    vad --> seg["VadSegmenter<br/>구간 분할"]
    seg -- "구간이 열려 있는 동안<br/>600 ms 간격" --> partial["중간 결과 요청<br/>구간 시작부터 현재까지"]
    seg -- "침묵 600 ms" --> final["최종 결과 요청<br/>닫힌 구간 전체"]
    partial --> asr["AsrWorker (스레드 1개)<br/>transcribe.cpp + Cohere Transcribe 2 GGUF"]
    final --> asr
    asr --> text["TranscriptBuilder<br/>본문 조립, 음성 명령"]
    text --> ui["Compose 화면"]
```

Cohere Transcribe 2는 native streaming을 지원하지 않고 VAD로 나눈 구간 단위 처리를 권장합니다. 그래서 구간이 열려 있는 동안에는 지금까지 쌓인 음성을 반복해서 전사해 중간 결과를 보여 주고, VAD가 구간을 닫으면 그 구간 전체를 전사해 최종 결과로 확정합니다. 최종 결과 요청이 들어오면 실행 중이던 중간 결과 전사는 중단됩니다.

| 단계 | 구현 | 기본값 |
|---|---|---|
| 입력 | `AudioRecord`, `VOICE_RECOGNITION` | 16 kHz mono float, 512 샘플 단위 |
| VAD | Silero VAD v6.2 GGUF (APK 내장, 1.2 MB) | 음성 시작 0.5 이상, 침묵 0.35 미만 |
| 구간 분할 | `VadSegmenter.kt` | 침묵 600 ms에서 닫음, 앞 250 ms와 뒤 200 ms 덧붙임, 250 ms 미만 발화는 버림 |
| 긴 발화 | `VadSegmenter.kt` | 15초부터 필요한 침묵 길이를 점차 줄여 30초에는 150 ms, 30초에서 강제 분할 |
| 전사 | transcribe.cpp v0.6.0 (ggml, CPU) | Q8_0, 6스레드(8코어 기기), clean 모드, 한국어 |
| 모델 준비 | `ModelStore.kt` | 이어 받기, SHA-256 검증, 로드 직후 무음 1초 전사로 가중치 미리 읽기 |

## 링크 분석과 반영 내용

| 링크 | 내용 | 앱에 반영한 것 |
|---|---|---|
| [CohereLabs/cohere-transcribe-2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) | 2B 파라미터 음성 인식 모델(Apache-2.0). FastConformer encoder 48층 + Transformer decoder 8층, 14개 언어, 16 kHz mono, 한 번에 35초까지 처리. verbatim과 clean 두 가지 transcript mode. native streaming, 자유 프롬프트, 화자 분리는 없음. 4초 미만 음성은 언어 자동 감지 오류가 늘어남 | 전사 모델, clean/verbatim 선택, 언어 선택(기본 한국어, 자동 감지 가능), VAD 구간 분할 방식, 구간 최대 길이 30초 |
| [YouTube _vME_ky2FFA](https://youtu.be/_vME_ky2FFA) | "I Rebuilt Wispr Flow for Free". Windows용 받아쓰기 앱 Voxa 소개. 저장소는 [bennettc1213/voxa](https://github.com/bennettc1213/voxa) (Electron, 음성을 Groq의 Whisper와 LLM에 보내 전사하고 다듬음) | 누르는 동안 받아쓰기와 계속 받아쓰기, 간투어 정리(LLM 대신 모델의 clean 모드), "new line"과 "scratch that" 같은 음성 명령 |
| [VoxaAI/voxa](https://github.com/VoxaAI/voxa) | Alexa와 Google Assistant 음성 앱을 만드는 Node.js 프레임워크. 영상의 받아쓰기 앱과 이름만 같음 | 없음 |

Voxa의 command mode, styles, dictionary, snippets는 LLM이 필요해 넣지 않았습니다.

## 런타임 선택

| 후보 | 판단 |
|---|---|
| **transcribe.cpp v0.6.0** (ggml, C API) | 채택. 모델 카드에 등재된 런타임, clean 모드와 언어 자동 감지 지원, Silero VAD 포함, mmap 로드. Android 바인딩이 없어 NDK 빌드와 JNI 래퍼(`verbatim_jni.cpp`)를 직접 작성 |
| sherpa-onnx + 비공식 ONNX int8 변환 | 변환본이 비공식이고 언어 지정이 필수 |
| LiteRT-LM 패키지 | 영어 전용 패키징 |
| ONNX + QNN(NPU) | 공개된 변환본이 Snapdragon X Elite와 SM8650용이라 S25(SM8750)와 맞지 않음 |

arm64 빌드는 `-march=armv8.2-a+dotprod+fp16`으로 컴파일합니다. i8mm은 켜지 않았습니다. ggml이 i8mm을 감지하면 Q8_0에서 더 빠른 tinyBLAS 경로를 컴파일에서 제외하기 때문입니다.

## 모델

| 모델 | 파일 크기 | 용도 |
|---|---|---|
| Cohere Transcribe 2 Q8_0 | 2.35 GB | 기본값. ARM CPU에서 Q4_K_M보다 빠름 |
| Cohere Transcribe 2 Q4_K_M | 1.40 GB | 저장 공간과 메모리가 부족할 때 |
| Cohere Transcribe 2 Nano Q8_0 | 528 MB | 450M 모델. 속도와 정확도 비교용 |

모두 [handy-computer](https://huggingface.co/handy-computer)가 공개한 GGUF 변환본입니다. 변환본 저장소는 Apple M1 CPU 4스레드에서 Q8_0이 실시간의 7.27배, Q4_K_M이 4.32배라고 밝히고 있습니다.

## 빌드

필요한 것: JDK 17, Android SDK Platform 36, NDK 28.2.13676358, CMake 3.31.6.

```powershell
pwsh scripts/setup.ps1              # transcribe.cpp 소스 받기, local.properties 작성
pwsh scripts/setup.ps1 -InstallSdk  # Android SDK가 없을 때. .toolchain/android-sdk에 설치
.\gradlew.bat :app:assembleRelease  # app\build\outputs\apk\release\app-release.apk
```

APK 하나에 arm64-v8a(S25)와 x86_64(에뮬레이터) 라이브러리가 함께 들어 있습니다. release APK도 debug 키로 서명되어 바로 설치할 수 있습니다. 네이티브 컴파일의 동시 작업 수는 `-Pverbatim.nativeJobs=6`처럼 제한할 수 있습니다.

## 설치와 모델 준비

```powershell
$adb = ".toolchain\android-sdk\platform-tools\adb.exe"
& $adb install -r app\build\outputs\apk\release\app-release.apk
```

모델을 넣는 방법은 세 가지입니다.

| 방법 | 절차 |
|---|---|
| 앱에서 받기 | 오른쪽 위 모델 아이콘, 원하는 모델의 "받기". Wi-Fi 권장. 중단되면 "이어 받기" |
| adb로 복사 | 앱을 한 번 실행한 뒤 `adb push models\cohere-transcribe-2.0-Q8_0.gguf /sdcard/Android/data/dev.verbatim.demo/files/models/`, 앱 재실행 |
| 파일에서 가져오기 | 기기에 옮겨 둔 GGUF 파일을 모델 화면에서 선택 |

PC에 모델만 받으려면 `pwsh scripts/setup.ps1 -Model Q8_0`을 실행합니다. 선택한 모델 파일이 기기에 없으면 앱은 기기에 있는 다른 모델을 엽니다.

## 사용 방법

| 조작 | 동작 |
|---|---|
| 마이크 버튼 짧게 누르기 | 계속 받아쓰기. 다시 누르면 멈춤 |
| 마이크 버튼 길게 누르기 | 누르는 동안만 받아쓰기 |
| 언어 칩 | 14개 언어 또는 자동 감지 |
| clean / verbatim 칩 | 간투어와 반복을 지운 문장 / 들리는 그대로 |
| 재생 아이콘 | 내장 샘플 음성을 마이크 대신 흘려보냄 |
| 휴지통, 복사, 공유 아이콘 | 본문 지우기, 클립보드 복사, 다른 앱으로 보내기 |
| 설정 아이콘 | 중간 결과 표시, 음성 명령, VAD 임계값, 침묵 길이, CPU 스레드 수 |

음성 명령은 한 구간에 해당 문구만 말했을 때 동작합니다.

| 문구 | 동작 |
|---|---|
| 줄바꿈, 새 줄, 다음 줄, new line | 줄바꿈 |
| 새 문단, 문단 바꿈, new paragraph | 빈 줄을 두고 새 문단 |
| 방금 거 지워, 마지막 문장 지워, scratch that, delete that | 마지막 구간 삭제 |

화면 아래 목록에는 구간별 음성 길이, 처리 시간, RTF(처리 시간 / 음성 길이)가 표시됩니다.

## 자동 시험

기기를 USB로 연결한 상태에서 내장 샘플 음성을 받아쓰기 과정 전체에 통과시키고 결과를 logcat으로 확인합니다.

```powershell
& $adb shell am start -n dev.verbatim.demo/.MainActivity --es autotest ko-26s
& $adb logcat -s Verbatim:*
```

| extra | 값 |
|---|---|
| `--es autotest` | `ko-10s`, `ko-26s`, `en-26s` |
| `--es model` | `2b-q8_0`, `2b-q4_k_m`, `nano-q8_0` |
| `--es language` | 언어 코드 또는 `auto` |
| `--ei threads` | CPU 스레드 수 |
| `--ez clean`, `--ez partials` | clean 모드, 중간 결과 표시 |
| `--ez realtime` | `false`면 음성을 실제 속도로 기다리지 않고 한꺼번에 넣음(속도 측정용) |

`AUTOTEST_RESULT` 줄에 구간 수, 음성 길이, 처리 시간, RTF가 찍힙니다. S25의 실제 속도는 이 명령으로 잴 수 있습니다.

## 검증 결과

| 항목 | 방법 | 결과 |
|---|---|---|
| 단위 테스트 | `.\gradlew.bat :app:testDebugUnitTest` (구간 분할 14, 본문과 음성 명령 8, 오디오 8) | 30개 통과 |
| lint | `.\gradlew.bat :app:lintDebug` | 오류 0, 경고 14(대부분 더 새 버전 안내) |
| arm64-v8a, x86_64 빌드 | NDK 28.2로 debug와 release APK 생성 | 성공 |
| 앱 전체 동작 | Android 15 x86_64 에뮬레이터에 release APK 설치 후 자동 시험 | 아래 표 |
| 모델 받기 | 에뮬레이터에서 Nano 모델 받기, 취소, 이어 받기 | SHA-256 검증까지 통과 |
| 파일에서 가져오기 | 에뮬레이터의 Download 폴더에 둔 Nano 모델 선택 | SHA-256 검증까지 통과 |
| 모델 전환과 삭제 | 에뮬레이터에서 다른 모델 "사용", 사용 중인 모델 "삭제" | 엔진 다시 열림, 삭제 후 남은 모델로 자동 전환 |
| 마이크 입력 | 에뮬레이터에서 짧게 누르기와 길게 누르기 | 녹음 세션 열림(에뮬레이터 마이크는 무음이라 전사 내용은 없음) |
| arm64 코드 경로 | 앱과 같은 NDK와 컴파일 플래그로 만든 `transcribe-cli`를 Docker arm64 에뮬레이션에서 실행(Q8_0, 한국어 10초) | PC와 같은 전사 결과 |

에뮬레이터 자동 시험 결과입니다(Xeon W-2245 호스트, 에뮬레이터 6코어, 4스레드, AVX2).

| 샘플 | 모델과 설정 | 구간 수 | 음성 길이 | 처리 시간 | RTF | 전사 결과 |
|---|---|---|---|---|---|---|
| 한국어 10초 | Q8_0, ko, clean | 1 | 4.7초 | 2.7~3.0초 | 0.58~0.64 | 에어로스미스는 투어 콘서트에 남아 있는 공연들을 취소했다. |
| 한국어 10초 | Q8_0, 자동 감지, verbatim | 1 | 4.7초 | 2.5초 | 0.54 | 위와 같음 |
| 한국어 10초 | Q4_K_M, ko, clean, 중간 결과 끔 | 1 | 4.7초 | 1.8초 | 0.37 | 위와 같음 |
| 한국어 26초 | Q8_0, ko, clean | 1 | 21.5초 | 7.5~10.7초 | 0.35~0.50 | 미국 지질조사국 천문지질학팀 및 아리조나주 플래그스태프의 노던 아리조나 대학 소속인 글렌 쿠싱은 이러한 열적 거동은 일정한 온도를 유지하는 지구의 큰 동굴만큼 안정적이지는 않지만 지표면의 깊은 구멍에 일치한다고 말했습니다. |
| 한국어 26초 | Nano Q8_0, ko, clean | 1 | 21.5초 | 2.9초 | 0.13 | "지표면의"를 "깊이면의"로 틀림. 나머지는 위와 같음 |
| English 26초 | Q8_0, en, clean | 3 | 22.1초 | 10.5초 | 0.48 | 본문 두 문장은 모델 저장소에 실린 transformers 출력과 같음. 끝의 출처 표기 "Oravec 2002"는 따로 떨어진 짧은 구간 2개가 되어 "Proactive. 2002."로 전사 |

FLEURS 정답과 비교하면 한국어 10초는 "콘서트의 남아있는"이 "콘서트에 남아 있는"으로, 한국어 26초는 정답에 병기된 영문 표기(united states geological survey, glen cushing)를 빼면 띄어쓰기만 다릅니다. English 26초는 "others' writings as well as outline their own perspectives"가 "others, writing as well outline with their perspectives"로 전사됐습니다. 에뮬레이터의 RTF는 x86 가상 CPU 기준이므로 S25의 속도를 나타내지 않습니다.

### 검증하지 못한 것

- Galaxy S25 실기기 실행. 이 PC에 기기가 연결되어 있지 않았습니다. 실기기에서의 속도, 발열, 메모리 사용량은 측정값이 없습니다.
- 실제 목소리로 하는 마이크 받아쓰기와 음성 명령 인식. 음성 명령은 문구 판정 규칙만 단위 테스트로 확인했습니다.
- `scripts/setup.ps1 -InstallSdk`의 최초 설치. 같은 명령을 손으로 실행해 SDK를 설치했고, 스크립트는 이미 설치된 상태에서만 실행해 봤습니다.

## 제한 사항

- 중간 결과는 구간 시작부터 다시 전사하므로 말이 길어질수록 갱신이 늦어지고, 말하는 동안 CPU를 계속 씁니다. 발열이 문제가 되면 설정에서 중간 결과 표시를 끕니다.
- 쉬지 않고 30초 넘게 말하면 구간이 강제로 나뉘고, 나뉜 자리에 문장 부호가 잘못 들어갈 수 있습니다.
- 짧은 구간은 정확도가 떨어집니다. 언어 자동 감지는 4초 미만에서 오류가 늘어나므로 언어를 지정해 쓰는 것을 권장합니다.
- 화면이 가려지면 마이크 받아쓰기를 멈춥니다. 다른 앱의 입력란에 직접 입력하는 기능(키보드, 접근성 서비스)은 없습니다.
- 모델 받기에 foreground service를 쓰지 않으므로 앱을 화면에 둔 채로 받아야 합니다.
- GPU(Vulkan)와 NPU는 쓰지 않습니다.

## 프로젝트 구조

| 경로 | 내용 |
|---|---|
| `app/src/main/cpp/` | transcribe.cpp를 빌드하는 CMake 설정과 JNI 래퍼 |
| `app/src/main/java/dev/verbatim/demo/engine/` | `AsrEngine`, `VadEngine` (JNI 호출) |
| `.../vad/`, `.../audio/` | 구간 분할, 오디오 버퍼, 마이크와 WAV 입력 |
| `.../pipeline/` | `DictationSession`(VAD와 구간 처리), `AsrWorker`(전사 대기열) |
| `.../text/` | 본문 조립과 음성 명령 |
| `.../model/` | 모델 목록, 받기, 검증 |
| `.../ui/` | Compose 화면, ViewModel, 설정 |
| `app/src/main/assets/` | Silero VAD GGUF, 샘플 음성 |
| `scripts/setup.ps1` | 빌드 준비 스크립트 |
| `third_party/`, `.toolchain/`, `models/` | 내려받은 소스, SDK, 모델(git 제외) |

## 라이선스와 출처

| 구성 요소 | 라이선스 | 출처 |
|---|---|---|
| Cohere Transcribe 2 가중치 | Apache-2.0 | CohereLabs/cohere-transcribe-2.0, GGUF 변환 handy-computer |
| transcribe.cpp, ggml | MIT | handy-computer/transcribe.cpp v0.6.0 (`fcdf11c`) |
| Silero VAD v6.2 | MIT | snakers4/silero-vad, GGUF 변환 handy-computer |
| 샘플 음성 | CC BY 4.0 | Google FLEURS test split (모델 저장소의 예제 클립) |
| 아이콘 | Apache-2.0 | Material Icons |
