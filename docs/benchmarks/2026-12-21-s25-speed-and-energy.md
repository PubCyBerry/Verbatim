---
type: Reference
title: 2026-12-21 Galaxy S25의 모델과 실행 장치별 속도, 전성비
description: v0.6.1로 모델 여섯 개를 CPU, NPU, GPU(Vulkan, OpenCL)에서 실행해 잰 전사 시간과 에너지, Pareto frontier, GPU 결과의 검증
tags: [benchmark, s25, npu, gpu]
---

# 2026-12-21 Galaxy S25의 모델과 실행 장치별 속도, 전성비

S25(SM-S931N, Snapdragon 8 Elite, Android 17)를 무선 ADB로 연결해 모델과 실행 장치의 조합 24개를 앱(v0.6.1)의 성능 측정으로 잰 기록이다.
측정 도구와 계산 방법은 [성능 측정 도구](../../tools/bench/README.md)에 있다.
GPU로 실행하는 기능은 이 결과를 근거로 앱에서 뺐다([ADR-0005](../decisions/0005-drop-gpu-prefer-npu.md)).

## 측정 조건

| 항목 | 값 |
|---|---|
| 기기 상태 | 충전기 분리, 화면 켬, 잠금 해제 |
| 설정 | CPU 스레드 8개, 언어 ko, 단어 타임스탬프와 화자 구분과 중간 결과 끔 |
| 음성 | 내장 한국어 샘플의 5.4초 구간과 21.5초 구간을 45초 이상 번갈아 전사 |
| 온도 | 조합마다 기기 표면 온도(SKIN) 33.9~36.5도에서 시작, 40.3~44.1도에서 종료 |
| 전력 | 배터리 전류와 전압의 곱. 쉴 때의 전력은 전사 직전 10초의 평균(0.67~1.24 W) |
| RTFx | 음성 길이 ÷ 전사 시간. 클수록 빠름 |
| 음성 1분당 에너지 | (전사 중 전력 - 쉴 때의 전력) × 전사 시간 ÷ 음성 길이 × 60 |
| 횟수 | Qwen3-ASR의 CPU와 NPU는 순서를 바꿔 두 번 재고 평균. 나머지 조합은 한 번 |

## 결과

![모델과 실행 장치별 음성 1분 전사 시간](2026-12-21-s25-speed.png)

![모델과 실행 장치별 음성 1분당 에너지](2026-12-21-s25-energy.png)

| 모델 | 실행 장치 | 음성 1분 전사 시간 | RTFx | 전사 중 전력 | 쉴 때 전력 | 음성 1분당 에너지 | 쉴 때 전력 포함 | 21.5초 음성의 encoder, decoder 시간 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Cohere Transcribe 2 Nano Q8_0 | CPU | 4.2초 | 14.4 | 8.76 W | 0.67 W | 33.8 J | 36.6 J | 849 ms, 664 ms |
| Cohere Transcribe 2 Nano Q8_0 | NPU | 1.9초 | 31.1 | 8.35 W | 0.74 W | 14.7 J | 16.1 J | 131 ms, 432 ms |
| Cohere Transcribe 2 Nano Q8_0 | GPU (Vulkan) | 10.4초 | 5.8 | 7.92 W | 0.83 W | 73.6 J | 82.2 J | 2,660 ms, 473 ms |
| Cohere Transcribe 2 Nano Q8_0 | GPU (OpenCL) | 12.7초 | 4.7 | 5.64 W | 0.83 W | 61.2 J | 71.7 J | 410 ms, 4,144 ms |
| Cohere Transcribe 2 Q8_0 | CPU | 13.8초 | 4.3 | 9.20 W | 0.84 W | 115.4 J | 127.0 J | 4,497 ms, 905 ms |
| Cohere Transcribe 2 Q8_0 | NPU | 7.2초 | 8.4 | 6.71 W | 1.06 W | 40.5 J | 48.1 J | 995 ms, 1,005 ms |
| Cohere Transcribe 2 Q8_0 | GPU (Vulkan) | 51.6초 | 1.2 | 7.79 W | 0.73 W | 364.5 J | 402.2 J | 14,673 ms, 861 ms |
| Cohere Transcribe 2 Q8_0 | GPU (OpenCL) | 16.6초 | 3.6 | 6.40 W | 0.92 W | 90.8 J | 106.1 J | 1,110 ms, 4,579 ms |
| Cohere Transcribe 2 Q4_K_M | CPU | 17.4초 | 3.5 | 9.76 W | 1.24 W | 148.3 J | 169.8 J | 5,847 ms, 774 ms |
| Cohere Transcribe 2 Q4_K_M | NPU | 6.9초 | 8.7 | 6.08 W | 0.92 W | 35.7 J | 42.1 J | 949 ms, 1,012 ms |
| Cohere Transcribe 2 Q4_K_M | GPU (Vulkan) | 실행 오류 | | | | | | |
| Cohere Transcribe 2 Q4_K_M | GPU (OpenCL) | 14.4초 | 4.2 | 7.62 W | 0.94 W | 96.2 J | 109.8 J | 1,294 ms, 3,551 ms |
| Whisper large-v3-turbo Q8_0 | CPU | 45.1초 | 1.3 | 9.31 W | 1.19 W | 366.3 J | 420.0 J | 10,098 ms, 1,088 ms |
| Whisper large-v3-turbo Q8_0 | NPU | 4.4초 | 13.8 | 8.79 W | 0.81 W | 34.8 J | 38.3 J | 433 ms, 864 ms |
| Whisper large-v3-turbo Q8_0 | GPU (Vulkan) | 결과가 틀려 쓰지 않음 | | | | | | |
| Whisper large-v3-turbo Q8_0 | GPU (OpenCL) | 44.3초 | 1.4 | 6.64 W | 0.76 W | 260.5 J | 294.0 J | 1,830 ms, 12,812 ms |
| Qwen3-ASR 0.6B Q8_0 | CPU | 13.6초 | 4.4 | 10.41 W | 0.80 W | 129.4 J | 140.5 J | 1,648 ms, 3,367 ms |
| Qwen3-ASR 0.6B Q8_0 | NPU | 9.5초 | 6.3 | 11.45 W | 0.78 W | 101.2 J | 108.7 J | 135 ms, 3,177 ms |
| Qwen3-ASR 0.6B Q8_0 | GPU (Vulkan) | 24.9초 | 2.4 | 7.71 W | 0.79 W | 172.2 J | 191.9 J | 2,500 ms, 5,731 ms |
| Qwen3-ASR 0.6B Q8_0 | GPU (OpenCL) | 93.1초 | 0.6 | 4.17 W | 0.73 W | 320.3 J | 388.3 J | 1,328 ms, 33,524 ms |
| Qwen3-ASR 1.7B Q8_0 | CPU | 25.5초 | 2.4 | 10.99 W | 0.79 W | 260.0 J | 280.0 J | 2,147 ms, 7,056 ms |
| Qwen3-ASR 1.7B Q8_0 | NPU | 21.4초 | 2.8 | 10.62 W | 0.71 W | 211.5 J | 226.7 J | 172 ms, 7,110 ms |
| Qwen3-ASR 1.7B Q8_0 | GPU (Vulkan) | 55.8초 | 1.1 | 8.08 W | 0.67 W | 413.1 J | 450.6 J | 3,620 ms, 15,448 ms |
| Qwen3-ASR 1.7B Q8_0 | GPU (OpenCL) | 142.4초 | 0.4 | 6.13 W | 0.83 W | 754.3 J | 872.6 J | 635 ms, 48,400 ms |

- 모든 모델에서 NPU가 가장 빠르고 에너지도 가장 적게 씀
- Qwen3-ASR은 encoder만 NPU로 옮기므로 줄어드는 폭이 다른 모델보다 작음. CPU와 비교해 0.6B는 시간이 30%, 에너지가 22% 줄고 1.7B는 시간이 16%, 에너지가 19% 줄어듦
- Qwen3-ASR을 두 번 잰 값의 차이. 음성 1분 전사 시간이 0.6B는 CPU 12.9초와 14.2초, NPU 9.4초와 9.5초, 1.7B는 CPU 25.4초와 25.6초, NPU 20.2초와 22.6초
- NPU의 encoder는 정해진 길이의 입력을 받으므로 음성 길이와 무관하게 시간이 일정함. 5.4초 음성과 21.5초 음성의 encoder 시간이 Nano 132 ms와 131 ms, Cohere Transcribe 2 Q8_0 989 ms와 995 ms, Whisper 404 ms와 433 ms
- Whisper는 짧은 구간도 30초 창 전체를 encoder에 넣으므로 CPU에서는 5.4초 음성에 10.1초가 걸림
- GPU (OpenCL)은 encoder가 CPU보다 빠르지만 토큰마다 실행하는 decoder가 느림. Cohere Transcribe 2 Q4_K_M과 Whisper에서만 CPU보다 빠르고, Cohere Transcribe 2 Q8_0까지 세 모델에서 CPU보다 에너지를 적게 씀
- GPU (Vulkan)은 통과한 네 모델 모두에서 CPU보다 느리고 에너지도 많이 씀
- Qwen3-ASR은 처리 시간의 대부분이 decoder(언어 모델)에 있음. CPU로 21.5초 음성을 전사할 때 1.7B는 9.2초 가운데 7.1초, 0.6B는 5.1초 가운데 3.4초
- 시작 온도의 영향이 큼. Nano를 CPU로 33.2도에서 시작하면 음성 1분 전사 시간이 3.4초, 36.4도에서 시작하면 4.2초

## Pareto frontier

속도(음성 1분 전사 시간), 전성비(음성 1분당 에너지), 전사 정확도(한국어 글자 오류율) 세 축에서 다른 조합보다 모두 나쁘지는 않은 조합을 골랐다.
정확도는 이 측정에서 재지 않고 두 자료의 값을 옮겨 적었다.

| 정확도 자료 | 내용 |
|---|---|
| 모델 카드 | Cohere Transcribe 2 모델 카드에 실린 FLEURS 한국어 글자 오류율. 양자화하지 않은 원본 모델의 값이고, Whisper large-v3-turbo는 값이 없어 whisper-large-v3의 값을 씀 |
| catalog | transcribe.cpp의 `catalog/`가 Q8_0 GGUF로 FLEURS 한국어 382문장을 잰 값 |

![속도, 전성비, 전사 정확도의 Pareto frontier](2026-12-21-s25-pareto.png)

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

## GPU 결과의 검증

앱은 GPU에 모델을 처음 올릴 때 내용을 아는 음성 두 개를 전사해 기준 글과 비교했다. 유사도가 0.8보다 낮으면 검증 실패다.

| 모델 | Vulkan | OpenCL |
|---|---|---|
| Cohere Transcribe 2 Nano Q8_0 | 검증 통과 | 검증 통과 |
| Cohere Transcribe 2 Q8_0 | 검증 통과 | 검증 통과 |
| Cohere Transcribe 2 Q4_K_M | 검증 실패. 첫 전사에서 backend error | 검증 통과 |
| Whisper large-v3-turbo Q8_0 | 검증 실패. 두 번째 전사부터 첫 전사의 글을 다시 냄 | 검증 통과 |
| Qwen3-ASR 0.6B Q8_0 | 검증 통과 | 검증 통과 |
| Qwen3-ASR 1.7B Q8_0 | 검증 통과 | 검증 통과 |

실패한 두 조합의 원인은 찾지 못했다.

v0.3.0의 Vulkan 실행에서는 Cohere Transcribe 2 Q8_0의 전사 결과가 `=== === ===`로 채워지고 전사할 때마다 화면이 1~3초 멈췄으며, Whisper large-v3-turbo Q8_0은 오류와 함께 앱이 종료됐다.
위의 값은 다음 수정을 넣은 v0.6.1의 결과다. 수정한 patch는 v0.6.1의 `patches/transcribe.cpp/`에 있다.

| 증상 | 수정 | 근거 |
|---|---|---|
| 깨진 전사 결과 | Vulkan shader의 8-bit vector 연산(`unpack8`, `pack32`)을 정수 연산으로 대체 | llama.cpp PR #30821. Qualcomm driver가 8-bit vector 연산을 잘못 컴파일한다는 보고 |
| 깨진 전사 결과 | Qualcomm driver에서 flash attention shader의 block을 4행으로 축소 | llama.cpp PR #34727 |
| 화면 멈춤 | Vulkan queue를 낮은 global priority로 생성(`VK_KHR_global_priority`), 한 번에 제출하는 연산량의 상한 축소 | 전사 연산이 화면 그리기와 같은 우선순위로 GPU를 차지한 것으로 추정 |
| 화면 멈춤 | OpenCL context를 낮은 priority hint로 생성(`cl_qcom_priority_hint`), 연산 8개마다 `clFlush` | 위와 같음 |
| Vulkan 오류 종료 | OpenCL 백엔드를 두 번째 GPU 경로로 추가 | llama.cpp는 Adreno에 OpenCL 백엔드를 권장 |
| OpenCL로 모델을 올리다 앱 종료 | OpenCL에 올리는 양자화된 가중치를 tensor마다 한 번에 기록 | ggml의 OpenCL 백엔드는 양자화된 tensor를 받을 때 offset과 크기를 무시하고 tensor 전체를 읽음. transcribe.cpp는 가중치를 16 MiB씩 나눠 올리므로 버퍼 밖을 읽음. S25에서 backtrace로 확인 |

## 같이 보기

- [GPU 실행을 빼고 NPU를 우선으로 사용](../decisions/0005-drop-gpu-prefer-npu.md)
- [NPU 실행에서 encoder만 QNN으로 옮기고 decoder는 CPU에 둠](../decisions/0002-run-only-encoder-on-npu.md)
