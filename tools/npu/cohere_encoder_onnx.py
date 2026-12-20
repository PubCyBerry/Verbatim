#!/usr/bin/env python3
"""Cohere Transcribe 2 GGUF의 encoder를 길이가 고정된 ONNX 그래프로 내보낸다.

NPU(Qualcomm HTP)는 입력 크기가 정해진 그래프만 실행하므로, 음성을 --seconds 길이까지 받는 그래프를 만든다.
더 짧은 음성은 mel을 0으로 채워 넣고, 채운 부분이 결과에 영향을 주지 않도록 mask 입력으로 가린다.
그래프는 third_party/transcribe.cpp/src/arch/cohere_v2/encoder.cpp의 encoder와 같은 계산을 한다.

    python cohere_encoder_onnx.py --gguf cohere-transcribe-2.0-nano-Q8_0.gguf --seconds 30 --out out/nano-30s

--parts N을 주면 block을 N개 구간으로 나눠 그래프를 N개 만든다. 2B 모델처럼 가중치가 커서 NPU의
context 하나에 들어가지 않을 때 쓴다.

그래프의 입력과 출력 (T0 = 100 * seconds + 1, T1, T2, T3은 stride 2 conv를 한 번씩 거친 길이)

    첫 구간 입력   mel        [1, 1, T0, n_mels]   정규화된 log-mel, 유효한 frame 뒤는 0
                   mask0      [1, 1, T1, 1]        유효한 frame은 1, 나머지는 0
                   mask1      [1, 1, T2, 1]
    다음 구간 입력 hidden_in  [1, d_enc, 1, T3]    앞 구간의 hidden_out
    모든 구간 입력 mask2      [1, 1, T3, 1]
    마지막이 아닌 구간 출력   hidden_out [1, d_enc, 1, T3]
    마지막 구간 출력          enc_dec    [1, T3, d_dec]   decoder가 읽는 encoder 출력
    해당 block이 있는 구간    ctc_hidden [1, T3, d_enc]   단어 타임스탬프 CTC head의 입력
                              wbh_hidden [1, T3, d_enc]   단어 경계 head의 입력
"""

import argparse
import json
import pathlib

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

from gguf_reader import GGUF

OPSET = 17
# 가려진 frame의 attention 점수에 더하는 값. fp16으로 표현할 수 있고 softmax에서 0이 되기에 충분히 작다.
MASKED = -30000.0


def subsample(length, kernel, stride):
    """stride conv 하나를 거친 길이. encoder.cpp의 subsample_stage와 같다."""
    return (length + 2 * ((kernel - 1) // 2) - kernel) // stride + 1


class Builder:
    def __init__(self):
        self.nodes = []
        self.initializers = []
        self.count = 0

    def const(self, array, hint="c"):
        self.count += 1
        name = f"{hint}_{self.count}"
        self.initializers.append(numpy_helper.from_array(np.ascontiguousarray(array), name))
        return name

    def op(self, kind, inputs, outputs=1, **attrs):
        self.count += 1
        names = [f"{kind.lower()}_{self.count}_{i}" for i in range(outputs)]
        self.nodes.append(helper.make_node(kind, inputs, names, **attrs))
        return names[0] if outputs == 1 else names

    def rename(self, value, name):
        self.nodes.append(helper.make_node("Identity", [value], [name]))
        return name

    def f32(self, value):
        return self.const(np.asarray(value, np.float32))

    def i64(self, values):
        return self.const(np.asarray(values, np.int64))

    def reshape(self, x, shape):
        return self.op("Reshape", [x, self.i64(shape)])

    def transpose(self, x, perm):
        return self.op("Transpose", [x], perm=perm)

    def conv(self, x, weight, bias=None, **attrs):
        inputs = [x, self.const(weight.astype(np.float32), "w")]
        if bias is not None:
            inputs.append(self.const(bias.astype(np.float32), "b"))
        return self.op("Conv", inputs, **attrs)

    def linear(self, x, weight, bias=None):
        """[1, in, 1, T]에 torch Linear 가중치 [out, in]을 1x1 conv로 적용한다."""
        return self.conv(x, weight[:, :, None, None], bias)

    def silu(self, x):
        return self.op("Mul", [x, self.op("Sigmoid", [x])])

    def rms_norm(self, x, weight, axis):
        """x / sqrt(mean(x^2)) * weight.

        제곱하기 전에 그 축의 최댓값으로 나눈다. fp16은 65504까지만 표현하므로 값이 256을 넘는 채로
        제곱하면 넘치는데, 나눈 뒤에는 제곱이 1 이하로 유지된다. 원래 식의 eps(2.4e-10)는 넣지 않는다.
        """
        peak = self.op("ReduceMax", [self.op("Abs", [x])], axes=[axis], keepdims=1)
        scaled = self.op("Div", [x, peak])
        mean = self.op("ReduceMean", [self.op("Mul", [scaled, scaled])], axes=[axis], keepdims=1)
        return self.op("Mul", [self.op("Div", [scaled, self.op("Sqrt", [mean])]), weight])


def rope_tables(theta, head_dim, n_pos):
    """encoder.cpp의 rope_tables와 같은 값. [n_pos, head_dim]."""
    half = head_dim // 2
    exponent = (np.arange(half, dtype=np.float32) * 2 / np.float32(head_dim)).astype(np.float32)
    inv_freq = (np.float32(1.0) / np.power(np.float64(theta), exponent.astype(np.float64)).astype(np.float32)).astype(np.float32)
    freqs = (np.arange(n_pos, dtype=np.float32)[:, None] * inv_freq[None, :]).astype(np.float32)
    cos = np.cos(freqs.astype(np.float64)).astype(np.float32)
    sin = np.sin(freqs.astype(np.float64)).astype(np.float32)
    return np.concatenate([cos, cos], axis=1), np.concatenate([sin, sin], axis=1)


class Encoder:
    def __init__(self, gguf):
        self.g = gguf
        kv = gguf.kv
        e = "stt.cohere_v2.encoder."
        self.n_layers = kv[e + "n_layers"]
        self.d = kv[e + "d_model"]
        self.n_heads = kv[e + "n_heads"]
        self.head_dim = kv[e + "head_dim"]
        self.ffn_scale = kv[e + "ffn_residual_scale"]
        self.rope_theta = kv[e + "rope_theta"]
        self.conv_kernel = kv[e + "conv_kernel"]
        self.bn_eps = kv[e + "conv_bn_eps_f64"]
        self.sub_channels = kv[e + "subsampling_channels"]
        self.sub_kernel = kv[e + "subsampling_kernel"]
        self.sub_stride = kv[e + "subsampling_stride"]
        self.sub_factor = kv[e + "subsampling_factor"]
        self.n_mels = kv[e + "num_mel_bins"]
        self.d_dec = kv["stt.cohere_v2.decoder.d_model"]
        self.ctc_layer = kv["stt.cohere_v2.ts.ctc.layer"]
        self.wbh_layer = kv["stt.cohere_v2.ts.boundary.layer"]
        self.hop = kv["stt.frontend.hop_length"]
        self.sample_rate = kv["stt.frontend.sample_rate"]
        n_stages = int(round(np.log2(self.sub_factor)))
        if self.sub_stride ** n_stages != self.sub_factor or n_stages != 3:
            raise ValueError("subsampling 구성이 예상과 다름 (stride 2 conv 3단이 아님)")

    def w(self, name):
        return self.g.tensor(name)

    def has(self, name):
        return name in self.g.tensors

    def lengths(self, seconds):
        """mel frame 수와 각 subsampling 단계를 거친 길이 [T0, T1, T2, T3]."""
        out = [seconds * self.sample_rate // self.hop + 1]
        for _ in range(3):
            out.append(subsample(out[-1], self.sub_kernel, self.sub_stride))
        return out

    # ---- subsampling (encoder.cpp "Subsampling") ----
    def pre_encode(self, b, mel, mask0, mask1, mask2, n_frames):
        k, s = self.sub_kernel, self.sub_stride
        pad = (k - 1) // 2
        conv = dict(kernel_shape=[k, k], strides=[s, s], pads=[pad, pad, pad, pad])
        p = "enc.pre_encode."
        x = b.conv(mel, self.w(p + "conv.0.weight"), self.w(p + "conv.0.bias"), **conv)
        x = b.silu(b.op("Mul", [x, mask0]))
        for depthwise, pointwise, mask in ((2, 3, mask1), (5, 6, mask2)):
            x = b.conv(x, self.w(f"{p}conv.{depthwise}.weight"), self.w(f"{p}conv.{depthwise}.bias"),
                       group=self.sub_channels, **conv)
            x = b.op("Mul", [x, mask])
            x = b.conv(x, self.w(f"{p}conv.{pointwise}.weight"), self.w(f"{p}conv.{pointwise}.bias"))
            x = b.silu(b.op("Mul", [x, mask]))
        # [1, C, T3, F] -> [1, C * F, 1, T3], 채널이 먼저이고 주파수가 그 안.
        freq = self.n_mels
        for _ in range(3):
            freq = subsample(freq, k, s)
        x = b.transpose(x, [0, 1, 3, 2])
        x = b.reshape(x, [1, self.sub_channels * freq, 1, n_frames])
        return b.linear(x, self.w(p + "out.weight"), self.w(p + "out.bias"))

    def ffn(self, b, h, prefix):
        gate_up = np.concatenate([self.w(prefix + "gate_proj.weight"), self.w(prefix + "up_proj.weight")])
        bias = None
        if self.has(prefix + "gate_proj.bias"):
            bias = np.concatenate([self.w(prefix + "gate_proj.bias"), self.w(prefix + "up_proj.bias")])
        gate, up = b.op("Split", [b.linear(h, gate_up, bias)], outputs=2, axis=1)
        down_bias = self.w(prefix + "down_proj.bias") if self.has(prefix + "down_proj.bias") else None
        return b.linear(b.op("Mul", [b.silu(gate), up]), self.w(prefix + "down_proj.weight"), down_bias)

    def rope(self, b, x, cos, sin):
        first, second = b.op("Split", [x], outputs=2, axis=2)
        rotated = b.op("Concat", [b.op("Neg", [second]), first], axis=2)
        return b.op("Add", [b.op("Mul", [x, cos]), b.op("Mul", [rotated, sin])])

    def block(self, b, x, i, n_frames, cos, sin, attn_bias, frame_mask):
        p = f"enc.blocks.{i}."
        d, nh, hd = self.d, self.n_heads, self.head_dim
        norm = lambda name: b.const(self.w(p + name).reshape(1, d, 1, 1), "norm")
        half = b.f32(self.ffn_scale)

        x = b.op("Add", [x, b.op("Mul", [self.ffn(b, b.rms_norm(x, norm("norm_ff1.weight"), 1), p + "ff1."), half])])

        # attention (encoder.cpp "x += attn(RMSNorm(x))")
        h = b.rms_norm(x, norm("norm_attn.weight"), 1)
        qkv = np.concatenate([self.w(p + f"attn.linear_{n}.weight") for n in "qkv"])
        q, k, v = (b.reshape(t, [1, nh, hd, n_frames]) for t in b.op("Split", [b.linear(h, qkv)], outputs=3, axis=1))
        head_norm = lambda name: b.const(self.w(p + name).reshape(1, 1, hd, 1), "norm")
        q = self.rope(b, b.rms_norm(q, head_norm("attn.q_norm.weight"), 2), cos, sin)
        k = self.rope(b, b.rms_norm(k, head_norm("attn.k_norm.weight"), 2), cos, sin)
        q = b.op("Mul", [q, b.f32(hd ** -0.5)])
        scores = b.op("MatMul", [b.transpose(q, [0, 1, 3, 2]), k])  # [1, heads, T query, T key]
        probs = b.op("Softmax", [b.op("Add", [scores, attn_bias])], axis=3)
        o = b.op("MatMul", [probs, b.transpose(v, [0, 1, 3, 2])])  # [1, heads, T, head_dim]
        o = b.reshape(b.transpose(o, [0, 1, 3, 2]), [1, d, 1, n_frames])
        out_bias = self.w(p + "attn.linear_out.bias") if self.has(p + "attn.linear_out.bias") else None
        x = b.op("Add", [x, b.linear(o, self.w(p + "attn.linear_out.weight"), out_bias)])

        # convolution module (encoder.cpp "x += conv(RMSNorm(x))")
        h = b.rms_norm(x, norm("norm_conv.weight"), 1)
        bias = lambda name: self.w(p + name) if self.has(p + name) else None
        a, gate = b.op("Split", [b.linear(h, self.w(p + "conv.pointwise1.weight"), bias("conv.pointwise1.bias"))],
                       outputs=2, axis=1)
        c = b.op("Mul", [b.op("Mul", [a, b.op("Sigmoid", [gate])]), frame_mask])
        # BatchNorm(eval)은 채널마다 곱하고 더하는 연산이라 depthwise conv에 합친다.
        alpha = self.w(p + "conv.bn.weight").astype(np.float64) / np.sqrt(
            self.w(p + "conv.bn.running_var").astype(np.float64) + self.bn_eps)
        beta = self.w(p + "conv.bn.bias").astype(np.float64) - self.w(p + "conv.bn.running_mean").astype(np.float64) * alpha
        dw = self.w(p + "conv.depthwise.weight").astype(np.float64)  # [d, 1, k]
        dw_bias = bias("conv.depthwise.bias")
        dw_bias = np.zeros(d) if dw_bias is None else dw_bias.astype(np.float64)
        kp = (self.conv_kernel - 1) // 2
        y = b.conv(c, (dw * alpha[:, None, None])[:, :, None, :], dw_bias * alpha + beta,
                   group=d, kernel_shape=[1, self.conv_kernel], pads=[0, kp, 0, kp])
        y = b.linear(b.silu(y), self.w(p + "conv.pointwise2.weight"), bias("conv.pointwise2.bias"))
        x = b.op("Add", [x, y])

        return b.op("Add", [x, b.op("Mul", [self.ffn(b, b.rms_norm(x, norm("norm_ff2.weight"), 1), p + "ff2."), half])])

    def build(self, seconds, first, last):
        """block [first, last)를 담은 그래프 하나를 만든다."""
        t0, t1, t2, t3 = self.lengths(seconds)
        b = Builder()
        inputs, outputs = [], []
        tensor = lambda name, shape: helper.make_tensor_value_info(name, TensorProto.FLOAT, shape)

        if first == 0:
            inputs += [tensor("mel", [1, 1, t0, self.n_mels]), tensor("mask0", [1, 1, t1, 1]), tensor("mask1", [1, 1, t2, 1])]
            x = self.pre_encode(b, "mel", "mask0", "mask1", "mask2", t3)
        else:
            inputs.append(tensor("hidden_in", [1, self.d, 1, t3]))
            x = "hidden_in"
        inputs.append(tensor("mask2", [1, 1, t3, 1]))

        frame_mask = b.transpose("mask2", [0, 1, 3, 2])  # [1, 1, 1, T3]
        attn_bias = b.op("Mul", [b.op("Sub", [frame_mask, b.f32(1.0)]), b.f32(-MASKED)])
        cos, sin = rope_tables(self.rope_theta, self.head_dim, t3)
        cos = b.const(cos.T.reshape(1, 1, self.head_dim, t3), "rope_cos")
        sin = b.const(sin.T.reshape(1, 1, self.head_dim, t3), "rope_sin")

        def rows(value, name, width):
            """[1, width, 1, T3] -> [1, T3, width]"""
            outputs.append(tensor(name, [1, t3, width]))
            b.rename(b.transpose(b.reshape(value, [1, width, t3]), [0, 2, 1]), name)

        for i in range(first, last):
            x = self.block(b, x, i, t3, cos, sin, attn_bias, frame_mask)
            if i == self.ctc_layer:
                rows(x, "ctc_hidden", self.d)
            if i == self.wbh_layer:
                rows(x, "wbh_hidden", self.d)

        if last == self.n_layers:
            final = b.rms_norm(x, b.const(self.w("enc.final_norm.weight").reshape(1, self.d, 1, 1), "norm"), 1)
            rows(b.linear(final, self.w("enc_dec_proj.weight")), "enc_dec", self.d_dec)
        else:
            outputs.append(tensor("hidden_out", [1, self.d, 1, t3]))
            b.rename(x, "hidden_out")

        graph = helper.make_graph(b.nodes, f"cohere_encoder_{first}_{last}", inputs, outputs, b.initializers)
        model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", OPSET)], producer_name="verbatim")
        model.ir_version = 8
        return model


def split_layers(n_layers, parts):
    """block을 parts개의 연속 구간으로 고르게 나눈다."""
    bounds = [round(i * n_layers / parts) for i in range(parts + 1)]
    return list(zip(bounds[:-1], bounds[1:]))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--gguf", required=True, help="Cohere Transcribe 2 GGUF (F32, F16, Q8_0)")
    ap.add_argument("--seconds", type=int, default=30, help="그래프가 받는 가장 긴 음성 길이(초)")
    ap.add_argument("--parts", type=int, default=1, help="그래프를 나눌 개수")
    ap.add_argument("--out", required=True, help="출력 디렉터리")
    args = ap.parse_args()

    enc = Encoder(GGUF(args.gguf))
    out = pathlib.Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    names = []
    for index, (first, last) in enumerate(split_layers(enc.n_layers, args.parts)):
        name = f"encoder_{index}"
        model = enc.build(args.seconds, first, last)
        # 가중치는 2 GB(protobuf 한도)를 넘을 수 있으므로 별도 파일에 둔다.
        # onnx는 이미 있는 가중치 파일의 끝에 이어 쓰므로, 같은 폴더에 다시 내보낼 때는 먼저 지운다.
        (out / f"{name}.data").unlink(missing_ok=True)
        onnx.save(model, str(out / f"{name}.onnx"), save_as_external_data=True, all_tensors_to_one_file=True,
                  location=f"{name}.data", size_threshold=1024)
        names.append(name)
        print(f"{name}: block {first}..{last - 1}")
    meta = {
        "model": enc.g.kv.get("general.name", ""),
        "seconds": args.seconds,
        "lengths": enc.lengths(args.seconds),
        "n_mels": enc.n_mels,
        "d_enc": enc.d,
        "d_dec": enc.d_dec,
        "ctc_layer": enc.ctc_layer,
        "wbh_layer": enc.wbh_layer,
        "graphs": names,
    }
    (out / "encoder.json").write_text(json.dumps(meta, indent=2) + "\n")


if __name__ == "__main__":
    main()
