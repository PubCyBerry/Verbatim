//! 받아쓴 글을 다듬는 언어 모델.

use std::path::Path;

use verbatim_core::{
    polish::Copy,
    writer::{Done, Failure, Message, Role},
};
pub use verbatim_nn::{Large, Origin, Unfit, chat::Keep, check_large, clean_prefixes, evict, origin, unfinished};
use verbatim_nn::{
    Unsaved,
    chat::{Answer, Chat, Listener, Question, Rule, Sampling, TooLong, Turn},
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

/// 답을 말한 글의 옮겨 적기로 제한한다.
struct Within(Copy);

impl Rule for Within {
    fn fits(&self, bytes: &[u8]) -> bool {
        self.0.fits(bytes)
    }

    fn take(&mut self, bytes: &[u8]) {
        self.0.take(bytes);
    }

    fn may_end(&self) -> bool {
        self.0.may_end()
    }
}

/// 답에 적을 수 있는 것.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Allows {
    /// 말한 낱말을 차례대로 옮긴 것.
    Copied,
    Anything,
}

impl Allows {
    fn rule(self, said: &str) -> Option<Within> {
        matches!(self, Self::Copied).then(|| Within(Copy::new(said)))
    }

    /// `said`에 `answer`라고 답할 수 있는지 여부.
    #[cfg(test)]
    pub(crate) fn writes(self, said: &str, answer: &str) -> bool {
        self.rule(said).is_none_or(|rule| rule.fits(answer.as_bytes()))
    }
}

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
    pub fn prepare(&mut self, opening: &[Message], aborted: &dyn Fn() -> bool) -> Result<bool> {
        self.0.prepare(&turns(opening), false, aborted).map_err(|e| e.to_string())
    }

    /// 앞부분을 읽어 두었거나 저장해 두어서 바로 쓸 수 있는지 여부.
    pub fn is_prepared(&self, opening: &[Message]) -> bool {
        self.0.is_prepared(&turns(opening), false)
    }

    /// 받아쓴 글 `said`를 다듬는다. `opening`은 늘 같은 앞부분, `order`는 `said`가 든 물음이다. 생각하지 않고, 한 번만 묻는다.
    /// 도중에 멈추면 `None`.
    ///
    /// 말한 낱말을 옮겨 적기만 한다([`Copy`]). 더 적을 것이 없고 끝낼 수도 없어 멈췄으면 [`Done::cut`]이 참이고, 그 글은 쓰면 안 된다.
    pub fn tidy(
        &mut self,
        opening: &[Message],
        order: &Message,
        said: &str,
        aborted: &dyn Fn() -> bool,
    ) -> std::result::Result<Option<Done>, Failure> {
        self.ask(opening, order, said, Allows::Copied, aborted)
    }

    /// [`tidy`](Self::tidy)와 같고, 답에 적을 수 있는 것을 `allows`로 정한다.
    pub(crate) fn ask(
        &mut self,
        opening: &[Message],
        order: &Message,
        said: &str,
        allows: Allows,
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
        let mut listener = Listener { aborted, piece: &mut |_| {} };
        let answer = match &mut allows.rule(said) {
            Some(rule) => self.0.answer_within(&question, &mut listener, rule),
            None => self.0.answer(&question, &mut listener),
        };
        let answer = answer.map_err(failure)?;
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
}

/// 도중에 멈췄으면 `None`.
fn done(answer: Answer) -> Option<Done> {
    let times = answer.times;
    (answer.stop != Stop::Aborted).then(|| Done {
        text: answer.text,
        cut: matches!(answer.stop, Stop::Limit | Stop::Stuck),
        total_ms: (times.reading + times.answering).as_millis() as u64,
    })
}

fn failure(e: verbatim_nn::Error) -> Failure {
    if e.is::<TooLong>() { Failure::TooLong } else { Failure::Broken(e.to_string()) }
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
