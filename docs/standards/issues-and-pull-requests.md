---
type: Standard
title: 이슈와 PR
description: 이슈와 PR에 담을 내용과 템플릿, 라벨과 마일스톤, 이슈마다 두는 브랜치와 worktree, 쌓은 PR의 병합 순서
tags: [issues, pull-requests, labels, milestones, worktree]
---

# 이슈와 PR

이슈와 PR은 템플릿으로 쓰고, 이 문서는 템플릿이 따르는 규칙과 이슈로 작업을 관리하는 순서를 정한다. GitLab의 merge request(MR)도 이 문서에서는 PR이라고 부른다.
명령줄 도구는 템플릿을 적용하지 않는다. 그래서 에이전트가 명령줄로 이슈나 PR을 만들 때는 템플릿 파일을 읽고 같은 절을 직접 쓴다.

## 작업 순서

[GitHub Flow](https://docs.github.com/en/get-started/using-github/github-flow)를 따른다. 오래 두는 브랜치는 `main` 하나이고, `main`은 언제든 릴리스할 수 있는 상태로 둔다. 모든 변경은 `main`에서 만든 짧은 브랜치에서 하고, 검토를 받고 CI를 통과한 PR로만 `main`에 넣는다. 여러 이슈의 변경을 모으는 통합 브랜치는 두지 않는다. 릴리스는 release-please가 `main`에서 만든다.

1. 이슈를 만들고 [라벨](#라벨)과 [마일스톤](#마일스톤)을 붙인다. 같은 이슈가 이미 있으면 그 이슈를 쓴다.
2. 이슈마다 [브랜치와 worktree](#브랜치와-worktree)를 하나씩 만든다.
3. [PR](#pr)을 올리고 닫는 키워드로 이슈와 연결한다.
4. 변경을 만들지 않은 사람이 PR을 검토하고, CI가 통과하면 병합한다.
5. PR이 병합되면 worktree와 브랜치를 지운다.

작업하다가 찾은 다른 문제는 같은 브랜치에서 고치지 않고 새 이슈로 올린다.

## 템플릿 위치

| 서비스 | 이슈 템플릿 | PR 템플릿 |
| --- | --- | --- |
| GitHub, Gitea, Forgejo | `.github/ISSUE_TEMPLATE/` | `.github/pull_request_template.md` |
| GitLab | `.gitlab/issue_templates/` | `.gitlab/merge_request_templates/Default.md` |

## 이슈

| 템플릿 | 라벨 | 설명 |
| --- | --- | --- |
| 버그 | `bug` | 문서나 기대와 다르게 동작하는 결함 |
| 기능 요청 | `enhancement` | 새 기능이나 동작 변경 제안. 성능과 문서 작업도 이 템플릿을 쓰고 라벨을 바꿈 |
| 트러블슈팅 | `troubleshooting` | 설치, 환경, CI, 도구 문제와 해결 방법 기록. [트러블슈팅](troubleshooting.md)을 따름 |

- 이슈 하나에는 문제 하나만 쓴다. 문제가 섞이면 하나만 해결된 이슈를 닫을 수 없다.
- 제목과 본문은 [문체](writing-style.md#문체)를 따른다.
- 오류와 로그는 스크린샷이 아니라 텍스트로 붙인다. 텍스트여야 검색된다.
- 비밀값과 개인 정보를 지우고 올린다.
- 보안 취약점은 공개 이슈로 올리지 않고 비공개 경로로 알린다.

## 라벨

종류는 하나만, 영역은 고칠 코드가 있는 곳을 모두, 상태는 해당할 때만 붙인다. 트러블슈팅 이슈에는 영역을 붙이지 않아도 된다.

| 구분 | 라벨 | 붙이는 기준 |
| --- | --- | --- |
| 종류 | `bug` | 문서나 기대와 다르게 동작함 |
| 종류 | `enhancement` | 새 기능, 동작 변경, 코드 정리 |
| 종류 | `performance` | 기능은 그대로 두고 속도, 메모리, 전력, 크기를 개선함 |
| 종류 | `documentation` | 문서만 바꿈 |
| 종류 | `troubleshooting` | 설치, 환경, CI, 도구 문제의 기록 |
| 영역 | `area: ...` | 라벨의 설명에 적힌 영역의 코드를 바꿈 |
| 상태 | `needs device` | Galaxy S25에서 확인해야 닫을 수 있음 |
| 상태 | `needs decision` | 사용자가 정해야 진행할 수 있음 |

- 영역의 목록과 설명은 `gh label list --search "area:"`로 본다.
- `needs device`는 기기에서 확인한 결과를, `needs decision`은 정한 내용을 댓글로 남긴 뒤 뗀다.

## 마일스톤

- 마일스톤 하나에는 목표 하나만 둔다. 설명에는 무엇을 확인하면 끝나는지 쓴다.
- 이름에 버전 번호를 쓰지 않는다. 버전 번호는 release-please가 커밋을 보고 정한다.
- 이슈는 그 이슈를 끝내야 이룰 수 있는 목표의 마일스톤에 넣는다. 트러블슈팅 이슈는 넣지 않아도 된다.

## 브랜치와 worktree

브랜치 이름은 [커밋 메시지](writing-style.md#커밋-메시지)의 `type`으로 시작하고, `/` 뒤에 내용을 영어로 짧게 쓴다(`fix/keyboard-spacing`).

worktree는 저장소 루트의 `.wt/` 아래에 짧은 이름으로 둔다.

```bash
git worktree add .wt/<이름> -b <type>/<내용> <base 브랜치>
```

Git이 추적하지 않는 큰 폴더(`.toolchain/`, `models/`)는 worktree마다 다시 받지 않고 저장소 루트의 폴더를 링크해도 된다. Windows에서는 junction을 쓴다.

```powershell
New-Item -ItemType Junction -Path .wt/<이름>/models -Target "$PWD/models"
```

worktree를 지울 때는 링크를 먼저 해제한다. 링크를 따라가는 도구로 폴더를 지우면 원본의 파일이 지워진다. `git worktree remove`는 junction이 든 폴더를 지우지 못하고 남긴다.

```powershell
Get-ChildItem .wt/<이름> -Force | Where-Object LinkType | ForEach-Object { $_.Delete() }
git worktree remove .wt/<이름>
git branch -d <브랜치>
```

- 커밋하지 않은 파일이 있어 `git worktree remove`가 실패하면 `--force`를 쓰지 않고 그 파일부터 확인한다.
- squash로 병합한 브랜치는 `git branch -d`가 거부한다. PR이 병합됐는지 확인한 뒤 `-D`로 지운다.
- 링크를 커밋하지 않는다. 링크에는 PC의 경로가 들어 있다. `.gitignore`에서 링크할 수 있는 폴더의 이름 끝에는 `/`를 붙이지 않는다. `/`로 끝나는 규칙은 symlink를 무시하지 않는다.

## PR

- PR 하나에는 목적 하나만 담는다. 리팩터링과 동작 변경을 나눠야 리뷰어가 동작 변경을 놓치지 않는다.
- 제목은 [커밋 메시지](writing-style.md#커밋-메시지)의 제목 형식으로 쓴다.
- 본문은 PR 템플릿의 절을 모두 채우고 [문체](writing-style.md#문체)를 따른다.
- 이슈는 닫는 키워드(`Closes #123`)로 연결한다. PR이 기본 브랜치에 병합되면 연결된 이슈가 닫힌다.
- 되돌리기 어려운 결정을 담은 PR은 [결정 기록](decisions.md)을 함께 올린다.
- 코드가 바뀌면 그 코드를 설명하는 문서도 같은 PR에서 고친다. 따로 고치면 그사이에 문서가 틀린 정보가 된다.

### 쌓은 PR

아직 병합되지 않은 PR의 변경이 필요하면 그 위에 PR을 쌓는다.

- base는 바로 앞 PR의 브랜치로 정하고, 본문의 첫 줄에 앞 PR의 번호를 쓴다.
- 기본 브랜치에 가까운 PR부터 하나씩 병합한다.
- 앞 PR을 병합하면 다음 PR의 base를 기본 브랜치로 바꾼 뒤(`gh pr edit <번호> --base main`) 앞 PR의 브랜치를 지운다. GitHub는 base가 기본 브랜치가 아닌 PR의 닫는 키워드를 무시하므로, base를 바꾼 뒤 이슈가 연결됐는지 확인한다.
- PR마다 커밋이 하나이고 CI가 모두 통과했으면 한꺼번에 병합해도 된다. 모든 PR의 base를 기본 브랜치로 바꾼 뒤 맨 위의 브랜치를 fast-forward로 올린다(`git push origin <맨 위 브랜치>:main`). CI가 시험한 커밋이 그대로 들어가고, GitHub가 PR을 모두 병합된 것으로 표시한다.
- 앞 PR을 squash로 병합하면 다음 브랜치에 앞 PR의 원래 커밋이 남는다. `git rebase --onto origin/main <앞 브랜치> <다음 브랜치>`로 뺀 뒤 병합한다.

## 함께 고칠 곳

| 파일 | 설명 |
| --- | --- |
| [템플릿 위치](#템플릿-위치)의 파일 | 템플릿의 절이나 라벨이 바뀌면 함께 수정 |
| `.gitignore` | worktree를 두는 곳이나 링크할 수 있는 폴더가 바뀌면 함께 수정 |

라벨을 바꾸면 GitHub에 등록된 라벨도 함께 고친다.

## 검사

자동 검사는 없다. 리뷰에서 확인한다.

## 같이 보기

- [트러블슈팅](troubleshooting.md)
- [결정 기록](decisions.md)
