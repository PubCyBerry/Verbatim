#!/usr/bin/env python3
"""Qwen3-ASR GGUF의 audio encoder를 길이가 고정된 ONNX 그래프로 내보낸다.

NPU(Qualcomm HTP)는 입력 크기가 정해진 그래프만 실행하므로, 음성을 --seconds 길이까지 받는 그래프를 만든다.
더 짧은 음성은 mel을 0으로 채워 넣고, 채운 부분이 결과에 영향을 주지 않도록 mask 입력으로 가린다.
그래프는 third_party/transcribe.cpp/src/arch/qwen3_asr/encoder.cpp의 encoder와 같은 계산을 한다.

    python qwen_encoder_onnx.py --gguf Qwen3-ASR-1.7B-Q8_0.gguf --seconds 30 --out out/qwen-1.7b-30s

encoder는 mel을 chunk(100 frame, 1초)로 나눠 chunk마다 따로 conv 3단을 거친다. 그래프는 chunk 사이에
0인 열을 끼워 넣어 모든 chunk를 한 장으로 이어 붙이고 conv를 한 번에 계산한다. 끼워 넣은 열이 각 chunk의
padding 역할을 하도록 conv 뒤마다 그 자리를 다시 0으로 만든다.

그래프의 입력과 출력 (W = 100 * seconds, T = 13 * seconds)

    입력  mel      [1, 1, n_mels, W]   정규화된 log-mel, 음성 뒤는 0
          mask     [1, 1, 1, T]        음성에 해당하는 token은 1, 나머지는 0
    출력  enc_out  [1, T, d_out]       언어 모델에 넣는 audio token. 앞에서부터 음성에 해당하는 행만 쓴다
"""

import argparse
import json
import math
import pathlib

import numpy as np
import onnx
from onnx import TensorProto, helper

from cohere_encoder_onnx import MASKED, OPSET, Builder
from gguf_reader import GGUF

LAYER_NORM_EPS = 1e-5
N_CONV = 3
GELU_LIMIT = 5.0


def aftercnn(length):
    """stride 2 conv(kernel 3, padding 1) 3단을 거친 길이. encoder.cpp의 aftercnn_len과 같다."""
    for _ in range(N_CONV):
        length = (length + 1) // 2
    return length


def sinusoid_pe(d_model, length, max_timescale=10000.0):
    """encoder.cpp의 build_sinusoid_pe와 같은 값. [length, d_model]."""
    half = d_model // 2
    inv = np.exp(-(math.log(max_timescale) / (half - 1)) * np.arange(half, dtype=np.float64))
    scaled = np.arange(length, dtype=np.float64)[:, None] * inv[None, :]
    return np.concatenate([np.sin(scaled), np.cos(scaled)], axis=1).astype(np.float32)


def gelu(b, x):
    """erf를 쓰는 GELU.

    입력을 [-GELU_LIMIT, GELU_LIMIT]로 자른 값에 GELU를 적용하고, 잘려 나간 양수 부분을 그대로 더한다.
    x가 5 이상이면 GELU(x)와 x의 차이가 1.5e-6 이하이고, -5 이하이면 GELU(x)가 0에서 1.5e-6 안에 있어서 결과는 같다.
    HTP의 fp16 GELU는 입력이 크면 틀린 값을 낸다. 0.6B는 block 14의 FFN에서 입력이 58까지 커지고, 자르지 않으면
    HTP 시뮬레이터의 출력이 fp32와 cosine 0.9976까지 벌어진다.
    QAIRT 변환기는 가운데 두 줄의 연산 순서를 GELU 하나로 바꾼다.
    """
    limit = b.f32(GELU_LIMIT)
    inner = b.op("Clip", [x, b.f32(-GELU_LIMIT), limit])
    erf = b.op("Erf", [b.op("Div", [inner, b.f32(math.sqrt(2.0))])])
    core = b.op("Mul", [b.op("Mul", [inner, b.op("Add", [erf, b.f32(1.0)])]), b.f32(0.5)])
    return b.op("Add", [core, b.op("Relu", [b.op("Sub", [x, limit])])])


def layer_norm(b, x, weight, bias):
    """채널 축(1)의 LayerNorm.

    평균을 뺀 뒤 그 축의 최댓값으로 나누고 나서 제곱한다. fp16은 65504까지만 표현하므로 값이 256을 넘는 채로
    제곱하면 넘치는데, 나눈 뒤에는 제곱이 1 이하로 유지된다. eps도 같은 비율로 줄이며, 최댓값의 제곱이
    넘치지 않도록 sqrt(eps)를 먼저 나눈 뒤 제곱한다.
    """
    centered = b.op("Sub", [x, b.op("ReduceMean", [x], axes=[1], keepdims=1)])
    peak = b.op("ReduceMax", [b.op("Abs", [centered])], axes=[1], keepdims=1)
    scaled = b.op("Div", [centered, peak])
    var = b.op("ReduceMean", [b.op("Mul", [scaled, scaled])], axes=[1], keepdims=1)
    eps = b.op("Div", [b.f32(math.sqrt(LAYER_NORM_EPS)), peak])
    normed = b.op("Div", [scaled, b.op("Sqrt", [b.op("Add", [var, b.op("Mul", [eps, eps])])])])
    return b.op("Add", [b.op("Mul", [normed, weight]), bias])


class Encoder:
    def __init__(self, gguf):
        self.g = gguf
        kv = gguf.kv
        e = "stt.qwen3_asr.encoder."
        self.n_layers = kv[e + "n_layers"]
        self.d = kv[e + "d_model"]
        self.n_heads = kv[e + "n_heads"]
        self.head_dim = self.d // self.n_heads
        self.n_mels = kv[e + "num_mel_bins"]
        self.channels = kv[e + "downsample_hidden"]
        self.d_out = kv[e + "output_dim"]
        self.mel_per_chunk = kv[e + "n_window"] * 2
        self.hop = kv["stt.frontend.hop_length"]
        self.sample_rate = kv["stt.frontend.sample_rate"]
        if kv[e + "activation"] != "gelu":
            raise ValueError(f"encoder activation이 gelu가 아님: {kv[e + 'activation']}")
        self.frames_per_chunk = aftercnn(self.mel_per_chunk)
        # chunk 하나가 차지하는 열 수. conv 3단을 지나면 정확히 frames_per_chunk가 되고, 마지막 conv의 입력까지
        # chunk 사이에 0인 열이 하나 이상 남는다.
        self.stride = self.frames_per_chunk << N_CONV
        widths = [self.mel_per_chunk]
        for _ in range(N_CONV - 1):
            widths.append((widths[-1] + 1) // 2)
        if any(w >= self.stride >> i for i, w in enumerate(widths)):
            raise ValueError("chunk 사이에 0인 열을 둘 자리가 없음")
        self.valid_widths = widths
        # True면 conv 3단의 입력과 kernel을 F16으로 반올림한다(--f16-conv).
        self.f16_conv = False

    def w(self, name):
        return self.g.tensor(name)

    def n_chunks(self, seconds):
        return seconds * self.sample_rate // self.hop // self.mel_per_chunk

    def gap_mask(self, b, n_chunks, stage):
        """stage번째 conv의 입력에서 chunk의 값이 있는 열은 1, chunk 사이의 열은 0. [1, 1, 1, 열 수]."""
        period = self.stride >> stage
        one = np.zeros(period, np.float32)
        one[: self.valid_widths[stage]] = 1.0
        return b.const(np.tile(one, n_chunks).reshape(1, 1, 1, -1), "gap")

    # ---- conv subsampler (encoder.cpp "subsample_group") ----
    def subsample(self, b, mel, n_chunks):
        """[1, 1, n_mels, 100 * n_chunks] -> [1, d, 1, 13 * n_chunks]"""
        per = self.mel_per_chunk
        x = b.reshape(mel, [1, self.n_mels, n_chunks, per])
        x = b.op("Pad", [x, b.i64([0, 0, 0, 0, 0, 0, 0, self.stride - per])], mode="constant")
        x = b.reshape(x, [1, 1, self.n_mels, n_chunks * self.stride])
        conv = dict(kernel_shape=[3, 3], strides=[2, 2], pads=[1, 1, 1, 1])
        for i in range(N_CONV):
            weight = self.w(f"enc.conv.{i}.weight")
            if self.f16_conv:
                x = b.op("Cast", [b.op("Cast", [x], to=TensorProto.FLOAT16)], to=TensorProto.FLOAT)
                weight = weight.astype(np.float16).astype(np.float32)
            x = gelu(b, b.conv(x, weight, self.w(f"enc.conv.{i}.bias"), **conv))
            if i + 1 < N_CONV:
                x = b.op("Mul", [x, self.gap_mask(b, n_chunks, i + 1)])
        # conv_out: 채널과 주파수를 (채널, 주파수) 순서로 펴서 d로 보내는 Linear. 주파수 축 전체를 덮는 conv와 같다.
        freq = aftercnn(self.n_mels)
        weight = self.w("enc.conv_out.weight").reshape(self.d, self.channels, freq, 1)
        return b.conv(x, weight, kernel_shape=[freq, 1])

    def block(self, b, x, i, n_frames, attn_bias):
        p = f"enc.blocks.{i}."
        d, nh, hd = self.d, self.n_heads, self.head_dim
        vec = lambda name: b.const(self.w(p + name).reshape(1, d, 1, 1), "norm")

        h = layer_norm(b, x, vec("norm_attn.weight"), vec("norm_attn.bias"))
        qkv = np.concatenate([self.w(p + f"attn.{n}.weight") for n in "qkv"])
        # key의 bias는 query마다 모든 점수에 같은 값을 더할 뿐이라 softmax 결과를 바꾸지 않으므로 뺀다.
        qkv_bias = np.concatenate([self.w(p + "attn.q.bias"), np.zeros(d, np.float32), self.w(p + "attn.v.bias")])
        q, k, v = (b.reshape(t, [1, nh, hd, n_frames])
                   for t in b.op("Split", [b.linear(h, qkv, qkv_bias)], outputs=3, axis=1))
        q = b.op("Mul", [q, b.f32(hd ** -0.5)])
        scores = b.op("MatMul", [b.transpose(q, [0, 1, 3, 2]), k])  # [1, heads, T query, T key]
        probs = b.op("Softmax", [b.op("Add", [scores, attn_bias])], axis=3)
        o = b.op("MatMul", [probs, b.transpose(v, [0, 1, 3, 2])])  # [1, heads, T, head_dim]
        o = b.reshape(b.transpose(o, [0, 1, 3, 2]), [1, d, 1, n_frames])
        x = b.op("Add", [x, b.linear(o, self.w(p + "attn.out.weight"), self.w(p + "attn.out.bias"))])

        h = layer_norm(b, x, vec("norm_ffn.weight"), vec("norm_ffn.bias"))
        h = gelu(b, b.linear(h, self.w(p + "ffn.fc1.weight"), self.w(p + "ffn.fc1.bias")))
        return b.op("Add", [x, b.linear(h, self.w(p + "ffn.fc2.weight"), self.w(p + "ffn.fc2.bias"))])

    def build(self, seconds):
        n_chunks = self.n_chunks(seconds)
        n_frames = n_chunks * self.frames_per_chunk
        b = Builder()
        tensor = lambda name, shape: helper.make_tensor_value_info(name, TensorProto.FLOAT, shape)
        inputs = [tensor("mel", [1, 1, self.n_mels, n_chunks * self.mel_per_chunk]), tensor("mask", [1, 1, 1, n_frames])]

        x = self.subsample(b, "mel", n_chunks)
        # 위치 임베딩은 chunk마다 0번 위치부터 다시 시작한다.
        pe = np.tile(sinusoid_pe(self.d, self.frames_per_chunk), (n_chunks, 1))
        x = b.op("Add", [x, b.const(pe.T.reshape(1, self.d, 1, n_frames), "pos")])

        attn_bias = b.op("Mul", [b.op("Sub", ["mask", b.f32(1.0)]), b.f32(-MASKED)])
        for i in range(self.n_layers):
            x = self.block(b, x, i, n_frames, attn_bias)

        vec = lambda name: b.const(self.w(name).reshape(1, self.d, 1, 1), "norm")
        x = layer_norm(b, x, vec("enc.ln_post.weight"), vec("enc.ln_post.bias"))
        x = gelu(b, b.linear(x, self.w("enc.proj1.weight"), self.w("enc.proj1.bias")))
        x = b.linear(x, self.w("enc.proj2.weight"), self.w("enc.proj2.bias"))
        b.rename(b.transpose(b.reshape(x, [1, self.d_out, n_frames]), [0, 2, 1]), "enc_out")

        graph = helper.make_graph(b.nodes, "qwen3_asr_encoder", inputs, [tensor("enc_out", [1, n_frames, self.d_out])],
                                  b.initializers)
        model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", OPSET)], producer_name="verbatim")
        model.ir_version = 8
        return model


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--gguf", required=True, help="Qwen3-ASR GGUF (F32, F16, Q8_0)")
    ap.add_argument("--seconds", type=int, default=30, help="그래프가 받는 가장 긴 음성 길이(초)")
    ap.add_argument("--out", required=True, help="출력 디렉터리")
    ap.add_argument("--f16-conv", action="store_true",
                    help="conv 3단의 입력과 kernel을 F16으로 반올림한다. transcribe.cpp(ggml)의 conv가 F16으로 계산하므로 "
                         "CPU의 dump와 비교할 그래프를 만들 때 쓴다. NPU용으로 변환할 그래프에는 쓰지 않는다")
    args = ap.parse_args()

    enc = Encoder(GGUF(args.gguf))
    enc.f16_conv = args.f16_conv
    out = pathlib.Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    name = "encoder_0"
    # 가중치는 2 GB(protobuf 한도)를 넘을 수 있으므로 별도 파일에 둔다.
    # onnx는 이미 있는 가중치 파일의 끝에 이어 쓰므로, 같은 폴더에 다시 내보낼 때는 먼저 지운다.
    (out / f"{name}.data").unlink(missing_ok=True)
    onnx.save(enc.build(args.seconds), str(out / f"{name}.onnx"), save_as_external_data=True,
              all_tensors_to_one_file=True, location=f"{name}.data", size_threshold=1024)
    n_chunks = enc.n_chunks(args.seconds)
    meta = {
        "family": "qwen3_asr",
        "model": enc.g.kv.get("general.name", ""),
        "seconds": args.seconds,
        "n_mels": enc.n_mels,
        "mel_per_chunk": enc.mel_per_chunk,
        "mel_frames": n_chunks * enc.mel_per_chunk,
        "frames_per_chunk": enc.frames_per_chunk,
        "frames": n_chunks * enc.frames_per_chunk,
        "d_out": enc.d_out,
        "graphs": [name],
    }
    (out / "encoder.json").write_text(json.dumps(meta, indent=2) + "\n")
    print(f"{name}: block {enc.n_layers}개, mel {meta['mel_frames']} frame, token {meta['frames']}개")


if __name__ == "__main__":
    main()
