---
type: Guide
title: Windows 앱
description: Windows용 파일을 받아 처음 켜는 방법, 막는 창이 나올 때 할 일, 말로 글을 적는 방법, 파일이 있는 폴더와 지우는 방법
---

# Windows 앱

PC에서 쓰던 프로그램의 칸에 말로 글을 적는 앱입니다. 받아서 켜고, 쓰고, 지우는 방법을 설명합니다.

Windows 10 21H2 이상의 x64 PC에서 실행합니다. 설치와 관리자 권한은 필요 없습니다. 음성과 글은 PC 밖으로 나가지 않고, 인터넷은 모델 파일을 받을 때만 씁니다.

## 처음 켜기

1. [Releases](https://github.com/PubCyBerry/Verbatim/releases/latest)에서 이름이 `-windows-x64.zip`으로 끝나는 파일을 받습니다.
2. 압축을 모두 풀고, `Verbatim` 폴더를 계속 둘 곳으로 옮깁니다.
3. `Verbatim.exe`를 두 번 누릅니다. 서명하지 않은 앱이라 "Windows의 PC 보호" 창이 나올 수 있습니다. "추가 정보"를 누르고 "실행"을 누릅니다.
4. 작업 표시줄 오른쪽의 시계 옆에 아이콘이 생깁니다. 보이지 않으면 "^"를 누릅니다. 앱의 창은 열리지 않습니다.
5. 아이콘을 누르고 "음성 모델 받기"를 누릅니다.

<img src="../windows-first-run.svg" alt="Windows의 PC 보호 창에서 추가 정보를 누른 뒤 실행을 누르는 그림" width="640">

그림은 창의 모양을 단순하게 그린 것입니다.

파일을 켜지 못하게 막는 것에 따라 할 일이 다릅니다.

| 나오는 것 | 할 일 |
|---|---|
| 브라우저가 파일을 버리거나 묻는 알림 | 받은 파일의 메뉴에서 유지하는 쪽을 고름 |
| "추가 정보"를 눌러도 "실행"이 없음 | 회사나 학교가 막은 PC임. 관리자에게 물어봄 |
| "스마트 앱 컨트롤"이 막음(Windows 11) | [앱 하나만 허용할 수 없음](https://support.microsoft.com/en-us/windows/smart-app-control-frequently-asked-questions-285ea03d-fa88-4d56-882e-6698afdb7003). 기능을 끄면 다른 앱의 보호도 꺼짐 |

## 말로 적기

글을 적을 칸을 누르고, 단축키를 누르고 말합니다. 단축키를 다시 누르면 끝나고, Esc를 누르면 버립니다.

| PC의 자판 | 단축키 |
|---|---|
| 오른쪽 Alt가 한/영 키가 아님 | 오른쪽 Alt |
| 오른쪽 Alt가 한/영 키임 | Ctrl을 누른 채 Windows 키 |

이 PC의 단축키는 아이콘의 메뉴에 나옵니다. 칸에 글을 적는 규칙과 적지 못하는 앱은 [Windows에서는 말하는 동안의 글을 쓰던 칸에 글쇠로 적음](../decisions/0025-type-into-other-apps-on-windows.md)에 있습니다.

## 파일이 있는 곳과 지우기

| 폴더 | 내용 |
|---|---|
| `%LOCALAPPDATA%\Verbatim\models` | 받은 모델 |
| `%LOCALAPPDATA%\Verbatim\files` | 기록, 사전, 설정 |

탐색기의 주소 줄에 `%LOCALAPPDATA%\Verbatim`을 붙여 넣으면 열립니다.

새 버전이 나오면 아이콘의 메뉴에서 "끝내기"를 누르고, 새로 받은 파일로 바꿉니다. 모델과 기록은 다른 폴더에 있어 그대로 남습니다.

앱을 지우려면 "끝내기"를 누르고 `Verbatim.exe`가 있는 폴더를 지웁니다. 모델과 기록은 `%LOCALAPPDATA%\Verbatim` 폴더를 지워야 없어지고, 지운 기록은 되돌릴 수 없습니다.
