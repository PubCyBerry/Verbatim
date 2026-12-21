# Verbatim

Galaxy S25에서 음성 인식 모델을 온디바이스로 실행하는 받아쓰기 데모 앱입니다. 마이크 입력을 Silero VAD로 구간 분할하고, 구간마다 transcribe.cpp로 전사해 메시지 하나로 보여 줍니다. 기본 모델은 Cohere Transcribe 2이고, 비교용으로 Qwen3-ASR과 Whisper large-v3-turbo를 받아 쓸 수 있습니다. 설정에서 화자 구분을 켜면 메시지마다 누가 말했는지 화자 번호로 표시합니다. 음성은 기기 밖으로 나가지 않으며, 네트워크는 모델 파일을 받을 때만 씁니다.

| 말하는 중 | 구간 확정 후 | 단어 타임스탬프 | 화자 구분 | 모델 목록 | 설정 |
|---|---|---|---|---|---|
| <img src="docs/screen-speaking.png" width="140"> | <img src="docs/screen-done.png" width="140"> | <img src="docs/screen-words.png" width="140"> | <img src="docs/screen-speakers.png" width="140"> | <img src="docs/screen-models.png" width="140"> | <img src="docs/screen-settings.png" width="140"> |

화면은 x86_64 에뮬레이터에서 샘플 음성을 재생해 얻은 것입니다.

## 설치

[Releases](https://github.com/PubCyBerry/Verbatim/releases/latest)에서 `verbatim-<버전>-release.apk`를 받아 설치합니다. APK 하나에 arm64-v8a(S25)와 x86_64(에뮬레이터) 라이브러리가 함께 들어 있습니다. 모든 버전을 같은 키로 서명하므로 이전 버전 위에 그대로 설치됩니다.

모델은 앱에서 받습니다. 화면 위쪽의 모델 카드를 눌러 모델 목록을 열고 원하는 모델의 왼쪽에 있는 받기 아이콘을 누릅니다. 받기가 중단되면 같은 아이콘으로 나머지를 받습니다. 받은 모델은 줄을 눌러 선택합니다.

## 처리 과정

```mermaid
flowchart LR
    mic["마이크<br/>16 kHz float, mono 또는 스테레오"] --> mix["StereoDownmix<br/>스테레오일 때 시간차를 맞춰 mono로 합침"]
    mix --> gain["AutoGain<br/>작은 입력 증폭"]
    gain --> vad["Silero VAD v6.2<br/>32 ms 프레임마다 음성 확률"]
    vad --> seg["VadSegmenter<br/>구간 분할"]
    seg -- "구간이 열려 있는 동안<br/>600 ms 간격" --> partial["중간 결과 요청<br/>열린 구간의 시작부터 현재까지"]
    seg -- "침묵 600 ms" --> final["최종 결과 요청<br/>닫힌 구간 전체"]
    partial --> asr["AsrWorker (스레드 1개)<br/>transcribe.cpp + GGUF 모델<br/>CPU 또는 GPU(Vulkan, OpenCL)"]
    final --> asr
    asr --> ui["Compose 화면<br/>구간 하나가 메시지 하나"]
```

앱에 넣은 모델은 native streaming을 지원하지 않습니다. 그래서 구간이 열려 있는 동안에는 그 구간 하나를 시작부터 현재까지 반복해서 전사해 중간 결과를 보여 주고, VAD가 구간을 닫으면 그 구간 전체를 전사해 최종 결과로 확정합니다. 확정된 구간은 다시 전사하지 않습니다. 최종 결과 요청이 들어오면 실행 중이던 중간 결과 전사는 중단됩니다.

중간 결과의 encoder 실행은 도중에 멈출 수 없어서, 그동안 구간이 닫히면 최종 결과가 그 뒤에서 기다립니다. 그래서 마지막 전사에 걸린 시간으로 다음 중간 결과에 걸릴 시간을 예측하고, 예측한 시간이 1.5초와 음성 길이의 절반을 모두 넘으면 그 중간 결과를 건너뜁니다(`AsrWorker.partialFits`). Whisper는 음성을 30초 길이로 채워 encoder에 넣어서 걸리는 시간이 음성 길이와 무관하므로, 전사 한 번이 1.5초를 넘는 장치에서는 짧은 구간의 중간 결과가 모두 건너뛰어집니다. 첫 전사를 실행하기 전에는 GPU 결과 검증에서 잰 시간을 쓰고, CPU에서는 잰 시간이 없으므로 첫 구간의 중간 결과를 건너뜁니다.

| 단계 | 구현 | 기본값 |
|---|---|---|
| 입력 | `AudioRecord`, `VOICE_RECOGNITION` | 16 kHz mono float, 512 샘플(32 ms) 단위 |
| 스테레오 입력 | `StereoDownmix.kt` | 꺼짐. 켜면 2채널로 녹음해 두 채널의 시간차를 맞춘 뒤 평균 |
| 자동 증폭 | `AutoGain.kt` | 최근 peak가 0.5가 되도록 1배에서 31.6배(+30 dB) 사이로 증폭, peak 추적 반감기 3초 |
| VAD | Silero VAD v6.2 GGUF (APK 내장, 1.2 MB) | 음성 확률 0.4 이상에서 음성 시작, 0.25 미만이면 침묵 |
| 구간 분할 | `VadSegmenter.kt` | 침묵 600 ms에서 닫음, 앞 250 ms와 뒤 200 ms 덧붙임, 250 ms 미만 발화는 버림 |
| 긴 발화 | `VadSegmenter.kt` | 15초부터 필요한 침묵 길이를 점차 줄여 30초에는 150 ms, 30초에서 강제 분할 |
| 전사 | transcribe.cpp v0.6.0 (ggml) | Cohere Transcribe 2 Q8_0, CPU 6스레드(8코어 기기), clean 모드, 한국어 |
| 단어 타임스탬프 | transcribe.cpp의 CTC 정렬. 직접 내지 않는 모델은 정렬 모델(`WordAligner.kt`) | 켜짐. 확정된 구간에서만 구함 |
| 화자 구분 | Nemotron 3 Diarization GGUF(`SpeakerLabeler.kt`) | 꺼짐. 켜면 확정된 구간마다 실행 |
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

## 스테레오 마이크 입력

설정에서 "스테레오 마이크 입력"을 켜면 `CHANNEL_IN_STEREO`로 마이크 두 개의 입력을 받습니다. 모델은 mono 입력만 받으므로 두 채널을 하나로 합칩니다. 두 마이크는 입에서 떨어진 거리가 달라 같은 소리가 서로 다른 시각에 닿습니다. 그대로 평균하면 특정 주파수가 상쇄되므로 `StereoDownmix`가 시간차를 추정해 맞춘 뒤 평균합니다.

| 단계 | 내용 |
|---|---|
| 시간차 추정 | 조각(32 ms)마다 두 채널의 상호상관을 -8에서 +8 샘플(16 kHz에서 0.5 ms, 마이크 간격 약 17 cm에 해당) 범위에서 계산. 저음의 영향을 줄이려고 pre-emphasis(계수 0.9)를 건 신호로 계산 |
| 누적 | 조각마다 점수에 0.9를 곱해 누적. 지금 쓰는 시간차보다 점수가 1.15배 이상 높은 값이 있을 때만 바꿈 |
| 합치기 | 늦은 채널에 맞춰 다른 채널을 늦춘 뒤 평균. 시간차가 바뀌는 조각에서는 두 값을 조각 안에서 서서히 섞음 |

단위 테스트에서 1 kHz 신호를 8 샘플 어긋나게 넣으면 단순 평균은 0이 되고 `StereoDownmix`의 출력은 원래 크기를 유지합니다. 스테레오로 녹음하는 동안에는 입력 크기가 왼쪽(L)과 오른쪽(R) 채널별로 표시됩니다. 기기가 마이크 하나로 녹음해 두 채널에 같은 소리를 넣는 경우에는 녹음을 시작할 때 그 사실을 알립니다(Android 10 이상).

## 단어 타임스탬프

Cohere Transcribe 2와 Cohere Transcribe 2 Nano는 단어마다 발화가 시작한 시각과 끝난 시각을 직접 냅니다(10 ms 단위, 모델에 포함된 CTC head로 정렬). 확정된 메시지 아래의 "단어 N개"나 메시지를 누르면 단어별 시각이 펼쳐집니다. 시각은 그 구간의 시작을 0으로 센 초입니다.

Qwen3-ASR과 Whisper large-v3-turbo는 transcribe.cpp에서 단어 타임스탬프를 내지 않습니다. 이 모델을 쓸 때는 Cohere Transcribe 2 Nano를 정렬 모델로 함께 열어, 전사 모델이 쓴 글을 같은 음성에 맞춰 정렬합니다.

```mermaid
flowchart LR
    pcm["확정된 구간의 음성"] --> asr["전사 모델<br/>Qwen3-ASR, Whisper"]
    pcm --> align["정렬 모델<br/>Cohere Transcribe 2 Nano<br/>encoder와 CTC head"]
    asr -- "글" --> msg["메시지"]
    asr -- "글" --> align
    align -- "단어별 시각" --> msg
```

| 항목 | 내용 |
|---|---|
| 정렬 방법 | 정렬 모델의 encoder로 음성을 읽고, decoder는 실행하지 않은 채 주어진 글을 CTC head의 출력에 맞춤. transcribe.cpp에 추가한 `transcribe_cohere_v2_set_align_text`(`patches/transcribe.cpp/0004`) |
| 실행 위치 | 전사와 다른 스레드, CPU. 메시지는 정렬을 기다리지 않고 먼저 표시되고, 정렬하는 동안 메시지 아래에 "단어 정렬 중" 표시 |
| 정렬 모델 파일 | 기기에 없으면 설정 패널의 "단어 타임스탬프" 아래에 받기 안내 표시(528 MB) |
| 추가 메모리 | 에뮬레이터의 peak RSS 기준으로 Whisper large-v3-turbo는 1.19 GB에서 1.72 GB, Qwen3-ASR 1.7B Q4_K_M은 2.03 GB에서 2.32 GB |
| 정확도 | 한국어 26초 샘플에서 Whisper와 Qwen3-ASR 1.7B의 글을 정렬한 시각은, 같은 단어에 대해 Cohere Transcribe 2 Q8_0이 직접 낸 시각과 최대 80 ms, 평균 16 ms 차이 |

중간 결과에서는 단어 타임스탬프를 구하지 않습니다. 에뮬레이터에서 한국어 26초 샘플(음성 21.5초)을 Cohere Transcribe 2 Q8_0으로 전사한 시간은 단어 타임스탬프를 끄면 7.3초, 켜면 7.8초였습니다.

## 화자 구분

설정에서 "화자 구분"을 켜면 확정된 메시지마다 누가 말했는지 구해 "화자 1", "화자 2"처럼 번호와 색 점으로 표시합니다. 화자 구분 모델은 NVIDIA의 Nemotron 3 Diarization(Q8_0 GGUF, 109 MB)이고 transcribe.cpp로 CPU에서 실행합니다.

```mermaid
flowchart LR
    pcm["확정된 구간의 음성"] --> asr["전사 모델"]
    asr -- "글, 단어 타임스탬프" --> split["SpeakerRuns<br/>단어마다 겹치는 화자 선택"]
    pcm -- "전사가 끝난 순서대로" --> diar["화자 구분 모델<br/>앞선 구간의 화자를 기억"]
    diar -- "화자별 발화 시간" --> split
    split --> msg["화자 번호가 붙은 메시지"]
```

| 항목 | 내용 |
|---|---|
| 실행 단위 | 구간마다 한 번. 확정된 구간의 음성을 화자 구분 모델의 스트림에 이어 넣고, transcribe.cpp에 추가한 `transcribe_diarize_stream_sync`로 그 자리에서 실행. 모델의 스트리밍 설정은 0.7초마다 실행하므로 쓰지 않음(아래 표) |
| 화자 번호 | 처음 말한 순서대로 1번부터 8번까지. 모델이 앞선 구간의 화자를 기억하므로 녹음을 멈췄다 다시 시작해도 같은 사람은 같은 번호. 메시지를 모두 지우면 1번부터 다시 시작 |
| 실행 위치 | 전사와 다른 스레드, CPU, 스레드 수는 설정값의 절반. 메시지는 화자를 기다리지 않고 먼저 표시되고, 구하는 동안 메시지 아래에 "화자 구분 중" 표시 |
| 메시지 안의 화자 전환 | 단어 타임스탬프가 있으면 단어마다 발화 시간이 가장 많이 겹치는 화자를 골라 화자가 바뀌는 곳에서 글을 나눔(`SpeakerRuns.kt`). 없으면 구간에서 가장 오래 말한 화자 한 명으로 표시 |
| 화자를 정하지 못한 구간 | 모델이 낸 발화 시간이 200 ms보다 짧은 것뿐이면 메시지 아래에 "화자 미확인" 표시. 처음 나온 화자의 짧은 발화에서 나타남 |
| 넣는 음성 | 글이 나온 구간만. 구간 사이의 침묵은 넣지 않고 구간 뒤에 무음 200 ms를 덧붙임 |
| 모델 파일 | 설정 패널의 "화자 구분" 아래에서 받기와 삭제. SHA-256 검증 |

화자 구분 모델을 실행하는 방법에 따른 계산량입니다. PC(Xeon W-2245, 4스레드)에서 화자 8명이 나오는 92초 샘플로 쟀고, 값은 음성 길이에 대한 계산 시간의 비율입니다.

| 실행 방법 | 계산 시간 / 음성 길이 | 비고 |
|---|---|---|
| 모델의 스트리밍 설정(지연 1.04초) | 0.92 | 0.72초마다 실행. 화자 기억이 차면 한 번에 1초까지 걸림 |
| 구간마다 한 번(앱의 방법) | 0.10 | 4, 7, 3, 9, 5초씩 끊어 넣음. 파일 전체를 한 번에 실행한 결과와 100 ms 단위로 94.7% 일치하고 화자 8명의 번호가 같음 |
| 파일 전체를 한 번에 | 0.05 | 녹음이 끝난 뒤에만 가능 |

S25에서 같은 샘플을 Cohere Transcribe 2 Nano Q8_0(CPU 8스레드, 화자 구분 4스레드)으로 실행한 결과입니다(구간 10개, 음성 88.4초).

| 항목 | 결과 |
|---|---|
| 화자 | 화자 1~8이 모두 나오고, 끝에 다시 나온 화자가 처음과 같은 번호 |
| 화자 구분 시간 | 구간마다 0.06~2.0초, 합계 9.6초(음성 길이의 0.11배). 화자 기억이 차기 전의 처음 두 구간만 0.15초 미만 |
| 전사 시간 합계 | 화자 구분 끔 14.9초, 켬 15.2~15.6초 |
| 겹칠 때의 전사 | 화자 구분이 다음 구간의 전사와 겹치면 그 전사가 느려짐. 음성 2.2초 구간이 0.59초에서 1.0~1.5초 |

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
| QNN(NPU)으로 모델 전체 실행 | 공개된 Cohere Transcribe 2 변환본이 Snapdragon X Elite와 SM8650용이라 S25(SM8750)와 맞지 않음. encoder만 QNN으로 실행하는 방식을 "NPU 실행"에 채택 |
| LiteRT (CompiledModel API) | Snapdragon에서는 LiteRT도 같은 QNN HTP backend와 QAIRT 라이브러리를 호출하고, 모델을 TFLite로 한 번 더 변환해야 해서 NPU 경로에는 채택하지 않음. 모델 파일 하나로 NPU, GPU, CPU를 오가는 기능이 있어 GPU용 encoder 런타임 후보로 남김 |
| 직접 만든 추론 엔진 | GPU에서 실행하려면 ggml의 Vulkan, OpenCL 연산 코드에 해당하는 것을 다시 써야 하고, NPU는 직접 만든 엔진으로도 Qualcomm의 QNN runtime을 거쳐야 해서 채택하지 않음 |

arm64 빌드는 `-march=armv8.2-a+dotprod+fp16`으로 컴파일합니다. i8mm은 켜지 않았습니다. ggml이 i8mm을 감지하면 Q8_0에서 더 빠른 tinyBLAS 경로를 컴파일에서 제외하기 때문입니다.

## GPU 실행

설정의 "실행 장치"에서 모델을 올릴 장치를 고릅니다. 기본값은 CPU입니다. GPU 경로는 transcribe.cpp에 들어 있는 ggml의 백엔드 두 개이고, 기기에서 찾은 것만 목록에 나옵니다. 모델의 가중치를 GPU 메모리에 올려 실행하고, 백엔드가 지원하지 않는 일부 연산과 VAD는 CPU에서 실행합니다.

| 실행 장치 | 백엔드 | 대상 |
|---|---|---|
| GPU (Vulkan) | ggml Vulkan | Vulkan 1.2 이상의 GPU |
| GPU (OpenCL) | ggml OpenCL | Qualcomm Adreno GPU. 기기 제조사의 `libOpenCL.so`를 실행 중에 찾아 씀 |

### GPU 결과 검증

GPU driver에 따라 연산 결과가 틀리게 나올 수 있습니다. v0.3.0을 Galaxy S25의 Vulkan으로 실행하면 전사 결과가 `=== === ===`로 채워졌습니다. 그래서 GPU에 모델을 처음 올릴 때 내용을 아는 음성 두 개(내장 한국어 샘플의 5.4초 구간과 6.4초 구간)를 이어서 전사해 각각 기준 글과 비교합니다(`DeviceCheck.kt`). 음성 하나로는 두 번째 전사부터 첫 전사의 글을 다시 내는 조합을 찾지 못합니다.

```mermaid
flowchart TD
    open["GPU에 모델 올리기"] --> known{"이 모델과 장치의<br/>검증 결과"}
    known -- "통과로 저장됨" --> gpu["GPU로 실행"]
    known -- "실패로 저장됨" --> cpu["CPU로 열기"]
    known -- "없음" --> run["내장 음성 두 개를<br/>이어서 전사"]
    run --> sim{"두 결과 모두 기준 글과의<br/>유사도 0.8 이상"}
    sim -- "예" --> gpu
    sim -- "아니오" --> cpu
```

유사도는 글자와 숫자만 남긴 두 글의 편집 거리로 계산합니다. 검증 결과는 앱 버전, 모델, 장치별로 저장하고 설정 패널의 실행 장치 아래에 표시합니다. 실패한 조합은 "다시 검증"으로 다시 시험합니다.

| 상황 | 동작 |
|---|---|
| 기기에서 GPU 장치를 찾지 못함 | 실행 장치에 CPU만 표시 |
| GPU로 모델을 열지 못함 | CPU로 열고 실행 장치 설정을 CPU로 되돌림 |
| 검증에서 틀린 결과가 나옴 | 그 모델만 CPU로 열고 이유를 설정 패널에 표시. 실행 장치 설정은 유지 |
| GPU 장치를 확인하던 중 앱이 종료됨 | 다음 실행부터 OpenCL 백엔드를 등록하지 않음. 한 번 더 일어나면 Vulkan 백엔드도 등록하지 않음. 설정의 "다시 확인"으로 해제 |
| GPU에 모델을 올리거나 GPU에서 처음 전사하던 중 앱이 종료됨 | 그 모델과 장치의 검증 결과를 실패로 저장하고, 다음 실행에서 실행 장치 설정을 CPU로 되돌림 |

GPU driver 안에서 앱이 죽으면 예외로 잡을 수 없습니다. 그래서 GPU driver 코드를 실행하는 호출의 앞뒤를 저장소에 기록해 두고(`NativeGuard.kt`), 다음 실행에서 끝나지 않은 기록이 있으면 위 표와 같이 처리합니다.

### Galaxy S25의 GPU

v0.3.0의 Vulkan 실행을 S25(Adreno 830)에서 사용자가 확인한 결과는 다음과 같습니다.

| 모델 | 결과 |
|---|---|
| Cohere Transcribe 2 Q8_0 | 전사 결과가 `=== === ===`로 채워짐, 평균 RTF 2.44, 전사할 때마다 화면이 1~3초 멈춤 |
| Whisper large-v3-turbo Q8_0 | 오류 표시와 함께 앱 종료 |

그 뒤로 아래 수정을 넣었습니다. 결과가 여전히 틀리면 위 검증에서 걸러져 CPU로 열립니다.

| 증상 | 수정 | 근거 |
|---|---|---|
| 깨진 전사 결과 | Vulkan shader의 8-bit vector 연산(`unpack8`, `pack32`)을 정수 연산으로 대체 | llama.cpp PR #30821. Qualcomm driver가 8-bit vector 연산을 잘못 컴파일한다는 보고 |
| 깨진 전사 결과 | Qualcomm driver에서 flash attention shader의 block을 4행으로 축소 | llama.cpp PR #34727 |
| 화면 멈춤 | Vulkan queue를 낮은 global priority로 생성(`VK_KHR_global_priority`), 한 번에 제출하는 연산량의 상한 축소 | 전사 연산이 화면 그리기와 같은 우선순위로 GPU를 차지한 것으로 추정 |
| 화면 멈춤 | OpenCL context를 낮은 priority hint로 생성(`cl_qcom_priority_hint`), 연산 8개마다 `clFlush` | 위와 같음 |
| Vulkan 오류 종료 | OpenCL 백엔드를 두 번째 GPU 경로로 추가 | llama.cpp는 Adreno에 OpenCL 백엔드를 권장 |
| OpenCL로 모델을 올리다 앱 종료 | OpenCL에 올리는 양자화된 가중치를 tensor마다 한 번에 기록 | ggml의 OpenCL 백엔드는 양자화된 tensor를 받을 때 offset과 크기를 무시하고 tensor 전체를 읽음. transcribe.cpp는 가중치를 16 MiB씩 나눠 올리므로 버퍼 밖을 읽음. S25에서 backtrace로 확인 |

2026-12-21에 S25(SM-S931N, Android 17)를 무선 ADB로 연결해 모델 6개를 두 GPU 백엔드로 실행한 결과입니다. 속도와 전력은 아래 "Galaxy S25의 속도와 전성비"에 있습니다.

| 모델 | Vulkan | OpenCL |
|---|---|---|
| Cohere Transcribe 2 Nano Q8_0 | 검증 통과 | 검증 통과 |
| Cohere Transcribe 2 Q8_0 | 검증 통과 | 검증 통과 |
| Cohere Transcribe 2 Q4_K_M | 검증 실패. 첫 전사에서 backend error | 검증 통과 |
| Whisper large-v3-turbo Q8_0 | 검증 실패. 두 번째 전사부터 첫 전사의 글을 다시 냄 | 검증 통과 |
| Qwen3-ASR 0.6B Q8_0 | 검증 통과 | 검증 통과 |
| Qwen3-ASR 1.7B Q8_0 | 검증 통과 | 검증 통과 |

검증을 통과한 조합은 앱이 종료되지 않고 전사를 마쳤고, 두 음성의 전사 결과가 기준 글과 유사도 0.98 이상이었습니다. 실패한 두 조합은 CPU로 열립니다. 두 조합 모두 원인은 찾지 못했습니다. 화면은 보지 않았으므로 화면 멈춤이 없어졌는지는 확인하지 못했습니다.

### transcribe.cpp에 적용하는 수정

`scripts/setup.ps1`과 CI가 `patches/transcribe.cpp/`의 patch를 번호순으로 적용합니다.

| patch | 내용 |
|---|---|
| `0001` | Vulkan의 16-bit storage extension을 목록에 있을 때만 요청. Android 에뮬레이터는 이 기능을 지원한다고 알리면서 extension은 목록에 넣지 않아 원래 코드로는 장치 생성이 실패함 |
| `0002` | 위 표의 Vulkan 수정 |
| `0003` | 위 표의 OpenCL 수정. kernel 소스를 header로 바꾸는 스크립트가 파일을 UTF-8로 읽게 함(한국어 Windows에서 빌드 실패) |
| `0004` | Cohere Transcribe 2의 정렬 API `transcribe_cohere_v2_set_align_text` |
| `0005` | encoder 자리에 다른 실행 코드를 끼우는 API. `transcribe_whisper_set_cross_kv_source`, `transcribe_cohere_v2_set_encoder` |
| `0006` | 위 표의 OpenCL 가중치 기록 수정 |
| `0007` | 화자 구분 스트림에 쌓인 음성을 바로 실행하는 API `transcribe_diarize_stream_sync` |
| `0008` | Qwen3-ASR의 encoder 자리에 다른 실행 코드를 끼우는 API `transcribe_qwen3_asr_set_encoder` |

## NPU 실행

설정의 "실행 장치"에서 NPU를 고르면 모델의 encoder를 Snapdragon의 NPU(Hexagon HTP)에서 실행합니다. NPU는 입력 크기가 고정된 그래프를 Qualcomm의 QNN runtime으로 실행하므로, 입력 길이가 정해져 있는 encoder만 NPU용 파일로 바꿔 쓰고 토큰마다 반복 실행하는 decoder는 CPU에 둡니다.

```mermaid
flowchart LR
    A["음성 구간"] --> M["mel<br>CPU"]
    M --> E["encoder<br>NPU (QNN context binary)"]
    E --> D["decoder<br>CPU (transcribe.cpp)"]
    E --> H["단어 타임스탬프 head<br>CPU"]
    D --> T["글"]
    H --> W["단어 타임스탬프"]
```

| 모델 | NPU용 encoder | 준비 방법 |
|---|---|---|
| Whisper large-v3-turbo | Qualcomm AI Hub Models가 배포하는 Snapdragon 8 Elite용 변환본(release v0.70.0)의 `encoder.bin`, 1.75 GB | 모델 목록의 NPU 줄에서 받기. zip 안의 `encoder.bin` 범위(1.60 GB)만 받아 압축을 풀고 SHA-256 검증 |
| Cohere Transcribe 2 Nano | F16 GGUF를 `tools/npu/convert.ps1`로 변환한 `encoder_0.bin`, 755 MB | PC에서 변환해 기기로 복사. 방법은 [tools/npu/README.md](tools/npu/README.md) |
| Cohere Transcribe 2 | 같은 도구로 세 구간으로 나눠 변환한 `encoder_0.bin` ~ `encoder_2.bin`, 각 1.37 GB | 위와 같음 |
| Qwen3-ASR 1.7B | Q8_0 GGUF를 같은 도구로 변환한 `encoder_0.bin`, 660 MB. Q8_0과 Q4_K_M이 함께 씀 | 위와 같음 |
| Qwen3-ASR 0.6B | Q8_0 GGUF를 같은 도구로 변환한 `encoder_0.bin`, 390 MB | 위와 같음 |

| 항목 | 내용 |
|---|---|
| 대상 기기 | Snapdragon 8 Elite(Hexagon v79). APK에 이 세대의 라이브러리만 넣었고 NPU용 encoder도 이 SoC에 맞춰 컴파일된 파일 |
| QNN runtime | Maven의 `com.qualcomm.qti:qnn-runtime` 2.53.0에서 `libQnnHtp.so`, `libQnnSystem.so`, `libQnnHtpV79Stub.so`, `libQnnHtpV79Skel.so`를 APK에 포함(arm64-v8a, 31 MB) |
| 실행 코드 | `app/src/main/cpp/npu/`. QNN 라이브러리를 실행 중에 열어 context binary를 올리고, 입출력을 fp32와 fp16 사이에서 변환 |
| Whisper 연결 | AI Hub의 encoder는 decoder cross attention의 K와 V를 출력. patch `0005`의 callback으로 transcribe.cpp의 KV 캐시에 직접 채움 |
| Cohere Transcribe 2 연결 | encoder 출력과 단어 타임스탬프 head의 입력 두 개를 callback으로 전달. head는 CPU에서 계산 |
| Qwen3-ASR 연결 | encoder 출력을 patch `0008`의 callback으로 전달. 처리 시간의 대부분을 차지하는 decoder(언어 모델)는 CPU에서 실행 |
| 길이 제한 | Cohere Transcribe 2와 Qwen3-ASR의 그래프는 변환할 때 정한 길이(기본 30초)까지 받고, 더 긴 구간은 CPU encoder가 실행 |
| 메모리 한도 | NPU 쪽 프로세서(cDSP)가 32-bit라서 session 하나에 context를 3.75 GB까지 올림. Cohere Transcribe 2의 NPU용 encoder는 합계 4.1 GB라서 session 두 개가 필요하고, QNN이 두 번째 session을 열지 못하면 CPU로 실행. S25에서는 세 개가 모두 올라감 |
| 결과 검증과 종료 대비 | "GPU 결과 검증"과 같은 절차를 NPU에도 적용. NPU를 확인하던 중 앱이 종료되면 다음 실행부터 NPU를 쓰지 않음 |
| NPU가 없는 기기 | 실행 장치 목록과 모델 목록에 NPU 항목이 나오지 않음 |

PC에서는 Qualcomm AI Runtime SDK의 HTP 시뮬레이터로 앱의 실행 코드와 NPU용 encoder를 확인했습니다.

| 확인한 것 | 결과 |
|---|---|
| Whisper: AI Hub의 `encoder.bin`을 앱의 `whisper_npu.cpp`로 HTP 시뮬레이터에서 실행하고 그 출력으로 decoder 실행 (한국어 10초 샘플) | CPU encoder로 전사한 글과 같음 |
| Cohere Transcribe 2 Nano: 변환한 ONNX(fp32)의 출력과 transcribe.cpp encoder의 출력 | 가장 큰 상대 오차 8.8e-5 |
| Cohere Transcribe 2 Nano: 30초 context binary를 앱의 `cohere_npu.cpp`로 HTP 시뮬레이터(fp16)에서 실행 | 글과 단어 타임스탬프 8개가 CPU와 같음. 11초 그래프로 잰 출력의 cosine 유사도 0.9996 이상 |
| Cohere Transcribe 2 Nano: 두 구간으로 나눈 context binary를 같은 방법으로 실행 | 글과 단어 타임스탬프가 CPU와 같음 |
| Cohere Transcribe 2 Nano: 그래프 중간값의 크기 | mask 값(30,000)을 빼면 최댓값 2,628로 fp16 범위(65,504) 안 |
| Cohere Transcribe 2: 변환한 ONNX(fp32, 세 구간)의 출력과 transcribe.cpp encoder의 출력 | 가장 큰 상대 오차 4.2e-4 |
| Cohere Transcribe 2: 그래프 중간값의 크기 | tensor 5,280개 모두 fp16 범위 안 |
| Cohere Transcribe 2: context binary 세 개를 HTP 시뮬레이터에서 하나씩 실행해 이음 | 출력의 cosine 유사도 0.998 이상. 글이 CPU와 같고 단어 타임스탬프 7개 가운데 하나가 10 ms 다름 |
| Cohere Transcribe 2: context binary 세 개를 한 번에 올리기 | 시뮬레이터는 session이 하나라 세 번째가 올라가지 않음 |
| Qwen3-ASR 0.6B, 1.7B: 변환한 ONNX(fp32)의 출력과 transcribe.cpp encoder의 출력 | 가장 큰 상대 오차 3.1e-4, 5.8e-5. transcribe.cpp에 맞춰 convolution을 F16으로 계산하고, encoder 가중치를 F32로 푼 GGUF를 기준으로 삼은 값 |
| Qwen3-ASR 0.6B, 1.7B: 그래프 중간값의 크기 | fp16 범위를 넘는 tensor 없음. 가장 큰 값은 mask 값(30,000)이 들어간 tensor |
| Qwen3-ASR 0.6B, 1.7B: context binary를 앱의 `qwen_npu.cpp`로 HTP 시뮬레이터(fp16)에서 실행 (한국어 10초, 26초 샘플) | 출력의 cosine 유사도 0.6B 0.99994 이상, 1.7B 0.99990 이상. 그 출력으로 decoder를 실행하면 두 모델 모두 글이 CPU와 같음 |
| Qwen3-ASR 0.6B: GELU 입력을 자르지 않은 그래프를 같은 방법으로 실행 | 26초 샘플에서 cosine 유사도 0.9974. block 14의 GELU 입력이 58까지 커지고 HTP의 fp16 GELU가 그 값에서 틀린 결과를 냄. 그래서 입력을 -5와 5 사이로 자른 값에 GELU를 적용 |

### Galaxy S25의 NPU

2026-12-20과 21에 S25(SM-S931N, Snapdragon 8 Elite, Android 17)를 무선 ADB로 연결해 자동 시험으로 확인한 결과입니다. 기기는 NPU를 `Hexagon HTP v79`로 알렸고, 다섯 모델 모두 "GPU 결과 검증"과 같은 절차를 통과했습니다.

| 모델 | context binary를 올리는 시간 | 전사 결과 |
|---|---|---|
| Cohere Transcribe 2 Nano | 720 MB, 0.4~0.9초 | 글과 단어 타임스탬프 8개가 CPU와 같음 |
| Cohere Transcribe 2 | 1.3 GB 세 개, 하나에 1.6~2.7초 | 글과 단어 타임스탬프가 CPU와 같음(한국어 10초, 26초 샘플) |
| Whisper large-v3-turbo | 1.67 GB, 1.5초 | 글이 CPU와 같음 |
| Qwen3-ASR 0.6B | 372 MB, 0.2~0.4초 | 글이 CPU와 같음(한국어 10초, 26초 샘플) |
| Qwen3-ASR 1.7B | 630 MB, 0.3~0.8초 | 글이 CPU와 같음(한국어 10초, 26초 샘플) |

Qwen3-ASR의 CPU 경로는 Q8_0 가중치와 곱할 때 입력값도 8 bit로 양자화하고 NPU는 같은 가중치를 fp16으로 계산하므로, 두 encoder의 출력은 같은 값이 아닙니다. 다른 음성에서는 글이 달라질 수 있습니다.

속도와 전력은 아래 "Galaxy S25의 속도와 전성비"에 있습니다.

## Galaxy S25의 속도와 전성비

2026-12-21에 S25(SM-S931N, Snapdragon 8 Elite, Android 17)를 무선 ADB로 연결해 모델 6개와 실행 장치의 조합 24개를 앱의 성능 측정(`--ei bench`)으로 잰 결과입니다. 측정 도구와 계산 방법은 [tools/bench/README.md](tools/bench/README.md)에 있습니다.

| 항목 | 값 |
|---|---|
| 기기 상태 | 충전기 분리, 화면 켬, 잠금 해제 |
| 설정 | CPU 스레드 8개, 언어 ko, 단어 타임스탬프와 화자 구분과 중간 결과 끔 |
| 음성 | 내장 한국어 샘플의 5.4초 구간과 21.5초 구간을 45초 이상 번갈아 전사 |
| 온도 | 조합마다 기기 표면 온도(SKIN) 33.9~36.5도에서 시작, 40.3~44.1도에서 종료 |
| 전력 | 배터리 전류와 전압의 곱. 쉴 때의 전력은 전사 직전 10초의 평균(0.67~1.24 W) |
| 음성 1분당 에너지 | (전사 중 전력 - 쉴 때의 전력) × 전사 시간 ÷ 음성 길이 × 60 |
| 횟수 | Qwen3-ASR의 CPU와 NPU는 순서를 바꿔 두 번 재고 평균. 나머지 조합은 한 번 |

<img src="docs/bench-speed.png" width="900" alt="모델과 실행 장치별 음성 1분 전사 시간">

<img src="docs/bench-energy.png" width="900" alt="모델과 실행 장치별 음성 1분당 에너지">

| 모델 | 실행 장치 | 음성 1분 전사 시간 | 실시간 대비 | 전사 중 전력 | 쉴 때 전력 | 음성 1분당 에너지 | 쉴 때 전력 포함 | 21.5초 음성의 encoder, decoder 시간 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Cohere Transcribe 2 Nano Q8_0 | CPU | 4.2초 | 14.4배 | 8.76 W | 0.67 W | 33.8 J | 36.6 J | 849 ms, 664 ms |
| Cohere Transcribe 2 Nano Q8_0 | NPU | 1.9초 | 31.1배 | 8.35 W | 0.74 W | 14.7 J | 16.1 J | 131 ms, 432 ms |
| Cohere Transcribe 2 Nano Q8_0 | GPU (Vulkan) | 10.4초 | 5.8배 | 7.92 W | 0.83 W | 73.6 J | 82.2 J | 2,660 ms, 473 ms |
| Cohere Transcribe 2 Nano Q8_0 | GPU (OpenCL) | 12.7초 | 4.7배 | 5.64 W | 0.83 W | 61.2 J | 71.7 J | 410 ms, 4,144 ms |
| Cohere Transcribe 2 Q8_0 | CPU | 13.8초 | 4.3배 | 9.20 W | 0.84 W | 115.4 J | 127.0 J | 4,497 ms, 905 ms |
| Cohere Transcribe 2 Q8_0 | NPU | 7.2초 | 8.4배 | 6.71 W | 1.06 W | 40.5 J | 48.1 J | 995 ms, 1,005 ms |
| Cohere Transcribe 2 Q8_0 | GPU (Vulkan) | 51.6초 | 1.2배 | 7.79 W | 0.73 W | 364.5 J | 402.2 J | 14,673 ms, 861 ms |
| Cohere Transcribe 2 Q8_0 | GPU (OpenCL) | 16.6초 | 3.6배 | 6.40 W | 0.92 W | 90.8 J | 106.1 J | 1,110 ms, 4,579 ms |
| Cohere Transcribe 2 Q4_K_M | CPU | 17.4초 | 3.5배 | 9.76 W | 1.24 W | 148.3 J | 169.8 J | 5,847 ms, 774 ms |
| Cohere Transcribe 2 Q4_K_M | NPU | 6.9초 | 8.7배 | 6.08 W | 0.92 W | 35.7 J | 42.1 J | 949 ms, 1,012 ms |
| Cohere Transcribe 2 Q4_K_M | GPU (Vulkan) | 실행 오류 | | | | | | |
| Cohere Transcribe 2 Q4_K_M | GPU (OpenCL) | 14.4초 | 4.2배 | 7.62 W | 0.94 W | 96.2 J | 109.8 J | 1,294 ms, 3,551 ms |
| Whisper large-v3-turbo Q8_0 | CPU | 45.1초 | 1.3배 | 9.31 W | 1.19 W | 366.3 J | 420.0 J | 10,098 ms, 1,088 ms |
| Whisper large-v3-turbo Q8_0 | NPU | 4.4초 | 13.8배 | 8.79 W | 0.81 W | 34.8 J | 38.3 J | 433 ms, 864 ms |
| Whisper large-v3-turbo Q8_0 | GPU (Vulkan) | 결과가 틀려 쓰지 않음 | | | | | | |
| Whisper large-v3-turbo Q8_0 | GPU (OpenCL) | 44.3초 | 1.4배 | 6.64 W | 0.76 W | 260.5 J | 294.0 J | 1,830 ms, 12,812 ms |
| Qwen3-ASR 0.6B Q8_0 | CPU | 13.6초 | 4.4배 | 10.41 W | 0.80 W | 129.4 J | 140.5 J | 1,648 ms, 3,367 ms |
| Qwen3-ASR 0.6B Q8_0 | NPU | 9.5초 | 6.3배 | 11.45 W | 0.78 W | 101.2 J | 108.7 J | 135 ms, 3,177 ms |
| Qwen3-ASR 0.6B Q8_0 | GPU (Vulkan) | 24.9초 | 2.4배 | 7.71 W | 0.79 W | 172.2 J | 191.9 J | 2,500 ms, 5,731 ms |
| Qwen3-ASR 0.6B Q8_0 | GPU (OpenCL) | 93.1초 | 0.6배 | 4.17 W | 0.73 W | 320.3 J | 388.3 J | 1,328 ms, 33,524 ms |
| Qwen3-ASR 1.7B Q8_0 | CPU | 25.5초 | 2.4배 | 10.99 W | 0.79 W | 260.0 J | 280.0 J | 2,147 ms, 7,056 ms |
| Qwen3-ASR 1.7B Q8_0 | NPU | 21.4초 | 2.8배 | 10.62 W | 0.71 W | 211.5 J | 226.7 J | 172 ms, 7,110 ms |
| Qwen3-ASR 1.7B Q8_0 | GPU (Vulkan) | 55.8초 | 1.1배 | 8.08 W | 0.67 W | 413.1 J | 450.6 J | 3,620 ms, 15,448 ms |
| Qwen3-ASR 1.7B Q8_0 | GPU (OpenCL) | 142.4초 | 0.4배 | 6.13 W | 0.83 W | 754.3 J | 872.6 J | 635 ms, 48,400 ms |

- 모든 모델에서 NPU가 가장 빠르고 에너지도 가장 적게 씀
- Qwen3-ASR은 encoder만 NPU로 옮기므로 줄어드는 폭이 다른 모델보다 작음. CPU와 비교해 0.6B는 시간이 30%, 에너지가 22% 줄고 1.7B는 시간이 16%, 에너지가 19% 줄어듦
- Qwen3-ASR을 두 번 잰 값의 차이. 음성 1분 전사 시간이 0.6B는 CPU 12.9초와 14.2초, NPU 9.4초와 9.5초, 1.7B는 CPU 25.4초와 25.6초, NPU 20.2초와 22.6초
- NPU의 encoder는 정해진 길이의 입력을 받으므로 음성 길이와 무관하게 시간이 일정함. 5.4초 음성과 21.5초 음성의 encoder 시간이 Nano 132 ms와 131 ms, Cohere Transcribe 2 Q8_0 989 ms와 995 ms, Whisper 404 ms와 433 ms
- Whisper는 짧은 구간도 30초 창 전체를 encoder에 넣으므로 CPU에서는 5.4초 음성에 10.1초가 걸림
- GPU (OpenCL)은 encoder가 CPU보다 빠르지만 토큰마다 실행하는 decoder가 느림. Cohere Transcribe 2 Q4_K_M과 Whisper에서만 CPU보다 빠르고, Cohere Transcribe 2 Q8_0까지 세 모델에서 CPU보다 에너지를 적게 씀
- GPU (Vulkan)은 통과한 네 모델 모두에서 CPU보다 느리고 에너지도 많이 씀
- Qwen3-ASR은 처리 시간의 대부분이 decoder(언어 모델)에 있음. CPU로 21.5초 음성을 전사할 때 1.7B는 9.2초 가운데 7.1초, 0.6B는 5.1초 가운데 3.4초
- 시작 온도의 영향이 큼. Nano를 CPU로 33.2도에서 시작하면 음성 1분 전사 시간이 3.4초, 36.4도에서 시작하면 4.2초

### Pareto frontier

속도(음성 1분 전사 시간), 전성비(음성 1분당 에너지), 전사 정확도(한국어 글자 오류율) 세 축에서 다른 조합보다 모두 나쁘지는 않은 조합을 골랐습니다. 정확도는 이 측정에서 재지 않고 두 자료의 값을 옮겨 적었습니다.

| 정확도 자료 | 내용 |
|---|---|
| 모델 카드 | Cohere Transcribe 2 모델 카드에 실린 FLEURS 한국어 글자 오류율. 양자화하지 않은 원본 모델의 값이고, Whisper large-v3-turbo는 값이 없어 whisper-large-v3의 값을 씀 |
| catalog | transcribe.cpp의 `catalog/`가 Q8_0 GGUF로 FLEURS 한국어 382문장을 잰 값. 위 "모델" 표의 값과 같음 |

<img src="docs/bench-pareto.png" width="820" alt="속도, 전성비, 전사 정확도의 Pareto frontier">

| 모델 | 가장 빠른 실행 장치 | 음성 1분 전사 시간 | 음성 1분당 에너지 | 글자 오류율(모델 카드) | 글자 오류율(catalog) | frontier |
|---|---|---:|---:|---:|---:|---|
| Cohere Transcribe 2 Nano Q8_0 | NPU | 1.9초 | 14.7 J | 2.67% | 4.77% | O |
| Whisper large-v3-turbo Q8_0 | NPU | 4.4초 | 34.8 J | 2.69% | 5.24% |  |
| Cohere Transcribe 2 Q4_K_M | NPU | 6.9초 | 35.7 J | 2.28% | 값 없음 | O |
| Cohere Transcribe 2 Q8_0 | NPU | 7.2초 | 40.5 J | 2.28% | 4.05% |  |
| Qwen3-ASR 0.6B Q8_0 | NPU | 9.5초 | 101.2 J | 3.28% | 5.82% |  |
| Qwen3-ASR 1.7B Q8_0 | NPU | 21.4초 | 211.5 J | 2.67% | 4.60% |  |

- 모델마다 가장 빠른 조합끼리 비교하면 시간과 에너지의 순서가 같음. 그래서 frontier는 자기보다 비용이 낮은 모든 모델보다 정확한 모델로 정해짐
- 모델 카드 기준의 frontier는 Nano / NPU와 Cohere Transcribe 2 Q4_K_M / NPU. catalog 기준으로는 Q4_K_M의 값이 없어 Nano / NPU와 Cohere Transcribe 2 Q8_0 / NPU
- Cohere Transcribe 2의 Q4_K_M과 Q8_0은 NPU에서 같은 encoder를 쓰고, 둘의 차이는 한 번 잰 값의 오차 범위 안
- 두 자료 모두 양자화와 NPU 변환(fp16)이 정확도에 주는 영향을 담지 않음. catalog 값의 95% 신뢰 구간은 모델끼리 서로 겹침
- 사용자가 S25에서 쓴 체감으로는 Qwen3-ASR 1.7B가 한국어를 가장 잘 받아씀. 이 순서를 따르면 Qwen3-ASR 1.7B / NPU가 frontier에 추가됨

## 모델

| 모델 | 모델 크기 | 양자화 수준 | 모델 용량 | 메모리 사용량 | FLEURS en WER | FLEURS ko CER | 모델 카드 |
|---|---|---|---|---|---|---|---|
| Cohere Transcribe 2 (기본값) | 2.15B | Q8_0 | 2.35 GB | 2.62 GB | 3.27% | 4.05% | [CohereLabs/cohere-transcribe-2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) |
| Cohere Transcribe 2 | 2.15B | Q4_K_M | 1.40 GB | 1.67 GB | | | 위와 같음 |
| Cohere Transcribe 2 Nano | 456M | Q8_0 | 528 MB | 810 MB | 4.05% | 4.77% | [CohereLabs/cohere-transcribe-2.0-nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) |
| Qwen3-ASR 1.7B | 2.04B | Q8_0 | 2.19 GB | 2.96 GB | 3.23% | 4.60% | [Qwen/Qwen3-ASR-1.7B](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) |
| Qwen3-ASR 1.7B | 2.04B | Q4_K_M | 1.32 GB | 2.13 GB | | | 위와 같음 |
| Qwen3-ASR 0.6B | 782M | Q8_0 | 850 MB | 1.62 GB | 4.23% | 5.82% | [Qwen/Qwen3-ASR-0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) |
| Whisper large-v3-turbo | 809M | Q8_0 | 886 MB | 1.21 GB | 4.38% | 5.24% | [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo) |

- 파일은 모두 [handy-computer](https://huggingface.co/handy-computer)가 공개한 GGUF 변환본
- 오류율은 transcribe.cpp의 `catalog/`에 실린 Q8_0 측정값
- 메모리 사용량은 Android 15 x86_64 에뮬레이터에서 한국어 26초 샘플을 전사하는 동안 앱 프로세스가 쓴 메모리의 최댓값(peak RSS)
- clean과 verbatim 전사 모드는 Cohere Transcribe 2에만 있어서 다른 모델을 쓸 때는 선택 칩이 표시되지 않음
- 화자 구분 모델은 전사 모델과 따로 받음. [nvidia/Nemotron-3-Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization)의 Q8_0 변환본, 99M, 109 MB
- 단어 타임스탬프를 직접 내는 모델은 Cohere Transcribe 2와 Cohere Transcribe 2 Nano. 다른 모델은 Cohere Transcribe 2 Nano를 정렬 모델로 씀
- Whisper는 입력을 30초 창에 채워 처리하므로 짧은 구간도 처리 시간이 30초 구간과 비슷함. S25의 CPU에서는 음성 2.4초에 RTF 7.24(사용자 측정, 6스레드)

## 빌드

필요한 것: JDK 17, Android SDK Platform 36, NDK 28.2.13676358, CMake 3.31.6, Python 3, 빌드하는 PC용 C++ 컴파일러(Windows는 Visual Studio의 MSVC, Linux는 gcc나 clang).

```powershell
pwsh scripts/setup.ps1              # transcribe.cpp와 GPU 백엔드용 header, QNN header 받기, patch 적용, local.properties 작성
pwsh scripts/setup.ps1 -InstallSdk  # Android SDK가 없을 때. .toolchain/android-sdk에 설치
pwsh scripts/build.ps1              # app\build\outputs\apk\release\app-release.apk
```

ggml의 Vulkan 백엔드는 빌드 도중 shader를 C++ 코드로 바꾸는 도구(`vulkan-shaders-gen`)를 PC에서 실행합니다. 그래서 PC용 C++ 컴파일러가 필요합니다. `scripts/build.ps1`은 Visual Studio의 컴파일러 환경 변수를 불러온 뒤 Gradle을 실행하고, 인자를 주면 Gradle에 그대로 넘깁니다(예: `pwsh scripts/build.ps1 :app:testDebugUnitTest`). shader 컴파일러(`glslc`)는 NDK에 들어 있는 것을 쓰고, NDK에 없는 `vulkan.hpp`와 SPIRV-Headers는 `scripts/setup.ps1`이 `third_party/`에 받습니다.

ggml의 OpenCL 백엔드는 빌드 도중 Python으로 kernel 소스를 C++ 문자열로 바꿉니다. `scripts/build.ps1`은 PATH에 `python`이 없으면 `uv python find`로 찾은 Python을 씁니다. Android NDK에는 OpenCL header와 link할 라이브러리가 없습니다. header는 `scripts/setup.ps1`이 `third_party/OpenCL-Headers`에 받고, 라이브러리 자리에는 기기의 `libOpenCL.so`를 실행 중에 `dlopen`으로 여는 loader(`opencl_loader.c`)를 link합니다. loader는 `scripts/gen_opencl_loader.py`가 header에서 만든 파일이고, CI가 다시 만들어 저장소의 파일과 같은지 확인합니다.

NPU 실행 코드는 Qualcomm의 QNN C API header로 컴파일합니다. header는 Qualcomm의 license를 따르는 파일이라 저장소에 두지 않고, `scripts/fetch_qnn_headers.py`가 Qualcomm AI Runtime SDK의 압축 파일에서 header 부분(2.5 MB)만 받아 `.toolchain/qnn/include`에 둡니다. `scripts/setup.ps1`과 CI가 이 스크립트를 실행합니다. 실행 중에 쓰는 QNN 라이브러리는 Gradle이 Maven에서 받습니다.

| Gradle 옵션 | 의미 |
|---|---|
| `-Pverbatim.vulkan=false` | GPU(Vulkan) 백엔드 없이 빌드. PC용 C++ 컴파일러와 Vulkan header가 필요 없고 `.\gradlew.bat`으로 바로 빌드할 수 있음 |
| `-Pverbatim.opencl=false` | GPU(OpenCL) 백엔드 없이 빌드. Python과 OpenCL header가 필요 없음 |
| `-Pverbatim.qnn=false` | NPU 없이 빌드. QNN header가 필요 없고 QNN 라이브러리를 APK에 넣지 않음 |
| `-Pverbatim.python=<경로>` | 빌드에 쓸 Python 실행 파일. 환경 변수 `VERBATIM_PYTHON`으로도 지정 |
| `-Pverbatim.nativeJobs=6` | 네이티브 컴파일의 동시 작업 수 제한 |

버전은 저장소 루트의 `version.txt`에서 읽습니다.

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
| 메시지 | 구간 하나의 전사 결과. 말하는 중인 구간의 중간 결과는 회색, 확정된 결과는 색이 있는 말풍선. 누르면 단어별 시각을 펼침. 화자 구분을 켜면 글 위에 화자 번호 표시 |
| 휴지통 아이콘 | 메시지 모두 지우기 |
| 설정 아이콘 | 아래 표의 설정 |

메시지 아래에는 구간이 시작된 시각, 음성 길이, RTF(처리 시간 / 음성 길이)가 표시됩니다. 새 메시지가 오면 목록이 맨 아래로 따라가고, 위로 올려 지난 메시지를 읽는 동안에는 위치를 유지합니다. 전사 결과가 비어 있거나 전사에 실패한 구간은 말풍선 대신 가운데 정렬된 한 줄로 표시됩니다.

| 설정 | 의미 |
|---|---|
| 중간 결과 표시 | 말하는 중인 구간 하나를 0.6초마다 다시 전사해 미리 보여 줌. 끄면 구간이 닫힌 뒤의 최종 결과만 표시. 전사가 느려 최종 결과를 늦출 것으로 예측되면 건너뜀(위 "처리 과정") |
| 작은 소리 증폭 | 위 "작은 소리 처리"의 자동 증폭 |
| 스테레오 마이크 입력 | 위 "스테레오 마이크 입력". 다음 녹음부터 적용 |
| 단어 타임스탬프 | 위 "단어 타임스탬프". 끄면 확정된 구간에서도 구하지 않고 정렬 모델도 열지 않음 |
| 화자 구분 | 위 "화자 구분". 화자 구분 모델을 받아야 동작. 끄면 모델을 닫음 |
| 음성 판정 임계값 | VAD가 32 ms마다 계산하는 음성 확률(0~1, 단위 없음)의 기준값. 낮추면 작은 소리도 음성으로 잡지만 잡음을 음성으로 잡는 일도 늘어남 |
| 구간을 닫는 침묵 길이 | 이 길이만큼 침묵이 이어지면 구간을 닫고 최종 결과를 냄 |
| 실행 장치 | 모델을 올릴 장치. CPU, GPU(Vulkan), GPU(OpenCL) 가운데 기기에 있는 것. 위 "GPU 실행" |
| CPU 스레드 수 | 전사 연산을 나눠 맡는 CPU 코어 수. 기본값은 코어 수에서 2를 뺀 값. S25에서는 8까지 늘릴수록 빨라짐(사용자 측정: 2스레드 RTF 약 0.45, 8스레드 약 0.15) |

## 자동 시험

기기를 USB로 연결한 상태에서 내장 샘플 음성을 받아쓰기 과정 전체에 통과시키고 결과를 logcat으로 확인합니다.

```powershell
$adb = ".toolchain\android-sdk\platform-tools\adb.exe"
& $adb shell am start -n dev.verbatim.demo/.MainActivity --es autotest ko-26s
& $adb logcat -s Verbatim:*
```

| extra | 값 |
|---|---|
| `--es autotest` | `ko-10s`, `ko-26s`, `en-26s`. `file:<이름>`이면 기기의 `Android/data/dev.verbatim.demo/files/autotest/`에 넣어 둔 16 kHz 16-bit WAV 파일 |
| `--es model` | `2b-q8_0`, `2b-q4_k_m`, `nano-q8_0`, `qwen3-asr-1.7b-q8_0`, `qwen3-asr-1.7b-q4_k_m`, `qwen3-asr-0.6b-q8_0`, `whisper-large-v3-turbo-q8_0` |
| `--es language` | 언어 코드 또는 `auto` |
| `--ei threads` | CPU 스레드 수 |
| `--ez clean`, `--ez partials`, `--ez autoGain` | clean 모드, 중간 결과 표시, 작은 소리 증폭 |
| `--ef vadThreshold` | 음성 판정 임계값 |
| `--ef gainDb`, `--ef noiseDb` | 샘플 음성의 크기를 바꾸는 값(dB)과 더할 잡음의 크기(dBFS). 작은 입력 시험용 |
| `--ez realtime` | `false`면 음성을 실제 속도로 기다리지 않고 한꺼번에 넣음(속도 측정용) |
| `--es device` | `cpu`, `vulkan`, `opencl`, `npu`. 모델을 실행할 장치 |
| `--ez words` | 단어 타임스탬프 |
| `--ez diarize` | 화자 구분. `--ez keep true`로 이어 실행하면 화자 번호가 유지됨 |
| `--ei stereoDelay` | 한 채널이 이 샘플 수만큼 늦은 스테레오 입력을 만들어 `StereoDownmix`를 거치게 함. 양수면 오른쪽, 음수면 왼쪽 채널이 늦음 |
| `--ez keep` | `true`면 화면에 있던 메시지를 지우지 않고 그 뒤에 이어 붙임 |
| `--ez partialBudget` | `false`면 느린 중간 결과를 건너뛰는 규칙을 끔. 규칙이 있을 때와 없을 때의 지연을 비교하는 용도 |
| `--ez recheck` | `true`면 이 모델과 실행 장치에 저장해 둔 "GPU 결과 검증" 결과를 지우고 다시 검증 |
| `--ei bench` | 성능 측정. 내장 한국어 샘플의 5.4초 구간과 21.5초 구간을 이 초 수 이상 번갈아 전사하면서 배터리 전류를 100 ms마다 기록. `--es autotest` 없이 씀 |
| `--ei benchIdle` | 성능 측정에서 전사하기 전에 쉬면서 전류를 기록하는 초 수. 기본값 15 |

`AUTOTEST_RESULT` 줄에 구간 수, 음성 길이, 처리 시간, RTF, 메모리 사용량, 실행한 중간 결과 수(`partialRuns`), 구간이 닫힌 때부터 최종 결과가 나올 때까지 걸린 시간의 최댓값(`maxFinalLatency`)이 찍히고, `AUTOTEST_WORDS` 줄에 구간별 단어와 시각이, `AUTOTEST_SPEAKERS` 줄에 화자별로 나눈 글이, `AUTOTEST_DEVICE_CHECK` 줄에 GPU 결과 검증의 통과 여부가 찍힙니다. 지정한 값은 앱 설정에 저장됩니다.

성능 측정은 `BENCH_BEGIN`, `BENCH_RUN`(전사 한 번의 시간과 encoder, decoder 시간), `BENCH_SAMPLES`(전류 기록), `BENCH_END` 줄을 찍고 같은 내용을 `Android/data/dev.verbatim.demo/files/bench/last.txt`에 저장합니다. 충전기를 꽂은 채로 실행하면 결과에 `plugged`가 표시됩니다. 여러 조합을 차례로 재고 표와 그림으로 정리하는 스크립트는 [tools/bench/](tools/bench/README.md)에 있습니다.

## 검증 결과

| 항목 | 방법 | 결과 |
|---|---|---|
| 단위 테스트 | `pwsh scripts/build.ps1 :app:testDebugUnitTest` (구간 분할 14, 화자별 글 나누기 10, 자동 증폭 9, 오디오 8, GPU 결과 검증 8, 스테레오 합치기 7, 장치 목록 5, zip 압축 풀기 5, 중간 결과 규칙 5, 전력 기록 5, 본문 4, 화자 발화 시간 정리 4) | 84개 통과 |
| lint | `pwsh scripts/build.ps1 :app:lintDebug` | 오류 0, 경고 13(대부분 더 새 버전 안내) |
| arm64-v8a, x86_64 빌드 | NDK 28.2로 release APK 생성 | 성공 |
| 앱 전체 동작 | Android 15 x86_64 에뮬레이터에 release APK 설치 후 자동 시험 | 아래 표 |
| 모델 받기 | 에뮬레이터에서 Whisper large-v3-turbo 받기 | SHA-256 검증까지 통과 |
| 다운로드 주소 | 모델 목록의 주소 7개에 HEAD 요청 | 모두 응답, 크기 일치 |
| 모델 카드 링크 | 에뮬레이터에서 모델 목록의 "모델 카드" 누르기 | 브라우저에서 해당 주소 열림 |
| 화면 | 에뮬레이터에서 메인, 모델 목록, 설정 화면 캡처 | 맨 위 그림 |
| arm64 코드 경로 | 앱과 같은 NDK와 컴파일 플래그로 만든 `transcribe-cli`를 Docker arm64 에뮬레이션에서 실행(v0.1.0 때 확인, Cohere Transcribe 2 Q8_0, 한국어 10초) | PC와 같은 전사 결과 |

v0.3.0에서 추가한 기능을 에뮬레이터(Android 15 x86_64, `-gpu host`, 호스트 GPU NVIDIA RTX A6000, 4스레드)에서 확인한 결과입니다.

| 항목 | 방법 | 결과 |
|---|---|---|
| GPU(Vulkan) 실행 | Cohere Transcribe 2 Q8_0, 영어 26초 샘플을 `--es device cpu`와 `--es device vulkan`으로 전사 | 전사 결과와 단어 타임스탬프가 같음. 처리 시간 CPU 8.2초, Vulkan 0.8초(Vulkan으로 처음 실행한 때는 3.5초). 프로세스 메모리(RSS) CPU 2,459 MiB, Vulkan 215 MiB(가중치가 GPU 메모리에 있음) |
| GPU(Vulkan) 실행, 작은 모델 | Cohere Transcribe 2 Nano Q8_0, 한국어 10초 샘플 | 전사 결과와 단어 타임스탬프가 CPU와 같음 |
| GPU로 열지 못할 때 | patch를 적용하기 전의 빌드에서 Vulkan 선택 | CPU로 열리고 전사 성공 |
| GPU 로드 중 앱 종료 | Vulkan으로 모델을 여는 도중 `am force-stop` | 다음 실행에서 CPU로 열리고 알림 표시 |
| 단어 타임스탬프 | 한국어 10초 샘플 | 단어 8개(Nano) 또는 7개(Q8_0), 시각이 단어 순서대로 늘어남 |
| 스테레오 합치기 | `--ei stereoDelay 5`, `--ei stereoDelay -7`로 한국어 10초 샘플 전사 | mono 입력과 같은 전사 결과 |
| 스테레오 녹음 | 설정을 켜고 마이크 버튼 누르기 | 2채널로 녹음되고 L, R 입력 크기 표시(에뮬레이터에 마이크 입력이 없어 무음) |
| 메시지 목록 | `--ez keep true`로 샘플을 8번 이어 재생 | 맨 아래에 있으면 새 메시지를 따라가고, 위로 올리면 위치 유지 |
| 설정 패널, 모델 목록 | 위로 빠르게 던진 뒤 화면을 10번 연속 캡처 | 첫 장을 빼고 모두 같음(v0.2.0에서는 6가지 다른 화면) |

에뮬레이터의 Vulkan은 호스트 PC의 GPU를 쓰므로 위 처리 시간은 S25의 GPU 속도를 나타내지 않습니다. 또 에뮬레이터에서는 16-bit float shader를 쓰지 않는 경로로 실행됩니다.

v0.4.0에서 바꾼 부분을 같은 에뮬레이터에서 확인한 결과입니다.

| 항목 | 방법 | 결과 |
|---|---|---|
| Vulkan shader 수정 | Cohere Transcribe 2 Q8_0과 Q4_K_M은 한국어 26초, Nano Q8_0은 한국어 10초 샘플을 CPU와 Vulkan으로 전사 | 세 모델 모두 전사 결과와 단어 타임스탬프가 CPU와 같음 |
| GPU 결과 검증 통과 | Cohere Transcribe 2 Q8_0, Q4_K_M, Nano Q8_0, Whisper large-v3-turbo, Qwen3-ASR 1.7B Q4_K_M, Qwen3-ASR 0.6B Q8_0을 Vulkan에 처음 올림 | 모두 통과하고 Vulkan으로 실행 |
| release 빌드의 Vulkan 결과 | release APK로 Cohere Transcribe 2 Q8_0과 Qwen3-ASR 0.6B Q8_0의 한국어 26초 샘플을 CPU와 Vulkan으로 전사 | 전사 결과와 단어 타임스탬프가 CPU와 같음 |
| v0.3.0에서 올리기 | v0.3.0 release APK 위에 덮어 설치, v0.3.0이 저장한 GPU 차단 값을 넣고 시작 | 모델과 설정 유지, GPU 백엔드를 등록하지 않고 "다시 확인"으로 해제 |
| GPU 결과 검증 실패 | 기준 글을 다른 글로 바꾼 빌드에서 Vulkan 선택 | 이유를 기록하고 CPU로 열림 |
| GPU 실행 중 앱 종료 | 끝나지 않은 실행 기록을 넣고 시작 | 그 모델이 CPU로 열리고 설정 패널에 "검증 실패" 표시. "다시 검증"을 누르면 통과하고 Vulkan으로 열림 |
| GPU 장치 확인 중 앱 종료 | 끝나지 않은 확인 기록을 넣고 두 번 시작 | 첫 번째에 OpenCL, 두 번째에 Vulkan까지 등록하지 않음. "다시 확인"으로 해제 |
| OpenCL 라이브러리가 없는 기기 | `libOpenCL.so`가 없는 에뮬레이터에서 시작 | OpenCL 장치 없이 시작하고 Vulkan 장치만 표시 |
| 정렬 모델로 구한 단어 타임스탬프 | Whisper large-v3-turbo와 Qwen3-ASR 1.7B Q4_K_M으로 한국어 26초 샘플 전사 | 단어 29개와 28개. Cohere Transcribe 2 Q8_0이 직접 낸 시각과 같은 단어끼리 최대 80 ms 차이 |
| 정렬 모델 받기 | Nano 파일을 지우고 Qwen3-ASR 0.6B 선택, 설정 패널의 "받기" 누르기 | 받은 뒤 모델이 다시 열리고 받기 안내가 사라짐 |
| Whisper의 최종 결과 지연 | Whisper large-v3-turbo, CPU, 한국어 10초 샘플(음성 4.7초)을 `--ez partialBudget false`와 `true`로 실행 | 구간이 닫힌 때부터 최종 결과까지 28.8초에서 16.7초. 중간 결과 실행은 1번에서 0번 |
| 빠른 모델의 중간 결과 | Cohere Transcribe 2 Nano Q8_0, CPU, 같은 샘플 | 중간 결과 8번 실행, 최종 결과까지 0.8초 |
| Whisper를 GPU로 실행할 때의 중간 결과 | Whisper large-v3-turbo, Vulkan, 같은 샘플 | 첫 구간부터 중간 결과 8번 실행, 최종 결과까지 0.8초 |
| Qwen3-ASR 1.7B Q4_K_M | CPU로 한국어 26초, 영어 26초 샘플 전사 | RTF 0.48, 0.43. 한국어는 "플래그스태프"를 "플래그스테이프"로 적고 나머지는 아래 표의 첫 행과 같음 |

화자 구분을 확인한 결과입니다. 2명 샘플과 8명 샘플은 transcribe.cpp 저장소의 `samples/sortformer-2spk-mix.wav`와 `samples/nemotron3-diar-8spk-mix.wav`이고 APK에는 들어 있지 않습니다.

| 항목 | 방법 | 결과 |
|---|---|---|
| 화자 번호 유지 | S25에서 한국어 10초, 영어 26초, 한국어 10초, 한국어 26초, 영어 26초 샘플을 `--ez keep true`로 이어 실행 | 한국어 샘플은 모두 화자 1, 영어 샘플은 모두 화자 2. 한국어 26초 샘플의 화자가 10초 샘플과 같은 사람인지는 확인하지 못함 |
| 한 구간 안의 화자 전환 | S25에서 2명 샘플을 `file:`로 실행 | 두 사람이 이어 말한 구간이 화자 1과 화자 2로 나뉨 |
| 화자 8명 | S25에서 8명 샘플 실행 | 위 "화자 구분"의 표 |
| 화자를 정하지 못한 구간 | 에뮬레이터에서 한국어 10초, 영어 26초, 한국어 10초 샘플 뒤에 2명 샘플 실행 | 새 화자의 첫 구간(2.4초)이 "화자 미확인", 같은 화자가 다시 말한 구간은 화자 3 |
| 이미 나온 화자의 짧은 발화 | PC에서 두 화자의 음성을 넣은 뒤 0.6~2.0초 조각 8개를 번갈아 넣음 | 모두 맞는 화자, 그 화자의 평균 확률 0.79 이상 |
| 화자 구분 모델 받기 | 에뮬레이터의 설정 패널에서 "화자 구분"을 켜고 "받기" 누르기 | SHA-256 검증 뒤 모델이 열리고 조작이 "삭제"로 바뀜 |

아래는 v0.2.0에서 잰 모델별 에뮬레이터 자동 시험 결과입니다(Xeon W-2245 호스트, 에뮬레이터 6코어, 4스레드, AVX2, CPU 실행, 단어 타임스탬프 없음). 샘플은 한국어 26초(음성 21.5초), 설정은 기본값입니다.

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

- S25의 화면 동작. 자동 시험과 성능 측정만 실행했고 화면은 보지 않았습니다. GPU로 실행할 때 화면 멈춤이 없어졌는지, 화면 구성이 S25에서 어떻게 보이는지는 확인하지 못했습니다.
- S25의 발열과 장시간 사용. 성능 측정은 조합마다 45~84초 동안 전사한 값입니다. 더 오래 받아쓸 때 속도와 온도가 어떻게 변하는지는 측정값이 없습니다. 모델 목록의 메모리 사용량은 에뮬레이터에서 CPU로 실행해 잰 값입니다.
- S25의 Vulkan에서 검증에 실패하는 두 조합의 원인. Cohere Transcribe 2 Q4_K_M은 첫 전사에서 backend error를 내고, Whisper large-v3-turbo는 두 번째 전사부터 첫 전사의 글을 다시 냅니다.
- 전사 정확도. 오류율을 직접 재지 않았습니다. "Galaxy S25의 속도와 전성비"의 정확도는 모델 카드와 transcribe.cpp의 측정값입니다.
- 성능 측정의 반복. Qwen3-ASR의 CPU와 NPU를 빼면 조합마다 한 번만 쟀으므로 값의 흩어짐을 알지 못합니다.
- NPU용 encoder를 앱에서 받는 과정. S25에는 NPU용 encoder 다섯 가지를 모두 PC에서 `adb push`로 넣었습니다. Whisper의 NPU용 encoder를 모델 목록에서 받는 과정은 에뮬레이터에서만 실행했습니다.
- 실제 마이크 두 개로 하는 스테레오 녹음. S25가 `VOICE_RECOGNITION` 입력에서 두 채널에 서로 다른 마이크를 주는지, 시간차 보정이 인식률을 높이는지 확인하지 못했습니다.
- 실제 대화로 하는 화자 구분. 샘플 음성 파일로만 확인했습니다. 마이크로 녹음한 대화와 한국어 화자 여러 명이 섞인 음성에서는 확인하지 못했고, 정답 화자 표시가 있는 자료로 오류율을 재지도 않았습니다.
- 실제 목소리로 하는 마이크 받아쓰기. 작은 소리 증폭은 크기를 줄인 샘플 음성으로만 확인했습니다.
- `scripts/setup.ps1 -InstallSdk`의 최초 설치. 같은 명령을 손으로 실행해 SDK를 설치했고, 스크립트는 이미 설치된 상태에서만 실행해 봤습니다.

## 제한 사항

- 중간 결과는 구간 시작부터 다시 전사하므로 말이 길어질수록 갱신이 늦어지고, 말하는 동안 CPU를 계속 씁니다. 발열이 문제가 되면 설정에서 중간 결과 표시를 끕니다.
- 쉬지 않고 30초 넘게 말하면 구간이 강제로 나뉘고, 나뉜 자리에 문장 부호가 잘못 들어갈 수 있습니다.
- 짧은 구간은 정확도가 떨어집니다. 언어 자동 감지는 4초 미만에서 오류가 늘어나므로 언어를 지정해 쓰는 것을 권장합니다.
- 자동 증폭은 주변 잡음도 함께 키웁니다. 조용한 곳에서 잡음이 음성으로 잡히면 음성 판정 임계값을 올리거나 작은 소리 증폭을 끕니다.
- 화면이 가려지면 마이크 받아쓰기를 멈춥니다. 다른 앱의 입력란에 직접 입력하는 기능(키보드, 접근성 서비스)은 없습니다.
- 모델 받기에 foreground service를 쓰지 않으므로 앱을 화면에 둔 채로 받아야 합니다.
- NPU 실행은 Snapdragon 8 Elite 기기에서만 됩니다. Cohere Transcribe 2 계열과 Qwen3-ASR의 NPU용 encoder는 앱에서 받을 수 없고 PC에서 변환해 넣어야 합니다.
- NPU 쪽 프로세서가 QNN 라이브러리를 파일로 읽으므로 네이티브 라이브러리를 APK에 압축해 넣고 설치할 때 풉니다. APK는 v0.4.0의 88 MB에서 54 MB가 됐고, 설치하면 압축이 풀린 라이브러리(arm64 기준 61 MB)가 따로 저장됩니다.
- 화자 구분을 켜면 구간마다 모델을 한 번 더 실행하므로 CPU를 더 쓰고, 화자 번호는 메시지가 표시된 뒤에 나옵니다. 화자 구분이 다음 구간의 전사와 겹치면 그 전사가 느려집니다.
- 처음 나온 화자의 짧은 발화는 "화자 미확인"으로 남을 수 있고, 한 번 붙은 화자 번호는 나중에 고쳐지지 않습니다. 화자 번호는 앱을 다시 시작하거나 화자 구분 설정, CPU 스레드 수를 바꾸면 1번부터 다시 시작합니다.
- 띄어쓰기가 없는 언어는 단어 타임스탬프의 단어 하나가 길어서, 메시지 안에서 화자가 바뀌는 곳이 그만큼 부정확합니다.
- Cohere Transcribe 2 계열이 아닌 모델의 단어 타임스탬프는 정렬 모델을 함께 열어 구하므로 메모리를 더 쓰고, 메시지가 표시된 뒤에 나옵니다.
- Whisper large-v3-turbo는 CPU에서 구간 하나에 걸리는 시간이 음성 길이와 무관하게 길고, 짧은 구간에서는 중간 결과가 나오지 않습니다.
- 화면에는 최근 메시지 200개만 남습니다. 메시지를 복사하거나 다른 앱으로 보내는 버튼은 없고, 확정된 메시지의 글자를 길게 눌러 선택할 수 있습니다.

## 프로젝트 구조

| 경로 | 내용 |
|---|---|
| `app/src/main/cpp/` | transcribe.cpp를 빌드하는 CMake 설정, JNI 래퍼, OpenCL loader |
| `app/src/main/cpp/npu/` | QNN context binary를 실행하는 코드, Whisper와 Cohere Transcribe 2와 Qwen3-ASR의 encoder를 NPU로 연결하는 코드 |
| `app/src/main/java/dev/verbatim/demo/engine/` | `AsrEngine`, `VadEngine`, `DiarEngine` (JNI 호출), `ComputeDevice`(GPU 장치와 NPU 목록), `DeviceCheck`(GPU 결과 검증), `NativeGuard` |
| `.../vad/`, `.../audio/` | 구간 분할, 자동 증폭, 스테레오 합치기, 오디오 버퍼, 마이크와 WAV 입력 |
| `.../pipeline/` | `DictationSession`(증폭, VAD, 구간 처리), `AsrWorker`(전사 대기열), `WordAligner`(정렬 모델로 단어 타임스탬프), `SpeakerLabeler`(화자 구분) |
| `.../text/` | 구간 결과를 한 문단으로 잇는 `TranscriptBuilder`(자동 시험의 결과 줄에 사용), 글을 화자별로 나누는 `SpeakerRuns` |
| `.../model/` | 모델 목록, 받기, 검증 |
| `.../ui/` | Compose 화면, ViewModel, 설정 |
| `app/src/main/assets/` | Silero VAD GGUF, 샘플 음성 |
| `scripts/setup.ps1`, `scripts/build.ps1`, `scripts/gen_opencl_loader.py` | 빌드 준비 스크립트, Visual Studio 컴파일러 환경에서 Gradle을 실행하는 스크립트, OpenCL loader 생성기 |
| `scripts/fetch_qnn_headers.py` | Qualcomm AI Runtime SDK에서 QNN header만 받는 스크립트 |
| `tools/npu/` | Cohere Transcribe 2와 Qwen3-ASR의 encoder를 NPU용 파일로 변환하는 도구와 검증 도구 |
| `tools/bench/` | 기기에서 모델과 실행 장치 조합의 속도와 전력을 재고 표와 그림으로 정리하는 스크립트 |
| `patches/transcribe.cpp/` | transcribe.cpp 소스에 적용하는 수정 |
| `AGENTS.md`, `docs/` | 코딩 에이전트의 진입점, 규약 문서와 결정 기록과 README의 그림 |
| `scripts/doc-index.sh`, `.githooks/` | `docs/`의 색인을 만들고 검사하는 스크립트, 커밋 전에 검사를 실행하는 hook |
| `.github/` | PR 검사, 문서 검사, 릴리스 workflow와 이슈, PR 템플릿 |
| `third_party/`, `.toolchain/`, `models/`, `.signing/` | 내려받은 소스, SDK, 모델, 서명 키(git 제외) |

## 라이선스와 출처

| 구성 요소 | 라이선스 | 출처 |
|---|---|---|
| Cohere Transcribe 2 가중치 | Apache-2.0 | CohereLabs/cohere-transcribe-2.0, cohere-transcribe-2.0-nano, GGUF 변환 handy-computer |
| Qwen3-ASR 가중치 | Apache-2.0 | Qwen/Qwen3-ASR-1.7B, Qwen3-ASR-0.6B, GGUF 변환 handy-computer |
| Whisper large-v3-turbo 가중치 | MIT | openai/whisper-large-v3-turbo, GGUF 변환 handy-computer |
| transcribe.cpp, ggml | MIT | handy-computer/transcribe.cpp v0.6.0 (`fcdf11c`) |
| Silero VAD v6.2 | MIT | snakers4/silero-vad, GGUF 변환 handy-computer |
| Nemotron 3 Diarization 가중치 | OpenMDW-1.1 | nvidia/Nemotron-3-Diarization, GGUF 변환 handy-computer. APK에 넣지 않고 앱에서 받음 |
| 샘플 음성 | CC BY 4.0 | Google FLEURS test split (모델 저장소의 예제 클립) |
| Vulkan-Headers, SPIRV-Headers | Apache-2.0 또는 MIT, MIT | KhronosGroup, `vulkan-sdk-1.4.370.0` (빌드에 사용) |
| OpenCL-Headers | Apache-2.0 | KhronosGroup, `v2026.05.29` (빌드에 사용) |
| QNN runtime 라이브러리 (APK에 포함) | Qualcomm AI Runtime의 license (비공개 소프트웨어, 재배포 조건은 AAR의 `LICENSE.pdf`) | Maven `com.qualcomm.qti:qnn-runtime` 2.53.0 |
| QNN header (빌드에 사용, 저장소에 없음) | 위와 같음 | Qualcomm AI Runtime SDK 2.53.0.261127 |
| Whisper large-v3-turbo의 NPU용 encoder | 원본 가중치 MIT, 변환본은 Qualcomm AI Hub Models의 배포 조건 | Qualcomm AI Hub Models `whisper_large_v3_turbo` release v0.70.0 |
| 아이콘 | Apache-2.0 | Material Icons |
