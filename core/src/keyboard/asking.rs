//! 규칙이 읽지 못한 지시를 언어 모델에 맡기고 답을 기다리는 일.
//!
//! 모델은 부르는 쪽이 실행한다. 여기에서는 넘길 것을 만들고, 답이 오면 입력란의 글을 바꾸는 방법으로 옮긴다.

use super::fixing::{Fixed, Miss, Unread};
use crate::{
    guard::guard,
    rewrite::{Ask, Order, Turn, Unfit, Writer, ask},
};

/// 모델이 열린 뒤 답을 기다리는 가장 긴 시간(ms). 답하기 전에 생각하는 모델은 더 기다린다.
const LIMIT: u64 = 30_000;
const THINKING: u64 = 60_000;

/// 모델이 열리기를 기다리는 가장 긴 시간(ms). 처음 열 때는 가중치를 다시 배치해 저장하므로 오래 걸린다.
const OPENING: u64 = 120_000;

/// 지시를 맡길 모델과 그 설정.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub writer: Writer,
    /// 답하기 전에 생각하게 할지 여부.
    pub think: bool,
}

/// 답을 기다리는 지시 하나.
#[derive(Debug)]
pub struct Asking {
    unread: Unread,
    ask: Ask,
    since: u64,
    /// 모델을 여는 중인지 여부.
    opening: bool,
    /// 모델이 열린 뒤 기다리는 시간.
    limit: u64,
    /// 이때까지 답이 없으면 그만둔다.
    until: u64,
}

/// 모델의 답으로 할 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub fixed: Fixed,
    /// 넣은 뒤에 사용자에게 알려야 하는 것.
    pub noted: Option<String>,
}

impl Asking {
    /// `before`는 이 글을 앞서 고친 것이다. 오래된 것부터 차례로 있다.
    pub fn new(unread: Unread, model: Model, before: &[Turn], dictionary: &[String], now: u64) -> Result<Self, Miss> {
        let Model { writer, think } = model;
        let (target, said) = (unread.target(), unread.said());
        let ask = ask(Order { target, said, before, dictionary, writer, think, masks: false });
        match ask {
            Ok(ask) => {
                let limit = if think { THINKING } else { LIMIT };
                Ok(Self { unread, ask, since: now, opening: false, limit, until: now + limit })
            }
            Err(Unfit::Empty) => Err(Miss::Unread),
            Err(Unfit::TooLong(_)) => Err(Miss::TooLong),
        }
    }

    /// 고칠 글의 뒤에 넣지 않은 마침표를 알린다. 답을 확인할 때 쓴다.
    pub fn with_stop(self, stop: Option<char>) -> Self {
        Self { ask: self.ask.with_stop(stop), ..self }
    }

    /// 모델에 넘길 것.
    pub fn ask(&self) -> &Ask {
        &self.ask
    }

    pub fn unread(&self) -> &Unread {
        &self.unread
    }

    /// 기다리기 시작한 시각.
    pub fn since(&self) -> u64 {
        self.since
    }

    /// 모델을 여는 중이거나, 다 열어 글을 읽기 시작했다. 여는 시간은 답을 기다리는 시간에 넣지 않는다.
    ///
    /// 그만둘 때가 바뀌었으면 `true`다. [`Self::left`]를 다시 물어야 한다.
    pub fn set_opening(&mut self, opening: bool, now: u64) -> bool {
        let changed = self.opening != opening;
        if changed {
            self.opening = opening;
            self.until = now + if opening { OPENING } else { self.limit };
        }
        changed
    }

    pub fn is_opening(&self) -> bool {
        self.opening
    }

    /// 더 기다릴 수 있는 시간(ms). 지났으면 0이다.
    pub fn left(&self, now: u64) -> u64 {
        self.until.saturating_sub(now)
    }

    /// 답이 왔다. `text`는 생각을 뺀 답이고, `again`은 한 번 더 물어서 받은 답인지 여부다. `summary`는 넣은 뒤에 보여 줄 짧은 글이다.
    pub fn answer(self, text: &str, again: bool, summary: String) -> Result<Proposal, Miss> {
        // 확인하다 panic이 나면 고칠 글을 그대로 둔다.
        let checked = guard(|| if again { self.ask.answer_again(text) } else { self.ask.answer(text) });
        let Some(answer) = checked else { return Err(Miss::Failed("답을 확인하지 못했습니다".to_owned())) };
        if answer.change.parts.is_empty() {
            return Err(Miss::Unchanged);
        }
        // 글로 볼 수 없는 답이면 고칠 글을 그대로 둔다.
        if let Some(refusal) = answer.refused {
            return Err(Miss::Failed(refusal.text()));
        }
        let noted = answer.noted.map(|noted| noted.note(self.unread.target(), &answer.change.text));
        Ok(Proposal { fixed: self.unread.fixed(answer.change, summary), noted })
    }
}

/// 걸린 시간을 짧게 적은 글.
pub fn took(ms: u64) -> String {
    if ms < 10_000 { format!("{:.1}초", ms as f64 / 1000.0) } else { format!("{}초", (ms + 500) / 1000) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        keyboard::{
            fixing::{Fixing, Outcome},
            swap::Place,
        },
        state::{Segment, SegmentState},
    };

    const MODEL: Model = Model { writer: Writer::Lfm3, think: true };
    const MEET: &str = "내일 세 시에 회의실에서 봐.";

    fn unread(target: &str, said: &str) -> Unread {
        let mut fixing = Fixing::behind(target, &format!("네. {target}")).unwrap().listen(0, 600, 0);
        fixing.update(&Segment { state: SegmentState::Done, text: said.to_owned(), ..Segment::default() }, 0);
        let Ok(Outcome::Unread(unread)) = fixing.finish() else { panic!("a rule reads it") };
        *unread
    }

    fn answer(answer: &str) -> Result<Proposal, Miss> {
        let asking = Asking::new(unread(MEET, "공손하게 바꿔 줘"), MODEL, &[], &[], 0).unwrap();
        asking.answer(answer, false, "LFM3 1.2초".to_owned())
    }

    #[test]
    fn an_answer_is_put_like_any_other_fix() {
        let done = answer("내일 세 시에 회의실에서 봬요.").unwrap();
        assert_eq!(done.noted, None);
        let (swap, undo) = (&done.fixed.swap, &done.fixed.undo);
        assert_eq!(
            (swap.place, swap.from.as_str(), swap.to.as_str()),
            (Place::Behind, MEET, "내일 세 시에 회의실에서 봬요.")
        );
        assert!(undo.fits("네. 내일 세 시에 회의실에서 봬요.") && undo.was() == MEET);
        assert_eq!(done.fixed.summary, "LFM3 1.2초");
        assert_eq!(answer(MEET).unwrap_err(), Miss::Unchanged);
    }

    #[test]
    fn a_doubtful_answer_is_put_and_told() {
        let done = answer("내일 세 시에 회의실에서 안 봬요.").unwrap();
        assert_eq!(done.fixed.swap.to, "내일 세 시에 회의실에서 안 봬요.");
        assert!(done.noted.is_some_and(|note| note.contains("하지 않는다는 말")));
        // 되돌리면 고치기 전의 글이다.
        assert!(done.fixed.undo.fits("네. 내일 세 시에 회의실에서 안 봬요.") && done.fixed.undo.was() == MEET);
        let done = answer("내일 네 시에 회의실에서 봬요.").unwrap();
        assert_eq!(done.noted.as_deref(), Some("시각이 바뀌었을 수 있습니다: 세 시 → 네 시"));
    }

    #[test]
    fn an_answer_that_is_not_a_text_is_left_out() {
        for text in ["", "고친 글입니다. **내일** 봬요.", "내일 세 시에 會議室에서 봬요.", &"내일 봬요. ".repeat(99)]
        {
            let Err(Miss::Failed(why)) = answer(text) else { panic!("{text}") };
            assert!(why.contains("그대로 두었습니다"), "{why}");
        }
    }

    #[test]
    fn what_was_dropped_is_told_after_the_text_is_put() {
        let target = "내일 세 시에 회의실에서 봐. 회비 3만 원도 챙겨 와.";
        let asking = Asking::new(unread(target, "짧게 줄여 줘"), MODEL, &[], &[], 0).unwrap();
        let done = asking.answer("내일 세 시에 회의실에서 봐.", false, String::new()).unwrap();
        assert!(done.noted.is_some_and(|note| note.contains("3만 원")));
    }

    #[test]
    fn a_later_order_knows_the_one_before_it() {
        let first = answer("내일 세 시에 회의실에서 봬요.").unwrap().fixed.turn();
        assert_eq!((first.said.as_str(), first.target.as_str()), ("공손하게 바꿔 줘", MEET));
        let messages = |target: &str| {
            let asking = Asking::new(unread(target, "조금 더 짧게"), MODEL, std::slice::from_ref(&first), &[], 0);
            asking.unwrap().ask().messages.iter().any(|message| message.text.contains("공손하게 바꿔 줘"))
        };
        assert!(messages("내일 세 시에 회의실에서 봬요."));
        // 그 사이에 글을 손으로 바꿨으면 이어지지 않는다.
        assert!(!messages("모레 세 시에 회의실에서 봬요."));
    }

    #[test]
    fn opening_the_model_is_not_counted_as_thinking() {
        let start = |think| Asking::new(unread(MEET, "공손하게"), Model { think, ..MODEL }, &[], &[], 1000).unwrap();
        // 생각하는 모델은 답이 늦다.
        assert_eq!((start(true).left(1000), start(true).left(61_000)), (60_000, 0));
        let mut asking = start(false);
        assert_eq!((asking.left(1000), asking.left(31_000)), (30_000, 0));
        assert!(asking.set_opening(true, 1100));
        assert!(asking.is_opening() && asking.left(31_100) == 90_000);
        assert!(asking.set_opening(false, 61_000));
        assert_eq!((asking.left(61_000), asking.left(91_000)), (30_000, 0));
        // 같은 단계를 다시 알려도 늘어나지 않는다.
        assert!(!asking.set_opening(false, 80_000));
        assert_eq!(asking.left(91_000), 0);
    }

    #[test]
    fn a_long_text_is_not_asked() {
        let long = "가나다 ".repeat(200);
        assert_eq!(Asking::new(unread(&long, "공손하게"), MODEL, &[], &[], 0).unwrap_err(), Miss::TooLong);
        assert_eq!([took(1234), took(9999), took(12_600)], ["1.2초", "10.0초", "13초"]);
    }
}
