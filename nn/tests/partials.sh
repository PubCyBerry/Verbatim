#!/bin/bash
# 말하는 도중의 중간 결과를 흉내 낸 기준값을 만든다. 음성의 앞부분을 1초씩 늘려 가며 encoder의 출력과 글을 남긴다.
# usage: bash nn/tests/partials.sh <model.gguf in models/> <prefix> <language> <clean|verbatim> <wav> <start_ms> <end_ms>
set -eu
for ((end = $6 + 1000; end < $7 + 1000; end += 1000)); do
  at=$((end < $7 ? end : $7))
  dir=$(printf 'models/nn-ref/partials/%s/%05d' "$2" "$at")
  mkdir -p "$dir"
  TRANSCRIBE_DUMP_DIR=$dir TRANSCRIBE_COHERE_V2_DUMP_LEVEL=light \
    target/release/examples/nn_ref "models/$1" "$5" "$3" "$4" 4 "$6" "$at" 2>&1 | grep ' ms: '
  find "$dir" -type f ! -name 'dec.enc_out.f32' ! -name result.txt -delete
  echo "$1 $3 $4" > "$dir/case.txt"
done
