---
type: Reference
title: 2026-12-23 Cohere Transcribe 2 Nano의 decoder를 NPU에서 실행한 결과
description: Galaxy S25에서 decoder와 단어 경계 head를 NPU 그래프로 실행한 시간과 정확성, decoder를 CPU에 두기로 한 까닭
tags: [benchmark, s25, npu]
---

# 2026-12-23 Cohere Transcribe 2 Nano의 decoder를 NPU에서 실행한 결과

decoder를 NPU에서 실행하면 최종 결과의 해독은 22 ms로 CPU보다 빠르지만, 줄어드는 시간이 약 20 ms이고 받을 파일이 215 MB 늘어난다.
그래서 decoder는 CPU에서 실행한다.

## 조건

- 기기: Galaxy S25(SM-S931N, Snapdragon 8 Elite), 충전기 연결. 전력은 재지 않음
- 모델: Nano. NPU의 encoder와 decoder는 fp16, CPU decoder는 Q8_0, 4 스레드
- 입력: 앱에 넣은 음성 세 개를 1초씩 늘려 가며 전사
- 전사 시간은 한 번씩 잰 값, 그래프의 시간은 되풀이해 실행한 값의 중앙값

## 방법

NPU는 크기가 고정된 그래프만 실행하므로 KV cache를 두지 않고 정해진 수의 토큰을 한 번에 계산한다.
앞선 중간 결과를 초안으로 넣고 자리마다 가장 점수가 높은 다음 토큰을 받아, 초안과 같은 데까지 받아들인다.
초안이 틀리면 실행 횟수만 늘고 글은 토큰을 하나씩 만든 것과 같다.

## 시간

| 그래프 | 실행 한 번 | 비고 |
| --- | ---: | --- |
| 토큰 64개 | 8.1 ms | 그래프 다섯 개가 가중치를 함께 쓰는 파일 |
| 토큰 128개 | 9.2 ms | 위와 같음 |
| cross-attention의 key와 value | 4.9 ms | 음성마다 한 번 |

| 해독 | transcribe.cpp, CPU | NPU |
| --- | ---: | ---: |
| 한국어 25.8초의 최종 결과 | 303 ms | 22 ms |
| 한국어 25.8초의 26번 평균 | 179 ms | 54 ms |
| 영어 25.7초의 26번 평균 | 159 ms | 49 ms |

같은 초안 방법을 쓰는 `verbatim-nn`의 CPU decoder는 초안이 있는 최종 결과에 32~45 ms, 1초 간격의 중간 결과에 평균 29 ms가 걸린다.
이 값은 다른 프로그램으로 다른 때에 잰 것이라 위의 표와 바로 비교할 수 없다.

## 정확성

- NPU encoder의 출력을 함께 읽은 CPU decoder와 글이 63번 가운데 62번 같음. 다른 한 번은 도중에 끊긴 음성의 끝에 붙는 문장부호의 차이
- 단어 경계 head를 NPU에서 실행해도 단어 77개의 시각이 CPU와 모두 같음. encoder와 head의 시간은 269 ms에서 136 ms로 감소

## 그 밖에 확인한 것

- CTC head의 greedy 결과를 초안으로 쓰는 방법은 쓸 수 없다. 한 label이 모든 frame에서 가장 높은 점수를 받는다
- Cohere Transcribe 2(2B)의 decoder는 PC에서 fp32로만 확인했다. 파일은 357 MB다

## 같이 보기

- [NPU용 encoder 변환](../../tools/npu/README.md)
- [NPU 실행에서 encoder만 QNN으로 옮기고 decoder는 CPU에 둠](../decisions/0002-run-only-encoder-on-npu.md)
