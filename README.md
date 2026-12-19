# Verbatim

Galaxy S25에서 음성 인식 모델을 온디바이스로 실행하는 받아쓰기 데모 앱입니다. 마이크 입력을 Silero VAD로 구간 분할하고, 구간마다 transcribe.cpp로 전사해 화면에 이어 붙입니다. 기본 모델은 Cohere Transcribe 2이고, 비교용으로 Qwen3-ASR과 Whisper large-v3-turbo를 받아 쓸 수 있습니다. 음성은 기기 밖으로 나가지 않으며, 네트워크는 모델 파일을 받을 때만 씁니다.

| 말하는 중 | 구간 확정 후 | 모델 목록 | 설정 |
|---|---|---|---|
| <img src="docs/screen-speaking.png" width="200"> | <img src="docs/screen-done.png" width="200"> | <img src="docs/screen-models.png" width="200"> | <img src="docs/screen-settings.png" width="200"> |

화면은 x86_64 에뮬레이터에서 내장 샘플 음성을 재생해 얻은 것입니다.

## 설치

[Releases](https://github.com/PubCyBerry/Verbatim/releases/latest)에서 `verbatim-<버전>-release.apk`를 받아 설치합니다. APK 하나에 arm64-v8a(S25)와 x86_64(에뮬레이터) 라이브러리가 함께 들어 있습니다. 모든 버전을 같은 키로 서명하므로 이전 버전 위에 그대로 설치됩니다.

모델은 앱에서 받습니다. 화면 위쪽의 모델 카드를 눌러 모델 목록을 열고 원하는 모델의 "받기"를 누릅니다. 받기가 중단되면 같은 자리의 "이어 받기"로 나머지를 받습니다.

## 처리 과정

```mermaid
flowchart LR
    mic["마이크<br/>16 kHz mono float"] --> gain["AutoGain<br/>작은 입력 증폭"]
    gain --> vad["Silero VAD v6.2<br/>32 ms 프레임마다 음성 확률"]
    vad --> seg["VadSegmenter<br/>구간 분할"]
    seg -- "구간이 열려 있는 동안<br/>600 ms 간격" --> partial["중간 결과 요청<br/>열린 구간의 시작부터 현재까지"]
    seg -- "침묵 600 ms" --> final["최종 결과 요청<br/>닫힌 구간 전체"]
    partial --> asr["AsrWorker (스레드 1개)<br/>transcribe.cpp + GGUF 모델"]
    final --> asr
    asr --> text["TranscriptBuilder<br/>본문 조립"]
    text --> ui["Compose 화면"]
```

앱에 넣은 모델은 native streaming을 지원하지 않습니다. 그래서 구간이 열려 있는 동안에는 그 구간 하나를 시작부터 현재까지 반복해서 전사해 중간 결과를 보여 주고, VAD가 구간을 닫으면 그 구간 전체를 전사해 최종 결과로 확정합니다. 확정된 구간은 다시 전사하지 않습니다. 최종 결과 요청이 들어오면 실행 중이던 중간 결과 전사는 중단됩니다.

| 단계 | 구현 | 기본값 |
|---|---|---|
| 입력 | `AudioRecord`, `VOICE_RECOGNITION` | 16 kHz mono float, 512 샘플(32 ms) 단위 |
| 자동 증폭 | `AutoGain.kt` | 최근 peak가 0.5가 되도록 1배에서 31.6배(+30 dB) 사이로 증폭, peak 추적 반감기 3초 |
| VAD | Silero VAD v6.2 GGUF (APK 내장, 1.2 MB) | 음성 확률 0.4 이상에서 음성 시작, 0.25 미만이면 침묵 |
| 구간 분할 | `VadSegmenter.kt` | 침묵 600 ms에서 닫음, 앞 250 ms와 뒤 200 ms 덧붙임, 250 ms 미만 발화는 버림 |
| 긴 발화 | `VadSegmenter.kt` | 15초부터 필요한 침묵 길이를 점차 줄여 30초에는 150 ms, 30초에서 강제 분할 |
| 전사 | transcribe.cpp v0.6.0 (ggml, CPU) | Cohere Transcribe 2 Q8_0, 6스레드(8코어 기기), clean 모드, 한국어 |
| 모델 준비 | `ModelStore.kt` | 이어 받기, SHA-256 검증, 모델을 열 때 파일을 미리 읽어 첫 전사 지연 방지 |

## 작은 소리 처리

`VOICE_RECOGNITION` 입력은 증폭 없이 들어오므로 조용히 말하면 peak가 -50 dBFS 아래로 내려가고, Silero VAD는 이 크기에서 음성을 놓칩니다. 그래서 VAD와 전사 모델에 넣기 전에 입력을 최대 +30 dB까지 증폭합니다. 증폭량은 발화의 첫 조각에서 정해지고 발화가 이어지는 동안에는 거의 바뀌지 않습니다.

아래는 샘플 음성 3개의 크기를 바꿔 가며 PC에서 잰 VAD 검출률입니다. 검출률은 충분히 큰 입력에서 음성으로 판정된 프레임 가운데 해당 크기에서도 음성으로 판정된 비율이고, 범위는 샘플 3개의 최솟값과 최댓값입니다.

| 입력 peak | 더한 잡음 | 증폭 없음 | 자동 증폭 |
|---|---|---|---|
| -33 dBFS (샘플 원본) | 없음 | 97~100% | 100% |
| -43 dBFS | 없음 | 94~98% | 100% |
| -53 dBFS | 없음 | 55~93% | 99~100% |
| -63 dBFS | 없음 | 0~42% | 97~100% |
| -53 dBFS | -75 dBFS | 13~64% | 98~100% |
| -63 dBFS | -75 dBFS | 0% | 89~96% |

듣는 동안 화면 아래에 입력 크기(dB), 증폭량, VAD의 음성 확률이 표시되고, 최근 3.8초의 입력 크기가 막대로 그려집니다. VAD가 음성으로 판정한 구간의 막대는 색이 다릅니다.

## 링크 분석과 반영 내용

| 링크 | 내용 | 앱에 반영한 것 |
|---|---|---|
| [CohereLabs/cohere-transcribe-2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) | 2B 파라미터 음성 인식 모델(Apache-2.0). FastConformer encoder 48층 + Transformer decoder 8층, 14개 언어, 16 kHz mono, 한 번에 35초까지 처리. verbatim과 clean 두 가지 transcript mode. native streaming, 자유 프롬프트, 화자 분리는 없음. 4초 미만 음성은 언어 자동 감지 오류가 늘어남 | 기본 전사 모델, clean/verbatim 선택, 언어 선택(기본 한국어, 자동 감지 가능), VAD 구간 분할 방식, 구간 최대 길이 30초 |
| [YouTube _vME_ky2FFA](https://youtu.be/_vME_ky2FFA) | "I Rebuilt Wispr Flow for Free". Windows용 받아쓰기 앱 Voxa 소개. 저장소는 [bennettc1213/voxa](https://github.com/bennettc1213/voxa) (Electron, 음성을 Groq의 Whisper와 LLM에 보내 전사하고 다듬음) | 누르는 동안 받아쓰기와 계속 받아쓰기, 간투어 정리(LLM 대신 모델의 clean 모드) |
| [VoxaAI/voxa](https://github.com/VoxaAI/voxa) | Alexa와 Google Assistant 음성 앱을 만드는 Node.js 프레임워크. 영상의 받아쓰기 앱과 이름만 같음 | 없음 |

Voxa의 command mode, styles, dictionary, snippets는 LLM이 필요해 넣지 않았습니다.

## 런타임 선택

| 후보 | 판단 |
|---|---|
| **transcribe.cpp v0.6.0** (ggml, C API) | 채택. Cohere Transcribe 2 모델 카드에 등재된 런타임, clean 모드와 언어 자동 감지 지원, Whisper와 Qwen3-ASR도 같은 API로 실행, Silero VAD 포함, mmap 로드. Android 바인딩이 없어 NDK 빌드와 JNI 래퍼(`verbatim_jni.cpp`)를 직접 작성 |
| sherpa-onnx + 비공식 ONNX int8 변환 | 변환본이 비공식이고 언어 지정이 필수 |
| LiteRT-LM 패키지 | 영어 전용 패키징 |
| ONNX + QNN(NPU) | 공개된 변환본이 Snapdragon X Elite와 SM8650용이라 S25(SM8750)와 맞지 않음 |

arm64 빌드는 `-march=armv8.2-a+dotprod+fp16`으로 컴파일합니다. i8mm은 켜지 않았습니다. ggml이 i8mm을 감지하면 Q8_0에서 더 빠른 tinyBLAS 경로를 컴파일에서 제외하기 때문입니다.

추론은 CPU에서만 실행합니다. transcribe.cpp v0.6.0이 제공하는 백엔드는 CPU, Metal, Vulkan, CUDA, ROCm이고 이 가운데 Android에서 쓸 수 있는 GPU 경로는 Vulkan뿐입니다. 함께 들어 있는 ggml에는 OpenCL(Adreno)과 Hexagon NPU 코드가 있지만 transcribe.cpp가 빌드에 연결하지 않습니다. Vulkan 빌드는 S25 실기기에서 속도와 전사 결과를 확인하지 못해 켜지 않았습니다.

## 모델

| 모델 | 모델 크기 | 양자화 수준 | 모델 용량 | 메모리 사용량 | FLEURS en WER | FLEURS ko CER | 모델 카드 |
|---|---|---|---|---|---|---|---|
| Cohere Transcribe 2 (기본값) | 2.15B | Q8_0 | 2.35 GB | 2.62 GB | 3.27% | 4.05% | [CohereLabs/cohere-transcribe-2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) |
| Cohere Transcribe 2 | 2.15B | Q4_K_M | 1.40 GB | 1.67 GB | | | 위와 같음 |
| Cohere Transcribe 2 Nano | 456M | Q8_0 | 528 MB | 810 MB | 4.05% | 4.77% | [CohereLabs/cohere-transcribe-2.0-nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) |
| Qwen3-ASR 1.7B | 2.04B | Q8_0 | 2.19 GB | 2.96 GB | 3.23% | 4.60% | [Qwen/Qwen3-ASR-1.7B](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) |
| Qwen3-ASR 0.6B | 782M | Q8_0 | 850 MB | 1.62 GB | 4.23% | 5.82% | [Qwen/Qwen3-ASR-0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) |
| Whisper large-v3-turbo | 809M | Q8_0 | 886 MB | 1.21 GB | 4.38% | 5.24% | [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo) |

- 파일은 모두 [handy-computer](https://huggingface.co/handy-computer)가 공개한 GGUF 변환본
- 오류율은 transcribe.cpp의 `catalog/`에 실린 Q8_0 측정값
- 메모리 사용량은 Android 15 x86_64 에뮬레이터에서 한국어 26초 샘플을 전사하는 동안 앱 프로세스가 쓴 메모리의 최댓값(peak RSS)
- clean과 verbatim 전사 모드는 Cohere Transcribe 2에만 있어서 다른 모델을 쓸 때는 선택 칩이 표시되지 않음
- Whisper는 입력을 30초 창에 채워 처리하므로 짧은 구간도 처리 시간이 30초 구간과 비슷함

## 빌드

필요한 것: JDK 17, Android SDK Platform 36, NDK 28.2.13676358, CMake 3.31.6.

```powershell
pwsh scripts/setup.ps1              # transcribe.cpp 소스 받기, local.properties 작성
pwsh scripts/setup.ps1 -InstallSdk  # Android SDK가 없을 때. .toolchain/android-sdk에 설치
.\gradlew.bat :app:assembleRelease  # app\build\outputs\apk\release\app-release.apk
```

네이티브 컴파일의 동시 작업 수는 `-Pverbatim.nativeJobs=6`처럼 제한할 수 있습니다. 버전은 저장소 루트의 `version.txt`에서 읽습니다.

release APK의 서명 키는 `.signing/signing.properties`로 지정합니다. 이 파일이 없으면 debug 키로 서명합니다. `.signing/`은 저장소에 올리지 않습니다.

```properties
storeFile=verbatim.keystore
storePassword=...
keyAlias=...
keyPassword=...
```

## 릴리스

릴리스는 [release-please](https://github.com/googleapis/release-please)로 만듭니다. main에 들어가는 commit은 [Conventional Commits](https://www.conventionalcommits.org/) 형식으로 씁니다.

```mermaid
flowchart LR
    pr["PR merge<br/>feat:, fix: commit"] --> rp["release-please<br/>릴리스 PR 생성과 갱신"]
    rp --> merge["릴리스 PR merge<br/>version.txt, CHANGELOG.md 반영"]
    merge --> tag["tag와 GitHub Release 생성"]
    tag --> build["APK 빌드와 서명"]
    build --> asset["Release에 APK 첨부"]
```

| 파일 | 역할 |
|---|---|
| `.github/workflows/release-please.yml` | main에 push될 때 실행. 릴리스 PR 관리, 릴리스가 만들어지면 APK를 빌드해 첨부 |
| `.github/workflows/build.yml` | 단위 테스트와 release APK 빌드. 위 workflow와 `ci.yml`(PR 검사)이 호출 |
| `release-please-config.json`, `.release-please-manifest.json` | release-please 설정과 현재 버전 |
| `version.txt` | 앱 버전. release-please가 고침 |

릴리스 빌드는 저장소 secret `SIGNING_KEYSTORE_BASE64`(keystore 파일을 base64로 인코딩한 값)와 `SIGNING_PROPERTIES`(`signing.properties` 내용)로 서명합니다.

## 사용 방법

| 조작 | 동작 |
|---|---|
| 마이크 버튼 짧게 누르기 | 계속 받아쓰기. 다시 누르면 멈춤 |
| 마이크 버튼 길게 누르기 | 누르는 동안만 받아쓰기 |
| 모델 카드 | 모델 목록 열기. 카드에는 사용 중인 모델의 로드 시간, 평균 RTF, 메모리 사용량 표시 |
| 언어 칩 | 14개 언어 또는 자동 감지 |
| clean / verbatim 칩 | 간투어와 반복을 뺀 문장 / 들리는 그대로 (Cohere Transcribe 2를 쓸 때만 표시) |
| 재생 아이콘 | 내장 샘플 음성을 마이크 대신 흘려보냄 |
| 휴지통, 복사, 공유 아이콘 | 본문 지우기, 클립보드 복사, 다른 앱으로 보내기 |
| 설정 아이콘 | 중간 결과 표시, 작은 소리 증폭, 음성 판정 임계값, 침묵 길이, CPU 스레드 수 |

본문 아래에는 구간별 음성 길이, 처리 시간, RTF(처리 시간 / 음성 길이)가 표시됩니다.

| 설정 | 의미 |
|---|---|
| 중간 결과 표시 | 말하는 중인 구간 하나를 0.6초마다 다시 전사해 미리 보여 줌. 끄면 구간이 닫힌 뒤의 최종 결과만 표시 |
| 작은 소리 증폭 | 위 "작은 소리 처리"의 자동 증폭 |
| 음성 판정 임계값 | VAD가 32 ms마다 계산하는 음성 확률(0~1, 단위 없음)의 기준값. 낮추면 작은 소리도 음성으로 잡지만 잡음을 음성으로 잡는 일도 늘어남 |
| 구간을 닫는 침묵 길이 | 이 길이만큼 침묵이 이어지면 구간을 닫고 최종 결과를 냄 |
| CPU 스레드 수 | 전사 연산을 나눠 맡는 CPU 코어 수. 늘리면 빨라지지만 코어를 모두 쓰면 오디오 입력과 화면 처리가 밀릴 수 있음 |

## 자동 시험

기기를 USB로 연결한 상태에서 내장 샘플 음성을 받아쓰기 과정 전체에 통과시키고 결과를 logcat으로 확인합니다.

```powershell
$adb = ".toolchain\android-sdk\platform-tools\adb.exe"
& $adb shell am start -n dev.verbatim.demo/.MainActivity --es autotest ko-26s
& $adb logcat -s Verbatim:*
```

| extra | 값 |
|---|---|
| `--es autotest` | `ko-10s`, `ko-26s`, `en-26s` |
| `--es model` | `2b-q8_0`, `2b-q4_k_m`, `nano-q8_0`, `qwen3-asr-1.7b-q8_0`, `qwen3-asr-0.6b-q8_0`, `whisper-large-v3-turbo-q8_0` |
| `--es language` | 언어 코드 또는 `auto` |
| `--ei threads` | CPU 스레드 수 |
| `--ez clean`, `--ez partials`, `--ez autoGain` | clean 모드, 중간 결과 표시, 작은 소리 증폭 |
| `--ef vadThreshold` | 음성 판정 임계값 |
| `--ef gainDb`, `--ef noiseDb` | 샘플 음성의 크기를 바꾸는 값(dB)과 더할 잡음의 크기(dBFS). 작은 입력 시험용 |
| `--ez realtime` | `false`면 음성을 실제 속도로 기다리지 않고 한꺼번에 넣음(속도 측정용) |

`AUTOTEST_RESULT` 줄에 구간 수, 음성 길이, 처리 시간, RTF, 메모리 사용량이 찍힙니다. 지정한 값은 앱 설정에 저장됩니다. S25의 실제 속도는 이 명령으로 잴 수 있습니다.

## 검증 결과

| 항목 | 방법 | 결과 |
|---|---|---|
| 단위 테스트 | `.\gradlew.bat :app:testDebugUnitTest` (구간 분할 14, 자동 증폭 9, 오디오 8, 본문 4) | 35개 통과 |
| lint | `.\gradlew.bat :app:lintDebug` | 오류 0, 경고 13(대부분 더 새 버전 안내) |
| arm64-v8a, x86_64 빌드 | NDK 28.2로 release APK 생성 | 성공 |
| 앱 전체 동작 | Android 15 x86_64 에뮬레이터에 release APK 설치 후 자동 시험 | 아래 표 |
| 모델 받기 | 에뮬레이터에서 Whisper large-v3-turbo 받기 | SHA-256 검증까지 통과 |
| 다운로드 주소 | 모델 목록의 주소 6개에 HEAD 요청 | 모두 응답, 크기 일치 |
| 모델 카드 링크 | 에뮬레이터에서 모델 목록의 "모델 카드" 누르기 | 브라우저에서 해당 주소 열림 |
| 화면 | 에뮬레이터에서 메인, 모델 목록, 설정 화면 캡처 | 맨 위 그림 |
| arm64 코드 경로 | 앱과 같은 NDK와 컴파일 플래그로 만든 `transcribe-cli`를 Docker arm64 에뮬레이션에서 실행(v0.1.0 때 확인, Cohere Transcribe 2 Q8_0, 한국어 10초) | PC와 같은 전사 결과 |

에뮬레이터 자동 시험 결과입니다(Xeon W-2245 호스트, 에뮬레이터 6코어, 4스레드, AVX2). 샘플은 한국어 26초(음성 21.5초), 설정은 기본값입니다.

| 모델 | 구간 수 | 처리 시간 | RTF | 전사 결과 |
|---|---|---|---|---|
| Cohere Transcribe 2 Q8_0 | 1 | 6.6초 | 0.31 | 미국 지질조사국 천문지질학팀 및 아리조나주 플래그스태프의 노던 아리조나 대학 소속인 글렌 쿠싱은 이러한 열적 거동은 일정한 온도를 유지하는 지구의 큰 동굴만큼 안정적이지는 않지만 지표면의 깊은 구멍에 일치한다고 말했습니다. |
| Cohere Transcribe 2 Q4_K_M | 1 | 5.7초 | 0.27 | 위와 같음 |
| Cohere Transcribe 2 Nano Q8_0 | 1 | 2.4초 | 0.11 | 위와 같음 |
| Qwen3-ASR 1.7B Q8_0 | 1 | 13.8초 | 0.64 | "플래그스태프"를 "플래그스테프"로 적음. 나머지는 첫 행과 같음 |
| Qwen3-ASR 0.6B Q8_0 | 1 | 6.2초 | 0.29 | "천문 지질학팀", "플래그스테프", "대학교"로 적음. 나머지는 첫 행과 같음 |
| Whisper large-v3-turbo Q8_0 | 1 | 16.0초 | 0.74 | "플래그 스태프", "글랜 쿠싱", "지표면에"로 적음. 나머지는 첫 행과 같음 |

FLEURS 정답과 비교하면 첫 행은 정답에 병기된 영문 표기(united states geological survey, glen cushing)를 빼면 띄어쓰기만 다릅니다.

에뮬레이터의 RTF는 x86 가상 CPU 기준이므로 S25의 속도를 나타내지 않습니다.

같은 샘플의 크기를 줄여 작은 소리 증폭을 확인한 결과입니다(Cohere Transcribe 2 Q8_0, 음성 판정 임계값 0.4).

| 입력 크기 | 작은 소리 증폭 끔 | 작은 소리 증폭 켬 |
|---|---|---|
| 원본 (peak -33 dBFS) | 구간 1개, 음성 21.5초, 문장 전체 전사 | 구간 1개, 음성 21.5초, 문장 전체 전사 |
| 20 dB 줄임 (peak -53 dBFS) | 구간 2개, 음성 20.8초, 문장 전체 전사 | 구간 1개, 음성 21.5초, 문장 전체 전사 |
| 30 dB 줄임 (peak -63 dBFS) | 구간 2개, 음성 6.5초, "아리조나주 플래그스태프의 노던 아리조나 대학 소속인 글렌 쿠싱은. 물적 거동은."만 전사 | 구간 2개, 음성 21.4초, 문장 전체 전사 |

### 검증하지 못한 것

- Galaxy S25 실기기 측정. PC에 기기가 연결되어 있지 않아 이 버전의 속도, 발열, 메모리 사용량은 측정값이 없습니다. 모델 목록의 메모리 사용량은 에뮬레이터에서 잰 값입니다.
- 실제 목소리로 하는 마이크 받아쓰기. 작은 소리 증폭은 크기를 줄인 샘플 음성으로만 확인했습니다.
- GPU(Vulkan) 백엔드.
- `scripts/setup.ps1 -InstallSdk`의 최초 설치. 같은 명령을 손으로 실행해 SDK를 설치했고, 스크립트는 이미 설치된 상태에서만 실행해 봤습니다.

## 제한 사항

- 중간 결과는 구간 시작부터 다시 전사하므로 말이 길어질수록 갱신이 늦어지고, 말하는 동안 CPU를 계속 씁니다. 발열이 문제가 되면 설정에서 중간 결과 표시를 끕니다.
- 쉬지 않고 30초 넘게 말하면 구간이 강제로 나뉘고, 나뉜 자리에 문장 부호가 잘못 들어갈 수 있습니다.
- 짧은 구간은 정확도가 떨어집니다. 언어 자동 감지는 4초 미만에서 오류가 늘어나므로 언어를 지정해 쓰는 것을 권장합니다.
- 자동 증폭은 주변 잡음도 함께 키웁니다. 조용한 곳에서 잡음이 음성으로 잡히면 음성 판정 임계값을 올리거나 작은 소리 증폭을 끕니다.
- 화면이 가려지면 마이크 받아쓰기를 멈춥니다. 다른 앱의 입력란에 직접 입력하는 기능(키보드, 접근성 서비스)은 없습니다.
- 모델 받기에 foreground service를 쓰지 않으므로 앱을 화면에 둔 채로 받아야 합니다.
- GPU(Vulkan)와 NPU는 쓰지 않습니다.

## 프로젝트 구조

| 경로 | 내용 |
|---|---|
| `app/src/main/cpp/` | transcribe.cpp를 빌드하는 CMake 설정과 JNI 래퍼 |
| `app/src/main/java/dev/verbatim/demo/engine/` | `AsrEngine`, `VadEngine` (JNI 호출) |
| `.../vad/`, `.../audio/` | 구간 분할, 자동 증폭, 오디오 버퍼, 마이크와 WAV 입력 |
| `.../pipeline/` | `DictationSession`(증폭, VAD, 구간 처리), `AsrWorker`(전사 대기열) |
| `.../text/` | 본문 조립 |
| `.../model/` | 모델 목록, 받기, 검증 |
| `.../ui/` | Compose 화면, ViewModel, 설정 |
| `app/src/main/assets/` | Silero VAD GGUF, 샘플 음성 |
| `scripts/setup.ps1` | 빌드 준비 스크립트 |
| `.github/workflows/` | PR 검사, 릴리스 |
| `third_party/`, `.toolchain/`, `models/`, `.signing/` | 내려받은 소스, SDK, 모델, 서명 키(git 제외) |

## 라이선스와 출처

| 구성 요소 | 라이선스 | 출처 |
|---|---|---|
| Cohere Transcribe 2 가중치 | Apache-2.0 | CohereLabs/cohere-transcribe-2.0, cohere-transcribe-2.0-nano, GGUF 변환 handy-computer |
| Qwen3-ASR 가중치 | Apache-2.0 | Qwen/Qwen3-ASR-1.7B, Qwen3-ASR-0.6B, GGUF 변환 handy-computer |
| Whisper large-v3-turbo 가중치 | MIT | openai/whisper-large-v3-turbo, GGUF 변환 handy-computer |
| transcribe.cpp, ggml | MIT | handy-computer/transcribe.cpp v0.6.0 (`fcdf11c`) |
| Silero VAD v6.2 | MIT | snakers4/silero-vad, GGUF 변환 handy-computer |
| 샘플 음성 | CC BY 4.0 | Google FLEURS test split (모델 저장소의 예제 클립) |
| 아이콘 | Apache-2.0 | Material Icons |
