//! encoder의 출력에서 토큰을 찾는 transducer. 토큰마다 다음에 볼 프레임까지의 거리도 함께 고른다(TDT).

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    file::File,
    linear::{Linear, Scratch},
};
use crate::{
    Result,
    kernels::{Matrix, Pool, Shared, vec},
};

/// decoder가 읽는 앞선 토큰의 수.
const CONTEXT: usize = 6;
/// 첫 convolution이 한 번에 읽는 토큰의 수와, 두 번째 convolution이 읽는 첫 convolution의 출력 수.
const FIRST: usize = 3;
const SECOND: usize = CONTEXT + 1 - FIRST;
/// 첫 convolution은 channel을 이만큼씩 묶어 묶음 안에서만 섞는다.
const GROUP: usize = 4;
/// 아무것도 적지 않는 토큰.
const BLANK: u32 = 0;
/// 한 프레임에서 이어서 낼 수 있는 토큰의 수.
const MOST_AT_ONCE: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub id: u32,
    /// encoder의 출력 프레임. 하나가 40 ms다.
    pub frame: usize,
    /// 로그 확률.
    pub score: f32,
}

/// 앞선 토큰을 읽어 다음 토큰의 점수를 내는 부분.
pub struct Decoder {
    embedding: Matrix,
    /// `[출력][묶음의 channel x FIRST]`
    first: Vec<f32>,
    /// `[SECOND][width]`
    second: Vec<f32>,
    second_bias: Vec<f32>,
    widen: Linear,
    narrow: Linear,
    gate: f32,
    language: Vec<f32>,
    /// encoder의 출력과 decoder의 출력을 같은 크기로 바꾸는 행렬.
    listen: Linear,
    recall: Linear,
    tokens: Linear,
    steps: Linear,
    width: usize,
    small: Small,
}

/// 작은 행렬곱. 스레드를 나누는 비용이 더 커서 스레드 하나로 한다.
struct Small {
    pool: Pool,
    scratch: Scratch,
}

/// 앞선 토큰과, 그것을 읽은 decoder의 출력.
#[derive(Clone)]
struct State {
    context: [u32; CONTEXT],
    out: Vec<f32>,
}

/// 찾는 도중의 글 하나.
#[derive(Clone)]
struct Path {
    state: State,
    score: f32,
    tokens: Vec<Token>,
    /// 마지막 토큰을 아직 `state`에 넣지 않았는지 여부. 살아남은 것만 넣어 계산을 줄인다.
    pending: bool,
}

/// `x -= ln(sum(exp(x)))`
fn log_softmax(x: &mut [f32], work: &mut Vec<f32>) {
    let max = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    work.clear();
    work.extend(x.iter().map(|x| x - max));
    vec::exp(work);
    let total = max + work.iter().sum::<f32>().ln();
    x.iter_mut().for_each(|x| *x -= total);
}

/// 같은 글이 이미 있으면 확률을 더하고, 없으면 새로 넣는다.
fn put(paths: &mut Vec<Path>, path: Path) {
    let ids = |path: &Path| path.tokens.iter().map(|token| token.id).collect::<Vec<_>>();
    let same = |other: &&mut Path| other.tokens.len() == path.tokens.len() && ids(other) == ids(&path);
    match paths.iter_mut().find(same) {
        Some(other) => {
            let (high, low) = (other.score.max(path.score), other.score.min(path.score));
            other.score = high + (low - high).exp().ln_1p();
        }
        None => paths.push(path),
    }
}

/// 큰 값부터 `most`개의 (값, 번호). 같은 값이면 앞의 것이 먼저다.
fn highest(values: impl Iterator<Item = f32>, most: usize) -> Vec<(f32, usize)> {
    let mut top: Vec<(f32, usize)> = Vec::with_capacity(most + 1);
    for (index, value) in values.enumerate() {
        if top.len() < most || top.last().is_some_and(|last| value > last.0) {
            let at = top.iter().position(|other| value > other.0).unwrap_or(top.len());
            top.insert(at, (value, index));
            top.truncate(most);
        }
    }
    top
}

impl Small {
    /// 입력 `x.len() / linear.cols`행을 곱한다.
    fn run(&mut self, linear: &Linear, x: &[f32]) -> Vec<f32> {
        let n = x.len() / linear.cols;
        let mut out = vec![0f32; n * linear.rows];
        self.scratch.fit(linear, n);
        let (x, shared, scratch) = (Shared::read_only(x), Shared::new(&mut out), self.scratch.share());
        // SAFETY: 배열은 이 호출에서만 쓴다.
        self.pool.run(&|worker| unsafe { linear.run(worker, x, n, shared, scratch) });
        out
    }
}

impl Decoder {
    /// `encoded`는 encoder의 출력 한 행의 크기다.
    pub fn load(file: &File, pool: &mut Pool, encoded: usize) -> Result<Self> {
        let vocabulary = file.pieces.len();
        if file.number("n_langs")? != 1 || file.number("shared")? != vocabulary {
            return Err("only models of one language are supported".into());
        }
        if (file.number("context")?, file.number("dec_conv2_k")?) != (CONTEXT, SECOND)
            || file.has("decoder.lstm.weight_ih_l0")
        {
            return Err("unsupported TinyASR decoder".into());
        }
        let width = file.rows("decoder.conv.weight")?;
        if width == 0 || !width.is_multiple_of(GROUP) {
            return Err(format!("unsupported decoder width {width}").into());
        }
        let second = file.floats("decoder.conv2_dw.weight", width, SECOND)?;
        let joint = file.rows("joiner.encoder_proj.weight")?;
        let languages = file.floats("lang_dec.weight", file.rows("lang_dec.weight")?, width)?;
        let steps = file.rows("joiner.duration_linear.weight")?;
        if steps < 2 {
            return Err("the model has no durations".into());
        }
        let mut linear =
            |name: &str, rows: usize, cols: usize, bias: bool| Linear::load(file, pool, name, rows, cols, bias);
        Ok(Self {
            first: file.floats("decoder.conv.weight", width, GROUP * FIRST)?,
            second: super::front::transposed(&second, width),
            second_bias: file.floats("decoder.conv2_dw.bias", width, 1)?,
            widen: linear("decoder.conv2_in", width, width, true)?,
            narrow: linear("decoder.conv2_out", width, width / 2, false)?,
            gate: file.scalar("decoder.conv2_gate.g")?,
            language: languages[..width].to_vec(),
            listen: linear("joiner.encoder_proj", joint, encoded, true)?,
            recall: linear("joiner.decoder_proj", joint, width, true)?,
            tokens: linear("joiner.output_linear", vocabulary, joint, true)?,
            steps: linear("joiner.duration_linear", steps, joint, true)?,
            embedding: file.matrix(pool, "decoder.embedding.weight", vocabulary, width, None)?,
            width,
            small: Small { pool: Pool::new(1), scratch: Scratch::default() },
        })
    }

    /// 다시 놓은 가중치의 바이트 수.
    pub fn size(&self) -> usize {
        let linears = [&self.widen, &self.narrow, &self.listen, &self.recall, &self.tokens, &self.steps];
        linears.map(Linear::size).iter().sum::<usize>() + self.embedding.bytes().len()
    }

    /// 앞선 토큰마다 decoder의 출력을 구한다.
    fn recall(&mut self, contexts: &[[u32; CONTEXT]]) -> Vec<Vec<f32>> {
        if contexts.is_empty() {
            return Vec::new();
        }
        let width = self.width;
        // 마지막 자리의 첫 convolution의 출력과, 두 번째 convolution의 출력.
        let (mut last, mut mixed) = (Vec::new(), Vec::new());
        let mut rows = vec![0f32; CONTEXT * width];
        for context in contexts {
            for (row, token) in rows.chunks_exact_mut(width).zip(context) {
                self.embedding.row(*token as usize, row);
            }
            let mut sums = self.second_bias.clone();
            let mut out = vec![0f32; width];
            for (at, second) in self.second.chunks_exact(width).enumerate() {
                for (channel, (out, weights)) in
                    out.iter_mut().zip(self.first.as_chunks::<{ GROUP * FIRST }>().0).enumerate()
                {
                    let start = channel / GROUP * GROUP;
                    let mut sum = 0.0;
                    for (input, weights) in weights.as_chunks::<FIRST>().0.iter().enumerate() {
                        for (step, weight) in weights.iter().enumerate() {
                            sum += weight * rows[(at + step) * width + start + input];
                        }
                    }
                    *out = sum.max(0.0);
                }
                vec::mul_add(&out, second, &mut sums);
            }
            last.extend(out);
            mixed.extend(sums);
        }
        let wide = self.small.run(&self.widen, &mixed);
        let half = width / 2;
        let mut gated = Vec::with_capacity(contexts.len() * half);
        for wide in wide.chunks_exact(width) {
            let (values, gates) = wide.split_at(half);
            let mut gates = gates.to_vec();
            vec::silu(&mut gates);
            gated.extend(gates.iter().zip(values).map(|(gate, value)| gate * value));
        }
        let narrow = self.small.run(&self.narrow, &gated);
        for (out, narrow) in last.chunks_exact_mut(width).zip(narrow.chunks_exact(width)) {
            vec::axpy(self.gate, narrow, out);
            vec::add(&self.language, out);
        }
        let out = self.small.run(&self.recall, &last);
        out.chunks_exact(self.recall.rows).map(<[f32]>::to_vec).collect()
    }

    fn start(&mut self) -> State {
        let context = [BLANK; CONTEXT];
        State { context, out: self.recall(&[context]).remove(0) }
    }

    /// 프레임 하나와 decoder의 출력마다 토큰의 점수와 거리의 점수를 구한다.
    fn join(&mut self, heard: &[f32], states: &[&State]) -> (Vec<f32>, Vec<f32>) {
        let mut hidden = Vec::with_capacity(states.len() * heard.len());
        for state in states {
            hidden.extend(heard.iter().zip(&state.out).map(|(a, b)| a + b));
        }
        vec::tanh(&mut hidden);
        (self.small.run(&self.tokens, &hidden), self.small.run(&self.steps, &hidden))
    }

    /// `pending`인 글의 마지막 토큰을 decoder에 넣는다.
    fn advance(&mut self, paths: &mut [Path]) {
        let mut waiting: Vec<&mut State> = Vec::new();
        for path in paths.iter_mut().filter(|path| path.pending) {
            path.pending = false;
            path.state.push(path.tokens.last().map_or(BLANK, |token| token.id));
            waiting.push(&mut path.state);
        }
        let contexts: Vec<_> = waiting.iter().map(|state| state.context).collect();
        let outs = self.recall(&contexts);
        waiting.into_iter().zip(outs).for_each(|(state, out)| state.out = out);
    }

    /// 프레임마다 점수가 가장 높은 토큰과 거리를 고른다. `stop`이 켜지면 `None`을 돌려준다.
    pub fn greedy(&mut self, encoded: &[f32], stop: &AtomicBool) -> Option<Vec<Token>> {
        let heard = self.small.run(&self.listen, encoded);
        let heard: Vec<&[f32]> = heard.chunks_exact(self.listen.rows).collect();
        let (mut state, mut tokens, mut work) = (self.start(), Vec::new(), Vec::new());
        let (mut frame, mut in_a_row) = (0, 0);
        while let Some(now) = heard.get(frame) {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let (mut scores, steps) = self.join(now, &[&state]);
            let best = vec::argmax(&scores);
            if best as u32 == BLANK {
                // 아무것도 적지 않으면 적어도 한 프레임은 나아간다.
                frame += 1 + vec::argmax(&steps[1..]);
                in_a_row = 0;
                continue;
            }
            log_softmax(&mut scores, &mut work);
            tokens.push(Token { id: best as u32, frame, score: scores[best] });
            state.push(best as u32);
            state.out = self.recall(&[state.context]).remove(0);
            let step = vec::argmax(&steps);
            in_a_row = if step == 0 { in_a_row + 1 } else { 0 };
            if in_a_row == MOST_AT_ONCE {
                (frame, in_a_row) = (frame + 1, 0);
            }
            frame += step;
        }
        Some(tokens)
    }

    /// 확률이 높은 글 `beam`개를 함께 이어 가며 가장 높은 것을 찾는다. `stop`이 켜지면 `None`을 돌려준다.
    pub fn beam(&mut self, encoded: &[f32], beam: usize, stop: &AtomicBool) -> Option<Vec<Token>> {
        let heard = self.small.run(&self.listen, encoded);
        let heard: Vec<&[f32]> = heard.chunks_exact(self.listen.rows).collect();
        // 프레임마다 거기에서 이어 갈 글. 끝을 지나면 마지막 칸에 모인다.
        let mut waiting: Vec<Vec<Path>> = vec![Vec::new(); heard.len() + 1];
        waiting[0].push(Path { state: self.start(), score: 0.0, tokens: Vec::new(), pending: false });
        let mut work = Vec::new();
        for (frame, now) in heard.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let after = |step: usize| (frame + step).min(heard.len());
            let mut paths = std::mem::take(&mut waiting[frame]);
            for _ in 0..=MOST_AT_ONCE {
                if paths.is_empty() {
                    break;
                }
                paths.sort_by(|a, b| b.score.total_cmp(&a.score));
                paths.truncate(beam);
                self.advance(&mut paths);
                let states: Vec<&State> = paths.iter().map(|path| &path.state).collect();
                let (mut scores, mut steps) = self.join(now, &states);
                let rows = scores.chunks_exact_mut(self.tokens.rows).zip(steps.chunks_exact_mut(self.steps.rows));
                let mut staying = Vec::new();
                for (path, (scores, steps)) in paths.iter().zip(rows) {
                    log_softmax(scores, &mut work);
                    log_softmax(steps, &mut work);
                    let top = highest(scores.iter().copied(), beam);
                    let pairs: Vec<(usize, usize)> = top
                        .iter()
                        .flat_map(|(_, id)| (0..steps.len()).map(move |step| (*id, step)))
                        .filter(|(id, step)| *id as u32 != BLANK || *step > 0)
                        .collect();
                    let values = pairs.iter().map(|(id, step)| path.score + scores[*id] + steps[*step]);
                    for (score, pair) in highest(values, beam) {
                        let (id, step) = pairs[pair];
                        let mut next = Path { score, ..path.clone() };
                        if id as u32 != BLANK {
                            next.tokens.push(Token { id: id as u32, frame, score: scores[id] });
                            next.pending = true;
                        }
                        put(if step == 0 { &mut staying } else { &mut waiting[after(step)] }, next);
                    }
                }
                paths = staying;
            }
            // 한 프레임에서 너무 많이 낸 글은 다음 프레임으로 보낸다.
            self.advance(&mut paths);
            paths.into_iter().for_each(|path| put(&mut waiting[after(1)], path));
        }
        let done = waiting.pop()?;
        Some(done.into_iter().max_by(|a, b| a.score.total_cmp(&b.score)).map_or_else(Vec::new, |path| path.tokens))
    }
}

impl State {
    fn push(&mut self, token: u32) {
        self.context.rotate_left(1);
        self.context[CONTEXT - 1] = token;
    }
}
