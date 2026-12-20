#!/usr/bin/env python3
"""내보낸 encoder 그래프의 출력을 transcribe.cpp가 CPU에서 계산한 값과 비교한다.

기준값은 transcribe.cpp의 dump 기능으로 만든다.

    TRANSCRIBE_DUMP_DIR=ref TRANSCRIBE_COHERE_V2_DUMP_LEVEL=light transcribe-cli -m model.gguf -l ko audio.wav

    python check_encoder.py --graphs out/nano-30s --ref ref                  ONNX Runtime으로 실행해 비교
    python check_encoder.py --graphs out/nano-30s --ref ref --write-inputs d  그래프 입력을 raw float32 파일로 저장
    python check_encoder.py --graphs out/nano-30s --ref ref --outputs d       다른 곳에서 실행한 출력(raw float32)을 비교
    python check_encoder.py --graphs out/nano-30s --mel mel.raw --save d      mel 파일로 실행해 출력을 raw float32로 저장

--mel 파일은 [n_mels][frame 수] 순서의 float32이고 마지막 frame은 0이다(transcribe.cpp가 encoder에 넣는 mel).
"""

import argparse
import json
import pathlib

import numpy as np

from cohere_encoder_onnx import subsample


def load_dump(ref, name, width):
    return np.fromfile(ref / f"{name}.f32", np.float32).reshape(-1, width)


def make_inputs(meta, mel):
    """mel [n_mels, n_frames](마지막 frame은 0)을 그래프 입력으로 바꾼다. 유효한 frame 수는 n_frames - 1."""
    t0, t1, t2, t3 = meta["lengths"]
    n_valid = mel.shape[1] - 1
    if mel.shape[1] > t0:
        raise ValueError(f"음성이 그래프보다 김 (mel {mel.shape[1]} frame, 그래프 {t0} frame)")
    padded = np.zeros((1, 1, t0, meta["n_mels"]), np.float32)
    padded[0, 0, : mel.shape[1]] = mel.T
    inputs = {"mel": padded}
    valid = n_valid
    for i, length in enumerate((t1, t2, t3)):
        valid = subsample(valid, 3, 2)
        mask = np.zeros((1, 1, length, 1), np.float32)
        mask[0, 0, :valid] = 1.0
        inputs[f"mask{i}"] = mask
    return inputs, valid


def run_onnx(graphs, meta, inputs):
    import onnxruntime as ort

    outputs = {}
    hidden = None
    for name in meta["graphs"]:
        session = ort.InferenceSession(str(graphs / f"{name}.onnx"), providers=["CPUExecutionProvider"])
        feed = {i.name: (hidden if i.name == "hidden_in" else inputs[i.name]) for i in session.get_inputs()}
        names = [o.name for o in session.get_outputs()]
        for out_name, value in zip(names, session.run(names, feed)):
            if out_name == "hidden_out":
                hidden = value
            else:
                outputs[out_name] = value[0]
    return outputs


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--graphs", required=True, help="cohere_encoder_onnx.py의 출력 디렉터리")
    ap.add_argument("--ref", help="transcribe.cpp dump 디렉터리")
    ap.add_argument("--mel", help="mel 파일. 주지 않으면 --ref의 enc.mel.in.f32를 쓴다")
    ap.add_argument("--save", help="그래프 출력을 <이름>.raw로 저장할 디렉터리")
    ap.add_argument("--write-inputs", help="그래프 입력을 <이름>.raw로 저장할 디렉터리")
    ap.add_argument("--outputs", help="비교할 출력 <이름>.raw가 있는 디렉터리")
    args = ap.parse_args()

    if not args.ref and not args.mel:
        ap.error("--ref나 --mel 가운데 하나는 필요함")
    graphs = pathlib.Path(args.graphs)
    ref = pathlib.Path(args.ref) if args.ref else None
    meta = json.loads((graphs / "encoder.json").read_text())
    mel = np.fromfile(args.mel or ref / "enc.mel.in.f32", np.float32).reshape(meta["n_mels"], -1)
    inputs, n_valid = make_inputs(meta, mel)
    print(f"mel {mel.shape[1]} frame, encoder {n_valid} frame (그래프 {meta['lengths'][3]} frame)")

    if args.write_inputs:
        out = pathlib.Path(args.write_inputs)
        out.mkdir(parents=True, exist_ok=True)
        for name, value in inputs.items():
            value.tofile(out / f"{name}.raw")
        return

    if args.outputs:
        t3 = meta["lengths"][3]
        widths = {"enc_dec": meta["d_dec"], "ctc_hidden": meta["d_enc"], "wbh_hidden": meta["d_enc"]}
        outputs = {n: np.fromfile(p, np.float32).reshape(t3, w)
                   for n, w in widths.items() if (p := pathlib.Path(args.outputs) / f"{n}.raw").is_file()}
    else:
        outputs = run_onnx(graphs, meta, inputs)

    if args.save:
        out = pathlib.Path(args.save)
        out.mkdir(parents=True, exist_ok=True)
        for name, value in outputs.items():
            value.astype(np.float32).tofile(out / f"{name}.raw")
    if ref is None:
        return

    references = {
        "enc_dec": ("enc_dec_proj.out", meta["d_dec"]),
        "ctc_hidden": (f"enc.block.{meta['ctc_layer']}.out", meta["d_enc"]),
        "wbh_hidden": (f"enc.block.{meta['wbh_layer']}.out", meta["d_enc"]),
    }
    worst = 0.0
    for name, (dump, width) in references.items():
        if name not in outputs:
            continue
        expected = load_dump(ref, dump, width)[:n_valid]
        actual = outputs[name][:n_valid]
        scale = float(np.abs(expected).max())
        error = float(np.abs(actual - expected).max())
        cosine = float((actual * expected).sum() / np.sqrt((actual**2).sum() * (expected**2).sum()))
        worst = max(worst, error / scale)
        print(f"{name:11s} max|ref| {scale:9.3f}  max|diff| {error:9.5f}  ({error / scale:.2e})  cosine {cosine:.6f}")
    print(f"가장 큰 상대 오차 {worst:.2e}")


if __name__ == "__main__":
    main()
