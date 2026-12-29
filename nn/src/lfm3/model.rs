//! LFM3의 가중치와 계산.

use super::config::{Config, Kind};
use crate::{
    Result,
    attention::{MAX_HEAD_WIDTH, Rope, attend, turn},
    decoder::{Head, grow, size},
    generate::{Insert, Model},
    gguf::Gguf,
    kernels::{Matrix, Pool, Shared, Worker, depthwise_conv1d, vec},
    prefix::Saved,
    state::{BATCH, Cache, Part, REWIND, State},
};

struct Layer {
    mixer: Mixer,
    /// mixer의 앞과 뒤, feed-forward의 앞과 뒤에 있는 정규화.
    norms: [Vec<f32>; 4],
    /// gate와 up을 이어 붙인 행렬.
    ff_in: Matrix,
    ff_out: Matrix,
}

/// 앞의 토큰을 읽는 부분. `place`는 같은 종류의 층 가운데 몇 번째인지다.
enum Mixer {
    Conv {
        place: usize,
        /// 입력에 곱하는 gate, 출력에 곱하는 gate, 입력을 이어 붙인 행렬.
        input: Matrix,
        /// `[앞에서부터의 자리][width]`
        kernel: Vec<f32>,
        output: Matrix,
    },
    Attention {
        place: usize,
        kind: Kind,
        /// query, key, value, head마다의 gate를 이어 붙인 행렬.
        input: Matrix,
        query_norm: Vec<f32>,
        key_norm: Vec<f32>,
        output: Matrix,
    },
}

impl Mixer {
    fn matrices(&self) -> [&Matrix; 2] {
        match self {
            Self::Conv { input, output, .. } | Self::Attention { input, output, .. } => [input, output],
        }
    }
}

#[derive(Default)]
struct Buffers {
    /// `[토큰][width]`
    state: Vec<f32>,
    /// `[토큰][width]`
    hidden: Vec<f32>,
    /// 가장 넓은 행렬곱의 출력. `[토큰][출력]`
    wide: Vec<f32>,
    /// mixer와 feed-forward의 중간값. `[토큰][heads * head_width나 ff_width]`
    inner: Vec<f32>,
    logits: Vec<f32>,
    scratch: Vec<u8>,
    /// attention 비율. `[스레드][key의 수]`
    weights: Vec<f32>,
    best: Vec<u32>,
}

pub struct Lfm3 {
    config: Config,
    embedding: Matrix,
    layers: Vec<Layer>,
    norm: Vec<f32>,
    /// `Full`과 `Window` 층의 회전. `[위치][head_width / 2]`
    turns: [Vec<(f32, f32)>; 2],
    ropes: [Rope; 2],
    state: State,
    buffers: Buffers,
}

impl Lfm3 {
    pub fn load(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Self> {
        let c = config.clone();
        let (width, heads, kv_heads) = (c.width, c.heads * c.head_width, c.kv_heads * c.head_width);
        let mut pack = |cols: usize, parts: &[(usize, String)]| gguf.matrix(pool, cols, parts);
        let layers = c.layers.iter().zip(c.places()).enumerate().map(|(index, (&kind, place))| {
            let name = |part: &str| format!("blk.{index}.{part}.weight");
            let floats = |part: &str, len: usize| Ok::<_, crate::Error>(gguf.floats(&name(part), &[len])?.to_vec());
            let mixer = if kind == Kind::Conv {
                let taps = gguf.floats(&name("shortconv.conv"), &[c.taps, width])?;
                Mixer::Conv {
                    place,
                    input: pack(width, &[(3 * width, name("shortconv.in_proj"))])?,
                    kernel: (0..c.taps).flat_map(|tap| taps[tap..].iter().step_by(c.taps).copied()).collect(),
                    output: pack(width, &[(width, name("shortconv.out_proj"))])?,
                }
            } else {
                let parts = [("attn_q", heads), ("attn_k", kv_heads), ("attn_v", kv_heads), ("attn_gate", c.heads)];
                Mixer::Attention {
                    place,
                    kind,
                    input: pack(width, &parts.map(|(part, rows)| (rows, name(part))))?,
                    query_norm: floats("attn_q_norm", c.head_width)?,
                    key_norm: floats("attn_k_norm", c.head_width)?,
                    output: pack(heads, &[(width, name("attn_output"))])?,
                }
            };
            Ok(Layer {
                mixer,
                norms: [
                    floats("attn_norm", width)?,
                    floats("post_attention_norm", width)?,
                    floats("ffn_norm", width)?,
                    floats("post_ffw_norm", width)?,
                ],
                ff_in: pack(width, &[(c.ff_width, name("ffn_gate")), (c.ff_width, name("ffn_up"))])?,
                ff_out: pack(c.ff_width, &[(width, name("ffn_down"))])?,
            })
        });
        let layers = layers.collect::<Result<Vec<_>>>()?;
        let factors = gguf.floats("rope_freqs.weight", &[c.head_width / 2])?;
        Ok(Self {
            embedding: pack(width, &[(c.vocab, "token_embd.weight".to_owned())])?,
            norm: gguf.floats("output_norm.weight", &[width])?.to_vec(),
            layers,
            turns: Default::default(),
            // 파일의 값은 `Full` 층에만 쓴다. 뒤의 절반이 아주 커서 앞의 절반만 회전한다.
            ropes: [Rope::new(c.full_theta, c.head_width).slowed(factors), Rope::new(c.window_theta, c.head_width)],
            state: state(&c),
            buffers: Buffers::default(),
            config: c,
        })
    }

    /// 토큰 한 묶음을 계산해 결과를 `best`에 더한다. `offset`은 `insert`의 자리를 셀 때 이 묶음이 시작하는 자리다.
    fn step(
        &mut self,
        pool: &mut Pool,
        tokens: &[u32],
        insert: Option<Insert>,
        offset: usize,
        from: usize,
        best: &mut Vec<u32>,
    ) {
        let c = &self.config;
        let count = tokens.len();
        self.state.reserve(count);
        for (turns, rope) in self.turns.iter_mut().zip(&self.ropes) {
            if turns.len() < self.state.room * c.head_width / 2 {
                *turns = rope.turns(self.state.room);
            }
        }
        let wanted = count.saturating_sub(from);
        let found = best.len();
        best.resize(found + wanted, 0);

        let matrices = || self.layers.iter().flat_map(|l| l.mixer.matrices().into_iter().chain([&l.ff_in, &l.ff_out]));
        let head = Head { embedding: &self.embedding, norm: &self.norm, eps: c.eps, shortlist: None };
        let b = &mut self.buffers;
        grow(&mut b.state, count * c.width);
        grow(&mut b.hidden, count * c.width);
        grow(&mut b.wide, count * matrices().map(Matrix::rows).max().unwrap_or(0));
        grow(&mut b.inner, count * c.ff_width.max(c.heads * c.head_width).max(c.width));
        grow(&mut b.logits, head.scores(wanted));
        grow(&mut b.weights, pool.threads() * self.state.room);
        let scratch = matrices().chain([&self.embedding]).map(|matrix| matrix.scratch(count)).max();
        grow(&mut b.scratch, scratch.unwrap_or(0));

        let pass = Pass {
            config: c,
            count,
            past: self.state.len,
            turns: &self.turns,
            state: Shared::new(&mut b.state),
            hidden: Shared::new(&mut b.hidden),
            wide: Shared::new(&mut b.wide),
            inner: Shared::new(&mut b.inner),
            weights: Shared::new(&mut b.weights),
            scratch: Shared::new(&mut b.scratch),
            caches: self.state.caches(),
            keys: [Shared::new(&mut self.state.keys), Shared::new(&mut self.state.recent_keys.data)],
            values: [Shared::new(&mut self.state.values), Shared::new(&mut self.state.recent_values.data)],
            conv: self.state.inputs.row(0, self.state.extra),
            conv_rows: self.state.inputs.rows(),
            inputs: Shared::new(&mut self.state.inputs.data),
        };
        let (logits, best) = (Shared::new(&mut b.logits), Shared::new(&mut best[found..]));
        let layers = &self.layers;
        pool.run(&|worker| {
            // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 토큰마다 쓰는 범위는 겹치지 않는다.
            unsafe {
                for index in worker.chunks(count, 1).flatten() {
                    let state = pass.state.get_mut(row(index, c.width));
                    match insert.and_then(|insert| insert.row(offset + index, c.width)) {
                        Some(row) => state.copy_from_slice(row),
                        None => head.embedding.row(tokens[index] as usize, state),
                    }
                }
                worker.barrier();
                for layer in layers {
                    pass.layer(worker, layer);
                }
                head.choose(worker, pass.state, from, pass.hidden, logits, best, pass.scratch);
            }
        });
        self.state.push(count);
    }
}

impl Model for Lfm3 {
    fn advance(&mut self, pool: &mut Pool, tokens: &[u32], insert: Option<Insert>, from: usize) -> &[u32] {
        assert!(self.state.len + tokens.len() <= self.config.max_tokens, "too many tokens");
        let mut best = std::mem::take(&mut self.buffers.best);
        best.clear();
        for (index, part) in tokens.chunks(BATCH).enumerate() {
            self.step(pool, part, insert, index * BATCH, from.saturating_sub(index * BATCH), &mut best);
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

    fn save_state(&self, out: &mut Vec<u8>) {
        self.state.save(out);
    }

    fn load_state(&mut self, len: usize, saved: &mut Saved) -> Option<()> {
        self.state.load(len, saved)
    }

    fn trim(&mut self) {
        self.buffers = Buffers::default();
        self.turns = Default::default();
        self.state.clear();
    }

    fn memory(&self) -> Vec<(&'static str, usize)> {
        let layer = |layer: &Layer| {
            let [input, output] = layer.mixer.matrices();
            [input, output, &layer.ff_in, &layer.ff_out].map(size).iter().sum::<usize>()
        };
        let b = &self.buffers;
        let floats = [&b.state, &b.hidden, &b.wide, &b.inner, &b.logits, &b.weights].map(|v| size_of_val(&v[..]));
        vec![
            ("language model: layers", self.layers.iter().map(layer).sum()),
            ("language model: embedding", size(&self.embedding)),
            ("language model: state", self.state.bytes()),
            ("language model: buffers", floats.iter().sum::<usize>() + b.scratch.len()),
        ]
    }
}

/// 층의 종류마다 남길 값의 모양.
fn state(c: &Config) -> State {
    let parts = |kind: Kind| c.layers.iter().filter(|&&layer| layer == kind).count();
    State::new(
        Part { count: parts(Kind::Full) * c.kv_heads, width: c.head_width },
        Part { count: parts(Kind::Window) * c.kv_heads, width: c.head_width },
        c.window,
        Part { count: parts(Kind::Conv), width: c.width },
        c.taps,
        c.max_tokens,
    )
}

fn row(index: usize, width: usize) -> std::ops::Range<usize> {
    index * width..(index + 1) * width
}

/// 모델을 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
struct Pass<'a> {
    config: &'a Config,
    count: usize,
    past: usize,
    turns: &'a [Vec<(f32, f32)>; 2],
    state: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    inner: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    scratch: Shared<'a, u8>,
    /// `Full`과 `Window` 층의 key와 value.
    caches: [Cache; 2],
    keys: [Shared<'a, u16>; 2],
    values: [Shared<'a, u16>; 2],
    /// 합성곱의 첫 층에서 지금 토큰의 입력을 쓸 줄과, 층 하나가 차지하는 줄의 수.
    conv: usize,
    conv_rows: usize,
    inputs: Shared<'a, f32>,
}

/// # Safety
/// 아래의 함수는 모두, 모든 스레드가 같은 순서로 부르고 [`Pass`]의 배열을 쓰는 다른 코드가 없어야 한다.
impl Pass<'_> {
    unsafe fn layer(&self, worker: &Worker, layer: &Layer) {
        let c = self.config;
        // SAFETY: 토큰마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            self.normalize(worker, &layer.norms[0]);
            match &layer.mixer {
                Mixer::Conv { place, input, kernel, output } => {
                    self.convolve(worker, *place, input, kernel);
                    output.mul(worker, self.inner, self.count, self.hidden, self.scratch);
                }
                Mixer::Attention { place, kind, input, query_norm, key_norm, output } => {
                    self.attention(worker, *place, *kind, input, [query_norm, key_norm]);
                    output.mul(worker, self.inner, self.count, self.hidden, self.scratch);
                }
            }
            self.accumulate(worker, &layer.norms[1]);

            self.normalize(worker, &layer.norms[2]);
            layer.ff_in.mul(worker, self.hidden, self.count, self.wide, self.scratch);
            for token in worker.chunks(self.count, 1).flatten() {
                let (gate, up) = self.wide.get(row(token, 2 * c.ff_width)).split_at(c.ff_width);
                let out = self.inner.get_mut(row(token, c.ff_width));
                out.copy_from_slice(gate);
                vec::swiglu(out, up);
            }
            worker.barrier();
            layer.ff_out.mul(worker, self.inner, self.count, self.hidden, self.scratch);
            self.accumulate(worker, &layer.norms[3]);
        }
    }

    /// `hidden`에 정규화한 `state`를 쓴다.
    unsafe fn normalize(&self, worker: &Worker, norm: &[f32]) {
        for token in worker.chunks(self.count, 1).flatten() {
            let at = row(token, self.config.width);
            // SAFETY: 토큰마다 쓰는 범위가 겹치지 않는다.
            let (state, hidden) = unsafe { (self.state.get(at.clone()), self.hidden.get_mut(at)) };
            vec::rms_norm(state, norm, self.config.eps, hidden);
        }
        worker.barrier();
    }

    /// `state`에 정규화한 `hidden`을 더한다.
    unsafe fn accumulate(&self, worker: &Worker, norm: &[f32]) {
        for token in worker.chunks(self.count, 1).flatten() {
            let at = row(token, self.config.width);
            // SAFETY: 토큰마다 쓰는 범위가 겹치지 않는다. `wide`의 값은 이미 다 읽었다.
            let (state, hidden, normalized) =
                unsafe { (self.state.get_mut(at.clone()), self.hidden.get(at.clone()), self.wide.get_mut(at)) };
            vec::rms_norm(hidden, norm, self.config.eps, normalized);
            vec::add(normalized, state);
        }
        worker.barrier();
    }

    /// `hidden`을 읽어 `inner`에 쓴다.
    unsafe fn convolve(&self, worker: &Worker, place: usize, input: &Matrix, kernel: &[f32]) {
        let (c, width) = (self.config, self.config.width);
        let layer = place * self.conv_rows + self.conv;
        // SAFETY: 토큰마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            input.mul(worker, self.hidden, self.count, self.wide, self.scratch);
            for token in worker.chunks(self.count, 1).flatten() {
                let (gate, values) = self.wide.get(row(token, 3 * width)).split_at(width);
                let out = self.inputs.get_mut(row(layer + token, width));
                out.iter_mut().zip(gate).zip(&values[width..]).for_each(|((out, gate), value)| *out = gate * value);
            }
            worker.barrier();
            let read = self.inputs.part((layer + 1 - c.taps) * width..(layer + self.count) * width);
            depthwise_conv1d(worker, read, kernel, width, 0, self.inner.part(0..self.count * width));
            for token in worker.chunks(self.count, 1).flatten() {
                let gate = &self.wide.get(row(token, 3 * width))[width..2 * width];
                self.inner.get_mut(row(token, width)).iter_mut().zip(gate).for_each(|(out, gate)| *out *= gate);
            }
        }
        worker.barrier();
    }

    /// `hidden`을 읽어 `inner`에 쓴다.
    unsafe fn attention(&self, worker: &Worker, place: usize, kind: Kind, input: &Matrix, norms: [&Vec<f32>; 2]) {
        let c = self.config;
        let (hd, which) = (c.head_width, usize::from(kind == Kind::Window));
        let (turns, cache) = (&self.turns[which], &self.caches[which]);
        let (all_keys, all_values) = (self.keys[which], self.values[which]);
        // 지금 토큰의 key와 value를 쓸 줄.
        let place = |head: usize| (place * c.kv_heads + head) * cache.rows + cache.next;
        // SAFETY: 토큰이나 (토큰, head)마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            input.mul(worker, self.hidden, self.count, self.wide, self.scratch);
            for token in worker.chunks(self.count, 1).flatten() {
                let position = self.past + token;
                let turns = &turns[row(position, hd / 2)];
                let values = self.wide.get_mut(row(token, input.rows()));
                let (queries, values) = values.split_at_mut(c.heads * hd);
                let (keys, values) = values.split_at_mut(c.kv_heads * hd);
                let (values, gates) = values.split_at_mut(c.kv_heads * hd);
                vec::sigmoid(gates);
                let mut turned = [0.0; MAX_HEAD_WIDTH];
                let turned = &mut turned[..hd];
                for query in queries.chunks_exact_mut(hd) {
                    vec::rms_norm(query, norms[0], c.eps, turned);
                    turn(turned, turns);
                    query.copy_from_slice(turned);
                }
                for (head, (key, value)) in keys.chunks_exact(hd).zip(values.chunks_exact(hd)).enumerate() {
                    let at = row(place(head) + token, hd);
                    vec::rms_norm(key, norms[1], c.eps, turned);
                    turn(turned, turns);
                    vec::narrow(turned, all_keys.get_mut(at.clone()));
                    vec::narrow(value, all_values.get_mut(at));
                }
            }
            worker.barrier();
            for task in worker.chunks(self.count * c.heads, 1).flatten() {
                let (token, head) = (task / c.heads, task % c.heads);
                let end = place(head / (c.heads / c.kv_heads)) + token + 1;
                let count = (self.past + token + 1).min(cache.reach);
                let seen = (end - count) * hd..end * hd;
                let values = self.wide.get(row(token, input.rows()));
                let gate = values[(c.heads + 2 * c.kv_heads) * hd + head];
                let weights = worker.index * (self.weights.len() / worker.count());
                let out = self.inner.get_mut(row(task, hd));
                attend(
                    &values[row(head, hd)],
                    all_keys.get(seen.clone()),
                    all_values.get(seen),
                    1.0 / (hd as f32).sqrt(),
                    self.weights.get_mut(weights..weights + count),
                    out,
                );
                out.iter_mut().for_each(|out| *out *= gate);
            }
        }
        worker.barrier();
    }
}
