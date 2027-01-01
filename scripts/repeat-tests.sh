#!/usr/bin/env bash
# 같은 시험을 조건을 바꿔 되풀이하고, 한 번이라도 실패한 시험을 모두 적는다.
# 사용법: bash scripts/repeat-tests.sh <조건> <분>
#
#   one       한 번에 하나씩
#   many      CPU보다 네 배 많은 수를 함께, 순서를 섞음
#   busy      다른 프로세스가 CPU를 모두 쓰는 동안, 순서를 섞음
#   shuffle   순서를 섞음
#   disk      다른 프로세스가 디스크에 계속 쓰는 동안
#   memory    임시 폴더를 메모리에 둠
set -euo pipefail
condition=$1 minutes=$2
cd "$(git rev-parse --show-toplevel)"
out=target/repeat
rm -rf "$out" && mkdir -p "$out"

# 최적화한 시험을 한 번만 컴파일하고 실행 파일을 바로 부른다.
cargo test --locked --workspace --no-run --message-format=json 2> "$out/build.log" |
  jq -r 'select(.profile.test? and .executable) | [(.manifest_path | sub("/Cargo.toml$"; "")), .target.name, .executable] | @tsv' > "$out/binaries"
[ -s "$out/binaries" ] || { tail -30 "$out/build.log"; exit 1; }

cpus=$(nproc) options=(--test-threads "$cpus") shuffled='' helpers=()
trap 'kill "${helpers[@]}" 2> /dev/null || true' EXIT
case $condition in
  one) options=(--test-threads 1) ;;
  many) options=(--test-threads $((cpus * 4))) shuffled=1 ;;
  busy) shuffled=1; for _ in $(seq $((cpus * 2))); do (while :; do :; done) & helpers+=($!); done ;;
  shuffle) shuffled=1 ;;
  disk) (while :; do dd if=/dev/zero of="$out/noise" bs=1M count=512 conv=fsync 2> /dev/null; done) & helpers+=($!) ;;
  # 메모리에 둔 파일은 메모리에서 비울 수 없다.
  memory) export TMPDIR=/dev/shm; options+=(--skip a_file_in_use_is_not_evicted) ;;
  *) sed -n 2,11p "$0"; exit 2 ;;
esac

end=$((SECONDS + minutes * 60)) round=0
while [ $SECONDS -lt $end ]; do
  round=$((round + 1)) order=()
  # 순서를 섞는 옵션은 nightly의 것이다. 이 환경 변수가 있으면 libtest가 받아들인다.
  if [ -n "$shuffled" ]; then order=(-Z unstable-options --shuffle-seed "$round"); fi
  while IFS=$'\t' read -r folder name binary; do
    log=$out/$round-$name.log
    if (cd "$folder" && RUSTC_BOOTSTRAP=1 CARGO_MANIFEST_DIR=$folder "$binary" "${options[@]}" "${order[@]}" > "$OLDPWD/$log" 2>&1 < /dev/null); then
      rm "$log"
    else
      # 시험이 끝나기 전에 프로세스가 끝나면 FAILED가 없다.
      grep -aoE '^test .* \.\.\. FAILED' "$log" | sed -E 's/^test (.*) \.\.\. FAILED/\1/' | sed "s/^/$name /" >> "$out/failed" || echo "$name (프로세스가 끝남)" >> "$out/failed"
      echo "round $round, $name, seed $round"
      sed -n '/^failures:$/,$p' "$log" | head -60
    fi
  done < "$out/binaries"
done

{
  echo "### $condition: ${round}번 되풀이"
  if [ -s "$out/failed" ]; then
    printf '\n| 실패한 수 | 시험 |\n| ---: | --- |\n'
    sort "$out/failed" | uniq -c | sort -rn | awk '{n = $1; $1 = ""; print "| " n " |" $0 " |"}'
  else
    echo '실패한 시험 없음'
  fi
} | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
[ ! -s "$out/failed" ]
