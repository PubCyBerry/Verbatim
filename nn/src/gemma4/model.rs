//! Gemma 4의 가중치와 계산.

use std::ops::Range;

use super::config::{Config, Reads};
use crate::{
    Result,
    attention::{MAX_HEAD_WIDTH, Rope, attend, turn},
    decoder::{Head, grow, size},
    generate::{Insert, Model, SCORED},
    gguf::{Gguf, Table},
    kernels::{Matrix, Pool, Shared, Worker, vec},
    prefix::Saved,
    state::{BATCH, Cache, Part, REWIND, State},
};

struct Layer {
    reads: Reads,
    ff_width: usize,
    /// query를 만드는 행렬. key와 value를 직접 만드는 층이면 그 행렬을 이어 붙였다.
    attention_in: Matrix,
    query_norm: Vec<f32>,
    key_norm: Vec<f32>,
    attention_out: Matrix,
    /// attention의 앞과 뒤, feed-forward의 앞과 뒤, 층마다의 embedding을 더하기 전의 정규화.
    norms: [Vec<f32>; 5],
    /// gate와 up을 이어 붙인 행렬.
    ff_in: Matrix,
    ff_out: Matrix,
    side_in: Matrix,
    side_out: Matrix,
    /// 층의 출력에 곱하는 값.
    scale: f32,
}

impl Layer {
    fn matrices(&self) -> [&Matrix; 6] {
        [&self.attention_in, &self.attention_out, &self.ff_in, &self.ff_out, &self.side_in, &self.side_out]
    }
}

/// 토큰마다, 층마다 따로 더하는 값을 만드는 것.
struct Side {
    /// `[토큰][층][side]`. 파일의 절반이 넘어서 메모리에 다시 놓지 않는다.
    table: Table,
    /// 토큰의 embedding에서 `[층][side]`를 만드는 행렬.
    project: Matrix,
    norm: Vec<f32>,
}

#[derive(Default)]
struct Buffers {
    /// `[토큰][width]`
    state: Vec<f32>,
    /// `[토큰][width]`
    hidden: Vec<f32>,
    /// 가장 넓은 행렬곱의 출력. `[토큰][출력]`
    wide: Vec<f32>,
    /// attention과 feed-forward의 중간값. `[토큰][heads * head_width나 ff_width]`
    inner: Vec<f32>,
    /// `[토큰][층][side]`
    side: Vec<f32>,
    logits: Vec<f32>,
    scratch: Vec<u8>,
    /// attention 비율. `[스레드][key의 수]`
    weights: Vec<f32>,
    best: Vec<u32>,
}

pub struct Gemma4 {
    config: Config,
    embedding: Matrix,
    side: Side,
    layers: Vec<Layer>,
    norm: Vec<f32>,
    /// 모든 토큰을 읽는 층과 창만 읽는 층의 회전. `[위치][head_width / 2]`
    turns: [Vec<(f32, f32)>; 2],
    ropes: [Rope; 2],
    /// value를 정규화할 때 쓰는 1.
    ones: Vec<f32>,
    state: State,
    buffers: Buffers,
}

impl Gemma4 {
    pub fn load(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Self> {
        let c = config.clone();
        let width = c.width;
        let mut pack = |cols: usize, parts: &[(usize, String)]| gguf.matrix(pool, cols, parts);
        let layers = c.layers.iter().zip(&c.ff_widths).enumerate().map(|(index, (&reads, &ff_width))| {
            let name = |part: &str| format!("blk.{index}.{part}.weight");
            let floats = |part: &str, len: usize| Ok::<_, crate::Error>(gguf.floats(&name(part), &[len])?.to_vec());
            let hd = c.head_widths[usize::from(reads.window)];
            let parts = [("attn_q", c.heads), ("attn_k", c.kv_heads), ("attn_v", c.kv_heads)];
            let parts = parts.map(|(part, heads)| (heads * hd, name(part)));
            Ok(Layer {
                reads,
                ff_width,
                attention_in: pack(width, if reads.own { &parts } else { &parts[..1] })?,
                query_norm: floats("attn_q_norm", hd)?,
                key_norm: if reads.own { floats("attn_k_norm", hd)? } else { Vec::new() },
                attention_out: pack(c.heads * hd, &[(width, name("attn_output"))])?,
                norms: [
                    floats("attn_norm", width)?,
                    floats("post_attention_norm", width)?,
                    floats("ffn_norm", width)?,
                    floats("post_ffw_norm", width)?,
                    floats("post_norm", width)?,
                ],
                ff_in: pack(width, &[(ff_width, name("ffn_gate")), (ff_width, name("ffn_up"))])?,
                ff_out: pack(ff_width, &[(width, name("ffn_down"))])?,
                side_in: pack(width, &[(c.side, name("inp_gate"))])?,
                side_out: pack(c.side, &[(width, name("proj"))])?,
                scale: floats("layer_output_scale", 1)?[0],
            })
        });
        let layers = layers.collect::<Result<Vec<_>>>()?;
        let sides = c.layers.len() * c.side;
        let side = Side {
            table: gguf.grid_table("per_layer_token_embd.weight", &[sides, c.vocab])?,
            project: pack(width, &[(sides, "per_layer_model_proj.weight".to_owned())])?,
            norm: gguf.floats("per_layer_proj_norm.weight", &[c.side])?.to_vec(),
        };
        // 두 embedding은 6비트로 저장돼 있지만, 배포한 곳에서 4비트로 학습한 값이다. 원본과의 오차는 6비트보다 옮긴 것이 작다.
        let embedding = gguf.grid_matrix(pool, width, &[(c.vocab, "token_embd.weight".to_owned())])?;
        let kept = |window: bool| {
            let owners = c.layers.iter().filter(|layer| layer.own && layer.window == window).count();
            Part { count: owners * c.kv_heads, width: c.head_widths[usize::from(window)] }
        };
        let [full, window] = [0, 1].map(|kind| Rope::new(c.thetas[kind], c.head_widths[kind]));
        Ok(Self {
            embedding,
            norm: gguf.floats("output_norm.weight", &[width])?.to_vec(),
            side,
            layers,
            turns: Default::default(),
            // 파일의 값은 모든 토큰을 읽는 층에만 쓴다. 뒤의 값이 아주 커서 앞의 일부만 회전한다.
            ropes: [full.slowed(gguf.floats("rope_freqs.weight", &[c.head_widths[0] / 2])?), window],
            ones: vec![1.0; MAX_HEAD_WIDTH],
            state: State::new(kept(false), kept(true), c.window, Part { count: 0, width: 1 }, 1, c.max_tokens),
            buffers: Buffers::default(),
            config: c,
        })
    }

    /// 토큰 한 묶음을 계산해 `from`번째부터의 결과를 `best`에 더한다.
    fn step(&mut self, pool: &mut Pool, tokens: &[u32], from: usize, best: &mut Vec<u32>) {
        let c = &self.config;
        let count = tokens.len();
        self.state.reserve(count);
        for ((turns, rope), hd) in self.turns.iter_mut().zip(&self.ropes).zip(c.head_widths) {
            if turns.len() < self.state.room * hd / 2 {
                *turns = rope.turns(self.state.room);
            }
        }
        let skip = from.min(count);
        let wanted = count - skip;
        let found = best.len();
        best.resize(found + wanted, 0);

        let matrices = || self.layers.iter().flat_map(Layer::matrices).chain([&self.side.project]);
        let head = Head { embedding: &self.embedding, norm: &self.norm, eps: c.eps, shortlist: None };
        let sides = c.layers.len() * c.side;
        let b = &mut self.buffers;
        grow(&mut b.state, count * c.width);
        grow(&mut b.hidden, count * c.width);
        grow(&mut b.wide, count * matrices().map(Matrix::rows).max().unwrap_or(0));
        grow(&mut b.inner, count * matrices().map(Matrix::cols).max().unwrap_or(0));
        grow(&mut b.side, count * sides);
        grow(&mut b.logits, head.scores(wanted));
        grow(&mut b.weights, pool.threads() * self.state.most_keys());
        let scratch = matrices().chain([&self.embedding]).map(|matrix| matrix.scratch(count)).max();
        grow(&mut b.scratch, scratch.unwrap_or(0));

        let pass = Pass {
            config: c,
            count,
            past: self.state.len,
            turns: &self.turns,
            ones: &self.ones,
            state: Shared::new(&mut b.state),
            hidden: Shared::new(&mut b.hidden),
            wide: Shared::new(&mut b.wide),
            inner: Shared::new(&mut b.inner),
            side: Shared::new(&mut b.side),
            weights: Shared::new(&mut b.weights),
            scratch: Shared::new(&mut b.scratch),
            caches: self.state.caches(),
            keys: [Shared::new(&mut self.state.keys), Shared::new(&mut self.state.recent_keys.data)],
            values: [Shared::new(&mut self.state.values), Shared::new(&mut self.state.recent_values.data)],
        };
        let (logits, best) = (Shared::new(&mut b.logits), Shared::new(&mut best[found..]));
        let (own, reading) = self.layers.split_at(c.own_layers());
        let (side, rest) = (&self.side, pass.after(skip));
        pool.run(&|worker| {
            // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 토큰마다 쓰는 범위는 겹치지 않는다.
            unsafe {
                pass.embed(worker, head.embedding, side, tokens);
                for (index, layer) in own.iter().enumerate() {
                    pass.layer(worker, layer, index);
                }
                // 뒤의 층은 다음 토큰에 남기는 것이 없으므로 점수를 낼 토큰만 계산한다.
                if wanted == 0 {
                    return;
                }
                for (index, layer) in reading.iter().enumerate() {
                    rest.layer(worker, layer, own.len() + index);
                }
                head.choose(worker, rest.state, 0, rest.hidden, logits, best, rest.scratch);
                // 순서가 바뀌지 않으므로 고른 토큰은 그대로다.
                let kept = (wanted - 1) % SCORED + 1;
                let scores = kept * c.vocab;
                for part in worker.chunks(scores.div_ceil(PART), 1).flatten() {
                    let logits = logits.get_mut(part * PART..scores.min((part + 1) * PART));
                    logits.iter_mut().for_each(|x| *x /= c.cap);
                    vec::tanh(logits);
                    logits.iter_mut().for_each(|x| *x *= c.cap);
                }
                worker.barrier();
            }
        });
        self.state.push(count);
    }
}

/// 점수의 범위를 줄일 때 한 번에 계산하는 수.
const PART: usize = 4096;

impl Model for Gemma4 {
    /// 글이 아닌 입력은 받지 않는다.
    fn advance(&mut self, pool: &mut Pool, tokens: &[u32], insert: Option<Insert>, from: usize) -> &[u32] {
        assert!(insert.is_none(), "this model reads only text");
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
        &self.buffers.logits[row(index, self.config.vocab)]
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
        let b = &self.buffers;
        let floats =
            [&b.state, &b.hidden, &b.wide, &b.inner, &b.side, &b.logits, &b.weights].map(|v| size_of_val(&v[..]));
        let layers = self.layers.iter().flat_map(Layer::matrices).chain([&self.side.project]);
        vec![
            ("language model: layers", layers.map(size).sum()),
            ("language model: embedding", size(&self.embedding)),
            ("language model: state", self.state.bytes()),
            ("language model: buffers", floats.iter().sum::<usize>() + b.scratch.len()),
        ]
    }
}

fn row(index: usize, width: usize) -> Range<usize> {
    index * width..(index + 1) * width
}

/// 모델을 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
#[derive(Clone, Copy)]
struct Pass<'a> {
    config: &'a Config,
    count: usize,
    past: usize,
    turns: &'a [Vec<(f32, f32)>; 2],
    ones: &'a [f32],
    state: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    inner: Shared<'a, f32>,
    side: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    scratch: Shared<'a, u8>,
    /// 모든 토큰을 읽는 층과 창만 읽는 층의 key와 value.
    caches: [Cache; 2],
    keys: [Shared<'a, u16>; 2],
    values: [Shared<'a, u16>; 2],
}

/// # Safety
/// 아래의 unsafe 함수는 모두, 모든 스레드가 같은 순서로 부르고 [`Pass`]의 배열을 쓰는 다른 코드가 없어야 한다.
impl Pass<'_> {
    /// 앞의 토큰 `skip`개를 뺀 나머지만 계산하는 것.
    fn after(&self, skip: usize) -> Self {
        let sides = self.config.layers.len() * self.config.side;
        // SAFETY: 두 Pass를 함께 쓰지 않는다.
        let (state, side) = unsafe {
            (self.state.part(skip * self.config.width..self.state.len()), self.side.part(skip * sides..self.side.len()))
        };
        let caches = self.caches.map(|cache| Cache { next: cache.next + skip, ..cache });
        Self { count: self.count - skip, past: self.past + skip, state, side, caches, ..*self }
    }

    /// `state`에 토큰의 embedding을, `side`에 층마다 더할 값을 쓴다.
    unsafe fn embed(&self, worker: &Worker, embedding: &Matrix, side: &Side, tokens: &[u32]) {
        let c = self.config;
        let sides = c.layers.len() * c.side;
        let scale = |values: &mut [f32], scale: f32| values.iter_mut().for_each(|value| *value *= scale);
        // SAFETY: 토큰마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            for index in worker.chunks(self.count, 1).flatten() {
                let state = self.state.get_mut(row(index, c.width));
                embedding.row(tokens[index] as usize, state);
                scale(state, (c.width as f32).sqrt());
            }
            worker.barrier();
            side.project.mul(worker, self.state, self.count, self.wide, self.scratch);
            for index in worker.chunks(self.count, 1).flatten() {
                let (projected, out) = (self.wide.get_mut(row(index, sides)), self.side.get_mut(row(index, sides)));
                side.table.row(tokens[index] as usize, out);
                scale(projected, 1.0 / (c.width as f32).sqrt());
                let own = (c.side as f32).sqrt();
                for (projected, out) in projected.chunks_exact(c.side).zip(out.chunks_exact_mut(c.side)) {
                    let mean = vec::dot(projected, projected) / c.side as f32;
                    let inverse = 1.0 / (mean + c.eps).sqrt();
                    for ((out, x), norm) in out.iter_mut().zip(projected).zip(&side.norm) {
                        *out = (x * inverse * norm + *out * own) * std::f32::consts::FRAC_1_SQRT_2;
                    }
                }
            }
        }
        worker.barrier();
    }

    unsafe fn layer(&self, worker: &Worker, layer: &Layer, index: usize) {
        let c = self.config;
        // SAFETY: 토큰마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            self.normalize(worker, &layer.norms[0]);
            self.attention(worker, layer);
            layer.attention_out.mul(worker, self.inner, self.count, self.hidden, self.scratch);
            self.accumulate(worker, &layer.norms[1], 1.0);

            self.normalize(worker, &layer.norms[2]);
            layer.ff_in.mul(worker, self.hidden, self.count, self.wide, self.scratch);
            for token in worker.chunks(self.count, 1).flatten() {
                let (gate, up) = self.wide.get(row(token, 2 * layer.ff_width)).split_at(layer.ff_width);
                gated(gate, up, self.inner.get_mut(row(token, layer.ff_width)));
            }
            worker.barrier();
            layer.ff_out.mul(worker, self.inner, self.count, self.hidden, self.scratch);
            self.accumulate(worker, &layer.norms[3], 1.0);

            layer.side_in.mul(worker, self.state, self.count, self.wide, self.scratch);
            for token in worker.chunks(self.count, 1).flatten() {
                let side = self.side.get(row(token * c.layers.len() + index, c.side));
                gated(self.wide.get(row(token, c.side)), side, self.inner.get_mut(row(token, c.side)));
            }
            worker.barrier();
            layer.side_out.mul(worker, self.inner, self.count, self.hidden, self.scratch);
            self.accumulate(worker, &layer.norms[4], layer.scale);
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

    /// `state`에 정규화한 `hidden`을 더하고 `scale`을 곱한다.
    unsafe fn accumulate(&self, worker: &Worker, norm: &[f32], scale: f32) {
        for token in worker.chunks(self.count, 1).flatten() {
            let at = row(token, self.config.width);
            // SAFETY: 토큰마다 쓰는 범위가 겹치지 않는다. `inner`의 값은 이미 다 읽었다.
            let (state, hidden, normalized) =
                unsafe { (self.state.get_mut(at.clone()), self.hidden.get(at.clone()), self.inner.get_mut(at)) };
            vec::rms_norm(hidden, norm, self.config.eps, normalized);
            state.iter_mut().zip(normalized).for_each(|(state, x)| *state = (*state + *x) * scale);
        }
        worker.barrier();
    }

    /// `hidden`을 읽어 `inner`에 쓴다.
    unsafe fn attention(&self, worker: &Worker, layer: &Layer) {
        let c = self.config;
        let which = usize::from(layer.reads.window);
        let (hd, cache, input) = (c.head_widths[which], &self.caches[which], &layer.attention_in);
        let (all_keys, all_values) = (self.keys[which], self.values[which]);
        // 지금 토큰의 key와 value를 쓸 줄.
        let place = |head: usize| (layer.reads.place * c.kv_heads + head) * cache.rows + cache.next;
        // SAFETY: 토큰이나 (토큰, head)마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            input.mul(worker, self.hidden, self.count, self.wide, self.scratch);
            for token in worker.chunks(self.count, 1).flatten() {
                let turns = &self.turns[which][row(self.past + token, hd / 2)];
                let values = self.wide.get_mut(row(token, input.rows()));
                let (queries, values) = values.split_at_mut(c.heads * hd);
                let mut normalized = [0.0; MAX_HEAD_WIDTH];
                let normalized = &mut normalized[..hd];
                for query in queries.chunks_exact_mut(hd) {
                    vec::rms_norm(query, &layer.query_norm, c.eps, normalized);
                    turn(normalized, turns);
                    query.copy_from_slice(normalized);
                }
                // key와 value를 만들지 않는 층에서는 `values`가 비어 있다.
                let (keys, values) = values.split_at(values.len() / 2);
                for (head, (key, value)) in keys.chunks_exact(hd).zip(values.chunks_exact(hd)).enumerate() {
                    let at = row(place(head) + token, hd);
                    vec::rms_norm(key, &layer.key_norm, c.eps, normalized);
                    turn(normalized, turns);
                    vec::narrow(normalized, all_keys.get_mut(at.clone()));
                    vec::rms_norm(value, &self.ones[..hd], c.eps, normalized);
                    vec::narrow(normalized, all_values.get_mut(at));
                }
            }
            worker.barrier();
            for task in worker.chunks(self.count * c.heads, 1).flatten() {
                let (token, head) = (task / c.heads, task % c.heads);
                let end = place(head / (c.heads / c.kv_heads)) + token + 1;
                let count = (self.past + token + 1).min(cache.reach);
                let seen = (end - count) * hd..end * hd;
                let query = token * input.rows() + head * hd;
                let weights = worker.index * (self.weights.len() / worker.count());
                attend(
                    self.wide.get(query..query + hd),
                    all_keys.get(seen.clone()),
                    all_values.get(seen),
                    1.0,
                    self.weights.get_mut(weights..weights + count),
                    self.inner.get_mut(row(task, hd)),
                );
            }
        }
        worker.barrier();
    }
}

/// `out = gelu(gate) * up`
fn gated(gate: &[f32], up: &[f32], out: &mut [f32]) {
    out.copy_from_slice(gate);
    vec::gelu_tanh(out);
    out.iter_mut().zip(up).for_each(|(out, up)| *out *= up);
}
