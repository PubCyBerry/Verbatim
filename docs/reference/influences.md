---
type: Reference
title: 링크 분석과 반영 내용
description: 참고한 모델과 받아쓰기 앱의 내용과, 앱에 반영하거나 넣지 않은 것
---

# 링크 분석과 반영 내용

앱을 만들 때 참고한 자료와 반영한 것을 정리했습니다.

| 링크 | 내용 | 앱에 반영한 것 |
|---|---|---|
| [CohereLabs/cohere-transcribe-2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) | 2B 파라미터 음성 인식 모델(Apache-2.0). FastConformer encoder 48층 + Transformer decoder 8층, 14개 언어, 16 kHz mono, 한 번에 35초까지 처리. verbatim과 clean 두 가지 transcript mode. native streaming, 자유 프롬프트, 화자 분리는 없음. 4초 미만 음성은 언어 자동 감지 오류가 늘어남 | 전사 모델, clean 모드를 쓰는 자동 포맷, 언어 선택(기본 한국어, 자동 감지 가능), VAD 구간 분할 방식, 구간 최대 길이 29초 |
| [YouTube _vME_ky2FFA](https://youtu.be/_vME_ky2FFA) | "I Rebuilt Wispr Flow for Free". Windows용 받아쓰기 앱 Voxa 소개. 저장소는 [bennettc1213/voxa](https://github.com/bennettc1213/voxa) (Electron, 음성을 Groq의 Whisper와 LLM에 보내 전사하고 다듬음) | 누르는 동안 받아쓰기와 계속 받아쓰기, 간투어 정리(LLM 대신 모델의 clean 모드), 사전(LLM 대신 글자 비교) |
| [VoxaAI/voxa](https://github.com/VoxaAI/voxa) | Alexa와 Google Assistant 음성 앱을 만드는 Node.js 프레임워크. 영상의 받아쓰기 앱과 이름만 같음 | 없음 |

Voxa의 command mode가 하는 일은 음성 키보드의 고치기 버튼(연필 모양)이 합니다. 말로 시킨 대로 글을 고치고, 규칙으로 처리하지 못한 지시는 기기에서 실행하는 [언어 모델](models.md#언어-모델)에 맡깁니다. styles는 넣지 않았습니다. 앱에 따라 말투가 저절로 바뀌면 상대에게 전하는 뜻이 달라질 수 있습니다([#58](https://github.com/PubCyBerry/Verbatim/issues/58)). snippets는 LLM 없이 글자를 찾아 바꾸는 기능이고, 이 앱에서는 [자주 쓰는 글](../guides/formatting-and-dictionary.md#자주-쓰는-글)이 비슷한 일을 합니다. 화면의 구성과 기록, 사전, 사용량은 [Typeless](https://www.typeless.com/ko)를 참고해 다시 설계했습니다.
