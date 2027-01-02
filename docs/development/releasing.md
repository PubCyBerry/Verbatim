---
type: Guide
title: 릴리스
description: release-please로 릴리스하는 순서와 workflow, 검사를 되풀이하지 않는 조건, 서명
---

# 릴리스

새 버전을 만들어 APK를 공개하는 방법을 설명합니다.

릴리스는 [release-please](https://github.com/googleapis/release-please)로 만듭니다. main에 들어가는 commit은 [Conventional Commits](https://www.conventionalcommits.org/) 형식으로 씁니다.

```mermaid
flowchart LR
    pr["PR merge<br/>feat:, fix: commit"] --> rp["release-please<br/>릴리스 PR 생성과 갱신"]
    rp --> merge["릴리스 PR merge<br/>version.txt, CHANGELOG.md 반영"]
    merge --> tag["tag와 GitHub Release 생성"]
    tag --> build["APK 빌드와 서명"]
    build --> asset["Release에 APK 첨부"]
    tag --> win["Windows용 압축 파일 빌드"]
    win --> zip["Release에 압축 파일 첨부"]
```

| 파일 | 역할 |
|---|---|
| `.github/workflows/release-please.yml` | main에 push될 때 실행. 릴리스 PR 관리, 릴리스가 만들어지면 APK를 빌드해 첨부 |
| `.github/workflows/build.yml` | 형식과 lint 검사(PC, 미리 보기의 WASM, Android arm64), 시험, release APK 빌드. 위 workflow와 `ci.yml`(PR 검사), `main.yml`(병합한 뒤의 검사, APK 빌드 제외)이 호출 |
| `.github/workflows/windows.yml` | Windows의 lint와 시험, `cargo xtask windows`로 만든 압축 파일을 풀어 켜 보기. 위 workflow와 `ci.yml`이 호출 |
| `release-please-config.json`, `.release-please-manifest.json` | release-please 설정과 현재 버전 |
| `version.txt` | 앱 버전. release-please가 고침 |

PR을 `main`과 합친 내용이 CI가 이미 통과시킨 것과 같으면 검사를 되풀이하지 않습니다. 병합하거나 닫은 PR의 검사는 취소합니다.

아래의 것은 바꾸지 않습니다. 설치된 앱이 [이것으로 새 버전을 찾고 확인하므로](../decisions/0033-update-from-github-releases.md), 바꾸면 그전에 설치한 앱은 더 업데이트하지 못합니다.

| 바꾸지 않는 것 | 값 |
|---|---|
| 태그 | `v<버전>`. 버전은 숫자 셋 |
| APK의 이름 | `verbatim-<버전>-release.apk` |
| 저장소의 주소 | `github.com/PubCyBerry/Verbatim` |
| 서명 키 | 지금까지 릴리스한 APK와 같은 것. 잃으면 되살릴 수 없음 |
| 앱의 패키지 이름 | `dev.verbatim.demo` |

릴리스할 내용이 CI가 이미 통과시킨 것과 같으면 검사를 되풀이하지 않고 APK만 빌드합니다. `version.txt`, `CHANGELOG.md`, `.release-please-manifest.json`만 다르면 같은 것으로 봅니다(`scripts/content-hash.sh`, `scripts/passed-before.sh`). 다르거나 알아내지 못하면 검사를 모두 실행합니다. 배포하는 APK는 저장해 둔 빌드 결과를 쓰지 않고 처음부터 컴파일합니다.

릴리스 빌드는 저장소 secret `SIGNING_KEYSTORE_BASE64`(keystore 파일을 base64로 인코딩한 값)와 `SIGNING_PROPERTIES`(`signing.properties` 내용)로 서명합니다.

Windows용 압축 파일은 APK와 따로 만들어 붙입니다. 어느 한쪽이 실패해도 다른 쪽은 릴리스에 붙습니다. PR에서는 시간을 줄이려고 마지막 최적화(LTO)를 빼고, 릴리스에서는 `Cargo.toml`의 설정대로 처음부터 컴파일합니다. 압축 파일은 서명하지 않습니다.

## 배포 범위

Android 13 이상의 arm64-v8a 기기에서 실행합니다. 배포 범위를 정한 기록은 [Android 13 이상의 arm64-v8a 기기에만 배포](../decisions/0009-ship-android-13-arm64-only.md)입니다. 모든 버전을 같은 키로 서명하므로 이전 버전 위에 그대로 설치됩니다.

Windows 앱은 Windows 10 21H2 이상의 x64 PC에서 실행합니다. 범위를 정한 기록은 [Windows에서는 말하는 동안의 글을 쓰던 칸에 글쇠로 적음](../decisions/0025-type-into-other-apps-on-windows.md)입니다.
