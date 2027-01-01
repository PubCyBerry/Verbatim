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
/// LSTM이 있는 decoder의 convolution이 읽는 토큰의 수.
const PAIR: usize = 2;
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
    history: History,
    /// decoder의 출력에 더하는 값. 언어를 나타낸다.
    language: Option<Vec<f32>>,
    /// encoder의 출력과 decoder의 출력을 같은 크기로 바꾸는 행렬.
    listen: Linear,
    recall: Linear,
    tokens: Linear,
    steps: Linear,
    /// 글에 적을 수 있는 토큰의 수. 나머지는 다른 언어의 것이다.
    allowed: usize,
    width: usize,
    small: Small,
}

/// 앞선 토큰을 읽는 방법.
enum History {
    Convolution(Box<Convolution>),
    Lstm(Box<Lstm>),
}

/// 토큰 [`CONTEXT`]개만 읽는 두 층의 convolution.
struct Convolution {
    /// `[출력][묶음의 channel x FIRST]`
    first: Vec<f32>,
    /// `[SECOND][width]`
    second: Vec<f32>,
    second_bias: Vec<f32>,
    widen: Linear,
    narrow: Linear,
    gate: f32,
}

/// 마지막 토큰 [`PAIR`]개를 읽는 convolution에, 모든 토큰을 읽는 LSTM의 출력을 더한다.
struct Lstm {
    /// `[출력][묶음의 channel x PAIR]`
    pair: Vec<f32>,
    /// 토큰과 앞의 출력에서 gate 넷을 구하는 행렬.
    input: Linear,
    again: Linear,
    out: Linear,
    gate: f32,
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
    /// LSTM의 출력과 기억. 없으면 비어 있다.
    said: Vec<f32>,
    memory: Vec<f32>,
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
        // 토큰은 모든 언어가 함께 쓰는 것과 언어마다의 것이 차례로 있다. 첫 언어는 앞에서부터 이만큼만 쓴다.
        let allowed = file.number("shared")? + file.number("lang_size")?;
        if allowed == 0 || allowed > vocabulary {
            return Err("the model file has an unsupported vocabulary".into());
        }
        let width = file.rows("decoder.conv.weight")?;
        if width == 0 || !width.is_multiple_of(GROUP) {
            return Err(format!("unsupported decoder width {width}").into());
        }
        let joint = file.rows("joiner.encoder_proj.weight")?;
        let language = match file.has("lang_dec.weight") {
            true => Some(file.floats("lang_dec.weight", file.rows("lang_dec.weight")?, width)?[..width].to_vec()),
            false => None,
        };
        let history = match file.number("context")? {
            CONTEXT if file.number("dec_conv2_k")? == SECOND && !file.has(Lstm::INPUT) => {
                History::Convolution(Box::new(Convolution::load(file, pool, width)?))
            }
            PAIR if file.has(Lstm::INPUT) => History::Lstm(Box::new(Lstm::load(file, pool, width)?)),
            _ => return Err("unsupported TinyASR decoder".into()),
        };
        let steps = file.rows("joiner.duration_linear.weight")?;
        if steps < 2 {
            return Err("the model has no durations".into());
        }
        let mut linear =
            |name: &str, rows: usize, cols: usize, bias: bool| Linear::load(file, pool, name, rows, cols, bias);
        Ok(Self {
            history,
            language,
            allowed,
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
        let history = match &self.history {
            History::Convolution(part) => part.widen.size() + part.narrow.size(),
            History::Lstm(part) => part.input.size() + part.again.size() + part.out.size(),
        };
        let linears = [&self.listen, &self.recall, &self.tokens, &self.steps];
        linears.map(Linear::size).iter().sum::<usize>() + history + self.embedding.bytes().len()
    }

    /// 저마다 마지막 토큰까지 읽은 decoder의 출력을 구한다. 마지막 토큰은 `context`에 이미 있다.
    fn recall(&mut self, states: &mut [&mut State]) {
        if states.is_empty() {
            return;
        }
        let mut out = match &self.history {
            History::Convolution(part) => part.run(&mut self.small, &self.embedding, states),
            History::Lstm(part) => part.run(&mut self.small, &self.embedding, states),
        };
        if let Some(language) = &self.language {
            out.chunks_exact_mut(self.width).for_each(|out| vec::add(language, out));
        }
        let out = self.small.run(&self.recall, &out);
        states.iter_mut().zip(out.chunks_exact(self.recall.rows)).for_each(|(state, out)| state.out = out.to_vec());
    }

    fn start(&mut self) -> State {
        let mut state = State { context: [BLANK; CONTEXT], said: Vec::new(), memory: Vec::new(), out: Vec::new() };
        self.recall(&mut [&mut state]);
        state
    }

    /// 프레임 하나와 decoder의 출력마다 토큰의 점수와 거리의 점수를 구한다.
    fn join(&mut self, heard: &[f32], states: &[&State]) -> (Vec<f32>, Vec<f32>) {
        let mut hidden = Vec::with_capacity(states.len() * heard.len());
        for state in states {
            hidden.extend(heard.iter().zip(&state.out).map(|(a, b)| a + b));
        }
        vec::tanh(&mut hidden);
        let mut tokens = self.small.run(&self.tokens, &hidden);
        // 다른 언어의 토큰은 없는 것으로 본다. 행마다 앞의 `allowed`개만 남긴다.
        if self.allowed < self.tokens.rows {
            for row in 0..states.len() {
                tokens.copy_within(row * self.tokens.rows..row * self.tokens.rows + self.allowed, row * self.allowed);
            }
            tokens.truncate(states.len() * self.allowed);
        }
        (tokens, self.small.run(&self.steps, &hidden))
    }

    /// `pending`인 글의 마지막 토큰을 decoder에 넣는다.
    fn advance(&mut self, paths: &mut [Path]) {
        let mut waiting: Vec<&mut State> = Vec::new();
        for path in paths.iter_mut().filter(|path| path.pending) {
            path.pending = false;
            path.state.push(path.tokens.last().map_or(BLANK, |token| token.id));
            waiting.push(&mut path.state);
        }
        self.recall(&mut waiting);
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
            self.recall(&mut [&mut state]);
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
                let rows = scores.chunks_exact_mut(self.allowed).zip(steps.chunks_exact_mut(self.steps.rows));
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

/// 묶음마다 channel [`GROUP`]개와 토큰 `rows.len() / width`개를 읽는 convolution. `weights`는 `[출력][channel][토큰]`이다.
fn grouped(rows: &[f32], width: usize, weights: &[f32], out: &mut [f32]) {
    let steps = rows.len() / width;
    for (channel, (out, weights)) in out.iter_mut().zip(weights.chunks_exact(GROUP * steps)).enumerate() {
        let start = channel / GROUP * GROUP;
        let mut sum = 0.0;
        for (input, weights) in weights.chunks_exact(steps).enumerate() {
            for (step, weight) in weights.iter().enumerate() {
                sum += weight * rows[step * width + start + input];
            }
        }
        *out = sum.max(0.0);
    }
}

fn read_rows(embedding: &Matrix, tokens: &[u32], rows: &mut [f32]) {
    for (row, token) in rows.chunks_exact_mut(embedding.cols()).zip(tokens) {
        embedding.row(*token as usize, row);
    }
}

impl Convolution {
    fn load(file: &File, pool: &mut Pool, width: usize) -> Result<Self> {
        let second = file.floats("decoder.conv2_dw.weight", width, SECOND)?;
        Ok(Self {
            first: file.floats("decoder.conv.weight", width, GROUP * FIRST)?,
            second: super::front::transposed(&second, width),
            second_bias: file.floats("decoder.conv2_dw.bias", width, 1)?,
            widen: Linear::load(file, pool, "decoder.conv2_in", width, width, true)?,
            narrow: Linear::load(file, pool, "decoder.conv2_out", width, width / 2, false)?,
            gate: file.scalar("decoder.conv2_gate.g")?,
        })
    }

    fn run(&self, small: &mut Small, embedding: &Matrix, states: &[&mut State]) -> Vec<f32> {
        let width = embedding.cols();
        // 마지막 자리의 첫 convolution의 출력과, 두 번째 convolution의 출력.
        let (mut last, mut mixed) = (Vec::new(), Vec::new());
        let mut rows = vec![0f32; CONTEXT * width];
        for state in states {
            read_rows(embedding, &state.context, &mut rows);
            let mut sums = self.second_bias.clone();
            let mut out = vec![0f32; width];
            for (at, second) in self.second.chunks_exact(width).enumerate() {
                grouped(&rows[at * width..(at + FIRST) * width], width, &self.first, &mut out);
                vec::mul_add(&out, second, &mut sums);
            }
            last.extend(out);
            mixed.extend(sums);
        }
        let wide = small.run(&self.widen, &mixed);
        let half = width / 2;
        let mut gated = Vec::with_capacity(states.len() * half);
        for wide in wide.chunks_exact(width) {
            let (values, gates) = wide.split_at(half);
            let mut gates = gates.to_vec();
            vec::silu(&mut gates);
            gated.extend(gates.iter().zip(values).map(|(gate, value)| gate * value));
        }
        let narrow = small.run(&self.narrow, &gated);
        vec::axpy(self.gate, &narrow, &mut last);
        last
    }
}

impl Lstm {
    const INPUT: &str = "decoder.lstm.weight_ih_l0";

    fn load(file: &File, pool: &mut Pool, width: usize) -> Result<Self> {
        let rows = file.rows(Self::INPUT)?;
        let inner = rows / 4;
        if inner == 0 || !rows.is_multiple_of(4) {
            return Err(format!("unsupported LSTM of {rows} rows").into());
        }
        let mut bias = file.floats("decoder.lstm.bias_ih_l0", rows, 1)?;
        vec::add(&file.floats("decoder.lstm.bias_hh_l0", rows, 1)?, &mut bias);
        let mut linear = |name: &str, bias: Vec<f32>, rows: usize, cols: usize| {
            Linear::of_tensor(file, pool, name, bias, rows, cols)
        };
        Ok(Self {
            pair: file.floats("decoder.conv.weight", width, GROUP * PAIR)?,
            input: linear(Self::INPUT, bias, rows, width)?,
            again: linear("decoder.lstm.weight_hh_l0", Vec::new(), rows, inner)?,
            out: linear("decoder.lstm_proj.weight", Vec::new(), width, inner)?,
            gate: file.scalar("decoder.lstm_gate_m.g")?,
        })
    }

    /// 글마다 마지막 토큰을 LSTM에 넣는다. 처음에는 아무것도 적지 않는 토큰을 넣은 것으로 시작한다.
    fn run(&self, small: &mut Small, embedding: &Matrix, states: &mut [&mut State]) -> Vec<f32> {
        let (width, inner) = (embedding.cols(), self.again.cols);
        let (mut rows, mut said) = (Vec::new(), Vec::new());
        for state in &mut *states {
            state.said.resize(inner, 0.0);
            state.memory.resize(inner, 0.0);
            let from = rows.len();
            rows.resize(from + width, 0.0);
            read_rows(embedding, &state.context[CONTEXT - 1..], &mut rows[from..]);
            said.extend_from_slice(&state.said);
        }
        let mut gates = small.run(&self.input, &rows);
        vec::add(&small.run(&self.again, &said), &mut gates);
        said.clear();
        for (state, gates) in states.iter_mut().zip(gates.chunks_exact_mut(4 * inner)) {
            // 차례로 넣는 정도, 잊지 않는 정도, 새 값, 내보내는 정도다.
            let (enter, rest) = gates.split_at_mut(inner);
            let (keep, rest) = rest.split_at_mut(inner);
            let (new, leave) = rest.split_at_mut(inner);
            [&mut *enter, &mut *keep, &mut *leave].into_iter().for_each(vec::sigmoid);
            vec::tanh(new);
            for (((memory, enter), keep), new) in state.memory.iter_mut().zip(enter).zip(keep).zip(new) {
                *memory = *keep * *memory + *enter * *new;
            }
            state.said.copy_from_slice(&state.memory);
            vec::tanh(&mut state.said);
            state.said.iter_mut().zip(leave).for_each(|(said, leave)| *said *= *leave);
            said.extend_from_slice(&state.said);
        }
        let mut out = vec![0f32; states.len() * width];
        let mut rows = vec![0f32; PAIR * width];
        for (state, out) in states.iter().zip(out.chunks_exact_mut(width)) {
            read_rows(embedding, &state.context[CONTEXT - PAIR..], &mut rows);
            grouped(&rows, width, &self.pair, out);
        }
        vec::axpy(self.gate, &small.run(&self.out, &said), &mut out);
        out
    }
}

impl State {
    fn push(&mut self, token: u32) {
        self.context.rotate_left(1);
        self.context[CONTEXT - 1] = token;
    }
}
