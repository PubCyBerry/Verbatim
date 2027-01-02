//! 언어 모델에 묻고 답을 받는 방법. 모든 언어 모델이 함께 쓴다.
//!
//! 모델을 더하려면 토큰을 계산하는 [`Model`]과, tokenizer와 대화의 형식을 아는 [`Format`]을 만들고 [`Chat::open`]에 구조의
//! 이름을 더한다. 생각의 한도, 토큰을 뽑는 방법, 초안, 멈추기, 앞부분을 다시 읽지 않는 것은 여기서 한다.

mod rule;
mod sampler;

use std::{
    fmt, fs,
    path::Path,
    time::{Duration, Instant},
};

pub use rule::Rule;
pub use sampler::Sampling;

use crate::{
    Origin, Result, gemma4,
    generate::{Draft, Generated, Limits, Model, Pick, Pools, Stop, Watch, generate_with},
    gguf::Gguf,
    kernels::{Pool, cores},
    lfm3,
    list_draft::{ListDraft, Shapes},
    origin,
    pace::{Cost, Paced},
    prefix,
    quote::Quote,
    qwen3, raon1,
    refine::SourceDraft,
    store::Unsaved,
    text::unicode::major_class,
};
use rule::Ruled;
use sampler::Sampler;

/// 지시문, 글, 생각, 답을 합한 토큰 수의 한도.
pub const MAX_TOKENS: usize = 2560;
/// 생각할 자리가 이보다 적으면 생각을 끈다. 조금 하다가 끊긴 생각은 답에 도움이 되지 않는다.
const LEAST_THOUGHT: usize = 128;
/// 앞부분을 읽을 때 한 번에 넣는 토큰의 수. 넣을 때마다 멈출지 확인한다.
const READ: usize = 128;
/// 토큰을 하나씩 만들 때 쓰는 스레드의 수. Galaxy S25에서 한 번씩 재니 처음에는 2개부터 8개까지 비슷했고, 뜨거워진 뒤에는 6개가
/// 가장 빨랐다.
const SINGLE: usize = 6;

/// 대화의 한 부분.
#[derive(Clone, Copy, Debug)]
pub enum Turn<'a> {
    /// 지시문. 맨 앞에 하나만 둔다.
    System(&'a str),
    User(&'a str),
    /// 모델의 답. 보기로 넣은 답과 앞서 받은 답이 모두 여기에 든다.
    Assistant {
        /// 답하기 전에 한 생각. 없으면 비운다. 앞 차례의 생각을 읽지 않는 모델은 보기의 생각만 읽는다.
        thought: &'a str,
        text: &'a str,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Question<'a> {
    /// 대화 전체. 마지막은 `User`다.
    pub turns: &'a [Turn<'a>],
    /// `turns`의 앞에서 다음 질문에도 바뀌지 않는 부분의 수(지시문과 보기). 이 부분은 한 번만 읽는다.
    pub fixed: usize,
    /// 답하기 전에 생각할 수 있는 토큰의 수. 넘으면 거기서 끝내고 답한다. `None`이면 생각을 끈다.
    /// 글이 길어 자리가 모자라면 줄이거나 끈다.
    pub thinking: Option<usize>,
    /// 답과 비슷할 글. 생각과 답의 초안으로 써서 빨라지고, 결과는 바뀌지 않는다. 없으면 비운다.
    pub source: &'a str,
    /// 답의 토큰 수의 한도. `None`이면 `source`의 두 배에 32를 더한다.
    pub limit: Option<usize>,
    /// 토큰을 뽑는 방법. `None`이면 모델이 권하는 방법을 쓴다.
    pub sampling: Option<Sampling>,
    /// 뽑을 때 쓰는 씨앗. 나머지가 모두 같으면 같은 답이 나온다.
    pub seed: u64,
}

/// 생각을 꺼도 글과 답이 [`MAX_TOKENS`]에 들어가지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong {
    /// 글과 답에 필요한 토큰의 수.
    pub needed: usize,
}

impl fmt::Display for TooLong {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "the question and its answer need {} tokens", self.needed)
    }
}

impl std::error::Error for TooLong {}

/// 만드는 동안 알려 주는 글의 조각. 이어 붙이면 전체가 된다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Thought(&'a str),
    Answer(&'a str),
    /// 지금까지 알린 답은 답이 아니라 생각이었다. 답은 처음부터 다시 알린다.
    Restart,
}

/// 만드는 동안 부르는 쪽과 주고받는 것.
pub struct Listener<'a> {
    /// 참을 돌려주면 그때까지 만든 것으로 멈춘다. 모델을 실행할 때마다 확인한다.
    pub aborted: &'a dyn Fn() -> bool,
    pub piece: &'a mut dyn FnMut(Piece),
}

#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub text: String,
    pub thought: String,
    /// 답이 끝난 이유. 생각하다가 멈췄어도 `Aborted`다.
    pub stop: Stop,
    /// 생각이 한도에 닿아 도중에 끝났는지 여부.
    pub cut: bool,
    pub times: Times,
    pub tokens: Tokens,
    /// 생각과 답을 만들면서 모델을 실행한 횟수.
    pub passes: usize,
}

/// 단계마다 걸린 시간.
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    pub reading: Duration,
    pub thinking: Duration,
    pub answering: Duration,
}

/// 단계마다 다룬 토큰의 수.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tokens {
    /// 대화 전체.
    pub prompt: usize,
    pub thinking: usize,
    pub answering: usize,
}

/// 모델마다 다른 tokenizer와 대화의 형식.
pub trait Format: Send {
    /// `turns`를 토큰으로 바꿔 `out`에 더한다. `first`이면 대화의 맨 앞, 곧 지시문과 보기이므로 글의 시작을 나타내는
    /// 토큰도 넣는다. `thinking`은 이 대화에서 생각을 켰는지 여부다.
    ///
    /// 나눠서 바꾼 것을 이으면 한 번에 바꾼 것과 같아야 한다.
    fn write(&self, turns: &[Turn], first: bool, thinking: bool, out: &mut Vec<u32>);

    /// 모델이 말할 차례를 연다. `thinking`이면 생각이, 아니면 답이 바로 이어지는 곳까지 쓴다.
    fn open(&self, thinking: bool, out: &mut Vec<u32>);

    /// 생각을 끝내고 답이 바로 이어지는 곳까지 쓴다. `cut`이면 한도에 닿아 도중에 끝내는 것이므로 모델이 권하는 맺는 말도 넣는다.
    fn close(&self, cut: bool, out: &mut Vec<u32>);

    /// 생각의 끝을 나타내는 토큰. 답을 쓰다가 나오면 그 앞을 생각으로 본다.
    fn thought_end(&self) -> Option<u32>;

    /// 답의 끝을 나타내는 토큰들.
    fn ends(&self) -> &[u32];

    /// 모델이 권하는 뽑는 방법.
    fn sampling(&self, thinking: bool) -> Sampling;

    fn encode(&self, text: &str) -> Vec<u32>;

    /// 토큰의 UTF-8 바이트. 글자의 일부일 수 있다. 제어 토큰은 비어 있다.
    fn bytes(&self, token: u32) -> &[u8];

    /// 어휘의 크기.
    fn vocab(&self) -> usize;
}

/// 파일 하나에서 연 모델.
pub struct Opened {
    pub model: Box<dyn Model + Send>,
    pub format: Box<dyn Format>,
}

/// 모델을 열면서 만들거나 남겨 둘 것.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keep<'a> {
    /// 받은 GGUF의 SHA-256. 만든 파일이면 거기에 적힌 것을 쓰므로 없어도 된다.
    pub origin: Option<Origin>,
    /// GGUF로 열 때 모델에 필요한 것이 모두 든 파일을 만들 자리. `origin`도 있어야 만든다. 저장 공간이 모자라면 주지 않는다.
    pub bundle: Option<&'a Path>,
    /// 읽어 둔 지시문의 상태를 두는 폴더.
    pub prefixes: Option<&'a Path>,
    /// 점수를 먼저 어림하는 행렬이 `prefixes`에 없으면 만들지 여부. 저장 공간이 모자라면 주지 않는다.
    pub rough: bool,
}

pub struct Chat {
    gguf: Gguf,
    pools: Pools,
    model: Box<dyn Model + Send>,
    format: Box<dyn Format>,
    /// 저장해 둔 앞부분.
    fixed: Vec<u32>,
    /// 모델의 상태에 들어 있는 토큰.
    fed: Vec<u32>,
    /// 토큰마다 글자나 숫자가 없는지 여부.
    marks: Vec<bool>,
    /// 목록의 모양을 만드는 토큰. 토큰 하나로 쓰지 않는 모델이면 `None`.
    shapes: Option<Shapes>,
    cost: Cost,
}

impl Chat {
    /// `threads`는 토큰을 여러 개 읽을 때 쓰는 스레드의 수다.
    ///
    /// `path`는 받은 GGUF나 그것으로 만든 파일이다. 만든 파일을 열 수 없으면 오류는 [`Unfit`](crate::Unfit)이다.
    pub fn open(path: &Path, threads: usize, keep: &Keep) -> Result<Self> {
        let mut gguf = Gguf::open(path)?;
        if let Some((to, origin)) = keep.bundle.zip(keep.origin) {
            gguf = gguf.make_bundle(path, to, origin);
        }
        if let Some(dir) = keep.prefixes {
            gguf = gguf.keep_prefixes(path, keep.origin, dir).make_rough(keep.rough);
        }
        let open: fn(&Gguf, &mut Pool) -> Result<Opened> = match gguf.text("general.architecture")? {
            gemma4::ARCHITECTURE => gemma4::open,
            lfm3::ARCHITECTURE => lfm3::open,
            qwen3::ARCHITECTURE => qwen3::open,
            raon1::ARCHITECTURE => raon1::open,
            other => return Err(format!("unsupported language model: {other}").into()),
        };
        let mut pools = Pools::with_few(threads, SINGLE.min(cores()));
        gguf.check(&mut pools.many)?;
        let opened = open(&gguf, &mut pools.many)?;
        gguf.release();
        Ok(Self::new(gguf, pools, opened))
    }

    /// GPU에서 실행하도록 연다. 지금은 Gemma 4만 된다. GPU가 도중에 실패하면 CPU가 이어받는다.
    ///
    /// 지시문을 다시 읽는 편이 빨라 상태를 파일로 남기지 않는다.
    #[cfg(windows)]
    pub fn open_on_gpu<G>(path: &Path, threads: usize, gpu: G) -> Result<Self>
    where
        G: crate::gpu::Gpu + Send + 'static,
        G::Buffer: Send,
    {
        let gguf = Gguf::open(path)?;
        let name = gguf.text("general.architecture")?;
        if name != gemma4::ARCHITECTURE {
            return Err(format!("{name} does not run on a GPU").into());
        }
        let mut pools = Pools::with_few(threads, SINGLE.min(cores()));
        gguf.check(&mut pools.many)?;
        let opened = gemma4::open_on_gpu(gpu, &gguf, path, &mut pools.many)?;
        gguf.give_back();
        Ok(Self::new(gguf, pools, opened))
    }

    /// GPU에서 실행하는지 여부. GPU로 열었어도 실패해 CPU가 이어받은 뒤로는 false다.
    pub fn on_gpu(&self) -> bool {
        self.model.on_gpu()
    }

    fn new(gguf: Gguf, pools: Pools, Opened { model, format }: Opened) -> Self {
        let is_word = |c| matches!(major_class(c), b'L' | b'N');
        let is_mark = |bytes: &[u8]| std::str::from_utf8(bytes).is_ok_and(|text| !text.contains(is_word));
        let marks = (0..format.vocab() as u32).map(|token| is_mark(format.bytes(token))).collect();
        let shapes = Shapes::new(|text| format.encode(text));
        Self { gguf, pools, model, format, fixed: Vec::new(), fed: Vec::new(), marks, shapes, cost: Cost::default() }
    }

    /// 도구와 시험에서 쓴다. `dir`이 있으면 거기에 만든 파일로 열고, 없으면 만들면서 연다. 같은 폴더에는 언제나 같은 모델을 둔다.
    pub fn open_in(path: &Path, threads: usize, dir: Option<&Path>) -> Result<Self> {
        let Some(dir) = dir else { return Self::open(path, threads, &Keep::default()) };
        let bundle = dir.join("model.bundle");
        let keep = Keep { origin: Some(Origin::default()), bundle: Some(&bundle), prefixes: Some(dir), rough: true };
        if origin(&bundle).is_some() {
            return Self::open(&bundle, threads, &keep);
        }
        fs::create_dir_all(dir)?;
        Self::open(path, threads, &keep)
    }

    /// 여는 동안 만들기 시작한 파일. 저장을 마치면 다음부터 그 파일로 열 수 있고, GGUF는 지워도 된다. 다른 스레드에서 해도 된다.
    pub fn unsaved(&self) -> Option<Unsaved> {
        self.gguf.unsaved()
    }

    /// 바뀌지 않는 앞부분을 미리 읽는다. 가중치를 두는 폴더가 있으면 읽은 상태를 저장하고, 다음에 열었을 때는 그것을 올린다. 하지 않아도 [`answer`](Self::answer)가 읽는다. 도중에 멈추면 false를 돌려준다.
    pub fn prepare(&mut self, turns: &[Turn], thinking: bool, aborted: &dyn Fn() -> bool) -> Result<bool> {
        let mut fixed = Vec::new();
        self.format.write(turns, true, thinking, &mut fixed);
        if fixed.len() >= self.model.max_tokens() {
            return Err(format!("the instruction is too long: {} tokens", fixed.len()).into());
        }
        let read = self.read_fixed(fixed, aborted);
        self.check()?;
        Ok(read)
    }

    /// 모델이 더는 계산할 수 없으면 오류를 돌려준다. 다시 열어야 한다.
    fn check(&self) -> Result<()> {
        self.model.failure().map_or(Ok(()), |why| Err(why.into()))
    }

    /// 이 앞부분을 읽어 두었거나 저장해 두었는지 여부. 아니면 [`answer`](Self::answer)가 처음부터 읽어야 해서 오래 걸린다.
    pub fn is_prepared(&self, turns: &[Turn], thinking: bool) -> bool {
        let mut fixed = Vec::new();
        self.format.write(turns, true, thinking, &mut fixed);
        self.fixed == fixed && self.fed.starts_with(&fixed)
            || self.gguf.place().is_some_and(|place| prefix::exists(place, &fixed))
    }

    /// 모델에 넣는 토큰. 모델이 말할 차례를 여는 것까지다.
    pub fn prompt(&self, turns: &[Turn], thinking: bool) -> Vec<u32> {
        let mut prompt = Vec::new();
        self.format.write(turns, true, thinking, &mut prompt);
        self.format.open(thinking, &mut prompt);
        prompt
    }

    /// `text`의 토큰 수.
    pub fn count(&self, text: &str) -> usize {
        self.format.encode(text).len()
    }

    /// 이 질문에서 실제로 생각할 수 있는 토큰의 수. 생각하지 않으면 `None`이고, 들어가지 않으면 오류는 [`TooLong`]이다.
    pub fn room(&self, question: &Question) -> Result<Option<usize>> {
        self.plan(question).map(|plan| plan.budget)
    }

    fn plan(&self, question: &Question) -> Result<Plan> {
        let (fixed, rest) = question.turns.split_at_checked(question.fixed).ok_or("too many fixed turns")?;
        let limit = question.limit.unwrap_or_else(|| self.format.encode(question.source).len() * 2 + 32);
        let mut closing = Vec::new();
        self.format.close(true, &mut closing);
        let plan = |budget: Option<usize>| {
            let (thinking, mut prompt) = (budget.is_some(), Vec::new());
            self.format.write(fixed, true, thinking, &mut prompt);
            let prefix = prompt.clone();
            self.format.write(rest, false, thinking, &mut prompt);
            self.format.open(thinking, &mut prompt);
            Plan { prompt, prefix, budget, limit }
        };
        let most = self.model.max_tokens();
        if let Some(wanted) = question.thinking.filter(|&tokens| tokens > 0) {
            let mut plan = plan(Some(wanted));
            plan.budget = thought_room(wanted, plan.prompt.len() + limit + closing.len(), most);
            if plan.budget.is_some() {
                return Ok(plan);
            }
        }
        let plan = plan(None);
        let needed = plan.prompt.len() + limit;
        if needed <= most { Ok(plan) } else { Err(TooLong { needed }.into()) }
    }

    pub fn answer(&mut self, question: &Question, listener: &mut Listener) -> Result<Answer> {
        self.reply(question, listener, None)
    }

    /// [`answer`](Self::answer)와 같고, 답에는 `rule`이 허락하는 것만 적는다. 허락하는 것 가운데 점수가 가장 높은 토큰을 고르므로 답은
    /// [`Question::sampling`]을 따르지 않는다. 생각은 제한하지 않는다.
    ///
    /// 적을 수 있는 것이 없고 끝낼 수도 없으면 [`Stop::Stuck`]으로 멈춘다.
    pub fn answer_within(
        &mut self,
        question: &Question,
        listener: &mut Listener,
        rule: &mut dyn Rule,
    ) -> Result<Answer> {
        self.reply(question, listener, Some(rule))
    }

    fn reply(&mut self, question: &Question, listener: &mut Listener, rule: Option<&mut dyn Rule>) -> Result<Answer> {
        let source = self.format.encode(question.source);
        let Plan { mut prompt, prefix, budget, limit } = self.plan(question)?;
        let thinking = budget.is_some();

        let mut out = Answer::default();
        out.tokens.prompt = prompt.len();
        let started = Instant::now();
        // 마지막 토큰은 이어서 쓸 때 넣는다.
        let last = prompt.len() - 1;
        let finished = self.read_fixed(prefix, listener.aborted) && self.read(&prompt[..last], listener.aborted);
        out.times.reading = started.elapsed();
        if !finished {
            out.stop = Stop::Aborted;
            return Ok(out);
        }

        let sampling = question.sampling.unwrap_or_else(|| self.format.sampling(thinking));
        let mut sampler = Sampler::new(sampling, question.seed, &prompt);
        if let Some(budget) = budget {
            let started = Instant::now();
            let mut ends = self.format.ends().to_vec();
            ends.extend(self.format.thought_end());
            let mut heard = Heard::new(listener.piece, |text| Piece::Thought(text), None);
            let (mut quote, mut cost) = (Quote::new(&source), std::mem::take(&mut self.cost));
            let mut paced = Paced::new(&mut quote, &mut cost, source.len());
            let choice = Choice::Sampled(&mut sampler);
            let thought = self.run(&prompt, budget, &mut paced, &ends, choice, listener.aborted, &mut heard);
            self.cost = cost;
            out.thought = heard.finish().trim().to_owned();
            out.times.thinking = started.elapsed();
            out.tokens.thinking = thought.tokens.len();
            out.passes = thought.passes;
            if thought.stop == Stop::Aborted {
                out.stop = Stop::Aborted;
                return Ok(out);
            }
            out.cut = thought.stop == Stop::Limit;
            prompt.extend(thought.tokens);
            self.format.close(out.cut, &mut prompt);
        }

        let started = Instant::now();
        let ends = self.format.ends().to_vec();
        let marks = std::mem::take(&mut self.marks);
        let mut heard = Heard::new(listener.piece, |text| Piece::Answer(text), self.format.thought_end());
        let mut draft: Box<dyn Draft> = match self.shapes {
            Some(shapes) => Box::new(ListDraft::new(&source, &marks, shapes, |token| self.format.bytes(token))),
            None => Box::new(SourceDraft::new(&source, &marks)),
        };
        let mut cost = std::mem::take(&mut self.cost);
        let mut paced = Paced::new(&mut *draft, &mut cost, source.len());
        let choice = match rule {
            Some(rule) => Choice::Ruled(rule),
            None => Choice::Sampled(&mut sampler),
        };
        let answer = self.run(&prompt, limit, &mut paced, &ends, choice, listener.aborted, &mut heard);
        drop(draft);
        (self.marks, self.cost) = (marks, cost);
        out.thought.push_str(heard.earlier.trim());
        out.text = heard.finish().trim().to_owned();
        out.stop = answer.stop;
        out.times.answering = started.elapsed();
        out.tokens.answering = answer.tokens.len();
        out.passes += answer.passes;
        // 쓰다가 만 답을 다 쓴 것으로 보지 않게 한다.
        self.check()?;
        Ok(out)
    }

    /// 계산에 쓰는 메모리를 돌려준다. 가중치는 남고, 앞부분은 다음에 답할 때 다시 읽는다.
    pub fn trim(&mut self) {
        self.model.trim();
        self.fed.clear();
        self.gguf.release();
        self.gguf.release_packed();
    }

    /// 항목마다 차지하는 바이트.
    pub fn memory(&self) -> Vec<(&'static str, usize)> {
        self.model.memory()
    }

    /// 앞부분을 읽고 저장해 둔다. 이미 읽어 둔 것과 같으면 아무 일도 하지 않는다. 도중에 멈추면 false.
    fn read_fixed(&mut self, fixed: Vec<u32>, aborted: &dyn Fn() -> bool) -> bool {
        if fixed.is_empty() || self.fixed == fixed && self.fed.starts_with(&fixed) {
            return true;
        }
        self.fixed.clear();
        if !self.fed.starts_with(&fixed) && self.load_fixed(&fixed) {
            self.fixed = fixed;
            return true;
        }
        if !self.read(&fixed, aborted) {
            return false;
        }
        self.model.mark();
        // 남은 자리가 앞부분의 끝이 아니면 저장하지 않는다.
        if let Some(place) = self.gguf.place().filter(|_| self.model.len() == fixed.len()) {
            prefix::write(place, &fixed, &mut self.pools.many, |out| self.model.save_state(out));
        }
        self.fixed = fixed;
        true
    }

    /// 저장해 둔 앞부분의 상태를 올린다.
    fn load_fixed(&mut self, fixed: &[u32]) -> bool {
        let Some(place) = self.gguf.place() else { return false };
        let model = &mut self.model;
        let mut touched = false;
        let loaded = prefix::read(place, fixed, &mut self.pools.many, |saved| {
            touched = true;
            model.load_state(fixed.len(), saved)
        });
        if loaded {
            self.fed = fixed.to_vec();
        } else if touched {
            self.model.trim();
            self.fed.clear();
        }
        loaded
    }

    /// 상태를 `tokens`와 같게 한다. 앞에서 읽은 것과 같은 부분은 다시 계산하지 않는다. 도중에 멈추면 false.
    fn read(&mut self, tokens: &[u32], aborted: &dyn Fn() -> bool) -> bool {
        let same = self.fed.iter().zip(tokens).take_while(|(a, b)| a == b).count();
        let kept = self.model.truncate(same);
        self.fed.truncate(kept);
        for part in tokens[kept..].chunks(READ) {
            if aborted() {
                return false;
            }
            self.model.advance(self.pools.of(part.len()), part, part.len());
            self.fed.extend(part);
        }
        true
    }

    /// `prompt`에 `limit`개까지 이어 쓴다.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        prompt: &[u32],
        limit: usize,
        draft: &mut dyn Draft,
        ends: &[u32],
        choice: Choice,
        aborted: &dyn Fn() -> bool,
        heard: &mut Heard,
    ) -> Generated {
        let (before, last) = prompt.split_at(prompt.len() - 1);
        if !self.read(before, aborted) {
            return Generated { tokens: Vec::new(), stop: Stop::Aborted, passes: 0 };
        }
        let format = &*self.format;
        let mut hear = |token| heard.token(format, token);
        let limits = Limits { tokens: prompt.len() + limit, stop_repeats: false };
        let out = {
            let mut pick: Option<Picker> = match choice {
                Choice::Ruled(rule) => {
                    let mut ruled = Ruled { rule, format, ends };
                    Some(Box::new(move |best, logits| ruled.pick(best, logits)))
                }
                Choice::Sampled(sampler) if sampler.is_greedy() => None,
                Choice::Sampled(sampler) => Some(Box::new(|_, logits| Some(sampler.pick(logits)))),
            };
            let pick: Option<Pick> = match &mut pick {
                Some(pick) => Some(&mut **pick),
                None => None,
            };
            let watch = Watch { aborted, ends, pick, heard: &mut hear };
            generate_with(&mut *self.model, &mut self.pools, last, draft, limits, watch)
        };
        self.fed = [prompt, &out.tokens].concat();
        // 끝까지 쓴 글이 아니면 마지막 토큰은 아직 넣지 않았다. 그 뒤에 있는 것은 틀린 초안이다.
        let known = self.fed.len() - usize::from(!matches!(out.stop, Stop::End | Stop::Stuck));
        self.fed.truncate(known.min(self.model.len()));
        out
    }
}

type Picker<'a> = Box<dyn FnMut(u32, &[f32]) -> Option<u32> + 'a>;

/// 다음 토큰을 고르는 방법.
enum Choice<'a> {
    Sampled(&'a mut Sampler),
    Ruled(&'a mut dyn Rule),
}

/// 질문 하나를 모델에 넣는 방법.
struct Plan {
    /// 모델이 말할 차례를 여는 것까지의 토큰.
    prompt: Vec<u32>,
    /// `prompt`에서 바뀌지 않는 앞부분.
    prefix: Vec<u32>,
    /// 생각할 수 있는 토큰의 수.
    budget: Option<usize>,
    /// 답의 토큰 수의 한도.
    limit: usize,
}

/// 토큰 `most`개에서 `used`개를 쓰고 남은 자리에 맞춘 생각의 한도. 너무 적으면 `None`.
fn thought_room(wanted: usize, used: usize, most: usize) -> Option<usize> {
    let room = wanted.min(most.saturating_sub(used));
    (room >= wanted.min(LEAST_THOUGHT)).then_some(room)
}

/// 토큰을 글자로 이어 부르는 쪽에 알린다. 글자의 일부만 나왔으면 나머지를 기다린다.
struct Heard<'a> {
    piece: &'a mut dyn FnMut(Piece),
    wrap: fn(&str) -> Piece,
    /// 나오면 앞의 글을 `earlier`로 옮기는 토큰.
    restart: Option<u32>,
    earlier: String,
    text: String,
    pending: Vec<u8>,
}

impl<'a> Heard<'a> {
    fn new(piece: &'a mut dyn FnMut(Piece), wrap: fn(&str) -> Piece, restart: Option<u32>) -> Self {
        Self { piece, wrap, restart, earlier: String::new(), text: String::new(), pending: Vec::new() }
    }

    fn token(&mut self, format: &dyn Format, token: u32) {
        if self.restart == Some(token) {
            self.earlier.push_str(&std::mem::take(&mut self.text));
            self.pending.clear();
            (self.piece)(Piece::Restart);
            return;
        }
        self.pending.extend(format.bytes(token));
        // 끝에 있는 글자가 덜 나왔을 때만 기다리고, 잘못된 바이트는 바로 바꿔 적는다.
        let ready = match std::str::from_utf8(&self.pending) {
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            _ => self.pending.len(),
        };
        self.say(ready);
    }

    fn say(&mut self, bytes: usize) {
        if bytes > 0 {
            let text = String::from_utf8_lossy(&self.pending[..bytes]).into_owned();
            (self.piece)((self.wrap)(&text));
            self.text.push_str(&text);
            self.pending.drain(..bytes);
        }
    }

    fn finish(mut self) -> String {
        self.say(self.pending.len());
        self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 토큰이 바이트 하나인 형식.
    struct Bytes(Vec<[u8; 1]>);

    impl Format for Bytes {
        fn write(&self, _: &[Turn], _: bool, _: bool, _: &mut Vec<u32>) {}
        fn open(&self, _: bool, _: &mut Vec<u32>) {}
        fn close(&self, _: bool, _: &mut Vec<u32>) {}
        fn thought_end(&self) -> Option<u32> {
            None
        }
        fn ends(&self) -> &[u32] {
            &[]
        }
        fn sampling(&self, _: bool) -> Sampling {
            Sampling::GREEDY
        }
        fn encode(&self, text: &str) -> Vec<u32> {
            text.bytes().map(u32::from).collect()
        }
        fn bytes(&self, token: u32) -> &[u8] {
            &self.0[token as usize]
        }
        fn vocab(&self) -> usize {
            self.0.len()
        }
    }

    /// "가나 ab"의 글자를 차례로 적거나 건너뛰기만 하게 한다. 넷째 글자부터는 끝낼 수 있다.
    struct Copies(usize);

    impl Copies {
        const SOURCE: &[u8] = "가나 ab".as_bytes();

        fn after(&self, bytes: &[u8]) -> Option<usize> {
            bytes
                .iter()
                .try_fold(self.0, |at, byte| Some(at + Self::SOURCE[at..].iter().position(|own| own == byte)? + 1))
        }
    }

    impl Rule for Copies {
        fn fits(&self, bytes: &[u8]) -> bool {
            self.after(bytes).is_some()
        }
        fn take(&mut self, bytes: &[u8]) {
            self.0 = self.after(bytes).unwrap();
        }
        fn may_end(&self) -> bool {
            self.0 > 7
        }
    }

    #[test]
    fn only_what_the_rule_allows_is_picked() {
        let format = Bytes((0..=255).map(|byte| [byte]).collect());
        let end = 1;
        let mut rule = Copies(0);
        let mut ruled = Ruled { rule: &mut rule, format: &format, ends: &[end] };
        let mut pick = |scores: &[(u32, f32)]| {
            let mut logits = vec![-9.0; 256];
            scores.iter().for_each(|&(token, score)| logits[token as usize] = score);
            ruled.pick(crate::kernels::vec::argmax(&logits) as u32, &logits)
        };
        let [z, space, a, b] = "z ab".as_bytes() else { unreachable!() };
        let [z, space, a, b] = [z, space, a, b].map(|byte| u32::from(*byte));
        // 가장 높은 것을 적을 수 있으면 그대로 고른다.
        assert_eq!(pick(&[(space, 3.0), (a, 2.0)]), Some(space));
        // 적을 수 없거나 아직 끝낼 수 없으면 그다음으로 높은 것을 고른다.
        assert_eq!(pick(&[(z, 5.0), (end, 4.0), (b, 1.0), (a, 2.0)]), Some(a));
        // 지나온 것은 다시 적지 못한다.
        assert_eq!(pick(&[(a, 5.0), (space, 4.0), (b, 1.0), (end, 2.0)]), Some(end));
        assert_eq!(pick(&[(a, 5.0), (b, 1.0)]), Some(b));
        assert_eq!(pick(&[(z, 5.0)]), Some(end));
    }

    #[test]
    fn nothing_is_picked_where_nothing_fits() {
        struct Nothing;
        impl Rule for Nothing {
            fn fits(&self, _: &[u8]) -> bool {
                false
            }
            fn take(&mut self, _: &[u8]) {}
            fn may_end(&self) -> bool {
                false
            }
        }
        let format = Bytes((0..=255).map(|byte| [byte]).collect());
        let mut ruled = Ruled { rule: &mut Nothing, format: &format, ends: &[1] };
        assert_eq!(ruled.pick(1, &[0.0; 256]), None);
    }

    #[test]
    fn a_long_question_leaves_less_room_to_think() {
        assert_eq!(thought_room(1024, 1000, 2560), Some(1024));
        assert_eq!(thought_room(1024, 1600, 2560), Some(960));
        assert_eq!(thought_room(1024, 2432, 2560), Some(128));
        assert_eq!(thought_room(1024, 2433, 2560), None);
        assert_eq!(thought_room(1024, 3000, 2560), None);
        // 처음부터 짧게 생각하라고 했으면 그만큼만 있으면 된다.
        assert_eq!(thought_room(24, 2530, 2560), Some(24));
        assert_eq!(thought_room(24, 2540, 2560), None);
    }

    #[test]
    fn pieces_are_whole_letters_and_a_restart_drops_the_answer() {
        let format = Bytes((0..=255).map(|byte| [byte]).collect());
        let mut pieces = Vec::new();
        let mut piece = |piece: Piece| pieces.push(format!("{piece:?}"));
        let mut heard = Heard::new(&mut piece, |text| Piece::Answer(text), Some(0));
        for token in format.encode("가a") {
            heard.token(&format, token);
        }
        // 0은 생각의 끝이고, 그 뒤는 글자의 앞부분뿐이다.
        for token in [0, 0xea, 0xb0] {
            heard.token(&format, token);
        }
        assert_eq!(heard.earlier, "가a");
        assert_eq!(heard.finish(), "\u{fffd}");
        assert_eq!(pieces, ["Answer(\"가\")", "Answer(\"a\")", "Restart", "Answer(\"\u{fffd}\")"]);
    }
}
