//! 말로 시킨 대로 글을 고치는 언어 모델.

use std::path::Path;

use verbatim_core::{
    guard::guard,
    rewrite::{Ask, Message, Role},
    writer::{Done, Failure, Step},
};
pub use verbatim_nn::{Large, Origin, Unfit, chat::Keep, check_large, clean_prefixes, evict, origin, unfinished};
use verbatim_nn::{
    Unsaved,
    chat::{Answer, Chat, Listener, Piece, Question, Sampling, TooLong, Turn},
    generate::Stop,
};

use crate::{Result, info};

/// 저절로 다듬은 글이 받아쓴 글보다 길어질 수 있는 토큰의 수. 목록으로 답하면 줄마다 표시와 줄바꿈이 붙는다.
const TIDY_ROOM: usize = 64;

/// 언어 모델을 열지 못한 이유.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// 받은 GGUF 대신 쓰는 파일이 맞지 않는다.
    Unfit(Unfit),
    Other(String),
}

pub struct Writer(Chat);

impl Writer {
    /// `path`는 받은 GGUF나 그것으로 만든 파일이다.
    pub fn open(path: &Path, threads: usize, keep: &Keep) -> std::result::Result<Self, OpenError> {
        Chat::open(path, threads, keep).map(Self).map_err(|e| match e.downcast_ref() {
            Some(&unfit) => OpenError::Unfit(unfit),
            None => OpenError::Other(e.to_string()),
        })
    }

    /// 이 [`id`](crate::gpu::Gpu::id)의 GPU에서 실행하도록 연다. 지금은 Gemma 4만 된다. 열지 못하면 부르는 쪽이 CPU로 연다.
    ///
    /// GPU가 도중에 실패하면 CPU가 그 답을 이어서 쓴다. 받은 GGUF를 작은 파일로 바꾸는 일은 CPU로 열 때만 한다.
    #[cfg(windows)]
    pub fn open_on_gpu(path: &Path, threads: usize, id: &str) -> Result<Self> {
        let open = || {
            let adapter = verbatim_nn::gpu::find(id)?.ok_or("the chosen GPU is not there")?;
            Chat::open_on_gpu(path, threads, verbatim_nn::gpu::D3d12::new(&adapter)?)
        };
        open().map(Self).map_err(|e: verbatim_nn::Error| format!("GPU: {e}"))
    }

    #[cfg(not(windows))]
    pub fn open_on_gpu(_path: &Path, _threads: usize, _id: &str) -> Result<Self> {
        Err("GPUs are only used on Windows".to_owned())
    }

    /// GPU에서 실행하는지 여부. GPU로 열었어도 실패해 CPU가 이어받은 뒤로는 false다. 그 뒤에 GPU로 다시 열려면 먼저 버려야 한다.
    pub fn on_gpu(&self) -> bool {
        self.0.on_gpu()
    }

    /// 쉬는 동안 부른다. 계산에 쓰는 메모리를 돌려주고, GPU로 열었으면 그래픽 메모리를 다른 프로그램에 내놓는다. 앞부분은 다음에 답할 때
    /// 다시 읽는다.
    pub fn trim(&mut self) {
        self.0.trim();
    }

    /// 여는 동안 만들기 시작한 파일. 저장을 마치면 GGUF를 지워도 된다.
    pub fn unsaved(&self) -> Option<Unsaved> {
        self.0.unsaved()
    }

    /// 늘 같은 앞부분을 미리 읽는다. 이미 읽었으면 바로 끝난다. 도중에 멈추면 false이고, 다시 부르면 이어서 읽는다.
    pub fn prepare(&mut self, opening: &[Message], thinking: bool, aborted: &dyn Fn() -> bool) -> Result<bool> {
        self.0.prepare(&turns(opening), thinking, aborted).map_err(|e| e.to_string())
    }

    /// 앞부분을 읽어 두었거나 저장해 두어서 바로 쓸 수 있는지 여부.
    pub fn is_prepared(&self, opening: &[Message], thinking: bool) -> bool {
        self.0.is_prepared(&turns(opening), thinking)
    }

    /// `ask`에 답한다. 글이 길면 생각을 줄이고, 그래도 들어가지 않으면 앞의 지시를 빼고 답한다. 시킨 문장의 수를 지키지
    /// 않았거나 전할 말을 시킨 대로 적기만 했으면 한 번 더 묻는다.
    /// 도중에 멈추면 `None`. `Done::total_ms`는 이 함수에서 걸린 시간이다.
    pub fn answer(
        &mut self,
        ask: &Ask,
        aborted: &dyn Fn() -> bool,
        on_step: &mut dyn FnMut(Step),
    ) -> std::result::Result<Option<Done>, Failure> {
        let mut shorter = None;
        if self.0.room(&question(ask, &turns(&ask.messages))).is_err_and(|e| e.is::<TooLong>()) {
            shorter = ask.alone();
        }
        let ask = shorter.as_ref().unwrap_or(ask);
        let Some(first) = self.answer_once(ask, aborted, on_step)? else { return Ok(None) };
        // 다시 물을지 정하다 panic이 나면 처음의 답을 쓴다. 그 답은 넣기 전에 다시 확인한다.
        let Some(again) = guard(|| ask.again(&first.text)).flatten() else { return Ok(Some(first)) };
        let second = match self.answer_once(&again, aborted, on_step) {
            Ok(Some(second)) => second,
            Ok(None) => return Ok(None),
            // 두 번째가 실패해도 처음의 답은 쓸 수 있다.
            Err(_) => return Ok(Some(first)),
        };
        let (thinking_ms, total_ms) = (first.thinking_ms + second.thinking_ms, first.total_ms + second.total_ms);
        let better = guard(|| ask.better(&first.text, &second.text) == second.text).unwrap_or(false);
        let chosen = if better { Done { again: true, ..second } } else { first };
        Ok(Some(Done { thinking_ms, total_ms, ..chosen }))
    }

    /// 받아쓴 글 `said`를 다듬는다. `opening`은 늘 같은 앞부분, `order`는 `said`가 든 물음이다. 생각하지 않고, 한 번만 묻는다.
    /// 도중에 멈추면 `None`.
    pub fn tidy(
        &mut self,
        opening: &[Message],
        order: &Message,
        said: &str,
        aborted: &dyn Fn() -> bool,
    ) -> std::result::Result<Option<Done>, Failure> {
        let turns: Vec<Turn> = opening.iter().chain([order]).map(turn).collect();
        let question = Question {
            turns: &turns,
            fixed: opening.len(),
            thinking: None,
            source: said,
            limit: Some(self.0.count(said) + TIDY_ROOM),
            sampling: Some(Sampling::GREEDY),
            seed: 0,
        };
        let answer = self.0.answer(&question, &mut Listener { aborted, piece: &mut |_| {} }).map_err(failure)?;
        let (times, tokens) = (answer.times, answer.tokens);
        info!(
            "Verbatim",
            "writer tidied: stop={:?} reading={}ms answering={}ms tokens={} passes={}",
            answer.stop,
            times.reading.as_millis(),
            times.answering.as_millis(),
            tokens.answering,
            answer.passes
        );
        Ok(done(answer))
    }

    /// `texts`마다 로그 확률과 토큰 수. 첫째와 같은 앞부분은 한 번만 읽는다. 도중에 멈추면 `None`.
    ///
    /// 읽어 둔 지시문이 사라지므로, 다음에 물을 것이 있으면 [`Self::prepare`]를 다시 부른다.
    pub fn weigh(&mut self, texts: &[&str], aborted: &dyn Fn() -> bool) -> Option<Vec<(f64, usize)>> {
        let weights = self.0.weigh(texts, aborted)?;
        Some(weights.iter().map(|weight| (weight.log, weight.tokens)).collect())
    }

    fn answer_once(
        &mut self,
        ask: &Ask,
        aborted: &dyn Fn() -> bool,
        on_step: &mut dyn FnMut(Step),
    ) -> std::result::Result<Option<Done>, Failure> {
        let turns = turns(&ask.messages);
        let question = question(ask, &turns);
        let mut last = Step::Reading;
        on_step(last);
        let mut piece = |piece: Piece| {
            let step = match piece {
                Piece::Thought(_) | Piece::Restart => Step::Thinking,
                Piece::Answer(_) => Step::Answering,
            };
            if step != last {
                last = step;
                on_step(step);
            }
        };
        let answer = self.0.answer(&question, &mut Listener { aborted, piece: &mut piece }).map_err(failure)?;
        Ok(done(answer))
    }
}

/// 도중에 멈췄으면 `None`.
fn done(answer: Answer) -> Option<Done> {
    let times = answer.times;
    (answer.stop != Stop::Aborted).then(|| Done {
        text: answer.text,
        again: false,
        cut: answer.stop == Stop::Limit,
        thinking_ms: times.thinking.as_millis() as u64,
        total_ms: (times.reading + times.thinking + times.answering).as_millis() as u64,
    })
}

fn failure(e: verbatim_nn::Error) -> Failure {
    if e.is::<TooLong>() { Failure::TooLong } else { Failure::Broken(e.to_string()) }
}

fn question<'a>(ask: &'a Ask, turns: &'a [Turn<'a>]) -> Question<'a> {
    Question {
        turns,
        fixed: ask.fixed,
        thinking: ask.thought,
        source: ask.source(),
        limit: None,
        // 값을 뽑아 고르면 고칠 글에 있던 때나 수가 바뀌는 일이 있다.
        sampling: Some(Sampling::GREEDY),
        seed: 0,
    }
}

fn turns(messages: &[Message]) -> Vec<Turn<'_>> {
    messages.iter().map(turn).collect()
}

fn turn(message: &Message) -> Turn<'_> {
    match message.role {
        Role::System => Turn::System(&message.text),
        Role::User => Turn::User(&message.text),
        Role::Assistant => Turn::Assistant { thought: message.thought, text: &message.text },
    }
}
