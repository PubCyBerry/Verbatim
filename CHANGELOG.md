# Changelog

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
