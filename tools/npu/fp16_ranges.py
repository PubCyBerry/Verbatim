#!/usr/bin/env python3
"""encoder 그래프의 모든 중간값이 fp16으로 표현되는 범위 안에 있는지 확인한다.

NPU는 fp16으로 계산하므로 중간값의 크기가 65504를 넘으면 결과가 무한대가 된다. 실제 음성의 mel로
그래프를 fp32로 실행하고, 값이 가장 큰 tensor를 연산 종류와 함께 출력한다.

    python fp16_ranges.py --graphs out/nano-10s --mel mel.raw

구간을 나눈 그래프는 앞 구간의 hidden_out을 다음 구간에 넣어 차례로 실행한다. 한 구간의 모든 중간값을
메모리에 올리므로 메모리가 모자라면 짧은 그래프(--seconds 10)나 더 잘게 나눈 그래프로 실행한다.
"""

import argparse
import json
import pathlib

import numpy as np
import onnx
import onnxruntime as ort

from check_encoder import make_inputs

FP16_MAX = 65504.0


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--graphs", required=True)
    ap.add_argument("--mel", required=True, help="[n_mels][frame 수] 순서의 float32 mel")
    ap.add_argument("--top", type=int, default=12)
    args = ap.parse_args()

    graphs = pathlib.Path(args.graphs)
    meta = json.loads((graphs / "encoder.json").read_text())
    mel = np.fromfile(args.mel, np.float32).reshape(meta["n_mels"], -1)
    inputs, n_valid = make_inputs(meta, mel)

    rows = []
    hidden = None
    for graph in meta["graphs"]:
        model = onnx.load(str(graphs / f"{graph}.onnx"), load_external_data=False)
        produced_by = {}
        existing = {o.name for o in model.graph.output}
        for node in model.graph.node:
            for name in node.output:
                produced_by[name] = node.op_type
                if name not in existing:
                    model.graph.output.append(onnx.helper.make_empty_tensor_value_info(name))
        # 가중치 파일(<graph>.data)을 찾도록 같은 폴더에 둔다.
        probe = graphs / "ranges_probe.onnx"
        onnx.save(model, str(probe))
        try:
            session = ort.InferenceSession(str(probe), providers=["CPUExecutionProvider"])
            feed = {i.name: (hidden if i.name == "hidden_in" else inputs[i.name]) for i in session.get_inputs()}
            names = [o.name for o in session.get_outputs()]
            values = session.run(names, feed)
            del session
        finally:
            probe.unlink()
        for name, value in zip(names, values):
            if name == "hidden_out":
                hidden = value
            if value.dtype != np.float32:
                continue
            finite = np.isfinite(value)
            peak = float(np.abs(value[finite]).max()) if finite.any() else 0.0
            rows.append((peak, int((~finite).sum()), produced_by.get(name, "?"), f"{graph}/{name}"))
        del values
    rows.sort(reverse=True)
    print(f"encoder {n_valid} frame, tensor {len(rows)}개")
    for peak, bad, kind, name in rows[: args.top]:
        print(f"  {peak:12.2f}  {kind:10s} {name}" + (f"  (유한하지 않은 값 {bad}개)" if bad else ""))
    over = [r for r in rows if r[0] > FP16_MAX or r[1]]
    print(f"fp16 범위를 넘는 tensor: {len(over)}개 (가장 큰 값 {rows[0][0]:.1f}, 한도 {FP16_MAX:.0f})")


if __name__ == "__main__":
    main()
