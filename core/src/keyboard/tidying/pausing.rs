//! 마이크를 켠 채 쉴 때 지금까지 말한 글 전체를 정리한다.
//!
//! 물을 때마다 앞서 정리한 글이 아니라 말한 그대로의 글을 맡긴다. "은행은 닫았겠다."로 뺀 말도 이어서 "은행은 내일 가고."라고 하면 다시
//! 살아나야 하기 때문이다. 화면에서는 앞의 정리와 달라진 곳만 바뀐다.
//!
//! 말하는 사람은 화면을 보고 있으므로 글이 나왔다가 들어가지 않게 한다. 확신할 수 없는 답과 마지막에 한 말을 뺀 답은 말이 끝난 뒤에 넣고, 확인이 답을 막으면 앞서
//! 정리한 것을 그대로 둔다. 답을 기다리는 동안 이어 말하면 그 답을 버리고 다음에 쉴 때 다시 묻는다.

use super::{
    super::{
        Typing,
        arranging::{self, Arranging, Room},
    },
    Answer, Step, Tidying,
};
use crate::{polish, refine};

/// 이번 받아쓰기에서 쉴 때 물은 것.
#[derive(Clone, Debug, Default)]
pub(super) struct Pausing {
    /// 마지막으로 정리를 마친, 말한 그대로의 글. 같은 글은 다시 묻지 않는다.
    told: Option<String>,
    /// 그 글의, 듣는 동안에는 넣지 않은 답. 더 말하지 않고 끝나면 넣는다.
    doubt: Option<String>,
    /// 듣는 동안 넣으라고 한 답과 그때의 확정한 글. 앱이 늦어 넣지 못했으면 끝난 뒤에 넣는다.
    put: Option<(String, String)>,
    /// 답을 받지 못했는지 여부. 쉬는 동안에는 다시 묻지 않고, 말이 끝나면 한 번 더 묻는다.
    failed: bool,
    /// 밑줄 친 글이 이번에 말한 글 전체일 때 확정했으면 그 글. 말하는 동안 이미 물은 글이다.
    sole: Option<String>,
    /// `told`까지 정리한 직후의 입력란의 글과 말한 그대로의 글.
    done: Option<Front>,
    /// 글이 길어져 더 정리하지 않는 앞부분.
    front: Option<Front>,
}

/// 말한 글의 앞부분. 입력란에 있는 것과 말한 그대로의 것이다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Front {
    typed: String,
    /// `typed`에서 뺀 문장 부호까지 있는 글.
    marked: String,
    plain: String,
}

impl Pausing {
    /// 밑줄 친 글 `text`를 확정하려고 한다.
    pub fn confirm(&mut self, typing: &Typing, text: &str) {
        self.sole = typing.typed().is_empty().then(|| text.to_owned());
    }
}

impl Tidying {
    /// 쉴 때 정리했거나 물은 것이 있어, 말이 끝난 뒤에도 여기에서 이어 가야 하는지 여부.
    pub(super) fn has_paused(&self, typing: &Typing) -> bool {
        // 새로 말한 문장에 받아 둔 답이 있어도, 앞을 이미 정리한 글로 바꿨으면 그 답의 자리를 알 수 없다.
        let answered = self.pausing.told.is_some() && (self.held.is_empty() || typing.is_retold());
        let waits = self.arranging.as_ref().is_some_and(|arranging| arranging.told.is_some());
        waits || answered || self.pausing.doubt.is_some()
    }

    /// 정리를 마친 자리를 적는다. 글이 길어지면 여기까지는 그대로 둔다.
    pub(super) fn note_done(&mut self, typing: &Typing) {
        if self.pausing.told.is_some() && self.pausing.told == typing.told_whole(false) {
            let [typed, marked, plain] = [typing.typed(), typing.marked(), typing.plain()].map(str::to_owned);
            self.pausing.done = Some(Front { typed, marked, plain });
        }
    }

    /// 모두 확정하고 쉬고 있으면 말한 글 전체를 정리한다. `room`은 그 입력란이다.
    pub(super) fn rest(&mut self, typing: &mut Typing, room: Room, now: u64, steps: &mut Vec<Step>) {
        if self.arranging.is_some() {
            return;
        }
        let Some(told) = typing.told_whole(true) else { return };
        let sole = self.pausing.sole.take();
        if self.pausing.told.as_ref() == Some(&told) {
            if self.ear.end.is_none() {
                return;
            }
            let late = self.pausing.put.take().filter(|(typed, _)| typing.typed() == typed).map(|(_, text)| text);
            if let Some(text) = self.pausing.doubt.take().or(late) {
                self.put_told(typing, &text, room, steps);
            }
            if !std::mem::take(&mut self.pausing.failed) {
                return;
            }
        }
        (self.pausing.doubt, self.pausing.put, self.pausing.failed) = (None, None, false);
        if let Some(sole) = sole {
            let lined = self.lined.take_if(|(said, _)| *said == sole).map(|(_, lined)| lined);
            let held = self.held.iter().find(|held| held.before.is_empty() && held.doubt.was == sole);
            let doubt = held.map(|held| held.doubt.now.clone());
            if lined.is_some() || doubt.is_some() || self.answered.as_ref() == Some(&sole) {
                (self.pausing.told, self.pausing.doubt) = (Some(told), doubt);
                self.held.clear();
                if let Some(text) = lined {
                    self.put_told(typing, &text, room, steps);
                }
                return self.rest(typing, room, now, steps);
            }
        }
        let said = self.part_to_ask(typing, &told);
        let text = polish::mend(&said).unwrap_or(said);
        if room.lines
            && let Some(lines) = refine::relayout(&text)
        {
            self.pausing.told = Some(told);
            return self.put_told(typing, &lines, room, steps);
        }
        if self.ear.end.is_none() && polish::finished(&text) < text.len() {
            // 말하다 만 것이다. 뒤의 말을 듣고 나서 묻는다.
            return;
        }
        let language = typing.language().or_else(|| self.code.clone());
        if !arranging::asks(&text, language.as_deref()) {
            return;
        }
        let number = self.ask(&text, language, steps);
        self.wait(Arranging::resting(number, text, told, typing, now));
    }

    /// `told`에서 물을 부분. 길면 앞서 정리한 글은 두고 그 뒤에 말한 글만 묻는다.
    fn part_to_ask(&mut self, typing: &Typing, told: &str) -> String {
        let after = |front: &Front| {
            let rest = typing.plain().strip_prefix(front.plain.as_str())?;
            let stands = typing.typed().starts_with(&front.typed) && typing.marked().starts_with(&front.marked);
            stands.then(|| typing.ended(rest))
        };
        let mut rest = self.pausing.front.as_ref().and_then(after);
        if rest.is_none() {
            self.pausing.front = None;
        }
        if !arranging::fits(rest.as_deref().unwrap_or(told))
            && let Some(done) = self.pausing.done.clone()
            && let Some(later) = after(&done).filter(|later| !later.is_empty())
        {
            (self.pausing.front, rest) = (Some(done), Some(later));
        }
        rest.unwrap_or_else(|| told.to_owned())
    }

    /// 쉴 때 맡긴 물음 `asked`의 답이 왔다.
    pub(super) fn told(
        &mut self,
        typing: &mut Typing,
        asked: Arranging,
        answer: &Answer,
        unsure: bool,
        steps: &mut Vec<Step>,
    ) {
        let Some(room) = self.ear.end.or(self.ear.rests).filter(|_| asked.stands(typing)) else { return };
        self.pausing.told = asked.told;
        if matches!(answer, Answer::Refused | Answer::Missing) {
            // 문장마다 받아 둔 답은 말이 끝난 뒤에 쓴다.
            self.pausing.failed = *answer == Answer::Missing && self.ear.end.is_none();
            return;
        }
        self.held.clear();
        match answer {
            Answer::Tidied(text) if self.ear.end.is_none() && (unsure || drops_last(&asked.text, text)) => {
                self.pausing.doubt = Some(text.clone());
            }
            Answer::Tidied(text) => self.put_told(typing, text, room, steps),
            // 앞에서 정리한 것이 이제 맞지 않는다.
            Answer::Same if typing.is_retold() && self.pausing.front.is_none() => {
                self.put_told(typing, &asked.text, room, steps);
            }
            _ => {}
        }
    }

    /// 쉴 때 맡긴 물음 `asked`의 답이 제때 오지 않았다.
    pub(super) fn give_up(&mut self, asked: Arranging) {
        (self.pausing.told, self.pausing.failed) = (asked.told, self.ear.end.is_none());
    }

    /// 쉴 때 맡긴 글의 앞에 이번에 말한 글이 더 있는지 여부.
    pub(super) fn has_front(&self) -> bool {
        self.pausing.front.is_some()
    }

    fn put_told(&mut self, typing: &mut Typing, text: &str, room: Room, steps: &mut Vec<Step>) {
        let broken = text.contains('\n');
        if broken && room.lines && room.waits && self.ear.end.is_none() {
            self.pausing.doubt = Some(text.to_owned());
        } else if room.lines || !broken {
            if self.ear.end.is_none() {
                self.pausing.put = Some((typing.typed().to_owned(), text.to_owned()));
            }
            let front = self.pausing.front.as_ref().map_or([0, 0], |front| [front.typed.len(), front.marked.len()]);
            self.put_after(typing, front, text, steps);
        }
    }
}

/// 물은 글 `asked`의 마지막 낱말이 답의 끝에 없는지 여부. "마감은 20일입니다. 마감은."에서 말하다 만 말을 빼면, 이어서 말한 글이 주어를 잃는다.
///
/// 목록에서는 "볶아"를 "볶기"로 적으므로 첫 글자만 견준다.
fn drops_last(asked: &str, answer: &str) -> bool {
    let first = |word: &str| word.chars().find(|c| c.is_alphanumeric());
    let last = asked.split_whitespace().rev().find_map(first);
    let kept = answer.split_whitespace().rev().filter_map(first).take(2).any(|c| Some(c) == last);
    last.is_some() && !kept
}
