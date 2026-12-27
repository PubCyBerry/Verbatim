---
type: Reference
title: 2026-12-24 Galaxy S25에서 다시 놓은 가중치를 파일로 저장했을 때의 메모리와 여는 시간
description: Cohere Transcribe 2 Nano의 다시 놓은 가중치를 메모리에 둘 때와 파일로 저장해 열 때의 여는 시간, dirty 메모리, PSS와 메모리 값을 세는 단위
tags: [benchmark, s25, memory]
---

# 2026-12-24 Galaxy S25에서 다시 놓은 가중치를 파일로 저장했을 때의 메모리와 여는 시간

저장한 파일로 모델을 열면 받아쓴 직후의 dirty 메모리가 CPU로 실행할 때 503 MB에서 55 MB로 줄고, 여는 시간도 짧아진다.
파일로 저장하는 방법과 까닭은 [ADR-0010](../decisions/0010-keep-packed-weights-in-files.md)에 있다.

## 조건

| 항목 | 값 |
| --- | --- |
| 기기 | Galaxy S25(SM-S931N, Snapdragon 8 Elite), 충전 중 |
| 프로그램 | `nn/examples/transcribe.rs` |
| 모델 | Cohere Transcribe 2 Nano Q8_0 |
| 입력 | 한국어 26초 샘플 |
| 배터리 온도 | 시작할 때 36.9도, 끝날 때 40.3도 |
| 횟수 | 방법마다 두 번. 파일을 처음 만든 실행은 뺌 |
| NPU | 저장해 둔 encoder의 출력을 넣어 decoder만 엶. NPU는 실행하지 않음 |

## 단위

메모리는 1 MB를 1,024 KB로 센다. v0.8.0의 릴리스 글에 적힌 515 MB와 56 MB는 아래의 503 MB와 55 MB와 같은 값을 1,000 KB로 센 것이다.

## 결과

| encoder를 CPU로 실행할 때 | 메모리에 다시 놓기 | 저장한 파일로 열기 |
| --- | ---: | ---: |
| 모델을 여는 시간 | 306 ms, 666 ms | 65 ms, 70 ms |
| 최종 결과 | 782 ms, 805 ms | 781 ms, 788 ms |
| 받아쓴 직후의 dirty 메모리 | 503 MB | 55 MB |
| 받아쓴 직후의 PSS | 504 MB | 503 MB |
| 메모리를 놓아준 뒤의 PSS | 463 MB | 14 MB |

| encoder를 NPU로 실행할 때 | 메모리에 다시 놓기 | 저장한 파일로 열기 |
| --- | ---: | ---: |
| 모델을 여는 시간 | 91 ms, 103 ms | 23 ms, 33 ms |
| 받아쓴 직후의 dirty 메모리 | 114 MB | 29 MB |
| 받아쓴 직후의 PSS | 115 MB | 115 MB |
| 메모리를 놓아준 뒤의 PSS | 95 MB | 9 MB |

- dirty 메모리는 파일에서 되읽을 수 없어 시스템이 비우지 못하는 메모리다
- 처음 열 때는 파일을 저장하느라 CPU에서 667 ms, NPU에서 95 ms가 더 걸림
- 앱에서 모델을 연 채 화면을 가린 뒤의 PSS는 새 화면 66~67 MB, WebView 화면 118~123 MB. 앱 프로세스만 센 값이고 조건은 [2026-12-27의 측정 기록](2026-12-27-s25-speed-and-memory.md#webview-화면과-새-화면의-비교)에 있음

## 같이 보기

- [2026-12-27 Galaxy S25에서 직접 만든 추론 엔진과 새 화면의 속도와 메모리](2026-12-27-s25-speed-and-memory.md)
- [다시 놓은 가중치를 파일로 저장해 mmap으로 사용](../decisions/0010-keep-packed-weights-in-files.md)
