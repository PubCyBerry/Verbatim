//! 말로 시킨 대로 글을 고치는 언어 모델.

use std::path::Path;

use verbatim_core::{
    rewrite::{Ask, Message, Role},
    writer::{Done, Failure, Step},
};
use verbatim_nn::{
    Unsaved,
    chat::{Chat, Listener, Piece, Question, Sampling, TooLong, Turn},
    generate::Stop,
};

use crate::Result;

pub struct Writer(Chat);

impl Writer {
    /// `store`는 다시 놓은 가중치를 두는 폴더다. 파일이 없으면 여는 동안 만든다.
    pub fn open(path: &Path, threads: usize, store: Option<&Path>) -> Result<Self> {
        Chat::open(path, threads, store).map(Self).map_err(|e| e.to_string())
    }

    /// `store`에 이 모델의 가중치가 저장돼 있는지 여부.
    pub fn is_saved(path: &Path, store: &Path) -> bool {
        // 언어 모델에는 encoder가 없다.
        verbatim_nn::is_saved(path, store, true)
    }

    /// 여는 동안 만든 가중치의 파일. 저장을 마쳐야 다음에도 쓸 수 있다.
    pub fn unsaved(&self) -> Option<Unsaved> {
        self.0.unsaved()
    }

    /// 늘 같은 앞부분을 미리 읽는다. 이미 읽었으면 바로 끝난다.
    pub fn prepare(&mut self, opening: &[Message], thinking: bool, aborted: &dyn Fn() -> bool) -> Result<()> {
        self.0.prepare(&turns(opening), thinking, aborted).map(|_| ()).map_err(|e| e.to_string())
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
        let Some(again) = ask.again(&first.text) else { return Ok(Some(first)) };
        let second = match self.answer_once(&again, aborted, on_step) {
            Ok(Some(second)) => second,
            Ok(None) => return Ok(None),
            // 두 번째가 실패해도 처음의 답은 쓸 수 있다.
            Err(_) => return Ok(Some(first)),
        };
        let (thinking_ms, total_ms) = (first.thinking_ms + second.thinking_ms, first.total_ms + second.total_ms);
        let chosen =
            if ask.better(&first.text, &second.text) == second.text { Done { again: true, ..second } } else { first };
        Ok(Some(Done { thinking_ms, total_ms, ..chosen }))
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
        if answer.stop == Stop::Aborted {
            return Ok(None);
        }
        let times = answer.times;
        Ok(Some(Done {
            text: answer.text,
            again: false,
            cut: answer.stop == Stop::Limit,
            thinking_ms: times.thinking.as_millis() as u64,
            total_ms: (times.reading + times.thinking + times.answering).as_millis() as u64,
        }))
    }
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

fn turns<'a>(messages: &'a [Message]) -> Vec<Turn<'a>> {
    let turn = |message: &'a Message| match message.role {
        Role::System => Turn::System(&message.text),
        Role::User => Turn::User(&message.text),
        Role::Assistant => Turn::Assistant { thought: message.thought, text: &message.text },
    };
    messages.iter().map(turn).collect()
}
