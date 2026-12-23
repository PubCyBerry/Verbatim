---
type: Decision
title: NPU 실행에 필요한 QNN runtime을 공개 APK에 포함
description: Qualcomm의 비공개 라이브러리인 QNN runtime을 GitHub Release의 APK에 넣어 배포하기로 한 결정과 license 조건
status: accepted
date: 2026-12-20
tags: [npu, qnn, license, release]
---

# NPU 실행에 필요한 QNN runtime을 공개 APK에 포함

## 맥락과 문제

NPU에서 encoder를 실행하려면([ADR-0002](0002-run-only-encoder-on-npu.md)) Qualcomm의 QNN runtime이 앱에 있어야 한다.
QNN runtime은 소스가 공개되지 않은 라이브러리이고 [AI Model Hub License](https://softwarecenter.qualcomm.com/api/download/software/licenses/ai_model_hub/v1/LICENSE.pdf)를 따른다.
이 license는 앱에 포함한 형태의 배포를 허용하지만 금지 용도 목록과 면책 조항이 있다.
이 저장소와 GitHub Release는 공개되어 있으므로, 여기에서 배포하는 APK에 QNN runtime을 넣을지 정해야 한다.

## 검토한 선택지

- 공개 APK에 포함
- NPU를 지원하는 APK를 따로 빌드하고 공개하지 않음
- NPU 지원 보류

## 결정

고른 선택지: "공개 APK에 포함". 이유: license가 허용하는 배포 형태이고, APK 하나로 모든 실행 장치를 지원할 수 있다.

### 결과

- 좋은 점: GitHub Release의 APK가 NPU 실행을 지원. NPU용 encoder는 따로 준비해야 함
- 나쁜 점: 앱을 배포하는 사람과 받는 사람이 Qualcomm license의 금지 용도와 면책 조항을 적용받음
- 나쁜 점: 이미 배포한 APK에서는 QNN runtime을 뺄 수 없음
- 나쁜 점: arm64-v8a 라이브러리가 압축을 풀었을 때 31 MB 늘어남

### 확인 방법

- APK의 `lib/arm64-v8a/`에 `libQnn`으로 시작하는 라이브러리가 있다.
- QNN header와 Qualcomm AI Runtime SDK의 파일은 저장소에 commit하지 않는다. license가 허용하는 것은 앱에 포함한 형태의 배포다. header는 `scripts/fetch_qnn_headers.py`가 빌드하는 곳에서 직접 받는다.

## 선택지별 장단점

### 공개 APK에 포함

- 좋은 점: 릴리스 하나로 관리
- 나쁜 점: 공개 저장소에서 Qualcomm의 라이브러리를 재배포

### NPU를 지원하는 APK를 따로 빌드하고 공개하지 않음

- 좋은 점: 공개 저장소에서 Qualcomm의 라이브러리를 재배포하지 않음
- 나쁜 점: 릴리스가 둘로 나뉘고, 공개 APK를 받은 사람은 NPU를 쓸 수 없음

### NPU 지원 보류

- 좋은 점: license 조건을 적용받지 않음
- 나쁜 점: NPU 사용 불가

## 추가 정보

QNN runtime을 빼고 빌드하려면 Gradle 옵션 `-Pverbatim.qnn=false`를 쓴다.

## 같이 보기

- [ADR-0007](0007-replace-tauri-kotlin-and-gradle.md): Gradle을 없애 이 기록의 Gradle 옵션을 쓸 수 없게 한 결정
