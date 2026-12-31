---
type: Reference
title: NPU 실행
description: 실행 장치를 고르는 방법, NPU 결과 검증, NPU용 encoder의 준비와 구성, 시뮬레이터와 Galaxy S25에서 확인한 결과
---

# NPU 실행

모델의 encoder를 Snapdragon의 NPU에서 실행하는 방법과 확인한 결과를 설명합니다.

## 실행 장치

앱은 모델을 실행할 장치를 스스로 고릅니다. 기기에 NPU가 있고 모델의 NPU용 encoder가 있으면 encoder를 NPU에서 실행하고, 하나라도 없으면 모델 전체를 CPU에서 실행합니다. GPU로 실행하지 않는 이유와 근거가 된 측정값은 [GPU 실행을 빼고 NPU를 우선으로 사용](../decisions/0005-drop-gpu-prefer-npu.md)에 있습니다.

### NPU 결과 검증

NPU driver에 따라 연산 결과가 틀리게 나올 수 있습니다. 그래서 NPU에 모델을 처음 올릴 때 내용을 아는 음성 두 개(내장 한국어 샘플의 5.4초 구간과 6.4초 구간)를 이어서 전사해 각각 기준 글과 비교합니다(`core/src/check.rs`). 음성 하나로는 두 번째 전사부터 첫 전사의 글을 다시 내는 오류를 찾지 못합니다. NPU용 encoder에 길이가 다른 그래프가 여러 개 있으면 5초, 12초, 21.5초 음성 가운데 아직 실행하지 않은 그래프로 가는 것도 이어서 전사합니다. 그래프마다 한 번은 실행하기 위해서입니다.

```mermaid
flowchart TD
    open["모델 열기"] --> able{"NPU와 NPU용<br/>encoder가 있음"}
    able -- "아니오" --> cpu["CPU로 실행"]
    able -- "예" --> known{"이 모델의<br/>검증 결과"}
    known -- "통과로 저장됨" --> npu["encoder를 NPU로 실행"]
    known -- "실패로 저장됨" --> cpu
    known -- "없음" --> run["내장 음성 두 개 이상을<br/>이어서 전사"]
    run --> sim{"모든 결과가 기준 글과의<br/>유사도 0.8 이상"}
    sim -- "예" --> npu
    sim -- "아니오" --> cpu
```

유사도는 글자와 숫자만 남긴 두 글의 편집 거리로 계산합니다. 글이 맞아도 단어 타임스탬프의 순서가 어긋나거나, 검증하는 도중에 NPU 실행이 실패해 CPU가 이어서 전사했으면 실패로 봅니다. 검증 결과는 모델별로 저장하고 앱을 다시 설치하거나 업데이트하거나 NPU용 encoder의 파일이 바뀌면 다시 검증하며, 실패했으면 모델 목록의 NPU 줄에 이유를 표시합니다. 실패한 모델은 "다시 검증"으로 다시 시험합니다. 받아쓰는 도중에 NPU 실행이 실패하면 CPU로 이어서 전사하고, 저장한 검증 결과를 지워 다음에 모델을 열 때 다시 검증합니다.

| 상황 | 동작 |
|---|---|
| 검증에서 틀린 결과가 나오거나, 검증을 통과한 적이 없는 모델을 NPU로 열지 못함 | 그 모델을 CPU로 열고 검증 결과를 실패로 저장 |
| 검증을 통과한 적이 있는 모델을 NPU로 열지 못함 | 이번에만 CPU로 열고 다음에 열 때 NPU를 다시 시도. 세 번 잇달아 열지 못하면 검증 결과를 실패로 저장. 첫 번째와 세 번째에만 알림 |
| NPU에 모델을 올리거나 NPU에서 처음 전사하던 중 네이티브 오류로 앱이 종료됨 | 그 모델의 검증 결과를 실패로 저장하고, 다음 실행에서 CPU로 실행 |
| NPU를 찾던 중 네이티브 오류로 앱이 종료됨 | 다음 실행부터 NPU를 쓰지 않음. 설정의 "다시 찾기"를 누르거나 앱을 업데이트하면 해제 |
| 위의 두 경우에 사용자나 시스템이 앱을 끝냄 | 다음 실행에서 NPU를 다시 씀. 같은 일에서 연달아 세 번 끝나면 드라이버가 멈춘 것으로 보고 위와 같이 처리 |

NPU driver 안에서 앱이 종료되면 예외로 잡을 수 없습니다. 그래서 NPU driver 코드를 실행하는 호출의 앞뒤를 파일에 기록해 두고(`app/src/driver.rs`), 다음 실행에서 끝나지 않은 기록이 있으면 시스템에 프로세스가 끝난 까닭을 물어 위 표와 같이 처리합니다.

## NPU 실행

Snapdragon의 NPU(Hexagon HTP)는 입력 크기가 고정된 그래프를 Qualcomm의 QNN runtime으로 실행하므로, 입력 길이가 정해져 있는 encoder만 NPU용 파일로 바꿔 쓰고 토큰마다 반복 실행하는 decoder는 CPU에 둡니다.

NPU용 encoder는 모델의 encoder를 특정 SoC의 NPU에 맞춰 미리 컴파일한 파일(QNN context binary)입니다. CPU가 쓰는 모델 파일(GGUF)은 NPU에서 실행할 수 없으므로, NPU를 쓰려면 GGUF와 함께 이 파일이 있어야 합니다.

encoder만 옮긴 이유는 [NPU 실행에서 encoder만 QNN으로 옮기고 decoder는 CPU에 둠](../decisions/0002-run-only-encoder-on-npu.md)에, QNN runtime을 APK에 넣은 이유는 [NPU 실행에 필요한 QNN runtime을 공개 APK에 포함](../decisions/0003-bundle-qnn-runtime.md)에 있습니다.

```mermaid
flowchart LR
    A["음성 구간"] --> M["mel<br>CPU"]
    M --> E["encoder<br>NPU (QNN context binary)"]
    E --> D["decoder<br>CPU (nn)"]
    E --> H["단어 타임스탬프 head<br>CTC head는 CPU,<br>단어 경계 head는 NPU 또는 CPU"]
    D --> T["글"]
    H --> W["단어 타임스탬프"]
```

| 모델 | NPU용 encoder | 준비 방법 |
|---|---|---|
| Whisper large-v3-turbo | Qualcomm AI Hub Models가 배포하는 Snapdragon 8 Elite용 변환본(release v0.70.0)의 `encoder.bin`, 1.75 GB | 모델 목록의 NPU 줄에서 받기. zip 안의 `encoder.bin` 범위(1.60 GB)만 받아 압축을 풀고 SHA-256 검증 |
| Cohere Transcribe 2 Nano | F16 GGUF를 `cargo npu convert`로 변환한 `encoder_0.bin`. 30초 그래프 하나면 755 MB, 5초, 10초, 20초, 30초를 함께 담으면 780 MB. 단어 경계 head는 `boundary.bin`, 5 MB(없으면 CPU가 계산) | 모델 목록의 NPU 줄에서 받기. [taehunkim/verbatim-npu-encoders](https://huggingface.co/taehunkim/verbatim-npu-encoders)에 올린 파일을 받아 SHA-256 검증. 30초 그래프 하나만 든 755 MB 파일이고, 네 길이를 담은 파일과 `boundary.bin`은 PC에서 변환해 복사 |
| Cohere Transcribe 2 | 같은 도구로 세 구간으로 나눠 변환한 `encoder_0.bin` ~ `encoder_2.bin`, 각 1.37 GB | Nano와 같은 곳에서 받기. 세 파일(4.11 GB)을 이어서 받고, 모두 있어야 NPU로 실행. Q8_0과 Q4_K_M이 함께 씀 |
| Qwen3-ASR 1.7B | Q8_0 GGUF를 같은 도구로 변환한 `encoder_0.bin`, 660 MB. Q8_0과 Q4_K_M이 함께 씀 | Nano와 같은 곳에서 받기 |
| Qwen3-ASR 0.6B | Q8_0 GGUF를 같은 도구로 변환한 `encoder_0.bin`, 390 MB | Nano와 같은 곳에서 받기 |

앱에서 받으려면 모델 목록에서 모델을 누르고 "NPU용 encoder" 줄의 "받기"를 누릅니다. 이 줄은 NPU가 있는 기기에만 나옵니다. 끊기면 받은 데까지 남겨 두고 이어 받습니다. 지금 고른 모델이면 다 받은 뒤 모델을 다시 열어 [NPU 결과 검증](#npu-결과-검증)을 합니다. 모델을 지우면 그 모델만 쓰던 NPU용 encoder도 함께 지웁니다. PC에서 변환한 파일을 넣는 방법은 [tools/npu/README.md](../../tools/npu/README.md#기기로-복사)에 있습니다.

Hugging Face에 올린 파일은 개인이 변환한 비공식 파일이고, 배포 조건은 다음과 같습니다. 정한 까닭과 남는 위험은 [변환한 NPU용 encoder를 Hugging Face에 공개하고 앱에서 받게 함](../decisions/0016-publish-converted-npu-encoders.md)에 있습니다.

| 대상 | 조건 |
|---|---|
| 가중치 | Apache-2.0. 저장소의 `LICENSE`와 `NOTICE`에 원본과 바꾼 내용이 있고, 다시 배포할 때 함께 넣어야 함 |
| 변환에 쓴 Qualcomm AI Runtime SDK | SDK의 라이선스가 금지하는 용도에 쓰지 않아야 함. 변환한 파일의 배포를 허락하거나 금지하는 문장은 찾지 못함 |
| 실행에 필요한 QNN runtime | 저장소에 없음. 앱의 APK에 들어 있고 Qualcomm의 라이선스를 따름 |

| 항목 | 내용 |
|---|---|
| 대상 기기 | Snapdragon 8 Elite(Hexagon v79)와 Snapdragon 8 Gen 3(Hexagon v75). APK에 두 세대의 라이브러리를 넣었음. NPU용 encoder는 세대마다 따로 컴파일한 파일이고 다른 세대에서는 열리지 않음. 앱은 NPU가 알려 주는 세대에 맞는 폴더의 파일만 씀 |
| Snapdragon 8 Gen 3 | Cohere Transcribe 2 Nano만 앱에서 받음(5초, 10초, 20초, 30초의 그래프를 담은 786 MB). Qwen3-ASR과 Cohere Transcribe 2는 앱에서 받을 수 없음. PC에서 변환해 `-v75`로 끝나는 폴더에 복사하면 씀. 방법은 [tools/npu/README.md](../../tools/npu/README.md#snapdragon-8-gen-3). 파일이 없는 모델과 Whisper는 CPU로 실행 |
| QNN runtime | Maven의 `com.qualcomm.qti:qnn-runtime` 2.53.0에서 `libQnnHtp.so`, `libQnnSystem.so`와, 세대마다 `libQnnHtpV79Stub.so`, `libQnnHtpV79Skel.so`, `libQnnHtpV75Stub.so`, `libQnnHtpV75Skel.so`를 APK에 포함(arm64-v8a, 푼 크기 53 MB) |
| 실행 코드 | `engine/src/npu/`. QNN 라이브러리를 실행 중에 열어 context binary를 올리고, 입출력을 fp32와 fp16 사이에서 변환 |
| Whisper 연결 | AI Hub의 encoder는 decoder cross attention의 K와 V를 출력. `nn/`의 decoder가 그 값을 그대로 받음 |
| Cohere Transcribe 2 연결 | `nn/`의 `ExternalEncoder`를 구현해 encoder 출력과 단어 타임스탬프 head의 입력 두 개를 전달. CTC head는 CPU에서 계산하고, 단어 경계 head는 `boundary.bin`이 있으면 NPU에서 실행 |
| 그래프의 구성 | 이름과 입출력의 번호, 자료형, 크기를 `engine/assets/npu-graphs.txt`에서 읽음. 파일은 크기와 일부 내용으로 구별. 표에 없는 파일을 열 때만 `libQnnSystem.so`로 읽음. 구성이 맞지 않으면 CPU로 실행 |
| 그래프의 길이 | 걸리는 시간은 음성이 아니라 그래프의 길이가 정함. Cohere Transcribe 2는 파일에 길이가 다른 그래프가 여러 개 있으면 음성이 들어가는 가장 짧은 것을 실행. 그래프가 하나인 파일도 사용 가능 |
| Qwen3-ASR 연결 | `nn/`의 `ExternalEncoder`를 구현해 encoder 출력을 전달. 처리 시간의 대부분을 차지하는 decoder(언어 모델)는 CPU에서 실행 |
| 길이 제한 | Cohere Transcribe 2와 Qwen3-ASR의 그래프는 변환할 때 정한 길이(기본 30초)까지 받고, 더 긴 구간은 CPU encoder가 실행 |
| 메모리 한도 | NPU 쪽 프로세서(cDSP)가 32-bit라서 session 하나에 context를 3.75 GB까지 올림. Cohere Transcribe 2의 NPU용 encoder는 합계 4.1 GB라서 session 두 개가 필요하고, QNN이 두 번째 session을 열지 못하면 CPU로 실행. S25에서는 세 개가 모두 올라감 |
| NPU가 없는 기기 | 모델 목록에 NPU 항목이 나오지 않고 모든 모델을 CPU로 실행 |

PC에서는 Qualcomm AI Runtime SDK의 HTP 시뮬레이터로 앱의 실행 코드(`engine/src/npu/`)와 NPU용 encoder를 확인했습니다. 실행 방법은 [tools/npu/README.md](../../tools/npu/README.md#검증)에 있습니다.

| 확인한 것 | 결과 |
|---|---|
| Whisper: AI Hub의 `encoder.bin`을 앱의 실행 코드로 HTP 시뮬레이터에서 실행하고 그 출력으로 decoder 실행 (한국어 10초 샘플) | CPU encoder로 전사한 글과 같음 |
| Cohere Transcribe 2 Nano: 변환한 ONNX(fp32)의 출력과 transcribe.cpp encoder의 출력 | 가장 큰 상대 오차 8.8e-5 |
| Cohere Transcribe 2 Nano: 30초 context binary를 앱의 실행 코드로 HTP 시뮬레이터(fp16)에서 실행 | 글과 단어 타임스탬프 8개가 CPU와 같음. 11초 그래프로 잰 출력의 cosine 유사도 0.9996 이상 |
| Cohere Transcribe 2 Nano: 두 구간으로 나눈 context binary를 같은 방법으로 실행 | 글과 단어 타임스탬프가 CPU와 같음 |
| Cohere Transcribe 2 Nano: 5초, 10초, 20초, 30초 그래프(fp32)의 출력과 transcribe.cpp encoder의 출력 (4.9초, 9.9초, 25.8초 음성) | 음성이 들어가는 모든 길이에서 가장 큰 상대 오차 1.2e-4 |
| Cohere Transcribe 2 Nano: 4.9초 음성을 5초 그래프와 30초 그래프로 HTP 시뮬레이터(fp16)에서 실행 | 기준값과의 cosine 유사도 0.999565, 0.999564 |
| Cohere Transcribe 2 Nano: 그래프 중간값의 크기 | mask 값(30,000)을 빼면 최댓값 2,628로 fp16 범위(65,504) 안 |
| Cohere Transcribe 2: 변환한 ONNX(fp32, 세 구간)의 출력과 transcribe.cpp encoder의 출력 | 가장 큰 상대 오차 4.2e-4 |
| Cohere Transcribe 2: 그래프 중간값의 크기 | tensor 5,280개 모두 fp16 범위 안 |
| Cohere Transcribe 2: context binary 세 개를 HTP 시뮬레이터에서 하나씩 실행해 이음 | 출력의 cosine 유사도 0.998 이상. 글이 CPU와 같고 단어 타임스탬프 7개 가운데 하나가 10 ms 다름 |
| Cohere Transcribe 2: context binary 세 개를 한 번에 올리기 | 시뮬레이터는 session이 하나라 세 번째가 올라가지 않음 |
| Qwen3-ASR 0.6B, 1.7B: 변환한 ONNX(fp32)의 출력과 transcribe.cpp encoder의 출력 | 가장 큰 상대 오차 3.1e-4, 5.8e-5. transcribe.cpp에 맞춰 convolution을 F16으로 계산하고, encoder 가중치를 F32로 푼 GGUF를 기준으로 삼은 값 |
| Qwen3-ASR 0.6B, 1.7B: 그래프 중간값의 크기 | fp16 범위를 넘는 tensor 없음. 가장 큰 값은 mask 값(30,000)이 들어간 tensor |
| Qwen3-ASR 0.6B, 1.7B: context binary를 앱의 실행 코드로 HTP 시뮬레이터(fp16)에서 실행 (한국어 10초, 26초 샘플) | 출력의 cosine 유사도 0.6B 0.99994 이상, 1.7B 0.99990 이상. 그 출력으로 decoder를 실행하면 두 모델 모두 글이 CPU와 같음 |
| Qwen3-ASR 0.6B: GELU 입력을 자르지 않은 그래프를 같은 방법으로 실행 | 26초 샘플에서 cosine 유사도 0.9974. block 14의 GELU 입력이 58까지 커지고 HTP의 fp16 GELU가 그 값에서 틀린 결과를 냄. 그래서 입력을 -5와 5 사이로 자른 값에 GELU를 적용 |

### Galaxy S25의 NPU

2026-12-20과 21에 S25(SM-S931N, Snapdragon 8 Elite, Android 17)를 무선 ADB로 연결해 자동 시험으로 확인한 결과입니다. 기기는 NPU를 `Hexagon HTP v79`로 알렸고, 다섯 모델 모두 NPU 결과 검증을 통과했습니다.

| 모델 | context binary를 올리는 시간 | 전사 결과 |
|---|---|---|
| Cohere Transcribe 2 Nano | 720 MB, 0.4~0.9초 | 글과 단어 타임스탬프 8개가 CPU와 같음 |
| Cohere Transcribe 2 | 1.3 GB 세 개, 하나에 1.6~2.7초 | 글과 단어 타임스탬프가 CPU와 같음(한국어 10초, 26초 샘플) |
| Whisper large-v3-turbo | 1.67 GB, 1.5초 | 글이 CPU와 같음 |
| Qwen3-ASR 0.6B | 372 MB, 0.2~0.4초 | 글이 CPU와 같음(한국어 10초, 26초 샘플) |
| Qwen3-ASR 1.7B | 630 MB, 0.3~0.8초 | 글이 CPU와 같음(한국어 10초, 26초 샘플) |

Qwen3-ASR의 CPU 경로는 Q8_0 가중치와 곱할 때 입력값도 8 bit로 양자화하고 NPU는 같은 가중치를 fp16으로 계산하므로, 두 encoder의 출력은 같은 값이 아닙니다. 다른 음성에서는 글이 달라질 수 있습니다.

속도와 전력은 [속도와 전력](models.md#속도와-전력)에 있습니다.
