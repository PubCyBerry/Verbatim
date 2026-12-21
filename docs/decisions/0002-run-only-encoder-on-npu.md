---
type: Decision
title: NPU 실행에서 encoder만 QNN으로 옮기고 decoder는 CPU에 둠
description: Snapdragon NPU로 옮길 범위를 모델의 encoder로 정하고 LiteRT 대신 QNN을 직접 호출하기로 한 이유
status: accepted
date: 2026-12-21
tags: [npu, qnn]
---

# NPU 실행에서 encoder만 QNN으로 옮기고 decoder는 CPU에 둠

## 맥락과 문제

음성 인식 모델은 음성을 수치로 바꾸는 encoder와, 그 수치를 읽어 글자를 만드는 decoder로 나뉜다.
encoder는 음성 구간마다 한 번 실행하고, decoder는 토큰마다 반복해서 실행한다.
Snapdragon의 NPU(Hexagon HTP)는 입력 크기가 고정된 그래프만 실행한다.
모델의 어디까지를 NPU로 옮기고, 어떤 런타임으로 NPU를 호출할지 정해야 한다.

## 결정 요인

- 입력 크기를 고정할 수 있는지
- CPU로 실행할 때와 전사 결과가 같은지
- transcribe.cpp의 decoder와 단어 타임스탬프 계산을 그대로 쓸 수 있는지([ADR-0001](0001-use-transcribe-cpp.md))

## 검토한 선택지

- encoder만 QNN으로 실행
- 모델 전체를 QNN으로 실행
- LiteRT로 NPU 실행

## 결정

고른 선택지: "encoder만 QNN으로 실행". 이유: encoder는 음성의 최대 길이를 정하면 입력 크기가 고정되고, 나머지 계산은 transcribe.cpp에 그대로 둘 수 있다.

Whisper, Cohere Transcribe 2, Qwen3-ASR에 모두 적용한다.
transcribe.cpp에는 encoder의 출력을 밖에서 넘겨받는 API를 patch로 추가한다.

### 결과

- 좋은 점: NPU가 실행하지 못한 구간은 CPU encoder가 이어서 처리
- 좋은 점: 양자화 수준만 다른 모델(Q8_0, Q4_K_M)이 NPU용 encoder 하나를 함께 사용
- 나쁜 점: decoder의 비중이 큰 모델은 효과가 작음. Qwen3-ASR 1.7B는 21.5초 음성의 encoder 시간이 2,147 ms에서 172 ms로 줄지만 전체 전사 시간은 16% 감소
- 나쁜 점: 모델과 SoC마다 NPU용 encoder를 따로 변환해야 함

### 확인 방법

변환한 encoder는 `tools/npu/`의 검증 도구로 transcribe.cpp의 encoder와 비교한다.
기기에서는 앱이 NPU에 모델을 처음 올릴 때 내장 음성을 전사해 기준 글과 비교하고, 다르면 CPU로 연다.

## 선택지별 장단점

### encoder만 QNN으로 실행

- 좋은 점: encoder의 출력만 넘기면 되므로 transcribe.cpp의 수정 범위가 작음
- 나쁜 점: decoder의 시간과 전력은 줄지 않음

### 모델 전체를 QNN으로 실행

- 좋은 점: decoder의 시간과 전력도 줄어들 가능성
- 나쁜 점: decoder는 토큰마다 KV 캐시가 커지므로 고정 크기 그래프로 만들려면 구조를 바꿔야 함
- 나쁜 점: 공개된 Cohere Transcribe 2 변환본이 Snapdragon X Elite와 SM8650용이라 Galaxy S25(SM8750)에서 실행할 수 없음

### LiteRT로 NPU 실행

- 좋은 점: 모델 파일 하나로 NPU, GPU, CPU 실행
- 중립: Snapdragon에서는 LiteRT도 같은 QNN HTP backend를 호출
- 나쁜 점: 모델을 TFLite로 바꾸는 단계가 더 필요함

LiteRT와 QNN 직접 호출의 속도를 비교한 값은 없다.

## 추가 정보

- Qwen3-ASR 1.7B처럼 decoder가 전사 시간의 대부분을 차지하는 모델을 더 빠르게 해야 하면 decoder의 NPU 실행을 다시 검토한다.
- LiteRT는 GPU용 encoder 런타임의 후보로 남긴다. encoder를 연결하는 API가 런타임을 가리지 않으므로 나중에 붙일 수 있다.
- 측정값은 [Galaxy S25의 속도와 전성비](../../README.md#galaxy-s25의-속도와-전성비)에, 변환 방법은 [NPU용 encoder 변환](../../tools/npu/README.md)에 있다.
