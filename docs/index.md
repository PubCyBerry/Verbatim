---
okf_version: "0.2"
---

<!-- scripts/doc-index.sh가 만든다. 손으로 고치지 않는다. -->

# docs/benchmarks

* [2026-12-21 Galaxy S25의 모델과 실행 장치별 속도, 전성비](benchmarks/2026-12-21-s25-speed-and-energy.md) - v0.6.1로 모델 여섯 개를 CPU, NPU, GPU(Vulkan, OpenCL)에서 실행해 잰 전사 시간과 에너지, Pareto frontier, GPU 결과의 검증

* [2026-12-23 Galaxy S25에서 NPU로 실행할 때 CPU 스레드 수에 따른 속도와 전성비](benchmarks/2026-12-23-s25-npu-cpu-threads.md) - encoder를 NPU가 실행하는 동안 나머지를 맡는 CPU 스레드를 4개와 8개로 두고 모델 다섯 개의 전사 시간과 전력을 잰 결과

* [2026-12-23 Cohere Transcribe 2 Nano의 decoder를 NPU에서 실행한 결과](benchmarks/2026-12-23-s25-npu-decoder.md) - Galaxy S25에서 decoder와 단어 경계 head를 NPU 그래프로 실행한 시간과 정확성, decoder를 CPU에 두기로 한 까닭

* [2026-12-24 Galaxy S25에서 다시 놓은 가중치를 파일로 저장했을 때의 메모리와 여는 시간](benchmarks/2026-12-24-s25-packed-weights.md) - Cohere Transcribe 2 Nano의 다시 놓은 가중치를 메모리에 둘 때와 파일로 저장해 열 때의 여는 시간, dirty 메모리, PSS와 메모리 값을 세는 단위

* [2026-12-27 Galaxy S25에서 직접 만든 추론 엔진과 새 화면의 속도와 메모리](benchmarks/2026-12-27-s25-speed-and-memory.md) - 모델 다섯 개를 CPU와 NPU로 실행한 전사 시간과 여는 시간과 메모리, transcribe.cpp와의 비교, WebView 화면과 새 화면의 비교, 언어 모델의 메모리와 고쳐 쓰는 시간, 모델을 21번 다시 연 결과, 앱을 켜서 내용이 보일 때까지의 시간, 스레드로 나눈 CPU와 메모리의 항목, 음성 키보드만 쓸 때의 메모리, 길이가 다른 NPU encoder 그래프의 여는 시간과 메모리

# docs/decisions

* [전사 런타임으로 transcribe.cpp 채택](decisions/0001-use-transcribe-cpp.md) - Cohere Transcribe 2를 Android에서 실행할 런타임으로 transcribe.cpp를 고른 이유와 검토한 선택지 (superseded by ADR-0008)

* [NPU 실행에서 encoder만 QNN으로 옮기고 decoder는 CPU에 둠](decisions/0002-run-only-encoder-on-npu.md) - Snapdragon NPU로 옮길 범위를 모델의 encoder로 정하고 LiteRT 대신 QNN을 직접 호출하기로 한 이유 (accepted)

* [NPU 실행에 필요한 QNN runtime을 공개 APK에 포함](decisions/0003-bundle-qnn-runtime.md) - Qualcomm의 비공개 라이브러리인 QNN runtime을 GitHub Release의 APK에 넣어 배포하기로 한 결정과 license 조건 (accepted)

* [앱과 개발 도구를 Rust와 Tauri 2로 작성](decisions/0004-rewrite-in-rust-with-tauri.md) - Kotlin 앱과 C++ JNI, Python과 PowerShell 도구를 Rust 하나로 바꾸고 Android에서는 Tauri 2로 실행하기로 한 결정과 그 범위 (superseded by ADR-0011)

* [GPU 실행을 빼고 NPU를 우선으로 사용](decisions/0005-drop-gpu-prefer-npu.md) - 모델을 실행하는 장치에서 GPU(Vulkan, OpenCL)를 빼고, NPU가 있으면 NPU를, 없으면 CPU를 앱이 스스로 고르기로 한 결정과 근거가 된 측정값 (accepted)

* [받아쓴 글을 기록마다 JSON Lines 파일 하나로 저장](decisions/0006-store-records-as-json-lines.md) - 받아쓰기의 기록, 사용량, 사전을 데이터베이스 없이 앱 내부 저장소의 JSON 파일로 저장하기로 한 결정과 파일의 형식 (accepted)

* [Tauri의 Kotlin 클래스를 직접 쓴 DEX로 대체하고 Gradle 제거](decisions/0007-replace-tauri-kotlin-and-gradle.md) - wry와 tauri가 이름으로 찾는 Kotlin 클래스를 native 메서드만 있는 클래스로 대신하고 APK를 xtask가 직접 묶기로 한 결정과 그 범위 (accepted)

* [transcribe.cpp를 Rust와 arm64 어셈블리로 직접 만든 추론 엔진으로 대체](decisions/0008-write-own-inference-engine.md) - 모델을 실행하는 transcribe.cpp(C++)를 직접 만든 엔진 nn으로 모델마다 차례로 바꾸기로 한 결정, 근거가 된 S25 측정값과 가중치를 저장하는 방식 (accepted)

* [Android 13 이상의 arm64-v8a 기기에만 배포](decisions/0009-ship-android-13-arm64-only.md) - 배포하는 APK의 최소 버전을 Android 13(API 33)으로 올리고 arm64-v8a 라이브러리만 넣기로 한 결정과 그 영향 (accepted)

* [다시 놓은 가중치를 파일로 저장해 mmap으로 사용](decisions/0010-keep-packed-weights-in-files.md) - 엔진이 커널에 맞춰 다시 놓은 가중치를 원본 모델 옆에 파일로 저장하고 메모리 대신 그 파일을 읽기로 한 결정, 파일을 버리는 기준과 저장 공간의 비용 (accepted)

* [앱의 화면을 WebView 없이 Android의 RenderNode에 직접 그림](decisions/0011-draw-screens-without-webview.md) - 화면의 배치와 움직임을 Rust로 정해 층마다 RenderNode에 그리고 WebView, Leptos, Tauri 2를 빼기로 한 결정, 견준 방법과 S25와 에뮬레이터에서 잰 값 (accepted)

* [말로 시킨 글 고치기에 쓸 언어 모델 네 개를 목록에 두고 고르게 함](decisions/0012-choose-language-model-from-list.md) - 언어 모델에 맡길 일과 맡기지 않을 일, 앱의 목록에 둘 모델과 처음 권하는 모델, 생각의 한도, 답을 넣기 전의 확인을 정한 결정 (superseded by ADR-0013)

* [받아쓴 글을 저절로 다듬는 일을 규칙과 언어 모델에 함께 맡김](decisions/0013-tidy-dictation-with-language-model.md) - 말이 끝나면 언어 모델이 받아쓴 글을 묻지 않고 다듬게 한 결정과 답을 받아들이는 조건, 언어 모델에 맡길 일과 목록에 둘 모델 (superseded by ADR-0017)

* [받은 언어 모델을 엔진의 파일 하나로 바꾸고 원본 삭제](decisions/0014-replace-downloaded-language-model.md) - 언어 모델이 저장 공간을 두 벌 쓰지 않도록 받은 GGUF를 엔진이 바로 여는 파일로 바꾸고 GGUF를 지우기로 한 결정, 파일의 형식과 다시 받아야 하는 때 (accepted)

* [시킨 대로 고친 답은 의심스러워도 묻지 않고 넣고 달라진 것을 알림](decisions/0015-insert-doubtful-rewrites-and-tell.md) - 고치기 버튼으로 시켜 언어 모델이 고친 글을 확인이 의심해도 바로 넣고, 무엇이 달라졌는지 알리게 한 결정 (accepted)

* [변환한 NPU용 encoder를 Hugging Face에 공개하고 앱에서 받게 함](decisions/0016-publish-converted-npu-encoders.md) - Cohere Transcribe 2와 Qwen3-ASR의 encoder를 QNN context binary로 변환한 파일을 공개하기로 한 결정, 라이선스마다 지킬 것과 남는 위험 (accepted)

* [말이 끝나면 글 전체를 한 번 정리하고, 확신할 수 없는 답도 넣고 알림](decisions/0017-arrange-whole-dictation-once.md) - 받아쓴 글을 목록과 단계로 나누고 마지막에 정한 것만 남기도록 저절로 정리하는 범위와 때, 답을 받아들이는 조건, 확신할 수 없는 답을 다루는 방법을 정한 결정 (accepted)

* [신호 없이 다시 말한 것도 뒤의 말을 남긴 답이면 넣고 알림](decisions/0018-tell-when-later-words-are-kept.md) - 저절로 정리한 답이 거둔다는 신호나 까닭 없이 앞의 말을 뺐어도, 두 번 말한 것 가운데 뒤의 것을 남겼으면 넣고 뺀 말을 알리게 한 결정과 그래도 넣지 않는 답 (accepted)

* [꺼냈다가 그만둔 말은 말한 대로 남기고, 저절로 뺀 말을 알리지 않음](decisions/0019-keep-given-up-words-and-stop-telling.md) - 저절로 정리할 때 다시 말하거나 다른 값으로 바꾼 말만 빼고 꺼냈다가 그만둔 말은 남기며, 확신할 수 없는 답도 뺀 말을 알리지 않고 넣게 한 결정 (accepted)

* [마이크를 켠 채 쉴 때도 말한 글 전체를 정리함](decisions/0020-arrange-while-pausing.md) - 받아쓰는 동안 2초 넘게 쉬면 말한 그대로의 글 전체를 언어 모델에 물어 정리하되, 확실한 답만 넣고 이어 말하면 답을 버리게 한 결정 (accepted)

* [앱에서 말한 소리를 녹음 파일로 저장하고 기록과 함께 지움](decisions/0021-keep-recordings-with-records.md) - 음성을 저장하지 않던 앱이 말한 소리를 글과 함께 두게 한 결정, 저장하는 소리와 파일의 형식과 자리, 지우는 때, 음성 키보드로 말한 소리를 뺀 까닭 (accepted)

* [받아쓴 글을 정리하는 데 사용자가 고른 언어 모델을 씀](decisions/0022-tidy-with-any-chosen-language-model.md) - 자동 포맷의 언어 모델을 Gemma 4 E2B로 한정하지 않고 목록에서 고른 모델로 하되, 생각은 끄고 답을 확인하는 규칙은 모든 모델에 똑같이 적용하기로 한 결정 (accepted)

* [Windows의 GPU 실행에 Direct3D 12의 compute shader 채택](decisions/0024-run-models-on-windows-gpus.md) - Windows 앱에서 모델을 내장 GPU와 외장 GPU로 실행할 때 Direct3D 12를 쓰고, shader는 HLSL로 직접 써서 개발할 때 컴파일하기로 한 결정 (accepted)

* [Windows에서는 말하는 동안의 글을 쓰던 칸에 글쇠로 적음](decisions/0025-type-into-other-apps-on-windows.md) - Windows 앱의 지원 범위와 배포 방법, 다른 앱의 칸에 글을 적고 이미 적은 글을 바꾸는 방법, 모든 앱의 글쇠를 받는 hook에서 보는 것과 남기지 않는 것을 정한 결정 (accepted)

# docs/standards

* [결정 기록](standards/decisions.md) - 결정을 기록하는 기준과 docs/decisions/에 MADR 4.0 형식으로 쓰는 방법

* [디자인](standards/design.md) - 앱 화면과 음성 키보드에 쓰는 디자인 토큰(색, 글자, 간격, 모서리, 움직임)의 쓰임새와 부품, 화자 표시, 화면에 쓰는 글의 규칙

* [문서 관리](standards/documentation.md) - docs/를 OKF 번들로 관리하고 색인을 최신으로 유지하는 방법

* [이슈와 PR](standards/issues-and-pull-requests.md) - 이슈와 PR에 담을 내용과 템플릿, 라벨과 마일스톤, 이슈마다 두는 브랜치와 worktree, 쌓은 PR의 병합 순서

* [화면의 글과 번역](standards/translation.md) - 앱과 음성 키보드에 보이는 글을 네 언어로 적는 방법, 용어표의 자리와 상태, 언어마다의 문체, 옮기지 않는 글

* [트러블슈팅](standards/troubleshooting.md) - 트러블슈팅 기록을 원격 저장소의 이슈로 남기고 검색하고 닫는 방법

* [글쓰기 규칙](standards/writing-style.md) - 문서, 주석, 커밋 메시지, 이슈와 PR에 쓰는 언어, 문체, 내용 선별, 표기, 커밋 메시지 형식과 글이 낡지 않게 쓰는 방법
