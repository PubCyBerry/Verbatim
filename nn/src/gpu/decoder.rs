//! decoder를 GPU에서 실행한다. 계산하는 순서와 값의 배치는 CPU의 `decoder.rs`와 같다.
//!
//! 토큰마다 embedding을 올리고 점수만 읽어 온다. key와 value는 GPU에 있다.

use super::{
    Gpu, Inputs, Matrix, ops,
    ops::{Columns, Floats, Gate, Heads, LONGEST, Ops, Place, Reads, Rows, Size, Turned},
};
use crate::{
    Result,
    attention::Rope,
    decoder::{DecoderConfig, Names},
    generate::SCORED,
    gguf::{Gguf, Table},
    kernels::{Pool, vec},
};

/// 한 번에 계산하는 토큰의 수. 점수를 토큰마다 읽어 오므로 [`SCORED`]와 같게 둔다.
const BATCH: usize = SCORED;

struct Layer<G: Gpu> {
    self_norm: Place,
    self_in: Matrix<G>,
    /// query와 key의 정규화.
    self_norms: [Place; 2],
    self_out: Matrix<G>,
    cross: Option<Cross<G>>,
    ff_norm: Place,
    ff_in: Matrix<G>,
    ff_out: Matrix<G>,
    /// self-attention의 key와 value. `[key, value][kv_head][토큰][head_width]`
    state: G::Buffer,
}

struct Cross<G: Gpu> {
    norm: Place,
    query: Matrix<G>,
    query_norm: Place,
    input: Matrix<G>,
    key_norm: Place,
    out: Matrix<G>,
}

struct Space<G: Gpu> {
    state: G::Buffer,
    hidden: G::Buffer,
    wide: G::Buffer,
    inner: G::Buffer,
    queries: G::Buffer,
    inputs: Inputs<G>,
    scores: G::Buffer,
}

/// 음성을 읽는 attention의 상태.
struct Heard<G: Gpu> {
    /// 자리가 있는 프레임 수.
    room: usize,
    frames: usize,
    /// 층마다 `[key, value][head][room][head_width]`
    states: Vec<G::Buffer>,
    encoded: G::Buffer,
    wide: G::Buffer,
    inputs: Inputs<G>,
}

/// GPU에서 실행하는 decoder.
pub struct GpuDecoder<G: Gpu> {
    gpu: G,
    config: DecoderConfig,
    /// 토큰의 embedding을 읽는 표. 파일에서 바로 읽는다.
    table: Table,
    floats: G::Buffer,
    layers: Vec<Layer<G>>,
    norm: Place,
    embedding: Matrix<G>,
    turns: G::Buffer,
    /// 상태에 넣을 수 있는 토큰 수.
    room: usize,
    len: usize,
    space: Space<G>,
    heard: Option<Heard<G>>,
}

impl<G: Gpu> GpuDecoder<G> {
    pub fn load(mut gpu: G, gguf: &Gguf, config: &DecoderConfig, names: &Names, pool: &mut Pool) -> Result<Self> {
        let c = config.clone();
        let (width, heads, kv_heads) = (c.width, c.heads * c.head_width, c.kv_heads * c.head_width);
        // 이보다 긴 글은 CPU가 이어서 계산한다.
        let room = c.max_tokens.min(LONGEST[1]);
        let weight = |name: &str| format!("{name}.weight");
        let mut all = Floats::default();
        let mut pack = |gpu: &mut G, cols: usize, parts: &[(usize, String)]| -> Result<Matrix<G>> {
            let sources = parts.iter().map(|(rows, name)| Ok((*rows, gguf.source(name, &[cols, *rows])?)));
            Matrix::load(gpu, pool, cols, &sources.collect::<Result<Vec<_>>>()?)
        };
        let mut layers = Vec::new();
        for index in 0..c.layers {
            let name = |part: &str| weight(&format!("{}{index}.{part}", names.layer));
            let mut add = |part: &str, len: usize| Ok::<_, crate::Error>(all.add(gguf.floats(&name(part), &[len])?));
            let [query, key, value, out, query_norm, key_norm] = names.self_attention;
            let [gate, up, down] = names.ff;
            let cross = match names.cross_attention {
                Some((norm, [query, key, value, out, query_norm, key_norm])) => Some(Cross {
                    norm: add(norm, width)?,
                    query: pack(&mut gpu, width, &[(heads, name(query))])?,
                    query_norm: add(query_norm, c.head_width)?,
                    input: pack(&mut gpu, width, &[(heads, name(key)), (heads, name(value))])?,
                    key_norm: add(key_norm, c.head_width)?,
                    out: pack(&mut gpu, heads, &[(width, name(out))])?,
                }),
                None => None,
            };
            layers.push(Layer {
                cross,
                self_norm: add(names.self_norm, width)?,
                self_in: pack(
                    &mut gpu,
                    width,
                    &[(heads, name(query)), (kv_heads, name(key)), (kv_heads, name(value))],
                )?,
                self_norms: [add(query_norm, c.head_width)?, add(key_norm, c.head_width)?],
                self_out: pack(&mut gpu, heads, &[(width, name(out))])?,
                ff_norm: add(names.ff_norm, width)?,
                ff_in: pack(&mut gpu, width, &[(c.ff_width, name(gate)), (c.ff_width, name(up))])?,
                ff_out: pack(&mut gpu, c.ff_width, &[(width, name(down))])?,
                state: gpu.buffer(2 * kv_heads * room * 4)?,
            });
        }
        let norm = all.add(gguf.floats(&weight(names.norm), &[width])?);
        let embedding = pack(&mut gpu, width, &[(c.vocab, weight(names.embedding))])?;
        let floats = all.upload(&mut gpu)?;
        gpu.finish()?;
        let turns = gpu.buffer(room * c.head_width * 4)?;
        let table: Vec<f32> =
            Rope::new(c.rope_theta, c.head_width).turns(room).into_iter().flat_map(|(cos, sin)| [cos, sin]).collect();
        ops::write(&mut gpu, &turns, &table)?;

        let inner = c.ff_width.max(heads);
        let mut rows = |len: usize| gpu.buffer(BATCH * len * 4);
        let space = Space {
            state: rows(width)?,
            hidden: rows(width)?,
            wide: rows((2 * c.ff_width).max(heads + 2 * kv_heads))?,
            inner: rows(inner)?,
            queries: rows(heads)?,
            scores: rows(c.vocab)?,
            inputs: Inputs::new(&mut gpu, BATCH * inner.max(width))?,
        };
        Ok(Self {
            table: gguf.table(&weight(names.embedding), &[width, c.vocab])?,
            floats,
            layers,
            norm,
            embedding,
            turns,
            room,
            len: 0,
            space,
            heard: None,
            config: c,
            gpu,
        })
    }

    /// encoder의 출력(`[프레임][width]`)으로 새 전사를 시작한다.
    pub fn start(&mut self, encoded: &[f32]) -> Result<()> {
        let c = &self.config;
        let (width, heads) = (c.width, c.heads * c.head_width);
        let frames = encoded.len() / width;
        self.len = 0;
        if self.heard.as_ref().is_none_or(|heard| heard.room < frames) {
            self.heard = None;
            // 말하는 동안 음성이 조금씩 길어지므로 넉넉히 만든다.
            let room = frames.next_multiple_of(128);
            let gpu = &mut self.gpu;
            let states = self.layers.iter().map(|_| gpu.buffer(2 * heads * room * 4)).collect::<Result<_>>()?;
            self.heard = Some(Heard {
                room,
                frames,
                states,
                encoded: gpu.buffer(room * width * 4)?,
                wide: gpu.buffer(room * 2 * heads * 4)?,
                inputs: Inputs::new(gpu, room * width)?,
            });
        }
        let heard = self.heard.as_mut().ok_or("no room for the audio")?;
        heard.frames = frames;
        ops::write(&mut self.gpu, &heard.encoded, encoded)?;
        let h = Heads { count: frames, heads: c.heads, width: c.head_width };
        for (index, (layer, state)) in self.layers.iter().zip(&heard.states).enumerate() {
            let cross = layer.cross.as_ref().ok_or("the decoder does not read audio")?;
            if index == 0 {
                cross.input.quantize(&mut self.gpu, &heard.encoded, frames, &heard.inputs)?;
            }
            cross.input.mul(&mut self.gpu, &heard.inputs, frames, &heard.wide)?;
            let mut ops = Ops { gpu: &mut self.gpu, floats: &self.floats };
            for (part, norm) in [Some((cross.key_norm, c.eps)), None].into_iter().enumerate() {
                let from = Columns { data: &heard.wide, stride: 2 * heads, from: part * heads };
                let to = Rows { at: part * heads * heard.room, room: heard.room, first: 0 };
                ops.split(from, state, to, h, Turned { norm, turns: None })?;
            }
        }
        Ok(())
    }

    /// 토큰을 이어서 넣고, `from`번째부터 토큰마다 그다음에 올 가능성이 가장 높은 토큰을 `best`에 더한다. 마지막 묶음의 점수가
    /// `logits`에 남는다.
    pub fn advance(&mut self, tokens: &[u32], from: usize, best: &mut Vec<u32>, logits: &mut Vec<f32>) -> Result<()> {
        if self.len + tokens.len() > self.room {
            return Err("the text is too long for the GPU".into());
        }
        for (index, tokens) in tokens.chunks(BATCH).enumerate() {
            let from = from.saturating_sub(index * BATCH).min(tokens.len());
            self.step(tokens)?;
            self.len += tokens.len();
            if from == tokens.len() {
                continue;
            }
            let (s, vocab) = (&self.space, self.config.vocab);
            let mut ops = Ops { gpu: &mut self.gpu, floats: &self.floats };
            ops.norm(&s.state, &s.hidden, tokens.len(), self.norm, self.config.eps)?;
            self.embedding.quantize(&mut self.gpu, &s.hidden, tokens.len(), &s.inputs)?;
            self.embedding.mul(&mut self.gpu, &s.inputs, tokens.len(), &s.scores)?;
            logits.resize((tokens.len() - from) * vocab, 0.0);
            ops::read(&mut self.gpu, &s.scores, from * vocab, logits)?;
            best.extend(logits.chunks_exact(vocab).map(|row| vec::argmax(row) as u32));
        }
        Ok(())
    }

    /// 모든 층을 계산해 `state`에 둔다.
    fn step(&mut self, tokens: &[u32]) -> Result<()> {
        let (c, s) = (&self.config, &self.space);
        let (count, width, eps) = (tokens.len(), c.width, c.eps);
        let (heads, kv_heads) = (c.heads * c.head_width, c.kv_heads * c.head_width);
        let mut rows = vec![0.0; count * width];
        tokens.iter().zip(rows.chunks_exact_mut(width)).for_each(|(token, row)| self.table.row(*token as usize, row));
        ops::write(&mut self.gpu, &s.state, &rows)?;

        let scale = 1.0 / (c.head_width as f32).sqrt();
        let size = Size { rows: count, width };
        let queries = Heads { count, heads: c.heads, width: c.head_width };
        let keys = Heads { heads: c.kv_heads, ..queries };
        let multiply = |gpu: &mut G, matrix: &Matrix<G>, x: &G::Buffer, out: &G::Buffer| -> Result<()> {
            matrix.quantize(gpu, x, count, &s.inputs)?;
            matrix.mul(gpu, &s.inputs, count, out)
        };
        for (index, layer) in self.layers.iter().enumerate() {
            let mut ops = Ops { gpu: &mut self.gpu, floats: &self.floats };
            ops.norm(&s.state, &s.hidden, count, layer.self_norm, eps)?;
            multiply(ops.gpu, &layer.self_in, &s.hidden, &s.wide)?;
            let turns = Some((&self.turns, self.len));
            let from = |from| Columns { data: &s.wide, stride: heads + 2 * kv_heads, from };
            let [query_norm, key_norm] = layer.self_norms.map(|norm| Some((norm, eps)));
            let own = Rows { at: 0, room: count, first: 0 };
            ops.split(from(0), &s.queries, own, queries, Turned { norm: query_norm, turns })?;
            let (room, values) = (self.room, kv_heads * self.room);
            let to = |at| Rows { at, room, first: self.len };
            ops.split(from(heads), &layer.state, to(0), keys, Turned { norm: key_norm, turns })?;
            let plain = Turned { norm: None, turns: None };
            ops.split(from(heads + kv_heads), &layer.state, to(values), keys, plain)?;
            let (length, share, position) = (self.len + count, c.heads / c.kv_heads, Some(self.len));
            let reads = Reads { keys: 0, values, room, length, share, position, window: None, scale };
            ops.attend(&s.queries, &layer.state, &s.inner, queries, reads)?;
            multiply(ops.gpu, &layer.self_out, &s.inner, &s.hidden)?;
            ops.add(&s.hidden, &s.state, size, None, 1.0)?;

            if let Some(cross) = &layer.cross {
                let heard = self.heard.as_ref().ok_or("no audio to read")?;
                ops.norm(&s.state, &s.hidden, count, cross.norm, eps)?;
                multiply(ops.gpu, &cross.query, &s.hidden, &s.wide)?;
                let from = Columns { data: &s.wide, stride: heads, from: 0 };
                let how = Turned { norm: Some((cross.query_norm, eps)), turns: None };
                ops.split(from, &s.queries, own, queries, how)?;
                let (room, length) = (heard.room, heard.frames);
                let reads = Reads {
                    keys: 0,
                    values: heads * room,
                    room,
                    length,
                    share: 1,
                    position: None,
                    window: None,
                    scale,
                };
                ops.attend(&s.queries, &heard.states[index], &s.inner, queries, reads)?;
                multiply(ops.gpu, &cross.out, &s.inner, &s.hidden)?;
                ops.add(&s.hidden, &s.state, size, None, 1.0)?;
            }

            ops.norm(&s.state, &s.hidden, count, layer.ff_norm, eps)?;
            multiply(ops.gpu, &layer.ff_in, &s.hidden, &s.wide)?;
            ops.gate(&s.wide, &s.inner, Size { rows: count, width: c.ff_width }, None, Gate::Swiglu)?;
            multiply(ops.gpu, &layer.ff_out, &s.inner, &s.hidden)?;
            ops.add(&s.hidden, &s.state, size, None, 1.0)?;
        }
        Ok(())
    }

    /// 상태에서 앞의 토큰 `len`개만 남긴다.
    pub fn truncate(&mut self, len: usize) {
        self.len = self.len.min(len);
    }

    /// 앞서 읽은 음성이 차지하는 메모리를 돌려주고, 가중치를 그래픽 메모리에서 내보낸다. 다음에 쓰면 저절로 돌아온다.
    pub fn trim(&mut self) {
        self.heard = None;
        self.len = 0;
        // 장치를 잃었으면 다음 계산이 오류를 돌려준다.
        _ = self.gpu.rest();
    }
}
