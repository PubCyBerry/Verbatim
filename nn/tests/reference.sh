#!/bin/bash
# transcribe.cpp로 기준값을 만든다. 저장소 루트에서 실행한다.
# usage: bash nn/tests/reference.sh <model.gguf in models/> <prefix> [clip...]
#
# 음성은 앱의 샘플 세 개이고, 클립은 그 음성의 모드와 구간을 바꾼 것이다.
# Qwen3-ASR에는 모드가 없으므로 다음 구간만 만든다: ko10v ko26v ko21v ko5v en26v en7v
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
ko21v ko verbatim $samples/ko_26s.wav 1800 23300
ko5v ko verbatim $samples/ko_26s.wav 1800 7300
en7v en verbatim $samples/en_26s.wav 0 7000
en26v en verbatim $samples/en_26s.wav
en26c en clean $samples/en_26s.wav"
echo "$clips" | while read -r name language style wav range; do
  if [ $# -gt 0 ] && [[ " $* " != *" $name "* ]]; then continue; fi
  dir=models/nn-ref/$prefix-$name
  mkdir -p "$dir"
  # shellcheck disable=SC2086
  TRANSCRIBE_DUMP_DIR=$dir TRANSCRIBE_COHERE_V2_DUMP_LEVEL=full \
    cargo run -q --release -p verbatim-engine --example nn_ref -- "models/$model" "$wav" "$language" "$style" 4 $range </dev/null
  echo "$model $language $style $wav $range" > "$dir/case.txt"
done
