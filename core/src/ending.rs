//! 녹음을 끝낼지 언제 묻고 언제 멈출지 정한다. 앱에서 마이크로 받아쓸 때만 쓴다.
//!
//! 말이 멈춘 때와 휴대폰이 흔들린 크기만 받는다. 시각은 듣기 시작한 때부터 잰 ms이고 밖에서 준다.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::say::common;

/// "계속 녹음"을 누르면 같은 까닭으로 이만큼 묻지 않는다.
pub const HUSHED: u64 = 10 * MINUTE;

const MINUTE: u64 = 60_000;

/// 흔들림을 재는 단위(ms).
pub const WINDOW: u64 = 1_000;

/// 이만큼의 흔들림을 모아 걷는지와 놓여 있었는지 본다.
const WINDOWS: usize = 60;

/// 모은 것 가운데 이만큼이 맞아야 한다. 걷다가 문을 여는 동안이나 책상을 한 번 친 것은 넘긴다.
const ENOUGH: usize = 54;

/// 흔들림(가속도 크기의 표준편차, m/s²)이 이보다 작으면 놓여 있다. 손에 들면 가만히 있어도 이보다 흔들린다.
const STILL: f32 = 0.06;

/// 흔들림이 이보다 크면 걷는 것일 수 있다. 앉아서 만질 때도 잠깐씩 넘지만 1분 동안 이어지지는 않는다.
const WALKING: f32 = 0.7;

/// 흔들림을 이만큼 받지 못하면 앞에 모은 것을 버린다.
const LOST: u64 = 15_000;

/// "자동 종료". 말이 이만큼 없으면 녹음을 끝낼지 묻고, 답이 없으면 일시정지한다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ending {
    #[default]
    TwoMinutes,
    FiveMinutes,
    TenMinutes,
    /// 걷는 것도 보지 않는다. 0.11.0의 "묻기만"도 저절로 멈추지 않게 고른 것이므로 이것으로 읽는다.
    #[serde(alias = "ask")]
    Never,
}

impl Ending {
    pub const ALL: [Self; 4] = [Self::TwoMinutes, Self::FiveMinutes, Self::TenMinutes, Self::Never];

    pub fn label(self) -> &'static str {
        match self {
            Self::TwoMinutes => common::ends_after_two(),
            Self::FiveMinutes => common::ends_after_five(),
            Self::TenMinutes => common::ends_after_ten(),
            Self::Never => common::ends_never(),
        }
    }

    /// 말이 없는 것을 기다리는 시간(ms). 묻지 않으면 `None`.
    fn quiet(self) -> Option<u64> {
        match self {
            Self::TwoMinutes => Some(2 * MINUTE),
            Self::FiveMinutes => Some(5 * MINUTE),
            Self::TenMinutes => Some(10 * MINUTE),
            Self::Never => None,
        }
    }
}

/// 녹음을 끝낼지 묻고 있는 것.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// 답이 없으면 멈출 때(epoch ms).
    pub stops_at: u64,
}

/// 멈출 때를 알리는 글. 예: "오후 3:24 종료 예정"
pub fn stops_note(hour: u32, minute: u32) -> String {
    let said = if hour < 12 { common::stops_in_the_morning } else { common::stops_in_the_afternoon };
    said((hour + 11) % 12 + 1, minute)
}

/// 묻는 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// 말이 없다.
    Quiet,
    /// 놓여 있던 휴대폰을 들고 걷는다.
    Walking,
}

impl Reason {
    /// 이만큼 답이 없으면 일시정지한다(ms). 걷는 동안에는 말하고 있어도 물으므로 알아차릴 시간을 더 준다.
    pub fn answer(self) -> u64 {
        match self {
            Self::Quiet => MINUTE,
            Self::Walking => 3 * MINUTE,
        }
    }

    /// 멈춘 뒤에 알리는 글.
    pub fn stopped(self) -> &'static str {
        match self {
            Self::Quiet => common::stopped_quiet(),
            Self::Walking => common::stopped_walking(),
        }
    }
}

/// 할 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Nothing,
    /// 묻는다. `at`은 끝난 것으로 본 때다.
    Ask {
        reason: Reason,
        at: u64,
    },
    /// 물은 뒤에 다시 말해 묻기를 거둔다.
    TakeBack,
    /// 답이 없으므로 일시정지한다. 물은 까닭이다.
    Pause(Reason),
}

#[derive(Debug, Default)]
pub struct Watch {
    /// 말하고 있거나, 한 말이 아직 글로 정해지지 않았는지 여부. [`Self::look`]을 부르기 전에 적는다.
    pub talking: bool,
    /// 마지막으로 말이 끝난 때. 아직 말이 없었으면 듣기 시작한 때인 0이다.
    spoke: u64,
    /// 이때까지는 말이 없었는지 알 수 없다. 마이크가 막혀 있던 동안이다.
    unsure: u64,
    /// 최근의 흔들림. 때와 크기다.
    shakes: VecDeque<(u64, f32)>,
    /// 한 번이라도 놓여 있었는지 여부. 처음부터 손에 들고 있었으면 걷는 것으로 보지 않는다.
    rested: bool,
    /// 물은 까닭과 때.
    asked: Option<(Reason, u64)>,
    /// 까닭마다 다시 물어도 되는 때.
    hushed: [u64; 2],
}

impl Watch {
    /// `at`까지 말했다.
    pub fn talked(&mut self, at: u64) {
        self.spoke = self.spoke.max(at);
    }

    /// 다른 앱이 마이크를 쓰거나 막혀 있어 들리지 않는다.
    pub fn cannot_hear(&mut self, now: u64) {
        self.unsure = now;
    }

    /// `at`부터 [`WINDOW`] 동안의 흔들림. 때의 차례대로 넣는다.
    pub fn shook(&mut self, at: u64, shake: f32) {
        if self.shakes.back().is_some_and(|&(last, _)| at.saturating_sub(last) > LOST) {
            self.shakes.clear();
        }
        self.shakes.push_back((at, shake));
        if self.shakes.len() > WINDOWS {
            self.shakes.pop_front();
        }
        self.rested |= self.count(|shake| shake < STILL) >= ENOUGH;
    }

    fn count(&self, fits: impl Fn(f32) -> bool) -> usize {
        self.shakes.iter().filter(|(_, shake)| fits(*shake)).count()
    }

    /// 묻고 답을 기다리는 중인지 여부.
    pub fn is_asking(&self) -> bool {
        self.asked.is_some()
    }

    /// 답이 없으면 멈출 때. 통화하는 동안에는 답할 수 없으므로 마이크가 풀린 때부터 다시 센다.
    pub fn stops_at(&self) -> Option<u64> {
        self.asked.map(|(reason, asked)| self.unsure.max(asked) + reason.answer())
    }

    /// 1초마다 부른다.
    pub fn look(&mut self, now: u64, ending: Ending) -> Action {
        let Some(quiet) = ending.quiet() else {
            return if self.asked.take().is_some() { Action::TakeBack } else { Action::Nothing };
        };
        if let Some((reason, asked)) = self.asked {
            if reason == Reason::Quiet && self.spoke > asked {
                self.asked = None;
                return Action::TakeBack;
            }
            // 묻자마자 말하기 시작했으면 말이 끝날 때까지 기다린다.
            let waits = reason == Reason::Quiet && self.talking;
            let over = now >= self.unsure.max(asked) + reason.answer() && !waits;
            return if over { Action::Pause(reason) } else { Action::Nothing };
        }
        let found = [(Reason::Walking, self.walked()), (Reason::Quiet, self.fell_quiet(now, quiet))];
        let mut found = found.into_iter().filter_map(|(reason, at)| Some((reason, at?)));
        let Some((reason, at)) = found.find(|(reason, _)| now >= self.hushed[*reason as usize]) else {
            return Action::Nothing;
        };
        self.asked = Some((reason, now));
        Action::Ask { reason, at }
    }

    /// 말이 `quiet`만큼 없었으면 말이 끝난 때.
    fn fell_quiet(&self, now: u64, quiet: u64) -> Option<u64> {
        (!self.talking && now.saturating_sub(self.spoke.max(self.unsure)) >= quiet).then_some(self.spoke)
    }

    /// 걷기 시작한 때.
    fn walked(&self) -> Option<u64> {
        let walks = |shake: f32| shake >= WALKING;
        let first = self.shakes.iter().find(|(_, shake)| walks(*shake))?;
        (self.rested && self.count(walks) >= ENOUGH).then_some(first.0)
    }

    /// "계속 녹음"을 눌렀다.
    pub fn go_on(&mut self, now: u64) {
        if let Some((reason, _)) = self.asked.take() {
            self.hushed[reason as usize] = now + HUSHED;
            self.shakes.clear();
        }
    }
}

/// 가속도의 크기를 [`WINDOW`]마다 모아 흔들림을 구한다.
#[derive(Debug, Default)]
pub struct Shakes {
    since: Option<u64>,
    count: f64,
    sum: f64,
    squares: f64,
}

impl Shakes {
    /// 가속도 하나를 넣는다. 한 단위가 끝났으면 그 단위가 시작한 때와 흔들림을 돌려준다.
    pub fn feed(&mut self, at: u64, [x, y, z]: [f32; 3]) -> Option<(u64, f32)> {
        let since = *self.since.get_or_insert(at);
        let done = (at.saturating_sub(since) >= WINDOW).then(|| {
            let mean = self.sum / self.count;
            let shake = (self.squares / self.count - mean * mean).max(0.0).sqrt() as f32;
            *self = Self { since: Some(at), ..Self::default() };
            (since, shake)
        });
        let size = f64::from(x).hypot(f64::from(y)).hypot(f64::from(z));
        (self.count, self.sum, self.squares) = (self.count + 1.0, self.sum + size, self.squares + size * size);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000;

    /// 처음 5초 동안 말하고, 그 뒤로는 `each`가 정한 대로 `seconds`까지 지나간다. 한 일과 그때를 돌려준다.
    fn run(ending: Ending, seconds: u64, mut each: impl FnMut(&mut Watch, u64)) -> (Watch, Vec<(u64, Action)>) {
        let (mut watch, mut done) = (Watch::default(), Vec::new());
        for second in 0..seconds {
            match second {
                0 => watch.talking = true,
                5 => {
                    watch.talking = false;
                    watch.talked(5 * SECOND);
                }
                _ => {}
            }
            each(&mut watch, second);
            let action = watch.look(second * SECOND, ending);
            if action != Action::Nothing {
                done.push((second, action));
            }
            if matches!(action, Action::Pause(_)) {
                break;
            }
        }
        (watch, done)
    }

    /// 말이 끊이지 않는다.
    fn office(watch: &mut Watch, second: u64) {
        if second > 5 && second.is_multiple_of(10) {
            watch.talked(second * SECOND);
        }
    }

    #[test]
    fn the_time_it_stops_is_written_as_people_say_it() {
        let notes = [(0, 5), (9, 30), (12, 0), (15, 24)].map(|(hour, minute)| stops_note(hour, minute));
        let times = ["오전 12:05", "오전 9:30", "오후 12:00", "오후 3:24"];
        assert_eq!(notes, times.map(|time| format!("{time} 종료 예정")));
    }

    #[test]
    fn silence_is_asked_about_and_ends_without_an_answer() {
        let ask = Action::Ask { reason: Reason::Quiet, at: 5 * SECOND };
        let pause = Action::Pause(Reason::Quiet);
        for (ending, asked) in [(Ending::TwoMinutes, 125), (Ending::FiveMinutes, 305), (Ending::TenMinutes, 605)] {
            assert_eq!(run(ending, 1_000, |_, _| {}).1, [(asked, ask), (asked + 60, pause)]);
        }
        assert!(run(Ending::Never, 1_000, |_, _| {}).1.is_empty());
    }

    #[test]
    fn silence_from_the_start_is_asked_about_too() {
        let mut watch = Watch::default();
        let mut look = |second| watch.look(second * SECOND, Ending::TwoMinutes);
        assert!((0..120).all(|second| look(second) == Action::Nothing));
        assert_eq!(look(120), Action::Ask { reason: Reason::Quiet, at: 0 });
        assert!((121..180).all(|second| look(second) == Action::Nothing));
        assert_eq!(look(180), Action::Pause(Reason::Quiet));
    }

    #[test]
    fn nothing_is_asked_while_people_talk() {
        assert!(run(Ending::TwoMinutes, 2_000, office).1.is_empty());
        // 짧은 잡음은 말로 세지 않는다.
        let (_, done) = run(Ending::TwoMinutes, 180, |watch, second| {
            if second > 5 && second.is_multiple_of(10) {
                watch.talking = true;
            } else if second % 10 == 1 {
                watch.talking = false;
            }
        });
        assert_eq!(done.len(), 1);
        // 통화하는 동안에는 말이 없었는지 알 수 없다.
        let (_, done) = run(Ending::TwoMinutes, 400, |watch, second| {
            if second < 200 {
                watch.cannot_hear(second * SECOND);
            }
        });
        assert_eq!(done[0].0, 199 + 120);
    }

    #[test]
    fn a_call_while_asking_does_not_stop_the_recording() {
        let (watch, done) = run(Ending::TwoMinutes, 230, |watch, second| {
            if (130..200).contains(&second) {
                watch.cannot_hear(second * SECOND);
            }
        });
        assert_eq!(done.iter().map(|(second, _)| *second).collect::<Vec<_>>(), [125]);
        assert_eq!(watch.stops_at(), Some((199 + 60) * SECOND));
        // 통화가 끝난 뒤에도 답이 없으면 멈춘다.
        let (_, done) = run(Ending::TwoMinutes, 1_000, |watch, second| {
            if (130..200).contains(&second) {
                watch.cannot_hear(second * SECOND);
            }
        });
        assert_eq!(done[1], (199 + 60, Action::Pause(Reason::Quiet)));
    }

    #[test]
    fn speaking_again_takes_the_question_back() {
        let (_, done) = run(Ending::TwoMinutes, 400, |watch, second| match second {
            // 답을 기다리는 끝에 말하기 시작해도 끊지 않는다.
            180 => watch.talking = true,
            190 => {
                watch.talking = false;
                watch.talked(190 * SECOND);
            }
            _ => {}
        });
        assert_eq!(done.iter().map(|(second, _)| *second).collect::<Vec<_>>(), [125, 190, 310, 370]);
        assert_eq!(done[1].1, Action::TakeBack);
    }

    #[test]
    fn the_same_question_waits_ten_minutes_after_going_on() {
        let (_, done) = run(Ending::TwoMinutes, 800, |watch, second| {
            if second == 130 {
                watch.go_on(130 * SECOND);
                assert!(!watch.is_asking());
            }
        });
        assert_eq!(done.iter().map(|(second, _)| *second).collect::<Vec<_>>(), [125, 730, 790]);
        // 다른 까닭이면 바로 묻는다.
        let (_, done) = run(Ending::TwoMinutes, 400, |watch, second| {
            if second == 130 {
                watch.go_on(130 * SECOND);
            }
            watch.shook(second * SECOND, if second < 200 { 0.02 } else { 1.5 });
        });
        assert!(matches!(done[1].1, Action::Ask { reason: Reason::Walking, at: 200_000 }), "{done:?}");
    }

    #[test]
    fn walking_away_with_the_phone_is_noticed_among_other_voices() {
        let (_, done) = run(Ending::TwoMinutes, 1_000, |watch, second| {
            office(watch, second);
            // 문을 여느라 잠깐 선다.
            let shake = if second < 300 {
                0.02
            } else if (320..324).contains(&second) {
                0.2
            } else {
                1.4
            };
            watch.shook(second * SECOND, shake);
        });
        assert_eq!(done.len(), 2, "{done:?}");
        assert!(matches!(done[0], (355..=365, Action::Ask { reason: Reason::Walking, at: 300_000 })), "{done:?}");
        assert_eq!(done[1], (done[0].0 + 180, Action::Pause(Reason::Walking)));
    }

    #[test]
    fn a_phone_that_is_touched_or_was_always_held_is_not_walking() {
        let shakes: [fn(u64) -> f32; 3] = [
            // 앉은 채 몇 초씩 만진다.
            |second| if second % 30 < 12 { 1.5 } else { 0.02 },
            // 처음부터 손에 들고 말하다가 걷는다.
            |second| if second < 60 { 0.15 } else { 1.5 },
            // 놓여 있던 것을 들고 화면을 넘긴다.
            |second| if second < 100 { 0.02 } else { 0.4 },
        ];
        for shake in shakes {
            let (_, done) = run(Ending::TwoMinutes, 1_000, |watch, second| {
                office(watch, second);
                watch.shook(second * SECOND, shake(second));
            });
            assert!(done.is_empty(), "{done:?}");
        }
    }

    #[test]
    fn shaking_is_measured_every_second_without_gravity() {
        let feed = |force: fn(f32) -> f32| {
            let mut shakes = Shakes::default();
            let sample = |i: u64| (i * 50, [0.0, force(i as f32 * 0.05), 9.81]);
            (0..200).map(sample).filter_map(|(at, force)| shakes.feed(at, force)).collect::<Vec<_>>()
        };
        let still = feed(|_| 0.0);
        assert_eq!(still.iter().map(|(at, _)| *at).collect::<Vec<_>>(), (0..9).map(|i| i * 1_000).collect::<Vec<_>>());
        assert!(still.iter().all(|(_, shake)| *shake < 0.001));
        // 걸을 때처럼 1초에 두 번 크게 흔들린다.
        assert!(feed(|t| 8.0 * (t * 12.6).sin()).iter().all(|(_, shake)| *shake > WALKING));
    }
}
