<!-- scripts/doc-index.sh가 만든다. 손으로 고치지 않는다. -->

# docs/benchmarks

* [2026-12-21 Galaxy S25의 모델과 실행 장치별 속도, 전성비](2026-12-21-s25-speed-and-energy.md) - v0.6.1로 모델 여섯 개를 CPU, NPU, GPU(Vulkan, OpenCL)에서 실행해 잰 전사 시간과 에너지, Pareto frontier, GPU 결과의 검증

* [2026-12-23 Galaxy S25에서 NPU로 실행할 때 CPU 스레드 수에 따른 속도와 전성비](2026-12-23-s25-npu-cpu-threads.md) - encoder를 NPU가 실행하는 동안 나머지를 맡는 CPU 스레드를 4개와 8개로 두고 모델 다섯 개의 전사 시간과 전력을 잰 결과

* [2026-12-23 Cohere Transcribe 2 Nano의 decoder를 NPU에서 실행한 결과](2026-12-23-s25-npu-decoder.md) - Galaxy S25에서 decoder와 단어 경계 head를 NPU 그래프로 실행한 시간과 정확성, decoder를 CPU에 두기로 한 까닭

* [2026-12-24 Galaxy S25에서 다시 놓은 가중치를 파일로 저장했을 때의 메모리와 여는 시간](2026-12-24-s25-packed-weights.md) - Cohere Transcribe 2 Nano의 다시 놓은 가중치를 메모리에 둘 때와 파일로 저장해 열 때의 여는 시간, dirty 메모리, PSS와 메모리 값을 세는 단위

* [2026-12-27 Galaxy S25에서 직접 만든 추론 엔진과 새 화면의 속도와 메모리](2026-12-27-s25-speed-and-memory.md) - 모델 다섯 개를 CPU와 NPU로 실행한 전사 시간과 여는 시간과 메모리, transcribe.cpp와의 비교, WebView 화면과 새 화면의 비교, 언어 모델의 메모리와 고쳐 쓰는 시간, 모델을 21번 다시 연 결과, 앱을 켜서 내용이 보일 때까지의 시간, 스레드로 나눈 CPU와 메모리의 항목, 음성 키보드만 쓸 때의 메모리, 길이가 다른 NPU encoder 그래프의 여는 시간과 메모리

* [2027-01-01 Windows PC의 GPU에서 음성 모델과 언어 모델의 속도와 메모리](2027-01-01-pc-gpu.md) - Cohere Transcribe 2와 Gemma 4 E2B를 RTX A6000과 CPU로 실행한 시간, 모델을 올리는 시간, 앱을 켠 뒤 첫 말까지의 시간, 메모리, 공개 음성에서 두 장치의 글이 같은지 비교한 결과, 그래픽 메모리에 따라 올릴 수 있는 언어 모델의 크기

* [2027-01-01 Windows PC의 CPU에서 음성 모델과 언어 모델의 속도와 메모리](2027-01-01-windows-cpu-speed.md) - Windows PC에서 음성 모델 네 개를 AVX2와 AVX-512, 스레드 수를 바꿔 실행한 전사 시간과 메모리, 중간 결과의 시간, 말한 낱말이 굳기까지의 시간, 언어 모델 세 개가 글을 고치는 시간
