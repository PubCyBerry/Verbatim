#!/usr/bin/env bash
# 검사한 내용의 해시를 출력한다. 릴리스할 때만 바뀌는 버전과 변경 기록은 뺀다.
# 사용법: bash scripts/content-hash.sh [커밋]
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
git ls-tree -r --full-tree "${1:-HEAD}" |
  awk -F '\t' '$2 != "version.txt" && $2 != "CHANGELOG.md" && $2 != ".release-please-manifest.json"' |
  sha256sum | cut -d ' ' -f 1
