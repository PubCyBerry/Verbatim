//! encoder와 decoder를 GPU에서 실행한다. 계산하는 순서와 값의 배치는 CPU의 `encoder.rs`와 같다.
//!
//! mel을 한 번 올리고 결과만 읽어 온다. 중간값은 모두 GPU에 있다.

use super::{
    Boundary, Ctc, DECODER, ExternalDecoder, ExternalEncoder, Output,
    config::{Config, EncoderConfig, SUBSAMPLING, encoder_frames},
    encoder::{kernel_of, taps_of},
};
use crate::{
    Result,
    attention::Rope,
    gguf::Gguf,
    gpu::{Gpu, GpuDecoder, Inputs, Matrix, ops, ops::Place},
    kernels::Pool,
};

struct FeedForward<G: Gpu> {
    norm: Place,
    input: Matrix<G>,
    input_bias: Place,
    output: Matrix<G>,
    output_bias: Place,
}

struct Layer<G: Gpu> {
    before: FeedForward<G>,
    attention_norm: Place,
    attention_in: Matrix<G>,
    /// query와 key의 정규화.
    norms: [Place; 2],
    attention_out: Matrix<G>,
    attention_bias: Place,
    conv_norm: Place,
    conv_in: Matrix<G>,
    conv_in_bias: Place,
    taps: Place,
    taps_bias: Place,
    conv_out: Matrix<G>,
    conv_out_bias: Place,
    after: FeedForward<G>,
}

struct Stage<G: Gpu> {
    depth: Place,
    depth_bias: Place,
    point: Matrix<G>,
    point_bias: Place,
}

/// 중간값을 두는 버퍼. 크기는 프레임 `count`개에 맞춘다.
struct Space<G: Gpu> {
    count: usize,
    mel: G::Buffer,
    images: [G::Buffer; 2],
    small: G::Buffer,
    state: G::Buffer,
    hidden: G::Buffer,
    wide: G::Buffer,
    inner: G::Buffer,
    queries: G::Buffer,
    /// key와 value. `[key, value][head][프레임][head_width]`
    read: G::Buffer,
    turns: G::Buffer,
    inputs: Inputs<G>,
    /// CTC head와 단어 경계 head가 읽는 중간 출력.
    taken: [G::Buffer; 2],
    out: G::Buffer,
}

/// GPU에서 실행하는 encoder.
pub struct GpuEncoder<G: Gpu> {
    gpu: G,
    config: EncoderConfig,
    floats: G::Buffer,
    first: Place,
    first_bias: Place,
    stages: [Stage<G>; 2],
    flat: Matrix<G>,
    flat_bias: Place,
    layers: Vec<Layer<G>>,
    norm: Place,
    out: Matrix<G>,
    /// 출력을 남길 층.
    taken: [usize; 2],
    space: Option<Space<G>>,
}

impl<G: Gpu> GpuEncoder<G> {
    /// 모델 파일의 가중치를 GPU에 올린다.
    pub fn load(mut gpu: G, gguf: &Gguf, pool: &mut Pool) -> Result<Self> {
        let config = Config::load(gguf)?;
        let c = config.encoder;
        let (width, channels) = (c.width, c.sub_channels);
        let mut all = ops::Floats::default();
        let conv = |index: usize, part: &str| format!("enc.pre_encode.conv.{index}.{part}");
        let first = all.add(&kernel_of(gguf, &conv(0, "weight"), channels)?);
        let first_bias = all.add(gguf.floats(&conv(0, "bias"), &[channels])?);
        let mut stages = Vec::new();
        for index in [2, 5] {
            // 1 x 1 convolution은 파일에 차원이 넷인 텐서로 있다.
            let point = gguf.source(&conv(index + 1, "weight"), &[1, 1, channels, channels])?;
            stages.push(Stage {
                depth: all.add(&kernel_of(gguf, &conv(index, "weight"), channels)?),
                depth_bias: all.add(gguf.floats(&conv(index, "bias"), &[channels])?),
                point: Matrix::load(&mut gpu, pool, channels, &[(channels, point)])?,
                point_bias: all.add(gguf.floats(&conv(index + 1, "bias"), &[channels])?),
            });
        }
        let mut pack = |gpu: &mut G, cols: usize, parts: &[(usize, String)]| -> Result<Matrix<G>> {
            let sources = parts.iter().map(|(rows, name)| Ok((*rows, gguf.source(name, &[cols, *rows])?)));
            Matrix::load(gpu, pool, cols, &sources.collect::<Result<Vec<_>>>()?)
        };
        let stages = stages.try_into().map_err(|_| "the encoder needs two stages")?;
        let flat = pack(&mut gpu, channels * c.mels / SUBSAMPLING, &[(width, "enc.pre_encode.out.weight".into())])?;
        let flat_bias = all.add(gguf.floats("enc.pre_encode.out.bias", &[width])?);

        let mut layers = Vec::new();
        for index in 0..c.layers {
            let name = |part: &str| format!("enc.blocks.{index}.{part}");
            let mut add = |part: &str, len: usize| Ok::<_, crate::Error>(all.add(gguf.floats(&name(part), &[len])?));
            let mut feed_forward = |gpu: &mut G, part: &str| -> Result<FeedForward<G>> {
                let ff = |rest: &str| format!("ff{part}.{rest}");
                let gate = add(&ff("gate_proj.bias"), c.ff_width)?;
                // 바로 뒤에 이어 놓는다.
                add(&ff("up_proj.bias"), c.ff_width)?;
                Ok(FeedForward {
                    norm: add(&format!("norm_ff{part}.weight"), width)?,
                    input: pack(
                        gpu,
                        width,
                        &["gate_proj", "up_proj"].map(|part| (c.ff_width, name(&ff(&format!("{part}.weight"))))),
                    )?,
                    input_bias: gate.widened(2 * c.ff_width),
                    output: pack(gpu, c.ff_width, &[(width, name(&ff("down_proj.weight")))])?,
                    output_bias: add(&ff("down_proj.bias"), width)?,
                })
            };
            let (before, after) = (feed_forward(&mut gpu, "1")?, feed_forward(&mut gpu, "2")?);
            let attention_norm = add("norm_attn.weight", width)?;
            let norms = [add("attn.q_norm.weight", c.head_width)?, add("attn.k_norm.weight", c.head_width)?];
            let attention_bias = add("attn.linear_out.bias", width)?;
            let conv_norm = add("norm_conv.weight", width)?;
            let conv_in_bias = add("conv.pointwise1.bias", 2 * width)?;
            let conv_out_bias = add("conv.pointwise2.bias", width)?;
            let (taps, taps_bias) = taps_of(gguf, &c, index)?;
            layers.push(Layer {
                before,
                after,
                attention_norm,
                norms,
                attention_bias,
                conv_norm,
                conv_in_bias,
                conv_out_bias,
                taps: all.add(&taps),
                taps_bias: all.add(&taps_bias),
                attention_in: pack(
                    &mut gpu,
                    width,
                    &["q", "k", "v"].map(|part| (width, name(&format!("attn.linear_{part}.weight")))),
                )?,
                attention_out: pack(&mut gpu, width, &[(width, name("attn.linear_out.weight"))])?,
                conv_in: pack(&mut gpu, width, &[(2 * width, name("conv.pointwise1.weight"))])?,
                conv_out: pack(&mut gpu, width, &[(width, name("conv.pointwise2.weight"))])?,
            });
        }
        let norm = all.add(gguf.floats("enc.final_norm.weight", &[width])?);
        let out = pack(&mut gpu, width, &[(config.decoder.width, "enc_dec_proj.weight".into())])?;
        let taken = [Ctc::layer(gguf)?, Boundary::layer(gguf)?];
        let floats = all.upload(&mut gpu)?;
        gpu.finish()?;
        Ok(Self {
            gpu,
            config: c,
            floats,
            first,
            first_bias,
            stages,
            flat,
            flat_bias,
            layers,
            norm,
            out,
            taken,
            space: None,
        })
    }

    fn space(&mut self, count: usize) -> Result<Space<G>> {
        if let Some(space) = self.space.take().filter(|space| space.count >= count) {
            return Ok(space);
        }
        // 말하는 동안 음성이 조금씩 길어지므로 넉넉히 만든다.
        let count = count.next_multiple_of(128).min(ops::LONGEST[0]);
        let c = &self.config;
        let (width, row) = (c.width, c.sub_channels * c.mels);
        let gpu = &mut self.gpu;
        let mut floats = |len: usize| gpu.buffer(count * len * 4);
        let turns = floats(c.head_width)?;
        let space = Space {
            count,
            mel: floats(SUBSAMPLING * c.mels)?,
            // 첫 convolution의 출력은 프레임이 네 배고, 다음 단계는 그 4분의 1이다.
            images: [floats(4 * row / 2)?, floats(2 * row / 4)?],
            small: floats(2 * row / 4)?,
            state: floats(width)?,
            hidden: floats(width)?,
            wide: floats((2 * c.ff_width).max(3 * width))?,
            inner: floats(c.ff_width.max(width))?,
            queries: floats(width)?,
            read: floats(2 * width)?,
            taken: [floats(width)?, floats(width)?],
            out: floats(self.out.rows())?,
            turns,
            inputs: Inputs::new(gpu, count * (2 * row / 4).max(c.ff_width).max(width))?,
        };
        let turns = Rope::new(c.rope_theta, c.head_width).turns(count);
        let turns: Vec<f32> = turns.into_iter().flat_map(|(cos, sin)| [cos, sin]).collect();
        ops::write(gpu, &space.turns, &turns)?;
        Ok(space)
    }

    fn calculate(&mut self, mel: &[f32], heads: bool, s: &Space<G>) -> Result<()> {
        let c = &self.config;
        let frames = mel.len() / c.mels;
        let (width, count) = (c.width, encoder_frames(frames));
        ops::write(&mut self.gpu, &s.mel, mel)?;
        let mut o = Ops { ops: ops::Ops { gpu: &mut self.gpu, floats: &self.floats }, s, count, eps: c.eps };

        let channels = c.sub_channels;
        let [large, other] = &s.images;
        let mut image = ops::Image {
            frames,
            bands: c.mels,
            channels,
            weight: self.first,
            bias: self.first_bias,
            mono: true,
            silu: true,
        };
        o.ops.image(&s.mel, large, image)?;
        let mut from = large;
        for stage in &self.stages {
            (image.frames, image.bands) = (image.frames.div_ceil(2), image.bands / 2);
            image = ops::Image { weight: stage.depth, bias: stage.depth_bias, mono: false, silu: false, ..image };
            o.ops.image(from, other, image)?;
            let rows = image.frames.div_ceil(2) * image.bands / 2;
            o.mul(&stage.point, other, rows, large)?;
            o.ops.shift(large, &s.small, rows, stage.point_bias, true)?;
            from = &s.small;
        }
        let bands = c.mels / SUBSAMPLING;
        o.ops.flip(&s.small, other, [count, bands, channels])?;
        o.mul(&self.flat, other, count, &s.hidden)?;
        o.ops.shift(&s.hidden, &s.state, count, self.flat_bias, false)?;

        let size = ops::Size { rows: count, width };
        for (index, layer) in self.layers.iter().enumerate() {
            o.feed_forward(&layer.before, c.ff_scale)?;

            o.ops.norm(&s.state, &s.hidden, count, layer.attention_norm, c.eps)?;
            o.mul(&layer.attention_in, &s.hidden, count, &s.wide)?;
            let sizes = ops::Heads { count, heads: c.heads, width: c.head_width };
            for (part, norm) in [Some(layer.norms[0]), Some(layer.norms[1]), None].into_iter().enumerate() {
                let from = ops::Columns { data: &s.wide, stride: 3 * width, from: part * width };
                let how = ops::Turned { norm: norm.map(|n| (n, c.eps)), turns: norm.map(|_| (&s.turns, 0)) };
                // query는 따로 두고 value는 key 다음에 둔다.
                let (to, at) = if part == 0 { (&s.queries, 0) } else { (&s.read, (part - 1) * count * width) };
                o.ops.split(from, to, ops::Rows { at, room: count, first: 0 }, sizes, how)?;
            }
            let (room, length) = (count, count);
            let scale = 1.0 / (c.head_width as f32).sqrt();
            let values = count * width;
            let reads = ops::Reads { keys: 0, values, room, length, share: 1, position: None, window: None, scale };
            o.ops.attend(&s.queries, &s.read, &s.inner, sizes, reads)?;
            o.mul(&layer.attention_out, &s.inner, count, &s.hidden)?;
            o.ops.add(&s.hidden, &s.state, size, Some(layer.attention_bias), 1.0)?;

            o.ops.norm(&s.state, &s.hidden, count, layer.conv_norm, c.eps)?;
            o.mul(&layer.conv_in, &s.hidden, count, &s.wide)?;
            o.ops.gate(&s.wide, &s.inner, size, Some(layer.conv_in_bias), ops::Gate::Glu)?;
            o.ops.taps(&s.inner, &s.wide, count, layer.taps, layer.taps_bias)?;
            o.mul(&layer.conv_out, &s.wide, count, &s.hidden)?;
            o.ops.add(&s.hidden, &s.state, size, Some(layer.conv_out_bias), 1.0)?;

            o.feed_forward(&layer.after, c.ff_scale)?;
            for (_, to) in self.taken.iter().zip(&s.taken).filter(|(at, _)| heads && **at == index) {
                o.ops.copy(&s.state, to, count, width)?;
            }
        }
        o.ops.norm(&s.state, &s.hidden, count, self.norm, c.eps)?;
        o.mul(&self.out, &s.hidden, count, &s.out)
    }
}

/// encoder를 한 번 실행하는 동안 함께 쓰는 것.
struct Ops<'a, G: Gpu> {
    ops: ops::Ops<'a, G>,
    s: &'a Space<G>,
    count: usize,
    eps: f32,
}

impl<G: Gpu> Ops<'_, G> {
    fn mul(&mut self, matrix: &Matrix<G>, x: &G::Buffer, rows: usize, out: &G::Buffer) -> Result<()> {
        matrix.quantize(self.ops.gpu, x, rows, &self.s.inputs)?;
        matrix.mul(self.ops.gpu, &self.s.inputs, rows, out)
    }

    fn feed_forward(&mut self, layer: &FeedForward<G>, scale: f32) -> Result<()> {
        let (s, count) = (self.s, self.count);
        self.ops.norm(&s.state, &s.hidden, count, layer.norm, self.eps)?;
        self.mul(&layer.input, &s.hidden, count, &s.wide)?;
        self.ops.gate(
            &s.wide,
            &s.inner,
            ops::Size { rows: count, width: layer.output.cols() },
            Some(layer.input_bias),
            ops::Gate::Swiglu,
        )?;
        self.mul(&layer.output, &s.inner, count, &s.hidden)?;
        let size = ops::Size { rows: count, width: layer.output.rows() };
        self.ops.add(&s.hidden, &s.state, size, Some(layer.output_bias), scale)
    }
}

impl<G: Gpu + Send> ExternalEncoder for GpuEncoder<G>
where
    G::Buffer: Send,
{
    fn trim(&mut self) {
        self.space = None;
        // 장치를 잃었으면 다음 계산이 오류를 돌려준다.
        _ = self.gpu.rest();
    }

    fn encode(&mut self, mel: &[f32], heads: bool, out: &mut Output) -> Result<bool> {
        let count = encoder_frames(mel.len() / self.config.mels);
        if count == 0 || count > ops::LONGEST[0] {
            return Ok(false);
        }
        let space = self.space(count)?;
        self.calculate(mel, heads, &space)?;
        ops::read(&mut self.gpu, &space.out, 0, &mut out.encoded)?;
        if heads {
            ops::read(&mut self.gpu, &space.taken[0], 0, &mut out.ctc)?;
            ops::read(&mut self.gpu, &space.taken[1], 0, &mut out.boundary)?;
        }
        self.space = Some(space);
        Ok(true)
    }
}

/// 모델 파일의 encoder와 decoder를 GPU에 올린다. `open`은 부를 때마다 같은 GPU를 연다.
#[cfg(windows)]
pub fn load_on_gpu<G>(open: impl Fn() -> Result<G>, gguf: &Gguf, pool: &mut Pool) -> Result<super::External>
where
    G: Gpu + Send + 'static,
    G::Buffer: Send,
{
    let (first, second) = (open()?, open()?);
    gguf.read_ahead(pool);
    let encoder = GpuEncoder::load(first, gguf, pool)?;
    let decoder = load_gpu_decoder(second, gguf, pool)?;
    gguf.give_back();
    Ok(super::External { encoder: Some(Box::new(encoder)), decoder: Some(Box::new(decoder)) })
}

/// 모델 파일의 decoder를 GPU에 올린다.
pub fn load_gpu_decoder<G: Gpu>(gpu: G, gguf: &Gguf, pool: &mut Pool) -> Result<GpuDecoder<G>> {
    GpuDecoder::load(gpu, gguf, &Config::load(gguf)?.decoder, &DECODER, pool)
}

impl<G: Gpu + Send> ExternalDecoder for GpuDecoder<G>
where
    G::Buffer: Send,
{
    fn start(&mut self, encoded: &[f32]) -> Result<()> {
        self.start(encoded)
    }

    fn advance(&mut self, tokens: &[u32], from: usize, best: &mut Vec<u32>, logits: &mut Vec<f32>) -> Result<()> {
        self.advance(tokens, from, best, logits)
    }

    fn truncate(&mut self, len: usize) {
        self.truncate(len);
    }

    fn trim(&mut self) {
        self.trim();
    }
}
