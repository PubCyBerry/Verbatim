#!/usr/bin/env bash
# Cohere Transcribe 2나 Qwen3-ASR GGUF의 encoder를 Snapdragon NPU가 실행하는 QNN context binary로 변환한다.
# tools/npu/convert.ps1이 Docker 컨테이너 안에서 실행한다.
#
#   convert_encoder.sh <GGUF> <출력 디렉터리> [초] [구간 수] [soc_model] [dsp_arch]
#
# 결과: <출력 디렉터리>/encoder_0.bin .. 와 encoder.json. 중간 파일은 <출력 디렉터리>/work에 남는다.
set -euo pipefail

gguf=$1
out=$2
seconds=${3:-30}
parts=${4:-1}
# Galaxy S25의 Snapdragon 8 Elite(SM8750). 다른 SoC의 값은 QAIRT 문서의 "Supported Snapdragon Devices"에 있다.
soc_model=${5:-69}
dsp_arch=${6:-v79}

tools=$(cd "$(dirname "$0")" && pwd)
lib=$QAIRT_SDK_ROOT/lib/x86_64-linux-clang
work=$out/work
mkdir -p "$work"

arch=$(python3 "$tools/gguf_reader.py" "$gguf" general.architecture)
echo "[1/3] $arch GGUF -> ONNX (${seconds}초, 구간 ${parts}개)"
case $arch in
    cohere_v2)
        python3 "$tools/cohere_encoder_onnx.py" --gguf "$gguf" --seconds "$seconds" --parts "$parts" --out "$work/onnx"
        ;;
    qwen3_asr)
        if [ "$parts" != 1 ]; then
            echo "Qwen3-ASR의 encoder는 구간을 나누지 않음 (-Parts 1)" >&2
            exit 2
        fi
        python3 "$tools/qwen_encoder_onnx.py" --gguf "$gguf" --seconds "$seconds" --out "$work/onnx"
        ;;
    *)
        echo "encoder를 변환할 수 없는 모델: $arch" >&2
        exit 2
        ;;
esac

for onnx in "$work"/onnx/encoder_*.onnx; do
    name=$(basename "$onnx" .onnx)
    echo "[2/3] $name: ONNX -> DLC (fp16)"
    qairt-converter -i "$onnx" --output_path "$work/$name.dlc" --float_bitwidth 16

    echo "[3/3] $name: DLC -> context binary (soc_model $soc_model, $dsp_arch)"
    cat > "$work/$name.htp.json" <<JSON
{
  "graphs": [{"graph_names": ["$name"], "vtcm_mb": 0, "O": 3}],
  "devices": [{"soc_model": $soc_model, "dsp_arch": "$dsp_arch"}]
}
JSON
    cat > "$work/$name.ext.json" <<JSON
{
  "backend_extensions": {
    "shared_library_path": "$lib/libQnnHtpNetRunExtensions.so",
    "config_file_path": "$work/$name.htp.json"
  }
}
JSON
    qnn-context-binary-generator \
        --backend "$lib/libQnnHtp.so" \
        --model "$lib/libQnnModelDlc.so" \
        --dlc_path "$work/$name.dlc" \
        --binary_file "$name" \
        --output_dir "$out" \
        --config_file "$work/$name.ext.json"
done

cp "$work/onnx/encoder.json" "$out/encoder.json"
echo "완료:"
ls -l "$out"/encoder_*.bin "$out/encoder.json"
