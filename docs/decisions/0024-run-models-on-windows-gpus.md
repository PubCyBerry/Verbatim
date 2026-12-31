---
type: Decision
title: Windows의 GPU 실행에 Direct3D 12의 compute shader 채택
description: Windows 앱에서 모델을 내장 GPU와 외장 GPU로 실행할 때 Direct3D 12를 쓰고, shader는 HLSL로 직접 써서 개발할 때 컴파일하기로 한 결정
status: accepted
date: 2026-12-31
tags: [gpu, windows, runtime]
---

# Windows의 GPU 실행에 Direct3D 12의 compute shader 채택

## 맥락과 문제

Windows 앱에는 NPU 실행이 없어 모델을 CPU로만 실행한다.
PC에는 GPU가 있는 경우가 많고, GPU를 쓰면 Cohere Transcribe 2 2.15B와 언어 모델의 시간을 줄일 수 있다([#740](https://github.com/PubCyBerry/Verbatim/issues/740)).
[ADR-0005](0005-drop-gpu-prefer-npu.md)는 NPU가 더 빠르고 에너지를 적게 쓰는 휴대폰에서 GPU를 뺐다. Windows 앱에는 그 근거가 맞지 않는다.
[ADR-0008](0008-write-own-inference-engine.md)에 따라 계산은 직접 만든다. GPU를 어떤 API로 부를지 정해야 한다.

## 결정 요인

- Intel과 AMD의 내장 GPU, NVIDIA와 AMD의 외장 GPU에서 모두 실행되는지
- Windows 10과 11에서 사용자가 따로 설치할 것이 없는지
- Rust에서 C++ 없이 부를 수 있는지
- 8비트와 4비트 가중치의 곱을 빠르게 하는 명령을 쓸 수 있는지
- GPU가 없는 PC와 CI에서 결과를 시험할 수 있는지
- macOS, Linux, Android에서도 쓸 수 있는지

## 검토한 선택지

- Direct3D 12
- Vulkan
- CUDA

## 결정

고른 선택지: "Direct3D 12". 이유: Windows에 들어 있어 설치할 것이 없고, 세 회사의 내장 GPU와 외장 GPU를 한 코드로 실행하며, GPU가 없는 곳에서도 같은 shader를 시험할 수 있다.

- shader는 HLSL로 쓰고 Shader Model 6.4를 기준으로 한다. Windows 10에 들어 있는 Direct3D 12는 6.5까지만 지원한다. 6.4에는 8비트 정수 네 쌍을 곱해 더하는 `dot4add_i8packed`가 있고, 16비트 실수와 wave 연산은 장치에 물어보고 쓴다.
- shader는 개발할 때 Windows SDK의 `dxc`로 DXIL까지 컴파일해 저장소에 둔다. 앱은 컴파일러를 포함하지 않는다. DXIL을 GPU의 명령으로 바꾸는 일은 드라이버가 처음 실행할 때 한다.
- 모델의 코드는 Direct3D 12를 직접 부르지 않고 trait `Gpu`(`nn/src/gpu/mod.rs`)만 부른다. 버퍼 만들기, 올리기, 계산 하나 맡기기, 읽어 오기만 있고, 다른 API를 더할 때는 이 trait을 구현한다.
- 행렬 전용 연산 장치는 처음에는 쓰지 않는다. Shader Model 6.10의 LinAlg Matrix를 드라이버가 널리 지원하면 행렬곱 shader만 하나 더한다.
- GPU를 쓸 수 없거나, 메모리가 모자라거나, 실행하는 중에 장치를 잃으면 CPU로 실행한다.

### 결과

- 좋은 점: 내장 GPU와 외장 GPU가 같은 shader를 씀
- 좋은 점: Windows 11에 들어 있는 소프트웨어 장치(WARP)로 GPU가 없는 PC에서도 shader의 결과를 시험할 수 있음. Windows 10에 들어 있는 WARP는 Shader Model 6.2까지라 시험에 쓰지 못함
- 좋은 점: 남은 GPU 메모리를 운영체제가 알려 주므로(`QueryVideoMemoryInfo`) 다른 프로그램의 몫을 남길 수 있음
- 나쁜 점: 행렬 전용 연산 장치를 쓰지 않는 동안 입력을 한꺼번에 읽는 계산이 Vulkan보다 느릴 수 있음
- 나쁜 점: Linux와 Android에서 GPU를 쓰려면 API를 부르는 코드를 Vulkan으로 하나 더 만들어야 함
- 나쁜 점: 회사마다 드라이버가 달라 실제 내장 GPU에서 따로 확인해야 함

### 확인 방법

- `nn/src/gpu/`의 시험이 WARP로 계산한 결과를 CPU의 결과와 비교한다. 실제 GPU의 결과는 `nn/examples/gpu.rs`가 비교한다.
- `bash scripts/shaders.sh --check`가 HLSL을 다시 컴파일해 저장소의 DXIL과 바이트까지 같은지 본다. 컴파일러의 버전은 이 스크립트에 있다.
- 실제 Intel과 AMD의 내장 GPU에서 같은 음성의 글이 CPU와 같은지 본다.

## 선택지별 장단점

### Direct3D 12

- 좋은 점: Rust의 `windows` crate로 부를 수 있음
- 좋은 점: LinAlg Matrix가 2026-12-02에 [정식으로 나와](https://devblogs.microsoft.com/directx/agility-sdk-1-621-retail-and-shader-model-6-10/) 나중에 행렬 전용 연산 장치를 쓸 수 있음
- 나쁜 점: 2026년 12월에 NVIDIA는 개발자용 드라이버에서만 LinAlg Matrix를 지원하고, 쓰려면 Agility SDK의 DLL을 앱과 함께 넣어야 함

### Vulkan

- 좋은 점: Linux와 Android에서도 쓰고, 변환 라이브러리(MoltenVK)를 함께 넣으면 macOS에서도 씀
- 좋은 점: 지금의 드라이버에서 행렬 전용 연산 장치(`VK_KHR_cooperative_matrix`)를 쓸 수 있음. [llama.cpp의 측정](https://github.com/ggml-org/llama.cpp/pull/14001)에서 Intel Xe2는 입력을 읽는 속도가 2.8~3.3배가 되었고, 토큰을 만드는 속도는 거의 같았음
- 나쁜 점: 같은 확장이 [드라이버와 세대에 따라 느려지거나 틀린 결과를 내](https://github.com/ggml-org/llama.cpp/commit/cdc036b0b9d7947299ec2b2a8840113e22469ed6) 장치마다 예외를 두어야 함
- 나쁜 점: 드라이버가 설치해야 쓸 수 있고, Windows에 소프트웨어 장치가 없음
- 나쁜 점: Windows SDK의 `dxc`는 SPIR-V를 만들지 못해 다른 컴파일러가 필요함

### CUDA

- 좋은 점: NVIDIA GPU의 기능을 모두 쓸 수 있음
- 나쁜 점: Intel과 AMD의 GPU에서 실행되지 않아 내장 GPU용 코드를 하나 더 만들어야 함

## 추가 정보

Windows는 GPU가 [2초 동안 답하지 않으면](https://learn.microsoft.com/en-us/windows-hardware/drivers/display/timeout-detection-and-recovery) GPU를 다시 시작한다. 세 API가 모두 같은 제한을 받으므로, 한 번에 맡기는 계산을 짧게 나눈다.

Vulkan을 다시 검토하는 조건은 Linux나 Android의 GPU 실행이 필요해지거나, LinAlg Matrix의 지원이 늘지 않아 내장 GPU에서 기대한 속도가 나오지 않는 경우다.
