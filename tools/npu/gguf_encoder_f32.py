#!/usr/bin/env python3
"""GGUF의 encoder tensor 가운데 Q8_0인 것을 F32로 풀어 쓴 사본을 만든다.

transcribe.cpp의 CPU 경로는 Q8_0 가중치와 곱할 때 입력값도 8 bit로 양자화한다. 그래서 Q8_0 GGUF로 낸 dump는
같은 가중치를 fp32로 계산하는 ONNX 그래프의 출력과 정확히 같지 않다. 이 사본으로 dump를 내면 그래프가
encoder와 같은 계산을 하는지 볼 수 있다. 값은 Q8_0에 담긴 값 그대로라서 가중치는 변환에 쓴 것과 같다.

    python gguf_encoder_f32.py Qwen3-ASR-0.6B-Q8_0.gguf Qwen3-ASR-0.6B-encF32.gguf
"""

import struct
import sys

import numpy as np

from gguf_reader import F32, Q8_0, GGUF


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    g = GGUF(sys.argv[1])
    raw, data_start = g._map, g._data
    align = g.kv.get("general.alignment", 32)
    # tensor가 차지하는 범위는 다음 tensor의 시작 위치로 구한다.
    order = sorted(g.tensors, key=lambda name: g.tensors[name][2])
    ends = {name: g.tensors[following][2] for name, following in zip(order, order[1:])}
    ends[order[-1]] = len(raw) - data_start

    infos, blobs, offset, converted = [], [], 0, 0
    for name, (dims, kind, start) in g.tensors.items():
        if kind == Q8_0 and name.startswith("enc."):
            data = np.ascontiguousarray(g.tensor(name), np.float32).tobytes()
            kind = F32
            converted += 1
        else:
            data = bytes(raw[data_start + start : data_start + ends[name]])
        pad = (-offset) % align
        offset += pad
        blobs.append((pad, data))
        encoded = name.encode()
        infos.append(struct.pack("<Q", len(encoded)) + encoded + struct.pack(f"<I{len(dims)}Q", len(dims), *dims)
                     + struct.pack("<IQ", kind, offset))
        offset += len(data)

    with open(sys.argv[2], "wb") as f:
        f.write(raw[: g._info])  # header와 설정값
        for info in infos:
            f.write(info)
        f.write(b"\0" * ((-f.tell()) % align))
        for pad, data in blobs:
            f.write(b"\0" * pad)
            f.write(data)
    print(f"tensor {len(g.tensors)}개 가운데 {converted}개를 F32로 바꿈")


if __name__ == "__main__":
    main()
