# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy", "torch"]
# ///
"""CAM++의 가중치를 `nn/src/voice.rs`가 읽는 GGUF로 바꾼다.

    uv run tools/voice/convert.py <campplus_cn_en_common.pt> <출력.gguf> [f32|f16|q8]

배치 정규화는 앞의 합성곱에 합치고, 가중치는 출력마다 [프레임][주파수][channel]의 순서로 놓는다. 한 행이 32의 배수가 아닌 가중치와
bias는 f32로 둔다.
"""

import struct
import sys

import numpy as np
import torch

ALIGNMENT = 32
F32, F16, Q8 = 0, 1, 8


def q8(x):
    """ggml의 Q8_0. 값 32개마다 f16 배율 하나와 정수 32개."""
    x = x.reshape(-1, 32)
    scale = np.abs(x).max(1, keepdims=True) / 127
    digits = np.divide(x, scale, out=np.zeros_like(x), where=scale > 0)
    digits = np.trunc(digits + np.copysign(0.5, digits)).astype(np.int8)
    return np.concatenate([scale.astype("<f2").view(np.uint8), digits.view(np.uint8)], 1).tobytes()


class Weights:
    def __init__(self, path):
        self.stored = {k: v.numpy().astype(np.float64) for k, v in torch.load(path, map_location="cpu", weights_only=True).items()}
        self.used = set()
        self.tensors = []

    def take(self, name):
        self.used.add(name)
        return self.stored[name]

    def norm(self, name, affine=True):
        scale = 1 / np.sqrt(self.take(f"{name}.running_var") + 1e-5)
        mean = self.take(f"{name}.running_mean")
        if not affine:
            return scale, -mean * scale
        scale = scale * self.take(f"{name}.weight")
        return scale, self.take(f"{name}.bias") - mean * scale

    def put(self, name, values):
        self.tensors.append((name, values.astype(np.float32)))

    def put_norm(self, name, source):
        scale, shift = self.norm(source)
        self.put(f"{name}.scale", scale)
        self.put(f"{name}.shift", shift)

    def put_conv(self, name, source, norm=None, affine=True, order=None):
        """`norm`은 바로 뒤의 배치 정규화, `order`는 입력 channel을 놓을 순서."""
        weight = self.take(f"{source}.weight")
        if order is not None:
            weight = weight[:, order]
        weight = weight.transpose(0, *range(weight.ndim - 1, 0, -1)).reshape(len(weight), -1)
        bias = self.take(f"{source}.bias") if f"{source}.bias" in self.stored else None
        if norm:
            scale, shift = self.norm(norm, affine)
            weight = weight * scale[:, None]
            bias = shift if bias is None else bias * scale + shift
        self.put(f"{name}.weight", weight)
        if bias is not None:
            self.put(f"{name}.bias", bias)


def convert(path):
    w = Weights(path)
    w.put_conv("first", "head.conv1", "head.bn1")
    for index in range(4):
        source = f"head.layer{index // 2 + 1}.{index % 2}"
        w.put_conv(f"residual.{index}.first", f"{source}.conv1", f"{source}.bn1")
        w.put_conv(f"residual.{index}.second", f"{source}.conv2", f"{source}.bn2")
        if index % 2 == 0:
            w.put_conv(f"residual.{index}.shortcut", f"{source}.shortcut.0", f"{source}.shortcut.1")
    w.put_conv("last", "head.conv2", "head.bn2")
    # 원래는 channel마다 주파수 10개가 이어져 있고, 여기서는 주파수마다 channel 32개가 이어져 있다.
    order = np.arange(320).reshape(32, 10).T.reshape(-1)
    w.put_conv("mix", "xvector.tdnn.linear", "xvector.tdnn.nonlinear.batchnorm", order=order)
    for block, count in enumerate((12, 24, 16)):
        for index in range(count):
            name = f"block.{block}.{index}"
            source = f"xvector.block{block + 1}.tdnnd{index + 1}"
            w.put_norm(f"{name}.norm", f"{source}.nonlinear1.batchnorm")
            w.put_conv(f"{name}.narrow", f"{source}.linear1", f"{source}.nonlinear2.batchnorm")
            w.put_conv(f"{name}.local", f"{source}.cam_layer.linear_local")
            w.put_conv(f"{name}.context", f"{source}.cam_layer.linear1")
            w.put_conv(f"{name}.gate", f"{source}.cam_layer.linear2")
        source = f"xvector.transit{block + 1}"
        w.put_norm(f"block.{block}.norm", f"{source}.nonlinear.batchnorm")
        w.put_conv(f"block.{block}.out", f"{source}.linear")
    w.put_norm("norm", "xvector.out_nonlinear.batchnorm")
    w.put_conv("out", "xvector.dense.linear", "xvector.dense.nonlinear.batchnorm", affine=False)
    left = {name for name in w.stored if not name.endswith("num_batches_tracked")} - w.used
    assert not left, f"weights that are not used: {sorted(left)}"
    return w.tensors


def write(path, tensors, kind):
    text = lambda value: struct.pack("<Q", len(value.encode())) + value.encode()
    head = b"GGUF" + struct.pack("<IQQ", 3, len(tensors), 1)
    head += text("general.architecture") + struct.pack("<I", 8) + text("campplus")
    data = b""
    for name, values in tensors:
        small = values.ndim == 1 or values.shape[-1] % 32
        stored = F32 if small else {"f32": F32, "f16": F16, "q8": Q8}[kind]
        body = {F32: lambda: values.tobytes(), F16: lambda: values.astype("<f2").tobytes(), Q8: lambda: q8(values)}[stored]()
        shape = values.shape[::-1]
        head += text(name) + struct.pack(f"<I{len(shape)}QIQ", len(shape), *shape, stored, len(data))
        data += body + bytes(-len(body) % ALIGNMENT)
    with open(path, "wb") as file:
        file.write(head + bytes(-len(head) % ALIGNMENT) + data)


if __name__ == "__main__":
    source, target, *kind = sys.argv[1:]
    write(target, convert(source), *(kind or ["f16"]))
