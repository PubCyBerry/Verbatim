#!/bin/bash
# transcribe.cpp로 Whisper의 기준값을 만든다. 저장소 루트에서 실행한다. long.wav와 silence.wav는 미리 만들어 둔다.
# usage: bash nn/tests/whisper.sh <model.gguf in models/> [clip...]
set -eu
model=$1
shift
samples=engine/assets/samples root=models/nn-ref/whisper
# name language wav [start_ms end_ms] [--vocabulary terms]
clips="ko10 ko $samples/ko_10s.wav
ko26 ko $samples/ko_26s.wav
ko21 ko $samples/ko_26s.wav 1800 23300
en26 en $samples/en_26s.wav
ko10auto auto $samples/ko_10s.wav
en26auto auto $samples/en_26s.wav
ko26terms ko $samples/ko_26s.wav --vocabulary Verbatim,온디바이스,Galaxy
en26terms en $samples/en_26s.wav --vocabulary Verbatim,Snapdragon
short ko $samples/ko_10s.wav 0 1000
long ko $root/long.wav
silence auto $root/silence.wav"
cargo build -q --release -p verbatim-engine --example nn_ref
echo "$clips" | while read -r name language wav options; do
  if [ $# -gt 0 ] && [[ " $* " != *" $name "* ]]; then continue; fi
  dir=$root/$name
  mkdir -p "$dir"
  # shellcheck disable=SC2086
  TRANSCRIBE_DUMP_DIR=$dir target/release/examples/nn_ref "models/$model" "$wav" "$language" verbatim 4 $options </dev/null
  find "$dir" -name 'enc.block.*' -delete
  echo "$model $language $wav $options" > "$dir/case.txt"
done
