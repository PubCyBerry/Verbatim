//! 토큰을 만드는 decoder.

use std::ops::Range;

use super::config::{Config, EPS, Size};
use crate::{
    Result,
    decoder::grow,
    gguf::Gguf,
    kernels::{Matrix, Pool, Shared, Worker, vec},
};

struct Layer {
    self_norm: Norm,
    /// query, key, value를 이어 붙인 행렬. key에는 bias가 없어 그 자리는 0이다.
    self_in: Linear,
    self_out: Linear,
    cross_norm: Norm,
    query: Linear,
    /// 음성의 key와 value를 이어 붙인 행렬.
    cross_in: Linear,
    cross_out: Linear,
    ff_norm: Norm,
    ff_in: Linear,
    ff_out: Linear,
}

pub(super) struct Linear {
    pub weight: Matrix,
    pub bias: Vec<f32>,
}

impl Linear {
    /// 텐서 여러 개를 위에서 아래로 이어 붙인다. `parts`는 (이름, 출력의 수, bias가 있는지)다.
    pub fn load(gguf: &Gguf, pool: &mut Pool, cols: usize, parts: &[(String, usize, bool)]) -> Result<Self> {
        let weights: Vec<_> = parts.iter().map(|(name, rows, _)| (*rows, format!("{name}.weight"))).collect();
        let mut bias = Vec::new();
        for (name, rows, has_bias) in parts {
            if *has_bias {
                bias.extend_from_slice(gguf.floats(&format!("{name}.bias"), &[*rows])?);
            } else {
                bias.resize(bias.len() + rows, 0.0);
            }
        }
        Ok(Self { weight: gguf.matrix(pool, cols, &weights)?, bias })
    }
}

pub(super) struct Norm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Norm {
    pub fn load(gguf: &Gguf, name: &str, width: usize) -> Result<Self> {
        let part = |part: &str| Ok::<_, crate::Error>(gguf.floats(&format!("{name}.{part}"), &[width])?.to_vec());
        Ok(Self { weight: part("weight")?, bias: part("bias")? })
    }

    pub fn apply(&self, x: &[f32], out: &mut [f32]) {
        vec::layer_norm(x, &self.weight, &self.bias, EPS, out);
    }
}

/// 계산하는 동안 쓰는 배열. 한 번에 넣는 토큰 수가 늘 때만 다시 만든다.
#[derive(Default)]
struct Buffers {
    /// `[토큰][width]`
    state: Vec<f32>,
    /// `[토큰][width]`
    hidden: Vec<f32>,
    /// query, key, value나 feed-forward의 중간값.
    wide: Vec<f32>,
    /// attention의 출력. `[토큰][width]`
    inner: Vec<f32>,
    logits: Vec<f32>,
    scratch: Vec<u8>,
    /// attention 비율. `[스레드][key의 수]`
    weights: Vec<f32>,
}

/// decoder의 가중치와 전사 한 번의 상태.
pub struct Decoder {
    size: Size,
    vocab: usize,
    max_tokens: usize,
    frames: usize,
    embedding: Matrix,
    /// `[위치][width]`
    places: Vec<f32>,
    layers: Vec<Layer>,
    norm: Norm,
    /// self-attention의 key와 value. `[layer][head][위치][head_width]`
    self_keys: Vec<f32>,
    self_values: Vec<f32>,
    /// 음성의 key와 value. `[layer][head][프레임][head_width]`. 토큰마다 모두 읽으므로 half로 둔다.
    cross_keys: Vec<u16>,
    cross_values: Vec<u16>,
    len: usize,
    buffers: Buffers,
}

impl Decoder {
    pub fn load(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Self> {
        let size = config.decoder;
        let width = size.width;
        let layers = (0..size.layers).map(|index| {
            let name = |part: &str| format!("dec.blocks.{index}.{part}");
            let mut linear = |cols: usize, parts: &[(&str, usize, bool)]| {
                let parts: Vec<_> = parts.iter().map(|&(part, rows, bias)| (name(part), rows, bias)).collect();
                Linear::load(gguf, pool, cols, &parts)
            };
            let norm = |part: &str| Norm::load(gguf, &name(part), width);
            Ok(Layer {
                self_norm: norm("norm_self")?,
                self_in: linear(
                    width,
                    &[("self_attn.q", width, true), ("self_attn.k", width, false), ("self_attn.v", width, true)],
                )?,
                self_out: linear(width, &[("self_attn.out", width, true)])?,
                cross_norm: norm("norm_cross")?,
                query: linear(width, &[("cross_attn.q", width, true)])?,
                cross_in: linear(width, &[("cross_attn.k", width, false), ("cross_attn.v", width, true)])?,
                cross_out: linear(width, &[("cross_attn.out", width, true)])?,
                ff_norm: norm("norm_ffn")?,
                ff_in: linear(width, &[("ffn.fc1", size.ff_width, true)])?,
                ff_out: linear(size.ff_width, &[("ffn.fc2", width, true)])?,
            })
        });
        let layers = layers.collect::<Result<Vec<_>>>()?;
        let (own, cross) = (size.layers * config.max_tokens * width, size.layers * config.frames * width);
        Ok(Self {
            embedding: gguf.matrix(pool, width, &[(config.vocab, "dec.token_embd.weight".to_owned())])?,
            places: gguf.floats("dec.pos_emb.weight", &[width, config.max_tokens])?.to_vec(),
            norm: Norm::load(gguf, "dec.final_norm", width)?,
            self_keys: vec![0.0; own],
            self_values: vec![0.0; own],
            cross_keys: vec![0; cross],
            cross_values: vec![0; cross],
            len: 0,
            buffers: Buffers::default(),
            layers,
            size,
            vocab: config.vocab,
            max_tokens: config.max_tokens,
            frames: config.frames,
        })
    }

    /// encoder의 출력(`[프레임][width]`)으로 새 전사를 시작한다.
    pub fn start(&mut self, pool: &mut Pool, encoded: &mut [f32]) {
        let Size { width, heads, head_width: hd, .. } = self.size;
        let frames = self.frames;
        assert_eq!(encoded.len(), frames * width);
        self.len = 0;
        grow(&mut self.buffers.wide, frames * 2 * width);
        grow(&mut self.buffers.scratch, self.layers[0].cross_in.weight.scratch(frames));
        let encoded = Shared::new(encoded);
        let wide = Shared::new(&mut self.buffers.wide);
        let scratch = Shared::new(&mut self.buffers.scratch);
        let (keys, values) = (Shared::new(&mut self.cross_keys), Shared::new(&mut self.cross_values));
        let layers = &self.layers;
        pool.run(&|worker| {
            for (index, layer) in layers.iter().enumerate() {
                // SAFETY: 배열은 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 프레임마다 쓰는 범위는 겹치지 않는다.
                unsafe {
                    layer.cross_in.weight.mul(worker, encoded, frames, wide, scratch);
                    for frame in worker.chunks(frames, 8).flatten() {
                        let row = wide.get_mut(frame * 2 * width..(frame + 1) * 2 * width);
                        vec::add(&layer.cross_in.bias, row);
                        for (head, (key, value)) in
                            row[..width].chunks_exact(hd).zip(row[width..].chunks_exact(hd)).enumerate()
                        {
                            let at = ((index * heads + head) * frames + frame) * hd;
                            vec::narrow(key, keys.get_mut(at..at + hd));
                            vec::narrow(value, values.get_mut(at..at + hd));
                        }
                    }
                }
                worker.barrier();
            }
        });
    }

    /// 이 crate 밖에서 구한 key와 value(`[layer][head][프레임][head_width]`)로 새 전사를 시작한다.
    pub fn start_with(&mut self, pool: &mut Pool, keys: &[f32], values: &[f32]) {
        assert!(keys.len() == self.cross_keys.len() && values.len() == self.cross_values.len());
        self.len = 0;
        let (to_keys, to_values) = (Shared::new(&mut self.cross_keys), Shared::new(&mut self.cross_values));
        pool.run(&|worker| {
            for range in worker.chunks(keys.len(), 1 << 14) {
                // SAFETY: 조각은 서로 겹치지 않는다.
                unsafe {
                    vec::narrow(&keys[range.clone()], to_keys.get_mut(range.clone()));
                    vec::narrow(&values[range.clone()], to_values.get_mut(range));
                }
            }
        });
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

    /// 계산에 쓰는 메모리를 돌려준다. 상태도 비운다.
    pub fn trim(&mut self) {
        self.buffers = Buffers::default();
        // 0으로 채운 큰 배열은 처음 쓸 때까지 메모리를 차지하지 않는다.
        for state in [&mut self.self_keys, &mut self.self_values] {
            *state = vec![0.0; state.len()];
        }
        for state in [&mut self.cross_keys, &mut self.cross_values] {
            *state = vec![0; state.len()];
        }
        self.len = 0;
    }

    /// `tokens`를 이어서 넣고, `from`번째 토큰부터 그다음 토큰의 점수를 구한다. 점수는 [`logits`](Self::logits)로 읽는다.
    ///
    /// 여러 개를 한 번에 넣은 결과는 하나씩 넣은 결과와 비트까지 같다.
    pub fn advance(&mut self, pool: &mut Pool, tokens: &[u32], from: usize) {
        let Size { width, ff_width, .. } = self.size;
        let (count, past) = (tokens.len(), self.len);
        let wanted = count - from;
        assert!(past + count <= self.max_tokens, "too many tokens");
        let b = &mut self.buffers;
        grow(&mut b.state, count * width);
        grow(&mut b.hidden, count * width);
        grow(&mut b.wide, count * ff_width.max(3 * width));
        grow(&mut b.inner, count * width);
        grow(&mut b.logits, wanted * self.vocab);
        grow(&mut b.weights, pool.threads() * self.max_tokens.max(self.frames));
        let widest = self.layers[0].ff_out.weight.scratch(count);
        grow(&mut b.scratch, widest.max(self.embedding.scratch(wanted)));

        let pass = Pass {
            size: self.size,
            count,
            past,
            max_tokens: self.max_tokens,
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
        let logits = Shared::new(&mut b.logits);
        let (embedding, places, layers, norm) = (&self.embedding, &self.places, &self.layers, &self.norm);
        pool.run(&|worker| {
            // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 토큰마다 쓰는 범위는 겹치지 않는다.
            unsafe {
                for index in worker.chunks(count, 1).flatten() {
                    let state = pass.state.get_mut(row(index, width));
                    embedding.row(tokens[index] as usize, state);
                    vec::add(&places[row(past + index, width)], state);
                }
                worker.barrier();
                for (index, layer) in layers.iter().enumerate() {
                    pass.layer(worker, index, layer);
                }
                for index in worker.chunks(wanted, 1).flatten() {
                    norm.apply(pass.state.get(row(from + index, width)), pass.hidden.get_mut(row(index, width)));
                }
                worker.barrier();
                embedding.mul(worker, pass.hidden, wanted, logits, pass.scratch);
            }
        });
        self.len += count;
    }

    /// 마지막 [`advance`](Self::advance)가 구한 점수. `from + index`번째로 넣은 토큰의 다음 토큰을 고르는 데 쓴다.
    pub fn logits(&mut self, index: usize) -> &mut [f32] {
        &mut self.buffers.logits[row(index, self.vocab)]
    }
}

fn row(index: usize, width: usize) -> Range<usize> {
    index * width..(index + 1) * width
}

/// decoder를 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
struct Pass<'a> {
    size: Size,
    count: usize,
    past: usize,
    max_tokens: usize,
    frames: usize,
    state: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    inner: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    scratch: Shared<'a, u8>,
    self_keys: Shared<'a, f32>,
    self_values: Shared<'a, f32>,
    cross_keys: &'a [u16],
    cross_values: &'a [u16],
}

impl Pass<'_> {
    /// # Safety
    /// 모든 스레드가 같은 순서로 부르고, `self`의 배열을 쓰는 다른 코드가 없어야 한다.
    unsafe fn layer(&self, worker: &Worker, index: usize, layer: &Layer) {
        let Size { width, heads, head_width: hd, ff_width, .. } = self.size;
        let count = self.count;
        let each = || worker.chunks(count, 1).flatten();
        // SAFETY: 토큰이나 (토큰, head)마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            // self-attention
            for token in each() {
                let at = row(token, width);
                layer.self_norm.apply(self.state.get(at.clone()), self.hidden.get_mut(at));
            }
            worker.barrier();
            layer.self_in.weight.mul(worker, self.hidden, count, self.wide, self.scratch);
            let cache = |head: usize| (index * heads + head) * self.max_tokens * hd;
            for token in each() {
                let values = self.wide.get_mut(row(token, 3 * width));
                vec::add(&layer.self_in.bias, values);
                let (keys, values) = values[width..].split_at(width);
                for (head, (key, value)) in keys.chunks_exact(hd).zip(values.chunks_exact(hd)).enumerate() {
                    let at = cache(head) + (self.past + token) * hd;
                    self.self_keys.get_mut(at..at + hd).copy_from_slice(key);
                    self.self_values.get_mut(at..at + hd).copy_from_slice(value);
                }
            }
            worker.barrier();
            for task in worker.chunks(count * heads, 1).flatten() {
                let (token, head) = (task / heads, task % heads);
                let len = self.past + token + 1;
                let (from, query) = (cache(head), token * 3 * width + head * hd);
                let weights = self.weights(worker, len);
                vec::dots(self.wide.get(query..query + hd), self.self_keys.get(from..from + len * hd), weights);
                vec::softmax(weights, 1.0 / (hd as f32).sqrt());
                let values = self.self_values.get(from..from + len * hd);
                vec::weighted_sum(weights, values, self.inner.get_mut(row(task, hd)));
            }
            worker.barrier();
            layer.self_out.weight.mul(worker, self.inner, count, self.hidden, self.scratch);
            self.add_and_normalize(worker, &layer.self_out.bias, &layer.cross_norm);

            // cross-attention
            layer.query.weight.mul(worker, self.hidden, count, self.wide, self.scratch);
            for token in each() {
                vec::add(&layer.query.bias, self.wide.get_mut(row(token, width)));
            }
            worker.barrier();
            for task in worker.chunks(count * heads, 1).flatten() {
                let part = row(index * heads + task % heads, self.frames * hd);
                let weights = self.weights(worker, self.frames);
                vec::dots_f16(self.wide.get(row(task, hd)), &self.cross_keys[part.clone()], weights);
                vec::softmax(weights, 1.0 / (hd as f32).sqrt());
                vec::weighted_sum_f16(weights, &self.cross_values[part], self.inner.get_mut(row(task, hd)));
            }
            worker.barrier();
            layer.cross_out.weight.mul(worker, self.inner, count, self.hidden, self.scratch);
            self.add_and_normalize(worker, &layer.cross_out.bias, &layer.ff_norm);

            // feed-forward
            layer.ff_in.weight.mul(worker, self.hidden, count, self.wide, self.scratch);
            for token in each() {
                let values = self.wide.get_mut(row(token, ff_width));
                vec::add(&layer.ff_in.bias, values);
                vec::gelu(values);
            }
            worker.barrier();
            layer.ff_out.weight.mul(worker, self.wide, count, self.hidden, self.scratch);
            for token in each() {
                let state = self.state.get_mut(row(token, width));
                vec::add(self.hidden.get(row(token, width)), state);
                vec::add(&layer.ff_out.bias, state);
            }
            worker.barrier();
        }
    }

    /// `state += hidden + bias`를 계산하고 `hidden`에 정규화한 `state`를 쓴다.
    ///
    /// # Safety
    /// [`layer`](Self::layer)와 같다.
    unsafe fn add_and_normalize(&self, worker: &Worker, bias: &[f32], norm: &Norm) {
        for token in worker.chunks(self.count, 1).flatten() {
            let at = row(token, self.size.width);
            // SAFETY: 토큰마다 쓰는 범위가 겹치지 않는다.
            let (state, hidden) = unsafe { (self.state.get_mut(at.clone()), self.hidden.get_mut(at)) };
            vec::add(hidden, state);
            vec::add(bias, state);
            norm.apply(state, hidden);
        }
        worker.barrier();
    }

    /// 이 스레드가 attention 비율을 적을 곳.
    #[allow(clippy::mut_from_ref)]
    fn weights(&self, worker: &Worker, len: usize) -> &mut [f32] {
        let start = worker.index * (self.weights.len() / worker.count());
        // SAFETY: 스레드마다 자기 부분만 쓰고, 한 번에 한 계산에만 쓴다.
        unsafe { self.weights.get_mut(start..start + len) }
    }
}
