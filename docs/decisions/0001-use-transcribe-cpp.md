---
type: Decision
title: 전사 런타임으로 transcribe.cpp 채택
description: Cohere Transcribe 2를 Android에서 실행할 런타임으로 transcribe.cpp를 고른 이유와 검토한 선택지
status: superseded by ADR-0008
date: 2026-12-20
tags: [runtime, transcribe-cpp]
---

# 전사 런타임으로 transcribe.cpp 채택

## 맥락과 문제

앱은 Cohere Transcribe 2를 Galaxy S25에서 온디바이스로 실행해야 한다.
비교용으로 Whisper와 Qwen3-ASR도 같은 앱에서 실행한다.
어떤 런타임으로 이 모델들을 실행할지 정해야 한다.

## 결정 요인

- Cohere Transcribe 2의 clean 모드와 언어 자동 감지 지원
- 다른 음성 인식 모델을 같은 API로 실행
- Android의 CPU와 GPU에서 실행

## 검토한 선택지

- transcribe.cpp (ggml, C API)
- sherpa-onnx와 비공식 ONNX int8 변환본
- LiteRT-LM 패키지
- 직접 만든 추론 엔진

## 결정

고른 선택지: "transcribe.cpp (ggml, C API)". 이유: 추론 엔진을 새로 만들지 않고 위의 결정 요인을 모두 만족하는 유일한 선택지다.

### 결과

- 좋은 점: 모델을 추가할 때 런타임을 바꾸지 않아도 됨
- 좋은 점: GPU 실행에 ggml의 Vulkan, OpenCL 백엔드를 그대로 사용
- 나쁜 점: Android 바인딩이 없어 NDK 빌드와 JNI 래퍼(`app/src/main/cpp/verbatim_jni.cpp`)를 직접 관리
- 나쁜 점: 필요한 수정을 `patches/transcribe.cpp/`의 patch로 관리하므로 transcribe.cpp의 버전을 올릴 때마다 patch가 적용되는지 확인해야 함

## 선택지별 장단점

### transcribe.cpp (ggml, C API)

- 좋은 점: Cohere Transcribe 2의 모델 카드에 등재된 런타임
- 좋은 점: clean 모드, 언어 자동 감지, Silero VAD, mmap 로드 지원
- 나쁜 점: Android 바인딩 없음

### sherpa-onnx와 비공식 ONNX int8 변환본

- 나쁜 점: Cohere Transcribe 2의 변환본이 비공식
- 나쁜 점: 언어 지정이 필수라 언어 자동 감지를 쓸 수 없음

### LiteRT-LM 패키지

- 나쁜 점: 공개된 패키지가 영어 전용

### 직접 만든 추론 엔진

- 나쁜 점: GPU에서 실행하려면 ggml의 Vulkan, OpenCL 연산 코드에 해당하는 것을 다시 작성해야 함
- 나쁜 점: NPU에서 실행하려면 직접 만든 엔진도 Qualcomm의 QNN runtime을 거쳐야 함

## 추가 정보

NPU에서 실행하는 방식은 [ADR-0002](0002-run-only-encoder-on-npu.md)에서 따로 정한다.

## 같이 보기

- [ADR-0008](0008-write-own-inference-engine.md): 이 기록을 대체한 결정. 바꾸지 않은 모델은 그때까지 transcribe.cpp로 실행한다
