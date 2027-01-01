---
type: Decision
title: 음성 모델에서 Whisper와 Qwen3-ASR을 빼고 정렬 모델을 없앰
description: 기본 모델보다 정확하지도 빠르지도 않은 Whisper large-v3-turbo와 Qwen3-ASR을 목록과 추론 엔진에서 지우고, 받아 둔 파일을 앱이 지우게 한 결정과 잃는 것
status: accepted
date: 2027-01-02
tags: [speech-model, engine, npu, storage]
---

# 음성 모델에서 Whisper와 Qwen3-ASR을 빼고 정렬 모델을 없앰

## 맥락과 문제

음성 모델의 목록에는 Cohere Transcribe 2, Cohere Transcribe 2 Nano, Qwen3-ASR, Whisper large-v3-turbo, TinyASR이 있었다.
Whisper와 Qwen3-ASR은 구조가 달라 encoder, decoder, 세션, NPU용 encoder를 잇는 코드를 저마다 따로 둔다. 단어의 시각도 내지 못해, Cohere Transcribe 2 Nano를 정렬 모델로 하나 더 열어야 했다.
그런데 기본 모델인 Cohere Transcribe 2 Nano보다 나은 점이 없었다.

| 모델 | FLEURS 한국어 글자 오류율 | S25에서 21.5초를 전사한 시간(CPU, NPU) |
| --- | ---: | ---: |
| Cohere Transcribe 2 Nano | 2.67% | 0.36초, 0.25초 |
| Cohere Transcribe 2 Q8_0 | 2.28% | 1.29초, 1.24초 |
| Whisper large-v3-turbo | 2.69%(large-v3의 값) | 4.33초, 0.71초 |
| Qwen3-ASR 1.7B | 2.67% | 3.77초, 3.70초 |
| Qwen3-ASR 0.6B | 3.28% | 1.59초, 1.51초 |

오류율은 Cohere Transcribe 2의 모델 카드에 실린 값이고, 시간은 [측정 기록](../benchmarks/2026-12-27-s25-speed-and-memory.md)의 값이다.

## 결정 요인

- 사용자가 골라서 얻는 것이 있는지
- 모델 하나를 위해 두는 코드와 시험의 양
- 이미 그 모델을 쓰는 사람의 받아쓰기가 끊기지 않는지

## 검토한 선택지

- 두 모델과 정렬 모델을 모두 지우기
- 목록에서만 숨기고 코드는 두기
- 그대로 두기

## 결정

고른 선택지: "두 모델과 정렬 모델을 모두 지우기". 이유: 정확도와 속도에서 모두 기본 모델에 뒤져 고를 까닭이 없고, 숨기기만 하면 쓰지 않는 코드를 계속 고쳐야 한다. 필요하면 git에서 되살릴 수 있다.

- 남는 음성 모델은 모두 단어의 시각을 스스로 낸다. 그래서 정렬 모델과, 글보다 늦게 오는 단어의 시각을 기다리는 코드를 함께 지운다.
- 없어진 모델을 고른 설정은 기본 모델로 읽는다. 기본 모델이 없으면 받아 둔 다른 모델을 열거나 다운로드를 안내한다.
- 앱을 켤 때 두 모델의 파일, 받다 만 파일, 다시 놓은 가중치, NPU용 encoder를 지운다. 이 앱에서는 열 수 없고, 남기면 사용자가 지울 곳도 없이 공간만 차지하기 때문이다.
- Hugging Face에 올린 변환본은 앞 버전의 앱이 받으므로 그대로 둔다.

### 결과

- 좋은 점: 추론 엔진과 앱의 코드가 줄고, 음성 모델의 구조가 Cohere Transcribe 2와 TinyASR의 둘만 남음
- 좋은 점: 받아 둔 모델마다 저장 공간을 0.9~2.9 GB 돌려받음. 모델과 NPU용 encoder 파일을 더한 크기이고, 다시 놓은 가중치가 있으면 더 늘어남
- 나쁜 점: 사전의 단어를 음성 모델에 미리 알려 주지 못함. Cohere Transcribe 2에는 그런 입력이 없고, 사전의 단어로도 들리는 자리를 다시 묻는 방법만 남음
- 나쁜 점: 녹음을 성격이 다른 모델로 다시 받아써 견주지 못함. 고를 수 있는 것은 Cohere Transcribe 2와 TinyASR뿐임
- 나쁜 점: 두 모델을 다시 쓰려면 앞 버전의 앱을 설치하고 파일을 다시 받아야 함

### 확인 방법

없어진 모델이 저장된 설정을 기본 모델로 읽는지, 앱을 켤 때 그 모델의 파일만 지워지는지를 시험으로 확인한다.
