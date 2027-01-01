---
type: Reference
title: 모델과 추론 엔진
description: 음성 모델과 언어 모델의 목록, 용량, 오류율, 메모리, 라이선스 안내, 추론 엔진, 속도와 전력을 잰 기록
---

# 모델과 추론 엔진

앱이 받아 쓰는 모델과, 모델을 실행하는 엔진을 설명합니다.

## 모델

| 모델 | 모델 크기 | 양자화 수준 | 모델 용량 | 메모리 사용량 | FLEURS en WER | FLEURS ko CER | 모델 카드 |
|---|---|---|---|---|---|---|---|
| Cohere Transcribe 2 Nano (기본값) | 456M | Q8_0 | 528 MB | | 4.05% | 4.77% | [CohereLabs/cohere-transcribe-2.0-nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) |
| Cohere Transcribe 2 | 2.15B | Q8_0 | 2.35 GB | | 3.27% | 4.05% | [CohereLabs/cohere-transcribe-2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) |
| Cohere Transcribe 2 | 2.15B | Q4_K_M | 1.40 GB | | | | 위와 같음 |
| Qwen3-ASR 1.7B | 2.04B | Q8_0 | 2.19 GB | 2.96 GB | 3.23% | 4.60% | [Qwen/Qwen3-ASR-1.7B](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) |
| Qwen3-ASR 1.7B | 2.04B | Q4_K_M | 1.32 GB | 2.13 GB | | | 위와 같음 |
| Qwen3-ASR 0.6B | 782M | Q8_0 | 850 MB | 1.62 GB | 4.23% | 5.82% | [Qwen/Qwen3-ASR-0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) |
| Whisper large-v3-turbo | 809M | Q8_0 | 886 MB | 1.21 GB | 4.38% | 5.24% | [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo) |
| TinyASR 한국어 | 65M | INT4 | 38 MB | | | | [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) |
| TinyASR 영어 | 63M | INT4 | 33 MB | | | | 위와 같음 |

- 기본값은 S25에서 가장 빠르며, 다른 모델의 정렬 모델로도 쓰이는 모델
- 파일은 TinyASR을 빼고 모두 [handy-computer](https://huggingface.co/handy-computer)가 공개한 GGUF 변환본
- TinyASR 한국어는 만든 쪽이 공개한 파일을 그대로 받음. 한국어만 받아쓰므로 말하는 언어를 다른 것으로 정해도 바뀌지 않음. NPU로 실행하지 않고, S25의 속도와 메모리는 재지 않음. 한국어로만 말할 때 쓰는 모델이라 영어를 섞어 말하면 많이 틀림. 아주 작은 목소리나 짧은 말에서는 글이 나오지 않거나 틀릴 때가 있음. Cohere Transcribe 2 Nano를 받아 두면 글이 나오지 않은 말을 Nano로 다시 받아씀([말소리에서 글이 나오지 않았을 때](dictation-pipeline.md#말소리에서-글이-나오지-않았을-때))
- TinyASR 영어는 영어로만 말할 때 쓰는 모델. 만든 쪽의 영어, 러시아어, 우크라이나어 파일을 받아 영어로만 씀. 합성한 원어민 목소리의 문장 25개에서는 틀린 낱말이 2%로 Cohere Transcribe 2 Nano와 같았음. 한국어와 영어를 섞어 말한 실제 목소리([HiKE](https://huggingface.co/datasets/thetaone-ai/HiKE))에서 영어가 여섯 낱말 넘게 이어진 곳의 틀린 낱말은 11%(Nano는 3%). 한국어 목소리로 합성한 영어에서는 60%가 넘게 틀림
- 오류율은 transcribe.cpp의 `catalog/`에 실린 Q8_0 측정값
- 메모리 사용량은 Android 15 x86_64 에뮬레이터에서 한국어 26초 샘플을 전사하는 동안 앱 프로세스가 쓴 메모리의 최댓값(peak RSS). 1 GB를 1,000,000,000바이트로 센 값으로, 앱의 모델 목록과 같음. 적힌 값은 transcribe.cpp로 실행해 잰 것이고, `nn/`으로 실행한 peak RSS는 없음. `nn/`으로 S25에서 전사한 뒤의 RSS는 [측정 기록](../benchmarks/2026-12-27-s25-speed-and-memory.md)에 있음
- 화자 구분 모델은 [nvidia/Nemotron-3-Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization)의 Q8_0 변환본, 99M, 109 MB
- 모델 목록에 나오는 전사 시간은 S25에서 `nn/`으로 21.5초 음성을 전사한 시간을 1분으로 바꾼 값([측정 기록](../benchmarks/2026-12-27-s25-speed-and-memory.md#모델과-실행-장치별-속도)). 한꺼번에 전사한 값이라, 오래 이어서 전사해 기기가 뜨거워지면 더 걸림. 시간을 잰 S25와 칩이 다른 기기, `nn/`으로 재지 않은 모델, PC에서는 전사 시간이 나오지 않음
- 모델 목록에 나오는 글자 오류율은 모델 카드에 적힌 값으로, 위 표와 다른 자료로 잰 것. TinyASR은 견줄 수 있는 값이 없어 "재지 않음"으로 나옴
- 단어 타임스탬프를 직접 내는 모델은 Cohere Transcribe 2, Cohere Transcribe 2 Nano, TinyASR. 다른 모델은 Cohere Transcribe 2 Nano를 정렬 모델로 씀
- Whisper는 입력을 30초 창에 채워 처리하므로 짧은 구간도 처리 시간이 30초 구간과 비슷함. S25의 CPU에서는 음성 2.4초에 RTFx 0.14(transcribe.cpp로 실행한 사용자 측정, 6스레드)

### 언어 모델

말로 시킨 대로 글을 고치고 받아쓴 글을 자동 포맷으로 정리하는 데 쓸 언어 모델을 모델 목록의 "언어 모델"에서 받고 고릅니다. 고른 모델은 [음성 키보드](../guides/voice-keyboard.md)의 고치기 버튼이 규칙으로 처리하지 못한 지시와 자동 포맷에 씁니다. 자동 포맷에서 네 모델을 견준 결과는 [받아쓴 글을 정리하는 데 사용자가 고른 언어 모델을 씀](../decisions/0022-tidy-with-any-chosen-language-model.md#근거가-된-측정값)에 있습니다. 키보드 없이 실행할 때는 [자동 시험](../development/autotest.md)의 `--es rewrite`를 씁니다. 언어 모델에 맡기는 일과 답을 받아들이는 조건은 [받아쓴 글을 저절로 정리하는 일을 규칙과 언어 모델에 함께 맡김](../decisions/0013-tidy-dictation-with-language-model.md)에, 네 모델을 견준 결과는 [말로 시킨 글 고치기에 쓸 언어 모델 네 개를 목록에 두고 고르게 함](../decisions/0012-choose-language-model-from-list.md)에 있습니다.

| 모델 | 모델 크기 | 양자화 수준 | 받는 용량 | 쓰는 저장 공간 | 답하기 전에 생각하기 | 모델 카드 |
|---|---|---|---|---|---|---|
| Gemma 4 E2B (기본값) | 4.63B | Q4_0 | 3.35 GB | 2.63 GB | 꺼짐 | [google/gemma-4-E2B-it](https://huggingface.co/google/gemma-4-E2B-it) |
| LFM3 1.7B | 1.73B | Q4_0 | 1.05 GB | 1.11 GB | 켜짐 | [LiquidAI/LFM3-1.7B](https://huggingface.co/LiquidAI/LFM3-1.7B) |
| Qwen3 1.7B | 1.72B | Q4_K_M | 1.11 GB | 1.35 GB | 켜짐 | [Qwen/Qwen3-1.7B](https://huggingface.co/Qwen/Qwen3-1.7B) |
| Raon-1 nano | 3.13B | Q4_K_M | 2.08 GB | 2.53 GB | 켜짐 | [KRAFTON/Raon-1-nano](https://huggingface.co/KRAFTON/Raon-1-nano) |

- 처음 열 때 받은 파일을 엔진이 바로 여는 파일로 바꾸고 받은 파일은 지움([기록](../decisions/0014-replace-downloaded-language-model.md)). 바꾸는 동안에는 두 파일이 함께 있으므로 받는 용량과 쓰는 저장 공간을 더한 만큼 비어 있어야 받을 수 있음
- Raon-1 nano는 처음 열 때 가중치 일부를 4비트로 줄인 사본(0.23 GB)도 만듦. 다음 토큰을 고를 때 이것을 먼저 읽어 메모리를 약 0.2 GB 아낌. 저장 공간이 모자라면 만들지 않고, 지워도 다음에 다시 만듦. 모델을 받는 데 필요한 공간에는 넣지 않음
- 모델을 누르면 받기 전에 라이선스의 이름과 조건, 전문의 링크가 나옴
- 메모리가 모자라 Gemma 4 E2B를 열지 못하면 Raon-1 nano를 대용으로 씀. 답하는 동안 올라와 있어야 하는 메모리가 1.75 GB에서 1.24 GB로 줄지만 답이 늦고 뜻이 바뀌는 일이 더 많음
- 답하기 전에 생각할지는 모델을 만든 곳이 권하는 대로 앱이 정함. 생각하면 까다로운 지시를 더 잘 따르지만 답이 늦어짐. 자동 포맷에서는 늘 끔
- 자동 포맷을 켜 두었으면 말하는 도중에 미리 열기 시작함. 고치기 버튼을 누를 때도 미리 엶
- 모델은 쓸 때만 열고, 쓰지 않거나 메모리가 모자라면 닫음([백그라운드 동작](background-work.md))

## 런타임 선택

모델은 모두 [직접 만든 추론 엔진](../decisions/0008-write-own-inference-engine.md) `nn/`으로 실행합니다. v0.6.1까지는 [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp)(ggml)로 실행했고, `nn/`이 모델마다 같은 결과를 내는지 transcribe.cpp의 결과와 비교하는 시험을 `nn/tests/`에 두었습니다.

`nn/`은 기기가 지원하는 명령어(dotprod, i8mm)를 실행 중에 확인해 커널을 고릅니다. 둘 다 없는 기기에서도 같은 결과를 내지만 더 느립니다.

## 속도와 전력

Galaxy S25에서 모델마다 전사하는 시간, 모델을 여는 시간, 메모리를 잰 값은 [2026-12-27의 측정 기록](../benchmarks/2026-12-27-s25-speed-and-memory.md)에 있습니다.

![모델과 실행 장치별 21.5초 음성의 전사 시간](../benchmarks/2026-12-27-s25-speed.png)

전력과 전성비는 v0.6.1로 잰 값만 있습니다. v0.6.1은 모든 모델을 transcribe.cpp로 실행하고 음성과 전원의 조건도 달라, 위의 측정 기록과 비교할 수 없습니다. v0.6.1에서는 모든 모델이 NPU에서 CPU보다 에너지를 적게 썼고, 기본 모델이 에너지를 가장 적게 썼습니다. 그 값과 GPU의 값, 정확도까지 넣은 Pareto frontier는 [2026-12-21의 측정 기록](../benchmarks/2026-12-21-s25-speed-and-energy.md)에, 측정 도구와 계산 방법은 [tools/bench/README.md](../../tools/bench/README.md)에 있습니다.
