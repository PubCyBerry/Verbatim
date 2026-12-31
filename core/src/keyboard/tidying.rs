//! 말이 끝나면 언어 모델로 저절로 다듬는다. 언제 묻고 언제 확정할지 정하며, 모델과 입력란은 모른다.
//!
//! 전사한 글은 밑줄 친 채로 두었다가, 다듬은 글로 한 번에 바꾸고 밑줄을 없앤다. 밑줄이 없는 글은 저절로 바꾸지 않는다. 맡긴
//! 구간들의 글이 맡길 때와 달라졌으면 그만두고, 맡긴 것이 없는데 다듬을 글이 있으면 맡긴다.
//!
//! 말이 끝나면 이번에 말한 글 전체를 한 번 정리한다. 모두 밑줄 친 글이면 그대로 두고 답을 기다리고, 앞의 글을 이미 확정했으면 나머지도
//! 확정하고 기다렸다가 한 번에 바꾼다.
//!
//! 앞의 말을 거둔 것인지 확신할 수 없는 답은 말이 끝난 뒤에 넣는다. 듣는 동안에는 되돌리기 버튼이 없어, 틀린 답이면 돌아갈 수 없다.

mod pausing;

use self::pausing::Pausing;
use super::{
    Edit, Typing,
    arranging::{self, Arranging, Room, Whole},
    swap::Swap,
};
use crate::{
    guard::guard,
    polish::{self, Kept, Unsure},
    refine,
};

/// 구간이 닫힌 뒤 확정하기까지의 시간(ms). 그 안에 다시 말하면 앞의 글과 합친다.
///
/// 침묵이 0.6초 이어지면 구간이 닫히므로, 말을 마친 때부터 2초다.
const CALM: u64 = 1400;

/// 구간이 닫힌 뒤 답을 기다리는 가장 긴 시간(ms). 새 구간의 글이 보이기를 기다릴 때는 그 구간이 열린 때와, 닫혀서 전사를 시작한 때부터 센다.
const LIMIT: u64 = 2500;

/// 잘못 들은 낱말을 고르는 답을 기다리는 가장 긴 시간(ms). 이미 넣은 글이 뒤늦게 바뀌지 않게 한다.
const CHOOSING: u64 = 1500;

/// 정리한 글을 넣게 한 뒤, 넣은 것을 알기까지 기다리는 가장 긴 시간(ms).
const PLACING: u64 = 500;

/// 한 번에 다듬는 가장 긴 글(글자).
const LONGEST: usize = 160;

/// 말한 것을 거둔 것인지 확신할 수 없는 답도 넣을지 여부. `false`이면 확실한 답만 넣는다.
const DOUBTFUL: bool = true;

/// 할 일. 차례대로 한다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// 이 글을 언어 모델에 맡긴다. 앞에 맡긴 것이 있으면 그만둔다.
    ///
    /// `language`는 전사한 언어의 코드이고, 모르면 `None`이다.
    Ask { number: u64, text: String, language: Option<String> },
    /// 말한 글을 모두 정리했다. 이 글에서 음성 모델이 헷갈린 낱말을 문맥으로 고르게 한다. 고른 것이 있으면 [`Answer::Tidied`]로 답한다.
    Choose { number: u64, text: String },
    /// 맡긴 것을 그만둔다.
    Stop,
    /// 입력란에 할 일. `settles`이면 확정하는 것이고, 아니면 다듬은 글을 넣는 것이다.
    ///
    /// 커서 앞의 글이 `over`로 끝나지 않으면 앱이 글을 보냈거나 바꾼 것이다. 넣지 않고 [`Typing::lose`]를 부른다.
    Write { over: String, edits: Vec<Edit>, settles: bool },
    /// 확정한 말한 글을 정리한 글로 바꾼다. 말한 글이 커서 앞에 그대로 있을 때만 하고, 못 하면 알리지 않고 그만둔다.
    ///
    /// 바꿨으면 [`Typing::retell`]에 `swap.to`와 `held`를 넘긴다.
    Put { swap: Swap, held: Option<char> },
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
    /// 말이 끝났으면 그 입력란.
    ///
    /// 입력란이 열려 있고, 마이크가 꺼지고, 전사가 끝나고, 연필이 듣거나 묻고 있지 않을 때다. 그동안에는 부를 때마다
    /// 넘기고, 다시 말하거나 연필을 누르면 `None`을 넘긴다. 그러면 맡긴 것을 그만둔다.
    pub end: Option<Room>,
    /// 마이크를 켠 채 듣고 있고, 말한 글을 정리해도 되는 입력란이면 그 입력란. 나머지 조건은 `end`와 같다.
    pub rests: Option<Room>,
}

/// 맡긴 물음의 답.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// 다듬은 글. 믿을 수 있는지 확인했다.
    Tidied(String),
    /// 말한 것을 거둔 것인지 확신할 수 없는 글. 말이 끝나면 넣는다.
    Unsure(Unsure),
    /// 고칠 것이 없다.
    Same,
    /// 믿을 수 없어 버렸다.
    Refused,
    /// 답하지 못했다.
    Missing,
}

impl Answer {
    /// 맡긴 글 `asked`에 모델이 쓴 `answer`를 확인한다. `lines`는 줄을 나눈 글을 넣을 수 있는지([`Room::lines`]) 여부다. 글에 따라 오래 걸릴
    /// 수 있으므로 입력란을 다루는 스레드에서 부르지 않는다.
    ///
    /// 확인하다 panic이 나면 답을 버린다. 말한 글이 그대로 남으므로 앱을 끝낼 일이 아니다.
    pub fn check(asked: &str, answer: &str, lines: bool) -> Self {
        guard(|| Self::judge(asked, answer, lines, DOUBTFUL)).unwrap_or(Self::Refused)
    }

    fn judge(asked: &str, answer: &str, lines: bool, doubtful: bool) -> Self {
        // "2~3시간"을 "두세 시간"으로 적은 답은 말한 글의 표기로 넣는다.
        let answer = polish::respell(asked, answer.trim());
        let answer = polish::keep_open(asked, &polish::keep_short(asked, &answer));
        if polish::is_short_list(asked, &answer) || polish::is_led_by_task(&answer) {
            return Self::spaced(asked, &polish::unlist(asked, &answer), lines, doubtful);
        }
        // 확인하면서 되살린 말 때문에 항목이 줄거나 한 항목에 두 문장이 섞일 수 있다.
        match Self::spaced(asked, &answer, lines, doubtful) {
            Self::Tidied(text) | Self::Unsure(Unsure { text, .. })
                if polish::is_short_list(asked, &text) || polish::straddles(asked, &answer, &text) =>
            {
                Self::spaced(asked, &polish::unlist(asked, &answer), lines, doubtful)
            }
            found => found,
        }
    }

    fn spaced(asked: &str, answer: &str, lines: bool, doubtful: bool) -> Self {
        // 띄어쓰기는 말한 글과 같게 되돌려 확인하고, 뜻이 달라지지 않는 것만 답대로 띄어 쓴다. "사와"와 "사 와"
        let (plain, cuts) = polish::unspace(asked, answer);
        match Self::weigh(asked, &plain, lines, doubtful) {
            Self::Same if !cuts.is_empty() => Self::Tidied(polish::respace(&plain, &cuts)),
            Self::Tidied(text) => Self::Tidied(polish::respace(&text, &cuts)),
            Self::Unsure(told) => Self::Unsure(Unsure { text: polish::respace(&told.text, &cuts), ..told }),
            found => found,
        }
    }

    fn weigh(asked: &str, answer: &str, lines: bool, doubtful: bool) -> Self {
        if answer == asked {
            return Self::Same;
        }
        match polish::weigh(asked, answer, lines, doubtful) {
            Ok(Kept::Sure(text)) => Self::Tidied(text),
            Ok(Kept::Told(told)) => Self::Unsure(told),
            Err(_) => Self::Refused,
        }
    }
}

/// 말이 끝나면 넣을 답과 그 원래 글.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Doubt {
    /// 맡긴 글.
    was: String,
    /// 그 대신 넣을 글.
    now: String,
}

/// 말하는 동안 받아 둔 답과 그 자리.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    /// 답을 받을 때 그 앞에 확정해 둔 말한 글.
    before: String,
    /// 말한 글 전체에서 맡긴 글이 시작하는 자리. 말이 끝난 뒤에 정한다.
    at: usize,
    doubt: Doubt,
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
    /// 말이 끝난 뒤 줄을 나누거나 글 전체를 바꾸게 한 수.
    pub arranged: u64,
}

#[derive(Clone, Debug)]
struct Asked {
    number: u64,
    /// 마지막 구간의 번호.
    last: i32,
    text: String,
    /// 이때까지 답이 없으면 긴 글을 더 붙들고 있지 않는다.
    until: u64,
    /// 말한 글 전체를 맡긴 것이면 말이 끝난 때.
    ended: Option<u64>,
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
    /// 말하는 동안 온, 줄을 나눈 답과 그 원래 글. 말이 끝났을 때 글이 그대로면 쓴다.
    lined: Option<(String, String)>,
    /// 말하는 동안 온, 확신할 수 없는 답. 말이 끝났을 때 글이 그대로면 넣는다.
    held: Vec<Held>,
    /// `held`를 넣게 한 때와 그때의 확정한 글. 넣은 뒤에 글 전체를 묻는다.
    putting: Option<(u64, String)>,
    /// 답을 받아 넣었거나 그대로 두기로 한 글.
    answered: Option<String>,
    /// 확정한 글에 맡긴 물음.
    arranging: Option<Arranging>,
    /// 음성 모델이 헷갈린 낱말이 있거나 찾고 있는지 여부.
    doubtful: bool,
    /// 낱말을 고르게 한 물음.
    choosing: Option<Arranging>,
    /// 이미 고르게 한 글.
    chosen: Option<String>,
    /// 정리한 글로 바꾸게 한 글과, 바뀌기를 기다리는 때의 끝.
    placing: Option<(String, u64)>,
    now: u64,
    /// 말이 끝난 때.
    ended: Option<u64>,
    /// 마이크를 켠 채 쉴 때 정리한 것.
    pausing: Pausing,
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
    ///
    /// 받아쓰기를 시작할 때 부른다. 앞의 받아쓰기에서 쉴 때 정리한 것은 잊는다.
    pub fn speak(&mut self, code: Option<&str>) {
        self.code = code.map(str::to_owned);
        self.pausing = Pausing::default();
        (self.chosen, self.placing) = (None, None);
    }

    /// 음성 모델이 헷갈린 낱말이 있거나 찾고 있는지 알린다. [`Self::follow`]의 앞에 부른다.
    pub fn doubt(&mut self, doubtful: bool) {
        self.doubtful = doubtful;
    }

    /// 일을 하나 마칠 때마다, 그리고 [`Self::next`]의 시각에 부른다.
    pub fn follow(&mut self, typing: &mut Typing, ear: Ear, now: u64) -> Vec<Step> {
        (self.ear, self.next, self.now) = (ear, None, now);
        self.ended = ear.end.and(self.ended.or(Some(now)));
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
        self.note_done(typing);
        if let Some(choosing) = self.choosing.take() {
            if ear.end.is_some() && typing.is_own() && choosing.stands(typing) && now < choosing.until() {
                self.next = Some(choosing.until());
                self.choosing = Some(choosing);
            } else {
                steps.push(Step::Stop);
            }
        }
        self.arrange(typing, now, &mut steps);
        let rests = self.ear.rests.filter(|_| self.unheard.is_none());
        let Some(bundle) = typing.bundle() else {
            self.settled = None;
            if let Some(room) = rests {
                self.rest(typing, room, now, &mut steps);
            }
            self.choose(typing, &mut steps);
            return steps;
        };
        let bundle_text = bundle.text.clone();
        let hearing = typing.is_hearing() || ear.speaking && !ear.partials && !typing.is_unheard();
        let closed = self.closed.iter().find(|(id, _)| *id == bundle.last).map_or(now, |(_, at)| *at);
        let limit = closed + LIMIT;
        if self.asked.is_none() && self.settled.as_ref() != Some(&bundle.text) && (hearing || now < limit) {
            let language = bundle.language.or_else(|| self.code.clone());
            // 줄을 나눈 글과 앞에 있는 목록의 다음 항목은 넣을 때 번호를 매긴다. 다듬은 글로 바꾸면 번호가 어긋난다.
            let listed = bundle.text.contains('\n') || typing.continues_list();
            if !listed && polish::worth(&bundle.text, language.as_deref()) {
                let number = self.ask(&bundle.text, language, &mut steps);
                self.asked =
                    Some(Asked { number, last: bundle.last, text: bundle.text, until: now + LIMIT, ended: None });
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
        // 글 전체를 맡긴 것이면 확정한 뒤에도 답을 기다린다.
        let whole = self.asked.take_if(|asked| asked.ended.is_some());
        self.stop(&mut steps);
        self.settled = None;
        self.pausing.confirm(typing, &bundle_text);
        write(&mut steps, typing, true, Typing::confirm);
        if let Some(room) = rests {
            self.rest(typing, room, now, &mut steps);
        }
        if let Some(Asked { number, text, ended: Some(ended), .. }) = whole {
            self.wait(Arranging::new(number, text, typing, ended));
        }
        self.choose(typing, &mut steps);
        steps
    }

    /// 말이 끝나고 정리도 마쳤으면, 헷갈린 낱말을 고르게 한다. 같은 글은 한 번만 맡긴다.
    ///
    /// 글을 먼저 넣고 나중에 낱말만 바꾼다. 줄을 나눈 글은 하지 않는다. 정리가 늦게 끝나 [`arranging::LIMIT`]이 지났으면 하지 않는다. 그때까지
    /// 답을 기다릴 수 없으면 기다릴 수 있는 만큼만 기다린다.
    fn choose(&mut self, typing: &Typing, steps: &mut Vec<Step>) {
        let ended = self.ear.end.is_some() && !self.ear.listening && self.unheard.is_none();
        let waits = self.asked.is_some() || self.arranging.is_some() || self.choosing.is_some();
        if !self.doubtful || !ended || waits || !typing.is_own() || self.chosen.as_deref() == Some(typing.typed()) {
            return;
        }
        if let Some((_, until)) =
            self.placing.as_ref().filter(|(typed, until)| typing.typed() == typed && self.now < *until)
        {
            // 정리한 글로 바꾸게 하고 아직 바꾸기 전이다. 바꾸지 못했으면 있는 글에서 고른다.
            self.next = Some(self.next.map_or(*until, |next| next.min(*until)));
            return;
        }
        self.chosen = Some(typing.typed().to_owned());
        let text = typing.said();
        if text.contains('\n') {
            return;
        }
        let until = (self.now + CHOOSING).min(self.ended.unwrap_or(self.now) + arranging::LIMIT);
        if until <= self.now {
            return;
        }
        self.counts.asked += 1;
        let number = self.counts.asked;
        steps.push(Step::Choose { number, text: text.clone() });
        self.choosing = Some(Arranging::choosing(number, text, typing, until));
        self.next = Some(self.next.map_or(until, |next| next.min(until)));
    }

    /// 말이 끝났으면 이번에 말한 글 전체를 한 번 정리한다.
    fn arrange(&mut self, typing: &mut Typing, now: u64, steps: &mut Vec<Step>) {
        let Some(room) = self.ear.end else {
            // 다시 말하거나 손으로 고치려고 한다.
            let whole = self.asked.take_if(|asked| asked.ended.is_some());
            if let Some(asked) = whole {
                self.settled = Some(asked.text);
                steps.push(Step::Stop);
            }
            let quiet = self.ear.rests.is_some() && self.unheard.is_none();
            if let Some(arranging) = self.arranging.take() {
                if arranging.told.is_some()
                    && quiet
                    && now < arranging.until()
                    && arranging.stands(typing)
                    && typing.composed().is_empty()
                {
                    self.wait(arranging);
                } else {
                    // 이어 말하면 답을 버리고, 다음에 쉴 때 다시 묻는다. 답이 늦은 것이면 같은 글을 되풀이해 묻지 않는다.
                    if arranging.told.is_some() && now >= arranging.until() {
                        self.give_up(arranging);
                    }
                    steps.push(Step::Stop);
                }
            }
            return;
        };
        if let Some(arranging) = self.arranging.take() {
            if now >= arranging.until() || !arranging.stands(typing) {
                if arranging.told.is_some() && now >= arranging.until() {
                    self.give_up(arranging);
                }
                steps.push(Step::Stop);
            } else {
                self.wait(arranging);
            }
        }
        if self.ear.listening || self.unheard.is_some() {
            return;
        }
        if let Some((since, typed)) = &self.putting
            && *since == now
            && typing.typed() == typed
        {
            // 넣게 하고 아직 넣기 전이다.
            self.next = Some(now + 1);
            return;
        }
        self.putting = None;
        if self.has_paused(typing) {
            if typing.is_fresh() && typing.is_all_heard() {
                self.stop(steps);
                write(steps, typing, true, Typing::confirm);
                self.rest(typing, room, now, steps);
                if self.arranging.is_none() {
                    typing.close();
                }
            }
            return;
        }
        let Some(whole) = typing.take_whole() else { return };
        if self.put_held(typing, &whole, room, now, steps) {
            return;
        }
        let lined = self.lined.take().filter(|(said, _)| *said == whole.text).map(|(_, lined)| lined);
        let ruled = if whole.listed { None } else { refine::relayout(&whole.text) };
        if let Some(text) = ruled.or(lined).filter(|_| room.lines) {
            self.stop(steps);
            write(steps, typing, true, Typing::confirm);
            self.put(typing, &text, steps);
            return;
        }
        let language = whole.language.or_else(|| self.code.clone());
        let known = whole.single && self.answered.as_ref() == Some(&whole.text);
        if whole.listed || known || !arranging::asks(&whole.text, language.as_deref()) {
            return;
        }
        let Some(last) = typing.bundle().map(|bundle| bundle.last).filter(|_| whole.single) else {
            self.stop(steps);
            write(steps, typing, true, Typing::confirm);
            let number = self.ask(&whole.text, language, steps);
            self.wait(Arranging::new(number, whole.text, typing, now));
            return;
        };
        match &mut self.asked {
            // 말하는 동안 맡긴 것이 글 전체였다.
            Some(asked) if asked.text == whole.text => asked.ended = Some(now),
            asked => {
                *asked = None;
                let number = self.ask(&whole.text, language, steps);
                self.asked = Some(Asked { number, last, text: whole.text, until: now + LIMIT, ended: Some(now) });
            }
        }
    }

    /// 말하는 동안 받아 둔 답을 넣는다. 넣을 것이 없으면 `false`다.
    fn put_held(&mut self, typing: &mut Typing, whole: &Whole, room: Room, now: u64, steps: &mut Vec<Step>) -> bool {
        let mut held = std::mem::take(&mut self.held);
        if whole.listed {
            return false;
        }
        // 그 사이에 앞의 글이 달라졌으면 어디에 있던 글인지 모른다.
        let typed = typing.marked();
        held.retain(|held| typed.starts_with(&held.before));
        held.iter_mut().for_each(|held| held.at = held.before.len().saturating_sub(Typing::lead(typed)));
        let mut again = false;
        let text = if let Some(at) = held.iter().position(|held| held.at == 0 && held.doubt.was == whole.text) {
            let mut one = held.swap_remove(at);
            let doubt = &mut one.doubt;
            if room.lines
                && let Some(lines) = refine::relayout(&doubt.now)
            {
                doubt.now = lines;
            } else if !room.lines && doubt.now.contains('\n') {
                return false;
            }
            doubt.now.clone()
        } else {
            // 글의 일부에 줄을 나눈 답은 앞뒤의 말과 맞지 않는다.
            held.retain(|held| !held.doubt.now.contains('\n'));
            let text = merge(&whole.text, &mut held);
            if held.is_empty() {
                return false;
            }
            typing.whole_again();
            self.next = Some(now);
            again = true;
            text
        };
        self.stop(steps);
        write(steps, typing, true, Typing::confirm);
        self.putting = again.then(|| (now, typing.typed().to_owned()));
        self.put(typing, &text, steps);
        true
    }

    fn ask(&mut self, text: &str, language: Option<String>, steps: &mut Vec<Step>) -> u64 {
        self.counts.asked += 1;
        steps.push(Step::Ask { number: self.counts.asked, text: text.to_owned(), language });
        self.counts.asked
    }

    fn wait(&mut self, arranging: Arranging) {
        self.next = Some(arranging.until());
        self.arranging = Some(arranging);
    }

    fn put(&mut self, typing: &mut Typing, text: &str, steps: &mut Vec<Step>) {
        self.put_after(typing, [0, 0], text, steps);
    }

    /// 확정한 말한 글의 앞부분 `front`는 두고 나머지를 `text`로 바꾼다. [`Typing::shape`]의 것이다.
    fn put_after(&mut self, typing: &mut Typing, front: [usize; 2], text: &str, steps: &mut Vec<Step>) {
        let (swap, held) = typing.shape(front, text);
        if swap.from != swap.to {
            self.counts.arranged += 1;
            self.placing = Some((typing.typed().to_owned(), self.now + PLACING));
            steps.push(Step::Put { swap, held });
        }
    }

    /// 확정한 글의 정리를 기다리고 있는지 여부. 밑줄이 있는 동안에는 밑줄이 그 표시이므로 거짓이다.
    pub fn arranges(&self) -> bool {
        self.arranging.is_some()
    }

    /// 답이 왔다. 그만둔 물음의 답이면 아무 일도 하지 않고 세지도 않는다.
    ///
    /// 그 사이에 이어서 말했어도 맡긴 구간들이 그대로면 그 부분만 바꾼다.
    pub fn answered(&mut self, typing: &mut Typing, number: u64, answer: Answer, now: u64) -> Vec<Step> {
        self.now = now;
        if let Some(choosing) = self.choosing.take_if(|choosing| choosing.number == number) {
            let mut steps = Vec::new();
            if let Answer::Tidied(text) = &answer
                && self.ear.end.is_some()
                && typing.is_own()
                && choosing.stands(typing)
            {
                self.put(typing, text, &mut steps);
            }
            steps.extend(self.follow(typing, self.ear, now));
            return steps;
        }
        let arranging = self.arranging.take_if(|arranging| arranging.number == number);
        let asked = self.asked.take_if(|asked| asked.number == number);
        if arranging.is_none() && asked.is_none() {
            return Vec::new();
        }
        let (answer, unsure) = match answer {
            Answer::Unsure(Unsure { text, .. }) => (Answer::Tidied(text), true),
            answer => (answer, false),
        };
        *match answer {
            Answer::Tidied(_) | Answer::Unsure(_) => &mut self.counts.tidied,
            Answer::Same => &mut self.counts.same,
            Answer::Refused => &mut self.counts.refused,
            Answer::Missing => &mut self.counts.missing,
        } += 1;
        let whole = arranging.is_some() || asked.as_ref().is_some_and(|asked| asked.ended.is_some());
        let was = arranging.as_ref().map(|arranging| &arranging.text).or(asked.as_ref().map(|asked| &asked.text));
        let answer = match answer {
            // "그리고 저녁에는"의 "그리고"는 앞의 글과 잇는 말이라, 앞에 글이 있으면 군말이 아니다.
            Answer::Tidied(text)
                if typing.has_text_before(arranging.is_some())
                    || arranging.as_ref().is_some_and(|asked| asked.told.is_some()) && self.has_front() =>
            {
                let linked = was.and_then(|was| polish::relink(was, &text)).map(|(_, text)| text);
                Answer::Tidied(linked.unwrap_or(text))
            }
            answer => answer,
        };
        let answer = match answer {
            // 부호 없이 말한 편지는 언어 모델이 부호를 넣은 뒤에야 규칙이 알아본다.
            Answer::Tidied(text) if whole && self.ear.end.or(self.ear.rests).is_some_and(|room| room.lines) => {
                Answer::Tidied(refine::relayout(&text).unwrap_or(text))
            }
            answer => answer,
        };
        let mut steps = Vec::new();
        let arranging = match arranging {
            Some(arranging) if arranging.told.is_some() => {
                self.told(typing, arranging, &answer, unsure, &mut steps);
                None
            }
            arranging => arranging,
        };
        if let (Answer::Tidied(text), Some(asked), None) = (&answer, &asked, self.ear.end)
            && unsure
        {
            if self.asked_text(typing, asked).is_some() {
                // 이어 말한 글까지 다시 물은 답이 앞의 답을 대신한다.
                self.held.retain(|held| held.before != typing.marked());
                let doubt = Doubt { was: asked.text.clone(), now: text.clone() };
                self.held.push(Held { before: typing.marked().to_owned(), at: 0, doubt });
                self.settled = Some(asked.text.clone());
            }
            steps.extend(self.follow(typing, self.ear, now));
            return steps;
        }
        let end = self.ear.end;
        let fits = |text: &str| end.is_some_and(|room| room.lines || !text.contains('\n'));
        if let Some(arranging) = arranging
            && let Answer::Tidied(text) = &answer
            && arranging.stands(typing)
            && fits(text)
        {
            self.put(typing, text, &mut steps);
        }
        if let Some(asked) = asked
            && self.asked_text(typing, &asked).is_some()
        {
            if let Answer::Tidied(tidied) = &answer
                && tidied.contains('\n')
            {
                if asked.ended.is_some() && fits(tidied) {
                    write(&mut steps, typing, true, Typing::confirm);
                    self.put(typing, tidied, &mut steps);
                } else {
                    // 말하는 동안에는 줄을 나누지 않는다.
                    self.lined = Some((asked.text.clone(), tidied.clone()));
                    self.settled = Some(asked.text);
                }
                steps.extend(self.follow(typing, self.ear, now));
                return steps;
            }
            if let Answer::Tidied(tidied) = &answer {
                write(&mut steps, typing, false, |typing| typing.replace(asked.last, tidied));
            }
            if answer != Answer::Missing {
                // 다음에 물을 글이 짧아지고, 밑줄도 짧아진다.
                write(&mut steps, typing, true, |typing| typing.keep_last_sentence(asked.last));
            }
            self.settled = typing.bundle_until(asked.last).map(|bundle| bundle.text);
            if answer != Answer::Missing {
                self.answered.clone_from(&self.settled);
            }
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

    /// 말하는 동안 받아 둔 답을 넣지 않는다. 글자를 치거나 새로 말하기 시작할 때 부른다.
    pub fn forget(&mut self) {
        self.held.clear();
        self.pausing = Pausing::default();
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

/// 말한 글 전체 `text`에서 `held`의 글을 차례대로 답으로 바꾼 글. `held`에는 바꾼 것만 남긴다.
///
/// 같은 말을 또 했을 수 있으므로 그 답을 받은 자리에 있는 글만 바꾼다.
fn merge(text: &str, held: &mut Vec<Held>) -> String {
    let (mut merged, mut done) = (String::new(), 0);
    held.retain(|Held { at, doubt, .. }| {
        // 이어 말하면 앞 문장의 끝 마침표가 달라질 수 있다.
        let (was, now) = (bare(&doubt.was), bare(&doubt.now));
        let Some(start) = text.get(*at..).and_then(|rest| rest.find(was)).map(|found| at + found) else { return false };
        let after = &text[start + was.len()..];
        let moved = text[*at..start].contains(char::is_alphanumeric) || after.starts_with(char::is_alphanumeric);
        if moved || start < done {
            return false;
        }
        merged += &text[done..start];
        merged += now;
        // 답이 물음표로 끝나면 마침표를 겹쳐 적지 않는다.
        let rest = if now.ends_with(char::is_alphanumeric) { after } else { after.trim_start_matches(['.', '。']) };
        done = text.len() - rest.len();
        true
    });
    merged + &text[done..]
}

/// 끝 마침표를 뺀 글. 끝 마침표는 입력란에 넣지 않을 수 있다.
fn bare(text: &str) -> &str {
    text.trim().trim_end_matches(['.', '。'])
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
        keyboard::{Field, marks::Marks},
        state::{Segment, SegmentState, SegmentState::*},
    };

    const FIRST: &str = "내일 회의는 세 시, 아니 네 시에 해요.";
    const TIDIED: &str = "내일 회의는 네 시에 해요.";
    const ON: Ear = Ear { listening: true, speaking: false, partials: true, end: None, rests: None };
    const OFF: Ear = Ear { listening: false, speaking: false, partials: true, end: None, rests: None };

    /// 입력란과, 거기에 이어진 받아쓰기.
    struct Desk {
        typing: Typing,
        tidying: Tidying,
        /// 확정한 글과 밑줄 친 글.
        fixed: String,
        composed: String,
        asks: Vec<(u64, String)>,
        /// 낱말을 고르게 한 글.
        choices: Vec<(u64, String)>,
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
                choices: Vec::new(),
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
                    Step::Put { swap, held } => {
                        assert_eq!(self.composed, "");
                        let kept = self.fixed.strip_suffix(&swap.from).expect("the text is there");
                        self.fixed = format!("{kept}{}", swap.to);
                        self.typing.retell(&swap.to, held);
                    }
                    Step::Ask { number, text, .. } => self.asks.push((number, text)),
                    Step::Choose { number, text } => self.choices.push((number, text)),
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
            let answer = answer.map_or(Answer::Missing, |answer| Answer::check(asked, answer, true));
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
    fn an_answer_is_mended_before_it_is_written() {
        let asked = "장 볼 거 우유랑 식빵 그리고 양파 두 개 사 와.";
        let answer = "장 볼 거:\n- 우유\n- 식빵\n- 양파 두 개 사 와.";
        let mended = "장 볼 거:\n- 우유\n- 식빵\n- 양파 두 개\n사 와.";
        assert_eq!(Answer::check(asked, answer, true), Answer::Tidied(mended.to_owned()));
        // 줄을 나눌 수 없는 칸에는 넣지 않는다.
        assert_eq!(Answer::check(asked, answer, false), Answer::Refused);
        assert_eq!(Answer::check(asked, &answer.replace("우유", "두유"), true), Answer::Refused);
    }

    const TWICE: &str = "음 은행에 가 줘. 은행은 닫았겠다. 우체국에 가 줘.";
    const ONCE: &str = "우체국에 가 줘.";

    #[test]
    fn a_doubtful_answer_is_put_at_the_end_and_can_be_undone() {
        let mut desk = Desk::new(prose());
        desk.say(0, TWICE, 1000);
        desk.answer(1, Some(ONCE), 1900);
        // 듣는 동안에는 되돌릴 수 없으므로 말한 그대로 둔다.
        assert_eq!(desk.shown(), ("", TWICE));
        desk.follow(ON, 2400);
        assert_eq!(desk.shown(), (TWICE, ""));
        assert_eq!(desk.typing.untidy(), None);
        desk.follow(END, 6000);
        assert_eq!(desk.shown(), (ONCE, ""));
        assert_eq!(desk.typing.untidy().unwrap().to, TWICE);
    }

    #[test]
    fn a_doubted_word_is_chosen_after_the_text_is_tidied() {
        let said = "음 올해는 소티라서 운세가 좋아.";
        let mut desk = Desk::new(prose());
        desk.say(0, said, 1000);
        desk.tidying.doubt(true);
        desk.follow(END, 1400);
        // 정리하는 답을 기다리는 동안에는 고르지 않는다.
        assert_eq!(desk.choices, []);
        let number = desk.asks.last().unwrap().0;
        desk.reply(number, "올해는 소티라서 운세가 좋아.", 1900);
        desk.follow(END, 1901);
        assert_eq!(desk.shown(), ("올해는 소티라서 운세가 좋아.", ""));
        let [(number, text)] = desk.choices.as_slice() else { panic!("{:?}", desk.choices) };
        assert_eq!(text, "올해는 소티라서 운세가 좋아.");
        assert!(!desk.tidying.arranges());
        let number = *number;
        desk.tidying.doubt(false);
        desk.reply(number, "올해는 소띠라서 운세가 좋아.", 2300);
        desk.follow(END, 2301);
        assert_eq!(desk.shown(), ("올해는 소띠라서 운세가 좋아.", ""));
        // 한 번에 말한 그대로 되돌리고, 다시 고르지 않는다.
        desk.undo();
        desk.tidying.doubt(true);
        desk.follow(END, 2400);
        assert_eq!((desk.shown(), desk.choices.len()), ((said, ""), 1));
    }

    #[test]
    fn nothing_is_chosen_when_tidying_took_too_long() {
        let mut desk = Desk::new(prose());
        desk.say(0, "음 올해는 소티라서 운세가 좋아.", 1000);
        desk.tidying.doubt(true);
        desk.follow(END, 1400);
        // 답이 끝까지 오지 않는다.
        for now in [4000, 9399, 9400, 9401] {
            desk.follow(END, now);
        }
        assert!(!desk.tidying.arranges());
        assert_eq!(desk.choices, []);
    }

    #[test]
    fn a_word_is_not_chosen_when_it_is_late_or_the_text_was_touched() {
        let said = "나는 소티라서.";
        let chosen = "나는 소띠라서.";
        let ended = || {
            let mut desk = Desk::new(prose());
            desk.say(0, said, 1000);
            desk.tidying.doubt(true);
            desk.follow(END, 1400);
            desk.follow(END, 1401);
            assert_eq!(desk.choices.len(), 1, "{:?}", desk.asks);
            let number = desk.choices[0].0;
            (desk, number)
        };
        let (mut desk, number) = ended();
        desk.reply(number, chosen, 1700);
        assert_eq!(desk.shown(), (chosen, ""));
        // 답이 늦었다.
        let (mut desk, number) = ended();
        desk.follow(END, 1401 + CHOOSING);
        assert_eq!(desk.stops, 1);
        desk.reply(number, chosen, 1402 + CHOOSING);
        assert_eq!(desk.shown(), (said, ""));
        // 이어서 글자를 쳤다.
        let (mut desk, number) = ended();
        let edits = desk.typing.hand("네", true);
        desk.apply(edits);
        desk.reply(number, chosen, 1700);
        assert!(desk.shown().0.starts_with(said));
        desk.follow(END, 1800);
        assert_eq!(desk.choices.len(), 1);
        // 다시 말하기 시작했다.
        let (mut desk, number) = ended();
        desk.follow(ON, 1600);
        desk.reply(number, chosen, 1700);
        assert_eq!(desk.shown(), (said, ""));
    }

    #[test]
    fn a_word_brought_back_does_not_refuse_a_doubtful_answer() {
        for (said, answer, text, dropped) in [
            (
                "우리 버스 타자 아 막히겠다 우리 지하철 타자",
                "지하철 타자.",
                "우리 지하철 타자.",
                "우리 버스 타자 아 막히겠다",
            ),
            (
                "우리 부산 가자 아 너무 멀다 우리 강릉 가자",
                "강릉 가자.",
                "우리 강릉 가자.",
                "우리 부산 가자 아 너무 멀다",
            ),
        ] {
            let told = Unsure { text: text.to_owned(), dropped: dropped.to_owned() };
            assert_eq!(Answer::check(said, answer, true), Answer::Unsure(told));
            assert_eq!(Answer::judge(said, answer, true, false), Answer::Refused);
        }
    }

    /// 되살린 말과 답에 남은 말을 이어 말하지 않은 문장을 만들지 않는다.
    #[test]
    fn a_time_is_not_brought_back_into_another_sentence() {
        for (said, answer) in [
            ("지금 청소하자 아 손님 오시네 이따 청소하자", "지금 청소하자."),
            ("이따 청소하자 아 손님 오시네 지금 청소하자", "이따 청소하자."),
            ("우리 지금 보자 아 바쁘네 우리 이따 보자", "우리 지금 보자."),
            ("지금 갈게 아 비 오네 이따 내가 갈게", "갈게."),
            ("지금 갈게 아 비 오네 이따 갈게", "갈게."),
            ("우리 지금 가자 아 비 오네 우리 이따 가자", "우리 가자."),
            ("병원은 내일 가자 아 안 되겠다 모레 가자", "병원은 내일 모레 가자."),
            ("지금 보자 아 바쁘네 이따 우리 집에서 보자", "집에서 보자."),
        ] {
            let put = Answer::check(said, answer, true);
            let spoken = matches!(&put, Answer::Tidied(text) if polish::same_letters(text, said));
            // 뺀 때를 알리며 모델의 답을 그대로 넣는 것은 괜찮다.
            let told = matches!(&put, Answer::Unsure(told) if told.text == answer && told.dropped.contains("이따"));
            assert!(put == Answer::Refused || spoken || told, "{said} {put:?}");
        }
    }

    /// "잠깐"은 앞의 말을 거둔 것인지 보탠 것인지 알 수 없다.
    #[test]
    fn a_pause_does_not_drop_a_request_quietly() {
        for (said, answer, dropped) in [
            ("거실 불 꺼 줘. 아 잠깐 안방 불 꺼 줘.", "안방 불 꺼 줘.", "거실 불 꺼 줘"),
            ("엄마한테 꽃 보내 줘. 잠깐만 아빠한테 꽃 보내 줘.", "아빠한테 꽃 보내 줘.", "엄마한테 꽃 보내 줘"),
            ("2층 불 꺼 줘. 잠깐만 3층 불 꺼 줘.", "3층 불 꺼 줘.", "2층 불 꺼 줘"),
            ("형한테 전화해. 아 잠깐 누나한테 전화해.", "누나한테 전화해.", "형한테 전화해"),
        ] {
            let told = Unsure { text: answer.to_owned(), dropped: dropped.to_owned() };
            assert_eq!(Answer::check(said, answer, true), Answer::Unsure(told));
            assert_eq!(Answer::judge(said, answer, true, false), Answer::Refused);
            let both = said.replace("잠깐만", "잠깐만 그리고").replace("잠깐 ", "잠깐 그리고 ");
            assert_eq!(Answer::check(&both, answer, true), Answer::Refused, "{both}");
        }
        // 때와 개수만 다시 말했어도, 부호가 없어도 알린다.
        for (said, answer, dropped) in [
            ("5시에 와 줘. 아 잠깐 6시에 와 줘.", "6시에 와 줘.", "5시에 와 줘"),
            ("물 두 번 줘. 아 잠깐 세 번 줘.", "물 세 번 줘.", "두 번 줘"),
            ("7시에 깨워 줘 잠깐 7시 30분에 깨워 줘", "7시 30분에 깨워 줘.", "7시에 깨워 줘"),
            ("케이크는 딸기로 하고 잠깐만 초코로 해 줘.", "케이크는 초코로 해 줘.", "딸기로 하고"),
            (
                "회의는 수요일 2시에 하시죠 아 잠깐만요 수요일은 제가 외근이라 목요일 2시로 할게요",
                "회의는 목요일 2시에 하시죠.",
                "수요일 2시에 하시죠",
            ),
            ("소품으로 우산 사 줘 아니 근데 소품으로 모자 사 줘", "소품으로 모자 사 줘.", "소품으로 우산 사 줘"),
        ] {
            let told = Unsure { text: answer.to_owned(), dropped: dropped.to_owned() };
            assert_eq!(Answer::check(said, answer, true), Answer::Unsure(told), "{said}");
        }
        // 둘 다 하라는 말이 뒤에 있다. 첫째와 둘째는 실제 모델의 답이다.
        for (said, answer) in [
            (
                "1조 발표 영상 찍어 줘 잠깐만 3조 발표 영상 찍어 줘야겠다 둘 다 피드백 준대.",
                "3조 발표 영상 찍어 줘야겠다. 둘 다 피드백 준대.",
            ),
            (
                "소품으로 우산 사 줘 아니 근데 소품으로 모자 사야 되잖아 그것까지 부탁할게",
                "소품으로 모자 사야 되잖아. 그것까지 부탁할게.",
            ),
            ("엄마한테 꽃 보내 줘. 아니다 그리고 아빠한테 꽃 보내 줘.", "아빠한테 꽃 보내 줘."),
        ] {
            assert_eq!(Answer::check(said, answer, true), Answer::Refused, "{said}");
        }
        // 뒤의 것을 버린 답이다. 빠진 말이 신호의 뒤에만 있다.
        let said = "케이크는 딸기로 하고 잠깐만 초코로 해 줘";
        assert_eq!(Answer::check(said, "케이크는 딸기로 해 줘.", true), Answer::Refused);
        // 분명히 거두었거나, 이름만 바꾸었거나, "잠깐"이 신호가 아니다.
        for (said, answer) in [
            ("우유 사 와. 아니 두유 사 와.", "두유 사 와."),
            ("2번 출구 잠깐 4번 출구로 나와", "4번 출구로 나와."),
            ("혹시 시간 되 시간 괜찮으시면 잠깐 통화할 수 있을까요", "혹시 시간 괜찮으시면 잠깐 통화할 수 있을까요?"),
        ] {
            assert_eq!(Answer::check(said, answer, true), Answer::Tidied(answer.to_owned()), "{said}");
        }
    }

    /// 답에서 빠진 "우리"를 되살리면 "우리 집에서"가 조용히 빠진 글이 된다. 지은 답이다.
    #[test]
    fn what_is_put_back_is_checked_again() {
        let said = "우리 집에서 우리 집 강아지가 제일 커.";
        let put = Answer::check(said, "집 강아지가 제일 커.", true);
        assert!(put == Answer::Refused || put == Answer::Tidied(said.to_owned()), "{put:?}");
    }

    /// 앞을 빼면 우유를 사지 말라는 말이 된다.
    #[test]
    fn a_thing_called_back_is_never_dropped_without_telling() {
        for (said, answer) in [
            ("우유 사 와. 우유 말고 두유도 사 와.", "우유 말고 두유도 사 와."),
            ("고기 구워 줘. 고기 말고 채소도 구워 줘.", "고기 말고 채소도 구워 줘."),
            ("민수도 와. 민수 말고 지수도 와.", "지수도 와."),
            ("우유 사 와. 우유 말고 또 두유 사 와.", "우유 말고 두유 사 와."),
            ("우유 사 와. 우유 말고 두유 하나 더 사 와.", "우유 말고 두유 하나 더 사 와."),
            ("셔츠 다려 줘. 셔츠 말고 바지까지 다려 줘.", "셔츠 말고 바지까지 다려 줘."),
            ("청소 좀 해 줘. 청소 말고 빨래까지 부탁해.", "청소 말고 빨래까지 부탁해."),
            ("형 불러. 형 말고 누나까지 불러.", "누나까지 불러."),
            ("피자 시켜 피자 말고 콜라도 시켜", "피자 말고 콜라도 시켜."),
            ("새우 구워 줘 새우 말고 소라도 구워 줘", "소 구워 줘."),
            ("가지 사 와 가지 말고 오이도 사 와", "가지 말고 오이도 사 와."),
            ("도라지 말려 줘 도라지 말고 고사리도 말려 줘", "도라지 말고 고사리도 말려 줘."),
            ("반지 찾아 줘 반지 말고 목걸이도 찾아 줘", "반지 말고 목걸이도 찾아 줘."),
            ("민수한테 전화해 민수 말고 또 지수한테 전화해.", "민수 말고 또 지수한테 전화해."),
            ("김밥 싸 줘. 김밥 말고 추가로 유부초밥 싸 줘.", "김밥 말고 추가로 유부초밥 싸 줘."),
            ("약 사 와. 약이랑 별개로 파스 사 와.", "약이랑 별개로 파스 사 와."),
            ("월요일에 와 줘. 월요일 말고 하루 더 목요일에 와 줘.", "목요일에 와 줘."),
            ("Call mom. Not just mom, call dad too.", "Call mom. Call dad too."),
            // 지은 답이다.
            ("우유 사 와. 우유 말고도 두유 사 와.", "두유 사 와."),
            ("셔츠 다려 줘. 셔츠 말고 저 회색 긴 바지도 다려 줘.", "셔츠 말고 저 회색 긴 바지도 다려 줘."),
            ("셔츠 다려 줘. 그거 말고 바지도 다려 줘.", "그거 말고 바지도 다려 줘."),
            ("우유 사 와. 우유 외에 두유도 사 와.", "우유 외에 두유도 사 와."),
            ("경비실에 말해 줘. 경비실 말고 관리실에도 말해 줘.", "경비실 말고 관리실에도 말해 줘."),
            ("우유 사 와. 우유 빼고 두유도 사 와.", "우유 빼고 두유도 사 와."),
        ] {
            assert_eq!(Answer::check(said, answer, true), Answer::Refused, "{said}");
        }
        for (said, answer, dropped) in [
            ("월요일에 갈게요. 월요일 말고 화요일이요.", "화요일에 갈게요.", "월요일에 갈게요. 월요일 말고"),
            ("우유 사 와. 우유 말고 두유 사 와.", "우유 말고 두유 사 와.", "우유 사 와"),
            ("3시에 보자. 3시 말고 4시에 보자.", "4시에 보자.", "3시에 보자. 3시 말고"),
            ("빨간 거 하나, 빨간 거 말고 파란 거 하나.", "파란 거 하나.", "빨간 거 하나"),
            ("강릉 가자. 강릉 말고 제주도 가자.", "제주도 가자.", "강릉 가자. 강릉 말고"),
            ("커피 줘. 커피 말고 물이라도 줘.", "물이라도 줘.", "커피 줘. 커피 말고"),
            ("가위 가져와 가위 말고 칼 가져와 그리고 테이프도", "칼 가져와. 그리고 테이프도.", "가위 가져와 가위 말고"),
        ] {
            let told = Unsure { text: answer.to_owned(), dropped: dropped.to_owned() };
            assert_eq!(Answer::check(said, answer, true), Answer::Unsure(told), "{said}");
            assert_eq!(Answer::judge(said, answer, true, false), Answer::Refused, "{said}");
        }
        // 거두는 말이 따로 있거나 둘 다 남았다.
        for (said, answer) in [
            ("우유 사 와. 아니 우유 말고 두유 사 와.", "두유 사 와."),
            ("뛰지 마 뛰지 말고 천천히 걸어", "뛰지 말고 천천히 걸어."),
            ("의자 닦아 줘. 의자 말고 책상도 닦아 줘.", "의자 닦아 줘. 의자 말고 책상도 닦아 줘!"),
            ("국은 국 따로 담아 줘.", "국은 따로 담아 줘."),
            ("사과는 사과 따로 담아 줘.", "사과는 따로 담아 줘."),
        ] {
            assert_eq!(Answer::check(said, answer, true), Answer::Tidied(answer.to_owned()), "{said}");
        }
    }

    /// 첫째는 실제 모델의 답이다.
    #[test]
    fn a_verb_cut_to_its_stem_is_refused() {
        for (said, answer) in [
            (
                "비 오기 전에 널어 둔 깨 걷고 비 오면 하우스 옆창 내려.",
                "비 오기 전에 널 둔 깨 걷고 비 오면 하우스 옆창 내려.",
            ),
            ("미리 썰어 놓은 파 좀 가져와.", "미리 썰 놓은 파 좀 가져와."),
            ("명단 만들어 놔.", "명단 만들 놔."),
        ] {
            assert_eq!(Answer::check(said, answer, true), Answer::Refused, "{said}");
        }
        for (said, answer) in [
            ("스티커는 떼어 놓고 버려 줘.", "스티커는 떼 놓고 버려 줘."),
            ("이불은 개어 놓고 나가.", "이불은 개 놓고 나가."),
        ] {
            assert_eq!(Answer::check(said, answer, true), Answer::Tidied(answer.to_owned()), "{said}");
        }
    }

    /// 첫째와 둘째는 실제 모델의 답이다.
    #[test]
    fn a_link_that_adds_is_not_left_in_half() {
        for (said, answer, put) in [
            (
                "결혼식 축의금 봉투에 넣어 두기. 아니 그리고 식권도 2장 꼭 받자.",
                "결혼식 축의금 봉투에 넣어 두기. 식권도 2장 꼭 받자.",
                "결혼식 축의금 봉투에 넣어 두기. 식권도 2장 꼭 받자.",
            ),
            (
                "화분 3개는 가게 앞으로 빼 놔. 아니 그리고 물은 낮에 주지 말고 해 지고 나서 줘.",
                "화분 3개는 가게 앞으로 빼 놔. 물은 해 지고 나서 줘.",
                "화분 3개는 가게 앞으로 빼 놔. 물은 낮에 주지 말고 해 지고 나서 줘.",
            ),
            ("갈 거야? 아니 그리고 나 바빠.", "갈 거야? 나 바빠.", "갈 거야? 아니 나 바빠."),
            (
                "너 갈 거야 아니 그리고 민수도 안 간대",
                "너 갈 거야? 아니 민수도 안 간대.",
                "너 갈 거야. 아니 민수도 안 간대.",
            ),
        ] {
            assert_eq!(Answer::check(said, answer, true), Answer::Tidied(put.to_owned()));
        }
        let (said, answer) = ("축의금 봉투에 넣어 둬. 아니 그리고 식권도 2장 꼭 받자.", "식권도 2장 꼭 받자.");
        assert_eq!(Answer::check(said, answer, true), Answer::Refused);
    }

    /// 꺼냈다가 그만둔 말은 말한 그대로 남는다. "약을"만 되살린 "할머니가 약을 병원에 가셨어."는 말하지 않은 문장이다.
    #[test]
    fn what_was_given_up_stays_as_it_was_said() {
        for (said, answer) in [
            ("할머니가 약을 할머니가 병원에 가셨어.", "할머니가 병원에 가셨어."),
            ("고양이가 사료를 고양이가 다 엎었어.", "고양이가 다 엎었어."),
            ("동생이 숙제를 동생이 직접 했대.", "동생이 직접 했대."),
            ("민수가 문을 민수가 먼저 열었어.", "민수가 먼저 열었어."),
            ("혹시 들었어? 수진이가 회사를 수진이가 쌍둥이래.", "혹시 들었어? 수진이가 쌍둥이래."),
            (
                "버스가 정류장을 버스가 너무 추워. 에어컨 좀 줄여 달라고 할까?",
                "버스가 너무 추워. 에어컨 좀 줄여 달라고 할까?",
            ),
            ("내가 지금 신호가... 그냥 너네 먼저 들어가 있어.", "그냥 너네 먼저 들어가 있어."),
            ("보일러가 자꾸 관리실에 전화 좀 해줄래?", "관리실에 전화 좀 해줄래?"),
        ] {
            let put = Answer::check(said, answer, true);
            let stays = matches!(&put, Answer::Tidied(text) if text == said);
            assert!(stays || matches!(put, Answer::Refused | Answer::Same), "{said}: {put:?}");
        }
        // 그만둔 말만 되살리고 나머지 고침은 넣는다.
        let said = "보일러가 자꾸 음 관리실에 전화 좀 해줄래?";
        let put = "보일러가 자꾸 관리실에 전화 좀 해줄래?".to_owned();
        assert_eq!(Answer::check(said, "관리실에 전화 좀 해줄래?", true), Answer::Tidied(put));
    }

    /// 결정 기록 0019의 표. 모델이 뒤의 말만 남긴 답이다.
    #[test]
    fn only_what_has_a_pair_is_left_out() {
        for (said, answer, put) in [
            ("보일러가 자꾸 관리실에 전화 좀 해줄래?", "관리실에 전화 좀 해줄래?", None),
            (
                "보일러가 자꾸 음 관리실에 전화 좀 해줄래?",
                "관리실에 전화 좀 해줄래?",
                Some("보일러가 자꾸 관리실에 전화 좀 해줄래?"),
            ),
            ("내가 지금 신호가... 그냥 너네 먼저 들어가 있어.", "그냥 너네 먼저 들어가 있어.", None),
            ("수진이가 회사를 수진이가 쌍둥이래.", "수진이가 쌍둥이래.", None),
            ("엄마가 어제 병원에 오늘 저녁은 시켜 먹자.", "오늘 저녁은 시켜 먹자.", None),
            (
                "세탁기가 자꾸 세탁기에서 물이 새는데 언제 오실 수 있나요?",
                "세탁기에서 물이 새는데 언제 오실 수 있나요?",
                Some("세탁기에서 물이 새는데 언제 오실 수 있나요?"),
            ),
            (
                "그 보고서 그 보고서 내일까지 보내 줘.",
                "그 보고서 내일까지 보내 줘.",
                Some("그 보고서 내일까지 보내 줘."),
            ),
            ("회의는 세 시 아니 네 시에 하자.", "회의는 네 시에 하자.", Some("회의는 네 시에 하자.")),
            ("2층 회의실로 오세요. 5층 회의실로 오세요.", "5층 회의실로 오세요.", Some("5층 회의실로 오세요.")),
            ("은행에 가. 은행은 닫았겠다. 우체국에 가 줘.", "우체국에 가 줘.", Some("우체국에 가 줘.")),
            ("내일 병원에 모레 치과에 가야 돼.", "모레 치과에 가야 돼.", None),
            ("일요일은 우리 토요일에 보자.", "우리 토요일에 보자.", None),
            ("버퍼 500ml 만들어 줘. 아니다 1L 만들어 줘.", "1L 만들어 줘.", Some("버퍼 1L 만들어 줘.")),
        ] {
            let found = match Answer::check(said, answer, true) {
                Answer::Tidied(text) | Answer::Unsure(Unsure { text, .. }) => text,
                _ => said.to_owned(),
            };
            assert_eq!(found, put.unwrap_or(said), "{said}");
            // 언어 모델에 맡기기 전의 규칙도 짝이 없는 말을 빼지 않는다.
            let ruled = refine::refine(said, &[], Some("ko"), refine::Rules::ALL).text;
            let given_up = put.is_none_or(|put| put.starts_with("보일러가"));
            assert!(!given_up || ruled.split_whitespace().next() == said.split_whitespace().next(), "{ruled}");
        }
    }

    /// 거둔 때는 뺐다고 알리므로 답을 버리지 않는다.
    #[test]
    fn a_time_taken_back_is_told() {
        for (said, answer, dropped) in [
            (
                "우리 이따 만나자 아 나 오늘 야근이네 내일 만나자",
                "우리 내일 만나자.",
                "이따 만나자 아 나 오늘 야근이네",
            ),
            ("요즘 아니 작년부터 허리가 안 좋아요", "작년부터 허리가 안 좋아요.", "요즘"),
        ] {
            let told = Unsure { text: answer.to_owned(), dropped: dropped.to_owned() };
            assert_eq!(Answer::check(said, answer, true), Answer::Unsure(told));
        }
    }

    #[test]
    fn a_link_to_the_text_before_stays() {
        let (said, answer) = ("그리고 저녁에는 다 같이 밥 먹으러 가자.", "저녁에는 다 같이 밥 먹으러 가자.");
        // 밑줄이 있을 때 온 답과, 확정한 뒤에 온 답
        for late in [false, true] {
            let end = |before: &str| {
                let mut desk = Desk::after(before, prose());
                desk.say(0, said, 1000);
                desk.follow(END, 1400);
                if late {
                    desk.follow(END, 5000);
                }
                assert_eq!((desk.composed.is_empty(), desk.tidying.arranges()), (late, late));
                desk.answer(1, Some(answer), 5100);
                desk.follow(END, 10_000);
                desk.fixed
            };
            assert_eq!(end("점심은 각자 먹자. "), format!("점심은 각자 먹자. {said}"), "{late}");
            assert_eq!(end("점심은 각자 먹자.\n"), format!("점심은 각자 먹자.\n{said}"), "{late}");
            assert_eq!(end(""), answer, "{late}");
        }
    }

    #[test]
    fn a_link_after_a_sound_is_written_once() {
        for (said, answer) in [
            ("자 그럼 회의 시작하겠습니다 다들 앉아 주세요", "자 그럼 회의 시작하겠습니다. 다들 앉아 주세요."),
            ("아 근데 내일은 안 될 것 같아 모레 보자", "아, 근데 내일은 안 될 것 같아. 모레 보자."),
            ("어 그럼 저는 4시쯤 갈게요 먼저 드세요", "어, 그럼 저는 4시쯤 갈게요. 먼저 드세요."),
            ("음 그래서 저는 안 가기로 했어요 미안해요", "음, 그래서 저는 안 가기로 했어요. 미안해요."),
            ("네 그럼 내일 뵙겠습니다 조심히 들어가세요", "네, 그럼 내일 뵙겠습니다. 조심히 들어가세요."),
        ] {
            let mut desk = Desk::after("점심은 각자 먹자. ", prose());
            desk.say(0, said, 1000);
            desk.follow(END, 1400);
            let number = desk.asks.last().unwrap().0;
            desk.answer(number, Some(answer), 1900);
            desk.follow(END, 10_000);
            assert_eq!(desk.fixed, format!("점심은 각자 먹자. {answer}"));
        }
    }

    #[test]
    fn links_are_known_by_their_place() {
        let put = |said, answer| polish::relink(said, answer).map(|(_, text)| text);
        assert_eq!(put("아 근데 내일은 안 돼.", "내일은 안 돼.").as_deref(), Some("근데 내일은 안 돼."));
        assert_eq!(put("내일은 근데 안 돼.", "내일은 안 돼."), None);
        assert_eq!(put("그리고 우유랑 빵", "- 우유\n- 빵"), None);
        let list = put("그리고 장 볼 거 우유랑 빵", "장 볼 거:\n- 우유\n- 빵");
        assert_eq!(list.as_deref(), Some("그리고 장 볼 거:\n- 우유\n- 빵"));
        assert_eq!(put("아 그럼 네 시작할게요.", "네, 그럼 시작할게요."), None);
        // 답의 맨 앞에 "자"나 "아"가 남아도 두 번 넣지 않는다.
        for text in [
            "그래서 내일은 안 돼.",
            "자, 그럼 회의 시작하겠습니다.",
            "아, 근데 내일은 안 돼.",
            "아, 그리고 우유도 사 와.",
            "그 근데 내일은 안 돼.",
            "어 그럼 내일 봬요.",
            "음, 그래서 못 갔어.",
            "네, 그럼 내일 뵙겠습니다.",
            // 붙여 적은 답
            "자,그럼 회의 시작하겠습니다.",
            "그…그래서 못 갔어.",
        ] {
            assert_eq!(put(text, text), None, "{text}");
        }
        assert_eq!(put("자 그럼 회의 시작하죠.", "자, 회의 시작하죠.").as_deref(), Some("자, 그럼 회의 시작하죠."));
    }

    #[test]
    fn a_doubtful_answer_can_be_refused() {
        assert!(matches!(Answer::check(TWICE, ONCE, true), Answer::Unsure(_)));
        assert_eq!(Answer::judge(TWICE, ONCE, true, false), Answer::Refused);
        // 확실한 답은 그대로 넣는다.
        let sure = ("음 은행에 가 줘.", "은행에 가 줘.");
        for doubtful in [true, false] {
            assert_eq!(Answer::judge(sure.0, sure.1, true, doubtful), Answer::Tidied(sure.1.to_owned()));
            // 빠진 말을 되살린 답은 말한 글로 되돌린 것이 아니므로 알리지 않는다.
            let (said, answer) = ("여보 올 때 기저귀 3단계 아니 4단계로 사 와", "올 때 기저귀 4단계로 사 와.");
            assert_eq!(Answer::judge(said, answer, true, doubtful), Answer::Tidied(format!("여보 {answer}")));
        }
        // 버린 답은 말한 글을 바꾸지 않는다.
        let mut desk = Desk::new(prose());
        desk.say(0, TWICE, 1000);
        let steps = desk.tidying.answered(&mut desk.typing, 1, Answer::judge(TWICE, ONCE, true, false), 1900);
        desk.take(steps);
        desk.follow(ON, 2400);
        assert_eq!(desk.shown(), (TWICE, ""));
    }

    #[test]
    fn two_things_to_do_stay_a_sentence() {
        let said = "내일 단체 손님 와. 숟가락은 창고에서 꺼내 놓고 물컵도 한 번 더 헹궈 놔 줘.";
        let answer = "내일 단체 손님 와.\n- 숟가락은 창고에서 꺼내 놓기\n- 물컵도 한 번 더 헹구기";
        assert_eq!(Answer::check(said, answer, true), Answer::Same);
        let said = "음 침대 시트 걷어 줘 그리고 열쇠는 식탁에 놔 줘";
        let answer = "- 침대 시트 걷기\n- 열쇠는 식탁에 놓기";
        let put = "침대 시트 걷어 줘 그리고 열쇠는 식탁에 놔 줘";
        assert_eq!(Answer::check(said, answer, true), Answer::Tidied(put.to_owned()));
    }

    #[test]
    fn a_word_said_whole_may_be_put_in_apart() {
        for (said, answer) in [
            ("우유 사고 계란도 사와.", "우유 사고 계란도 사 와."),
            ("어디 보자. 감자 두 개랑 양파 하나만 사와.", "감자 두 개랑 양파 하나만 사 와."),
            ("음 책 좀 가져와", "책 좀 가져 와."),
        ] {
            assert_eq!(Answer::check(said, answer, true), Answer::Tidied(answer.to_owned()), "{said}");
        }
        let said = "우유는 두 개 사와. 냉장고 보니까 하나 남았네. 하나만 사와.";
        let Answer::Unsure(told) = Answer::check(said, "우유는 하나만 사 와.", true) else { panic!("{said}") };
        assert_eq!(told.text, "우유는 하나만 사 와.");
        assert_eq!(told.dropped, "두 개 사와. 냉장고 보니까 하나 남았네");
        // 띄어 쓴 것 말고 다른 것도 달라졌다.
        assert_eq!(Answer::check("우유 두 개 사와.", "우유 세 개 사 와.", true), Answer::Refused);
        // 다른 띄어쓰기는 뜻을 바꾸므로 말한 대로 둔다.
        for (said, answer) in [
            ("일이만 원 차이면 그냥 좋은 거사.", "일이 만 원 차이면 그냥 좋은 거 사."),
            ("일이만 원이면 우유 사와.", "일이 만 원이면 우유 사 와."),
            ("삼사일 걸려요.", "삼 사일 걸려요."),
            ("두세시에 와.", "두 세시에 와."),
            ("이삼백 명 왔어요.", "이 삼백 명 왔어요."),
            ("오륙천 원이에요.", "오 륙천 원이에요."),
            ("파일을 잘못 보냈어.", "파일을 잘 못 보냈어."),
            ("이만 갈게.", "이 만 갈게."),
            ("너도 나와.", "너도 나 와."),
        ] {
            let put = match Answer::check(said, answer, true) {
                Answer::Same => said.to_owned(),
                Answer::Tidied(text) => text,
                found => panic!("{said}: {found:?}"),
            };
            assert_eq!(put.replace("사 와", "사와"), said);
        }
        assert_eq!(Answer::check("밥은 안치기만 했어.", "밥은 안 치기만 했어.", true), Answer::Same);
        assert_eq!(Answer::check("우유 사와.", "우유 사지 마. 와.", true), Answer::Refused);
    }

    #[test]
    fn a_number_goes_in_as_it_was_said() {
        for (said, answer, text) in [
            ("그 두세 시간쯤 걸려요", "2~3시간쯤 걸려요.", "두세 시간쯤 걸려요."),
            ("화요일에 2~3시간 비어 있어요", "화요일에 두세 시간 비어 있어요.", "화요일에 2~3시간 비어 있어요."),
            ("표 3장 예매해 줘", "표 세 장 예매해 줘.", "표 3장 예매해 줘."),
        ] {
            assert_eq!(Answer::check(said, answer, true), Answer::Tidied(text.to_owned()));
        }
        assert_eq!(Answer::check("표 3장 예매해 줘", "표 네 장 예매해 줘.", true), Answer::Refused);
        // 알림에는 말한 그대로 적는다.
        let said = "회의는 3시~5시로 잡아 줘 아 그때 손님 오시네 4시~6시로 잡아 줘";
        let Answer::Unsure(told) = Answer::check(said, "회의는 4시~6시로 잡아 줘.", true) else {
            panic!("{said}")
        };
        assert_eq!(told.dropped, "3시~5시로 잡아 줘 아 그때 손님 오시네");
    }

    #[test]
    fn a_doubtful_answer_to_the_longer_text_takes_the_place() {
        let mut desk = Desk::new(prose());
        desk.say(0, TWICE, 1000);
        desk.answer(1, Some(ONCE), 1900);
        desk.say(1, "음 소포도 부쳐 줘.", 2600);
        let (number, asked) = desk.asks.last().cloned().unwrap();
        assert_eq!((number, asked), (2, format!("{TWICE} 음 소포도 부쳐 줘.")));
        desk.answer(2, Some("우체국에 가 줘. 소포도 부쳐 줘."), 3000);
        desk.follow(ON, 5000);
        assert_eq!(desk.shown().1, "");
        desk.follow(END, 5400);
        assert_eq!(desk.fixed, "우체국에 가 줘. 소포도 부쳐 줘.");
    }

    #[test]
    fn a_doubtful_part_is_put_at_the_end_and_the_whole_is_asked() {
        let mut desk = Desk::new(prose());
        desk.say(0, TWICE, 1000);
        desk.answer(1, Some(ONCE), 1900);
        desk.follow(ON, 2400);
        desk.say(1, "너는 언제 집에 와.", 9000);
        desk.follow(END, 9400);
        let put = format!("{ONCE} 너는 언제 집에 와.");
        assert_eq!(desk.shown(), (put.as_str(), ""));
        // 바뀐 글 전체를 한 번 묻고, 되돌리면 말한 그대로다.
        assert_eq!(desk.tidying.next(), Some(9400));
        desk.follow(END, 9400);
        let (number, asked) = desk.asks.last().cloned().unwrap();
        assert_eq!(asked, put);
        desk.answer(number, Some("우체국에 가 줘. 너는 언제 집에 와?"), 9900);
        assert_eq!(desk.fixed, "우체국에 가 줘. 너는 언제 집에 와?");
        assert_eq!(desk.typing.untidy().unwrap().to, format!("{TWICE} 너는 언제 집에 와."));
        let asks = desk.asks.len();
        desk.follow(END, 20_000);
        assert_eq!(desk.asks.len(), asks);
    }

    #[test]
    fn a_doubtful_answer_is_not_put_after_a_touch() {
        for hand in [false, true] {
            let mut desk = Desk::new(prose());
            desk.say(0, TWICE, 1000);
            desk.answer(1, Some(ONCE), 1900);
            desk.tidying.forget();
            if hand {
                let edits = desk.typing.hand("가", true);
                desk.edit(edits);
            }
            desk.follow(END, 2600);
            assert!(format!("{}{}", desk.fixed, desk.composed).starts_with(TWICE), "{hand} {:?}", desk.shown());
        }
    }

    #[test]
    fn answers_are_merged_into_the_whole_text() {
        let merged = |text: &str, held: &[(usize, &str, &str)]| {
            let held = held.iter().map(|&(at, was, now)| {
                let doubt = Doubt { was: was.to_owned(), now: now.to_owned() };
                Held { before: String::new(), at, doubt }
            });
            let mut held: Vec<Held> = held.collect();
            (merge(text, &mut held), held.len())
        };
        let (was, now) = ("은행에 가. 아니 약국에 가.", "약국에 가.");
        let twice = format!("{was} {was}");
        for (text, held, wanted, count) in [
            ("응. 은행에 가. 아니 약국에 가. 끝.", vec![("응".len(), was, now)], "응. 약국에 가. 끝.", 1),
            ("은행에 가. 아니 약국에 가, 끝.", vec![(0, was, now)], "약국에 가, 끝.", 1),
            // 그 자리에 그 글이 없다.
            ("수은행에 가. 아니 약국에 가.", vec![(0, was, now)], "수은행에 가. 아니 약국에 가.", 0),
            ("응. 은행에 가. 아니 약국에 가.", vec![(0, was, now)], "응. 은행에 가. 아니 약국에 가.", 0),
            (&twice, vec![(was.len(), was, now)], "은행에 가. 아니 약국에 가. 약국에 가.", 1),
            (&twice, vec![(0, was, now), (was.len(), was, now)], "약국에 가. 약국에 가.", 2),
            ("갔어. 왔어.", vec![(0, "갔어.", "갔어?"), ("갔어.".len(), "왔어.", "왔어?")], "갔어? 왔어?", 2),
        ] {
            assert_eq!(merged(text, &held), (wanted.to_owned(), count), "{text}");
        }
    }

    /// 앞의 답은 버렸고, 같은 말을 또 해서 온 답은 받았다.
    #[test]
    fn a_doubtful_answer_changes_only_what_it_was_asked_about() {
        const AGAIN: &str = "은행에 가 줘. 은행은 닫았겠다. 우체국에 가 줘.";
        let mut desk = Desk::new(prose());
        desk.say(0, TWICE, 1000);
        let steps = desk.tidying.answered(&mut desk.typing, 1, Answer::Refused, 1900);
        desk.take(steps);
        desk.follow(ON, 4000);
        assert_eq!(desk.shown(), (TWICE, ""));
        desk.say(1, &format!("음 {AGAIN}"), 9000);
        let number = desk.asks.last().unwrap().0;
        assert_eq!(number, 2);
        desk.answer(number, Some(ONCE), 9400);
        desk.follow(END, 9500);
        assert_eq!(desk.fixed, format!("{TWICE} {ONCE}"));
    }

    #[test]
    fn a_doubtful_answer_follows_the_text_before_it() {
        let mut desk = Desk::after("점심은 각자 먹자. ", prose());
        desk.say(0, &format!("그리고 {}", TWICE.trim_start_matches("음 ")), 1000);
        desk.follow(END, 1400);
        desk.answer(1, Some(ONCE), 1900);
        assert_eq!(format!("{}{}", desk.fixed, desk.composed), format!("점심은 각자 먹자. 그리고 {ONCE}"));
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
        assert_eq!(desk.typing.reopen(prose(), Reading::Text("다른 글"), 1), [Edit::Settle]);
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

    const END: Ear = Ear { end: Some(Room { lines: true, waits: false }), ..OFF };
    const LIST: &str = "내일 할 일은 보고서 쓰고 민수한테 전화하고 장 보는 거야.";
    const LISTED: &str = "내일 할 일:\n- 보고서 쓰기\n- 민수한테 전화하기\n- 장 보기";

    impl Desk {
        fn finish(&mut self, now: u64) {
            self.follow(END, now);
        }

        fn reply(&mut self, number: u64, answer: &str, now: u64) {
            let answer = Answer::Tidied(answer.to_owned());
            let steps = self.tidying.answered(&mut self.typing, number, answer, now);
            self.take(steps);
        }

        fn undo(&mut self) {
            let swap = self.typing.untidy().expect("it can be reverted");
            self.fixed = format!("{}{}", self.fixed.strip_suffix(&swap.from).unwrap(), swap.to);
            self.typing.revert();
        }
    }

    #[test]
    fn a_whole_text_is_arranged_once_when_the_speech_ends() {
        let mut desk = Desk::after("네.", Field { drops_stop: true, ..prose() });
        desk.say(0, LIST, 1000);
        // 말하는 동안 맡긴 것이 있으면 그 답을 기다리고, 없으면 끝났을 때 한 번 맡긴다.
        desk.finish(1300);
        assert_eq!(desk.asks, [(1, LIST.to_owned())]);
        assert_eq!((desk.shown().0, desk.tidying.next(), desk.tidying.arranges()), ("네.", Some(3500), false));
        desk.reply(1, LISTED, 2500);
        // 앞의 글과 줄을 나눈다. 목록의 끝에는 이어 말할 때 넣을 마침표가 없다.
        assert_eq!(desk.shown(), (&*format!("네.\n{LISTED}"), ""));
        assert_eq!((desk.typing.unsaid(), desk.tidying.next()), (None, None));
        desk.finish(2600);
        assert_eq!((desk.asks.len(), desk.stops), (1, 0));
        // 되돌리면 말한 글과 빼 둔 마침표가 돌아오고, 다시 정리하지 않는다.
        desk.undo();
        assert_eq!(desk.fixed, format!("네. {}", LIST.trim_end_matches('.')));
        assert_eq!(desk.typing.unsaid(), Some('.'));
        desk.finish(2700);
        assert_eq!((desk.asks.len(), desk.tidying.counts().arranged), (1, 1));
    }

    #[test]
    fn a_late_answer_changes_the_settled_text() {
        let mut desk = Desk::new(prose());
        desk.say(0, LIST, 1000);
        desk.finish(1300);
        // 2.5초가 지나면 확정하고, 물음은 이어 간다.
        desk.finish(3500);
        assert_eq!((desk.shown(), desk.stops), ((LIST, ""), 0));
        assert_eq!((desk.tidying.next(), desk.tidying.arranges()), (Some(9300), true));
        desk.reply(1, LISTED, 6000);
        assert_eq!((desk.shown(), desk.tidying.arranges()), ((LISTED, ""), false));
        // 8초가 지나면 그만둔다.
        let mut desk = Desk::new(prose());
        desk.say(0, LIST, 1000);
        desk.finish(1300);
        desk.finish(3500);
        desk.finish(9300);
        assert_eq!((desk.stops, desk.tidying.next()), (1, None));
        desk.reply(1, LISTED, 9400);
        assert_eq!(desk.shown(), (LIST, ""));
    }

    #[test]
    fn a_line_replaces_the_underlined_text() {
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        assert_eq!(desk.asks.len(), 1);
        // 이미 맡긴 물음을 이어받는다.
        desk.finish(1400);
        assert_eq!((desk.asks.len(), desk.stops), (1, 0));
        desk.reply(1, TIDIED, 1800);
        assert_eq!((desk.shown(), desk.tidying.counts().arranged), ((TIDIED, ""), 0));
        // 말하는 동안 답을 받았으면 다시 묻지 않는다.
        let mut desk = Desk::new(prose());
        desk.say(0, FIRST, 1000);
        desk.reply(1, TIDIED, 1500);
        desk.finish(1600);
        assert_eq!((desk.shown(), desk.asks.len()), ((TIDIED, ""), 1));
    }

    #[test]
    fn a_text_settled_in_parts_is_asked_as_a_whole() {
        let mut desk = Desk::new(prose());
        desk.say(0, "나는 벌써 집에 왔어.", 1000);
        desk.follow(ON, 2400);
        desk.say(1, "너는 언제 집에 와.", 9000);
        let asked = desk.asks.len();
        desk.finish(9400);
        let whole = "나는 벌써 집에 왔어. 너는 언제 집에 와.";
        assert_eq!(desk.shown(), (whole, ""));
        assert_eq!((desk.asks.len(), desk.asks.last().unwrap().1.as_str()), (asked + 1, whole));
        let number = desk.asks.last().unwrap().0;
        desk.reply(number, "나는 벌써 집에 왔어. 너는 언제 집에 와?", 9900);
        assert_eq!(desk.fixed, "나는 벌써 집에 왔어. 너는 언제 집에 와?");
        assert_eq!(desk.typing.untidy().unwrap().to, whole);
    }

    #[test]
    fn a_list_answered_while_speaking_waits_for_the_end() {
        let mut desk = Desk::new(prose());
        desk.say(0, &format!("음 {LIST}"), 1000);
        if desk.asks.is_empty() {
            panic!("the filler is asked about");
        }
        desk.reply(1, LISTED, 1500);
        assert_eq!(desk.shown().0, "");
        assert!(!desk.shown().1.contains('\n'));
        desk.follow(ON, 2400);
        assert_eq!(desk.fixed, format!("음 {LIST}"));
        desk.finish(3000);
        assert_eq!((desk.shown(), desk.asks.len()), ((LISTED, ""), 1));
        // 이어서 말했으면 쓰지 않고 글 전체를 맡긴다.
        let mut desk = Desk::new(prose());
        desk.say(0, &format!("음 {LIST}"), 1000);
        desk.reply(1, LISTED, 1500);
        desk.say(1, "그리고 우유도 사야 해.", 2600);
        desk.finish(3000);
        assert!(!desk.fixed.contains('\n') && desk.asks.last().unwrap().1.ends_with("우유도 사야 해."));
    }

    #[test]
    fn spoken_lists_and_letters_need_no_model() {
        const SAID: &str = "첫째, 우유. 둘째, 식빵. 셋째, 달걀.";
        let mut desk = Desk::new(prose());
        for (id, text) in (0..).zip(["첫째, 우유.", "둘째, 식빵.", "셋째, 달걀."]) {
            desk.say(id, text, 1000 + 5000 * u64::from(id.unsigned_abs()));
            desk.follow(ON, 3500 + 5000 * u64::from(id.unsigned_abs()));
        }
        assert_eq!(desk.fixed, SAID);
        let asked = desk.asks.len();
        desk.finish(14_000);
        assert_eq!(Some(desk.fixed.clone()), refine::relayout(SAID));
        assert_eq!(desk.asks.len(), asked);
        // 줄을 나눌 수 없는 칸에서는 나누지 않는다.
        let mut desk = Desk::new(prose());
        desk.say(0, SAID, 1000);
        desk.follow(Ear { end: Some(Room { lines: false, waits: false }), ..OFF }, 1300);
        assert!(!format!("{}{}", desk.fixed, desk.composed).contains('\n'));
    }

    #[test]
    fn a_letter_punctuated_by_the_model_is_split_into_lines() {
        const SAID: &str = "교수님 안녕하세요 2학년 윤서진입니다 어제 독감 진단을 받아서 목요일 수업에 못 갑니다 감사합니다 윤서진 드림";
        const ANSWER: &str = "교수님 안녕하세요. 2학년 윤서진입니다. 어제 독감 진단을 받아서 목요일 수업에 못 갑니다. 감사합니다. 윤서진 드림";
        const LINES: &str = "교수님 안녕하세요.\n\n2학년 윤서진입니다. 어제 독감 진단을 받아서 목요일 수업에 못 갑니다.\n\n감사합니다.\n윤서진 드림";
        let ask = |settled: bool, lines: bool| {
            let mut desk = Desk::new(prose());
            desk.say(0, SAID, 1000);
            let end = Ear { end: Some(Room { lines, waits: false }), ..OFF };
            desk.follow(end, 1300);
            if settled {
                // 답이 늦어 말한 글을 먼저 확정했다.
                desk.follow(end, 3800);
                assert_eq!(desk.shown(), (SAID, ""));
            }
            let (number, text) = desk.asks.last().cloned().expect("the letter is asked about");
            assert_eq!(text, SAID);
            desk.reply(number, ANSWER, 3900);
            desk.follow(end, 4000);
            desk
        };
        for settled in [false, true] {
            let desk = ask(settled, true);
            assert_eq!((desk.shown(), desk.asks.len()), ((LINES, ""), 1), "{settled}");
            // 한 번에 말한 그대로의 글로 돌아간다.
            assert_eq!(desk.typing.untidy().unwrap().to, SAID);
            // 줄을 나눌 수 없는 칸에는 모델의 답을 그대로 넣는다.
            assert_eq!(ask(settled, false).shown(), (ANSWER, ""), "{settled}");
        }
        // 말하는 동안 온 답은 말이 끝난 뒤에 나눈다.
        let mut desk = Desk::new(prose());
        desk.say(0, SAID, 1000);
        if let Some((number, _)) = desk.asks.last().cloned() {
            desk.reply(number, ANSWER, 1500);
            assert!(!format!("{}{}", desk.fixed, desk.composed).contains('\n'));
            desk.finish(1600);
            assert_eq!((desk.shown(), desk.asks.len()), ((LINES, ""), 1));
        }
    }

    #[test]
    fn a_touched_text_is_never_arranged() {
        // 답을 기다리는 동안 부호를 붙였다. 그만두고, 붙인 글을 새 글로 보지 않는다.
        for settled in [false, true] {
            let mut desk = Desk::new(prose());
            desk.say(0, LIST, 1000);
            desk.finish(1300);
            if settled {
                desk.finish(3500);
            }
            let edits = desk.typing.hand("~", true);
            for edit in edits {
                match edit {
                    Edit::Remove(text) => desk.fixed.truncate(desk.fixed.len() - text.len()),
                    edit => desk.apply(vec![edit]),
                }
            }
            let shown = desk.fixed.clone();
            desk.finish(3600);
            desk.reply(1, LISTED, 3700);
            desk.finish(3800);
            assert_eq!((desk.fixed.as_str(), desk.asks.len(), desk.stops), (&*shown, 1, 1), "{settled}");
        }
        // 연필이나 마이크를 눌렀다.
        for settled in [false, true] {
            let mut desk = Desk::new(prose());
            desk.say(0, LIST, 1000);
            desk.finish(1300);
            if settled {
                desk.finish(3500);
            }
            desk.follow(OFF, 3600);
            assert_eq!((desk.shown(), desk.stops), ((LIST, ""), 1), "{settled}");
            desk.finish(3700);
            desk.reply(1, LISTED, 3800);
            assert_eq!((desk.shown(), desk.asks.len()), ((LIST, ""), 1));
        }
        // 연필로 고친 글과 커서를 옮긴 글도 다시 정리하지 않는다.
        let mut desk = Desk::new(prose());
        desk.say(0, "나는 벌써 집에 왔어.", 1000);
        desk.follow(OFF, 1500);
        desk.typing.rewrite("나는 이미 집에 왔어.", None);
        desk.finish(1600);
        assert_eq!(desk.asks, []);
    }

    #[test]
    fn some_texts_are_left_as_they_were_said() {
        let asks = |before: &str, after: &str, field: Field, said: &str| {
            let mut desk = Desk::new(field);
            desk.typing =
                Typing::new(super::super::Around::new(before.to_owned(), after.to_owned()), field, 0).tidy(true);
            desk.say(0, said, 1000);
            desk.finish(1300);
            desk.asks.len()
        };
        assert_eq!(asks("", "", prose(), LIST), 1);
        assert_eq!(asks("", "\n다음 줄", prose(), LIST), 1);
        // 뒤에 같은 줄의 글이 있다.
        assert_eq!(asks("오늘 ", "회의", prose(), LIST), 0);
        assert_eq!(asks("", "", Field { phrase: true, ..prose() }, LIST), 0);
        // 앞의 목록을 이어 적는다.
        assert_eq!(asks("1. 우유\n2. 빵", "", prose(), "셋째, 달걀 두 판 사기."), 0);
        assert!(prose().breaks() && Field { web: true, ..prose() }.breaks());
        assert!(!Field { lines: false, ..prose() }.breaks());
        let web = Field::from_editor(0x2_00a1, 0);
        assert!(web.web && web.lines && web.breaks() && !web.phrase);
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
            let opens = typing.can_tidy();
            typing.update(&Segment { id: 0, state: Done, text: FIRST.to_owned(), ..Segment::default() });
            let done = typing.bundle().is_none() && !typing.speaks();
            // 다듬지 않을 글을 말하는 동안에는 언어 모델을 열지 않는다.
            assert_eq!(opens, !done);
            done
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

    /// 문장 부호를 빼는 입력란과 남기는 입력란에서 같은 일을 한다. 언어 모델에는 같은 글을 묻고, 입력란의 글은 부호만 다르다.
    #[test]
    fn a_field_without_marks_differs_only_by_the_marks() {
        const SAID: [&str; 9] = [
            "나 지금 출발했어. 근데 차가 막혀서, 좀 늦을 것 같아.",
            "언제 와?",
            "내일 회의는 세 시, 아니 네 시에 해요.",
            "3.5초 걸리고, 1,000원이야.",
            "음 은행에 가 줘. 은행은 닫았겠다. 우체국에 가 줘.",
            "내일 할 일은 보고서 쓰고 민수한테 전화하고 장 보는 거야.",
            "그리고...",
            "Hello, John. See you at 5 p.m. tomorrow.",
            "진짜? 대박!",
        ];
        // 묻는 글마다 언어 모델이 할 만한 답.
        let reply = |asked: &str| {
            let text = asked.replace("세 시, 아니 네 시", "네 시").replace("음 은행에 가 줘. 은행은 닫았겠다. ", "");
            if asked == SAID[5] { LISTED.to_owned() } else { text }
        };
        let rests = Ear { rests: END.end, ..ON };
        let marks = Marks::ENDS;
        let mut seed = 657u64;
        let mut dice = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n) as usize
        };
        for round in 0..150 {
            let before = ["", "네 ", "메모\n"][dice(3)];
            let field = Field { drops_stop: round % 3 > 0, ..prose() };
            let mut desks = [field, Field { marks, ..field }].map(|field| Desk::after(before, field));
            let (mut now, mut id, mut log, mut answered) = (1000, 0, Vec::new(), 0);
            for _ in 0..4 + dice(8) {
                let done = dice(12);
                let text = SAID[dice(SAID.len() as u64)];
                log.push((done, text));
                for desk in &mut desks {
                    match done {
                        0..=4 => desk.say(id, text, now + 700),
                        5 | 6 => {
                            for (number, asked) in desk.asks.clone().into_iter().skip(answered) {
                                desk.answer(number, Some(&reply(&asked)), now + 100);
                            }
                        }
                        7 => desk.follow(rests, now + 100),
                        8 => desk.follow(END, now + 100),
                        9 => {
                            let edits = desk.typing.hand(["?", ",", " ㅋ"][text.len() % 3], true);
                            desk.edit(edits);
                        }
                        10 => {
                            let edits = desk.typing.settle();
                            desk.edit(edits);
                        }
                        _ => desk.follow(ON, now + 2600),
                    }
                }
                id += i32::from(done <= 4);
                answered = if matches!(done, 5 | 6) { desks[0].asks.len() } else { answered };
                now += 3000;
                let [with, without] = &desks;
                let case = format!("{round} {before:?} {log:#?}");
                assert_eq!(without.asks, with.asks, "{case}");
                // 부호의 뒤에 손으로 부호를 이어 치면 문장 끝의 것이 아니므로, 견줄 때는 자리를 보지 않고 모두 뺀다.
                let bare = |desk: &Desk| format!("{}{}", desk.fixed, desk.composed).replace(['.', '!', ','], "");
                assert_eq!(bare(without), bare(with), "{case}");
                assert_eq!(without.typing.unsaid(), with.typing.unsaid(), "{case}");
                let typed = log.iter().any(|(done, _)| *done == 9);
                let shown = format!("{}{}", without.fixed, without.composed);
                assert!(typed || shown == marks.strip(&shown, &[]), "{shown:?} {case}");
            }
            // 되돌려도 부호가 없다.
            for desk in &mut desks {
                if desk.typing.untidy().is_some() {
                    desk.undo();
                }
            }
            let shown = &desks[1].fixed;
            let typed = log.iter().any(|(done, _)| *done == 9);
            assert!(typed || *shown == marks.strip(shown, &[]), "{shown:?} {log:#?}");
        }
    }
}
