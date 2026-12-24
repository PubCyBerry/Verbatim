//! 말이 끝나면 언어 모델로 저절로 다듬는다. 언제 묻고 언제 확정할지 정하며, 모델과 입력란은 모른다.
//!
//! 전사한 글은 밑줄 친 채로 두었다가, 다듬은 글로 한 번에 바꾸고 밑줄을 없앤다. 밑줄이 없는 글은 저절로 바꾸지 않는다. 맡긴
//! 구간들의 글이 맡길 때와 달라졌으면 그만두고, 맡긴 것이 없는데 다듬을 글이 있으면 맡긴다.

use super::{Edit, Typing};
use crate::polish;

/// 구간이 닫힌 뒤 확정하기까지의 시간(ms). 그 안에 다시 말하면 앞의 글과 합친다.
///
/// 침묵이 0.6초 이어지면 구간이 닫히므로, 말을 마친 때부터 2초다.
const CALM: u64 = 1400;

/// 구간이 닫힌 뒤 답을 기다리는 가장 긴 시간(ms). 새 구간의 글이 보이기를 기다릴 때는 그 구간이 열린 때와, 닫혀서 전사를 시작한 때부터 센다.
const LIMIT: u64 = 2500;

/// 한 번에 다듬는 가장 긴 글(글자).
const LONGEST: usize = 160;

/// 할 일. 차례대로 한다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// 이 글을 언어 모델에 맡긴다. 앞에 맡긴 것이 있으면 그만둔다.
    ///
    /// `language`는 전사한 언어의 코드이고, 모르면 `None`이다.
    Ask { number: u64, text: String, language: Option<String> },
    /// 맡긴 것을 그만둔다.
    Stop,
    /// 입력란에 할 일. `settles`이면 확정하는 것이고, 아니면 다듬은 글을 넣는 것이다.
    ///
    /// 커서 앞의 글이 `over`로 끝나지 않으면 앱이 글을 보냈거나 바꾼 것이다. 넣지 않고 [`Typing::lose`]를 부른다.
    Write { over: String, edits: Vec<Edit>, settles: bool },
}

/// 소리를 듣고 있는 상태.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ear {
    /// 마이크가 켜져 있는지 여부.
    pub listening: bool,
    /// 말소리가 나기 시작했지만 아직 글이 없는 구간이 있는지 여부.
    pub speaking: bool,
    /// 말하는 동안 중간 결과가 보이는지 여부. 보이지 않으면 글이 없는 것이 소음이라는 뜻이 아니다.
    pub partials: bool,
}

/// 맡긴 물음의 답.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// 다듬은 글. 믿을 수 있는지 확인했다.
    Tidied(String),
    /// 고칠 것이 없다.
    Same,
    /// 믿을 수 없어 버렸다.
    Refused,
    /// 답하지 못했다.
    Missing,
}

impl Answer {
    /// 맡긴 글 `asked`에 모델이 쓴 `answer`를 확인한다. 글에 따라 오래 걸릴 수 있으므로 입력란을 다루는 스레드에서 부르지 않는다.
    pub fn check(asked: &str, answer: &str) -> Self {
        match answer.trim() {
            answer if answer == asked => Self::Same,
            answer if polish::check(asked, answer).is_ok() => Self::Tidied(answer.to_owned()),
            _ => Self::Refused,
        }
    }
}

/// 지금까지 맡긴 것과 답의 수.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub asked: u64,
    /// 고칠 만한 것이 없어 묻지 않은 글.
    pub skipped: u64,
    pub tidied: u64,
    pub same: u64,
    pub refused: u64,
    pub missing: u64,
    /// 언어 모델에 묻기 전에 규칙으로 고친 글.
    pub mended: u64,
}

#[derive(Clone, Debug)]
struct Asked {
    number: u64,
    /// 마지막 구간의 번호.
    last: i32,
    text: String,
    /// 이때까지 답이 없으면 긴 글을 더 붙들고 있지 않는다.
    until: u64,
}

/// 받아쓰는 글을 언제 다듬고 확정할지 정한다.
#[derive(Clone, Debug, Default)]
pub struct Tidying {
    /// 구간에 언어가 없을 때 쓸 언어의 코드. 모르면 `None`.
    code: Option<String>,
    /// 맡긴 물음의 수가 마지막 물음의 번호다. 늦게 온 답을 가려내야 하므로 되돌리지 않는다.
    counts: Counts,
    asked: Option<Asked>,
    /// 고쳐 말한 값이 있는지 이미 본 글.
    mended: Option<String>,
    /// 답을 받았거나 물을 것이 없어 더 묻지 않을 글.
    settled: Option<String>,
    /// 구간이 닫힌 시각.
    closed: Vec<(i32, u64)>,
    ear: Ear,
    /// 글이 아직 없는 구간이 있으면, 닫혀서 전사하고 있는지 여부와 그렇게 된 시각.
    unheard: Option<(bool, u64)>,
    next: Option<u64>,
}

impl Tidying {
    /// 전사하는 언어를 정했으면 그 코드를 알린다.
    pub fn speak(&mut self, code: Option<&str>) {
        self.code = code.map(str::to_owned);
    }

    /// 일을 하나 마칠 때마다, 그리고 [`Self::next`]의 시각에 부른다.
    pub fn follow(&mut self, typing: &mut Typing, ear: Ear, now: u64) -> Vec<Step> {
        (self.ear, self.next) = (ear, None);
        self.note(typing, now);
        let unheard = (typing.is_unheard() || ear.speaking).then(|| typing.is_unheard());
        if self.unheard.map(|(closed, _)| closed) != unheard {
            self.unheard = unheard.map(|closed| (closed, now));
        }
        let mut steps = Vec::new();
        if self.asked.as_ref().is_none_or(|asked| now >= asked.until) {
            write(&mut steps, typing, true, |typing| typing.shorten(LONGEST));
        }
        self.mend(typing, &mut steps);
        if self.asked.as_ref().is_some_and(|asked| self.asked_text(typing, asked).is_none()) {
            self.stop(&mut steps);
        }
        let Some(bundle) = typing.bundle() else {
            self.settled = None;
            return steps;
        };
        let hearing = typing.is_hearing() || ear.speaking && !ear.partials && !typing.is_unheard();
        let closed = self.closed.iter().find(|(id, _)| *id == bundle.last).map_or(now, |(_, at)| *at);
        let limit = closed + LIMIT;
        if self.asked.is_none() && self.settled.as_ref() != Some(&bundle.text) && (hearing || now < limit) {
            let language = bundle.language.or_else(|| self.code.clone());
            // 줄을 나눈 글과 앞의 목록을 이어 적는 글은 넣을 때 번호를 매긴다. 다듬은 글로 바꾸면 번호가 어긋난다.
            let listed = bundle.text.contains('\n') || typing.continues_list();
            if !listed && polish::worth(&bundle.text, language.as_deref()) {
                self.counts.asked += 1;
                let (number, text) = (self.counts.asked, bundle.text.clone());
                self.asked = Some(Asked { number, last: bundle.last, text: bundle.text, until: now + LIMIT });
                steps.push(Step::Ask { number, text, language });
            } else {
                self.counts.skipped += 1;
                self.settled = Some(bundle.text);
            }
        }
        if hearing {
            // 말하는 중이다. 이 구간이 닫힌 뒤에 앞의 글과 함께 확정한다.
            return steps;
        }
        let due = match self.unheard {
            // 말하기 시작했으면 글이 보일 때까지 기다려야 앞의 글과 합칠 수 있다. 짧은 말은 전사가 끝날 때까지 글이 보이지 않는다. 소음이면
            // 그 구간이 없어질 때 바로 확정한다.
            Some((_, since)) => limit.max(since + LIMIT),
            None if self.asked.is_some() => limit,
            None if ear.listening => closed + CALM,
            None => now,
        };
        if now < due {
            self.next = Some(due);
            return steps;
        }
        self.stop(&mut steps);
        self.settled = None;
        write(&mut steps, typing, true, Typing::confirm);
        steps
    }

    /// 답이 왔다. 그만둔 물음의 답이면 아무 일도 하지 않고 세지도 않는다.
    ///
    /// 그 사이에 이어서 말했어도 맡긴 구간들이 그대로면 그 부분만 바꾼다.
    pub fn answered(&mut self, typing: &mut Typing, number: u64, answer: Answer, now: u64) -> Vec<Step> {
        let Some(asked) = self.asked.take_if(|asked| asked.number == number) else { return Vec::new() };
        *match answer {
            Answer::Tidied(_) => &mut self.counts.tidied,
            Answer::Same => &mut self.counts.same,
            Answer::Refused => &mut self.counts.refused,
            Answer::Missing => &mut self.counts.missing,
        } += 1;
        let mut steps = Vec::new();
        if self.asked_text(typing, &asked).is_some() {
            if let Answer::Tidied(tidied) = &answer {
                write(&mut steps, typing, false, |typing| typing.replace(asked.last, tidied));
            }
            if answer != Answer::Missing {
                // 다음에 물을 글이 짧아지고, 밑줄도 짧아진다.
                write(&mut steps, typing, true, |typing| typing.keep_last_sentence(asked.last));
            }
            self.settled = typing.bundle_until(asked.last).map(|bundle| bundle.text);
        }
        steps.extend(self.follow(typing, self.ear, now));
        steps
    }

    /// "분리수거는 수요일이야. 아니 목요일."처럼 값만 다시 말해 고친 곳을 규칙으로 고친다. 구간을 이은 글에서만 알 수 있다.
    ///
    /// 고친 글이 언어 모델에 맡길 글이 된다. 이미 맡긴 부분이 바뀌면 그 답은 쓸 수 없다.
    fn mend(&mut self, typing: &mut Typing, steps: &mut Vec<Step>) {
        let Some(bundle) = typing.bundle().filter(|bundle| self.mended.as_ref() != Some(&bundle.text)) else { return };
        if let Some(mended) = typing.mended().filter(|_| !typing.continues_list()) {
            self.counts.mended += 1;
            write(steps, typing, false, |typing| typing.replace(bundle.last, &mended));
        }
        self.mended = typing.bundle().map(|bundle| bundle.text);
    }

    /// 맡긴 구간들의 글이 맡길 때와 같으면 그 글.
    fn asked_text(&self, typing: &Typing, asked: &Asked) -> Option<String> {
        typing.bundle_until(asked.last).map(|bundle| bundle.text).filter(|text| *text == asked.text)
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// 다음에 [`Self::follow`]를 불러야 하는 시각.
    pub fn next(&self) -> Option<u64> {
        self.next
    }

    fn stop(&mut self, steps: &mut Vec<Step>) {
        if self.asked.take().is_some() {
            steps.push(Step::Stop);
        }
    }

    /// 구간이 닫힌 시각을 적는다.
    fn note(&mut self, typing: &Typing, now: u64) {
        self.closed.retain(|(id, _)| typing.shows(*id));
        for id in typing.closed() {
            if self.closed.iter().all(|(known, _)| *known != id) {
                self.closed.push((id, now));
            }
        }
    }
}

fn write(steps: &mut Vec<Step>, typing: &mut Typing, settles: bool, change: impl FnOnce(&mut Typing) -> Vec<Edit>) {
    let over = typing.composed().to_owned();
    let edits = change(typing);
    if !edits.is_empty() {
        steps.push(Step::Write { over, edits, settles });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        keyboard::Field,
        state::{Segment, SegmentState, SegmentState::*},
    };

    const FIRST: &str = "내일 회의는 세 시, 아니 네 시에 해요.";
    const TIDIED: &str = "내일 회의는 네 시에 해요.";
    const ON: Ear = Ear { listening: true, speaking: false, partials: true };
    const OFF: Ear = Ear { listening: false, speaking: false, partials: true };

    /// 입력란과, 거기에 이어진 받아쓰기.
    struct Desk {
        typing: Typing,
        tidying: Tidying,
        /// 확정한 글과 밑줄 친 글.
        fixed: String,
        composed: String,
        asks: Vec<(u64, String)>,
        stops: usize,
    }

    impl Desk {
        fn new(field: Field) -> Self {
            Self::after("", field)
        }

        fn after(before: &str, field: Field) -> Self {
            Self {
                typing: Typing::new(before, field, 0).tidy(true),
                tidying: Tidying::default(),
                fixed: before.to_owned(),
                composed: String::new(),
                asks: Vec::new(),
                stops: 0,
            }
        }

        fn edit(&mut self, edits: Vec<Edit>) {
            self.apply(edits);
            assert_eq!(self.composed, self.typing.composed());
        }

        fn apply(&mut self, edits: Vec<Edit>) {
            for edit in edits {
                match edit {
                    Edit::Commit(text) => {
                        self.fixed += &text;
                        self.composed.clear();
                    }
                    Edit::Compose(text) => self.composed = text,
                    Edit::Settle => self.fixed += &std::mem::take(&mut self.composed),
                    Edit::Remove(text) | Edit::Retake(text) => {
                        self.fixed = self.fixed.strip_suffix(&text).expect("the text is there").to_owned();
                    }
                }
            }
        }

        fn take(&mut self, steps: Vec<Step>) {
            for step in steps {
                match step {
                    Step::Ask { number, text, .. } => self.asks.push((number, text)),
                    Step::Stop => self.stops += 1,
                    Step::Write { over, edits, .. } => {
                        assert!(format!("{}{}", self.fixed, self.composed).ends_with(&over));
                        self.apply(edits);
                    }
                }
            }
            assert_eq!(self.composed, self.typing.composed());
        }

        fn follow(&mut self, ear: Ear, now: u64) {
            let steps = self.tidying.follow(&mut self.typing, ear, now);
            self.take(steps);
        }

        fn hear(&mut self, id: i32, state: SegmentState, text: &str, now: u64) {
            let edits = self.typing.update(&Segment { id, state, text: text.to_owned(), ..Segment::default() });
            self.edit(edits);
            self.follow(ON, now);
        }

        /// 말하고, 구간이 닫히고, 0.3초 뒤에 전사가 끝난다.
        fn say(&mut self, id: i32, text: &str, closed: u64) {
            self.hear(id, Listening, text, closed - 600);
            self.hear(id, Queued, text, closed);
            self.hear(id, Done, text, closed + 300);
        }

        fn answer(&mut self, number: u64, answer: Option<&str>, now: u64) {
            let asked = &self.asks.iter().find(|(asked, _)| *asked == number).unwrap().1;
            let answer = answer.map_or(Answer::Missing, |answer| Answer::check(asked, answer));
            let steps = self.tidying.answered(&mut self.typing, number, answer, now);
            self.take(steps);
        }

        fn shown(&self) -> (&str, &str) {
            (&self.fixed, &self.composed)
        }
    }

    fn prose() -> Field {
        Field { lines: true, ..Field::default() }
    }

    #[test]
    fn a_tidied_text_replaces_what_was_heard_and_then_settles() {
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        assert_eq!(desk.shown(), ("", FIRST));
        assert_eq!(desk.asks, [(1, FIRST.to_owned())]);
        assert_eq!(desk.tidying.next(), Some(3500));
        desk.answer(1, Some(TIDIED), 1900);
        // 바로 바뀌지만, 이어서 말할 수 있으므로 밑줄은 남는다.
        assert_eq!(desk.shown(), ("", TIDIED));
        assert_eq!((desk.tidying.next(), desk.asks.len()), (Some(2400), 1));
        desk.follow(ON, 2399);
        assert_eq!(desk.shown(), ("", TIDIED));
        desk.follow(ON, 2400);
        assert_eq!(desk.shown(), (TIDIED, ""));
        assert_eq!((desk.tidying.next(), desk.stops), (None, 0));
        // 되돌리면 다듬기 전에 보이던 글이다.
        let undo = desk.typing.untidy().unwrap();
        assert_eq!((undo.from.as_str(), undo.to.as_str()), (TIDIED, FIRST));
        // 나중에 단어 타임스탬프가 붙어도 그대로다.
        desk.hear(0, Done, FIRST, 2500);
        assert_eq!(desk.shown(), (TIDIED, ""));
    }

    #[test]
    fn a_late_or_refused_or_missing_answer_leaves_what_was_heard() {
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        desk.follow(ON, 2400);
        assert_eq!(desk.shown(), ("", FIRST));
        desk.follow(ON, 3500);
        assert_eq!((desk.shown(), desk.stops), ((FIRST, ""), 1));
        desk.answer(1, Some(TIDIED), 3600);
        assert_eq!(desk.shown(), (FIRST, ""));
        assert_eq!(desk.typing.untidy(), None);
        for answer in [None, Some(""), Some("내일 점심은 네 시에 먹어요."), Some(FIRST)] {
            let mut desk = Desk::new(prose());
            desk.say(0, FIRST, 1000);
            desk.answer(1, answer, 1900);
            assert_eq!((desk.shown(), desk.tidying.next()), (("", FIRST), Some(2400)));
            desk.follow(ON, 2400);
            assert_eq!((desk.shown(), desk.asks.len()), ((FIRST, ""), 1));
            assert_eq!(desk.typing.untidy(), None);
        }
    }

    #[test]
    fn a_text_with_nothing_to_fix_is_not_asked_but_waits_for_more() {
        let mut desk = Desk::new(prose());
        desk.say(0, "나는 벌써 집에 왔어.", 1000);
        assert_eq!((desk.asks.len(), desk.tidying.next()), (0, Some(2400)));
        assert_eq!(desk.shown(), ("", "나는 벌써 집에 왔어."));
        // 마이크를 끄면 기다리지 않는다.
        desk.follow(OFF, 1500);
        assert_eq!(desk.shown(), ("나는 벌써 집에 왔어.", ""));
        // 물었으면 답이 올 때까지 기다린다.
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        desk.follow(OFF, 1500);
        assert_eq!((desk.shown(), desk.tidying.next()), (("", FIRST), Some(3500)));
        desk.answer(1, Some(TIDIED), 1900);
        assert_eq!(desk.shown(), (TIDIED, ""));
    }

    #[test]
    fn what_is_said_next_is_tidied_together() {
        let mut desk = Desk::new(prose());
        desk.say(0, "회의는 6시에 시작해.", 1000);
        // 소리가 났지만 글이 없다. 확정만 미룬다.
        desk.follow(Ear { speaking: true, ..ON }, 2300);
        desk.follow(Ear { speaking: true, ..ON }, 2400);
        assert_eq!(desk.shown(), ("", "회의는 6시에 시작해."));
        desk.hear(1, Listening, "아니", 2600);
        desk.hear(1, Queued, "아니 7시에 시작해", 3600);
        assert_eq!((desk.shown().0, desk.tidying.next()), ("", None));
        desk.hear(1, Done, "아니 7시에 시작해.", 3900);
        assert_eq!(desk.asks.last().unwrap().1, "회의는 6시에 시작해. 아니 7시에 시작해.");
        assert_eq!(desk.tidying.next(), Some(6100));
        let number = desk.asks.last().unwrap().0;
        desk.answer(number, Some("회의는 7시에 시작해."), 4500);
        assert_eq!(desk.shown(), ("", "회의는 7시에 시작해."));
        // 합친 앞 구간의 소식이 늦게 와도 다시 넣지 않는다.
        desk.hear(0, Done, "회의는 6시에 시작해.", 4600);
        desk.hear(1, Done, "아니 7시에 시작해.", 4600);
        assert_eq!(desk.shown(), ("", "회의는 7시에 시작해."));
        desk.follow(ON, 5000);
        assert_eq!(desk.shown(), ("회의는 7시에 시작해.", ""));
        assert_eq!(desk.typing.untidy().unwrap().to, "회의는 6시에 시작해. 아니 7시에 시작해.");
    }

    #[test]
    fn a_noise_changes_nothing() {
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        desk.follow(Ear { speaking: true, ..ON }, 1400);
        desk.hear(1, Queued, "", 1600);
        assert_eq!((desk.asks.len(), desk.stops), (1, 0));
        desk.answer(1, Some(TIDIED), 1900);
        desk.hear(1, Empty, "", 2000);
        assert_eq!((desk.shown(), desk.tidying.next()), (("", TIDIED), Some(2400)));
        // 소음이 이어져도 끝없이 미루지 않는다. 말소리가 난 때부터 센다.
        desk.follow(Ear { speaking: true, ..ON }, 2300);
        desk.follow(Ear { speaking: true, ..ON }, 4799);
        assert_eq!((desk.shown(), desk.tidying.next()), (("", TIDIED), Some(4800)));
        desk.follow(Ear { speaking: true, ..ON }, 4800);
        assert_eq!(desk.shown(), (TIDIED, ""));
        // 소음이 없어지면 바로 확정한다.
        let mut desk = Desk::new(prose());
        desk.say(0, "나는 벌써 집에 왔어.", 1000);
        desk.follow(Ear { speaking: true, ..ON }, 2300);
        desk.follow(Ear { speaking: true, ..ON }, 3000);
        assert_eq!(desk.shown().0, "");
        desk.follow(ON, 3100);
        assert_eq!(desk.shown(), ("나는 벌써 집에 왔어.", ""));
    }

    #[test]
    fn an_answer_is_used_while_more_is_said() {
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        desk.hear(1, Listening, "그리고 음", 1500);
        assert_eq!((desk.asks.len(), desk.stops), (1, 0));
        desk.answer(1, Some(TIDIED), 1600);
        assert_eq!(desk.shown(), ("", &*format!("{TIDIED} 그리고 음")));
        // 말하는 동안에는 오래 지나도 확정하지 않는다.
        desk.follow(ON, 9000);
        assert_eq!((desk.shown().0, desk.tidying.next()), ("", None));
        desk.hear(1, Queued, "그리고 음 우유도 사 와", 9100);
        desk.hear(1, Done, "그리고 음 우유도 사 와.", 9400);
        // 다듬은 글과 합쳐 다시 맡긴다.
        assert_eq!(desk.asks.last().unwrap(), &(2, format!("{TIDIED} 그리고 음 우유도 사 와.")));
        // 뒤의 구간이 더 끝나도 맡긴 것을 그만두지 않고, 답이 온 뒤에 이어서 맡긴다.
        desk.say(2, "음 빵도 사 와.", 10_100);
        assert_eq!((desk.asks.len(), desk.stops), (2, 0));
        desk.answer(2, Some(&format!("{TIDIED} 그리고 우유도 사 와.")), 10_600);
        // 앞 문장은 확정하고 마지막 문장만 남긴다.
        assert_eq!(desk.shown(), (TIDIED, " 그리고 우유도 사 와. 음 빵도 사 와."));
        assert_eq!(desk.asks.last().unwrap(), &(3, "그리고 우유도 사 와. 음 빵도 사 와.".to_owned()));
        desk.answer(3, None, 10_800);
        desk.follow(ON, 11_500);
        assert_eq!(desk.fixed, format!("{TIDIED} 그리고 우유도 사 와. 음 빵도 사 와."));
        assert_eq!(desk.typing.untidy().unwrap().to, format!("{FIRST} 그리고 음 우유도 사 와. 음 빵도 사 와."));
    }

    #[test]
    fn the_language_of_the_segment_comes_first() {
        let ask = |language: Option<&str>| {
            let mut typing = Typing::new("", prose(), 0).tidy(true);
            let mut tidying = Tidying::default();
            tidying.speak(Some("ko"));
            let language = language.map(str::to_owned);
            typing.update(&Segment { id: 0, state: Done, text: FIRST.to_owned(), language, ..Segment::default() });
            let steps = tidying.follow(&mut typing, ON, 0);
            let [Step::Ask { language, .. }] = steps.as_slice() else { panic!("{steps:?}") };
            language.clone()
        };
        assert_eq!((ask(Some("ja")).as_deref(), ask(None).as_deref()), (Some("ja"), Some("ko")));
    }

    #[test]
    fn a_text_whose_underline_was_removed_is_taken_back_first() {
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        desk.typing.loosen();
        let steps = desk.tidying.answered(&mut desk.typing, 1, Answer::Tidied(TIDIED.to_owned()), 1500);
        let edits = vec![Edit::Retake(FIRST.to_owned()), Edit::Compose(TIDIED.to_owned())];
        assert_eq!(steps, [Step::Write { over: FIRST.to_owned(), edits, settles: false }]);
        // 글이 그대로면 글을 넣지 않고 확정한다. 밑줄이 없어진 것으로 잘못 알았을 수 있으므로 밑줄은 없앤다.
        desk.typing.loosen();
        let steps = desk.tidying.follow(&mut desk.typing, ON, 2400);
        assert_eq!(steps, [Step::Write { over: TIDIED.to_owned(), edits: vec![Edit::Settle], settles: true }]);
        assert_eq!((desk.typing.typed(), desk.typing.speaks()), (TIDIED, false));
    }

    #[test]
    fn a_number_is_not_cut_at_its_point() {
        let mut desk = Desk::new(prose());
        desk.say(0, "음 값은 3.5달러야.", 1000);
        desk.answer(1, Some("값은 3.5달러야."), 1500);
        assert_eq!(desk.shown(), ("", "값은 3.5달러야."));
        // 줄을 나눈 글은 묻지 않는다.
        let mut desk = Desk::new(prose());
        desk.say(0, "살 것은\n1. 음 우유\n2. 음 빵", 1000);
        assert_eq!(desk.asks, []);
    }

    #[test]
    fn touching_the_keys_settles_what_is_shown() {
        // 글자와 문장 부호.
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        let edits = desk.typing.hand("가", true);
        assert_eq!(edits, [Edit::Settle, Edit::Commit("가".to_owned())]);
        desk.edit(edits);
        desk.follow(ON, 1500);
        assert_eq!((desk.shown(), desk.stops), ((&*format!("{FIRST}가"), ""), 1));
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        desk.answer(1, Some(TIDIED), 1500);
        let edits = desk.typing.hand("!", true);
        desk.edit(edits);
        assert_eq!(desk.shown(), ("내일 회의는 네 시에 해요!", ""));
        assert_eq!(desk.typing.untidy().unwrap().to, "내일 회의는 세 시, 아니 네 시에 해요!");
        // 지우기와 커서.
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        desk.answer(1, Some(TIDIED), 1500);
        assert_eq!(desk.typing.erase(1), None);
        let edits = desk.typing.settle();
        desk.edit(edits);
        assert_eq!(desk.shown(), (TIDIED, ""));
        assert_eq!(desk.typing.untidy().unwrap().to, FIRST);
        // 커서를 옮기면 잊는다.
        desk.typing.moved("");
        desk.follow(ON, 1700);
        assert_eq!((desk.typing.untidy(), desk.tidying.next()), (None, None));
        // 전사를 기다리는 동안 이어서 쳤으면 다듬지 않는다.
        let mut desk = Desk::new(prose());
        desk.hear(0, Queued, FIRST, 1000);
        let edits = desk.typing.hand("가", true);
        desk.edit(edits);
        desk.hear(0, Done, FIRST, 1300);
        assert_eq!((desk.shown(), desk.asks.len()), ((&*format!("{FIRST}가"), ""), 0));
    }

    #[test]
    fn a_letter_being_composed_is_not_touched_by_an_answer() {
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        let edits = desk.typing.hand("ㄱ", false);
        desk.edit(edits);
        assert_eq!(desk.shown(), (FIRST, "ㄱ"));
        // 조합하는 중에 답이 왔다. 시스템의 알림보다 먼저 올 수도 있다.
        desk.answer(1, Some(TIDIED), 1500);
        desk.follow(ON, 1600);
        assert_eq!((desk.shown(), desk.tidying.next()), ((FIRST, "ㄱ"), None));
        let edits = desk.typing.hand("가", true);
        desk.edit(edits);
        assert_eq!(desk.fixed, format!("{FIRST}가"));
        // 조합하는 중에 말한 글은 그 앞에 바로 확정한다.
        let mut desk = Desk::new(prose());
        desk.typing.adopt("ㄱ", "");
        desk.composed = "ㄱ".to_owned();
        desk.hear(0, Queued, "", 1000);
        desk.hear(0, Done, FIRST, 1300);
        assert_eq!((desk.shown(), desk.asks.len()), ((FIRST, "ㄱ"), 0));
    }

    #[test]
    fn a_field_opened_again_goes_on_tidying() {
        use crate::keyboard::Reading;
        // 앱이 같은 칸을 다시 열거나, 화면을 돌려 새로 만들었다. 글은 그대로이고 밑줄만 없다.
        for turned in [false, true] {
            let mut desk = Desk::new(prose());
            desk.say(0, FIRST, 1000);
            let reading = Reading::Text(FIRST);
            let edits = match turned {
                true => desk.typing.rejoin(prose(), reading, Some(""), 1).unwrap(),
                false => desk.typing.reopen(prose(), reading, 1),
            };
            assert_eq!(edits, [Edit::Settle]);
            let answer = Answer::Tidied(TIDIED.to_owned());
            let steps = desk.tidying.answered(&mut desk.typing, 1, answer, 1500);
            let edits = vec![Edit::Retake(FIRST.to_owned()), Edit::Compose(TIDIED.to_owned())];
            assert_eq!(steps, [Step::Write { over: FIRST.to_owned(), edits, settles: false }]);
        }
        // 다른 글이 있는 칸이면 잊는다. 늦게 온 답도 넣지 않는다.
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        assert_eq!(desk.typing.reopen(prose(), Reading::Text("다른 글"), 1), []);
        (desk.fixed, desk.composed) = ("다른 글".to_owned(), String::new());
        desk.follow(ON, 1400);
        desk.answer(1, Some(TIDIED), 1500);
        assert_eq!((desk.shown(), desk.tidying.next(), desk.stops), (("다른 글", ""), None, 1));
        // 비밀번호나 검색어를 적는 칸으로 바뀌었으면 새로 말한 글은 바로 확정한다.
        desk.typing.reopen(Field { phrase: true, ..prose() }, Reading::Text("다른 글"), 1);
        desk.hear(1, Done, FIRST, 2000);
        assert!(!desk.typing.speaks());
    }

    #[test]
    fn a_text_the_app_lost_is_put_back_when_it_settles() {
        use crate::keyboard::Reading;
        const NEXT: &str = "그리고 나는 벌써 집에 왔어.";
        for turned in [false, true] {
            let mut desk = Desk::new(prose());
            desk.say(0, "네.", 1000);
            desk.follow(ON, 2400);
            desk.say(1, NEXT, 5000);
            assert_eq!(desk.shown(), ("네.", &*format!(" {NEXT}")));
            // 확정한 글만 남고 밑줄 친 글이 없어졌다.
            desk.composed.clear();
            let edits = match turned {
                true => desk.typing.rejoin(prose(), Reading::Text("네."), Some(""), 2).unwrap(),
                false => desk.typing.reopen(prose(), Reading::Text("네."), 2),
            };
            desk.edit(edits);
            desk.follow(ON, 6400);
            assert_eq!(desk.shown(), (&*format!("네. {NEXT}"), ""), "{turned}");
            assert_eq!(desk.typing.typed(), format!("네. {NEXT}"));
        }
    }

    #[test]
    fn a_text_before_other_text_is_kept_apart_when_it_settles() {
        let around = |after: &str| super::super::Around::new("오늘 ".to_owned(), after.to_owned());
        // 말한 뒤에 커서의 뒤에 글이 생겼다.
        let mut desk = Desk::after("오늘 ", prose());
        desk.say(0, "나는 벌써 집에 왔어.", 1000);
        desk.typing.around = around("회의해요");
        desk.follow(OFF, 1500);
        assert_eq!(desk.shown(), ("오늘 나는 벌써 집에 왔어 ", ""));
        // 처음부터 있었으면 다듬지 않고 전처럼 띄워 확정한다.
        let mut desk = Desk::after("오늘 ", prose());
        desk.typing = Typing::new(around("회의해요"), prose(), 0).tidy(true);
        desk.say(0, "오후에.", 1000);
        assert_eq!(desk.shown(), ("오늘 오후에 ", ""));
    }

    #[test]
    fn a_cough_does_not_keep_sentences_apart() {
        let mut desk = Desk::new(prose());
        desk.say(0, "회의는 6시에 시작해.", 1000);
        desk.hear(1, Queued, "", 1500);
        desk.hear(1, Empty, "", 1700);
        desk.say(2, "아니 7시에 시작해.", 2300);
        assert_eq!(desk.typing.bundle().unwrap().text, "회의는 6시에 시작해. 아니 7시에 시작해.");
        assert_eq!(desk.shown(), ("", "회의는 6시에 시작해. 아니 7시에 시작해."));
        // 기침한 구간을 기다리는 동안 다음 말이 먼저 끝났어도 같다.
        let mut desk = Desk::new(prose());
        desk.say(0, "회의는 6시에 시작해.", 1000);
        desk.hear(1, Queued, "", 1500);
        desk.say(2, "아니 7시에 시작해.", 2300);
        desk.hear(1, Empty, "", 2700);
        assert_eq!(desk.typing.bundle().unwrap().text, "회의는 6시에 시작해. 아니 7시에 시작해.");
    }

    #[test]
    fn finishing_right_after_a_correction_waits_for_its_text() {
        let mut desk = Desk::new(prose());
        desk.say(0, "모임은 토요일 저녁에 하자.", 1000);
        desk.hear(1, Listening, "아니 일요일", 1900);
        // "완료"를 눌러 마이크가 꺼진 것을 최종 결과보다 먼저 안다.
        let edits =
            desk.typing
                .update(&Segment { id: 1, state: Queued, text: "아니 일요일".to_owned(), ..Segment::default() });
        desk.edit(edits);
        desk.follow(OFF, 2500);
        assert_eq!(desk.shown().0, "");
        let done =
            Segment { id: 1, state: Done, text: "아니 일요일 저녁에 하자.".to_owned(), ..Segment::default() };
        let edits = desk.typing.update(&done);
        desk.edit(edits);
        desk.follow(OFF, 2800);
        assert_eq!(desk.asks.last().unwrap().1, "모임은 토요일 저녁에 하자. 아니 일요일 저녁에 하자.");
    }

    #[test]
    fn a_value_said_again_is_mended_before_asking() {
        const ONCE: &str = "분리수거는 수요일이야.";
        const MENDED: &str = "분리수거는 목요일이야.";
        let mut desk = Desk::new(prose());
        desk.say(0, ONCE, 1000);
        desk.say(1, "아니 목요일.", 2300);
        assert_eq!((desk.shown(), desk.tidying.counts().mended), (("", MENDED), 1));
        // 묻는다면 고친 글을 묻는다.
        assert!(desk.asks.iter().all(|(_, text)| text == ONCE || text == MENDED));
        // 다시 고쳐 말해도 된다.
        desk.say(2, "아니 금요일.", 3600);
        assert_eq!(desk.shown(), ("", "분리수거는 금요일이야."));
        desk.follow(ON, 6100);
        assert_eq!(desk.shown(), ("분리수거는 금요일이야.", ""));
        assert_eq!(desk.typing.untidy().unwrap().to, format!("{ONCE} 아니 목요일. 아니 금요일."));
        // 앞의 글을 맡긴 채여도 바로 고친다. 그 답은 쓰지 않고 고친 글로 다시 맡긴다.
        let mut desk = Desk::new(prose());
        desk.say(0, "음 분리수거는 수요일이야.", 1000);
        assert_eq!(desk.asks.len(), 1);
        desk.say(1, "아니 목요일.", 2300);
        assert_eq!((desk.shown(), desk.stops), (("", "음 분리수거는 목요일이야."), 1));
        desk.answer(1, Some(ONCE), 2700);
        assert_eq!(desk.shown(), ("", "음 분리수거는 목요일이야."));
        desk.answer(2, Some(MENDED), 2900);
        desk.follow(ON, 3700);
        assert_eq!(desk.shown(), (MENDED, ""));
        assert_eq!(desk.typing.untidy().unwrap().to, "음 분리수거는 수요일이야. 아니 목요일.");
        // 확정한 글은 찾아가 고치지 않는다.
        let mut desk = Desk::new(prose());
        desk.say(0, ONCE, 1000);
        desk.follow(OFF, 3500);
        desk.say(1, "아니 목요일.", 6000);
        desk.follow(OFF, 8500);
        assert_eq!(desk.fixed, format!("{ONCE} 아니 목요일."));
    }

    #[test]
    fn a_short_correction_is_joined_even_if_its_text_comes_late() {
        // 에뮬레이터에서 잰 시각이다. 짧은 말은 전사가 끝날 때까지 글이 보이지 않고, 그때는 앞 구간이 닫힌 지 3초가 지났다.
        let mut desk = Desk::new(prose());
        desk.hear(0, Queued, "", 26_778);
        desk.hear(0, Done, "분리수거는 수요일이야.", 28_148);
        desk.follow(Ear { speaking: true, ..ON }, 28_200);
        desk.hear(1, Queued, "", 29_258);
        desk.follow(ON, 29_338);
        assert_eq!(desk.shown(), ("", "분리수거는 수요일이야."));
        desk.hear(1, Done, "아니 목요일.", 29_810);
        assert_eq!(desk.shown(), ("", "분리수거는 목요일이야."));
        // 늦게 쉬었다가 말해도 확정하기 전에 말하기 시작했으면 합친다.
        let mut desk = Desk::new(prose());
        desk.say(0, "분리수거는 수요일이야.", 1000);
        desk.follow(Ear { speaking: true, ..ON }, 2300);
        desk.hear(1, Queued, "", 3900);
        desk.follow(ON, 4800);
        desk.hear(1, Done, "아니 목요일.", 5500);
        assert_eq!(desk.shown(), ("", "분리수거는 목요일이야."));
    }

    #[test]
    fn a_long_sentence_is_joined_without_partial_results() {
        let blind = Ear { speaking: true, partials: false, ..ON };
        let mut desk = Desk::new(prose());
        desk.say(0, "세 시에 봐.", 1000);
        desk.follow(blind, 2300);
        // 중간 결과를 껐으면 말하는 동안 글이 보이지 않는다.
        desk.follow(blind, 9000);
        assert_eq!((desk.shown(), desk.tidying.next()), (("", "세 시에 봐."), None));
        desk.hear(1, Queued, "", 9100);
        assert_eq!(desk.tidying.next(), Some(11_600));
        desk.hear(1, Done, "아니 네 시에 본관에서 봐.", 9800);
        assert_eq!(desk.typing.bundle().unwrap().text, "세 시에 봐. 아니 네 시에 본관에서 봐.");
        // 말이 아니었으면 바로 확정한다.
        let mut desk = Desk::new(prose());
        desk.say(0, "나는 벌써 집에 왔어.", 1000);
        desk.follow(blind, 2300);
        desk.follow(Ear { speaking: false, ..blind }, 5000);
        assert_eq!(desk.shown(), ("나는 벌써 집에 왔어.", ""));
    }

    #[test]
    fn sentences_before_a_tidied_one_settle_first() {
        const FRONT: &str = "자료는 제가 보낼게요.";
        let mut desk = Desk::new(prose());
        desk.say(0, &format!("{FRONT} {FIRST}"), 1000);
        desk.answer(1, Some(&format!("{FRONT} {TIDIED}")), 1500);
        assert_eq!(desk.shown(), (FRONT, &*format!(" {TIDIED}")));
        desk.follow(ON, 2400);
        assert_eq!(desk.fixed, format!("{FRONT} {TIDIED}"));
        assert_eq!(desk.typing.untidy().unwrap().to, format!("{FRONT} {FIRST}"));
    }

    #[test]
    fn a_value_said_again_after_a_broken_off_text_is_mended() {
        let bare = Field { drops_stop: true, ..prose() };
        let mut desk = Desk::new(bare);
        desk.say(0, "분리수거는 수요일에.", 1000);
        desk.say(1, "아니 목요일.", 2300);
        assert_eq!((desk.composed.as_str(), desk.tidying.counts().mended), ("분리수거는 목요일에", 1));
        // 다른 곳을 고쳤으면 끊긴 말의 뒤에 마침표를 남기지 않는다.
        let mut desk = Desk::new(bare);
        desk.say(0, "저는 다음 주부터.", 1000);
        desk.say(1, "아니 그런데 분리수거는 수요일이야.", 2300);
        desk.say(2, "아니 목요일.", 3600);
        assert_eq!(desk.composed, "저는 다음 주부터 아니 그런데 분리수거는 목요일이야");
    }

    #[test]
    fn short_pauses_leave_room_for_answers() {
        // 0.8초 쉬고 이어 말하기를 되풀이한다. 답은 다음 말의 첫 글보다 늦게 온다.
        let mut desk = Desk::new(prose());
        let mut answered = 0;
        for id in 0..12 {
            let closed = 5000 * (i64::from(id) as u64 + 1);
            desk.hear(id, Listening, "내일 회의는", closed - 3000);
            if let Some((number, text)) = desk.asks.get(answered).cloned() {
                desk.answer(number, Some(&text.replace("세 시, 아니 ", "")), closed - 2600);
                answered += 1;
            }
            desk.hear(id, Queued, FIRST, closed);
            desk.hear(id, Done, FIRST, closed + 300);
        }
        let (number, text) = desk.asks[answered].clone();
        desk.answer(number, Some(&text.replace("세 시, 아니 ", "")), 60_900);
        desk.follow(ON, 61_400);
        assert_eq!((desk.shown().1, desk.stops), ("", 0));
        assert_eq!(desk.fixed, [TIDIED; 12].join(" "));
        assert_eq!(desk.typing.untidy().unwrap().to, [FIRST; 12].join(" "));
        assert_eq!(desk.tidying.counts(), Counts { asked: 12, tidied: 12, ..Counts::default() });
    }

    #[test]
    fn some_fields_are_settled_at_once() {
        let done = |field: Field, before: &str, after: &str, tidies: bool| {
            let around = super::super::Around::new(before.to_owned(), after.to_owned());
            let mut typing = Typing::new(around, field, 0).tidy(tidies);
            typing.update(&Segment { id: 0, state: Done, text: FIRST.to_owned(), ..Segment::default() });
            typing.bundle().is_none() && !typing.speaks()
        };
        assert!(!done(prose(), "", "", true) && !done(prose(), "네. ", "\n다음 줄", true));
        assert!(done(prose(), "", "", false));
        assert!(done(Field { phrase: true, ..prose() }, "", "", true));
        assert!(done(prose(), "오늘 ", "회의", true));
        // 기록하지 말라는 칸에서도 다듬는다.
        assert!(!done(Field { secret: true, ..prose() }, "", "", true));
        // 앞의 목록을 이어 적으면 묻지 않고, 번호를 그대로 둔다.
        let mut desk = Desk::after("1. 우유\n2. 빵", prose());
        desk.say(0, "셋째, 음, 달걀.", 1000);
        assert_eq!(desk.asks, []);
        desk.follow(OFF, 1500);
        assert_eq!(desk.fixed, "1. 우유\n2. 빵\n3. 음, 달걀");
    }

    #[test]
    fn the_last_stop_is_left_out() {
        let mut desk = Desk::after("네", Field { drops_stop: true, ..prose() });
        desk.say(0, FIRST, 1000);
        let bare = |text: &str| text.trim_end_matches('.').to_owned();
        // 모델에는 마침표를 붙여 묻는다.
        assert_eq!(desk.asks, [(1, FIRST.to_owned())]);
        assert_eq!(desk.composed, format!(" {}", bare(FIRST)));
        desk.answer(1, Some(TIDIED), 1500);
        desk.follow(ON, 2400);
        assert_eq!(desk.fixed, format!("네 {}", bare(TIDIED)));
        assert_eq!(desk.typing.untidy().unwrap().to, format!(" {}", bare(FIRST)));
        // 이어서 말하면 앞에 넣지 않은 마침표를 넣고, 모델에는 새로 말한 글만 묻는다.
        desk.say(1, "음 그리고 우유도 사 와.", 9000);
        assert_eq!(desk.asks.last().unwrap().1, "음 그리고 우유도 사 와.");
        desk.answer(2, Some("그리고 우유도 사 와."), 9400);
        desk.follow(ON, 10_400);
        assert_eq!(desk.fixed, format!("네 {TIDIED} 그리고 우유도 사 와"));
        let undo = desk.typing.untidy().unwrap();
        assert_eq!(undo.to, format!(" {FIRST} 음 그리고 우유도 사 와"));
        assert_eq!(desk.typing.left(&undo.to), Some('.'));
    }

    #[test]
    fn a_long_text_settles_from_the_front() {
        let long = |c: &str| format!("{}요.", c.repeat(98));
        let mut desk = Desk::new(prose());
        desk.say(0, &long("가"), 1000);
        desk.say(1, &long("나"), 2200);
        // 맡긴 답이 올 수 있으면 기다린다.
        assert_eq!((desk.shown().0, desk.asks.len()), ("", 1));
        desk.follow(ON, 3800);
        assert_eq!(desk.shown(), (&*long("가"), &*format!(" {}", long("나"))));
        assert_eq!(desk.typing.bundle().unwrap().text, long("나"));
        // 한 구간이 길면 마지막 문장만 남긴다.
        let mut desk = Desk::new(prose());
        desk.say(0, &format!("{} {}", long("가"), long("나")), 1000);
        assert_eq!(desk.shown(), (&*long("가"), &*format!(" {}", long("나"))));
        // 남긴 문장만 묻고, 이미 전사한 구간의 소식은 다시 넣지 않는다.
        assert_eq!(desk.asks, [(1, long("나"))]);
        desk.hear(0, Done, "다른 글.", 1500);
        desk.follow(ON, 3500);
        assert_eq!(desk.shown(), (&*format!("{} {}", long("가"), long("나")), ""));
        assert_eq!(desk.typing.untidy(), None);
        // 나눌 문장이 없으면 그대로 다듬는다.
        let mut desk = Desk::new(prose());
        desk.say(0, &"가".repeat(300), 1000);
        assert_eq!(desk.shown(), ("", &*"가".repeat(300)));
    }

    #[test]
    fn a_text_the_app_sent_is_forgotten() {
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        // 답을 넣기 직전에 입력란이 비어 있는 것을 알았다.
        desk.typing.lose();
        (desk.fixed, desk.composed) = Default::default();
        desk.answer(1, Some(TIDIED), 1500);
        desk.follow(ON, 3500);
        assert_eq!((desk.shown(), desk.tidying.next()), (("", ""), None));
        desk.hear(0, Done, FIRST, 3600);
        assert_eq!(desk.shown(), ("", ""));
    }
}
