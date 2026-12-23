---
type: Decision
title: GPU 실행을 빼고 NPU를 우선으로 사용
description: 모델을 실행하는 장치에서 GPU(Vulkan, OpenCL)를 빼고, NPU가 있으면 NPU를, 없으면 CPU를 앱이 스스로 고르기로 한 결정과 근거가 된 측정값
status: accepted
date: 2026-12-22
tags: [gpu, npu, runtime]
---

# GPU 실행을 빼고 NPU를 우선으로 사용

## 맥락과 문제

앱은 모델을 CPU, GPU(ggml의 Vulkan과 OpenCL 백엔드), NPU에서 실행할 수 있고, 사용자가 설정에서 실행 장치를 고른다.
Galaxy S25에서 모델 여섯 개를 세 장치로 실행해 재 보니 GPU는 처리 속도와 전성비가 모두 NPU보다 나빴다.
GPU 실행을 계속 지원할지, 실행 장치를 누가 고를지 정해야 한다.

## 결정 요인

- Galaxy S25에서 잰 [음성 1분 전사 시간과 음성 1분당 에너지](../benchmarks/2026-12-21-s25-speed-and-energy.md)
- 전사 결과가 올바른지
- 사용자가 고르고 이해해야 하는 설정의 수
- 관리해야 하는 patch와 빌드 의존성

## 검토한 선택지

- GPU 실행을 빼고 NPU, CPU 순서로 자동 선택
- OpenCL 백엔드만 남김
- 세 장치를 모두 두고 사용자가 선택

## 결정

고른 선택지: "GPU 실행을 빼고 NPU, CPU 순서로 자동 선택". 이유: 잰 모델 여섯 개 모두에서 NPU가 가장 빠르고 에너지도 가장 적게 쓰며, GPU가 NPU보다 나은 조합이 없다.

NPU로 실행하려면 기기의 NPU와 모델의 NPU용 encoder가 모두 있어야 한다. 하나라도 없거나 NPU 결과의 검증에 실패하면 CPU로 실행한다.

### 결과

- 좋은 점: 실행 장치를 고르는 설정이 없어지고, 앱이 가장 빠른 장치를 고름
- 좋은 점: GPU용 patch 다섯 개, shader를 컴파일하는 단계, Vulkan과 SPIR-V와 OpenCL header가 필요 없어짐
- 나쁜 점: NPU용 encoder가 없으면 Cohere Transcribe 2(Q8_0, Q4_K_M)와 Whisper large-v3-turbo는 OpenCL로 실행할 때보다 에너지를 더 씀
- 나쁜 점: Adreno가 아닌 GPU에서 얻을 수 있는 이득은 확인하지 않고 포기함

### 확인 방법

- `cargo xtask apk`으로 만든 APK의 `libverbatim.so`에 Vulkan과 OpenCL 백엔드가 들어 있지 않다.
- 자동 시험의 `AUTOTEST_BEGIN` 줄에 적힌 `backend`가 NPU용 encoder가 있는 모델에서는 `NPU`, 없는 모델에서는 `CPU`다.

## 선택지별 장단점

### GPU 실행을 빼고 NPU, CPU 순서로 자동 선택

- 좋은 점: 화면이 GPU를 쓰는 동안 전사가 GPU를 함께 차지해 화면이 멈추는 문제가 생기지 않음
- 나쁜 점: 장치를 비교해 보려면 자동 시험의 `--es device`를 써야 함

### OpenCL 백엔드만 남김

- 좋은 점: Whisper large-v3-turbo의 음성 1분당 에너지가 CPU 366.3 J에서 260.5 J로 줄어듦
- 나쁜 점: 토큰마다 실행하는 decoder가 느려 Qwen3-ASR의 전사 시간이 CPU의 5.6~6.8배
- 나쁜 점: 가중치를 올리는 코드와 kernel을 만드는 단계의 patch를 계속 관리해야 함

### 세 장치를 모두 두고 사용자가 선택

- 좋은 점: 기기와 모델에 맞는 장치를 직접 비교할 수 있음
- 나쁜 점: S25에서는 GPU를 골라서 나아지는 경우가 없음
- 나쁜 점: Vulkan은 Cohere Transcribe 2 Q4_K_M에서 오류를 내고 Whisper large-v3-turbo에서 틀린 결과를 냄

## 추가 정보

- transcribe.cpp를 고를 때의 결정 요인 가운데 "Android의 CPU와 GPU에서 실행"은 쓰지 않게 된다. 런타임을 고른 결정([ADR-0001](0001-use-transcribe-cpp.md))은 그대로 유효하다.
- GPU 실행을 다시 검토하는 조건은 GPU가 NPU보다 빠르거나 에너지를 적게 쓰는 새 측정값이다.
