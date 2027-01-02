---
type: Reference
title: 프로젝트 구조
description: 저장소의 폴더와 crate마다 맡은 일
---

# 프로젝트 구조

저장소의 폴더와 crate가 맡은 일을 설명합니다.

앱과 개발 도구는 Rust로 작성했고, 앱의 화면은 WebView 없이 직접 그립니다. 이유는 [앱의 화면을 WebView 없이 Android의 RenderNode에 직접 그림](../decisions/0011-draw-screens-without-webview.md)에 있습니다.

| 경로 | 내용 |
|---|---|
| `core/` | 앱, 화면, 개발 도구가 함께 쓰는 형식과 로직. 구간 분할, 모델 목록, 설정, 중간 결과의 규칙, 자동 정리와 사전, 문단과 화자 나누기, 음성 키보드의 화면(`keyboard/`)과 자판의 로직(`keys/`), 자판의 단어 목록(`keys/lexicon/`, 만드는 도구는 `examples/lexicon/`), NPU 결과 검증의 기준, 파일 받기 |
| `engine/` | 받아쓰기 엔진. 전사 모델은 `nn/`으로 실행(`asr.rs`). 녹음 한 번의 처리(`session.rs`), 전사 대기열(`worker.rs`), 단어 타임스탬프와 화자 구분(`followup.rs`), NPU 실행(`npu/`), 샘플 음성(`assets/`) |
| `nn/` | Rust와 어셈블리로 쓴 추론 엔진. 커널(`kernels/`), Windows의 GPU에 맡기는 계산과 decoder와 Gemma 4(`gpu/`, `gemma4/gpu.rs`), FFT와 mel과 Silero VAD(`audio/`), tokenizer(`text/`), Cohere Transcribe 2(`cohere/`), 화자 구분(`diar/`), 목소리를 벡터로 바꾸기(`voice.rs`), 언어 모델이 함께 쓰는 대화 방법(`chat.rs`), Gemma 4(`gemma4/`), LFM3(`lfm3/`), Qwen3(`qwen3.rs`), Raon-1 nano(`raon1/`), 글을 다듬는 모델(`refine.rs`), transcribe.cpp의 결과와 비교하는 시험(`tests/`) |
| `app/` | Android 앱. 제어부(`controller/`), 기록과 사전의 저장(`records.rs`), Android API 호출과 foreground service(`platform/`), 자동 시험과 성능 측정(`autotest/`), manifest와 리소스(`android/`) |
| `screen/` | 앱의 화면. 앱에 그리는 코드는 `app/src/platform/android/screen/`. 페이지는 보이는 것을 적기만 하고(`src/pages/`), 배치한 결과로 그리기, 누르기, 화면 낭독기를 처리(`src/screen.rs`). 항목을 층으로 옮기는 코드와 그리는 곳과의 약속은 `core/src/surface/`와 `core/src/paint.rs` |
| `xtask/` | 빌드 준비, 모델 받기, APK와 미리 보기 빌드 |
| `tools/npu/` | Cohere Transcribe 2의 encoder를 NPU용 파일로 변환하고 검증하는 도구 |
| `tools/bench/` | 기기에서 모델과 실행 장치 조합의 속도와 전력을 재고 표와 그림으로 정리하는 도구 |
| `tools/device/` | 에뮬레이터에 APK를 설치하고 키보드의 창, 가린 높이, 입력란의 자리가 맞는지 숫자로 확인하는 도구 |
| `tools/voice/` | 목소리를 벡터로 바꾸는 CAM++의 가중치를 GGUF로 바꾸는 Python 스크립트 |
| `tools/gpu-check/` | 다른 PC의 GPU에서 모델이 맞게 실행되는지와 속도를 확인해 파일로 남기는 Windows 프로그램 |
| `tools/preview/` | 앱의 화면(`screen/`)을 PC의 Chrome에서 열어 누르고 밀어 보는 도구 |
| `AGENTS.md`, `docs/` | 코딩 에이전트의 진입점, 규약 문서와 결정 기록과 측정 기록, README의 그림 |
| `scripts/doc-index.sh`, `.githooks/` | `docs/`의 색인을 만들고 검사하는 스크립트, 커밋 전에 검사를 실행하는 hook |
| `.github/` | PR 검사, 문서 검사, 릴리스 workflow와 이슈, PR 템플릿 |
| `.toolchain/`, `models/`, `.signing/`, `target/` | 내려받은 SDK, 모델, 서명 키, 빌드 결과(git 제외) |
