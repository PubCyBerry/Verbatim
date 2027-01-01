//! 토큰을 만드는 decoder. 음성 인식 모델과 언어 모델이 함께 쓴다.

use crate::{
    Result,
    attention::{MAX_HEAD_WIDTH, Rope, attend, turn},
    generate::{Insert, Model, SCORED},
    gguf::Gguf,
    kernels::{Matrix, Pool, Shared, Shortlist, Worker, vec},
    prefix::{Saved, put_halves},
};

#[derive(Clone, Debug)]
pub struct DecoderConfig {
    pub layers: usize,
    pub width: usize,
    pub heads: usize,
    /// self-attention의 key와 value는 head 여러 개가 함께 쓴다.
    pub kv_heads: usize,
    pub head_width: usize,
    pub ff_width: usize,
    pub eps: f32,
    pub rope_theta: f32,
    pub vocab: usize,
    /// 한 번에 다루는 토큰 수의 한도. prompt도 센다.
    pub max_tokens: usize,
    /// 글의 끝을 나타내는 토큰.
    pub end: u32,
}

impl DecoderConfig {
    fn check(&self) -> Result<()> {
        let fits = self.kv_heads > 0
            && self.heads.is_multiple_of(self.kv_heads)
            && matches!(self.head_width, 2..=MAX_HEAD_WIDTH)
            && self.head_width.is_multiple_of(2);
        if fits { Ok(()) } else { Err("invalid decoder dimensions".into()) }
    }
}

/// attention의 query, key, value, 출력, query 정규화, key 정규화의 이름.
type AttentionNames = [&'static str; 6];

/// 텐서의 이름. 층마다 있는 텐서는 앞에 `layer`와 층의 번호가 붙고, 모두 `.weight`로 끝난다.
pub struct Names {
    pub embedding: &'static str,
    pub norm: &'static str,
    pub layer: &'static str,
    pub self_norm: &'static str,
    pub self_attention: AttentionNames,
    /// 음성을 읽는 attention과 그 앞의 정규화. 언어 모델에는 없다.
    pub cross_attention: Option<(&'static str, AttentionNames)>,
    pub ff_norm: &'static str,
    /// gate, up, 출력.
    pub ff: [&'static str; 3],
}

struct Layer {
    self_norm: Vec<f32>,
    /// query, key, value를 이어 붙인 행렬.
    self_in: Matrix,
    self_query_norm: Vec<f32>,
    self_key_norm: Vec<f32>,
    self_out: Matrix,
    cross: Option<Cross>,
    ff_norm: Vec<f32>,
    /// gate와 up을 이어 붙인 행렬.
    ff_in: Matrix,
    ff_out: Matrix,
}

/// 음성을 읽는 attention.
struct Cross {
    norm: Vec<f32>,
    query: Matrix,
    query_norm: Vec<f32>,
    /// key와 value를 이어 붙인 행렬.
    input: Matrix,
    key_norm: Vec<f32>,
    out: Matrix,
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

/// 한 번에 계산하는 토큰의 수. 더 많이 넣으면 나눠 계산한다. 결과는 같고 메모리를 덜 쓴다.
const BATCH: usize = 128;
/// 상태를 늘리는 단위.
const ROOM: usize = 256;

/// decoder의 가중치와 전사 한 번의 상태.
pub struct Decoder {
    config: DecoderConfig,
    embedding: Matrix,
    layers: Vec<Layer>,
    norm: Vec<f32>,
    /// 위치마다의 회전. `[위치][head_width / 2]`의 (cos, sin)
    rope: Vec<(f32, f32)>,
    /// self-attention의 key와 value. `[layer][kv_head][room][head_width]`. 메모리를 줄이려고 half로 둔다.
    self_keys: Vec<u16>,
    self_values: Vec<u16>,
    /// 상태에 넣을 수 있는 토큰 수. 모자라면 늘린다.
    room: usize,
    /// cross-attention의 key와 value. `[layer][head][encoder 프레임][head_width]`
    cross_keys: Vec<u16>,
    cross_values: Vec<u16>,
    /// encoder 프레임 수.
    frames: usize,
    /// 상태에 들어 있는 토큰 수.
    len: usize,
    buffers: Buffers,
}

impl Decoder {
    pub fn load(gguf: &Gguf, config: &DecoderConfig, names: &Names, pool: &mut Pool) -> Result<Self> {
        config.check()?;
        let c = config.clone();
        let width = c.width;
        let (heads, kv_heads) = (c.heads * c.head_width, c.kv_heads * c.head_width);
        let weight = |name: &str| format!("{name}.weight");
        let mut pack = |cols: usize, parts: &[(usize, String)]| gguf.matrix(pool, cols, parts);
        let layers = (0..c.layers).map(|index| {
            let name = |part: &str| weight(&format!("{}{index}.{part}", names.layer));
            let floats = |part: &str, len: usize| Ok::<_, crate::Error>(gguf.floats(&name(part), &[len])?.to_vec());
            let [query, key, value, out, query_norm, key_norm] = names.self_attention;
            let [gate, up, down] = names.ff;
            let cross = names.cross_attention.map(|(norm, [query, key, value, out, query_norm, key_norm])| {
                Ok::<_, crate::Error>(Cross {
                    norm: floats(norm, width)?,
                    query: pack(width, &[(heads, name(query))])?,
                    query_norm: floats(query_norm, c.head_width)?,
                    input: pack(width, &[(heads, name(key)), (heads, name(value))])?,
                    key_norm: floats(key_norm, c.head_width)?,
                    out: pack(heads, &[(width, name(out))])?,
                })
            });
            Ok(Layer {
                cross: cross.transpose()?,
                self_norm: floats(names.self_norm, width)?,
                self_in: pack(width, &[(heads, name(query)), (kv_heads, name(key)), (kv_heads, name(value))])?,
                self_query_norm: floats(query_norm, c.head_width)?,
                self_key_norm: floats(key_norm, c.head_width)?,
                self_out: pack(heads, &[(width, name(out))])?,
                ff_norm: floats(names.ff_norm, width)?,
                ff_in: pack(width, &[(c.ff_width, name(gate)), (c.ff_width, name(up))])?,
                ff_out: pack(c.ff_width, &[(width, name(down))])?,
            })
        });
        let layers = layers.collect::<Result<Vec<_>>>()?;
        Ok(Self {
            embedding: pack(width, &[(c.vocab, weight(names.embedding))])?,
            norm: gguf.floats(&weight(names.norm), &[width])?.to_vec(),
            rope: Vec::new(),
            self_keys: Vec::new(),
            self_values: Vec::new(),
            room: 0,
            cross_keys: Vec::new(),
            cross_values: Vec::new(),
            frames: 0,
            len: 0,
            buffers: Buffers::default(),
            layers,
            config: c,
        })
    }

    /// encoder의 출력(`[프레임][width]`)으로 새 전사를 시작한다. 음성을 읽는 attention이 있는 모델에서만 쓴다.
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
        let cross: Vec<&Cross> = self.layers.iter().filter_map(|layer| layer.cross.as_ref()).collect();
        grow(&mut self.buffers.scratch, cross[0].input.scratch(frames));

        let encoded = Shared::new(encoded);
        let wide = Shared::new(&mut self.buffers.wide);
        let scratch = Shared::new(&mut self.buffers.scratch);
        let (keys, values) = (Shared::new(&mut self.cross_keys), Shared::new(&mut self.cross_values));
        pool.run(&|worker| {
            for (index, layer) in cross.iter().enumerate() {
                // SAFETY: 배열은 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 아래의 head와 프레임마다 쓰는 범위는
                // 서로 겹치지 않는다.
                unsafe {
                    layer.input.mul(worker, encoded, frames, wide, scratch);
                    for head in worker.chunks(heads, 1).map(|range| range.start) {
                        for frame in 0..frames {
                            let to = index * layer_len + (head * frames + frame) * head_width;
                            let to = to..to + head_width;
                            let from = frame * outputs + head * head_width;
                            let key = wide.get(from..from + head_width);
                            let mut normalized = [0.0; MAX_HEAD_WIDTH];
                            vec::rms_norm(key, &layer.key_norm, c.eps, &mut normalized[..head_width]);
                            vec::narrow(&normalized[..head_width], keys.get_mut(to.clone()));
                            let from = from + heads * head_width;
                            vec::narrow(wide.get(from..from + head_width), values.get_mut(to));
                        }
                    }
                }
                worker.barrier();
            }
        });
    }

    /// 상태에 토큰 `len`개가 들어가게 한다. 들어 있던 것은 옮긴다.
    fn reserve(&mut self, len: usize) {
        if len <= self.room {
            return;
        }
        let c = &self.config;
        let room = len.next_multiple_of(ROOM).min(c.max_tokens);
        let parts = c.layers * c.kv_heads;
        let (old, new, used) = (self.room * c.head_width, room * c.head_width, self.len * c.head_width);
        for values in [&mut self.self_keys, &mut self.self_values] {
            let mut moved = vec![0; parts * new];
            for part in 0..parts {
                moved[part * new..][..used].copy_from_slice(&values[part * old..][..used]);
            }
            *values = moved;
        }
        self.rope = Rope::new(c.rope_theta, c.head_width).turns(room);
        self.room = room;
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
        let (count, past) = (tokens.len(), self.len);
        let wanted = count.saturating_sub(from);
        let found = best.len();
        best.resize(found + wanted, 0);
        let best = Shared::new(&mut best[found..]);
        let inner_width = c.ff_width.max(c.heads * c.head_width);
        let wide_width = self.layers.iter().flat_map(|layer| [layer.self_in.rows(), layer.ff_in.rows()]).max();
        let head = Head { embedding: &self.embedding, norm: &self.norm, eps: c.eps, shortlist: None };
        let b = &mut self.buffers;
        grow(&mut b.state, count * c.width);
        grow(&mut b.hidden, count * c.width);
        grow(&mut b.wide, count * wide_width.unwrap_or(0));
        grow(&mut b.inner, count * inner_width);
        grow(&mut b.logits, head.scores(wanted));
        grow(&mut b.weights, pool.threads() * self.room.max(self.frames));
        let matrices = self.layers.iter().flat_map(|layer| [&layer.self_in, &layer.self_out, &layer.ff_out]);
        let scratch = matrices.map(|matrix| matrix.scratch(count)).max();
        grow(&mut b.scratch, scratch.unwrap_or(0));

        let pass = Pass {
            config: c,
            rope: &self.rope,
            tokens,
            past,
            room: self.room,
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
        let layers = &self.layers;
        pool.run(&|worker| {
            // SAFETY: 배열은 모두 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 토큰마다 쓰는 범위는 겹치지 않는다.
            unsafe {
                for index in worker.chunks(count, 1).map(|range| range.start) {
                    let state = pass.state.get_mut(pass.row(index, c.width));
                    match insert.and_then(|insert| insert.row(offset + index, c.width)) {
                        Some(row) => state.copy_from_slice(row),
                        None => head.embedding.row(tokens[index] as usize, state),
                    }
                }
                worker.barrier();
                for (index, layer) in layers.iter().enumerate() {
                    pass.layer(worker, index, layer);
                }
                head.choose(worker, pass.state, from, pass.hidden, logits, best, pass.scratch);
            }
        });
        self.len += count;
    }
}

impl Model for Decoder {
    fn advance(&mut self, pool: &mut Pool, tokens: &[u32], insert: Option<Insert>, from: usize) -> &[u32] {
        assert!(self.len + tokens.len() <= self.config.max_tokens, "too many tokens");
        self.reserve(self.len + tokens.len());
        let mut best = std::mem::take(&mut self.buffers.best);
        best.clear();
        for (index, part) in tokens.chunks(BATCH).enumerate() {
            self.step(pool, part, insert, index * BATCH, from.saturating_sub(index * BATCH), &mut best);
        }
        self.buffers.best = best;
        &self.buffers.best
    }

    fn truncate(&mut self, len: usize) -> usize {
        self.len = self.len.min(len);
        self.len
    }

    fn rewind(&self) -> usize {
        usize::MAX
    }

    fn len(&self) -> usize {
        self.len
    }

    fn max_tokens(&self) -> usize {
        self.config.max_tokens
    }

    fn end(&self) -> u32 {
        self.config.end
    }

    fn logits(&self, index: usize) -> &[f32] {
        &self.buffers.logits[index * self.config.vocab..][..self.config.vocab]
    }

    /// 음성을 읽는 attention의 상태는 저장하지 않는다.
    fn save_state(&self, out: &mut Vec<u8>) {
        for values in [&self.self_keys, &self.self_values] {
            for part in values.chunks_exact((self.room * self.config.head_width).max(1)) {
                put_halves(out, &part[..self.len * self.config.head_width]);
            }
        }
    }

    fn load_state(&mut self, len: usize, saved: &mut Saved) -> Option<()> {
        self.len = 0;
        self.reserve(len);
        for values in [&mut self.self_keys, &mut self.self_values] {
            for part in values.chunks_exact_mut(self.room * self.config.head_width) {
                saved.halves(&mut part[..len * self.config.head_width])?;
            }
        }
        saved.end()?;
        self.len = len;
        Some(())
    }

    fn trim(&mut self) {
        self.buffers = Buffers::default();
        (self.self_keys, self.self_values) = (Vec::new(), Vec::new());
        (self.cross_keys, self.cross_values) = (Vec::new(), Vec::new());
        self.rope = Vec::new();
        (self.frames, self.len, self.room) = (0, 0, 0);
    }

    fn memory(&self) -> Vec<(&'static str, usize)> {
        let layer = |layer: &Layer| {
            let cross = layer.cross.as_ref().map_or(0, |c| [&c.query, &c.input, &c.out].map(size).iter().sum());
            cross + [&layer.self_in, &layer.self_out, &layer.ff_in, &layer.ff_out].map(size).iter().sum::<usize>()
        };
        let b = &self.buffers;
        let floats = [&b.state, &b.hidden, &b.wide, &b.inner, &b.logits, &b.weights].map(|v| size_of_val(&v[..]));
        vec![
            ("decoder: layers", self.layers.iter().map(layer).sum()),
            ("decoder: embedding", size(&self.embedding)),
            ("decoder: self-attention state", 2 * size_of_val(&self.self_keys[..])),
            ("decoder: cross-attention state", 2 * size_of_val(&self.cross_keys[..])),
            ("decoder: buffers", floats.iter().sum::<usize>() + b.scratch.len()),
        ]
    }
}

/// decoder를 한 번 실행하는 동안 모든 스레드가 함께 쓰는 것.
struct Pass<'a> {
    config: &'a DecoderConfig,
    rope: &'a [(f32, f32)],
    tokens: &'a [u32],
    past: usize,
    room: usize,
    frames: usize,
    state: Shared<'a, f32>,
    hidden: Shared<'a, f32>,
    wide: Shared<'a, f32>,
    inner: Shared<'a, f32>,
    weights: Shared<'a, f32>,
    scratch: Shared<'a, u8>,
    self_keys: Shared<'a, u16>,
    self_values: Shared<'a, u16>,
    cross_keys: &'a [u16],
    cross_values: &'a [u16],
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
            let cache = index * c.kv_heads * self.room * hd;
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
                    let at = cache + (head * self.room + position) * hd;
                    let mut turned = [0.0; MAX_HEAD_WIDTH];
                    vec::rms_norm(key, &layer.self_key_norm, c.eps, &mut turned[..hd]);
                    turn(&mut turned[..hd], turns);
                    vec::narrow(&turned[..hd], self.self_keys.get_mut(at..at + hd));
                    vec::narrow(value, self.self_values.get_mut(at..at + hd));
                }
            }
            worker.barrier();
            for task in worker.chunks(count * c.heads, 1).map(|range| range.start) {
                let (token, head) = (task / c.heads, task % c.heads);
                let len = self.past + token + 1;
                let at = cache + head / (c.heads / c.kv_heads) * self.room * hd;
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
            if let Some(layer) = &layer.cross {
                self.add_and_normalize(worker, &layer.norm);
                layer.query.mul(worker, self.hidden, count, self.wide, self.scratch);
                let cross = c.heads * self.frames * hd;
                for task in worker.chunks(count * c.heads, 1).map(|range| range.start) {
                    let head = task % c.heads;
                    let query = self.wide.get_mut(self.row(task, hd));
                    let mut normalized = [0.0; MAX_HEAD_WIDTH];
                    vec::rms_norm(query, &layer.query_norm, c.eps, &mut normalized[..hd]);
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
                layer.out.mul(worker, self.inner, count, self.hidden, self.scratch);
            }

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

    fn attend(&self, worker: &Worker, query: &[f32], keys: &[u16], values: &[u16], out: &mut [f32]) {
        let stride = self.weights.len() / worker.count();
        let start = worker.index * stride;
        // SAFETY: 스레드마다 자기 부분만 쓴다.
        let weights = unsafe { self.weights.get_mut(start..start + keys.len() / query.len()) };
        attend(query, keys, values, 1.0 / (query.len() as f32).sqrt(), weights, out);
    }
}

/// 마지막 층의 출력에서 다음 토큰을 고르는 부분. 토큰 embedding을 점수를 내는 행렬로도 쓴다.
#[derive(Clone, Copy)]
pub(crate) struct Head<'a> {
    pub embedding: &'a Matrix,
    pub norm: &'a [f32],
    pub eps: f32,
    /// 있으면 점수를 모두 구하지 않고 가장 높은 토큰만 찾는다. 그러면 `logits`에는 점수가 남지 않는다.
    pub shortlist: Option<&'a Shortlist>,
}

impl Head<'_> {
    /// 자리 `wanted`개를 고를 때 쓰는 점수 배열의 크기.
    pub fn scores(&self, wanted: usize) -> usize {
        let count = wanted.min(SCORED);
        self.shortlist.map_or(count * self.embedding.rows(), |list| list.scratch(count).0)
    }

    /// 자리 `wanted`개를 고를 때 쓰는 작업 공간의 바이트 수.
    pub fn scratch(&self, wanted: usize) -> usize {
        let count = wanted.min(SCORED);
        self.shortlist.map_or(self.embedding.scratch(count), |list| list.scratch(count).1)
    }

    /// `state`의 `from`번째 줄부터 줄마다 점수가 가장 높은 토큰을 `best`에 쓴다. 마지막 묶음의 점수가 `logits`에 남는다.
    ///
    /// # Safety
    /// 모든 스레드가 같은 인자로 부르고, 배열을 쓰는 다른 코드가 없어야 한다. `state`를 쓴 스레드와는 barrier로 맞춰 둔다.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn choose(
        &self,
        worker: &Worker,
        state: Shared<f32>,
        from: usize,
        hidden: Shared<f32>,
        logits: Shared<f32>,
        best: Shared<u32>,
        scratch: Shared<u8>,
    ) {
        let (width, vocab, wanted) = (self.embedding.cols(), self.embedding.rows(), best.len());
        let row = |index: usize, width: usize| index * width..(index + 1) * width;
        for start in (0..wanted).step_by(SCORED) {
            let count = SCORED.min(wanted - start);
            // SAFETY: 줄마다 쓰는 범위가 겹치지 않고, 앞 단계에서 쓴 값만 읽는다.
            unsafe {
                for index in worker.chunks(count, 1).flatten() {
                    let state = state.get(row(from + start + index, width));
                    vec::rms_norm(state, self.norm, self.eps, hidden.get_mut(row(index, width)));
                }
                worker.barrier();
                if let Some(list) = self.shortlist {
                    let best = best.part(start..start + count);
                    list.best(worker, self.embedding, hidden, count, best, logits, scratch);
                    continue;
                }
                self.embedding.mul(worker, hidden, count, logits, scratch);
                for index in worker.chunks(count, 1).flatten() {
                    let token = vec::argmax(logits.get(row(index, vocab)));
                    best.get_mut(row(start + index, 1))[0] = token as u32;
                }
            }
            worker.barrier();
        }
    }
}

/// 다시 놓은 가중치의 바이트 수.
pub(crate) fn size(matrix: &Matrix) -> usize {
    matrix.bytes().len()
}

pub(crate) fn grow<T: Clone + Default>(buffer: &mut Vec<T>, len: usize) {
    if buffer.len() < len {
        buffer.resize(len, T::default());
    }
}
