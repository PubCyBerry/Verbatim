#!/bin/bash
# transcribe.cpp로 기준값을 만든다. 저장소 루트에서 실행한다.
# usage: bash nn/tests/reference.sh <model.gguf in models/> <prefix> [clip...]
set -eu
model=$1 prefix=$2
shift 2
samples=engine/assets/samples
# name language style wav [start_ms end_ms]
clips="ko10v ko verbatim $samples/ko_10s.wav
ko10c ko clean $samples/ko_10s.wav
ko26v ko verbatim $samples/ko_26s.wav
ko26c ko clean $samples/ko_26s.wav
ko21c ko clean $samples/ko_26s.wav 1800 23300
en26v en verbatim $samples/en_26s.wav
en26c en clean $samples/en_26s.wav
ko138v ko verbatim models/ko_kr-1670__row_000138.wav
ko71c ko clean models/ko_kr-1679__row_000071.wav
en300v en verbatim models/en_us-1852__row_000300.wav"
echo "$clips" | while read -r name language style wav range; do
  if [ $# -gt 0 ] && [[ " $* " != *" $name "* ]]; then continue; fi
  dir=models/nn-ref/$prefix-$name
  mkdir -p "$dir"
  # shellcheck disable=SC2086
  TRANSCRIBE_DUMP_DIR=$dir TRANSCRIBE_COHERE_V2_DUMP_LEVEL=full \
    cargo run -q --release -p verbatim-engine --example nn_ref -- "models/$model" "$wav" "$language" "$style" 4 $range </dev/null
  echo "$model $language $style $wav $range" > "$dir/case.txt"
done
