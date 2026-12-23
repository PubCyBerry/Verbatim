---
type: Decision
title: transcribe.cpp를 Rust와 arm64 어셈블리로 직접 만든 추론 엔진으로 대체
description: 모델을 실행하는 transcribe.cpp(C++)를 직접 만든 엔진 nn으로 모델마다 차례로 바꾸기로 한 결정, 근거가 된 S25 측정값과 가중치를 저장하는 방식
status: accepted
date: 2026-12-23
tags: [runtime, rust, assembly, performance]
---

# transcribe.cpp를 Rust와 arm64 어셈블리로 직접 만든 추론 엔진으로 대체

## 맥락과 문제

앱은 [ADR-0001](0001-use-transcribe-cpp.md)에 따라 transcribe.cpp(ggml)로 모델을 실행한다.
[ADR-0004](0004-rewrite-in-rust-with-tauri.md)에서 앱을 Rust로 다시 작성할 때도 이 C++ 라이브러리는 그대로 두었다.
사용자는 모든 부분을 Rust와 어셈블리로 직접 만들어 S25와 같은 arm64 기기에 맞추기로 했다.
ADR-0001에서 직접 만든 엔진의 단점으로 든 GPU 실행은 [ADR-0005](0005-drop-gpu-prefer-npu.md)에서 앱에서 빠졌다.
모델을 실행하는 코드를 무엇으로 둘지 다시 정해야 한다.

## 결정 요인

- S25에서 전사하는 시간. encoder를 NPU로 옮긴 뒤로는 토큰을 만드는 decoder가 시간의 큰 부분을 차지함
- 말하는 동안 같은 구간을 처음부터 여러 번 전사하는 받아쓰기의 특성을 이용할 수 있는지
- 결과가 transcribe.cpp와 같은지
- 음성 인식 모델과 글 다듬기 모델을 같은 부품으로 실행할 수 있는지

## 검토한 선택지

- 직접 만든 엔진
- transcribe.cpp에 patch를 더해 빠르게 만들기
- transcribe.cpp 유지

## 결정

고른 선택지: "직접 만든 엔진". 이유: 받아쓰기의 특성에 맞춘 실행 방법을 모두 넣을 수 있고, 같은 기기에서 transcribe.cpp보다 빠르면서 내장 음성에서 같은 글을 낸다.

- 엔진은 `nn/`에 둔다. CPU마다 다른 코드는 `nn/src/kernels/` 안에만 둔다.
- 모델마다 차례로 바꾼다. Cohere Transcribe 2와 글 다듬기 모델, Qwen3-ASR, Whisper, 화자 구분 모델의 순서다. 바꾸지 않은 모델은 transcribe.cpp로 실행하고, 모두 바꾸면 transcribe.cpp와 그 patch, C++ 빌드를 지운다.
- 모델을 바꿀 때마다 transcribe.cpp가 같은 음성에서 낸 중간값과 글을 기준값으로 남기고 비교한다.
- 모델 파일은 GGUF를 그대로 쓴다. 가중치는 모델을 열 때 커널이 읽는 순서로 메모리에 다시 놓고, 파일로 저장하지 않는다.
- 같은 구간의 앞선 중간 결과를 초안으로 넣고 여러 토큰을 한 번에 검증한다. 받아들이는 토큰은 decoder가 고른 것과 같은 토큰뿐이라 초안은 결과를 바꾸지 않는다.

S25에서 Cohere Transcribe 2 Nano Q8_0으로 26초 한국어 음성을 1초씩 늘려 가며 전사한 시간이다.
2026-12-23에 CPU 4스레드로 한 번씩 쟀고, 재는 동안 CPU 클럭의 한도가 2.0 GHz까지 내려갔다.

| 엔진 | 최종 결과(단어 타임스탬프 포함) | 중간 결과 평균 |
| --- | ---: | ---: |
| transcribe.cpp, CPU | 2,879 ms | 1,290 ms |
| 직접 만든 엔진, CPU | 688 ms | 329 ms |
| 직접 만든 엔진, NPU encoder | 156 ms | 133 ms |

### 결과

- 좋은 점: 중간 결과를 초안으로 쓰면 decoder를 실행하는 횟수가 7분의 1쯤으로 줄어듦
- 좋은 점: 음성 인식 모델과 글 다듬기 모델이 decoder, 추측 해독, 커널을 함께 씀
- 나쁜 점: 새 모델을 더할 때 모델의 구조를 직접 옮기고 원래 구현과 비교해야 함
- 나쁜 점: 모든 모델을 바꿀 때까지 두 엔진을 함께 빌드함
- 나쁜 점: 가중치를 메모리에 다시 놓으므로 encoder까지 CPU로 실행하면 가중치의 크기만큼 메모리를 더 씀

### 확인 방법

- `nn/tests/reference.rs`가 encoder의 출력, decoder의 점수, 글, 단어 타임스탬프를 transcribe.cpp의 결과와 비교한다.
- 커널의 시험이 어셈블리의 결과를 순수 Rust 구현과 비트까지 비교한다.
- 자동 시험의 `--ez oldEngine true`로 앱에서 두 엔진의 속도를 비교한다.

화자 구분까지 옮겨 transcribe.cpp를 지울 때 기준값을 만드는 도구와 `--ez oldEngine`도 함께 지운다.
그때까지 만든 기준값은 보관해 시험에 계속 쓰고, 새 기준값이 필요하면 지우기 전의 커밋에서 만든다.

## 선택지별 장단점

### transcribe.cpp에 patch를 더해 빠르게 만들기

- 좋은 점: 지원하는 모델을 그대로 씀
- 나쁜 점: transcribe.cpp는 CPU에서 토큰을 실행할 때마다 계산 그래프를 다시 만들어, 실행 방법을 바꾸려면 patch가 라이브러리의 여러 부분에 걸침
- 나쁜 점: C++ 코드가 남음

### transcribe.cpp 유지

- 좋은 점: 추가로 할 일이 없음
- 나쁜 점: decoder의 시간이 줄지 않음

## 추가 정보

NPU가 없는 기기에서 큰 모델의 메모리가 문제가 되면, 모델을 받은 직후 가중치를 커널이 읽는 순서로 한 번 바꿔 저장하고 원본을 지우는 방법을 검토한다.
이 방법은 저장 공간을 늘리지 않고, 가중치를 mmap으로 읽을 수 있다.

다시 놓은 가중치를 파일로 저장하지 않는다는 항목은 [ADR-0010](0010-keep-packed-weights-in-files.md)이 바꾼다.
