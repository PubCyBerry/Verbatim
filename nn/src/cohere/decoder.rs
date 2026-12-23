//! 토큰을 만드는 decoder.

use super::config::DecoderConfig;
use crate::{
    Result,
    gguf::Gguf,
    kernels::{Matrix, Pool, Shared, Worker, vec},
};

struct Layer {
    self_norm: Vec<f32>,
    /// query, key, value를 이어 붙인 행렬.
    self_in: Matrix,
    self_query_norm: Vec<f32>,
    self_key_norm: Vec<f32>,
    self_out: Matrix,
    cross_norm: Vec<f32>,
    cross_query: Matrix,
    cross_query_norm: Vec<f32>,
    /// key와 value를 이어 붙인 행렬.
    cross_in: Matrix,
    cross_key_norm: Vec<f32>,
    cross_out: Matrix,
    ff_norm: Vec<f32>,
    /// gate와 up을 이어 붙인 행렬.
    ff_in: Matrix,
    ff_out: Matrix,
}

/// 계산하는 동안 쓰는 배열. 한 번에 넣는 토큰 수가 늘 때만 다시 만든다.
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
    logits: Vec<f32>,
    scratch: Vec<u8>,
    /// attention 비율. `[스레드][key의 수]`
    weights: Vec<f32>,
    best: Vec<u32>,
}

/// decoder의 가중치와 전사 한 번의 상태.
pub struct Decoder {
    config: DecoderConfig,
    embedding: Matrix,
    layers: Vec<Layer>,
    norm: Vec<f32>,
    /// 위치마다의 회전. `[위치][head_width / 2]`의 (cos, sin)
    rope: Vec<(f32, f32)>,
    /// self-attention의 key와 value. `[layer][kv_head][위치][head_width]`
    self_keys: Vec<f32>,
    self_values: Vec<f32>,
    /// cross-attention의 key와 value. `[layer][head][encoder 프레임][head_width]`
    cross_keys: Vec<f32>,
    cross_values: Vec<f32>,
    /// encoder 프레임 수.
    frames: usize,
    /// 상태에 들어 있는 토큰 수.
    len: usize,
    buffers: Buffers,
}

impl Decoder {
    pub fn load(gguf: &Gguf, config: &DecoderConfig, pool: &mut Pool) -> Result<Self> {
        let c = config.clone();
        let width = c.width;
        let (heads, kv_heads) = (c.heads * c.head_width, c.kv_heads * c.head_width);
        let mut pack = |cols: usize, parts: &[(usize, String)]| gguf.matrix(pool, cols, parts);
        let layers = (0..c.layers).map(|index| {
            let name = |part: &str| format!("dec.blocks.{index}.{part}.weight");
            let floats = |part: &str, len: usize| Ok::<_, crate::Error>(gguf.floats(&name(part), &[len])?.to_vec());
            Ok(Layer {
                self_norm: floats("norm_self", width)?,
                self_in: pack(
                    width,
                    &[(heads, name("self_attn.q")), (kv_heads, name("self_attn.k")), (kv_heads, name("self_attn.v"))],
                )?,
                self_query_norm: floats("self_attn.q_norm", c.head_width)?,
                self_key_norm: floats("self_attn.k_norm", c.head_width)?,
                self_out: pack(heads, &[(width, name("self_attn.out"))])?,
                cross_norm: floats("norm_cross", width)?,
                cross_query: pack(width, &[(heads, name("cross_attn.q"))])?,
                cross_query_norm: floats("cross_attn.q_norm", c.head_width)?,
                cross_in: pack(width, &[(heads, name("cross_attn.k")), (heads, name("cross_attn.v"))])?,
                cross_key_norm: floats("cross_attn.k_norm", c.head_width)?,
                cross_out: pack(heads, &[(width, name("cross_attn.out"))])?,
                ff_norm: floats("norm_ff", width)?,
                ff_in: pack(width, &[(c.ff_width, name("ffn.gate_proj")), (c.ff_width, name("ffn.up_proj"))])?,
                ff_out: pack(c.ff_width, &[(width, name("ffn.down_proj"))])?,
            })
        });
        let layers = layers.collect::<Result<Vec<_>>>()?;
        let cache = c.layers * kv_heads * c.max_tokens;
        Ok(Self {
            embedding: pack(width, &[(c.vocab, "dec.embed.token.weight".to_owned())])?,
            norm: gguf.floats("dec.final_norm.weight", &[width])?.to_vec(),
            rope: rope(c.rope_theta, c.head_width, c.max_tokens),
            self_keys: vec![0.0; cache],
            self_values: vec![0.0; cache],
            cross_keys: Vec::new(),
            cross_values: Vec::new(),
            frames: 0,
            len: 0,
            buffers: Buffers::default(),
            layers,
            config: c,
        })
    }

    /// encoder의 출력(`[프레임][width]`)으로 새 전사를 시작한다.
    pub fn start(&mut self, pool: &mut Pool, encoded: &mut [f32]) {
        let c = &self.config;
        let (width, head_width, heads) = (c.width, c.head_width, c.heads);
        let frames = encoded.len() / width;
        (self.frames, self.len) = (frames, 0);
        let layer_len = heads * frames * head_width;
        grow(&mut self.cross_keys, c.layers * layer_len);
        grow(&mut self.cross_values, c.layers * layer_len);
        let outputs = 2 * heads * head_width;
        grow(&mut self.buffers.wide, frames * outputs);
        grow(&mut self.buffers.scratch, self.layers[0].cross_in.scratch(frames));

        let encoded = Shared::new(encoded);
        let wide = Shared::new(&mut self.buffers.wide);
        let scratch = Shared::new(&mut self.buffers.scratch);
        let (keys, values) = (Shared::new(&mut self.cross_keys), Shared::new(&mut self.cross_values));
        let layers = &self.layers;
        pool.run(&|worker| {
            for (index, layer) in layers.iter().enumerate() {
                // SAFETY: 배열은 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 아래의 head와 프레임마다 쓰는 범위는
                // 서로 겹치지 않는다.
                unsafe {
                    layer.cross_in.mul(worker, encoded, frames, wide, scratch);
                    for head in worker.chunks(heads, 1).map(|range| range.start) {
                        for frame in 0..frames {
                            let to = index * layer_len + (head * frames + frame) * head_width;
                            let to = to..to + head_width;
                            let from = frame * outputs + head * head_width;
                            let key = wide.get(from..from + head_width);
                            vec::rms_norm(key, &layer.cross_key_norm, c.eps, keys.get_mut(to.clone()));
                            let from = from + heads * head_width;
                            values.get_mut(to).copy_from_slice(wide.get(from..from + head_width));
                        }
                    }
                }
                worker.barrier();
            }
        });
    }

    /// prompt를 포함한 토큰 수의 한도.
    pub fn max_tokens(&self) -> usize {
        self.config.max_tokens
    }

    /// 글의 끝을 나타내는 토큰.
    pub fn end(&self) -> u32 {
        self.config.end
    }

    /// 상태에 들어 있는 토큰 수.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 상태에서 앞의 토큰 `len`개만 남긴다.
    pub fn truncate(&mut self, len: usize) {
        self.len = self.len.min(len);
    }

    /// `tokens`를 이어서 넣고, 토큰마다 그다음에 올 가능성이 가장 높은 토큰을 돌려준다.
    ///
    /// 여러 개를 한 번에 넣은 결과는 하나씩 넣은 결과와 비트까지 같다.
    pub fn advance(&mut self, pool: &mut Pool, tokens: &[u32]) -> &[u32] {
        let c = &self.config;
        let (count, past) = (tokens.len(), self.len);
        assert!(past + count <= c.max_tokens, "too many tokens");
        let inner_width = c.ff_width.max(c.heads * c.head_width);
        let wide_width = self.layers.iter().flat_map(|layer| [layer.self_in.rows(), layer.ff_in.rows()]).max();
        let b = &mut self.buffers;
        grow(&mut b.state, count * c.width);
        grow(&mut b.hidden, count * c.width);
        grow(&mut b.wide, count * wide_width.unwrap_or(0));
        grow(&mut b.inner, count * inner_width);
        grow(&mut b.logits, count * c.vocab);
        grow(&mut b.weights, pool.threads() * c.max_tokens.max(self.frames));
        grow(&mut b.best, count);
        let matrices = self.layers.iter().flat_map(|layer| [&layer.self_in, &layer.self_out, &layer.ff_out]);
        let scratch = matrices.map(|matrix| matrix.scratch(count)).max();
        grow(&mut b.scratch, scratch.unwrap_or(0));

        let pass = Pass {
            config: c,
            rope: &self.rope,
            tokens,
            past,
            frames: self.frames,
            state: Shared::new(&mut b.state),
            hidden: Shared::new(&mut b.hidden),
            wide: Shared::new(&mut b.wide),
            inner: Shared::new(&mut b.inner),
            weights: Shared::new(&mut b.weights),
            scratch: Shared::new(&mut b.scratch),
            self_keys: Shared::new(&mut self.self_keys),
            self_values: Shared::new(&mut self.self_values),
            cross_keys: &self.cross_keys,
            cross_values: &self.cross_values,
        };
        let (logits, best) = (Shared::new(&mut b.logits), Shared::new(&mut b.best));
        let (embedding, layers, norm) = (&self.embedding, &self.layers, &self.norm);
        pool.run(&|worker| {
            // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 토큰마다 쓰는 범위는 겹치지 않는다.
            unsafe {
                for index in worker.chunks(count, 1).map(|range| range.start) {
                    embedding.row(tokens[index] as usize, pass.state.get_mut(pass.row(index, c.width)));
                }
                worker.barrier();
                for (index, layer) in layers.iter().enumerate() {
                    pass.layer(worker, index, layer);
                }
                for index in worker.chunks(count, 1).map(|range| range.start) {
                    let row = pass.row(index, c.width);
                    vec::rms_norm(pass.state.get(row.clone()), norm, c.eps, pass.hidden.get_mut(row));
                }
                worker.barrier();
                embedding.mul(worker, pass.hidden, count, logits, pass.scratch);
                for index in worker.chunks(count, 1).map(|range| range.start) {
                    let row = vec::argmax(logits.get(pass.row(index, c.vocab)));
                    best.get_mut(index..index + 1)[0] = row as u32;
                }
            }
        });
        self.len += count;
        &self.buffers.best[..count]
    }

    /// 마지막 [`advance`](Self::advance)에서 `index`번째 토큰 다음에 올 토큰의 점수.
    pub fn logits(&self, index: usize) -> &[f32] {
        &self.buffers.logits[index * self.config.vocab..][..self.config.vocab]
    }
}

/// decoder를 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
struct Pass<'a> {
    config: &'a DecoderConfig,
    rope: &'a [(f32, f32)],
    tokens: &'a [u32],
    past: usize,
    frames: usize,
    state: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    inner: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    scratch: Shared<'a, u8>,
    self_keys: Shared<'a, f32>,
    self_values: Shared<'a, f32>,
    cross_keys: &'a [f32],
    cross_values: &'a [f32],
}

impl Pass<'_> {
    fn row(&self, index: usize, width: usize) -> std::ops::Range<usize> {
        index * width..(index + 1) * width
    }

    /// # Safety
    /// 모든 스레드가 같은 순서로 부르고, `self`의 배열을 쓰는 다른 코드가 없어야 한다.
    unsafe fn layer(&self, worker: &Worker, index: usize, layer: &Layer) {
        let c = self.config;
        let (count, hd) = (self.tokens.len(), c.head_width);
        let each = |step: usize| worker.chunks(count, step).map(|range| range.start);
        // SAFETY: 토큰이나 (토큰, head)마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            // self-attention
            for token in each(1) {
                let row = self.row(token, c.width);
                vec::rms_norm(self.state.get(row.clone()), &layer.self_norm, c.eps, self.hidden.get_mut(row));
            }
            worker.barrier();
            layer.self_in.mul(worker, self.hidden, count, self.wide, self.scratch);
            let cache = index * c.kv_heads * c.max_tokens * hd;
            for token in each(1) {
                let position = self.past + token;
                let turns = &self.rope[self.row(position, hd / 2)];
                let values = self.wide.get_mut(self.row(token, layer.self_in.rows()));
                let (queries, values) = values.split_at_mut(c.heads * hd);
                let (keys, values) = values.split_at(c.kv_heads * hd);
                let inner = self.inner.get_mut(self.row(token, c.heads * hd));
                for (query, out) in queries.chunks_exact(hd).zip(inner.chunks_exact_mut(hd)) {
                    vec::rms_norm(query, &layer.self_query_norm, c.eps, out);
                    turn(out, turns);
                }
                queries.copy_from_slice(inner);
                for (head, (key, value)) in keys.chunks_exact(hd).zip(values.chunks_exact(hd)).enumerate() {
                    let at = cache + (head * c.max_tokens + position) * hd;
                    let out = self.self_keys.get_mut(at..at + hd);
                    vec::rms_norm(key, &layer.self_key_norm, c.eps, out);
                    turn(out, turns);
                    self.self_values.get_mut(at..at + hd).copy_from_slice(value);
                }
            }
            worker.barrier();
            for task in worker.chunks(count * c.heads, 1).map(|range| range.start) {
                let (token, head) = (task / c.heads, task % c.heads);
                let len = self.past + token + 1;
                let at = cache + head / (c.heads / c.kv_heads) * c.max_tokens * hd;
                let query = token * layer.self_in.rows() + head * hd;
                self.attend(
                    worker,
                    self.wide.get(query..query + hd),
                    self.self_keys.get(at..at + len * hd),
                    self.self_values.get(at..at + len * hd),
                    self.inner.get_mut(self.row(task, hd)),
                );
            }
            worker.barrier();
            layer.self_out.mul(worker, self.inner, count, self.hidden, self.scratch);

            // cross-attention
            self.add_and_normalize(worker, &layer.cross_norm);
            layer.cross_query.mul(worker, self.hidden, count, self.wide, self.scratch);
            let cross = c.heads * self.frames * hd;
            for task in worker.chunks(count * c.heads, 1).map(|range| range.start) {
                let head = task % c.heads;
                let query = self.wide.get_mut(self.row(task, hd));
                let mut normalized = [0.0; MAX_HEAD_WIDTH];
                vec::rms_norm(query, &layer.cross_query_norm, c.eps, &mut normalized[..hd]);
                let at = index * cross + head * self.frames * hd;
                self.attend(
                    worker,
                    &normalized[..hd],
                    &self.cross_keys[at..at + self.frames * hd],
                    &self.cross_values[at..at + self.frames * hd],
                    self.inner.get_mut(self.row(task, hd)),
                );
            }
            worker.barrier();
            layer.cross_out.mul(worker, self.inner, count, self.hidden, self.scratch);

            // feed-forward
            self.add_and_normalize(worker, &layer.ff_norm);
            layer.ff_in.mul(worker, self.hidden, count, self.wide, self.scratch);
            for token in each(1) {
                let (gate, up) = self.wide.get(self.row(token, 2 * c.ff_width)).split_at(c.ff_width);
                let out = self.inner.get_mut(self.row(token, c.ff_width));
                out.copy_from_slice(gate);
                vec::swiglu(out, up);
            }
            worker.barrier();
            layer.ff_out.mul(worker, self.inner, count, self.hidden, self.scratch);
            for token in each(1) {
                let row = self.row(token, c.width);
                vec::add(self.hidden.get(row.clone()), self.state.get_mut(row));
            }
            worker.barrier();
        }
    }

    /// `state += hidden`을 계산하고 `hidden`에 정규화한 `state`를 쓴다.
    ///
    /// # Safety
    /// [`layer`](Self::layer)와 같다.
    unsafe fn add_and_normalize(&self, worker: &Worker, norm: &[f32]) {
        let width = self.config.width;
        for token in worker.chunks(self.tokens.len(), 1).map(|range| range.start) {
            let row = self.row(token, width);
            // SAFETY: 토큰마다 쓰는 범위가 겹치지 않는다.
            let (state, hidden) = unsafe { (self.state.get_mut(row.clone()), self.hidden.get_mut(row)) };
            vec::add(hidden, state);
            vec::rms_norm(state, norm, self.config.eps, hidden);
        }
        worker.barrier();
    }

    fn attend(&self, worker: &Worker, query: &[f32], keys: &[f32], values: &[f32], out: &mut [f32]) {
        let stride = self.weights.len() / worker.count();
        let start = worker.index * stride;
        // SAFETY: 스레드마다 자기 부분만 쓴다.
        let weights = unsafe { self.weights.get_mut(start..start + keys.len() / query.len()) };
        vec::dots(query, keys, weights);
        vec::softmax(weights, 1.0 / (query.len() as f32).sqrt());
        vec::weighted_sum(weights, values, out);
    }
}

/// head 하나의 크기의 한도.
const MAX_HEAD_WIDTH: usize = 256;

pub(super) fn grow<T: Clone + Default>(buffer: &mut Vec<T>, len: usize) {
    if buffer.len() < len {
        buffer.resize(len, T::default());
    }
}

/// 위치마다 각을 계산해 둔다. 모델을 학습한 코드처럼 각은 f32로, cos와 sin은 f64로 구한다.
pub(super) fn rope(theta: f32, head_width: usize, positions: usize) -> Vec<(f32, f32)> {
    let steps: Vec<f32> = (0..head_width / 2)
        .map(|index| 1.0 / f64::from(theta).powf(f64::from((2 * index) as f32 / head_width as f32)) as f32)
        .collect();
    let angle = |position: usize, step: &f32| f64::from(position as f32 * step);
    (0..positions)
        .flat_map(|position| steps.iter().map(move |step| angle(position, step)))
        .map(|angle| (angle.cos() as f32, angle.sin() as f32))
        .collect()
}

/// `x`의 앞 절반과 뒤 절반을 좌표로 보고 회전한다.
pub(super) fn turn(x: &mut [f32], turns: &[(f32, f32)]) {
    let (a, b) = x.split_at_mut(turns.len());
    for ((a, b), (cos, sin)) in a.iter_mut().zip(b).zip(turns) {
        (*a, *b) = (*a * cos - *b * sin, *b * cos + *a * sin);
    }
}
