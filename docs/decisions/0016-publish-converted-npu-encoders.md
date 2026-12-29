---
type: Decision
title: 변환한 NPU용 encoder를 Hugging Face에 공개하고 앱에서 받게 함
description: Cohere Transcribe 2와 Qwen3-ASR의 encoder를 QNN context binary로 변환한 파일을 공개하기로 한 결정, 라이선스마다 지킬 것과 남는 위험
status: accepted
date: 2026-12-28
tags: [npu, qnn, license, release]
---

# 변환한 NPU용 encoder를 Hugging Face에 공개하고 앱에서 받게 함

## 맥락과 문제

NPU는 특정 SoC에 맞춰 미리 컴파일한 파일(QNN context binary)만 실행한다.
기본 모델인 Cohere Transcribe 2 Nano의 파일은 배포하는 곳이 없어, 앱을 설치한 사람은 PC에서 직접 변환해야 NPU를 쓸 수 있었다.

원본 가중치는 모두 Apache-2.0이라 변환해 배포할 수 있다.
변환에 쓴 Qualcomm AI Runtime SDK의 라이선스는 SDK를 따로 배포하는 것을 금지하고, SDK로 만든 결과물의 배포는 허락한다고도 금지한다고도 적지 않았다.

## 검토한 선택지

- Hugging Face에 공개하고 앱에서 받기
- 지금처럼 PC에서 변환해 복사

## 결정

고른 선택지: "Hugging Face에 공개하고 앱에서 받기". 이유: PC 없이 기본 모델을 NPU로 실행하는 방법이 이것뿐이고, 공개를 막는 조항을 찾지 못했다.

2026-12-28에 [taehunkim/verbatim-npu-encoders](https://huggingface.co/taehunkim/verbatim-npu-encoders)를 공개했다.
공개하는 사람은 다음 두 가지를 알고 정했다.

- Qualcomm의 라이선스에 SDK로 만든 결과물을 배포해도 된다는 문장이 없고, 배포의 책임은 올린 사람이 진다.
- 저장소의 주소에 Hugging Face 계정의 이름이 보여, 그 계정과 GitHub의 앱이 이어진다.

앱에서 받는 것은 Cohere Transcribe 2 Nano와 Qwen3-ASR의 파일이다.
Cohere Transcribe 2의 파일도 저장소에 있지만 앱에서 받지 않는다. 4.1 GB를 받아도 전사 시간이 CPU와 비슷하고(21.5초 음성에 1.24초와 1.29초) 여는 시간은 5.6초로 길어진다.

2026-12-29에 Snapdragon 8 Gen 3(Hexagon v75)의 파일을 더했다. 이 세대에서 앱이 받는 것은 Cohere Transcribe 2 Nano뿐이다.
Qwen3-ASR 1.7B는 664 MB를 받아도 CPU보다 5~17%만 빠르고 짧은 음성의 중간 결과는 오히려 늦어 뺐고, 0.6B는 최종 글이 CPU와 달라 뺐다.

공개할 때 지킬 것은 다음과 같다.

| 대상 | 지킬 것 |
| --- | --- |
| 원본 가중치(Apache-2.0) | 라이선스 사본과 바꾼 내용을 함께 배포. Qwen3-ASR은 변환에 쓴 GGUF 저장소의 `NOTICE`도 포함 |
| 이름 | 원본을 만든 곳이 공식으로 낸 것처럼 보이지 않게 "비공식 변환"이라고 표시 |
| Qualcomm AI Runtime SDK | SDK의 라이브러리, header, 문서, 도구는 올리지 않음. 금지 용도가 있음을 알림 |
| 앱 | 저장소의 commit, 크기, SHA-256을 고정해 확인한 파일만 받음 |

### 결과

- 좋은 점: Nano와 Qwen3-ASR을 앱만으로 NPU에서 실행
- 좋은 점: Cohere Transcribe 2는 변환하지 않고 공개한 파일을 복사
- 나쁜 점: 결과물의 배포를 허락하는 문장이 SDK 라이선스에 없어 해석에 기댐. 배포 때문에 생긴 청구는 배포한 사람이 책임짐
- 나쁜 점: 공개한 파일을 지워도 이미 받은 사람의 것은 되돌릴 수 없음
- 나쁜 점: 저장소가 없어지면 앱에서 받을 수 없음

### 확인 방법

- `core/src/catalog.rs`의 시험이 주소에 commit이 고정돼 있는지 확인한다.
- 저장소에 `LICENSE`, `NOTICE`, `SHA256SUMS`가 있다.

## 선택지별 장단점

### Hugging Face에 공개하고 앱에서 받기

- 좋은 점: 모델과 같은 방법으로 받고 이어 받기와 검증이 됨
- 나쁜 점: Qualcomm의 라이선스가 분명하지 않은 부분을 떠안음

### 지금처럼 PC에서 변환해 복사

- 좋은 점: 결과물을 배포하지 않으므로 위의 해석이 필요 없음
- 나쁜 점: SDK 3.1 GB와 Docker가 필요해 대부분의 사용자가 NPU를 쓰지 못함

## 같이 보기

- [ADR-0003](0003-bundle-qnn-runtime.md): QNN runtime을 APK에 넣기로 한 결정
