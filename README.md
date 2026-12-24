# Verbatim

말하는 동안 글이 이어지며 나타나는 받아쓰기 앱입니다. Galaxy S25에서 음성 인식 모델을 온디바이스로 실행합니다. 두 명 이상이 말하면 화자를 나눠 표시하고, 받아쓴 글은 기기에 기록으로 남아 다시 읽고 찾을 수 있습니다. 화면을 잠그거나 다른 앱으로 넘어가도 받아쓰기가 이어집니다. 음성과 글은 기기 밖으로 나가지 않으며, 네트워크는 모델 파일을 받을 때만 씁니다.

기본 모델은 Cohere Transcribe 2 Nano이고, Cohere Transcribe 2, Qwen3-ASR, Whisper large-v3-turbo를 받아 쓸 수 있습니다. NPU가 있는 기기에서는 모델의 encoder를 NPU에서 실행합니다.

앱과 개발 도구는 Rust로 작성했고, 앱은 Tauri 2로 Android에서 실행합니다. 이 구성을 고른 이유는 [앱과 개발 도구를 Rust와 Tauri 2로 작성](docs/decisions/0004-rewrite-in-rust-with-tauri.md)에 있습니다.

| 홈 | 받아쓰는 중 | 화자 구분 | 단어 타임스탬프 | 모델 | 설정 |
|---|---|---|---|---|---|
| <img src="docs/screen-home.png" width="140"> | <img src="docs/screen-speaking.png" width="140"> | <img src="docs/screen-speakers.png" width="140"> | <img src="docs/screen-words.png" width="140"> | <img src="docs/screen-models.png" width="140"> | <img src="docs/screen-settings.png" width="140"> |

화면은 앱의 UI를 PC의 브라우저에서 열어 캡처한 것입니다. 그림 속의 글과 기록의 시각, 길이, 속도는 예로 지어낸 것이고, 모델의 비교 값은 앱에 들어 있는 값입니다. 화면을 만드는 규칙은 [디자인](docs/standards/design.md)에 있습니다.

## 설치

[Releases](https://github.com/PubCyBerry/Verbatim/releases/latest)에서 `verbatim-<버전>-release.apk`를 받아 설치합니다. Android 13 이상의 arm64-v8a 기기에서 실행하며, CPU가 dotprod와 fp16 명령어를 지원해야 합니다. 설치할 때는 이 명령어를 확인하지 않으므로, 지원하지 않는 기기에서는 앱이 실행 중에 종료될 수 있습니다. 배포 범위를 정한 기록은 [Android 13 이상의 arm64-v8a 기기에만 배포](docs/decisions/0009-ship-android-13-arm64-only.md)입니다. 모든 버전을 같은 키로 서명하므로 이전 버전 위에 그대로 설치됩니다.

앱을 처음 열면 기본 모델과 화자 구분 모델을 받는 버튼이 나옵니다. 다른 모델은 홈의 모델 줄이나 설정의 "모델"에서 받고 고릅니다. 받다가 인터넷 연결이 끊기면 다시 이어질 때까지(Wi-Fi에서 시작했으면 Wi-Fi가 돌아올 때까지) 10분 동안 기다렸다가 받던 곳부터 저절로 이어 받습니다. 그보다 오래 끊기거나 받기를 취소하면 "이어 받기"를 눌러 이어 받습니다.

## 처리 과정

```mermaid
flowchart LR
    mic["마이크<br/>16 kHz float mono"] --> vad["Silero VAD v6.2<br/>32 ms 프레임마다 음성 확률"]
    vad --> seg["VadSegmenter<br/>구간 분할"]
    seg -- "구간이 열려 있는 동안<br/>600 ms 이상의 간격" --> partial["중간 결과 요청<br/>열린 구간의 시작부터 현재까지"]
    seg -- "침묵 600 ms" --> final["최종 결과 요청<br/>닫힌 구간 전체"]
    partial --> asr["AsrWorker (스레드 1개)<br/>nn<br/>encoder는 NPU 또는 CPU, decoder는 CPU"]
    final --> asr
    asr --> refine["글 다듬기와 사전"]
    refine --> ui["화면<br/>구간을 이은 문단"]
```

앱에 넣은 모델은 native streaming을 지원하지 않습니다. 그래서 구간이 열려 있는 동안에는 그 구간 하나를 시작부터 현재까지 반복해서 전사해 중간 결과를 보여 주고, VAD가 구간을 닫으면 그 구간 전체를 전사해 최종 결과로 확정합니다. 확정된 구간은 다시 전사하지 않습니다. 최종 결과 요청이 들어오면 실행 중이던 중간 결과 전사는 중단됩니다.

중간 결과의 encoder 실행은 도중에 멈출 수 없어서, 그동안 구간이 닫히면 최종 결과가 그 뒤에서 기다립니다. 그래서 지난 전사들에 걸린 시간을 음성 길이와 상관없는 시간과 길이에 비례하는 시간으로 나눠 다음 전사에 걸릴 시간을 예측하고(`core/src/partial.rs`), 다음 조건을 모두 만족할 때만 중간 결과를 전사합니다.

- 예측한 시간이 1.5초 이하이거나 음성 길이의 절반 이하
- 전사하는 시간이 듣는 시간의 45% 이하가 되는 간격

Whisper는 음성을 30초 길이로 채워 encoder에 넣어서 걸리는 시간이 음성 길이와 무관하므로, 전사 한 번이 1.5초를 넘는 장치에서는 짧은 구간의 중간 결과가 모두 건너뛰어집니다. 첫 전사를 실행하기 전에는 NPU 결과 검증에서 잰 시간을 쓰고, CPU로 실행할 때는 잰 시간이 없으므로 첫 구간의 중간 결과를 건너뜁니다.

| 단계 | 구현 | 기본값 |
|---|---|---|
| 입력 | `AudioRecord`, `VOICE_RECOGNITION` | 16 kHz mono float, 512 샘플(32 ms) 단위. 앱과 음성 키보드가 모두 보이지 않으면 네 단위(128 ms)를 한 번에 읽음 |
| VAD | Silero VAD v6.2 (APK 내장, 1.0 MB) | 음성 확률 0.4 이상에서 음성 시작, 0.25 미만이면 침묵 |
| 구간 분할 | `core/src/vad.rs` | 침묵 600 ms에서 닫음, 앞 250 ms와 뒤 200 ms 덧붙임, 250 ms 미만 발화는 버림 |
| 긴 발화 | `core/src/vad.rs` | 15초부터 필요한 침묵 길이를 점차 줄여 29초에는 150 ms. 29초가 되면 3초 전부터 1초 전까지 가운데 음성 확률이 가장 낮은 자리에서 강제 분할 |
| 전사 | `nn/` | Cohere Transcribe 2 Nano Q8_0, encoder는 NPU 우선, CPU 6스레드(8코어 기기, encoder를 NPU가 맡으면 4스레드), 한국어 |
| 글 다듬기 | `core/src/refine/`. clean 모드가 있는 모델은 전사할 때 함께 사용 | 켜짐 |
| 단어 타임스탬프 | CTC 정렬(`nn/src/cohere/align.rs`). 직접 내지 않는 모델은 정렬 모델(`engine/src/followup.rs`) | 켜짐. 확정된 구간에서만 구함 |
| 화자 구분 | Nemotron 3 Diarization GGUF(`engine/src/followup.rs`) | 켜짐. 확정된 구간마다 실행 |
| 화면의 문단 | `core/src/prose.rs` | 3초 이상 쉬거나 화자가 바뀌면 새 문단 |
| 모델 준비 | `app/src/files.rs` | 이어 받기, SHA-256 검증, 모델을 열 때 메모리에 없는 부분을 미리 읽어 첫 전사 지연 방지. `nn/`으로 실행하는 모델은 다시 놓은 가중치를 모델 옆의 `<모델 파일>.packed/`에 저장하고 다음부터 그 파일로 엶([기록](docs/decisions/0010-keep-packed-weights-in-files.md)). 통신은 시스템의 HTTP 구현(`HttpURLConnection`) 사용 |

## 음성 키보드

휴대폰의 기본 키보드로 쓸 수 있습니다. 앱의 설정에서 "음성 키보드"를 누르면 시스템의 키보드 설정이 열리고, 켠 다음 한 번 더 누르면 키보드를 고르는 창이 열립니다. 마이크 권한은 앱에서 허용합니다.

| 판 | 쓰는 방법 |
|---|---|
| 음성 판 | 마이크 버튼을 누르면 듣기 시작하고, 막대를 다시 누르면 마침. 누르고 있으면 누르는 동안만 들음 |
| 자판 | 쿼티(두벌식)나 천지인, QWERTY, 기호, 숫자, 이모지. 위쪽 줄의 오른쪽 끝에 있는 마이크 버튼(천지인은 판에 있는 마이크 키)을 누르면 음성 판이 열리면서 듣기 시작 |

말하는 글은 밑줄이 있는 중간 결과로 입력란에 나타났다가 최종 결과로 바뀝니다. 밑줄이 있는 글은 아직 바뀔 수 있고, 밑줄이 없어진 글은 말이 끝난 뒤에 글 전체를 정리할 때 한 번만 바뀝니다. 듣는 동안에도 손으로 칠 수 있고, 친 글은 말한 글의 뒤에 순서대로 들어갑니다. 듣는 동안 자판을 열면 막대가 위의 줄로 올라갑니다.

| 동작 | 결과 |
|---|---|
| 문장의 가운데에 말하기 | 앞뒤의 글과 띄우고 끝의 마침표를 뺌. 이메일 입력란에서는 띄우지 않음 |
| 말을 마치기 | 글의 마지막 마침표를 넣지 않음. 이어서 말하면 마침표를 넣고 다음 글을 이음. 다른 앱에 갔다가 돌아와 말해도 같으며, 그 사이에 커서 앞의 글이 바뀌었으면 넣지 않음. 물음표와 느낌표는 그대로 둠. 설정의 "끝 마침표 빼기"로 끔 |
| 말하는 도중에 키보드 닫기 | 바로 듣기를 멈추고, 이미 말한 글을 2초까지 기다려 넣음. 그 사이에 커서를 옮기거나, 글을 고치거나 보내거나, 다른 입력란으로 가면 더 넣지 않음. 닫은 뒤에는 저절로 다듬지 않음. 기록에는 모두 남음. 웹의 입력란과, 검색어, 주소, 이메일, 숫자를 적는 입력란에서는 기다리지 않고 그때까지 보이던 글만 남김. 웹에서는 기다리는 사이에 페이지가 다른 칸으로 초점을 옮기면 그 칸에 적힐 수 있음 |
| 최종 결과 뒤에 문장 부호 누르기 | 모델이 적은 마침표를 누른 문장 부호로 바꿈 |
| 받아쓴 뒤 "지우기" 누르기 | 방금 받아쓴 글을 입력란에서 지움. 앱의 기록에는 남음 |
| 저절로 다듬은 뒤 "되돌리기" 누르기 | 이번에 말한 글 전체가 다듬기 전의 글로 돌아감. 언어 모델이 바꾼 것이 있을 때만 "지우기"의 자리에 나오고, 누르면 1초 뒤에 "지우기"가 나옴 |
| 연필 모양의 고치기 버튼을 누르고 말하기 | 선택한 글을 고침. 선택하지 않았으면 방금 받아쓴 글을, 그것도 없으면 커서가 있는 줄을 고치고 커서를 그 끝에 둠(500자가 넘으면 커서가 있는 문장과 그 둘레만). 고치지 않으면 커서는 제자리에 있음. 자판에서는 글을 선택했을 때만 버튼이 나옴. 누르고 있으면 누르는 동안만 들음 |
| 고친 뒤 "되돌리기" 누르기 | 마지막으로 고친 것부터 하나씩 고치기 전의 글로 돌아감. 글을 치거나 커서를 옮기거나 입력란을 떠나면 버튼이 사라짐 |
| 위쪽 줄의 "붙여넣기" 누르기 | 복사한 글이나 그림을 입력란에 넣음. 그림은 입력란이 그 종류를 받을 때만 나옴. 말을 마친 직후에도 "지우기"나 "되돌리기"의 왼쪽에 있고, 폭이 좁으면 이름 없이 그림만 보임. 자판에서 낱말을 적는 중에는 나오지 않고, 낱말의 제안을 거듭 누르다가 붙여넣지 않도록 1초 뒤에 나옴. 글은 앱에 붙여넣기를 시키고 그림은 주소를 넘기므로, 키보드는 복사한 글이나 그림을 읽거나 저장하지 않음 |
| 띄어쓰기 키를 옆으로 밀고 떼기 | 한글과 영문을 바꿈. 띄어 쓰지 않음. 어느 쪽으로 밀어도 같고, 되돌아와서 떼면 띄어 씀. 20 dp를 밀어야 하고, 누른 지 0.16초 안에 떼면 26 dp를 밀어야 함. 비스듬히 스치거나 떼기 전에 다음 키를 누르면 띄어 씀. 화면 낭독기에서는 띄어쓰기 키의 작업에서 "한/영 바꾸기"를 고름 |
| 글자, 숫자, 기호 키 위에서 옆으로 밀기 | 커서 이동. 글자는 적히지 않음. 설정에서 끄면 누르던 키의 옆으로 밀었을 때 그 키의 글자를 적음. "언어 변경 방법"이 "한/영 키"이면 띄어쓰기 키도 같음 |
| 띄어쓰기 키를 길게 누른 뒤 옆으로 밀기 | 커서 이동. 밀지 않고 떼면 띄어 씀 |
| 띄어쓰기 키 왼쪽의 쉼표 키 누르기 | 쉼표를 적음. 이메일 입력란에서는 같은 자리에 `@`, 주소 입력란에서는 `/`가 있음 |
| 마침표 키를 길게 누르기 | 물음표, 느낌표 같은 문장 부호 고르기. 이메일과 주소 입력란에서는 `.com` 같은 주소의 끝을 고름 |
| 위쪽 줄의 이모지 버튼 누르기 | 이모지 판을 열고, 다시 누르면 앞의 판으로 돌아감. 비밀번호와 숫자 입력란에는 없음 |
| 낱말의 제안 누르기 | 적던 낱말을 제안한 낱말로 바꿈. 사전의 낱말과 배운 낱말이 먼저 나오고, 남는 자리는 앱에 든 한국어와 영어의 [낱말 목록](#라이선스와-출처)에서 자주 쓰는 순서로 채움. 누르지 않으면 적은 글을 바꾸지 않음 |
| 낱말의 제안을 길게 누르기 | 그 낱말을 잊고 더 제안하지 않음. 앱에 든 목록의 낱말도 해당하고, 다시 적어 배우면 나옴 |
| 글자 키를 길게 누르기 | 기호, 숫자, 된소리 고르기. 키에 작게 적힌 것이 먼저이고, 기호는 기호 판의 같은 자리에 있는 것과 같음. 숫자 줄을 켠 한글 쿼티의 `ㅂㅈㄷㄱㅅㅐㅔ`에서는 `ㅃㅉㄸㄲㅆㅒㅖ`가 먼저임 |
| 기호 판("!#1")과 둘째 기호 판("1/2") 열기 | 글자 판과 줄의 수, 높이, 아랫줄의 자리가 같음. 한/영 키를 누르면 판은 그대로이고 `₩`와 `$`의 자리가 바뀜. 주소를 적는 칸에는 `.com` 키가 있음 |
| 천지인에서 같은 자음 키를 1초 안에 다시 누르기 | 다음 자음으로 바뀜(ㄱ, ㅋ, ㄲ) |
| 천지인의 "다음" 키 누르기 | 글자를 끊음. "각각"처럼 같은 키의 자음을 이어 적을 때 누르거나 1초를 기다림. 조합 중인 글자가 없으면 커서를 오른쪽으로 옮김 |
| 한/영 키를 길게 누르기 | 다른 키보드 고르기. 설정에서 "띄어쓰기 밀기"를 골라 한/영 키가 없으면 쓸 수 없으므로, 시스템 탐색 막대에 키보드 버튼이 있으면 그것으로 고름 |
| 커서 옮기기 | 조합하던 글과 중간 결과를 보이는 대로 확정함 |

말이 끝나면 [언어 모델](#언어-모델)이 받아쓴 글을 저절로 한 번 더 다듬습니다. 규칙이 먼저 다듬은 글([글 다듬기와 사전](#글-다듬기와-사전))을 받아 고쳐 말한 앞부분, 간투어, 되풀이한 말을 빼고 문장 부호와 띄어쓰기를 고칩니다. 말이 끝나면 글 전체를 보고 할 일과 요점은 목록으로, 순서가 있는 일은 번호를 붙인 단계로, 편지는 인사말과 본문과 맺음말로 나누고, 마음을 바꿔 말한 것은 마지막에 정한 것만 남깁니다. 일본어는 목록으로 나누지 않습니다. Gemma 4 E2B를 받아 고른 사람만 쓸 수 있고, 설정의 "말이 끝나면 저절로 다듬기"로 끕니다.

| 때 | 입력란의 글 |
|---|---|
| 구간의 전사가 끝남 | 규칙이 다듬은 글이 바로 나옴. 밑줄은 남음 |
| 언어 모델의 답이 옴 | 고칠 것이 있으면 다듬은 글로 바뀌고, 밑줄은 마지막 문장에만 남음. 그사이에 이어서 말했어도 물어본 부분만 바뀜 |
| 말을 마치고 2초가 지남 | 밑줄이 없어짐. 답이 아직이면 답이 올 때까지, 늦어도 구간이 닫힌 뒤 2.5초까지 기다림. 그사이에 다시 말하면 밑줄이 남고, 앞의 글과 이어서 다듬음 |
| 마이크가 꺼지고 전사가 모두 끝남 | 이번에 말한 글 전체를 한 번 더 물어, 정리한 글로 한 번 바꿈. 8초까지 기다리고, 1초가 지나면 "정리하는 중"이라고 적음 |
| 다시 말하기 시작했지만 글이 아직 나오지 않음 | 말소리가 난 때부터 2.5초, 구간이 닫혀 전사를 시작한 때부터 다시 2.5초까지 밑줄이 남음. 말소리가 아니었으면 바로 없어짐 |
| 막대를 다시 누르거나 누르고 있던 손을 뗌 | 2초를 기다리지 않고, 물을 것이 없거나 답이 오면 바로 밑줄이 없어짐 |
| 글을 치거나, 커서를 옮기거나, 고치기 버튼이나 마이크를 누름 | 보이는 글로 밑줄이 없어지고 다듬기와 정리를 그만둠 |

- 답은 말하지 않은 낱말이 없고, 뺀 말이 모두 간투어나 되풀이, 고쳐 말한 앞부분, 마음을 바꾸기 전의 말일 때만 넣음. 목록이나 단계로 나눈 줄에 틀린 곳이 있으면 그 줄만 말한 그대로 되돌림. 그 밖의 답은 버리고 규칙이 다듬은 글을 그대로 둠. 이 확인도 틀린 답을 모두 막지는 못함
- 글자 판이 열려 있어도 다듬음. "되돌리기"는 위쪽 줄에 나오고, 글을 치기 시작하면 그 자리에 낱말의 제안이 나옴
- "은행에 가. 은행은 닫았겠다. 우체국에 가 줘."를 "우체국에 가 줘."로 줄인 답처럼 앞의 말을 거둔 것인지 확신할 수 없으면, 답을 넣고 `"은행에 가. 은행은 닫았겠다"를 뺐습니다`라고 알림. 음성 판에서는 카드로, 글자 판에서는 "되돌리기"의 옆에 보임. "되돌리기"를 누르면 말한 그대로 돌아감. 거둔 까닭이 답의 뒤에 남았으면 그 문장을 빼고 넣음. "아니다" 같은 신호도 앞의 것이 안 되는 까닭도 없이 할 일이 빠졌거나, 이미 한 일("보냈어"), 조건, 하지 말라는 말, 약 먹는 때를 뺐거나, 뒤의 말에 "도"가 있으면 넣지 않음. 설정의 "확실하지 않아도 고치고 알리기"를 끄면 확신할 수 없는 답은 모두 넣지 않음
- 쉬었다가 "아니 목요일."처럼 값만 다시 말하면, 앞의 글에 밑줄이 있는 동안에는 언어 모델에 묻지 않고 규칙으로 앞의 값을 바꿈
- 말이 끝난 뒤의 정리는 한국어와 영어로 말한 네 낱말부터 100낱말(250자)까지의 글에만 함. 입력란의 글 전체를 읽을 수 없거나 0.3초 안에 읽지 못하는 앱에서는 하지 않고, 한 줄짜리 입력란에서는 줄을 나누지 않음
- 고치기 버튼으로 시킨 지시를 듣거나 그 답을 기다리는 동안에 확정된 글은 다듬지 않고 바로 밑줄을 없앰
- 언어 모델이 늦거나, 메모리가 모자라 열지 못하거나, 답을 버렸을 때는 알리지 않음
- 검색어, 주소, 이메일, 숫자, 비밀번호 입력란, 앱이 커서 앞의 글을 알려 주지 않는 입력란, 같은 줄의 뒤에 글이 있는 자리, 여러 줄로 말한 글, 목록 뒤에 이어 말한 세 낱말 이하의 글이나 다음 번호의 항목, 한국어와 영어와 일본어가 아닌 글은 언어 모델에 맡기지 않음
- 목록 뒤에 네 낱말 이상 이어 말하면 그 글만 따로 다듬고 정리함. 앞의 목록은 바꾸지 않음
- 이번에 말한 글만 넘기고 입력란에 있던 글은 넘기지 않음. 글은 기기 밖으로 나가지 않음
- 앱의 기록에는 규칙이 다듬은 글을 남김

키를 누르면 진동합니다. 띄어쓰기와 엔터 같은 기능 키와 지우기는 글자 키보다 조금 셉니다. 지우기를 누르고 있으면 지우는 동안 진동이 이어집니다. 시스템의 터치 진동을 꺼도 울리고, 휴대폰이 무음 모드이면 울리지 않습니다. 밀기, 길게 누르는 시간, 지우는 빠르기, 진동의 세기는 설정의 "제스처 및 피드백"에서 바꿉니다.

음성 키보드를 골라 두면 화면을 찍을 때마다 그 스크린샷을 클립보드에 넣습니다. 키보드가 닫혀 있어도 되고, 그림을 받는 입력란에서 작은 그림이 든 "붙여넣기"를 누르면 들어갑니다. 찍은 직후에는 낱말을 적는 중이어도 낱말의 제안보다 먼저 나오고, 이어서 글자를 치면 제안에 자리를 내어 줍니다. 찍은 화면은 작은 그림을 보여 주려고만 열고 메모리에만 둡니다. 앱의 설정에서 끌 수 있습니다.

| 상황 | 동작 |
|---|---|
| 사진 접근을 허용하지 않음 | 이 기능만 동작하지 않음. 그림을 받는 입력란에서 자판을 열 때 한 번 알리고, 누르면 앱이 열림. 음성 키보드를 고른 뒤 앱을 처음 열 때 한 번 묻고, 그 뒤에는 설정의 "스크린샷을 클립보드에 저장"을 누를 때만 물음 |
| Android 14 이상에서 사진 몇 장만 허용함 | 새로 찍은 화면은 볼 수 없으므로 허용하지 않은 것과 같음 |
| 키보드의 프로세스가 끝나 있는 동안 찍음 | 키보드를 다시 열 때 넣음. 5분이 지났거나 그 뒤에 다른 것을 복사했으면 넣지 않음 |
| 카메라로 찍은 사진, 받은 그림 | 넣지 않음. 폴더의 이름이 `Screenshots`인 그림만 봄 |

그림의 폴더와 시각만 보고 내용은 읽지 않습니다. 그림을 붙여넣은 앱에는 시스템이 그 그림 하나만 읽을 권한을 줍니다.

고치기 버튼은 글자를 찾아 바꾸는 다음 지시를 규칙으로 처리합니다. 언어 모델을 받지 않아도 쓸 수 있습니다.

| 지시의 예 | 결과 |
|---|---|
| "목요일을 금요일로 바꿔", "목요일 말고 금요일로" | 고칠 글에 있는 "목요일"을 모두 바꾸고 뒤의 조사를 받침에 맞춤. "세 시"라고 말해도 "3시"를 찾음. "내일 세 시를 네 시로"처럼 때나 수를 바꾸면 종류가 같은 값만 바꿈 |
| "내일은 빼", "내일 지워" | 그 말을 뒤의 조사와 함께 모두 뺌 |
| "되돌려" | 마지막으로 고친 것을 되돌림 |

말을 마치고 1초가 지나면 글을 고치고, 10초 동안 말이 없으면 듣기를 끝냅니다. 그 사이에 입력란의 글이 바뀌었거나, 바꾸거나 뺄 때나 수가 글에 여러 번 나오거나, 글자 수 제한 때문에 새 글이 다 들어가지 않으면 글을 그대로 두고 까닭을 알립니다. 지시와 고친 글은 기록과 배운 낱말에 남기지 않고, 받아쓴 글의 기록은 말한 그대로 둡니다. 선택한 글을 고치면 굵은 글씨나 링크 같은 서식은 없어지고 되돌려도 돌아오지 않습니다. 음성 판의 버튼은 비밀번호 입력란만 빼고 늘 나오고, 고칠 글이 없으면 누를 때 알립니다. 이 앱의 입력란에 있는 글은 읽지 않으므로 고칠 수 없다고 알립니다. 앱이 기록하지 말라고 표시한 입력란에서도 고칠 수 있습니다. 주소창이 받아쓴 글의 뒤에 스스로 채워 골라 둔 글은 빼고 고칩니다.

"더 공손하게", "짧게 줄여 줘"처럼 뜻을 말한 지시, "금액은 빼 줘"처럼 값의 종류를 빼라는 지시, 바꾸거나 뺄 말이 글에 없는 지시는 앱에서 고른 [언어 모델](#언어-모델)에 맡깁니다. 고칠 글은 500자까지 맡길 수 있고, 글과 지시는 기기 밖으로 나가지 않습니다. 지시, 고칠 글, 모델의 답은 로그에도 남기지 않습니다. "되돌리기"가 보이는 동안 이어서 시키면 바로 앞의 지시와 그 결과도 함께 넘깁니다. 글이 길면 모델이 생각하는 길이를 줄이고, 그래도 모델에 들어가지 않으면 앞의 지시와 결과를 빼고 넘깁니다.

| 상황 | 동작 |
|---|---|
| 언어 모델을 받지 않음 | 글을 그대로 두고, 앱에서 모델을 받으면 된다고 알림. 바꾸거나 뺄 말이 글에 없으면 찾지 못했다고 알림 |
| 답을 기다리는 동안 | 지시와 지난 시간을 "모델 여는 중"이나 "생각하는 중"과 함께 보여 줌. "멈추기"를 누르거나, 글을 치거나, 커서를 옮기거나, 입력란이 다시 열리면 멈추고 고칠 글을 그대로 둠 |
| 답을 기다리는 동안 화면을 돌리거나 어두운 모드가 바뀜 | 기다리던 답을 버리고 화면이 바뀌었다고 알림. 고칠 글은 그대로 둠 |
| 답이 늦음 | 모델을 여는 데 120초, 연 뒤 답하는 데 30초(답하기 전에 생각하는 모델은 60초)가 넘으면 멈추고 글을 그대로 둠. 고치기 버튼을 누를 때 모델을 미리 열기 시작함 |
| 답이 옴 | 글을 넣고 바뀐 곳, 모델의 이름, 걸린 시간을 음성 판에 보여 줌. "되돌리기"로 돌아갈 수 있음 |
| 숫자, 때, 주소, 이름, 부정하는 말, 조건이 달라졌거나, 빠진 것이 있거나, 말하지 않은 약속이 생긴 것 같음 | 묻지 않고 글을 넣고, 무엇이 달라졌는지를 바뀐 곳의 아래에 적음. 예를 들면 "금액이 바뀌었을 수 있습니다: 3만 원 → 5만 원" |
| 답이 비었거나, 지나치게 길거나, 모델의 설명이 섞였거나, 시키지 않은 한자나 가나가 섞임 | 글로 쓸 수 없는 답이므로 넣지 않고 까닭을 알림. 고칠 글은 그대로 둠 |

답은 규칙으로 확인하므로 뜻이 바뀐 답을 모두 찾지는 못하고, 맞는 답에 까닭을 알릴 때도 있습니다. 보내기 전에 바뀐 곳을 확인해 주세요. "영어로"처럼 번역을 시키는 지시도 언어 모델에 맡기지만, 번역의 품질은 시험하지 않았습니다.

키보드는 이 앱의 입력란에 있는 글을 읽지 않습니다. 그래서 앱의 찾기나 사전에서 쓸 때는 마침표를 문장 부호로 바꾸지 않고, 받아쓴 뒤의 "지우기"도 나오지 않습니다.

비밀번호와 숫자를 적는 입력란에서는 자판이 먼저 열리고, 그 밖의 입력란에서는 마지막에 쓴 판이 열립니다. 비밀번호와 앱이 기록하지 말라고 표시한 입력란에서는 받아쓴 글을 기록에 남기지 않고 낱말도 배우지 않습니다.

키보드의 화면은 입력란을 누를 때마다 바로 나타나야 하므로 WebView를 쓰지 않습니다. Rust 코드가 Android의 View 하나에 직접 그립니다. 화면의 구성(`core/src/keyboard/`)과 자판의 로직(`core/src/keys/`)은 Android에 의존하지 않아서, PC에서 시험하고 다음 명령으로 여러 화면 크기의 모습을 HTML 파일로 볼 수 있습니다.

```powershell
cargo run -p verbatim-core --example keyboard -- target\keyboard.html
```

## 백그라운드 동작

Android는 앱이 가려지면 마이크 입력을 끊고 잠시 뒤 프로세스를 멈춥니다. 그래서 하던 일이 있는 동안 foreground service를 실행해, 화면을 잠그거나 다른 앱으로 넘어가도 그 일을 끝까지 이어 갑니다. 이어 가는 일과 진행 상태는 알림에 나옵니다.

| 이어 가는 일 | 알림의 제목 | 알림의 버튼 |
|---|---|---|
| 마이크 받아쓰기 | 듣는 중(경과 시간 표시) | 받아쓰기 멈춤 |
| 녹음을 멈춘 뒤 남은 구간의 전사, 단어 타임스탬프, 화자 구분 | 전사 중 | |
| 모델과 NPU용 encoder 받기 | 모델 받는 중. 연결이 끊겼으면 연결이나 Wi-Fi를 기다리는 중(진행률 표시) | 받기 취소 |

| 상황 | 동작 |
|---|---|
| 화면이 가려진 동안 | 중간 결과를 전사하지 않음. 앱을 다시 열면 그동안 확정된 글이 모두 표시됨 |
| 최근 앱 목록에서 앱을 지움 | 하던 일이 끝날 때까지 이어 감. 그동안 앱을 다시 열면 받아쓴 글이 남아 있음. 음성 키보드를 쓰고 있으면 하던 일이 없어도 앱을 끝내지 않음 |
| 마이크 권한을 두 번 거부해 시스템이 더는 묻지 않음 | 마이크를 누르면 처음에는 알림만 나오고, 다시 누르면 앱의 시스템 설정을 엶. 앱을 다시 시작하면 처음부터 셈 |
| 앱과 음성 키보드가 모두 닫혀 있고 하던 일도 없는 채로 3분이 지남 | 모델을 닫아 메모리를 돌려줌. 앱이나 음성 키보드를 열면 모델을 다시 엶 |
| 언어 모델을 60초 동안 쓰지 않거나 남은 메모리가 512 MB보다 적음 | 언어 모델을 닫음. 다음에 쓸 때 다시 엶 |
| 언어 모델이 답하는 동안 받아쓰기를 시작함 | 답하던 것을 멈춤. 언어 모델은 열어 둠 |
| 받아쓰는 동안 설정에서 모델을 바꾸거나 모델 받기가 끝남 | 하던 받아쓰기와 남은 전사를 마친 뒤 모델을 다시 엶 |
| 알림 권한을 거부함 | 알림만 나오지 않고 하던 일은 이어 감 |
| 모델을 받다가 연결이 끊김 | 받은 부분을 두고, 1초, 2초, 4초로 늘려 30초까지의 간격으로 다시 요청함. 10분 동안 더 받지 못하면 멈추고 알림. 서버의 오류, 저장 공간 부족, 서버의 파일이 바뀐 때에는 다시 요청하지 않음 |
| Wi-Fi에서 받다가 모바일 데이터로 바뀜 | 모바일 데이터로 넘어가지 않고 Wi-Fi를 같은 방법으로 기다림. 모바일 데이터에서 직접 받기를 눌렀으면 어느 연결로든 이어 받음. 데이터 요금이 든다고 표시된 Wi-Fi는 모바일 데이터처럼 다룸 |
| 모델 받기가 24시간에 6시간을 넘김(Android 15 이상의 제한) | 받기를 멈춤. 나중에 받던 곳부터 이어 받음 |

## 글 다듬기와 사전

전사한 글은 화면에 나오기 전에 사전의 단어로 고친 다음(`core/src/dictionary.rs`) 말한 그대로가 아니라 다듬은 글로 바꿉니다(`core/src/refine/`).

| 하는 일 | 말한 글 | 다듬은 글 |
|---|---|---|
| 간투어 빼기 | 음, 다음 주 어 발표는 목요일입니다. | 다음 주 발표는 목요일입니다. |
| 되풀이 빼기 | 제가 제가 내일 연락드릴게요. | 제가 내일 연락드릴게요. |
| 스스로 고친 말 반영 | 내일 세 시, 아니 네 시에 만나요. | 내일 4시에 만나요. |
| 뒤에 값만 말해 고친 말 반영 | 분리수거는 수요일이야. 아니 목요일. | 분리수거는 목요일이야. |
| 표기 | 공일공 일이삼사 오육칠팔이에요. | 010-1234-5678이에요. |
| 구조 | 할 일은 세 가지야. 첫째, 청소. 둘째, 빨래. 셋째, 장보기. | 번호 목록 |

규칙은 뜻이 바뀌지 않는 것이 확실할 때만 고치고, "그 사람", "아주 아주", "세 개가 아니라 네 개", "2만 5천 원, 아니 6천 원"처럼 다르게 읽힐 수 있는 말은 그대로 둡니다. 한국어와 영어만 다듬습니다. Cohere Transcribe 2 계열은 모델이 clean 모드에서 간투어를 이미 빼고 전사합니다.

다듬는 때에 따라 고치는 범위가 다릅니다.

| 때 | 고치는 것 |
|---|---|
| 중간 결과 | 없음. 사전의 단어로만 고친 말한 그대로의 글을 보여 줌 |
| 구간이 확정될 때 | 구조를 뺀 전부. 음성 키보드는 입력란에 넣은 글을 다시 고치지 않으므로 여러 줄 입력란이면 구조도 정함 |
| 받아쓰기가 끝났을 때 | 전부. 말한 그대로의 글에서 다시 시작해, 앞 구간의 말을 뒤 구간에서 고친 것과 여러 구간에 걸친 목록까지 찾음. 화자가 여러 명이면 한 사람이 이어 말한 구간끼리만 봄. 음성 키보드의 기록에는 하지 않음 |

검색어를 적는 입력란에서는 구조를 정하지 않고, 비밀번호 입력란에서는 이 규칙을 쓰지 않습니다. 사전의 단어로 고치는 것과 모델의 clean 모드는 입력란과 상관없이 적용됩니다. 고친 구간에는 말한 그대로의 글과 고친 곳의 목록이 함께 저장됩니다. 시험 자료는 `core/tests/refine/`에 있고, `cargo run -p verbatim-core --example refine`으로 글을 넣어 결과를 볼 수 있습니다.

글을 눌러 여는 패널의 "말한 그대로 쓰기"로 구간마다 말한 그대로의 글로 되돌리고, "다듬은 글 쓰기"로 다시 다듬은 글을 쓸 수 있습니다. 이 구간 때문에 고쳤던 다른 구간의 글도 함께 바뀝니다. 되돌린 구간은 기록에 저장되고 전체를 다시 다듬을 때도 그대로 둡니다.

맞게 적힌 글을 틀리게 바꾸지 않도록 사전은 다음과 같은 말만 고칩니다.

| 고치는 말 | 예 | 고치지 않는 때 |
|---|---|---|
| "다르게 적히는 말"에 적은 표기 | "헥사곤" → "Hexagon" | 두 글자 이하의 한글 표기 뒤에 아래의 조사가 아닌 글자가 이어질 때("깃"과 "깃발") |
| 대소문자만 다른 말 | "tauri" → "Tauri" | 바로 옆 단어가 소문자로 적은 외국어일 때("IT"와 "it works") |
| 띄어쓰기만 다른 말 | "플래그 스태프" → "플래그스태프" | 붙일 말이 다섯 글자보다 짧거나, 한 글자로 떨어진 조각이 있거나, 소문자 로마자로 이어지거나("login"과 "log in"), 뒤에 아래의 조사가 아닌 글자가 이어질 때("시리"와 "세 시 리허설") |

단어 뒤에 올 수 있는 조사는 `core/src/dictionary.rs`의 `PARTICLES`에 있습니다. "에서의", "나"처럼 이 목록에 없는 조사가 붙으면 두 글자 이하의 한글 표기와 띄어쓰기만 다른 말은 고치지 않습니다.

글자가 다른 말은 비슷해도 고치지 않습니다. "김민정"과 "김민성", "S24"와 "S25", "전자결재"와 "전자결제"처럼 둘 다 맞는 말을 글자만 보고 구별할 수 없기 때문입니다. 자주 틀리게 적히는 표기는 "다르게 적히는 말"에 넣습니다.

일본어와 중국어처럼 띄어 쓰지 않는 글에서는 문장의 안쪽에 있는 말도 찾습니다. 다른 말의 일부를 고치지 않도록, 히라가나와 가타카나만으로 된 짧은 표기는 단어의 경계가 분명한 곳에서만 찾습니다.

Whisper와 Qwen3-ASR은 전사할 때 참고할 단어를 받을 수 있어서 사전의 단어를 모델에도 알려 줍니다.

## 기록

마이크를 켤 때마다 기록이 하나 생기고, 방금 받아쓴 글에서 "이어서 말하기"를 누르면 같은 기록에 이어집니다. 음성 키보드로 적은 글과 앱에서 말한 글은 한 기록에 섞지 않습니다. 구간이 확정될 때마다 저장하므로 앱이 갑자기 종료되어도 그때까지의 글이 남습니다. 저장하는 형식과 고른 이유는 [받아쓴 글을 기록마다 JSON Lines 파일 하나로 저장](docs/decisions/0006-store-records-as-json-lines.md)에 있습니다.

| 항목 | 내용 |
|---|---|
| 저장하는 것 | 글, 다듬기 전의 글, 단어 타임스탬프, 화자, 측정값, 음성 키보드의 자판이 제안할 배운 낱말(`learned.json`). 음성은 저장하지 않음 |
| 두는 기간 | 계속, 30일, 7일, 24시간, 남기지 않음 가운데 선택. 기본값은 계속. 기간이 지나 기록을 지워도 배운 낱말은 남음 |
| 지우기 | 지운 직후의 알림에서 되돌릴 수 있음. "모두 지우기"는 사용량과 배운 낱말까지 지우고 되돌릴 수 없음 |
| 배운 낱말 | 받아쓴 글을 기록으로 저장할 때 그 글의 낱말을 배움. 자판으로 적은 낱말은 두 번째로 적을 때부터 글자로 저장하고, 처음에는 알아볼 수 없는 해시만 남김. 버린 글과 기록하지 않는 입력란의 글에서는 배우지 않음. 기록 하나를 지워도 남고, 설정의 "배운 낱말 지우기"로 따로 지움. 앱에 든 낱말 목록에서 사용자가 제안하지 않게 한 낱말도 함께 저장하고 함께 지움. 두는 기간을 "남기지 않음"으로 바꾸면 배운 낱말을 지우고 더 배우지 않음 |
| 홈의 사용량 | 받아쓴 시간과 글자 수. 기록을 하나씩 지우거나 남기지 않아도 숫자는 남음 |

## 단어 타임스탬프

Cohere Transcribe 2와 Cohere Transcribe 2 Nano는 단어마다 발화가 시작한 시각과 끝난 시각을 직접 냅니다(10 ms 단위, 모델에 포함된 CTC head로 정렬). 확정된 글을 누르면 그 구간의 단어별 시각이 나옵니다. 시각은 구간의 시작을 0으로 센 초입니다.

Qwen3-ASR과 Whisper large-v3-turbo로는 단어 타임스탬프를 구하지 않습니다. 이 모델을 쓸 때는 Cohere Transcribe 2 Nano를 정렬 모델로 함께 열어, 전사 모델이 쓴 글을 같은 음성에 맞춰 정렬합니다.

```mermaid
flowchart LR
    pcm["확정된 구간의 음성"] --> asr["전사 모델<br/>Qwen3-ASR, Whisper"]
    pcm --> align["정렬 모델<br/>Cohere Transcribe 2 Nano<br/>encoder와 CTC head"]
    asr -- "글" --> shown["화면과 기록"]
    asr -- "글" --> align
    align -- "단어별 시각" --> shown
```

| 항목 | 내용 |
|---|---|
| 정렬 방법 | 정렬 모델의 encoder로 음성을 읽고, decoder는 실행하지 않은 채 주어진 글을 CTC head의 출력에 맞춤. `nn/src/cohere/align.rs` |
| 실행 위치 | 전사와 다른 스레드, CPU. 글은 정렬을 기다리지 않고 먼저 표시됨 |
| 정렬 모델 파일 | 기기에 없으면 설정의 "고급"에 받기 버튼 표시(528 MB) |
| 정확도 | 한국어 26초 샘플에서 Whisper와 Qwen3-ASR 1.7B의 글을 정렬한 시각은, 같은 단어에 대해 Cohere Transcribe 2 Q8_0이 직접 낸 시각과 최대 80 ms, 평균 8 ms 차이 |

중간 결과에서는 단어 타임스탬프를 구하지 않습니다.

## 화자 구분

확정된 구간마다 누가 말했는지 구합니다. 화자가 한 명이면 아무것도 표시하지 않고, 두 명 이상이면 화자가 바뀌는 곳마다 이름과 색 점을 붙이고 글 위에 화자의 목록과 말한 비율을 둡니다. 이름은 "화자 1", "화자 2"로 시작하며, 눌러서 바꿀 수 있습니다. 화자 구분 모델은 NVIDIA의 Nemotron 3 Diarization(Q8_0 GGUF, 109 MB)이고 `nn/src/diar/`가 CPU에서 실행합니다.

```mermaid
flowchart LR
    pcm["확정된 구간의 음성"] --> asr["전사 모델"]
    asr -- "글, 단어 타임스탬프" --> split["화자별로 글 나누기<br/>단어마다 겹치는 화자 선택"]
    pcm -- "전사가 끝난 순서대로" --> diar["화자 구분 모델<br/>앞선 구간의 화자를 기억"]
    diar -- "화자별 발화 시간" --> count{"아래 기준에 맞는<br/>화자가 두 명 이상"}
    count -- "예" --> split
    count -- "아니오" --> plain["화자 표시 없음"]
    split --> shown["화자의 이름이 붙은 문단"]
```

| 항목 | 내용 |
|---|---|
| 화자의 수 | 기록 전체에서 말한 시간의 합이 0.6초 이상이고, 한 번에 0.6초 이상 말했거나 전체의 1% 이상을 말한 화자만 셈(`core/src/speaker.rs`). 잘못 잡힌 짧은 화자 때문에 한 명의 글이 나뉘지 않게 함 |
| 실행 단위 | 구간마다 한 번. 확정된 구간의 음성을 화자 구분 모델에 이어 넣고 그 자리에서 실행. 모델의 스트리밍 설정은 0.7초마다 실행하므로 쓰지 않음(아래 표) |
| 화자 번호 | 기록마다 처음 말한 순서대로 1번부터 8번까지. 모델이 앞선 구간의 화자를 기억하므로 이어서 말하면 같은 사람은 같은 번호. 모델을 닫았다가 다시 연 뒤 두 명 이상이 말한 기록에 이어 말하면 새 번호 |
| 실행 위치 | 전사와 다른 스레드, CPU, 스레드 수는 설정값의 절반. 글은 화자를 기다리지 않고 먼저 표시됨 |
| 구간 안의 화자 전환 | 단어 타임스탬프가 있으면 단어마다 발화 시간이 가장 많이 겹치는 화자를 골라 화자가 바뀌는 곳에서 글을 나눔. 없으면 구간에서 가장 오래 말한 화자 한 명으로 표시 |
| 화자를 정하지 못한 구간 | 앞 문단의 화자가 이어 말한 것으로 표시. 처음 나온 화자의 짧은 발화에서 나타남 |
| 넣는 음성 | 글이 나온 구간만. 구간 사이의 침묵은 넣지 않고 구간 뒤에 무음 200 ms를 덧붙임 |
| 모델 파일 | 모델 목록의 "화자 구분"에서 받기와 지우기. 전사 모델을 받을 때 함께 받음. SHA-256 검증 |

화자 구분 모델을 실행하는 방법에 따른 계산량입니다. 이 모델을 transcribe.cpp로 실행하던 때에 PC(Xeon W-2245, 4스레드)에서 화자 8명이 나오는 92초 샘플로 쟀고, 값은 음성 길이에 대한 계산 시간의 비율입니다.

| 실행 방법 | 계산 시간 / 음성 길이 | 비고 |
|---|---|---|
| 모델의 스트리밍 설정(지연 1.04초) | 0.92 | 0.72초마다 실행. 화자 기억이 차면 한 번에 1초까지 걸림 |
| 구간마다 한 번(앱의 방법) | 0.10 | 4, 7, 3, 9, 5초씩 끊어 넣음. 파일 전체를 한 번에 실행한 결과와 100 ms 단위로 94.7% 일치하고 화자 8명의 번호가 같음 |
| 파일 전체를 한 번에 | 0.05 | 녹음이 끝난 뒤에만 가능 |

S25에서 같은 샘플을 Cohere Transcribe 2 Nano Q8_0(CPU 8스레드, 화자 구분 4스레드)으로 실행한 결과입니다(구간 10개, 음성 88.4초). 이것도 transcribe.cpp로 실행하던 때의 값이고, `nn/`으로 바꾼 뒤에는 재지 않았습니다.

| 항목 | 결과 |
|---|---|
| 화자 | 화자 1~8이 모두 나오고, 끝에 다시 나온 화자가 처음과 같은 번호 |
| 화자 구분 시간 | 구간마다 0.06~2.0초, 합계 9.6초(음성 길이의 0.11배). 화자 기억이 차기 전의 처음 두 구간만 0.15초 미만 |

한 명이 말하는 음성에서 다른 화자가 잡히는지는 transcribe.cpp로 실행하던 때에 그 저장소의 샘플로 PC에서 확인했습니다. 5분 길이의 연설을 포함한 샘플 가운데 두 번째 화자가 0.6초 넘게 잡힌 것은 23초 길이의 연설 하나였고, 그 시간은 1.0초였습니다.

## 링크 분석과 반영 내용

| 링크 | 내용 | 앱에 반영한 것 |
|---|---|---|
| [CohereLabs/cohere-transcribe-2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) | 2B 파라미터 음성 인식 모델(Apache-2.0). FastConformer encoder 48층 + Transformer decoder 8층, 14개 언어, 16 kHz mono, 한 번에 35초까지 처리. verbatim과 clean 두 가지 transcript mode. native streaming, 자유 프롬프트, 화자 분리는 없음. 4초 미만 음성은 언어 자동 감지 오류가 늘어남 | 전사 모델, clean 모드를 쓰는 글 다듬기, 언어 선택(기본 한국어, 자동 감지 가능), VAD 구간 분할 방식, 구간 최대 길이 29초 |
| [YouTube _vME_ky2FFA](https://youtu.be/_vME_ky2FFA) | "I Rebuilt Wispr Flow for Free". Windows용 받아쓰기 앱 Voxa 소개. 저장소는 [bennettc1213/voxa](https://github.com/bennettc1213/voxa) (Electron, 음성을 Groq의 Whisper와 LLM에 보내 전사하고 다듬음) | 누르는 동안 받아쓰기와 계속 받아쓰기, 간투어 정리(LLM 대신 모델의 clean 모드), 사전(LLM 대신 글자 비교) |
| [VoxaAI/voxa](https://github.com/VoxaAI/voxa) | Alexa와 Google Assistant 음성 앱을 만드는 Node.js 프레임워크. 영상의 받아쓰기 앱과 이름만 같음 | 없음 |

Voxa의 command mode, styles, snippets는 LLM이 필요해 넣지 않았습니다. 화면의 구성과 기록, 사전, 사용량은 [Typeless](https://www.typeless.com/ko)를 참고해 다시 설계했습니다.

## 런타임 선택

모델은 모두 [직접 만든 추론 엔진](docs/decisions/0008-write-own-inference-engine.md) `nn/`으로 실행합니다. [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) v0.6.0(ggml, C API)은 결과와 속도를 비교할 때만 씁니다. transcribe.cpp를 고를 때 검토한 선택지와 고른 이유는 [전사 런타임으로 transcribe.cpp 채택](docs/decisions/0001-use-transcribe-cpp.md)에 있습니다.

`nn/`은 기기가 지원하는 명령어(dotprod, i8mm)를 실행 중에 확인해 커널을 고릅니다. transcribe.cpp의 arm64 빌드는 `-march=armv8.2-a+dotprod+fp16`으로 컴파일합니다. i8mm은 켜지 않았습니다. ggml이 i8mm을 감지하면 Q8_0에서 더 빠른 tinyBLAS 경로를 컴파일에서 제외하기 때문입니다.

## 실행 장치

앱은 모델을 실행할 장치를 스스로 고릅니다. 기기에 NPU가 있고 모델의 NPU용 encoder가 있으면 encoder를 NPU에서 실행하고, 하나라도 없으면 모델 전체를 CPU에서 실행합니다. GPU로 실행하지 않는 이유와 근거가 된 측정값은 [GPU 실행을 빼고 NPU를 우선으로 사용](docs/decisions/0005-drop-gpu-prefer-npu.md)에 있습니다.

### NPU 결과 검증

NPU driver에 따라 연산 결과가 틀리게 나올 수 있습니다. 그래서 NPU에 모델을 처음 올릴 때 내용을 아는 음성 두 개(내장 한국어 샘플의 5.4초 구간과 6.4초 구간)를 이어서 전사해 각각 기준 글과 비교합니다(`core/src/check.rs`). 음성 하나로는 두 번째 전사부터 첫 전사의 글을 다시 내는 오류를 찾지 못합니다.

```mermaid
flowchart TD
    open["모델 열기"] --> able{"NPU와 NPU용<br/>encoder가 있음"}
    able -- "아니오" --> cpu["CPU로 실행"]
    able -- "예" --> known{"이 모델의<br/>검증 결과"}
    known -- "통과로 저장됨" --> npu["encoder를 NPU로 실행"]
    known -- "실패로 저장됨" --> cpu
    known -- "없음" --> run["내장 음성 두 개를<br/>이어서 전사"]
    run --> sim{"두 결과 모두 기준 글과의<br/>유사도 0.8 이상"}
    sim -- "예" --> npu
    sim -- "아니오" --> cpu
```

유사도는 글자와 숫자만 남긴 두 글의 편집 거리로 계산합니다. 검증 결과는 모델별로 저장하고 앱을 다시 설치하거나 업데이트하면 다시 검증하며, 실패했으면 모델 목록의 NPU 줄에 이유를 표시합니다. 실패한 모델은 "다시 검증"으로 다시 시험합니다. 받아쓰는 도중에 NPU 실행이 실패하면 CPU로 이어서 전사하고, 저장한 검증 결과를 지워 다음에 모델을 열 때 다시 검증합니다.

| 상황 | 동작 |
|---|---|
| NPU로 모델을 열지 못하거나 검증에서 틀린 결과가 나옴 | 그 모델을 CPU로 열고 검증 결과를 실패로 저장 |
| NPU에 모델을 올리거나 NPU에서 처음 전사하던 중 네이티브 오류로 앱이 종료됨 | 그 모델의 검증 결과를 실패로 저장하고, 다음 실행에서 CPU로 실행 |
| NPU를 찾던 중 네이티브 오류로 앱이 종료됨 | 다음 실행부터 NPU를 쓰지 않음. 설정의 "다시 찾기"를 누르거나 앱을 업데이트하면 해제 |
| 위의 두 경우에 사용자나 시스템이 앱을 끝냄 | 다음 실행에서 NPU를 다시 씀. 같은 일에서 연달아 세 번 끝나면 드라이버가 멈춘 것으로 보고 위와 같이 처리 |

NPU driver 안에서 앱이 종료되면 예외로 잡을 수 없습니다. 그래서 NPU driver 코드를 실행하는 호출의 앞뒤를 파일에 기록해 두고(`app/src/driver.rs`), 다음 실행에서 끝나지 않은 기록이 있으면 시스템에 프로세스가 끝난 까닭을 물어 위 표와 같이 처리합니다.

### transcribe.cpp에 적용하는 수정

`cargo xtask setup`이 `patches/transcribe.cpp/`의 patch를 번호순으로 적용합니다.

| patch | 내용 |
|---|---|
| `0002` | encoder 자리에 다른 실행 코드를 끼우는 API. `transcribe_whisper_set_cross_kv_source`, `transcribe_cohere_v2_set_encoder`. 자동 시험의 `--ez oldEngine true`에서만 씀 |
| `0004` | Qwen3-ASR의 encoder 자리에 다른 실행 코드를 끼우는 API `transcribe_qwen3_asr_set_encoder`. 자동 시험의 `--ez oldEngine true`에서만 씀 |

## NPU 실행

Snapdragon의 NPU(Hexagon HTP)는 입력 크기가 고정된 그래프를 Qualcomm의 QNN runtime으로 실행하므로, 입력 길이가 정해져 있는 encoder만 NPU용 파일로 바꿔 쓰고 토큰마다 반복 실행하는 decoder는 CPU에 둡니다.

NPU용 encoder는 모델의 encoder를 특정 SoC의 NPU에 맞춰 미리 컴파일한 파일(QNN context binary)입니다. CPU가 쓰는 모델 파일(GGUF)은 NPU에서 실행할 수 없으므로, NPU를 쓰려면 GGUF와 함께 이 파일이 있어야 합니다.

encoder만 옮긴 이유는 [NPU 실행에서 encoder만 QNN으로 옮기고 decoder는 CPU에 둠](docs/decisions/0002-run-only-encoder-on-npu.md)에, QNN runtime을 APK에 넣은 이유는 [NPU 실행에 필요한 QNN runtime을 공개 APK에 포함](docs/decisions/0003-bundle-qnn-runtime.md)에 있습니다.

```mermaid
flowchart LR
    A["음성 구간"] --> M["mel<br>CPU"]
    M --> E["encoder<br>NPU (QNN context binary)"]
    E --> D["decoder<br>CPU (nn)"]
    E --> H["단어 타임스탬프 head<br>CTC head는 CPU,<br>단어 경계 head는 NPU 또는 CPU"]
    D --> T["글"]
    H --> W["단어 타임스탬프"]
```

| 모델 | NPU용 encoder | 준비 방법 |
|---|---|---|
| Whisper large-v3-turbo | Qualcomm AI Hub Models가 배포하는 Snapdragon 8 Elite용 변환본(release v0.70.0)의 `encoder.bin`, 1.75 GB | 모델 목록의 NPU 줄에서 받기. zip 안의 `encoder.bin` 범위(1.60 GB)만 받아 압축을 풀고 SHA-256 검증 |
| Cohere Transcribe 2 Nano | F16 GGUF를 `cargo npu convert`로 변환한 `encoder_0.bin`. 30초 그래프 하나면 755 MB, 5초, 10초, 20초, 30초를 함께 담으면 780 MB. 단어 경계 head는 `boundary.bin`, 5 MB(없으면 CPU가 계산) | PC에서 변환해 기기로 복사. 방법은 [tools/npu/README.md](tools/npu/README.md) |
| Cohere Transcribe 2 | 같은 도구로 세 구간으로 나눠 변환한 `encoder_0.bin` ~ `encoder_2.bin`, 각 1.37 GB | 위와 같음 |
| Qwen3-ASR 1.7B | Q8_0 GGUF를 같은 도구로 변환한 `encoder_0.bin`, 660 MB. Q8_0과 Q4_K_M이 함께 씀 | 위와 같음 |
| Qwen3-ASR 0.6B | Q8_0 GGUF를 같은 도구로 변환한 `encoder_0.bin`, 390 MB | 위와 같음 |

| 항목 | 내용 |
|---|---|
| 대상 기기 | Snapdragon 8 Elite(Hexagon v79). APK에 이 세대의 라이브러리만 넣었고 NPU용 encoder도 이 SoC에 맞춰 컴파일된 파일 |
| QNN runtime | Maven의 `com.qualcomm.qti:qnn-runtime` 2.53.0에서 `libQnnHtp.so`, `libQnnSystem.so`, `libQnnHtpV79Stub.so`, `libQnnHtpV79Skel.so`를 APK에 포함(arm64-v8a, 31 MB) |
| 실행 코드 | `engine/src/npu/`. QNN 라이브러리를 실행 중에 열어 context binary를 올리고, 입출력을 fp32와 fp16 사이에서 변환 |
| Whisper 연결 | AI Hub의 encoder는 decoder cross attention의 K와 V를 출력. `nn/`의 decoder가 그 값을 그대로 받음 |
| Cohere Transcribe 2 연결 | `nn/`의 `ExternalEncoder`를 구현해 encoder 출력과 단어 타임스탬프 head의 입력 두 개를 전달. CTC head는 CPU에서 계산하고, 단어 경계 head는 `boundary.bin`이 있으면 NPU에서 실행 |
| 그래프의 구성 | 이름과 입출력의 번호, 자료형, 크기를 `engine/assets/npu-graphs.txt`에서 읽음. 파일은 크기와 일부 내용으로 구별. 표에 없는 파일을 열 때만 `libQnnSystem.so`로 읽음. 구성이 맞지 않으면 CPU로 실행 |
| 그래프의 길이 | 걸리는 시간은 음성이 아니라 그래프의 길이가 정함. Cohere Transcribe 2는 파일에 길이가 다른 그래프가 여러 개 있으면 음성이 들어가는 가장 짧은 것을 실행. 그래프가 하나인 파일도 사용 가능 |
| Qwen3-ASR 연결 | `nn/`의 `ExternalEncoder`를 구현해 encoder 출력을 전달. 처리 시간의 대부분을 차지하는 decoder(언어 모델)는 CPU에서 실행 |
| 길이 제한 | Cohere Transcribe 2와 Qwen3-ASR의 그래프는 변환할 때 정한 길이(기본 30초)까지 받고, 더 긴 구간은 CPU encoder가 실행 |
| 메모리 한도 | NPU 쪽 프로세서(cDSP)가 32-bit라서 session 하나에 context를 3.75 GB까지 올림. Cohere Transcribe 2의 NPU용 encoder는 합계 4.1 GB라서 session 두 개가 필요하고, QNN이 두 번째 session을 열지 못하면 CPU로 실행. S25에서는 세 개가 모두 올라감 |
| NPU가 없는 기기 | 모델 목록에 NPU 항목이 나오지 않고 모든 모델을 CPU로 실행 |

PC에서는 Qualcomm AI Runtime SDK의 HTP 시뮬레이터로 앱의 실행 코드(`engine/src/npu/`)와 NPU용 encoder를 확인했습니다. 실행 방법은 [tools/npu/README.md](tools/npu/README.md#검증)에 있습니다.

| 확인한 것 | 결과 |
|---|---|
| Whisper: AI Hub의 `encoder.bin`을 앱의 실행 코드로 HTP 시뮬레이터에서 실행하고 그 출력으로 decoder 실행 (한국어 10초 샘플) | CPU encoder로 전사한 글과 같음 |
| Cohere Transcribe 2 Nano: 변환한 ONNX(fp32)의 출력과 transcribe.cpp encoder의 출력 | 가장 큰 상대 오차 8.8e-5 |
| Cohere Transcribe 2 Nano: 30초 context binary를 앱의 실행 코드로 HTP 시뮬레이터(fp16)에서 실행 | 글과 단어 타임스탬프 8개가 CPU와 같음. 11초 그래프로 잰 출력의 cosine 유사도 0.9996 이상 |
| Cohere Transcribe 2 Nano: 두 구간으로 나눈 context binary를 같은 방법으로 실행 | 글과 단어 타임스탬프가 CPU와 같음 |
| Cohere Transcribe 2 Nano: 5초, 10초, 20초, 30초 그래프(fp32)의 출력과 transcribe.cpp encoder의 출력 (4.9초, 9.9초, 25.8초 음성) | 음성이 들어가는 모든 길이에서 가장 큰 상대 오차 1.2e-4 |
| Cohere Transcribe 2 Nano: 4.9초 음성을 5초 그래프와 30초 그래프로 HTP 시뮬레이터(fp16)에서 실행 | 기준값과의 cosine 유사도 0.999565, 0.999564 |
| Cohere Transcribe 2 Nano: 그래프 중간값의 크기 | mask 값(30,000)을 빼면 최댓값 2,628로 fp16 범위(65,504) 안 |
| Cohere Transcribe 2: 변환한 ONNX(fp32, 세 구간)의 출력과 transcribe.cpp encoder의 출력 | 가장 큰 상대 오차 4.2e-4 |
| Cohere Transcribe 2: 그래프 중간값의 크기 | tensor 5,280개 모두 fp16 범위 안 |
| Cohere Transcribe 2: context binary 세 개를 HTP 시뮬레이터에서 하나씩 실행해 이음 | 출력의 cosine 유사도 0.998 이상. 글이 CPU와 같고 단어 타임스탬프 7개 가운데 하나가 10 ms 다름 |
| Cohere Transcribe 2: context binary 세 개를 한 번에 올리기 | 시뮬레이터는 session이 하나라 세 번째가 올라가지 않음 |
| Qwen3-ASR 0.6B, 1.7B: 변환한 ONNX(fp32)의 출력과 transcribe.cpp encoder의 출력 | 가장 큰 상대 오차 3.1e-4, 5.8e-5. transcribe.cpp에 맞춰 convolution을 F16으로 계산하고, encoder 가중치를 F32로 푼 GGUF를 기준으로 삼은 값 |
| Qwen3-ASR 0.6B, 1.7B: 그래프 중간값의 크기 | fp16 범위를 넘는 tensor 없음. 가장 큰 값은 mask 값(30,000)이 들어간 tensor |
| Qwen3-ASR 0.6B, 1.7B: context binary를 앱의 실행 코드로 HTP 시뮬레이터(fp16)에서 실행 (한국어 10초, 26초 샘플) | 출력의 cosine 유사도 0.6B 0.99994 이상, 1.7B 0.99990 이상. 그 출력으로 decoder를 실행하면 두 모델 모두 글이 CPU와 같음 |
| Qwen3-ASR 0.6B: GELU 입력을 자르지 않은 그래프를 같은 방법으로 실행 | 26초 샘플에서 cosine 유사도 0.9974. block 14의 GELU 입력이 58까지 커지고 HTP의 fp16 GELU가 그 값에서 틀린 결과를 냄. 그래서 입력을 -5와 5 사이로 자른 값에 GELU를 적용 |

### Galaxy S25의 NPU

2026-12-20과 21에 S25(SM-S931N, Snapdragon 8 Elite, Android 17)를 무선 ADB로 연결해 자동 시험으로 확인한 결과입니다. 기기는 NPU를 `Hexagon HTP v79`로 알렸고, 다섯 모델 모두 NPU 결과 검증을 통과했습니다.

| 모델 | context binary를 올리는 시간 | 전사 결과 |
|---|---|---|
| Cohere Transcribe 2 Nano | 720 MB, 0.4~0.9초 | 글과 단어 타임스탬프 8개가 CPU와 같음 |
| Cohere Transcribe 2 | 1.3 GB 세 개, 하나에 1.6~2.7초 | 글과 단어 타임스탬프가 CPU와 같음(한국어 10초, 26초 샘플) |
| Whisper large-v3-turbo | 1.67 GB, 1.5초 | 글이 CPU와 같음 |
| Qwen3-ASR 0.6B | 372 MB, 0.2~0.4초 | 글이 CPU와 같음(한국어 10초, 26초 샘플) |
| Qwen3-ASR 1.7B | 630 MB, 0.3~0.8초 | 글이 CPU와 같음(한국어 10초, 26초 샘플) |

Qwen3-ASR의 CPU 경로는 Q8_0 가중치와 곱할 때 입력값도 8 bit로 양자화하고 NPU는 같은 가중치를 fp16으로 계산하므로, 두 encoder의 출력은 같은 값이 아닙니다. 다른 음성에서는 글이 달라질 수 있습니다.

속도와 전력은 아래 "Galaxy S25의 속도와 전성비"에 있습니다.

## Galaxy S25의 속도와 전성비

2026-12-21에 S25(SM-S931N, Snapdragon 8 Elite, Android 17)에서 v0.6.1로 잰 결과입니다. v0.6.1은 모든 모델을 transcribe.cpp로 실행하므로, 아래의 값은 `nn/`의 속도가 아닙니다. RTFx는 음성 길이를 전사 시간으로 나눈 값으로, 클수록 빠릅니다. 측정 조건, GPU의 값, 정확도까지 넣은 Pareto frontier는 [측정 기록](docs/benchmarks/2026-12-21-s25-speed-and-energy.md)에, 측정 도구와 계산 방법은 [tools/bench/README.md](tools/bench/README.md)에 있습니다.

| 모델 | 실행 장치 | 음성 1분 전사 시간 | RTFx | 전사 중 전력 | 쉴 때 전력 | 음성 1분당 에너지 | 쉴 때 전력 포함 | 21.5초 음성의 encoder, decoder 시간 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Cohere Transcribe 2 Nano Q8_0 | CPU | 4.2초 | 14.4 | 8.76 W | 0.67 W | 33.8 J | 36.6 J | 849 ms, 664 ms |
| Cohere Transcribe 2 Nano Q8_0 | NPU | 1.9초 | 31.1 | 8.35 W | 0.74 W | 14.7 J | 16.1 J | 131 ms, 432 ms |
| Cohere Transcribe 2 Q8_0 | CPU | 13.8초 | 4.3 | 9.20 W | 0.84 W | 115.4 J | 127.0 J | 4,497 ms, 905 ms |
| Cohere Transcribe 2 Q8_0 | NPU | 7.2초 | 8.4 | 6.71 W | 1.06 W | 40.5 J | 48.1 J | 995 ms, 1,005 ms |
| Cohere Transcribe 2 Q4_K_M | CPU | 17.4초 | 3.5 | 9.76 W | 1.24 W | 148.3 J | 169.8 J | 5,847 ms, 774 ms |
| Cohere Transcribe 2 Q4_K_M | NPU | 6.9초 | 8.7 | 6.08 W | 0.92 W | 35.7 J | 42.1 J | 949 ms, 1,012 ms |
| Whisper large-v3-turbo Q8_0 | CPU | 45.1초 | 1.3 | 9.31 W | 1.19 W | 366.3 J | 420.0 J | 10,098 ms, 1,088 ms |
| Whisper large-v3-turbo Q8_0 | NPU | 4.4초 | 13.8 | 8.79 W | 0.81 W | 34.8 J | 38.3 J | 433 ms, 864 ms |
| Qwen3-ASR 0.6B Q8_0 | CPU | 13.6초 | 4.4 | 10.41 W | 0.80 W | 129.4 J | 140.5 J | 1,648 ms, 3,367 ms |
| Qwen3-ASR 0.6B Q8_0 | NPU | 9.5초 | 6.3 | 11.45 W | 0.78 W | 101.2 J | 108.7 J | 135 ms, 3,177 ms |
| Qwen3-ASR 1.7B Q8_0 | CPU | 25.5초 | 2.4 | 10.99 W | 0.79 W | 260.0 J | 280.0 J | 2,147 ms, 7,056 ms |
| Qwen3-ASR 1.7B Q8_0 | NPU | 21.4초 | 2.8 | 10.62 W | 0.71 W | 211.5 J | 226.7 J | 172 ms, 7,110 ms |

- 모든 모델에서 NPU가 CPU보다 빠르고 에너지를 적게 씀
- Qwen3-ASR은 encoder만 NPU로 옮기므로 줄어드는 폭이 다른 모델보다 작음. 처리 시간의 대부분이 decoder(언어 모델)에 있음
- Whisper는 짧은 구간도 30초 창 전체를 encoder에 넣으므로 CPU에서는 5.4초 음성에 10.1초가 걸림
- 시작 온도의 영향이 큼. Nano를 CPU로 33.2도에서 시작하면 음성 1분 전사 시간이 3.4초, 36.4도에서 시작하면 4.2초

## 모델

| 모델 | 모델 크기 | 양자화 수준 | 모델 용량 | 메모리 사용량 | FLEURS en WER | FLEURS ko CER | 모델 카드 |
|---|---|---|---|---|---|---|---|
| Cohere Transcribe 2 Nano (기본값) | 456M | Q8_0 | 528 MB | | 4.05% | 4.77% | [CohereLabs/cohere-transcribe-2.0-nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) |
| Cohere Transcribe 2 | 2.15B | Q8_0 | 2.35 GB | | 3.27% | 4.05% | [CohereLabs/cohere-transcribe-2.0](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) |
| Cohere Transcribe 2 | 2.15B | Q4_K_M | 1.40 GB | | | | 위와 같음 |
| Qwen3-ASR 1.7B | 2.04B | Q8_0 | 2.19 GB | 2.96 GB | 3.23% | 4.60% | [Qwen/Qwen3-ASR-1.7B](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) |
| Qwen3-ASR 1.7B | 2.04B | Q4_K_M | 1.32 GB | 2.13 GB | | | 위와 같음 |
| Qwen3-ASR 0.6B | 782M | Q8_0 | 850 MB | 1.62 GB | 4.23% | 5.82% | [Qwen/Qwen3-ASR-0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) |
| Whisper large-v3-turbo | 809M | Q8_0 | 886 MB | 1.21 GB | 4.38% | 5.24% | [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo) |

- 기본값은 S25에서 가장 빠르고 에너지를 가장 적게 쓰며, 다른 모델의 정렬 모델로도 쓰이는 모델
- 파일은 모두 [handy-computer](https://huggingface.co/handy-computer)가 공개한 GGUF 변환본
- 오류율은 transcribe.cpp의 `catalog/`에 실린 Q8_0 측정값
- 메모리 사용량은 Android 15 x86_64 에뮬레이터에서 한국어 26초 샘플을 전사하는 동안 앱 프로세스가 쓴 메모리의 최댓값(peak RSS). 1 GB를 1,000,000,000바이트로 센 값으로, 앱의 모델 목록과 같음. 적힌 값은 transcribe.cpp로 실행해 잰 것이고, `nn/`으로 실행해 잰 값은 없음
- 화자 구분 모델은 [nvidia/Nemotron-3-Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization)의 Q8_0 변환본, 99M, 109 MB
- 모델 목록에 나오는 글자 오류율은 모델 카드에 적힌 값으로, 위 표와 다른 자료로 잰 것
- 단어 타임스탬프를 직접 내는 모델은 Cohere Transcribe 2와 Cohere Transcribe 2 Nano. 다른 모델은 Cohere Transcribe 2 Nano를 정렬 모델로 씀
- Whisper는 입력을 30초 창에 채워 처리하므로 짧은 구간도 처리 시간이 30초 구간과 비슷함. S25의 CPU에서는 음성 2.4초에 RTFx 0.14(transcribe.cpp로 실행한 사용자 측정, 6스레드)

### 언어 모델

말로 시킨 대로 글을 고치고 받아쓴 글을 저절로 다듬는 데 쓸 언어 모델을 모델 목록의 "글 고치기"에서 받고 고릅니다. 고른 모델은 [음성 키보드](#음성-키보드)의 고치기 버튼이 규칙으로 처리하지 못한 지시에 씁니다. 저절로 다듬기에는 Gemma 4 E2B만 씁니다. 키보드 없이 실행할 때는 [자동 시험](#자동-시험)의 `--es rewrite`를 씁니다. 언어 모델에 맡기는 일과 답을 받아들이는 조건은 [받아쓴 글을 저절로 다듬는 일을 규칙과 언어 모델에 함께 맡김](docs/decisions/0013-tidy-dictation-with-language-model.md)에, 네 모델을 견준 결과는 [말로 시킨 글 고치기에 쓸 언어 모델 네 개를 목록에 두고 고르게 함](docs/decisions/0012-choose-language-model-from-list.md)에 있습니다.

| 모델 | 모델 크기 | 양자화 수준 | 받는 용량 | 쓰는 저장 공간 | 답하기 전에 생각하기의 기본값 | 모델 카드 |
|---|---|---|---|---|---|---|
| Gemma 4 E2B (기본값) | 4.63B | Q4_0 | 3.35 GB | 2.63 GB | 꺼짐 | [google/gemma-4-E2B-it](https://huggingface.co/google/gemma-4-E2B-it) |
| LFM3 1.7B | 1.73B | Q4_0 | 1.05 GB | 1.11 GB | 켜짐 | [LiquidAI/LFM3-1.7B](https://huggingface.co/LiquidAI/LFM3-1.7B) |
| Qwen3 1.7B | 1.72B | Q4_K_M | 1.11 GB | 1.35 GB | 켜짐 | [Qwen/Qwen3-1.7B](https://huggingface.co/Qwen/Qwen3-1.7B) |
| Raon-1 nano | 3.13B | Q4_K_M | 2.08 GB | 2.31 GB | 켜짐 | [KRAFTON/Raon-1-nano](https://huggingface.co/KRAFTON/Raon-1-nano) |

- 처음 열 때 받은 파일을 엔진이 바로 여는 파일로 바꾸고 받은 파일은 지움([기록](docs/decisions/0014-replace-downloaded-language-model.md)). 바꾸는 동안에는 두 파일이 함께 있으므로 받는 용량과 쓰는 저장 공간을 더한 만큼 비어 있어야 받을 수 있음
- 모델을 누르면 받기 전에 라이선스의 이름과 조건, 전문의 링크가 나옴
- "답하기 전에 생각하기"는 모델마다 따로 저장함. 켜면 까다로운 지시를 더 잘 따르지만 답이 늦어짐. 저절로 다듬을 때는 늘 끔
- 저절로 다듬기를 켜 두었으면 말하는 도중에 미리 열기 시작함. 고치기 버튼을 누를 때도 미리 엶
- 모델은 쓸 때만 열고, 쓰지 않거나 메모리가 모자라면 닫음([백그라운드 동작](#백그라운드-동작))

## 빌드

필요한 것은 다음과 같습니다.

| 항목 | 내용 |
|---|---|
| Rust | [rustup](https://rustup.rs). 버전과 target은 `rust-toolchain.toml`에 있고 `cargo`를 처음 실행할 때 설치됨 |
| JDK | 17. APK에 서명하는 데 필요. `JAVA_HOME`에 경로 지정 |
| Android SDK | Platform 36, Build-Tools 36.0.0, NDK 28.2.13676358, CMake 3.31.6. `ANDROID_HOME`과 `NDK_HOME`에 경로 지정. 지정하지 않으면 `.toolchain/android-sdk`에서 찾음 |
| PC용 C++ 컴파일러 | xtask와 시험을 빌드하는 데 필요. Windows는 Visual Studio의 MSVC, Linux는 gcc나 clang |
| Windows의 저장소 위치 | 루트의 경로가 38자 이내인 폴더. 더 길면 transcribe.cpp를 빌드하는 폴더의 경로가 C++ 컴파일러의 제한(260자)을 넘어 빌드가 실패할 수 있음 |
| Linux에서 더 필요한 것 | libclang, 앱을 PC에서 실행하거나 시험할 때는 WebKitGTK 4.1 |

```bash
cargo xtask setup         # 소스와 도구를 받아 patch를 적용하고 화면을 빌드
cargo xtask setup --sdk   # 위의 일에 더해 Android SDK도 .toolchain/android-sdk에 설치(Windows). 설치하면 SDK의 license에 동의하는 것
cargo xtask apk           # target/apk/verbatim-<버전>-release.apk
```

| 명령 | 역할 |
|---|---|
| `cargo xtask apk x86_64` | 에뮬레이터에서 시험할 APK 빌드. 배포하는 APK에는 arm64-v8a만 넣음 |
| `cargo xtask model <id>...` | 모델을 `models/`에 받기. id는 아래 "자동 시험"의 `--es model` 값과 같음 |
| `cargo xtask ui` | 화면을 `ui/dist`에 빌드. 앱은 이 폴더의 파일을 넣어 컴파일하므로, `ui/`를 고친 뒤 PC에서 앱을 실행하기 전에 필요함 |
| `cargo xtask preview` | 새 화면(`screen/`)을 PC의 Chrome에서 열기. 사용법은 [tools/preview/README.md](tools/preview/README.md) |
| `cargo run -p verbatim-app` | PC에서 앱 실행. `models/`의 모델을 쓰고 마이크는 없음. `autotest=ko-10s model=nano-q8_0`처럼 자동 시험의 값을 인자로 줄 수 있음 |
| `cargo test --workspace` | 모델 파일이 필요 없는 시험 |
| `cargo test --release -p verbatim-engine -p verbatim-app -- --ignored --test-threads 1` | `models/`의 모델 파일로 전사하는 시험 |
| `bash nn/tests/reference.sh <모델 파일> <이름>` | 아래 두 시험의 기준값을 transcribe.cpp로 `models/nn-ref/`에 만듦. 앱의 샘플 음성 세 개를 모드와 구간을 바꿔 가며 씀. 중간 결과의 기준값은 `nn/tests/partials.sh`로 만듦 |
| `cargo test --release -p verbatim-nn --test reference -- --ignored --test-threads 1` | `nn/`으로 계산한 Cohere Transcribe 2의 중간값과 글을 기준값과 비교하는 시험. 기준값이 없으면 실패함 |
| `cargo test --release -p verbatim-nn --test qwen -- --ignored --test-threads 1` | Qwen3-ASR로 같은 비교를 하는 시험 |
| `cargo test --release -p verbatim-nn --test bundle -- --ignored --test-threads 1` | 언어 모델 네 개를 받은 GGUF로 열 때와 바꾼 파일로 열 때의 답이 같은지 확인하는 시험. 모델 파일이 `models/`에 있어야 함 |
| `cargo test --release -p verbatim-nn --test chat -- --ignored --test-threads 1` | 언어 모델의 대화 형식이 공식 형식과 같은 토큰이 되는지, 초안이나 도중에 멈춘 것이 답을 바꾸지 않는지, 고르는 토큰이 transformers와 같은지 확인하는 시험. 저장해 둔 지시문의 상태로 시작해도 답이 같은지도 봄. `models/`에 언어 모델 네 개의 GGUF가, `models/nn-ref/`에 기준값이 있어야 함 |
| `cargo test --release -p verbatim-nn --test lfm3 -- --ignored --test-threads 1` | LFM3에 토큰을 넣는 순서나 앞의 질문이 결과를 바꾸지 않는지 확인하는 시험. 모델 파일이 `models/lfm3/`에 있어야 함 |
| `cargo test --release -p verbatim-nn --test gemma4 -- --ignored --test-threads 1` | Gemma 4 E2B로 같은 것을 확인하고, 대화를 토큰으로 바꾼 결과를 원본과 비교하는 시험. 모델 파일이 `models/gemma-4-E2B-gguf/`에 있어야 함 |
| `cargo test --release -p verbatim-nn --test raon1 -- --ignored --test-threads 1` | Raon-1 nano의 답과, 대화를 토큰으로 바꾼 결과를 제작사의 구현과 비교하는 시험. 모델 파일이 `models/raon-1-nano-gguf/`에, 기준값이 `models/npu-raon1-ref/`에 있어야 함 |
| `bash nn/tests/whisper.sh whisper-large-v3-turbo-Q8_0.gguf`, `cargo test --release -p verbatim-nn --test whisper -- --ignored --test-threads 1` | Whisper의 기준값을 `models/nn-ref/whisper/`에 만들고 비교하는 시험 |
| `cargo test --release -p verbatim-nn --test diar -- --ignored` | 화자 구분을 `models/nn-ref/diar/`의 기준값과 비교하는 시험. 기준값은 다시 만들 수 없음 |

`cargo xtask apk`은 다음 순서로 빌드합니다.

```mermaid
flowchart LR
    ui["ui<br/>Rust -> WASM"] --> app["engine, app<br/>Rust -> libverbatim.so"]
    cpp["transcribe.cpp<br/>C++ -> 정적 라이브러리"] --> app
    app --> zip["묶기"]
    class["xtask/src/class.rs<br/>-> classes.dex"] --> zip
    res["app/android<br/>aapt2 -> 리소스"] --> zip
    qnn["QNN 라이브러리<br/>Maven"] --> zip
    zip --> sign["서명<br/>target/apk"]
```

저장소와 APK에는 Java와 Kotlin 코드가 없습니다. activity와 서비스처럼 Android나 Tauri가 이름으로 찾아 쓰는 클래스는 `xtask/src/class.rs`의 표에 있고, xtask가 이 표로 DEX를 직접 만듭니다. 메서드의 내용은 Rust 함수(`app/src/platform/android/`)입니다. 이유와 범위는 [Tauri의 Kotlin 클래스를 직접 쓴 DEX로 대체하고 Gradle 제거](docs/decisions/0007-replace-tauri-kotlin-and-gradle.md)에 있습니다.

transcribe.cpp는 `engine/build/transcribe.rs`가 CMake로 빌드합니다.

NPU 실행 코드는 Qualcomm의 QNN C API header에서 Rust 정의를 만들어 컴파일합니다. header는 Qualcomm의 license를 따르는 파일이라 저장소에 두지 않고, `setup`이 Qualcomm AI Runtime SDK의 압축 파일에서 header 부분(2.5 MB)만 받아 `.toolchain/qnn/include`에 둡니다. 실행 중에 쓰는 QNN 라이브러리는 `cargo xtask apk`이 Maven에서 받습니다.

버전은 저장소 루트의 `version.txt`에서 읽습니다.

release APK의 서명 키는 `.signing/signing.properties`로 지정합니다. 이 파일이 없으면 시험용 키로 서명합니다. `.signing/`은 저장소에 올리지 않습니다.

```properties
storeFile=verbatim.keystore
storePassword=...
keyAlias=...
keyPassword=...
```

## 릴리스

릴리스는 [release-please](https://github.com/googleapis/release-please)로 만듭니다. main에 들어가는 commit은 [Conventional Commits](https://www.conventionalcommits.org/) 형식으로 씁니다.

```mermaid
flowchart LR
    pr["PR merge<br/>feat:, fix: commit"] --> rp["release-please<br/>릴리스 PR 생성과 갱신"]
    rp --> merge["릴리스 PR merge<br/>version.txt, CHANGELOG.md 반영"]
    merge --> tag["tag와 GitHub Release 생성"]
    tag --> build["APK 빌드와 서명"]
    build --> asset["Release에 APK 첨부"]
```

| 파일 | 역할 |
|---|---|
| `.github/workflows/release-please.yml` | main에 push될 때 실행. 릴리스 PR 관리, 릴리스가 만들어지면 APK를 빌드해 첨부 |
| `.github/workflows/build.yml` | 형식과 lint 검사(PC, 화면의 WASM, Android arm64), 시험, release APK 빌드. 위 workflow와 `ci.yml`(PR 검사)이 호출 |
| `release-please-config.json`, `.release-please-manifest.json` | release-please 설정과 현재 버전 |
| `version.txt` | 앱 버전. release-please가 고침 |

릴리스 빌드는 저장소 secret `SIGNING_KEYSTORE_BASE64`(keystore 파일을 base64로 인코딩한 값)와 `SIGNING_PROPERTIES`(`signing.properties` 내용)로 서명합니다.

## 사용 방법

| 화면 | 내용 |
|---|---|
| 홈 | 지난 7일의 사용량, 쓰고 있는 모델과 측정값(여는 데 걸린 시간, RTFx, 메모리), 최근 기록 |
| 기록 | 날짜별 목록과 찾기. 누르면 글이 열림 |
| 사전 | 이름이나 전문 용어를 넣고 고침 |
| 설정 | 모델, 언어, 글 다듬기, 화자 구분, 음성 키보드, 한글 자판, 숫자 줄, 자동 대문자, 띄어쓰기 두 번으로 마침표, 제스처 및 피드백, 말이 끝나면 저절로 다듬기, 확실하지 않아도 고치고 알리기, 끝 마침표 빼기, 스크린샷을 클립보드에 저장, 배운 낱말 지우기, 기록을 두는 기간, 모두 지우기, 고급 |

| 조작 | 동작 |
|---|---|
| 마이크 버튼 짧게 누르기 | 받아쓰기 시작. 버튼이 녹음 막대로 늘어나고, 체크를 누르면 끝냄 |
| 마이크 버튼 길게 누르기 | 누르는 동안만 받아쓰기 |
| 녹음 막대의 버리기 | 방금 말한 글 버리기 |
| 이어서 말하기 | 방금 받아쓴 글에 이어서 받아쓰기 |
| 글 누르기 | 그 구간의 음성 길이, 전사 시간, RTFx, 단어별 시각 보기. 다듬은 구간이면 말한 그대로의 글도 나오고, "말한 그대로 쓰기"로 되돌림 |
| 글 위의 측정값 누르기 | 글 전체를 말한 그대로 보기, 다시 누르면 다듬은 글 보기. 고친 곳이 있을 때만 나오고 저장한 글은 바뀌지 않음 |
| 글 길게 누르기 | 글을 선택해 복사 |
| 화자의 이름 누르기 | 이름 바꾸기 |
| 왼쪽 위의 접기 | 받아쓰기를 이어 가면서 다른 화면 보기 |

말하는 중인 구간은 회색으로 나오고 확정되면 진해집니다. 글이 바뀌면 바뀐 낱말만 움직입니다. 새 글이 오면 화면이 맨 아래로 따라가고, 위로 올려 지난 글을 읽는 동안에는 위치를 유지합니다.

| 설정 | 의미 |
|---|---|
| 글 다듬기 | 위 "글 다듬기와 사전" |
| 말이 끝나면 저절로 다듬기 | 음성 키보드로 받아쓴 글을 언어 모델이 한 번 더 다듬을지 여부. 기본값은 켜짐. "글 다듬기"를 끄면 함께 꺼짐 |
| 확실하지 않아도 고치고 알리기 | 저절로 다듬은 답이 앞의 말을 거둔 것인지 확신할 수 없을 때도 넣고 뺀 말을 알릴지 여부. 끄면 확실한 답만 넣음. 기본값은 켜짐. 저절로 다듬지 않으면 흐려짐. 고치기 버튼으로 시킨 것에는 관계없음 |
| 화자 구분 | 위 "화자 구분". 끄면 모델을 닫음 |
| 한글 자판 | 음성 키보드에서 한글을 적는 자판. 쿼티와 천지인 가운데 고르고, 기본값은 쿼티. 영문은 늘 QWERTY |
| 숫자 줄 | 음성 키보드의 글자 판과 기호 판 맨 위에 숫자를 둠. 기본값은 켜짐 |
| 자동 대문자 | 영문 자판에서, 앱이 문장의 첫 글자를 대문자로 바라는 입력란이면 대문자로 적음. 기본값은 꺼짐. 말한 글에는 관계없음 |
| 띄어쓰기 두 번으로 마침표 | 낱말 뒤에서 띄어쓰기를 0.6초 안에 두 번 누르면 마침표와 띄어쓰기로 바꿈. 기본값은 꺼짐. 말한 글에는 관계없음 |
| 언어 변경 방법 | "한/영 키와 띄어쓰기 밀기", "한/영 키", "띄어쓰기 밀기" 가운데 고름. 기본값은 둘 다. "띄어쓰기 밀기"이면 한/영 키를 없애고 그만큼 띄어쓰기 키를 넓힘. 천지인에서는 왼쪽의 기호 키를 넓힘 |
| 키 위에서 밀기 | 커서를 옮길지 여부. 기본값은 켜짐 |
| 길게 누르기 반응 시간 | 0.1초부터 0.5초까지 0.05초 단위. 기본값은 0.15초. 띄어쓰기와 한/영 키는 0.3초보다 짧아지지 않음. 목록이 열리고 0.3초 안에 다른 키를 누르면 빠르게 이어 친 것으로 보고 키의 글자를 적음 |
| 지우기 속도 | 지우기를 누르고 있을 때의 빠르기. 느리게, 보통, 빠르게. 기본값은 빠르게 |
| 띄어쓰기 키를 길게 누르기 | 커서를 옮길지 여부. 기본값은 켜짐 |
| 진동 | 끄기와 세기 다섯 단계. 고르는 동안 그 세기로 울림. 기본값은 4단계 |
| 끝 마침표 빼기 | 위 "음성 키보드"의 말을 마치기. 기본값은 켜짐이고, 끄면 마침표를 남김 |
| 배운 낱말 지우기 | 위 "기록". 배운 낱말이 있을 때만 나옴 |
| 이 기기에 두는 기간 | 위 "기록" |
| 말하는 동안 보여 주기 | 말하는 중인 구간의 중간 결과를 보여 줌. 끄면 구간이 닫힌 뒤의 최종 결과만 표시하고 전력을 덜 씀 |
| 단어 타임스탬프 | 위 "단어 타임스탬프". 끄면 확정된 구간에서도 구하지 않고 정렬 모델도 열지 않음 |
| 음성 판정 임계값 | VAD가 32 ms마다 계산하는 음성 확률(0~1, 단위 없음)의 기준값. 낮추면 작은 소리도 음성으로 잡지만 잡음을 음성으로 잡는 일도 늘어남 |
| 구간을 닫는 침묵 길이 | 이 길이만큼 침묵이 이어지면 구간을 닫고 최종 결과를 냄 |
| CPU 스레드 수 | 전사 연산을 나눠 맡는 CPU 코어 수. 기본값은 코어 수에서 2를 뺀 값. NPU로 실행하는 Cohere Transcribe 2 계열과 Whisper는 [더 늘려도 빨라지지 않아](docs/benchmarks/2026-12-23-s25-npu-cpu-threads.md) 4개까지만 씀 |

## 자동 시험

기기를 USB로 연결한 상태에서 내장 샘플 음성을 받아쓰기 과정 전체에 통과시키고 결과를 logcat으로 확인합니다.

```powershell
$adb = ".toolchain\android-sdk\platform-tools\adb.exe"
& $adb shell am start -n dev.verbatim.demo/.Autotest --es autotest ko-26s
& $adb logcat -s Verbatim:*
```

`.Autotest`는 `android.permission.DUMP` 권한이 있어야 열리므로 adb로는 실행할 수 있고 다른 앱은 실행할 수 없습니다.

| extra | 값 |
|---|---|
| `--es autotest` | `ko-10s`, `ko-26s`, `en-26s`(PC에서만). `file:<이름>`이면 기기의 `Android/data/dev.verbatim.demo/files/autotest/`에 넣어 둔 16 kHz 16-bit WAV 파일 |
| `--es model` | `2b-q8_0`, `2b-q4_k_m`, `nano-q8_0`, `qwen3-asr-1.7b-q8_0`, `qwen3-asr-1.7b-q4_k_m`, `qwen3-asr-0.6b-q8_0`, `whisper-large-v3-turbo-q8_0` |
| `--es language` | 언어 코드 또는 `auto` |
| `--ei threads` | CPU 스레드 수. NPU로 실행하면 "CPU 스레드 수" 설정과 같은 한도를 적용함 |
| `--ez clean`, `--ez partials` | 글 다듬기, 중간 결과 표시 |
| `--ef vadThreshold` | 음성 판정 임계값 |
| `--ez realtime` | `false`면 음성을 실제 속도로 기다리지 않고 한꺼번에 넣음(속도 측정용) |
| `--es device` | `cpu`면 NPU가 있어도 CPU로 실행. `npu`면 NPU가 없는 기기에서 실패로 끝남. 저장하지 않음 |
| `--ez words` | 단어 타임스탬프 |
| `--ez diarize` | 화자 구분. `--ez keep true`로 이어 실행하면 화자 번호가 유지됨 |
| `--ez keep` | `true`면 방금 받아쓴 기록에 이어 붙임. 결과에는 이번 시험의 구간만 적음 |
| `--ez save` | `true`면 결과를 기록에 저장. 기본값은 저장하지 않음 |
| `--ez keyboard` | `true`면 음성 키보드에 넣음. 음성 키보드가 열릴 때까지 60초 기다리므로, 그 사이에 다른 앱의 입력란을 누름 |
| `--es fix` | 음성 키보드의 고치기 버튼으로 샘플 음성을 넣고, 들은 말 대신 이 값을 지시로 읽음(예: `"목요일을 금요일로 바꿔"`). `--ez keyboard true`와 함께 쓰면 받아쓴 글을 고치고, 혼자 쓰면 60초 안에 선택한 글을 고치고, 10초가 지나도 선택하지 않으면 커서가 있는 줄을 고침. `\|`로 나누면 차례로 이어서 고침 |
| `--es answer` | `--es fix`의 지시를 규칙이 읽지 못하면 언어 모델의 답 대신 3초 뒤에 이 글을 씀. 모델 없이 키보드의 흐름을 볼 때 씀. `\|`로 나누면 지시마다 하나씩 씀 |
| `--es tidy`, `--ei tidyMs` | 받아쓴 글을 저절로 다듬을 때 언어 모델의 답 대신, 받은 글에서 `찾을 글=>바꿀 글`만 바꾼 것을 `tidyMs`(기본값 500 ms) 뒤에 씀. `\|`로 나누면 여러 곳을 바꾸고, 찾을 글이 없으면 고칠 것이 없다는 답이 됨. 모델 없이 키보드의 흐름을 볼 때 씀. `--es tidy` 없이 다음 시험을 실행할 때까지 남음 |
| `--ez partialBudget` | `false`면 느린 중간 결과를 건너뛰는 규칙을 끔. 규칙이 있을 때와 없을 때의 지연을 비교하는 용도 |
| `--ez recheck` | `true`면 이 모델에 저장해 둔 "NPU 결과 검증" 결과를 지우고 다시 검증 |
| `--ez oldEngine` | `true`면 전사 모델도 transcribe.cpp로 실행. 두 엔진의 속도를 비교하는 용도이고 저장하지 않음 |
| `--es rewrite`, `--es text` | 언어 모델에 지시(`rewrite`)와 고칠 글(`text`)을 넘김. 둘을 함께 쓰고, `--es autotest` 없이 씀 |
| `--es writer`, `--ez think` | `--es rewrite`에 쓰는 언어 모델(`gemma-4-e2b-q4_0`, `lfm3-1.7b-q4_0`, `qwen3-1.7b-q4_k_m`, `raon-1-nano-q4_k_m`)과 답하기 전에 생각할지 여부. 앱 설정에 저장됨 |
| `--ez prepare`, `--ei stopAfter` | `--es rewrite`에서 묻기 전에 모델을 열고 지시문을 읽어 둘지 여부와, 물은 뒤 멈출 때까지의 초 수 |
| `--ei bench` | 성능 측정. 내장 한국어 샘플의 5.4초 구간과 21.5초 구간을 이 초 수 이상 번갈아 전사하면서 배터리 전류를 100 ms마다 기록. `--es autotest` 없이 씀 |
| `--ei benchIdle` | 성능 측정에서 전사하기 전에 쉬면서 전류를 기록하는 초 수. 기본값 15 |

`AUTOTEST_RESULT` 줄에 구간 수, 음성 길이, 처리 시간, RTFx, 메모리 사용량, 실행한 중간 결과 수(`partialRuns`), 구간이 닫힌 때부터 최종 결과가 나올 때까지 걸린 시간의 최댓값(`maxFinalLatency`)이 찍히고, `AUTOTEST_WORDS` 줄에 구간별 단어와 시각이, `AUTOTEST_SPEAKERS` 줄에 화자별로 나눈 글이, `AUTOTEST_DEVICE_CHECK` 줄에 NPU 결과 검증의 통과 여부가 찍힙니다. 모델, 언어처럼 설정에 있는 값은 앱 설정에 저장됩니다.

`--es rewrite`는 단계가 바뀔 때마다 `AUTOTEST_REWRITE_STEP` 줄을, 끝나면 `AUTOTEST_REWRITE` 줄에 생각한 시간, 전체 시간, 답을 막은 까닭(`refused`), 막지 않고 알릴 것(`noted`), 고친 글을 찍습니다.

성능 측정은 `BENCH_BEGIN`, `BENCH_RUN`(전사 한 번의 시간과 encoder, decoder 시간), `BENCH_SAMPLES`(전류 기록), `BENCH_END` 줄을 찍고 같은 내용을 `Android/data/dev.verbatim.demo/files/bench/last.txt`에 저장합니다. 충전기를 꽂은 채로 실행하면 결과에 `plugged`가 표시됩니다. 여러 조합을 차례로 재고 표와 그림으로 정리하는 도구는 [tools/bench/](tools/bench/README.md)에 있습니다.

## 검증 결과

### PC에서 실행하는 검사

| 검사 | 명령 | 확인하는 것 |
|---|---|---|
| 형식과 lint | `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- --deny warnings` | 경고 없음 |
| 다른 target의 lint | `cargo clippy --locked --package verbatim-ui --package verbatim-preview --target wasm32-unknown-unknown -- --deny warnings`, `cargo clippy --locked --package verbatim-app --package verbatim-engine --target aarch64-linux-android -- --deny warnings` | 화면과 Android에서만 컴파일되는 코드에 경고 없음 |
| 단위 시험 | `cargo test --locked --workspace` | 구간 분할, 중간 결과의 규칙, 화자별 글 나누기, NPU 결과 검증의 기준, 설정과 검증 결과의 저장, 파일 받기, 측정과 변환 도구 |
| 모델로 하는 시험 | `cargo test --release -p verbatim-engine -p verbatim-app -- --ignored --test-threads 1` | 모델 일곱 개의 전사 결과가 기준 글과 같음. 정렬 모델의 단어 타임스탬프, 화자 구분, 화면 없이 실행한 앱의 받아쓰기 과정 |
| NPU 실행 코드 | `cargo npu simulate`로 `engine/tests/npu.rs` 실행 | 위 "NPU 실행"의 시뮬레이터 표 |

모델 파일이 필요 없는 앞의 세 검사와 APK 빌드는 PR마다 CI가 실행합니다.

### 에뮬레이터에서 확인한 동작

Android 15 x86_64 에뮬레이터(6코어, 호스트 Xeon W-2245)에 release APK를 설치하고 4스레드로 확인한 결과입니다. 전사는 "자동 시험"의 샘플로 실행했습니다.

아래 표는 한국어 26초 샘플(음성 21.5초)의 결과입니다. 에뮬레이터의 CPU는 x86이므로 RTFx는 S25의 속도를 나타내지 않습니다. 적힌 RTFx는 transcribe.cpp로 실행해 잰 것이고, `nn/`으로 실행해 잰 값은 없습니다.

| 모델 | RTFx | 전사 결과 |
|---|---:|---|
| Cohere Transcribe 2 Q8_0 | | 미국 지질조사국 천문지질학팀 및 아리조나주 플래그스태프의 노던 아리조나 대학 소속인 글렌 쿠싱은 이러한 열적 거동은 일정한 온도를 유지하는 지구의 큰 동굴만큼 안정적이지는 않지만 지표면의 깊은 구멍에 일치한다고 말했습니다. |
| Cohere Transcribe 2 Q4_K_M | | 위와 같음 |
| Cohere Transcribe 2 Nano Q8_0 | | 위와 같음 |
| Qwen3-ASR 1.7B Q8_0 | 1.5 | "플래그스태프"를 "플래그스테프"로 적음. 나머지는 첫 행과 같음 |
| Qwen3-ASR 1.7B Q4_K_M | 2.1 | "플래그스태프"를 "플래그스테이프"로 적음. 나머지는 첫 행과 같음 |
| Qwen3-ASR 0.6B Q8_0 | 3.1 | "천문 지질학팀", "플래그스테프", "대학교"로 적음. 나머지는 첫 행과 같음 |
| Whisper large-v3-turbo Q8_0 | 0.9 | "플래그 스태프", "글랜 쿠싱", "지표면에"로 적음. 나머지는 첫 행과 같음 |

FLEURS 정답과 비교하면 첫 행은 정답에 병기된 영문 표기(united states geological survey, glen cushing)를 빼면 띄어쓰기만 다릅니다.

기능별로 확인한 결과입니다.

| 항목 | 방법 | 결과 |
|---|---|---|
| 정렬 모델로 구한 단어 타임스탬프 | Qwen3-ASR과 Whisper의 결과를 Cohere Transcribe 2 Q8_0이 직접 낸 시각과 비교 | 같은 단어끼리 최대 80 ms 차이 |
| 화자 구분 | 두 명이 말하는 샘플(transcribe.cpp 저장소의 `samples/sortformer-2spk-mix.wav`)과 한 명이 말하는 한국어 샘플을 실행 | 두 명이면 화자가 바뀌는 곳마다 이름이 나오고, 이어 말한 구간은 화자별로 나뉨. 한 명이면 화자 표시 없음 |
| 느린 모델의 중간 결과 | Whisper large-v3-turbo, CPU, 한국어 10초 샘플(음성 4.7초)을 `--ez partialBudget false`와 `true`로 실행 | 중간 결과 실행은 1번에서 0번, 구간이 닫힌 때부터 최종 결과까지는 39.2초에서 20.1초 |
| 백그라운드 받아쓰기 | 받아쓰는 도중 홈으로 나가기, 화면 끄기, 최근 앱에서 지우기 | 녹음과 전사가 이어지고, 앱을 다시 열면 그동안의 글 표시 |
| 알림 | 받아쓰는 도중 알림의 "받아쓰기 멈춤" 누르기 | 녹음을 멈추고 남은 구간을 전사한 뒤 알림이 사라짐 |
| 기록 | 받아쓴 뒤 앱을 종료하고 다시 열기, 지우고 되돌리기, 이어서 말하기, 말하는 도중 버리기 | 글과 화자의 이름이 남고, 되돌린 기록이 같은 자리에 돌아옴. 버린 글은 기록에 없음 |
| 음성 키보드 | 연락처 앱의 이름과 전화번호 입력란에서 샘플 음성 재생, 손으로 치기, 판 바꾸기, 이모지와 길게 누르기, 지우기 버튼 | 중간 결과가 최종 결과로 바뀌고, 말하는 동안 친 글이 말한 글의 뒤에 들어감. 전화번호 입력란에서는 숫자판이 열림 |
| 화면 키보드 | 기록 찾기, 사전에 단어 넣기, 화자의 이름 바꾸기 | 입력란이 키보드 위에 보임 |
| 모델 받기 | 받다 만 파일이 있는 모델을 화면을 끈 채 이어 받기 | SHA-256 검증까지 통과 |
| 글 읽기 | `--ez keep true`로 샘플을 이어 재생하면서 손으로 스크롤 | 맨 아래를 보고 있으면 새 글을 따라가고, 위로 올리면 위치 유지 |
| 뒤로 가기 | 패널을 연 상태, 찾는 상태, 받아쓰는 상태에서 누르기 | 패널과 찾기만 닫힘. 받아쓰는 도중에는 홈이 열리고 받아쓰기는 이어짐 |
| 이전 버전에서 올리기 | v0.6.1 위에 덮어 설치 | 받아 둔 모델과 설정 유지. 화자 구분은 저장된 값과 상관없이 켜짐 |

### 검증하지 못한 것

- S25의 화면과 실제 마이크. S25에서는 자동 시험과 성능 측정만 실행했습니다. v0.6.1 뒤의 개발 빌드로는 Cohere Transcribe 2 Nano의 encoder를 NPU에서 실행해, 마이크 대신 넣은 64.5초 음성을 실시간으로 끝까지 받아쓰는 것을 확인했습니다. 단어 타임스탬프와 화자 구분을 켰을 때와 껐을 때, 홈으로 나갔을 때와 화면을 잠갔을 때를 확인했습니다. 화면을 잠근 채 마이크로 받아쓰는 것은 확인하지 않았습니다.
- S25의 발열과 장시간 사용. 성능 측정은 조합마다 45~84초 동안 전사한 값입니다. 더 오래 받아쓸 때 속도와 온도가 어떻게 변하는지는 측정값이 없습니다. 모델 목록의 메모리 사용량은 에뮬레이터에서 CPU로 실행해 잰 값입니다.
- 전사 정확도. 오류율을 직접 재지 않았습니다. "모델"의 오류율은 transcribe.cpp의 측정값입니다.
- 성능 측정의 반복. Qwen3-ASR의 CPU와 NPU를 빼면 조합마다 한 번만 쟀으므로 값의 흩어짐을 알지 못합니다.
- NPU용 encoder를 앱에서 받는 과정. S25에는 NPU용 encoder 다섯 가지를 모두 PC에서 `adb push`로 넣었습니다. Whisper의 NPU용 encoder를 받아 압축을 풀고 검증하는 코드는 PC에서 실행해 확인했습니다. Android에서는 PC와 다른 HTTP 구현으로 받으므로 통신은 기기에서 따로 확인해야 합니다.
- 실제 대화로 하는 화자 구분. 샘플 음성 파일로만 확인했습니다. 마이크로 녹음한 대화와 한국어 화자 여러 명이 섞인 음성에서는 확인하지 못했고, 정답 화자 표시가 있는 자료로 오류율을 재지도 않았습니다.
- 실제 목소리로 하는 마이크 받아쓰기의 정확도.
- 음성 키보드를 화면 낭독기(TalkBack)로 쓰는 것과 폴더블에서 쓰는 것. 화면 낭독기가 읽는 이름과 자리, 넓은 화면의 배치는 시험 코드로만 확인했습니다.

## 제한 사항

- 중간 결과는 구간 시작부터 다시 전사하므로 말이 길어질수록 갱신이 늦어지고, 말하는 동안 CPU를 계속 씁니다. 발열이 문제가 되면 설정의 "고급"에서 "말하는 동안 보여 주기"를 끕니다.
- 쉬지 않고 29초 넘게 말하면 구간이 강제로 나뉩니다. 가장 조용한 자리를 골라 나누지만, 나뉜 자리의 낱말이 갈리거나 다른 말로 바뀌고 문장 부호가 잘못 들어갈 수 있습니다. Whisper는 말로 가득 찬 긴 구간에서 드물게 글을 거의 다 빠뜨립니다. 10초가 넘는 음성의 글이 1초에 한 낱말보다 적으면 둘로 나눠 다시 받아쓰고, 이때는 시간이 세 배쯤 걸립니다. 다시 받아써도 글이 살아나지 않을 수 있습니다.
- 짧은 구간은 정확도가 떨어집니다. 언어 자동 감지는 4초 미만에서 오류가 늘어나므로 언어를 지정해 쓰는 것을 권장합니다. Cohere Transcribe 2는 "자동 감지"에서 휴대폰의 언어 목록에 있는 언어를 모두 알아봅니다. 1.5초보다 짧은 말은 영어가 아닌 첫째 언어로 받아쓰고, 3초보다 짧은 말은 첫째 언어와 영어 가운데서만 고릅니다. 그래서 다른 언어로 말하면 글이 한 번 바뀝니다. 말이 길어 구간이 나뉘었을 때 3초보다 짧게 남은 말은 앞 구간의 언어로 받아씁니다. 한 구간은 한 언어로만 받아쓰므로, 쉬지 않고 두 언어를 이어 말하면 한 언어의 글이 빠집니다. 언어를 바꿀 때 구간이 닫힐 만큼 쉬면 둘 다 나옵니다. 나머지 모델의 후보는 첫째 언어와 영어뿐입니다. 이 모델에서는 글이 후보에 없는 언어의 문자로 나오면 같은 음성을 첫째 언어로 다시 받아쓰고, 스페인어처럼 로마자를 쓰는 언어로 잘못 받아쓴 것은 고치지 못합니다.
- 음성 키보드의 위쪽 줄에는 비밀번호 관리자 같은 다른 앱의 자동 완성(inline suggestions)이 나오지 않습니다. 그런 앱은 입력란의 아래에 목록을 띄웁니다.
- 받아쓰는 도중에 화면을 돌렸을 때 앱이 키보드를 다시 띄우지 않으면 그때까지의 글만 남습니다.
- 받아쓰기는 앱이나 음성 키보드가 화면에 있을 때만 시작할 수 있습니다. 가려진 앱이 마이크를 새로 켜는 것은 Android가 막습니다.
- 일부 주소만 터널로 보내는 VPN을 켜 두면, Wi-Fi가 약해 휴대폰이 이미 모바일 데이터를 쓰는데 Wi-Fi 연결이 아직 남아 있는 동안에는 모델 받기가 모바일 데이터를 쓸 수 있습니다. 앱은 이때의 연결을 Wi-Fi로 압니다.
- NPU 실행은 Snapdragon 8 Elite 기기에서만 됩니다. Cohere Transcribe 2 계열과 Qwen3-ASR의 NPU용 encoder는 앱에서 받을 수 없고 PC에서 변환해 넣어야 합니다.
- NPU 쪽 프로세서가 QNN 라이브러리를 파일로 읽으므로 네이티브 라이브러리를 APK에 압축해 넣고 설치할 때 풉니다. 그래서 설치하면 APK(14 MB)와 별도로 압축이 풀린 라이브러리(arm64 기준 43 MB)가 저장됩니다.
- 화자 구분은 구간마다 모델을 한 번 더 실행하므로 CPU를 더 쓰고, 화자의 이름은 글이 표시된 뒤에 나옵니다. 화자 구분이 다음 구간의 전사와 겹치면 그 전사가 느려집니다.
- 처음 나온 화자의 짧은 발화는 앞 사람의 글에 붙을 수 있고, 한 번 붙은 화자는 나중에 고쳐지지 않습니다. 화자 구분이나 CPU 스레드 수를 바꿔 화자 구분 모델을 다시 열면 모델이 앞의 화자를 잊으므로, 두 명 이상이 말한 기록에 이어 말하면 같은 사람에게도 새 번호가 붙습니다.
- 띄어쓰기가 없는 언어는 단어 타임스탬프의 단어 하나가 길어서, 구간 안에서 화자가 바뀌는 곳이 그만큼 부정확합니다.
- Cohere Transcribe 2 계열이 아닌 모델의 단어 타임스탬프는 정렬 모델을 함께 열어 구하므로 메모리를 더 쓰고, 글이 표시된 뒤에 나옵니다.
- 사전은 글자를 비교해 고치므로, "다르게 적히는 말"에 적은 표기가 다른 뜻으로 쓰인 곳도 고칩니다. 사전의 단어와 비슷하게 틀린 말은 그 표기를 적어 두어야 고칩니다.
- Whisper large-v3-turbo는 CPU에서 구간 하나에 걸리는 시간이 음성 길이와 무관하게 길고, 짧은 구간에서는 중간 결과가 나오지 않습니다.

## 프로젝트 구조

| 경로 | 내용 |
|---|---|
| `core/` | 앱, 화면, 개발 도구가 함께 쓰는 형식과 로직. 구간 분할, 모델 목록, 설정, 중간 결과의 규칙, 글 다듬기와 사전, 말로 시킨 글 고치기(`rewrite/`), 문단과 화자 나누기, 음성 키보드의 화면(`keyboard/`)과 자판의 로직(`keys/`), 자판의 낱말 목록(`keys/lexicon/`, 만드는 도구는 `examples/lexicon/`), NPU 결과 검증의 기준, 파일 받기 |
| `engine/` | 받아쓰기 엔진. 전사 모델은 `nn/`으로 실행(`asr.rs`). 녹음 한 번의 처리(`session.rs`), 전사 대기열(`worker.rs`), 단어 타임스탬프와 화자 구분(`followup.rs`), NPU 실행(`npu/`), transcribe.cpp 호출(`cpp/`), 샘플 음성(`assets/`) |
| `nn/` | Rust와 어셈블리로 쓴 추론 엔진. 커널(`kernels/`), FFT와 mel과 Silero VAD(`audio/`), tokenizer(`text/`), Cohere Transcribe 2(`cohere/`), Qwen3-ASR(`qwen/`), Whisper(`whisper/`), 화자 구분(`diar/`), 언어 모델이 함께 쓰는 대화 방법(`chat.rs`), Gemma 4(`gemma4/`), LFM3(`lfm3/`), Qwen3(`qwen3.rs`), Raon-1 nano(`raon1/`), 글 다듬기 모델(`refine.rs`), transcribe.cpp의 결과와 비교하는 시험(`tests/`) |
| `app/` | Tauri 앱. 제어부(`controller/`), 기록과 사전의 저장(`records.rs`), Android API 호출과 foreground service(`platform/`), 자동 시험과 성능 측정(`autotest/`), manifest와 리소스(`android/`) |
| `ui/` | 화면. Leptos로 작성해 WASM으로 빌드하고 WebView에서 실행. 디자인 토큰은 `style.css`, 화면별 코드는 `src/pages/` |
| `screen/` | WebView 없이 그리는 새 화면. 설정의 "고급"에서 켜면 다음에 앱을 열 때부터 보임. 앱에 그리는 코드는 `app/src/platform/android/screen/`. 페이지는 보이는 것을 적기만 하고(`src/pages/`), 배치한 결과로 그리기, 누르기, 화면 낭독기를 처리(`src/screen.rs`). 그리는 곳과의 약속은 `src/stage.rs`와 `core/src/paint.rs` |
| `xtask/` | 빌드 준비, 모델 받기, 화면과 APK 빌드 |
| `tools/npu/` | Cohere Transcribe 2와 Qwen3-ASR의 encoder를 NPU용 파일로 변환하고 검증하는 도구 |
| `tools/bench/` | 기기에서 모델과 실행 장치 조합의 속도와 전력을 재고 표와 그림으로 정리하는 도구 |
| `tools/preview/` | 새 화면(`screen/`)을 PC의 Chrome에서 열어 누르고 밀어 보는 도구 |
| `patches/transcribe.cpp/` | transcribe.cpp 소스에 적용하는 수정 |
| `AGENTS.md`, `docs/` | 코딩 에이전트의 진입점, 규약 문서와 결정 기록과 측정 기록, README의 그림 |
| `scripts/doc-index.sh`, `.githooks/` | `docs/`의 색인을 만들고 검사하는 스크립트, 커밋 전에 검사를 실행하는 hook |
| `.github/` | PR 검사, 문서 검사, 릴리스 workflow와 이슈, PR 템플릿 |
| `third_party/`, `.toolchain/`, `models/`, `.signing/`, `target/`, `ui/dist/`, `app/gen/` | 내려받은 소스, SDK, 모델, 서명 키, 빌드 결과(git 제외) |

## 라이선스와 출처

| 구성 요소 | 라이선스 | 출처 |
|---|---|---|
| Cohere Transcribe 2 가중치 | Apache-2.0 | CohereLabs/cohere-transcribe-2.0, cohere-transcribe-2.0-nano, GGUF 변환 handy-computer |
| Qwen3-ASR 가중치 | Apache-2.0 | Qwen/Qwen3-ASR-1.7B, Qwen3-ASR-0.6B, GGUF 변환 handy-computer |
| Whisper large-v3-turbo 가중치 | MIT | openai/whisper-large-v3-turbo, GGUF 변환 handy-computer |
| Gemma 4 E2B 가중치 | Apache-2.0 | GGUF google/gemma-4-E2B-it-qat-q4_0-gguf. APK에 넣지 않고 앱에서 받음 |
| Raon-1 nano 가중치 | Apache-2.0 | KRAFTON/Raon-1-nano, GGUF KRAFTON/Raon-1-nano-gguf. APK에 넣지 않고 앱에서 받음 |
| LFM3 1.7B 가중치 | LFM Open License v1.0. 연 매출이 1천만 달러 이상인 회사는 상업적으로 쓸 수 없음 | LiquidAI/LFM3-1.7B, GGUF LiquidAI/LFM3-1.7B-GGUF. APK에 넣지 않고 앱에서 받음 |
| Qwen3 1.7B 가중치 | Apache-2.0 | Qwen/Qwen3-1.7B, GGUF 변환 unsloth. APK에 넣지 않고 앱에서 받음 |
| Tauri 2 | Apache-2.0 또는 MIT | [tauri-apps/tauri](https://github.com/tauri-apps/tauri) |
| Leptos | MIT | [leptos-rs/leptos](https://github.com/leptos-rs/leptos) |
| transcribe.cpp, ggml | MIT | handy-computer/transcribe.cpp v0.6.0 (`fcdf11c`) |
| Silero VAD v6.2 | MIT | snakers4/silero-vad, handy-computer의 GGUF에서 가중치만 옮김(`nn/examples/pack_vad.rs`). GGUF는 v0.6.1 태그의 `app/src/main/assets/silero-vad-v6.2-F32.gguf`(SHA-256 `0d871a800c420fdd5d1b17a3aea4296d1c39608f0ff4a9295eb76457eb1c88e6`) |
| Nemotron 3 Diarization 가중치 | OpenMDW-1.1 | nvidia/Nemotron-3-Diarization, GGUF 변환 handy-computer. APK에 넣지 않고 앱에서 받음 |
| 샘플 음성 | CC BY 4.0 | Google FLEURS test split (모델 저장소의 예제 클립) |
| QNN runtime 라이브러리 (APK에 포함) | Qualcomm AI Runtime의 license (비공개 소프트웨어, 재배포 조건은 AAR의 `LICENSE.pdf`) | Maven `com.qualcomm.qti:qnn-runtime` 2.53.0 |
| QNN header (빌드에 사용, 저장소에 없음) | 위와 같음 | Qualcomm AI Runtime SDK 2.53.0.261127 |
| Whisper large-v3-turbo의 NPU용 encoder | 원본 가중치 MIT, 변환본은 Qualcomm AI Hub Models의 배포 조건 | Qualcomm AI Hub Models `whisper_large_v3_turbo` release v0.70.0 |
| 자판의 한국어 낱말 목록 (APK에 포함) | 공공누리 제1유형(출처 표시) | 국립국어원 ["현대 국어 사용 빈도 조사"](https://korean.go.kr/front/etcData/etcDataView.do?etc_seq=60)(2002)의 낱말과 빈도를 고르고, 직접 적은 낱말을 더함 |
| 자판의 영어 낱말 목록 (APK에 포함) | Apache-2.0. Copyright 2008 The Android Open Source Project | AOSP LatinIME의 [`en_US_wordlist.combined.gz`](https://android.googlesource.com/platform/packages/inputmethods/LatinIME/+/refs/heads/main/dictionaries/)에서 고르고, 직접 적은 낱말을 더함. 자판이 이어 누를 글쇠를 짐작하는 처음 값(`core/src/keys/first.bin`)도 이 빈도로 셈. 전문은 `core/src/keys/lexicon/LICENSE-APACHE`와 APK의 `assets/licenses/Apache-2.0.txt`에 있고, 앱의 "고급" 화면에서 열림 |
| 앱 아이콘과 알림 아이콘 | Apache-2.0 | Material Icons |
