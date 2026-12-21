# Changelog

## [0.6.1](https://github.com/PubCyBerry/Verbatim/compare/v0.6.0...v0.6.1) (2026-12-21)


### Bug Fixes

* **npu:** Qwen3-ASR의 외부 encoder 경로에서 configure_sched_n_threads 호출 ([#14](https://github.com/PubCyBerry/Verbatim/issues/14)) ([62ae2f3](https://github.com/PubCyBerry/Verbatim/commit/62ae2f3847439d62aac9852c39ff36a0e7978457))

## [0.6.0](https://github.com/PubCyBerry/Verbatim/compare/v0.5.0...v0.6.0) (2026-12-20)


### Features

* **app:** runBench와 tools/bench로 Galaxy S25의 속도와 전성비 측정 ([#12](https://github.com/PubCyBerry/Verbatim/issues/12)) ([01998ff](https://github.com/PubCyBerry/Verbatim/commit/01998ff25db5f68713c35ad5bc1811e8f5d027f4))
* **npu:** QwenEncoder로 Qwen3-ASR encoder를 NPU에서 실행 ([#13](https://github.com/PubCyBerry/Verbatim/issues/13)) ([68c1a0b](https://github.com/PubCyBerry/Verbatim/commit/68c1a0bf160b76a67e60eec4407cc76fcc5c6bdf))


### Bug Fixes

* **gpu:** DeviceCheck가 내용이 다른 음성 두 개를 이어서 전사해 확인 ([#10](https://github.com/PubCyBerry/Verbatim/issues/10)) ([b0ddece](https://github.com/PubCyBerry/Verbatim/commit/b0ddecef2b8228cd0fb2bd2367bec03b94c8fae2))

## [0.5.0](https://github.com/PubCyBerry/Verbatim/compare/v0.4.0...v0.5.0) (2026-12-20)


### Features

* **app:** SpeakerLabeler로 화자 구분, 메시지에 화자 번호 표시 ([#9](https://github.com/PubCyBerry/Verbatim/issues/9)) ([dcc6808](https://github.com/PubCyBerry/Verbatim/commit/dcc6808ca816e80a0dc12e8d301099fc286b1898))
* **engine:** 실행 장치에 NPU 추가 (Snapdragon 8 Elite, encoder를 QNN으로 실행) ([a846314](https://github.com/PubCyBerry/Verbatim/commit/a8463144fa517a1903886e2a7db727863a526308))
* **model:** Whisper large-v3-turbo의 NPU용 encoder 받기 ([a846314](https://github.com/PubCyBerry/Verbatim/commit/a8463144fa517a1903886e2a7db727863a526308))
* **tools:** Cohere Transcribe 2의 encoder를 NPU용으로 변환하는 도구 ([a846314](https://github.com/PubCyBerry/Verbatim/commit/a8463144fa517a1903886e2a7db727863a526308))


### Bug Fixes

* **gpu:** OpenCL로 모델을 올리다 앱이 종료되는 문제 수정 ([a846314](https://github.com/PubCyBerry/Verbatim/commit/a8463144fa517a1903886e2a7db727863a526308))

## [0.4.0](https://github.com/PubCyBerry/Verbatim/compare/v0.3.0...v0.4.0) (2026-12-19)


### Features

* **engine:** GPU에 모델을 처음 올릴 때 전사 결과를 검증하고 틀리면 CPU로 열기 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))
* **engine:** 실행 장치에 Adreno용 GPU(OpenCL) 추가 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))
* **model:** Qwen3-ASR 1.7B Q4_K_M 추가 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))
* **ui:** 단어 타임스탬프를 내지 않는 모델도 정렬 모델로 단어별 시각 표시 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))


### Bug Fixes

* **engine:** Adreno의 Vulkan에서 전사 결과가 깨지고 화면이 멈추던 문제의 수정 적용 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))
* **pipeline:** 최종 결과를 늦추는 느린 중간 결과 건너뛰기 ([21edad1](https://github.com/PubCyBerry/Verbatim/commit/21edad152461f0bf5874c56677cf224c2d8b8d9a))

## [0.3.0](https://github.com/PubCyBerry/Verbatim/compare/v0.2.0...v0.3.0) (2026-12-19)


### Features

* **audio:** 스테레오 마이크 입력 추가 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **engine:** 실행 장치 설정 추가, GPU(Vulkan)로 모델 실행 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **ui:** 공유, 복사, 샘플 재생 버튼 삭제 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **ui:** 단어 타임스탬프를 메시지에서 펼쳐 표시 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **ui:** 모델 목록을 모델당 두 줄로 축소 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))
* **ui:** 전사 결과를 구간 하나가 메시지 하나인 목록으로 표시 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))


### Bug Fixes

* **ui:** 설정 패널과 모델 목록을 위로 던지면 계속 떨리던 문제 수정 ([d4c2669](https://github.com/PubCyBerry/Verbatim/commit/d4c2669018a74c5c62fdb53e4a35f190619f3bd9))

## [0.2.0](https://github.com/PubCyBerry/Verbatim/compare/v0.1.0...v0.2.0) (2026-12-19)


### Features

* **audio:** 작은 소리 자동 증폭 추가, 음성 판정 임계값의 기본값을 0.4로 변경 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* **model:** Qwen3-ASR 1.7B, 0.6B와 Whisper large-v3-turbo 추가 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* **ui:** 듣는 동안 입력 크기 막대와 수치 표시 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* **ui:** 메인 화면의 모델 카드에 로드 시간, 평균 RTF, 메모리 표시 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* **ui:** 모델 목록을 사양 표가 있는 카드로 재구성 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
* 음성 명령과 모델 파일에서 가져오기 삭제 ([6b11d6b](https://github.com/PubCyBerry/Verbatim/commit/6b11d6bbacf7926c8b4b2a332ecb044a06bfb7d6))
