//! Gemma 4를 GPU에서 실행한다. 계산하는 순서와 값의 배치는 CPU의 `model.rs`와 같다.
//!
//! 토큰마다 embedding과 층마다 따로 더할 값을 올리고 고른 토큰만 읽어 온다. key와 value는 모두 GPU에 남기므로 어디로든 되돌릴 수
//! 있다.

use std::path::PathBuf;

use super::{config::Config, model::Gemma4};
use crate::{
    Error, Result,
    attention::Rope,
    generate::{Insert, Model, SCORED},
    gguf::{Gguf, Table},
    gpu::{
        Gpu, Inputs, Matrix,
        ops::{self, Columns, Floats, Gate, Heads, LONGEST, Ops, Place, Reads, Rows, Size, Turned},
    },
    kernels::{self, Pool, Shared, vec},
    prefix::Saved,
};

/// 한 번에 계산하는 토큰의 수.
const BATCH: usize = 128;

struct Layer<G: Gpu> {
    attention_in: Matrix<G>,
    /// query의 정규화. key를 만드는 층이면 key의 정규화도 있다.
    query_norm: Place,
    key_norm: Option<Place>,
    attention_out: Matrix<G>,
    /// attention의 앞과 뒤, feed-forward의 앞과 뒤, 층마다의 embedding을 더하기 전의 정규화.
    norms: [Place; 5],
    ff_in: Matrix<G>,
    ff_out: Matrix<G>,
    side_in: Matrix<G>,
    side_out: Matrix<G>,
    scale: f32,
    /// 읽을 key와 value가 있는 [`GpuGemma4::caches`]의 자리.
    cache: usize,
}

struct Space<G: Gpu> {
    state: G::Buffer,
    hidden: G::Buffer,
    wide: G::Buffer,
    inner: G::Buffer,
    queries: G::Buffer,
    /// `[토큰][층][side]`. 파일에서 읽은 값과, 층마다 더할 값.
    own: G::Buffer,
    side: G::Buffer,
    inputs: Inputs<G>,
    scores: G::Buffer,
    best: G::Buffer,
}

/// GPU에서 실행하는 Gemma 4.
struct GpuGemma4<G: Gpu> {
    gpu: G,
    config: Config,
    /// 토큰의 embedding을 읽는 데 쓴다.
    rows: kernels::Matrix,
    embedding: Matrix<G>,
    side: Table,
    project: Matrix<G>,
    side_norm: Place,
    floats: G::Buffer,
    layers: Vec<Layer<G>>,
    norm: Place,
    /// value를 정규화할 때 쓰는 1. 모든 토큰을 읽는 층과 창만 읽는 층의 것이다.
    ones: [Place; 2],
    turns: [G::Buffer; 2],
    /// key와 value를 만드는 층마다 `[key, value][kv_head][room][head_width]`
    caches: Vec<G::Buffer>,
    /// 상태에 넣을 수 있는 토큰의 수.
    room: usize,
    len: usize,
    space: Space<G>,
}

impl<G: Gpu> GpuGemma4<G> {
    fn load(mut gpu: G, gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Self> {
        let c = config.clone();
        let (width, sides) = (c.width, c.layers.len() * c.side);
        let room = c.max_tokens.min(LONGEST[1]);
        let mut all = Floats::default();
        let mut pack = |gpu: &mut G, cols: usize, parts: &[(usize, String)]| {
            // 만들어 둔 파일에는 커널의 순서로 놓은 것만 있다.
            if gguf.is_bundle() {
                let packed = gguf.matrix(pool, cols, parts)?;
                return Matrix::copy(gpu, pool, &packed);
            }
            let sources = parts.iter().map(|(rows, name)| Ok((*rows, gguf.source(name, &[cols, *rows])?)));
            Matrix::load(gpu, pool, cols, &sources.collect::<Result<Vec<_>>>()?)
        };
        let (mut layers, mut caches) = (Vec::new(), Vec::new());
        // 읽는 범위가 같은 층이 마지막으로 만든 것의 자리.
        let mut last = [None; 2];
        for (index, (reads, &ff_width)) in c.layers.iter().zip(&c.ff_widths).enumerate() {
            let name = |part: &str| format!("blk.{index}.{part}.weight");
            let mut add = |part: &str, len: usize| Ok::<_, Error>(all.add(gguf.floats(&name(part), &[len])?));
            let which = usize::from(reads.window);
            let hd = c.head_widths[which];
            if reads.own {
                last[which] = Some(caches.len());
                caches.push(gpu.buffer(2 * c.kv_heads * room * hd * 4)?);
            }
            let parts = [("attn_q", c.heads), ("attn_k", c.kv_heads), ("attn_v", c.kv_heads)];
            let parts = parts.map(|(part, heads)| (heads * hd, name(part)));
            layers.push(Layer {
                attention_in: pack(&mut gpu, width, if reads.own { &parts } else { &parts[..1] })?,
                query_norm: add("attn_q_norm", hd)?,
                key_norm: if reads.own { Some(add("attn_k_norm", hd)?) } else { None },
                attention_out: pack(&mut gpu, c.heads * hd, &[(width, name("attn_output"))])?,
                norms: [
                    add("attn_norm", width)?,
                    add("post_attention_norm", width)?,
                    add("ffn_norm", width)?,
                    add("post_ffw_norm", width)?,
                    add("post_norm", width)?,
                ],
                ff_in: pack(&mut gpu, width, &[(ff_width, name("ffn_gate")), (ff_width, name("ffn_up"))])?,
                ff_out: pack(&mut gpu, ff_width, &[(width, name("ffn_down"))])?,
                side_in: pack(&mut gpu, width, &[(c.side, name("inp_gate"))])?,
                side_out: pack(&mut gpu, c.side, &[(width, name("proj"))])?,
                scale: gguf.floats(&name("layer_output_scale"), &[1])?[0],
                cache: last[which].ok_or("a layer has no keys to read")?,
            });
        }
        let project = pack(&mut gpu, width, &[(sides, "per_layer_model_proj.weight".to_owned())])?;
        let rows = gguf.grid_matrix(pool, width, &[(c.vocab, "token_embd.weight".to_owned())])?;
        let embedding = Matrix::copy(&mut gpu, pool, &rows)?;

        let [full, window] = [0, 1].map(|kind| Rope::new(c.thetas[kind], c.head_widths[kind]));
        let ropes = [full.slowed(gguf.floats("rope_freqs.weight", &[c.head_widths[0] / 2])?), window];
        let mut turns = Vec::new();
        for (rope, hd) in ropes.iter().zip(c.head_widths) {
            let table: Vec<f32> = rope.turns(room).into_iter().flat_map(|(cos, sin)| [cos, sin]).collect();
            let buffer = gpu.buffer(room * hd * 4)?;
            ops::write(&mut gpu, &buffer, &table)?;
            turns.push(buffer);
        }
        let turns = turns.try_into().map_err(|_| "two kinds of layers are needed")?;
        let side_norm = all.add(gguf.floats("per_layer_proj_norm.weight", &[c.side])?);
        let norm = all.add(gguf.floats("output_norm.weight", &[width])?);
        let ones = c.head_widths.map(|hd| all.add(&vec![1.0; hd]));
        let floats = all.upload(&mut gpu)?;

        let matrices = || {
            let own = |l: &Layer<G>| {
                [&l.attention_in, &l.attention_out, &l.ff_in, &l.ff_out, &l.side_in, &l.side_out]
                    .map(|matrix| (matrix.rows(), matrix.cols()))
            };
            layers.iter().flat_map(own).chain([(project.rows(), project.cols())])
        };
        let wide = matrices().map(|(rows, _)| rows).max().unwrap_or(0);
        let inner = matrices().map(|(_, cols)| cols).max().unwrap_or(0).max(width);
        let mut lines = |len: usize| gpu.buffer(BATCH * len * 4);
        let space = Space {
            state: lines(width)?,
            hidden: lines(width)?,
            wide: lines(wide)?,
            inner: lines(inner)?,
            queries: lines(c.heads * c.head_widths[0].max(c.head_widths[1]))?,
            own: lines(sides)?,
            side: lines(sides)?,
            scores: gpu.buffer(SCORED * c.vocab * 4)?,
            best: gpu.buffer(SCORED * 4)?,
            inputs: Inputs::new(&mut gpu, BATCH * inner)?,
        };
        gpu.finish()?;
        Ok(Self {
            side: gguf.grid_table("per_layer_token_embd.weight", &[sides, c.vocab])?,
            config: c,
            rows,
            embedding,
            project,
            side_norm,
            floats,
            layers,
            norm,
            ones,
            turns,
            caches,
            room,
            len: 0,
            space,
            gpu,
        })
    }

    /// 토큰을 이어서 넣고 `from`번째부터 고른 토큰을 `best`에 더한다. `logits`가 있으면 마지막 묶음의 점수를 쓴다.
    fn advance(
        &mut self,
        pool: &mut Pool,
        tokens: &[u32],
        from: usize,
        best: &mut Vec<u32>,
        mut logits: Option<&mut Vec<f32>>,
    ) -> Result<()> {
        if self.len + tokens.len() > self.room {
            return Err("the text is too long for the GPU".into());
        }
        for (index, tokens) in tokens.chunks(BATCH).enumerate() {
            let from = from.saturating_sub(index * BATCH).min(tokens.len());
            self.embed(pool, tokens)?;
            let count = tokens.len();
            for index in 0..self.layers.len() {
                // 뒤의 층은 다음 토큰에 남기는 것이 없으므로 고를 토큰이 있을 때만 계산한다.
                if from < count || self.config.layers[index].own {
                    self.layer(index, count)?;
                }
            }
            self.len += count;
            for first in (from..count).step_by(SCORED) {
                self.choose(first, SCORED.min(count - first), best, logits.as_deref_mut())?;
            }
        }
        Ok(())
    }

    /// `state`에 토큰의 embedding을, `side`에 층마다 더할 값을 쓴다.
    fn embed(&mut self, pool: &mut Pool, tokens: &[u32]) -> Result<()> {
        let (c, s) = (&self.config, &self.space);
        let (count, width, sides) = (tokens.len(), c.width, c.layers.len() * c.side);
        let (mut state, mut own) = (vec![0.0; count * width], vec![0.0; count * sides]);
        let (to_state, to_own) = (Shared::new(&mut state), Shared::new(&mut own));
        let (rows, table) = (&self.rows, &self.side);
        let scale = |values: &mut [f32], by: usize| {
            let by = (by as f32).sqrt();
            values.iter_mut().for_each(|value| *value *= by);
        };
        pool.run(&|worker| {
            for index in worker.chunks(count, 1).flatten() {
                // SAFETY: 토큰마다 자기 자리에만 쓴다.
                let (state, own) = unsafe {
                    (
                        to_state.get_mut(index * width..(index + 1) * width),
                        to_own.get_mut(index * sides..(index + 1) * sides),
                    )
                };
                rows.row(tokens[index] as usize, state);
                scale(state, width);
                table.row(tokens[index] as usize, own);
                scale(own, c.side);
            }
        });
        ops::write(&mut self.gpu, &s.state, &state)?;
        ops::write(&mut self.gpu, &s.own, &own)?;
        self.project.quantize(&mut self.gpu, &s.state, count, &s.inputs)?;
        self.project.mul(&mut self.gpu, &s.inputs, count, &s.wide)?;
        let mut ops = Ops { gpu: &mut self.gpu, floats: &self.floats };
        let by = 1.0 / (width as f32).sqrt();
        ops.side(&s.wide, &s.own, &s.side, [count, c.layers.len()], self.side_norm, [c.eps, by])
    }

    fn layer(&mut self, index: usize, count: usize) -> Result<()> {
        let (c, s, layer) = (&self.config, &self.space, &self.layers[index]);
        let (width, eps, which) = (c.width, c.eps, usize::from(c.layers[index].window));
        let hd = c.head_widths[which];
        let size = Size { rows: count, width };
        let mut ops = Ops { gpu: &mut self.gpu, floats: &self.floats };
        let multiply = |gpu: &mut G, matrix: &Matrix<G>, x: &G::Buffer, out: &G::Buffer| -> Result<()> {
            matrix.quantize(gpu, x, count, &s.inputs)?;
            matrix.mul(gpu, &s.inputs, count, out)
        };

        ops.norm(&s.state, &s.hidden, count, layer.norms[0], eps)?;
        multiply(ops.gpu, &layer.attention_in, &s.hidden, &s.wide)?;
        let from = |from| Columns { data: &s.wide, stride: layer.attention_in.rows(), from };
        let turned = |norm| Turned { norm: Some((norm, eps)), turns: Some((&self.turns[which], self.len)) };
        let queries = Heads { count, heads: c.heads, width: hd };
        let own = Rows { at: 0, room: count, first: 0 };
        ops.split(from(0), &s.queries, own, queries, turned(layer.query_norm))?;
        let (cache, room) = (&self.caches[layer.cache], self.room);
        let values = c.kv_heads * room * hd;
        if let Some(norm) = layer.key_norm {
            let keys = Heads { heads: c.kv_heads, ..queries };
            let to = |at| Rows { at, room, first: self.len };
            let (key, value) = (c.heads * hd, (c.heads + c.kv_heads) * hd);
            ops.split(from(key), cache, to(0), keys, turned(norm))?;
            let plain = Turned { norm: Some((self.ones[which], eps)), turns: None };
            ops.split(from(value), cache, to(values), keys, plain)?;
        }
        let reads = Reads {
            keys: 0,
            values,
            room,
            length: self.len + count,
            share: c.heads / c.kv_heads,
            position: Some(self.len),
            window: c.layers[index].window.then_some(c.window),
            scale: 1.0,
        };
        ops.attend(&s.queries, cache, &s.inner, queries, reads)?;
        multiply(ops.gpu, &layer.attention_out, &s.inner, &s.hidden)?;
        ops.norm(&s.hidden, &s.inner, count, layer.norms[1], eps)?;
        ops.accumulate(&s.inner, &s.state, size, 1.0)?;

        ops.norm(&s.state, &s.hidden, count, layer.norms[2], eps)?;
        multiply(ops.gpu, &layer.ff_in, &s.hidden, &s.wide)?;
        ops.gate(&s.wide, &s.inner, Size { rows: count, width: layer.ff_out.cols() }, None, Gate::Geglu)?;
        multiply(ops.gpu, &layer.ff_out, &s.inner, &s.hidden)?;
        ops.norm(&s.hidden, &s.inner, count, layer.norms[3], eps)?;
        ops.accumulate(&s.inner, &s.state, size, 1.0)?;

        multiply(ops.gpu, &layer.side_in, &s.state, &s.wide)?;
        let side = Columns { data: &s.side, stride: c.layers.len() * c.side, from: index * c.side };
        ops.pick(&s.wide, side, &s.inner, Size { rows: count, width: c.side })?;
        multiply(ops.gpu, &layer.side_out, &s.inner, &s.hidden)?;
        ops.norm(&s.hidden, &s.inner, count, layer.norms[4], eps)?;
        ops.accumulate(&s.inner, &s.state, size, layer.scale)
    }

    /// `state`의 `first`번째 줄부터 `count`줄의 다음 토큰을 고른다.
    fn choose(&mut self, first: usize, count: usize, best: &mut Vec<u32>, logits: Option<&mut Vec<f32>>) -> Result<()> {
        let (c, s) = (&self.config, &self.space);
        let mut ops = Ops { gpu: &mut self.gpu, floats: &self.floats };
        ops.norm_from(&s.state, first, &s.hidden, count, self.norm, c.eps)?;
        self.embedding.quantize(ops.gpu, &s.hidden, count, &s.inputs)?;
        self.embedding.mul(ops.gpu, &s.inputs, count, &s.scores)?;
        ops.best(&s.scores, &s.best, Size { rows: count, width: c.vocab })?;
        if let Some(logits) = logits {
            logits.resize(count * c.vocab, 0.0);
            ops::read(&mut self.gpu, &s.scores, 0, logits)?;
            // 순서가 바뀌지 않으므로 고른 토큰은 그대로다.
            logits.iter_mut().for_each(|x| *x /= c.cap);
            vec::tanh(logits);
            logits.iter_mut().for_each(|x| *x *= c.cap);
        }
        let mut picked = [0; SCORED * 4];
        self.gpu.read(&s.best, 0, &mut picked[..count * 4])?;
        best.extend(picked[..count * 4].as_chunks().0.iter().map(|bytes| u32::from_le_bytes(*bytes)));
        Ok(())
    }
}

/// GPU에서 실행하다가 실패하면 CPU가 같은 토큰을 다시 읽어 이어받는 모델.
pub struct OnGpu<G: Gpu> {
    gpu: Option<GpuGemma4<G>>,
    /// `gpu`가 실패할 때까지 읽지 않는다.
    cpu: Option<Gemma4>,
    path: PathBuf,
    config: Config,
    /// 상태에 들어 있는 토큰.
    tokens: Vec<u32>,
    keep_logits: bool,
    best: Vec<u32>,
    logits: Vec<f32>,
    /// 저장해 둔 자리([`Model::mark`]). CPU가 이어받을 때 같은 자리를 저장한다.
    marked: Option<usize>,
    /// CPU도 이어받지 못한 까닭. 다시 열기 전에는 지우지 않는다.
    error: Option<String>,
}

impl<G: Gpu> OnGpu<G> {
    /// `path`는 `gguf`를 연 파일이다. GPU가 실패하면 다시 연다.
    pub fn load(gpu: G, gguf: &Gguf, path: PathBuf, config: &Config, pool: &mut Pool) -> Result<Self> {
        Ok(Self {
            gpu: Some(GpuGemma4::load(gpu, gguf, config, pool)?),
            cpu: None,
            path,
            config: config.clone(),
            tokens: Vec::new(),
            keep_logits: true,
            best: Vec::new(),
            logits: Vec::new(),
            marked: None,
            error: None,
        })
    }

    /// CPU용 모델을 읽어 지금까지의 토큰을 넣는다.
    fn give_up(&mut self, pool: &mut Pool) {
        self.gpu = None;
        let opened = Gguf::open(&self.path).and_then(|gguf| Gemma4::load(&gguf, &self.config, pool));
        match opened {
            Ok(mut cpu) => {
                let (before, after) = self.tokens.split_at(self.marked.unwrap_or(0));
                cpu.advance(pool, before, None, before.len());
                if self.marked.is_some() {
                    cpu.mark();
                }
                cpu.advance(pool, after, None, after.len());
                self.cpu = Some(cpu);
            }
            Err(e) => self.error = Some(format!("the GPU failed and the CPU cannot take over: {e}")),
        }
    }
}

impl<G: Gpu> Model for OnGpu<G> {
    fn advance(&mut self, pool: &mut Pool, tokens: &[u32], insert: Option<Insert>, from: usize) -> &[u32] {
        assert!(insert.is_none(), "this model reads only text");
        assert!(self.len() + tokens.len() <= self.config.max_tokens, "too many tokens");
        if let Some(gpu) = &mut self.gpu {
            self.best.clear();
            let logits = self.keep_logits.then_some(&mut self.logits);
            if gpu.advance(pool, tokens, from, &mut self.best, logits).is_ok() {
                self.tokens.extend_from_slice(tokens);
                return &self.best;
            }
            self.give_up(pool);
        }
        if let Some(cpu) = &mut self.cpu {
            return cpu.advance(pool, tokens, None, from);
        }
        // 해독을 바로 끝낸다. 부르는 쪽은 `failure`로 안다.
        self.best.clear();
        self.best.resize(tokens.len().saturating_sub(from), self.config.end);
        self.logits.clear();
        self.logits.resize(self.best.len() * self.config.vocab, 0.0);
        &self.best
    }

    fn truncate(&mut self, len: usize) -> usize {
        if let Some(cpu) = &mut self.cpu {
            return cpu.truncate(len);
        }
        self.tokens.truncate(len);
        self.marked = self.marked.filter(|&marked| marked <= self.tokens.len());
        if let Some(gpu) = &mut self.gpu {
            gpu.len = self.tokens.len();
        }
        self.tokens.len()
    }

    fn rewind(&self) -> usize {
        self.cpu.as_ref().map_or(usize::MAX, Model::rewind)
    }

    fn len(&self) -> usize {
        self.cpu.as_ref().map_or(self.tokens.len(), Model::len)
    }

    fn max_tokens(&self) -> usize {
        self.config.max_tokens
    }

    fn end(&self) -> u32 {
        self.config.end
    }

    fn logits(&self, index: usize) -> &[f32] {
        let vocab = self.config.vocab;
        self.cpu.as_ref().map_or_else(|| &self.logits[index * vocab..][..vocab], |cpu| cpu.logits(index))
    }

    fn keep_logits(&mut self, keep: bool) {
        self.keep_logits = keep;
    }

    fn mark(&mut self) {
        match &mut self.cpu {
            Some(cpu) => cpu.mark(),
            None => self.marked = Some(self.tokens.len()),
        }
    }

    /// GPU로 연 모델은 상태를 파일로 남기지 않는다. 다시 읽는 편이 빠르다.
    fn save_state(&self, _out: &mut Vec<u8>) {}

    fn load_state(&mut self, _len: usize, _saved: &mut Saved) -> Option<()> {
        None
    }

    fn trim(&mut self) {
        self.tokens.clear();
        self.marked = None;
        self.logits = Vec::new();
        if let Some(cpu) = &mut self.cpu {
            cpu.trim();
        }
        if let Some(gpu) = &mut self.gpu {
            gpu.len = 0;
            // 장치를 잃었으면 다음 계산이 오류를 돌려준다.
            _ = gpu.gpu.rest();
        }
    }

    fn memory(&self) -> Vec<(&'static str, usize)> {
        self.cpu.as_ref().map_or_else(Vec::new, Model::memory)
    }

    fn on_gpu(&self) -> bool {
        self.gpu.is_some()
    }

    fn failure(&self) -> Option<&str> {
        self.error.as_deref()
    }
}
