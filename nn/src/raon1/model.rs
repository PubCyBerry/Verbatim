//! Raon-1 nano의 가중치와 계산.

use super::{
    config::Config,
    linear::{Update, log_sigmoid, set_length},
    state::{BATCH, REWIND, State},
    streams::{self, Mixer, RATIOS, SCORES, STREAMS},
};
use crate::{
    Result,
    decoder::{Head, grow, size},
    generate::{Insert, Model},
    gguf::{Gguf, Table},
    kernels::{Matrix, Pool, Shared, Shortlist, Worker, vec},
    prefix::Saved,
};

/// 행렬곱 하나를 스레드에 나누는 단위(출력의 수). 출력이 적은 행렬은 더 잘게 나눈다.
const PART: usize = 64;
const SMALL_PART: usize = 4;

struct Layer {
    attention: Attention,
    /// attention과 feed-forward의 앞에서 네 줄을 읽고 쓰는 비율.
    mixers: [Mixer; 2],
    norms: [Vec<f32>; 2],
    attention_out: Matrix,
    /// gate와 up을 이어 붙인 행렬.
    ff_in: Matrix,
    ff_out: Matrix,
    /// 층마다 넣는 embedding에 곱하는 gate, 그 결과를 네 줄에 더할 값으로 바꾸는 행렬과 정규화.
    extra_gate: Matrix,
    extra_out: Matrix,
    extra_norm: Vec<f32>,
}

/// 앞의 토큰을 읽는 부분. `place`는 같은 종류의 층 가운데 몇 번째인지다.
enum Attention {
    Linear {
        place: usize,
        /// query, key, value, 출력의 gate를 이어 붙인 행렬.
        input: Matrix,
        /// `[앞에서부터의 자리][3 * linear_size]`
        kernel: Vec<f32>,
        /// 남는 비율의 중간값, 지우는 비율, 쓰는 비율을 이어 붙인 행렬.
        rates: Table,
        /// 중간값을 남는 비율로 바꾸는 행렬과 더하는 값.
        decay: Table,
        decay_base: Vec<f32>,
        norm: Vec<f32>,
    },
    Full {
        place: usize,
        /// 압축한 query, 압축한 key와 모든 head가 함께 쓰는 key, 출력의 gate를 이어 붙인 행렬.
        input: Matrix,
        query_norm: Vec<f32>,
        key_norm: Vec<f32>,
        query: Matrix,
        /// query를 압축한 공간으로 옮기는 행렬. `[head][key_rank][head_width]`
        pull: Vec<u16>,
        /// 압축한 value를 푸는 행렬. `[head][head_width][key_rank]`
        value: Vec<u16>,
    },
}

#[derive(Default)]
struct Buffers {
    /// `[토큰][STREAMS][width]`
    streams: Vec<f32>,
    /// `[토큰][RATIOS]`
    ratios: Vec<f32>,
    /// `[토큰][층][extra_width]`
    extra: Vec<f32>,
    /// `[토큰][width]`
    hidden: Vec<f32>,
    /// 가장 넓은 행렬곱의 출력. `[토큰][출력]`
    wide: Vec<f32>,
    /// attention과 feed-forward의 중간값.
    inner: Vec<f32>,
    /// 비율을 만드는 작은 값들.
    small: Vec<f32>,
    /// `[토큰][head][갱신]`
    updates: Vec<f32>,
    logits: Vec<f32>,
    scratch: Vec<u8>,
    /// 스레드마다 attention 비율과, 압축한 공간의 query와 value. `[스레드][room + 2 * kept_width]`
    weights: Vec<f32>,
    best: Vec<u32>,
}

pub struct Raon1 {
    config: Config,
    embedding: Matrix,
    /// 점수가 가장 높은 토큰만 필요할 때 `embedding`을 모두 읽지 않게 하는 것. 저장 공간이 모자라 만들지 못했으면 `None`.
    shortlist: Option<Shortlist>,
    keep_logits: bool,
    layers: Vec<Layer>,
    norm: Vec<f32>,
    /// 토큰마다 모든 층에 넣는 embedding. 아주 커서 파일에서 필요한 행만 읽는다.
    extra: Table,
    /// 토큰 embedding으로 같은 모양의 값을 만드는 행렬과 정규화.
    extra_in: Table,
    extra_norm: Vec<f32>,
    state: State,
    buffers: Buffers,
}

impl Raon1 {
    pub fn load(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Self> {
        let c = config.clone();
        let (width, linear, extra) = (c.width, c.linear_size(), c.linear.len() * c.extra_width);
        let mut pack = |cols: usize, parts: &[(usize, String)]| gguf.matrix(pool, cols, parts);
        let layers = c.linear.iter().zip(c.places()).enumerate().map(|(index, (&is_linear, place))| {
            let name = |part: &str| format!("blk.{index}.{part}.weight");
            let floats = |part: &str, len: usize| Ok::<_, crate::Error>(gguf.floats(&name(part), &[len])?.to_vec());
            let attention = if is_linear {
                let taps = gguf.floats(&name("ssm_conv1d"), &[c.taps, 3 * linear])?;
                Attention::Linear {
                    place,
                    input: pack(width, &[(4 * linear, name("attn_qkv"))])?,
                    kernel: (0..c.taps).flat_map(|tap| taps[tap..].iter().step_by(c.taps).copied()).collect(),
                    rates: gguf.half_table(&name("ssm_f_a"), &[width, c.decay_rank + 2 * c.linear_heads])?,
                    decay: gguf.half_table(&name("ssm_f_b"), &[c.decay_rank, linear])?,
                    decay_base: gguf.floats(&format!("blk.{index}.ssm_dt.bias"), &[linear])?.to_vec(),
                    norm: floats("ssm_norm", c.linear_width)?,
                }
            } else {
                let parts = [
                    (c.query_rank, name("attn_q_a")),
                    (c.kept_width(), name("attn_kv_a_mqa")),
                    (c.heads * c.head_width, name("attn_gate")),
                ];
                Attention::Full {
                    place,
                    input: pack(width, &parts)?,
                    query_norm: floats("attn_q_a_norm", c.query_rank)?,
                    key_norm: floats("attn_kv_a_norm", c.key_rank)?,
                    query: pack(c.query_rank, &[(c.query_size(), name("attn_q_b"))])?,
                    pull: halves(gguf, &name("attn_k_b"), [c.head_width, c.key_rank, c.heads])?,
                    value: halves(gguf, &name("attn_v_b"), [c.key_rank, c.head_width, c.heads])?,
                }
            };
            let mixer = |part: &str| Mixer::load(gguf, &format!("blk.{index}.{part}"), width);
            let attention_size = if is_linear { linear } else { c.heads * c.head_width };
            Ok(Layer {
                attention,
                mixers: [mixer("hc_attn")?, mixer("hc_ffn")?],
                norms: [floats("attn_norm", width)?, floats("ffn_norm", width)?],
                attention_out: pack(attention_size, &[(width, name("attn_output"))])?,
                ff_in: pack(width, &[(2 * c.ff_width, name("ffn_up"))])?,
                ff_out: pack(c.ff_width, &[(width, name("ffn_down"))])?,
                extra_gate: pack(width, &[(c.extra_width, name("inp_gate"))])?,
                extra_out: pack(c.extra_width, &[(width, name("proj"))])?,
                extra_norm: floats("post_norm", width)?,
            })
        });
        let layers = layers.collect::<Result<Vec<_>>>()?;
        let embedding = pack(width, &[(c.vocab, "token_embd.weight".to_owned())])?;
        Ok(Self {
            layers,
            shortlist: gguf.shortlist(pool, &embedding),
            keep_logits: true,
            embedding,
            norm: gguf.floats("output_norm.weight", &[width])?.to_vec(),
            extra: gguf.table("per_layer_token_embd.weight", &[extra, c.vocab])?,
            extra_in: gguf.half_table("per_layer_model_proj.weight", &[width, extra])?,
            extra_norm: gguf.floats("per_layer_proj_norm.weight", &[c.extra_width])?.to_vec(),
            state: State::new(&c),
            buffers: Buffers::default(),
            config: c,
        })
    }

    /// 토큰 한 묶음을 계산해 `from`번째부터의 결과를 `best`에 더한다.
    fn step(&mut self, pool: &mut Pool, tokens: &[u32], from: usize, best: &mut Vec<u32>) {
        let c = &self.config;
        let count = tokens.len();
        self.state.reserve(count);
        let wanted = count.saturating_sub(from);
        let found = best.len();
        best.resize(found + wanted, 0);

        let matrices = || self.layers.iter().flat_map(Layer::matrices);
        let head = Head {
            embedding: &self.embedding,
            norm: &self.norm,
            eps: c.eps,
            shortlist: self.shortlist.as_ref().filter(|_| !self.keep_logits),
        };
        let extra = c.linear.len() * c.extra_width;
        let b = &mut self.buffers;
        grow(&mut b.streams, count * STREAMS * c.width);
        grow(&mut b.ratios, count * RATIOS);
        grow(&mut b.extra, count * extra);
        grow(&mut b.hidden, count * c.width);
        grow(&mut b.wide, count * matrices().map(Matrix::rows).max().unwrap_or(0));
        let inner = [c.width, c.ff_width, c.linear_size(), c.query_size(), extra];
        grow(&mut b.inner, count * inner.into_iter().fold(0, usize::max));
        grow(&mut b.small, count * SCORES.max(c.decay_rank + 2 * c.linear_heads).max(c.query_rank));
        grow(&mut b.updates, count * c.linear_heads * Update::size(c.linear_width));
        grow(&mut b.logits, head.scores(wanted));
        grow(&mut b.weights, pool.threads() * (self.state.room + 2 * c.kept_width()));
        let scratch = matrices().map(|matrix| matrix.scratch(count)).chain([head.scratch(wanted)]).max();
        grow(&mut b.scratch, scratch.unwrap_or(0));

        let pass = Pass {
            config: c,
            count,
            past: self.state.len,
            room: self.state.room,
            base_len: self.state.base_len,
            next_base: self.state.next_base(count),
            is_stale: self.state.is_stale,
            inputs_kept: self.state.inputs_kept,
            streams: Shared::new(&mut b.streams),
            ratios: Shared::new(&mut b.ratios),
            extra: Shared::new(&mut b.extra),
            hidden: Shared::new(&mut b.hidden),
            wide: Shared::new(&mut b.wide),
            inner: Shared::new(&mut b.inner),
            small: Shared::new(&mut b.small),
            updates: Shared::new(&mut b.updates),
            weights: Shared::new(&mut b.weights),
            scratch: Shared::new(&mut b.scratch),
            live: Shared::new(&mut self.state.live),
            base: Shared::new(&mut self.state.base),
            old_updates: Shared::new(&mut self.state.updates),
            old_inputs: Shared::new(&mut self.state.inputs),
            keys: Shared::new(&mut self.state.keys),
        };
        let (logits, best) = (Shared::new(&mut b.logits), Shared::new(&mut best[found..]));
        let (layers, extra) = (&self.layers, (&self.extra, &self.extra_in, &self.extra_norm[..]));
        pool.run(&|worker| {
            // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 토큰마다 쓰는 범위는 겹치지 않는다.
            unsafe {
                pass.embed(worker, tokens, head.embedding, extra);
                for (index, layer) in layers.iter().enumerate() {
                    pass.layer(worker, index, layer);
                }
                for token in worker.chunks(count, 1).flatten() {
                    let streams = pass.streams.get(row(token, STREAMS * c.width));
                    let mean = [1.0 / STREAMS as f32; STREAMS];
                    vec::weighted_sum(&mean, streams, pass.inner.get_mut(row(token, c.width)));
                }
                worker.barrier();
                head.choose(worker, pass.inner, from, pass.hidden, logits, best, pass.scratch);
            }
        });
        self.state.follow(count);
    }
}

impl Layer {
    fn matrices(&self) -> impl Iterator<Item = &Matrix> {
        let (input, query) = match &self.attention {
            Attention::Linear { input, .. } => (input, None),
            Attention::Full { input, query, .. } => (input, Some(query)),
        };
        let others = [&self.attention_out, &self.ff_in, &self.ff_out, &self.extra_gate, &self.extra_out];
        others.into_iter().chain([input]).chain(query)
    }
}

/// 모양이 `[cols, rows, heads]`인 텐서를 half로 읽는다.
fn halves(gguf: &Gguf, name: &str, shape: [usize; 3]) -> Result<Vec<u16>> {
    let table = gguf.table(name, &shape)?;
    let mut values = vec![0f32; shape[0]];
    let mut out = vec![0; shape.iter().product()];
    for (row, out) in out.chunks_exact_mut(shape[0]).enumerate() {
        table.row(row, &mut values);
        vec::narrow(&values, out);
    }
    Ok(out)
}

impl Model for Raon1 {
    /// 토큰마다 층에 넣는 embedding이 따로 있어서 `insert`는 쓸 수 없다.
    fn advance(&mut self, pool: &mut Pool, tokens: &[u32], insert: Option<Insert>, from: usize) -> &[u32] {
        assert!(insert.is_none(), "this model reads only tokens");
        assert!(self.state.len + tokens.len() <= self.config.max_tokens, "too many tokens");
        let mut best = std::mem::take(&mut self.buffers.best);
        best.clear();
        for (index, part) in tokens.chunks(BATCH).enumerate() {
            self.step(pool, part, from.saturating_sub(index * BATCH), &mut best);
        }
        self.buffers.best = best;
        &self.buffers.best
    }

    fn truncate(&mut self, len: usize) -> usize {
        self.state.truncate(len)
    }

    fn rewind(&self) -> usize {
        REWIND
    }

    fn len(&self) -> usize {
        self.state.len
    }

    fn max_tokens(&self) -> usize {
        self.config.max_tokens
    }

    fn end(&self) -> u32 {
        self.config.end
    }

    fn mark(&mut self) {
        self.state.mark();
    }

    fn logits(&self, index: usize) -> &[f32] {
        &self.buffers.logits[index * self.config.vocab..][..self.config.vocab]
    }

    fn keep_logits(&mut self, keep: bool) {
        self.keep_logits = keep;
    }

    fn save_state(&self, out: &mut Vec<u8>) {
        self.state.save(out);
    }

    fn load_state(&mut self, len: usize, saved: &mut Saved) -> Option<()> {
        self.state.load(len, saved)
    }

    fn trim(&mut self) {
        self.buffers = Buffers::default();
        self.state.clear();
    }

    fn memory(&self) -> Vec<(&'static str, usize)> {
        let layer = |layer: &Layer| {
            let halves = match &layer.attention {
                Attention::Linear { .. } => 0,
                Attention::Full { pull, value, .. } => size_of_val(&pull[..]) + size_of_val(&value[..]),
            };
            layer.matrices().map(size).sum::<usize>() + halves
        };
        let b = &self.buffers;
        let floats = [&b.streams, &b.ratios, &b.extra, &b.hidden, &b.wide, &b.inner, &b.small, &b.updates];
        let floats = floats.into_iter().chain([&b.logits, &b.weights]).map(|values| size_of_val(&values[..]));
        vec![
            ("language model: layers", self.layers.iter().map(layer).sum()),
            ("language model: embedding", size(&self.embedding)),
            ("language model: rough scores", self.shortlist.as_ref().map_or(0, Shortlist::bytes)),
            ("language model: state", self.state.bytes()),
            ("language model: buffers", floats.sum::<usize>() + b.scratch.len()),
        ]
    }
}

fn row(index: usize, width: usize) -> std::ops::Range<usize> {
    index * width..(index + 1) * width
}

/// 모델을 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
struct Pass<'a> {
    config: &'a Config,
    count: usize,
    past: usize,
    room: usize,
    base_len: usize,
    next_base: usize,
    is_stale: bool,
    inputs_kept: usize,
    streams: Shared<'a, f32>,
    ratios: Shared<'a, f32>,
    extra: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    inner: Shared<'a, f32>,
    small: Shared<'a, f32>,
    updates: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    scratch: Shared<'a, u8>,
    live: Shared<'a, f32>,
    base: Shared<'a, f32>,
    old_updates: Shared<'a, f32>,
    old_inputs: Shared<'a, f32>,
    keys: Shared<'a, u16>,
}

/// # Safety
/// 아래의 함수는 모두, 모든 스레드가 같은 순서로 부르고 [`Pass`]의 배열을 쓰는 다른 코드가 없어야 한다.
impl Pass<'_> {
    /// 네 줄을 토큰 embedding으로 채우고, 층마다 넣을 embedding을 만든다.
    unsafe fn embed(&self, worker: &Worker, tokens: &[u32], embedding: &Matrix, extra: (&Table, &Table, &[f32])) {
        let (c, width) = (self.config, self.config.width);
        let (table, input, norm) = extra;
        let size = c.linear.len() * c.extra_width;
        // SAFETY: 토큰마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            for token in worker.chunks(self.count, 1).flatten() {
                let hidden = self.hidden.get_mut(row(token, width));
                embedding.row(tokens[token] as usize, hidden);
                let streams = self.streams.get_mut(row(token, STREAMS * width));
                streams.chunks_exact_mut(width).for_each(|stream| stream.copy_from_slice(hidden));
            }
            worker.barrier();
            self.dense(worker, (input.halves(), width), (self.hidden, width), (self.inner, size), PART);
            for token in worker.chunks(self.count, 1).flatten() {
                let (from, out) = (self.inner.get(row(token, size)), self.extra.get_mut(row(token, size)));
                table.row(tokens[token] as usize, out);
                // embedding의 크기에 맞춘 배율과, 둘을 더해도 크기가 그대로이게 하는 배율.
                let (own, both) = ((c.extra_width as f32).sqrt(), std::f32::consts::FRAC_1_SQRT_2);
                let mut normalized = vec![0.0; c.extra_width];
                for (from, out) in from.chunks_exact(c.extra_width).zip(out.chunks_exact_mut(c.extra_width)) {
                    vec::rms_norm(from, norm, c.eps, &mut normalized);
                    out.iter_mut().zip(&normalized).for_each(|(out, more)| *out = (more + own * *out) * both);
                }
            }
        }
        worker.barrier();
    }

    unsafe fn layer(&self, worker: &Worker, index: usize, layer: &Layer) {
        let (c, count) = (self.config, self.count);
        // SAFETY: 토큰마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            self.read_streams(worker, &layer.mixers[0], &layer.norms[0]);
            let read = match &layer.attention {
                Attention::Linear { place, input, kernel, rates, decay, decay_base, norm } => {
                    input.mul(worker, self.hidden, count, self.wide, self.scratch);
                    self.prepare_updates(worker, *place, kernel, [rates, decay], decay_base);
                    self.follow_updates(worker, *place, norm);
                    self.keep_inputs(worker, *place);
                    self.inner
                }
                Attention::Full { place, input, query_norm, key_norm, query, pull, value } => {
                    input.mul(worker, self.hidden, count, self.wide, self.scratch);
                    self.compress(worker, *place, [query_norm, key_norm]);
                    query.mul(worker, self.small, count, self.inner, self.scratch);
                    self.attend(worker, *place, pull, value);
                    self.wide
                }
            };
            layer.attention_out.mul(worker, read, count, self.hidden, self.scratch);
            self.write_streams(worker);

            self.read_streams(worker, &layer.mixers[1], &layer.norms[1]);
            layer.ff_in.mul(worker, self.hidden, count, self.wide, self.scratch);
            for token in worker.chunks(count, 1).flatten() {
                let (gate, up) = self.wide.get(row(token, 2 * c.ff_width)).split_at(c.ff_width);
                let out = self.inner.get_mut(row(token, c.ff_width));
                out.copy_from_slice(gate);
                vec::swiglu(out, up);
            }
            worker.barrier();
            layer.ff_out.mul(worker, self.inner, count, self.hidden, self.scratch);
            self.write_streams(worker);
            self.add_extra(worker, index, layer);
        }
    }

    /// 한 행이 `cols`개인 half 행렬을 곱한다. 출력을 `part`개씩 스레드에 나눈다.
    ///
    /// `x`와 `out`은 배열과, 그 배열에서 한 토큰이 차지하는 크기다. 토큰마다 앞의 `cols`개를 읽는다.
    unsafe fn dense(
        &self,
        worker: &Worker,
        (weights, cols): (&[u16], usize),
        (x, x_step): (Shared<f32>, usize),
        (out, out_step): (Shared<f32>, usize),
        part: usize,
    ) {
        let rows = weights.len() / cols;
        let parts = rows.div_ceil(part);
        for task in worker.chunks(self.count * parts, 1).flatten() {
            let (token, first) = (task / parts, task % parts * part);
            let (last, start) = (rows.min(first + part), token * out_step);
            // SAFETY: 일마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
            let (x, out) =
                unsafe { (x.get(token * x_step..token * x_step + cols), out.get_mut(start + first..start + last)) };
            vec::dots_f16(x, &weights[first * cols..last * cols], out);
        }
        worker.barrier();
    }

    /// 네 줄을 읽고 쓰는 비율을 정하고, 읽은 값을 정규화해 `hidden`에 쓴다.
    unsafe fn read_streams(&self, worker: &Worker, mixer: &Mixer, norm: &[f32]) {
        let c = self.config;
        let size = STREAMS * c.width;
        // SAFETY: 토큰마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            let weights = (mixer.weights.halves(), size);
            self.dense(worker, weights, (self.streams, size), (self.small, SCORES), SMALL_PART);
            for token in worker.chunks(self.count, 1).flatten() {
                let streams = self.streams.get(row(token, size));
                let ratios = self.ratios.get_mut(row(token, RATIOS));
                mixer.ratios(streams, c.mix_eps, self.small.get_mut(row(token, SCORES)), ratios);
                let read = self.inner.get_mut(row(token, c.width));
                streams::read(ratios, streams, read);
                vec::rms_norm(read, norm, c.eps, self.hidden.get_mut(row(token, c.width)));
            }
        }
        worker.barrier();
    }

    /// 네 줄을 섞고 `hidden`을 더한다.
    unsafe fn write_streams(&self, worker: &Worker) {
        let width = self.config.width;
        for token in worker.chunks(self.count, 1).flatten() {
            // SAFETY: 토큰마다 쓰는 범위가 겹치지 않는다.
            unsafe {
                let streams = self.streams.get_mut(row(token, STREAMS * width));
                streams::write(self.ratios.get(row(token, RATIOS)), self.hidden.get(row(token, width)), streams);
            }
        }
        worker.barrier();
    }

    /// 층마다 넣는 embedding을 네 줄에 더한다.
    unsafe fn add_extra(&self, worker: &Worker, index: usize, layer: &Layer) {
        let (c, width) = (self.config, self.config.width);
        // SAFETY: 토큰마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            for token in worker.chunks(self.count, 1).flatten() {
                // 평균을 내는 1/4은 행렬에 이미 곱해져 있다.
                let streams = self.streams.get(row(token, STREAMS * width));
                vec::weighted_sum(&[1.0; STREAMS], streams, self.hidden.get_mut(row(token, width)));
            }
            worker.barrier();
            layer.extra_gate.mul(worker, self.hidden, self.count, self.inner, self.scratch);
            for token in worker.chunks(self.count, 1).flatten() {
                let gate = self.inner.get_mut(row(token, c.extra_width));
                vec::gelu_tanh(gate);
                let extra = self.extra.get(row(token * c.linear.len() + index, c.extra_width));
                gate.iter_mut().zip(extra).for_each(|(gate, extra)| *gate *= extra);
            }
            worker.barrier();
            layer.extra_out.mul(worker, self.inner, self.count, self.hidden, self.scratch);
            for token in worker.chunks(self.count, 1).flatten() {
                let (hidden, added) = (self.hidden.get(row(token, width)), self.wide.get_mut(row(token, width)));
                vec::rms_norm(hidden, &layer.extra_norm, c.eps, added);
                let streams = self.streams.get_mut(row(token, STREAMS * width));
                streams.chunks_exact_mut(width).for_each(|stream| vec::add(added, stream));
            }
        }
        worker.barrier();
    }

    /// 선형 attention의 query를 `inner`에, 상태를 바꿀 값을 `updates`에 쓴다. `wide`에는 query, key, value, gate가 있다.
    unsafe fn prepare_updates(&self, worker: &Worker, place: usize, kernel: &[f32], tables: [&Table; 2], base: &[f32]) {
        let c = self.config;
        let (heads, width, linear) = (c.linear_heads, c.linear_width, c.linear_size());
        let (inputs, small) = (3 * linear, c.decay_rank + 2 * heads);
        // SAFETY: 토큰마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다. `old_inputs`는 이 단계에서 쓰지 않는다.
        unsafe {
            let [rates, decay] = tables.map(Table::halves);
            self.dense(worker, (rates, c.width), (self.hidden, c.width), (self.small, small), SMALL_PART);
            self.dense(worker, (decay, c.decay_rank), (self.small, small), (self.inner, linear), PART);
            for token in worker.chunks(self.count, 1).flatten() {
                let position = self.past + token;
                let mut mixed = vec![0f32; inputs];
                for (tap, kernel) in kernel.chunks_exact(inputs).enumerate() {
                    // 글의 앞보다 앞인 입력은 0이다.
                    let Some(from) = (position + tap + 1).checked_sub(c.taps) else { continue };
                    let input = match from.checked_sub(self.past) {
                        Some(token) => self.wide.get(token * 4 * linear..token * 4 * linear + inputs),
                        None => self.old_inputs.get(row(place * self.inputs_kept + from % self.inputs_kept, inputs)),
                    };
                    vec::mul_add(input, kernel, &mut mixed);
                }
                vec::silu(&mut mixed);

                let (queries, rest) = mixed.split_at_mut(linear);
                let (keys, values) = rest.split_at_mut(linear);
                let rates = &self.small.get(row(token, small))[c.decay_rank..];
                // `inner`의 값으로 남는 비율을 구해 옮긴 다음 그 자리에 query를 쓴다.
                let inner = self.inner.get_mut(row(token, linear));
                vec::add(base, inner);
                vec::sigmoid(inner);
                inner.iter_mut().for_each(|value| *value *= c.least_decay);
                vec::exp(inner);
                let size = Update::size(width);
                let updates = self.updates.get_mut(row(token, heads * size));
                for (head, update) in updates.chunks_exact_mut(size).enumerate() {
                    let at = row(head, width);
                    set_length(&mut queries[at.clone()], (width as f32).powf(-0.5));
                    set_length(&mut keys[at.clone()], 1.0);
                    // 지우는 비율로 갱신하므로, 쓰는 비율과의 차이는 value에 미리 곱한다.
                    let (erase, write) = (rates[head], rates[heads + head]);
                    let scale = (log_sigmoid(write) - log_sigmoid(erase)).exp();
                    update[..width].copy_from_slice(&keys[at.clone()]);
                    for (out, value) in update[width..2 * width].iter_mut().zip(&values[at.clone()]) {
                        *out = value * scale;
                    }
                    update[2 * width..3 * width].copy_from_slice(&inner[at]);
                    update[3 * width] = 1.0 / (1.0 + (-erase).exp());
                }
                inner.copy_from_slice(queries);
            }
        }
        worker.barrier();
    }

    /// head마다 상태를 토큰의 차례대로 바꾸면서, `inner`의 query로 읽은 값을 정규화하고 gate를 곱해 그 자리에 쓴다.
    unsafe fn follow_updates(&self, worker: &Worker, place: usize, norm: &[f32]) {
        let c = self.config;
        let (heads, width, linear) = (c.linear_heads, c.linear_width, c.linear_size());
        let size = Update::size(width);
        for head in worker.chunks(heads, 1).flatten() {
            let state = row(place * heads + head, width * width);
            // SAFETY: head마다 쓰는 범위가 겹치지 않는다. `old_updates`는 이 단계에서 쓰지 않는다.
            unsafe {
                let (live, base) = (self.live.get_mut(state.clone()), self.base.get_mut(state));
                let update = |token: usize| {
                    let (updates, line) = match token.checked_sub(self.past) {
                        Some(token) => (&self.updates, token),
                        None => (&self.old_updates, place * REWIND + token % REWIND),
                    };
                    Update::of(updates.get(row(line * heads + head, size)), width)
                };
                if self.is_stale {
                    live.copy_from_slice(base);
                    (self.base_len..self.past).for_each(|token| update(token).apply(live));
                }
                if self.next_base < self.past {
                    (self.base_len..self.next_base).for_each(|token| update(token).apply(base));
                }
                let mut read = vec![0f32; width];
                for token in 0..self.count {
                    if self.past + token == self.next_base {
                        base.copy_from_slice(live);
                    }
                    let at = token * linear + head * width;
                    let query = self.inner.get_mut(at..at + width);
                    update(self.past + token).apply_and_read(live, query, &mut read);
                    vec::rms_norm(&read, norm, c.eps, query);
                    let gate = (token * 4 + 3) * linear + head * width;
                    vec::glu(query, self.wide.get_mut(gate..gate + width));
                }
            }
        }
        worker.barrier();
    }

    /// 다음 토큰과 되돌리기에 쓸 합성곱의 입력과 갱신을 남긴다.
    unsafe fn keep_inputs(&self, worker: &Worker, place: usize) {
        let c = self.config;
        let (linear, updates) = (c.linear_size(), c.linear_heads * Update::size(c.linear_width));
        for token in worker.chunks(self.count, 1).flatten() {
            let (position, left) = (self.past + token, self.count - token);
            // SAFETY: 남기는 줄의 수만큼만 쓰므로 토큰마다 쓰는 줄이 다르다.
            unsafe {
                if left <= self.inputs_kept {
                    let line = place * self.inputs_kept + position % self.inputs_kept;
                    let from = self.wide.get(token * 4 * linear..(token * 4 + 3) * linear);
                    self.old_inputs.get_mut(row(line, 3 * linear)).copy_from_slice(from);
                }
                if left <= REWIND {
                    let line = place * REWIND + position % REWIND;
                    self.old_updates.get_mut(row(line, updates)).copy_from_slice(self.updates.get(row(token, updates)));
                }
            }
        }
        worker.barrier();
    }

    /// 압축한 query를 정규화해 `small`에, 압축한 key를 정규화해 `keys`에 쓴다.
    unsafe fn compress(&self, worker: &Worker, place: usize, norms: [&[f32]; 2]) {
        let c = self.config;
        let (kept, rows) = (c.kept_width(), c.query_rank + c.kept_width() + c.heads * c.head_width);
        for token in worker.chunks(self.count, 1).flatten() {
            // SAFETY: 토큰마다 쓰는 범위가 겹치지 않는다.
            unsafe {
                let (query, rest) = self.wide.get(row(token, rows)).split_at(c.query_rank);
                let (key, shared) = rest[..kept].split_at(c.key_rank);
                vec::rms_norm(query, norms[0], c.latent_eps, self.small.get_mut(row(token, c.query_rank)));
                let mut normalized = vec![0f32; c.key_rank];
                vec::rms_norm(key, norms[1], c.latent_eps, &mut normalized);
                let line = place * self.room + self.past + token;
                let (out, out_shared) = self.keys.get_mut(row(line, kept)).split_at_mut(c.key_rank);
                vec::narrow(&normalized, out);
                vec::narrow(shared, out_shared);
            }
        }
        worker.barrier();
    }

    /// `inner`의 query로 앞의 토큰을 읽어, gate를 곱한 값을 `wide`의 앞에서부터 쓴다.
    ///
    /// 토큰마다 key와 value를 풀어 두는 대신, query를 압축한 공간으로 옮겨 비율을 구하고 압축한 value를 그 비율로 더한 다음
    /// 한 번만 푼다. 계산은 같고, 토큰마다 남겨 두는 값이 head의 수와 상관없이 `kept_width`개다.
    unsafe fn attend(&self, worker: &Worker, place: usize, pull: &[u16], value: &[u16]) {
        let c = self.config;
        let (hd, kept) = (c.head_width, c.kept_width());
        let (query_width, spare) = (hd + c.shared_width, self.room + 2 * kept);
        let (out_size, rows) = (c.heads * hd, c.query_rank + kept + c.heads * hd);
        let scale = (query_width as f32).powf(-0.5);
        for task in worker.chunks(self.count * c.heads, 1).flatten() {
            let (token, head) = (task / c.heads, task % c.heads);
            let seen = self.past + token + 1;
            // SAFETY: 토큰과 head마다, 그리고 스레드마다 쓰는 범위가 겹치지 않는다.
            unsafe {
                let query = self.inner.get_mut(row(task, query_width));
                let (weights, rest) = self.weights.get_mut(row(worker.index, spare)).split_at_mut(self.room);
                let (moved, read) = rest.split_at_mut(kept);
                let weights = &mut weights[..seen];
                let matrix = row(head, c.key_rank * hd);
                vec::dots_f16(&query[..hd], &pull[matrix.clone()], &mut moved[..c.key_rank]);
                moved[c.key_rank..].copy_from_slice(&query[hd..]);
                let first = place * self.room;
                let keys = self.keys.get(first * kept..(first + seen) * kept);
                vec::dots_f16(moved, keys, weights);
                vec::softmax(weights, scale);
                vec::weighted_sum_f16(weights, keys, read);
                vec::dots_f16(&read[..c.key_rank], &value[matrix], &mut query[..hd]);
            }
        }
        worker.barrier();
        // 앞의 토큰부터 스레드 하나가 옮긴다. 출력이 원래의 줄보다 짧아서 아직 읽지 않은 gate를 덮어쓰지 않는다.
        for _ in worker.chunks(1, 1) {
            for token in 0..self.count {
                // SAFETY: 이 단계는 스레드 하나만 한다.
                unsafe {
                    let mut gate = self.wide.get(row(token, rows))[rows - out_size..].to_vec();
                    vec::sigmoid(&mut gate);
                    let out = self.wide.get_mut(row(token, out_size));
                    for (head, (out, gate)) in out.chunks_exact_mut(hd).zip(gate.chunks_exact(hd)).enumerate() {
                        let read = self.inner.get(row(token * c.heads + head, query_width));
                        out.iter_mut().zip(gate).zip(read).for_each(|((out, gate), read)| *out = gate * read);
                    }
                }
            }
        }
        worker.barrier();
    }
}
