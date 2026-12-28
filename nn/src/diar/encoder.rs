//! 프레임마다 화자들의 확률을 내는 Transformer.
//!
//! 기억과 새 음성을 이어 놓고 모든 프레임이 서로를 본다. mel 여덟 프레임을 하나로 묶어 계산하고, 확률은 다시 mel 프레임마다
//! 낸다.

use std::{ops::Range, sync::Arc};

use crate::{
    Result,
    attention::{Rope, turn},
    decoder::grow,
    gguf::Gguf,
    kernels::{Matrix, Pool, Rhs, Rows, Shape, Shared, Worker, gemm, gemm_scratch, vec},
};

/// 확률을 내기 전에 앞뒤 프레임을 섞는 convolution의 길이.
const KERNEL: usize = 3;

#[derive(Clone, Debug)]
pub struct EncoderConfig {
    layers: usize,
    pub width: usize,
    heads: usize,
    ff_width: usize,
    /// mel의 수.
    pub mels: usize,
    /// 하나로 묶는 mel 프레임의 수.
    pub stack: usize,
    rope_theta: f32,
    eps: f32,
    out_width: usize,
    pub speakers: usize,
}

struct Norm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

struct Linear {
    weight: Matrix,
    bias: Vec<f32>,
}

struct Layer {
    attention_norm: Norm,
    /// query, key, value를 이어 붙인 행렬.
    attention_in: Matrix,
    attention_out: Linear,
    ff_norm: Norm,
    ff_in: Linear,
    ff_out: Linear,
}

#[derive(Default)]
struct Buffers {
    stacked: Vec<f32>,
    state: Vec<f32>,
    hidden: Vec<f32>,
    wide: Vec<f32>,
    /// `[head][프레임][head_width]`
    queries: Vec<f32>,
    keys: Vec<f32>,
    values: Vec<f32>,
    /// head 하나의 attention 비율.
    weights: Vec<f32>,
    gemm: Vec<f32>,
    scratch: Vec<u8>,
    embedded: Vec<f32>,
    probs: Vec<f32>,
}

/// 모델의 가중치.
struct Network {
    embed: Matrix,
    embed_norm: Norm,
    layers: Vec<Layer>,
    norm: Norm,
    narrow: Linear,
    /// `[out_width * stack][out_width * KERNEL]`. 화자의 경계를 정하는 층이라 양자화하지 않는다.
    spread: Vec<f32>,
    spread_bias: Vec<f32>,
    mix: Linear,
    head: Linear,
}

pub struct Encoder {
    config: EncoderConfig,
    network: Arc<Network>,
    rope: Vec<(f32, f32)>,
    buffers: Buffers,
}

/// [`Encoder::run`]의 결과.
/// 새 음성. `[프레임][mels]`이거나, 앞에서 [`Encoded::embedded`]로 받은 값이다.
#[derive(Clone, Copy)]
pub enum Fresh<'a> {
    Mel(&'a [f32]),
    Embedded(&'a [f32]),
}

pub struct Encoded<'a> {
    /// 기억에 넣을 새 프레임. `[프레임][width]`
    pub embedded: &'a [f32],
    /// mel 프레임마다의 확률. `[프레임 x stack][speakers]`
    pub probs: &'a [f32],
}

impl EncoderConfig {
    pub fn read(gguf: &Gguf) -> Result<Self> {
        let key = |name: &str| format!("stt.nemotron3_diar.{name}");
        let size = |name: &str| gguf.size(&key(name));
        let config = Self {
            layers: size("encoder.n_layers")?,
            width: size("encoder.d_model")?,
            heads: size("encoder.n_heads")?,
            ff_width: size("encoder.d_ff")?,
            mels: size("encoder.feat_in")?,
            stack: size("encoder.subsampling_factor")?,
            rope_theta: gguf.f32(&key("encoder.rope_base"))?,
            eps: gguf.f32(&key("encoder.layer_norm_eps"))?,
            out_width: size("head.d_model")?,
            speakers: size("max_speakers")?,
        };
        let known = gguf.text(&key("encoder.subsampling"))? == "feature_stacking"
            && gguf.text(&key("encoder.activation"))? == "gelu"
            && gguf.f32(&key("encoder.rotary_fraction"))? == 1.0
            && size("upsample_factor")? == config.stack
            && config.layers > 0
            && config.heads > 0
            && config.width.is_multiple_of(2 * config.heads);
        if known { Ok(config) } else { Err("unsupported diarization encoder".into()) }
    }

    fn head_width(&self) -> usize {
        self.width / self.heads
    }
}

impl Encoder {
    pub fn load(gguf: &Gguf, pool: &mut Pool) -> Result<Self> {
        let c = EncoderConfig::read(gguf)?;
        let floats = |name: &str, len: usize| Ok::<_, crate::Error>(gguf.floats(name, &[len])?.to_vec());
        let norm = |name: &str| -> Result<Norm> {
            Ok(Norm {
                weight: floats(&format!("{name}.weight"), c.width)?,
                bias: floats(&format!("{name}.bias"), c.width)?,
            })
        };
        let mut linear = |name: &str, cols: usize, rows: usize| -> Result<Linear> {
            let weight = gguf.matrix(pool, cols, &[(rows, format!("{name}.weight"))])?;
            Ok(Linear { weight, bias: floats(&format!("{name}.bias"), rows)? })
        };
        let mut layers = Vec::new();
        for index in 0..c.layers {
            let name = |part: &str| format!("enc.blocks.{index}.{part}");
            layers.push((
                [norm(&name("norm_1"))?, norm(&name("norm_2"))?],
                linear(&name("attn.out"), c.width, c.width)?,
                linear(&name("ff.in"), c.width, c.ff_width)?,
                linear(&name("ff.out"), c.ff_width, c.width)?,
            ));
        }
        let narrow = linear("diar.encoder_proj", c.width, c.out_width)?;
        let mix = linear("diar.fc1", c.out_width, c.out_width)?;
        let head = linear("diar.single_spk_head", c.out_width, c.speakers)?;
        let layers =
            layers.into_iter().enumerate().map(|(index, ([attention_norm, ff_norm], attention_out, ff_in, ff_out))| {
                let name = format!("enc.blocks.{index}.attn.qkv.weight");
                let attention_in = gguf.matrix(pool, c.width, &[(3 * c.width, name)])?;
                Ok(Layer { attention_norm, attention_in, attention_out, ff_norm, ff_in, ff_out })
            });
        let layers = layers.collect::<Result<_>>()?;
        let spread = gguf.floats("diar.upsample.conv.weight", &[KERNEL, c.out_width, c.out_width * c.stack])?;
        let network = Network {
            embed: gguf.matrix(pool, c.mels * c.stack, &[(c.width, "enc.pre_encode.proj.weight".to_owned())])?,
            embed_norm: norm("enc.embed.norm")?,
            layers,
            norm: norm("enc.final_norm")?,
            narrow,
            spread: spread.to_vec(),
            spread_bias: floats("diar.upsample.conv.bias", c.out_width * c.stack)?,
            mix,
            head,
        };
        Ok(Self { config: c, network: Arc::new(network), rope: Vec::new(), buffers: Buffers::default() })
    }

    /// 가중치를 함께 쓰는 encoder를 하나 더 만든다.
    pub fn another(&self) -> Self {
        let (config, network) = (self.config.clone(), self.network.clone());
        Self { config, network, rope: Vec::new(), buffers: Buffers::default() }
    }

    /// `mel`의 첫 층만 계산한다. [`run`](Self::run)이 내는 `embedded`와 같다.
    pub fn embed(&mut self, pool: &mut Pool, mel: &[f32]) -> &[f32] {
        let (width, row) = (self.config.width, self.config.mels * self.config.stack);
        let count = mel.len().div_ceil(row);
        let (b, embed) = (&mut self.buffers, &self.network.embed);
        b.stacked.clear();
        b.stacked.extend_from_slice(mel);
        b.stacked.resize(count * row, 0.0);
        grow(&mut b.embedded, count * width);
        grow(&mut b.scratch, embed.scratch(count));
        let (stacked, embedded) = (Shared::new(&mut b.stacked), Shared::new(&mut b.embedded));
        let scratch = Shared::new(&mut b.scratch);
        // SAFETY: 배열은 모두 이 함수에서만 쓴다.
        pool.run(&|worker| unsafe { embed.mul(worker, stacked, count, embedded, scratch) });
        self.embedded(count)
    }

    /// 마지막으로 계산한 새 음성에서 앞의 `count` 프레임의 값.
    pub fn embedded(&self, count: usize) -> &[f32] {
        &self.buffers.embedded[..count * self.config.width]
    }

    pub fn config(&self) -> &EncoderConfig {
        &self.config
    }

    /// `memory`(`[프레임][width]` 여러 조각) 뒤에 `mel`(`[프레임][mels]`)을 놓고 계산한다. 앞의 `skip` 프레임은 확률을 내지
    /// 않는다. mel의 프레임이 `stack`의 배수가 아니면 뒤를 0으로 채운다.
    pub fn run(&mut self, pool: &mut Pool, memory: &[&[f32]], fresh: Fresh, skip: usize) -> Encoded<'_> {
        let (c, net) = (&self.config, &self.network);
        let (width, hd, row) = (c.width, c.head_width(), c.mels * c.stack);
        let old = memory.iter().map(|part| part.len()).sum::<usize>() / width;
        let new = match fresh {
            Fresh::Mel(mel) => mel.len().div_ceil(row),
            Fresh::Embedded(values) => values.len() / width,
        };
        let count = old + new;
        assert!(new > 0 && skip < count);
        if self.rope.len() < count * hd / 2 {
            self.rope = Rope::new(c.rope_theta, hd).turns(count.next_multiple_of(128));
        }
        // 확률을 내는 convolution은 한 프레임 앞까지 읽는다.
        let needed = skip.saturating_sub(1)..count;
        let (outputs, spread) = (count - skip, c.out_width * c.stack);

        let b = &mut self.buffers;
        b.stacked.clear();
        if let Fresh::Mel(mel) = fresh {
            b.stacked.extend_from_slice(mel);
            b.stacked.resize(new * row, 0.0);
        }
        grow(&mut b.state, count * width);
        grow(&mut b.hidden, count * width);
        grow(&mut b.wide, count * c.ff_width.max(3 * width).max(c.out_width * KERNEL).max(spread));
        for part in [&mut b.queries, &mut b.keys, &mut b.values] {
            grow(part, count * width);
        }
        grow(&mut b.weights, count * count.max(spread));
        let spreading = Shape { m: outputs, n: spread, depth: c.out_width * KERNEL };
        let shapes = [shapes(count, count, hd), [spreading; 2]].concat();
        grow(&mut b.gemm, shapes.into_iter().map(gemm_scratch).max().unwrap_or(0));
        let layer = &net.layers[0];
        let scratch = [
            (&net.embed, new),
            (&layer.attention_in, count),
            (&layer.attention_out.weight, count),
            (&layer.ff_in.weight, count),
            (&layer.ff_out.weight, count),
            (&net.narrow.weight, count),
            (&net.mix.weight, count * c.stack),
            (&net.head.weight, count * c.stack),
        ];
        grow(&mut b.scratch, scratch.map(|(matrix, count)| matrix.scratch(count)).into_iter().max().unwrap_or(0));
        grow(&mut b.embedded, new * width);
        if let Fresh::Embedded(values) = fresh {
            b.embedded[..values.len()].copy_from_slice(values);
        }
        grow(&mut b.probs, outputs * c.stack * c.speakers);
        let mut at = 0;
        for part in memory {
            b.state[at..at + part.len()].copy_from_slice(part);
            at += part.len();
        }

        let pass = Pass {
            config: c,
            rope: &self.rope,
            count,
            state: Shared::new(&mut b.state),
            hidden: Shared::new(&mut b.hidden),
            wide: Shared::new(&mut b.wide),
            queries: Shared::new(&mut b.queries),
            keys: Shared::new(&mut b.keys),
            values: Shared::new(&mut b.values),
            weights: Shared::new(&mut b.weights),
            gemm: Shared::new(&mut b.gemm),
            scratch: Shared::new(&mut b.scratch),
        };
        let stacked = Shared::new(&mut b.stacked);
        let embedded = Shared::new(&mut b.embedded);
        let probs = Shared::new(&mut b.probs);
        // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 프레임마다 쓰는 범위는 겹치지 않는다.
        pool.run(&|worker| unsafe {
            if matches!(fresh, Fresh::Mel(_)) {
                net.embed.mul(worker, stacked, new, embedded, pass.scratch);
            }
            for frame in worker.chunks(count, 16).flatten() {
                let from =
                    if frame < old { pass.state.get(pass.row(frame)) } else { embedded.get(pass.row(frame - old)) };
                pass.norm(&net.embed_norm, from, pass.hidden.get_mut(pass.row(frame)));
            }
            worker.barrier();
            for frame in worker.chunks(count, 16).flatten() {
                pass.state.get_mut(pass.row(frame)).copy_from_slice(pass.hidden.get(pass.row(frame)));
            }
            worker.barrier();
            for (index, layer) in net.layers.iter().enumerate() {
                // 마지막 층의 출력은 확률을 낼 프레임만 있으면 된다.
                let rows = if index + 1 == net.layers.len() { needed.clone() } else { 0..count };
                pass.layer(worker, layer, rows);
            }
            pass.probabilities(worker, net, needed.clone(), skip, probs);
        });
        Encoded {
            embedded: &self.buffers.embedded[..new * width],
            probs: &self.buffers.probs[..outputs * c.stack * c.speakers],
        }
    }
}

/// head 하나의 attention에서 하는 두 행렬곱의 크기.
fn shapes(rows: usize, count: usize, head_width: usize) -> [Shape; 2] {
    [Shape { m: rows, n: count, depth: head_width }, Shape { m: rows, n: head_width, depth: count }]
}

/// encoder를 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
struct Pass<'a> {
    config: &'a EncoderConfig,
    rope: &'a [(f32, f32)],
    /// 기억과 새 음성의 프레임 수.
    count: usize,
    state: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    queries: Shared<'a, f32>,
    keys: Shared<'a, f32>,
    values: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    gemm: Shared<'a, f32>,
    scratch: Shared<'a, u8>,
}

/// 이 구현의 unsafe 함수는 모든 스레드가 같은 순서로 부르고, `Pass`의 배열을 쓰는 다른 코드가 없어야 한다.
impl<'a> Pass<'a> {
    fn row(&self, frame: usize) -> Range<usize> {
        frame * self.config.width..(frame + 1) * self.config.width
    }

    fn norm(&self, norm: &Norm, x: &[f32], out: &mut [f32]) {
        vec::layer_norm(x, &norm.weight, &norm.bias, self.config.eps, out);
    }

    /// `rows`의 프레임만 다음 층의 입력으로 만든다.
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn layer(&self, worker: &Worker, layer: &Layer, rows: Range<usize>) {
        let c = self.config;
        let (width, hd, count) = (c.width, c.head_width(), self.count);
        let each = || worker.chunks(rows.len(), 4).flatten().map(|at| rows.start + at);
        // SAFETY: 부르는 쪽이 지킨다. 프레임이나 (head, 프레임)마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            for frame in worker.chunks(count, 4).flatten() {
                self.norm(&layer.attention_norm, self.state.get(self.row(frame)), self.hidden.get_mut(self.row(frame)));
            }
            worker.barrier();
            layer.attention_in.mul(worker, self.hidden, count, self.wide, self.scratch);
            for frame in worker.chunks(count, 4).flatten() {
                let turns = &self.rope[frame * hd / 2..(frame + 1) * hd / 2];
                let row = self.wide.get(frame * 3 * width..(frame + 1) * 3 * width);
                for head in 0..c.heads {
                    let to = (head * count + frame) * hd..(head * count + frame + 1) * hd;
                    let from = |part: usize| &row[part * width + head * hd..][..hd];
                    let query = self.queries.get_mut(to.clone());
                    query.copy_from_slice(from(0));
                    turn(query, turns);
                    let key = self.keys.get_mut(to.clone());
                    key.copy_from_slice(from(1));
                    turn(key, turns);
                    self.values.get_mut(to).copy_from_slice(from(2));
                }
            }
            worker.barrier();
            let [score, mix] = shapes(rows.len(), count, hd);
            for head in 0..c.heads {
                let all = head * count * hd..(head + 1) * count * hd;
                let queries = Rows { data: self.queries.part(all.start + rows.start * hd..all.end), step: hd };
                let keys = Rhs::Transposed(Rows { data: self.keys.part(all.clone()), step: hd });
                gemm(worker, score, queries, keys, self.weights, count, self.gemm);
                for at in worker.chunks(rows.len(), 4).flatten() {
                    vec::softmax(self.weights.get_mut(at * count..(at + 1) * count), 1.0 / (hd as f32).sqrt());
                }
                worker.barrier();
                let weights = Rows { data: self.weights.part(0..rows.len() * count), step: count };
                let values = Rhs::Plain(Rows { data: self.values.part(all), step: hd });
                let out = self.wide.part(head * hd..rows.len() * width);
                gemm(worker, mix, weights, values, out, width, self.gemm);
            }
            let hidden = self.hidden.part(rows.start * width..count * width);
            layer.attention_out.weight.mul(worker, self.wide, rows.len(), hidden, self.scratch);
            for frame in each() {
                let x = self.hidden.get_mut(self.row(frame));
                let state = self.state.get_mut(self.row(frame));
                vec::add(&layer.attention_out.bias, x);
                vec::add(x, state);
                self.norm(&layer.ff_norm, state, x);
            }
            worker.barrier();
            layer.ff_in.weight.mul(worker, hidden, rows.len(), self.wide, self.scratch);
            for at in worker.chunks(rows.len(), 4).flatten() {
                let row = self.wide.get_mut(at * c.ff_width..(at + 1) * c.ff_width);
                vec::add(&layer.ff_in.bias, row);
                vec::gelu(row);
            }
            worker.barrier();
            layer.ff_out.weight.mul(worker, self.wide, rows.len(), hidden, self.scratch);
            for frame in each() {
                let x = self.hidden.get(self.row(frame));
                let state = self.state.get_mut(self.row(frame));
                vec::add(&layer.ff_out.bias, state);
                vec::add(x, state);
            }
            worker.barrier();
        }
    }

    /// `needed`는 마지막 층을 계산한 프레임이고, 확률은 `skip`부터 낸다.
    ///
    /// # Safety
    /// 위와 같다.
    unsafe fn probabilities(
        &self,
        worker: &Worker,
        net: &Network,
        needed: Range<usize>,
        skip: usize,
        probs: Shared<f32>,
    ) {
        let c = self.config;
        let (width, small) = (c.width, c.out_width);
        let outputs = self.count - skip;
        // SAFETY: 부르는 쪽이 지킨다. 프레임마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            for frame in worker.chunks(needed.len(), 4).flatten().map(|at| needed.start + at) {
                self.norm(&net.norm, self.state.get(self.row(frame)), self.hidden.get_mut(self.row(frame)));
            }
            worker.barrier();
            let hidden = self.hidden.part(needed.start * width..self.count * width);
            net.narrow.weight.mul(worker, hidden, needed.len(), self.state, self.scratch);
            // 채널마다 앞, 지금, 뒤 프레임의 값을 이어 놓는다.
            for at in worker.chunks(outputs, 4).flatten() {
                let row = self.wide.get_mut(at * small * KERNEL..(at + 1) * small * KERNEL);
                for tap in 0..KERNEL {
                    let frame = (skip + at + tap).checked_sub(1).filter(|&frame| frame < self.count);
                    let to = row[tap..].iter_mut().step_by(KERNEL);
                    match frame {
                        Some(frame) => {
                            let at = frame - needed.start;
                            let from = self.state.get(at * small..(at + 1) * small);
                            to.zip(from).zip(&net.narrow.bias).for_each(|((to, x), bias)| *to = x + bias);
                        }
                        None => to.for_each(|to| *to = 0.0),
                    }
                }
            }
            worker.barrier();
            // attention이 끝났으므로 그 배열을 빌려 쓴다.
            let spread = small * c.stack;
            let x = self.weights.part(0..outputs * spread);
            let shape = Shape { m: outputs, n: spread, depth: small * KERNEL };
            let from = Rows { data: self.wide.part(0..outputs * small * KERNEL), step: small * KERNEL };
            let weights = Rhs::Transposed(Rows { data: Shared::read_only(&net.spread), step: small * KERNEL });
            gemm(worker, shape, from, weights, x, spread, self.gemm);
            let rows = outputs * c.stack;
            for at in worker.chunks(rows, 16).flatten() {
                let row = x.get_mut(at * small..(at + 1) * small);
                vec::add(&net.spread_bias[at % c.stack * small..][..small], row);
                row.iter_mut().for_each(|x| *x = x.max(0.0));
            }
            worker.barrier();
            net.mix.weight.mul(worker, x, rows, self.wide, self.scratch);
            for at in worker.chunks(rows, 16).flatten() {
                let row = self.wide.get_mut(at * small..(at + 1) * small);
                vec::add(&net.mix.bias, row);
                row.iter_mut().for_each(|x| *x = x.max(0.0));
            }
            worker.barrier();
            net.head.weight.mul(worker, self.wide, rows, probs, self.scratch);
            for at in worker.chunks(rows, 64).flatten() {
                let row = probs.get_mut(at * c.speakers..(at + 1) * c.speakers);
                vec::add(&net.head.bias, row);
                vec::sigmoid(row);
            }
            worker.barrier();
        }
    }
}
