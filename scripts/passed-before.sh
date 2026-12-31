#!/usr/bin/env bash
# 지금 커밋과 내용이 같은 것을 CI가 이미 통과시켰는지 출력한다. 통과시켰으면 same=true, 아니거나 알아내지 못하면 same=false.
# 사용법: GH_TOKEN과 GITHUB_REPOSITORY를 정하고 bash scripts/passed-before.sh
#
# fork의 PR도 같은 이름의 artifact를 올릴 수 있으므로, 이 저장소의 브랜치로 실행한 ci.yml이 모두 통과한 것만 믿는다.
set -euo pipefail
api=repos/$GITHUB_REPOSITORY/actions
name=passed-$(bash "$(dirname "$0")/content-hash.sh")
runs=$(gh api "$api/artifacts?name=$name&per_page=100" \
  --jq '.artifacts[] | select(.expired | not) | select(.workflow_run.head_repository_id == .workflow_run.repository_id) | .workflow_run.id') || runs=
for run in $runs; do
  state=$(gh api "$api/runs/$run" --jq '"\(.path) \(.conclusion)"') || continue
  if [ "$state" = ".github/workflows/ci.yml success" ]; then
    echo "같은 내용을 통과시킨 실행: ${GITHUB_SERVER_URL:-https://github.com}/$GITHUB_REPOSITORY/actions/runs/$run" >> "${GITHUB_STEP_SUMMARY:-/dev/stderr}"
    echo same=true
    exit 0
  fi
done
echo same=false
