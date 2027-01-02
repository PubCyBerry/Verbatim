---
type: Reference
title: 라이선스와 출처
description: 모델, 라이브러리, 샘플 음성, 낱말 목록, 아이콘의 라이선스와 출처
---

# 라이선스와 출처

앱과 저장소에 쓴 구성 요소의 라이선스와 출처를 적었습니다.

앱의 화면에는 보여 주지 않습니다. 앱에 넣은 낱말 목록과 모델의 출처(`NOTICE.txt`)와 라이선스의 전문(`Apache-2.0.txt`, `Pretendard-OFL-1.1.txt`)은 APK의 `assets/licenses/`와 Windows용 압축 파일의 `licenses/`에 들어 있습니다. 배포의 조건이므로 빼지 않습니다.

| 구성 요소 | 라이선스 | 출처 |
|---|---|---|
| Cohere Transcribe 2 가중치 | Apache-2.0 | CohereLabs/cohere-transcribe-2.0, cohere-transcribe-2.0-nano, GGUF 변환 handy-computer |
| TinyASR의 코드와 가중치 | Apache-2.0 | 코드 dkaraush/tinyasr(`nn/src/tiny/`에 옮김), 가중치 TelegramMessenger/TinyASR. 가중치는 APK에 넣지 않고 앱에서 받음 |
| Gemma 4 E2B 가중치 | Apache-2.0 | GGUF google/gemma-4-E2B-it-qat-q4_0-gguf. APK에 넣지 않고 앱에서 받음 |
| Raon-1 nano 가중치 | Apache-2.0 | KRAFTON/Raon-1-nano, GGUF KRAFTON/Raon-1-nano-gguf. APK에 넣지 않고 앱에서 받음 |
| LFM3 1.7B 가중치 | LFM Open License v1.0. 연 매출이 1천만 달러 이상인 회사는 상업적으로 쓸 수 없음 | LiquidAI/LFM3-1.7B, GGUF LiquidAI/LFM3-1.7B-GGUF. APK에 넣지 않고 앱에서 받음 |
| Qwen3 1.7B 가중치 | Apache-2.0 | Qwen/Qwen3-1.7B, GGUF 변환 unsloth. APK에 넣지 않고 앱에서 받음 |
| Unicode 표(`nn/assets/unicode.bin`) | MIT | handy-computer/transcribe.cpp v0.6.0 (`fcdf11c`)의 표를 옮김(`nn/examples/pack_unicode.rs`) |
| Silero VAD v6.2 | MIT | snakers4/silero-vad, handy-computer의 GGUF에서 가중치만 옮김(`nn/examples/pack_vad.rs`). GGUF는 v0.6.1 태그의 `app/src/main/assets/silero-vad-v6.2-F32.gguf`(SHA-256 `0d871a800c420fdd5d1b17a3aea4296d1c39608f0ff4a9295eb76457eb1c88e6`) |
| Nemotron 3 Diarization 가중치 | OpenMDW-1.1 | nvidia/Nemotron-3-Diarization, GGUF 변환 handy-computer. APK에 넣지 않고 앱에서 받음 |
| CAM++의 코드와 가중치 (APK에 포함) | Apache-2.0 | 코드는 modelscope/3D-Speaker의 구조를 `nn/src/voice.rs`에 옮김. 가중치는 ModelScope의 `iic/speech_campplus_sv_zh_en_16k-common_advanced`에 있는 `campplus_cn_en_common.pt`(SHA-256 `92f29b94e6948786a26778c9e302525d185bb08c8b9f5252ed98776902840199`)를 `tools/voice/convert.py`로 바꿔 `nn/assets/campplus-f16.gguf`에 둠(SHA-256 `35525697a71babcecd4053b2635564e3f6cf961356a44eca83e8c37325d12670`). 전문은 아래 낱말 목록의 것과 같은 파일에 있음 |
| 샘플 음성 | CC BY 4.0 | Google FLEURS test split (모델 저장소의 예제 클립) |
| QNN runtime 라이브러리 (APK에 포함) | Qualcomm AI Runtime의 license (비공개 소프트웨어, 재배포 조건은 AAR의 `LICENSE.pdf`) | Maven `com.qualcomm.qti:qnn-runtime` 2.53.0 |
| QNN header (빌드에 사용, 저장소에 없음) | 위와 같음 | Qualcomm AI Runtime SDK 2.53.0.261127 |
| 자판의 한국어 낱말 목록 (APK에 포함) | 공공누리 제1유형(출처 표시) | 국립국어원 ["현대 국어 사용 빈도 조사"](https://korean.go.kr/front/etcData/etcDataView.do?etc_seq=60)(2002)의 낱말과 빈도를 고르고, 직접 적은 낱말을 더함 |
| 자판의 영어 낱말 목록 (APK에 포함) | Apache-2.0. Copyright 2008 The Android Open Source Project | AOSP LatinIME의 [`en_US_wordlist.combined.gz`](https://android.googlesource.com/platform/packages/inputmethods/LatinIME/+/refs/heads/main/dictionaries/)에서 고르고, 직접 적은 낱말을 더함. 자판이 이어 누를 글쇠를 짐작하는 처음 값(`core/src/keys/first.bin`)도 이 빈도로 셈. 전문은 `core/src/keys/lexicon/LICENSE-APACHE`에 있음 |
| Cohere Transcribe 2와 Cohere Transcribe 2 Nano의 NPU용 encoder | 원본 가중치 Apache-2.0. Qualcomm AI Runtime SDK로 변환했고 [배포 조건](../decisions/0016-publish-converted-npu-encoders.md)이 있음 | [taehunkim/verbatim-npu-encoders](https://huggingface.co/taehunkim/verbatim-npu-encoders). APK에 넣지 않고 앱에서 받음 |
| 글꼴 Pretendard(`core/assets/pretendard/`, APK와 Windows 앱에 포함) | SIL Open Font License 1.1. Copyright (c) 2021, Kil Hyung-jin. 이름 "Pretendard"가 예약되어 있어 고치지 않은 파일을 씀 | [orioncactus/pretendard](https://github.com/orioncactus/pretendard)의 `PretendardVariable.ttf`. 라이선스의 전문은 글꼴의 옆과, 앱의 `assets/licenses/Pretendard-OFL-1.1.txt`에 있음 |
| 앱 아이콘과 알림 아이콘 | Apache-2.0 | Material Icons |
