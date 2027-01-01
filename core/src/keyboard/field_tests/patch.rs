//! [`Patch`]와 지금의 구현을 같은 순서로 돌려 마지막 글을 견준다.
//!
//! 있어야 할 글은 아무 탈이 없는 입력란에서 지금의 구현이 적은 글이다. 탈이 나는 입력란 둘에 같은 말과 글자를 넣고, 마지막 글이 그것과 같은지 본다.

use super::*;
use crate::keyboard::patch::{Patch, Read, Step as Change, head, is_selected, put};

const AHEAD: &str = "앞말 ";

/// [`Patch`]로 적는 입력란.
struct Writer {
    input: Input,
    patch: Patch,
    want: String,
    soft: usize,
    /// 다시 부를 때.
    due: Option<u64>,
    /// 앱이 글이 바뀐 입력란을 아직 다시 열지 않는지 여부.
    late: bool,
    /// 다음에 보내는 글이 버려지는지 여부. 읽은 바로 뒤에 앱이 입력란을 다시 연다.
    drops: bool,
}

impl Writer {
    fn new(app: App, ahead: &str) -> Self {
        let input = Input::new(app, (ahead, ""));
        let mut writer =
            Self { input, patch: Patch::default(), want: String::new(), soft: 0, due: None, late: false, drops: false };
        writer.settle();
        writer
    }

    fn want(&mut self, want: &str, soft: usize) {
        (self.want, self.soft) = (want.to_owned(), soft);
        self.settle();
    }

    fn settle(&mut self) {
        for round in 0.. {
            assert!(round < 20, "the field is reopened forever");
            let seen = done(self.input.seen());
            let before = match &seen {
                Some(seen) => Some(head(seen)),
                None => done(self.input.before(self.patch.reach())),
            };
            let read = match &before {
                _ if self.input.app == App::Blind => Read::Hidden,
                Some(before) => Read::There { before, selected: seen.as_ref().is_some_and(is_selected) },
                None => Read::Late,
            };
            let now = self.input.now;
            let step = self.patch.settle(&self.want, self.soft, read, now);
            // 아무것도 보내지 않으면 버려질 것도 없다.
            let drops = self.drops && !matches!(step, Change::Keep | Change::Wait(_));
            self.drops &= !drops;
            // 고른 것을 확인한 바로 뒤에 끊기거나, 보내기 전에 끊긴다.
            let picks = matches!(step, Change::Change { picks: true, soft: false, .. });
            let cut = self.input.cut;
            self.input.loses = drops && picks;
            self.input.cut |= drops && !picks;
            let sends = done(put(&mut self.input, &step, seen.as_ref()));
            self.input.cut = cut;
            // 글이 버려지는 것은 앱이 입력란을 다시 열 때뿐이다.
            self.input.reopens |= drops;
            done(Paper::end(&mut self.input));
            self.due = match step {
                Change::Keep => None,
                Change::Wait(at) => Some(at),
                _ => Some(now + 50),
            };
            if sends {
                self.patch.sent(&step, &self.want, now);
            } else {
                self.patch.missed(now);
            }
            self.input.updates.clear();
            if self.late || !std::mem::take(&mut self.input.reopens) {
                break;
            }
            self.input.loosen();
            self.patch.reopened();
        }
    }

    /// 앱이 입력란을 다시 열었다.
    fn reopen(&mut self) {
        self.input.reopens = false;
        self.input.loosen();
        self.patch.reopened();
        self.settle();
    }

    fn wait(&mut self, time: u64) {
        let until = self.input.now + time;
        for round in 0.. {
            assert!(round < 200, "it wakes forever");
            let Some(at) = self.due.filter(|at| *at <= until) else { break };
            self.input.now = at.max(self.input.now);
            self.settle();
        }
        self.input.now = until;
    }

    fn text(&self) -> String {
        self.input.text()
    }
}

/// 지금의 구현, 새 구현, 아무 탈이 없는 입력란.
struct Both {
    old: Keyboard,
    new: Writer,
    ideal: Keyboard,
}

impl Both {
    fn new(app: App) -> Self {
        let keyboard = |app| {
            let mut keyboard = Keyboard::new(app, FIELD, false, (AHEAD, ""));
            keyboard.next = WORDS.len() as i32;
            keyboard
        };
        let ideal = if app == App::Blind { App::Blind } else { App::Plain };
        Self { old: keyboard(app), new: Writer::new(app, AHEAD), ideal: keyboard(ideal) }
    }

    fn follow(&mut self) {
        let input = &self.ideal.input;
        let soft = input.underlined.clone().map_or(0, |range| input.text[range].iter().map(|c| c.len_utf8()).sum());
        let want = input.text();
        self.new.want(&want[AHEAD.len()..], soft);
    }

    fn hear(&mut self, segment: &Segment) {
        self.old.hear(segment);
        self.ideal.hear(segment);
        self.follow();
    }

    fn hand(&mut self, text: &str) {
        self.old.hand(text, Hand::Commit);
        self.ideal.hand(text, Hand::Commit);
        self.follow();
    }

    fn inputs(&mut self) -> [&mut Input; 2] {
        [&mut self.old.input, &mut self.new.input]
    }

    /// 연결이 끊겨 보낸 것이 버려지거나(`true`), 다시 열린다.
    fn cut(&mut self, cut: bool) {
        self.inputs().into_iter().for_each(|input| input.cut = cut);
        if !cut {
            self.old.input.loosen();
            self.old.reopen();
            self.old.settle_down();
            self.new.reopen();
        }
    }

    /// 글이 바뀐 입력란을 앱이 늦게 다시 연다(`true`).
    fn late(&mut self, late: bool) {
        (self.old.late, self.new.late) = (late, late);
        if !late {
            self.old.settle_down();
            if self.new.input.reopens {
                self.new.reopen();
            }
        }
    }

    fn silence(&mut self, time: u64) {
        self.inputs().into_iter().for_each(|input| input.silent = input.now + time);
    }

    fn wait(&mut self, time: u64) {
        self.old.wait(time);
        self.ideal.wait(time);
        self.new.wait(time);
    }
}

/// 사용자가 입력란에서 하는 일.
#[derive(Clone, Copy, Debug)]
enum User {
    Move,
    Select,
    Send,
}

impl Writer {
    fn act(&mut self, user: User, place: u32) {
        let at = place as usize % (self.input.text.len() + 1);
        match user {
            User::Move => self.input.touch(at),
            User::Send => drop(self.input.clear()),
            User::Select => {
                let start = at / 2;
                (self.input.cursor, self.input.chosen) = (at, Some(start..at).filter(|range| !range.is_empty()));
                self.input.underlined = None;
                self.input.tell();
            }
        }
        // 키보드는 커서와 밑줄이 바뀐 것을 안다.
        self.patch.moved(self.input.chosen.is_some(), self.input.now);
        self.settle();
    }
}

/// 경우마다 돌리는 순서의 수. 고칠 때는 1,000번으로 늘려 본다.
const ROUNDS: u32 = 200;

const WORDS: [&[&str]; 3] = [
    &["하나", "둘째", "세째", "네째", "다섯", "여섯"],
    &["감자", "고구마", "당근", "양파"],
    &["월요일", "화요일", "수요일", "목요일", "금요일"],
];

/// 탈이 나는 정도(%).
#[derive(Clone, Copy, Debug, Default)]
struct Trouble {
    slow: u32,
    lose: u32,
    hands: u32,
    late: u32,
}

/// 마지막 글에서 센 것.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Count {
    /// 있어야 할 글과 같음.
    same: u32,
    /// 말한 낱말이나 친 글자가 두 번 있음.
    twice: u32,
    /// 빠진 것이 있음.
    less: u32,
}

impl Count {
    fn add(&mut self, text: &str, ideal: &str, hands: usize) {
        let times = |word: &&str| text.matches(*word).count();
        let words = || WORDS.iter().copied().flatten();
        self.same += u32::from(text == ideal);
        self.twice += u32::from(words().any(|word| times(word) > 1) || times(&"x") > hands);
        self.less += u32::from(words().any(|word| times(word) == 0) || times(&"x") < hands);
    }
}

fn run(seed: u32, app: App, trouble: Trouble) -> (Both, usize) {
    let mut dice = Dice(seed);
    let mut both = Both::new(app);
    let mut hands = 0;
    for (id, words) in WORDS.iter().enumerate() {
        for count in 1..=words.len() + 1 {
            let done = count > words.len();
            let lost = dice.pick(100) < trouble.lose;
            if dice.pick(100) < trouble.slow {
                both.silence(u64::from(dice.pick(1500)));
            }
            if dice.pick(100) < trouble.late {
                both.late(true);
            }
            // 읽지 않는 앱에는 읽은 뒤가 없다.
            let after_reading = dice.pick(2) == 0 && app != App::Blind;
            if lost {
                both.cut(true);
                if after_reading {
                    (both.new.input.cut, both.new.drops) = (false, true);
                }
            }
            let state = if done { SegmentState::Done } else { SegmentState::Listening };
            let text = words[..count.min(words.len())].join(" ") + ".";
            both.hear(&Segment { id: id as i32, state, text, ..Segment::default() });
            if dice.pick(100) < trouble.hands {
                hands += 1;
                both.hand("x");
            }
            if lost {
                both.cut(false);
            }
            both.wait(u64::from(dice.pick(300)));
            both.late(false);
            both.wait(u64::from(200 + dice.pick(600)));
        }
    }
    both.wait(5000);
    (both, hands)
}

fn compare(rounds: u32, app: App, trouble: Trouble) -> [Count; 2] {
    let mut counts = [Count::default(); 2];
    for seed in 0..rounds {
        let (both, hands) = run(seed.wrapping_mul(2_654_435_761), app, trouble);
        let ideal = both.ideal.input.text();
        counts[0].add(&both.old.input.text(), &ideal, hands);
        counts[1].add(&both.new.text(), &ideal, hands);
    }
    counts
}

const TROUBLES: [(&str, Trouble); 7] = [
    ("탈 없음", Trouble { slow: 0, lose: 0, hands: 0, late: 0 }),
    ("치기", Trouble { slow: 0, lose: 0, hands: 20, late: 0 }),
    ("느림", Trouble { slow: 30, lose: 0, hands: 0, late: 0 }),
    ("잃음", Trouble { slow: 0, lose: 30, hands: 0, late: 0 }),
    ("늦게 다시 염", Trouble { slow: 0, lose: 0, hands: 20, late: 50 }),
    ("치기와 잃음", Trouble { slow: 0, lose: 30, hands: 20, late: 0 }),
    ("모두", Trouble { slow: 30, lose: 30, hands: 20, late: 30 }),
];

/// 앱마다의 값을 표로 보려면 `-- --nocapture`로 돌린다.
#[test]
fn nothing_is_typed_twice_more_often_than_now() {
    for (name, trouble) in TROUBLES {
        for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs, App::Blind] {
            let [old, new] = compare(ROUNDS, app, trouble);
            println!("{name} {app:?}: 지금 {old:?}, 새 구현 {new:?}");
            assert!(new.twice <= old.twice, "{name} {app:?}");
            if app != App::Blind {
                assert!(new.same >= old.same && new.less <= old.less, "{name} {app:?}");
                // 읽을 수 있는 입력란에서는 아무것도 두 번 적히거나 빠지지 않는다.
                assert_eq!(new, Count { same: ROUNDS, ..Count::default() }, "{name} {app:?}");
            }
        }
    }
}

/// 사용자가 커서를 옮기거나, 글을 고르거나, 보내는 일을 섞는다. 이미 적은 말이 다시 적히거나, 우리가 적지 않은 글이 바뀌면 안 된다.
#[test]
fn the_user_may_move_select_and_send_at_any_time() {
    for (name, trouble) in TROUBLES {
        for lag in [0, 60] {
            LAG.set(lag);
            for seed in 0..ROUNDS {
                let mut dice = Dice(seed.wrapping_mul(2_654_435_761) ^ 7);
                let mut writer = Writer::new(App::Plain, AHEAD);
                writer.input.remember();
                let (mut sent, mut want, mut story) = (String::new(), String::new(), Vec::new());
                for word in WORDS.iter().copied().flatten() {
                    if dice.pick(100) < trouble.slow {
                        writer.input.silent = writer.input.now + u64::from(dice.pick(1500));
                    }
                    writer.drops = dice.pick(100) < trouble.lose;
                    want = format!("{want}{}{word}", if want.is_empty() { "" } else { " " });
                    writer.want(&want, if dice.pick(3) == 0 { 0 } else { word.len() });
                    if !writer.drops && trouble.lose > 0 {
                        writer.reopen();
                    }
                    writer.drops = false;
                    writer.wait(u64::from(dice.pick(600)));
                    if dice.pick(4) == 0 {
                        let user = [User::Move, User::Select, User::Send][dice.pick(3) as usize];
                        story.push((word, user));
                        if matches!(user, User::Send) {
                            sent += &writer.text();
                        }
                        writer.act(user, dice.pick(1000));
                    }
                }
                writer.wait(3000);
                writer.act(User::Move, 0);
                writer.wait(3000);
                let all = sent + "|" + &writer.text();
                let twice = WORDS.iter().copied().flatten().find(|word| all.matches(**word).count() > 1);
                assert_eq!(twice, None, "{name} {lag} {seed}: {all}\n{story:?}");
                assert!(!writer.input.harmed, "{name} {lag} {seed}: {all}\n{story:?}");
            }
            LAG.set(0);
        }
    }
}

const STORY: [&str; 5] = ["오늘", "오늘 저녘", "오늘 저녁에", "오늘 저녁에 봐", "오늘 저녁에 봐요."];

/// 앱이 읽기와 쓰기를 다르게 다뤄도 말한 글이 한 번 들어간다.
#[test]
fn apps_may_answer_in_their_own_way() {
    let tell = |app: App| {
        let mut writer = Writer::new(app, AHEAD);
        writer.input.remember();
        STORY.into_iter().for_each(|text| speak(&mut writer, text));
        writer.want(STORY[4], 0);
        writer.wait(6000);
        // 확정한 글을 바꾼다. 밑줄이 없어 골라서 바꿔야 한다.
        writer.want("오늘 점심에 봐요.", 0);
        writer.wait(6000);
        (writer.text(), writer.input.harmed)
    };
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        for habit in [Habit::None, Habit::Stubborn, Habit::Hyphens, Habit::Partial] {
            HABIT.set(habit);
            let text = if habit == Habit::Hyphens {
                "앞말 오늘-점심에-봐요."
            } else {
                "앞말 오늘 점심에 봐요."
            };
            assert_eq!(tell(app), (text.to_owned(), false), "{app:?} {habit:?}");
        }
        HABIT.set(Habit::None);
        for lag in [20, 60, 120, 300] {
            LAG.set(lag);
            assert_eq!(tell(app), ("앞말 오늘 점심에 봐요.".to_owned(), false), "{app:?} {lag}");
        }
        LAG.set(0);
        DEFERS.set(true);
        assert_eq!(tell(app), ("앞말 오늘 점심에 봐요.".to_owned(), false), "{app:?}");
        DEFERS.set(false);
    }
}

/// 사용자가 고른 글은 풀지도 덮지도 않는다.
#[test]
fn what_the_user_selected_is_left_alone() {
    for range in [0..2, 3..8, 6..8] {
        for silent in [false, true] {
            let mut writer = Writer::new(App::Plain, AHEAD);
            speak(&mut writer, "오늘 저녁");
            (writer.input.cursor, writer.input.chosen) = (range.end, Some(range.clone()));
            writer.patch.moved(true, writer.input.now);
            if silent {
                writer.input.silent = writer.input.now + 3000;
            }
            writer.want("오늘 저녁 일곱 시", 0);
            writer.wait(6000);
            assert_eq!((writer.text().as_str(), &writer.input.chosen), ("앞말 오늘 저녁", &Some(range.clone())));
            writer.input.touch(8);
            writer.patch.moved(false, writer.input.now);
            writer.wait(500);
            assert_eq!(writer.text(), "앞말 오늘 저녁 일곱 시");
        }
    }
}

/// 처음 적은 글을 읽어 보기 전에 보냈다.
#[test]
fn a_text_sent_at_once_does_not_come_back() {
    for reopens in [false, true] {
        let mut writer = Writer::new(App::Plain, "");
        writer.want("내일 봐요", 0);
        writer.input.clear();
        if reopens {
            writer.reopen();
        }
        writer.wait(3000);
        assert_eq!(writer.text(), "");
    }
}

/// 커서를 옮긴 뒤에 띄어쓰기가 바뀌어도 두고 온 말은 다시 적지 않는다.
#[test]
fn spaces_may_change_after_the_cursor_was_moved() {
    for (first, last) in [("오늘저녁에", "오늘 저녁에 봐요"), ("오늘 저녁에", "오늘저녁에 봐요")]
    {
        let mut writer = Writer::new(App::Plain, AHEAD);
        speak(&mut writer, first);
        writer.input.touch(0);
        speak(&mut writer, last);
        assert_eq!(writer.text(), format!(" 봐요앞말 {first}"));
    }
}

fn speak(writer: &mut Writer, text: &str) {
    writer.want(text, text.len());
    writer.wait(300);
}

/// #979. 첫 중간 결과가 들어간 뒤 입력란을 다시 여는 사이에 보낸 것이 버려졌다.
#[test]
fn a_partial_lost_while_the_field_is_reopened_is_written_again() {
    for app in [App::Plain, App::Restless, App::Paragraphs] {
        let mut writer = Writer::new(app, AHEAD);
        speak(&mut writer, "오늘");
        // 읽은 뒤에 보낸 것만 버려지고, 앱은 늦게 다시 연다.
        (writer.drops, writer.late) = (true, true);
        writer.want("오늘 저녁에", 0);
        assert!(!writer.drops, "it was sent");
        assert_eq!(writer.text(), "앞말 오늘", "{app:?}");
        writer.late = false;
        writer.reopen();
        // 늦게 반영하는 앱일 수 있어 잠깐 더 본 뒤에 다시 쓴다.
        writer.wait(600);
        assert_eq!(writer.text(), "앞말 오늘 저녁에", "{app:?}");
        speak(&mut writer, "오늘 저녁에 봐요.");
        assert_eq!(writer.text(), "앞말 오늘 저녁에 봐요.", "{app:?}");
    }
}

/// 앱이 늦게 답한다. 앞의 글이 들어갔는지 모르므로 처음부터 다시 적지 않는다.
#[test]
fn a_late_answer_does_not_start_the_text_again() {
    for lost in [false, true] {
        let mut writer = Writer::new(App::Plain, AHEAD);
        speak(&mut writer, "오늘");
        (writer.drops, writer.late) = (lost, true);
        writer.want("오늘 저녁에", 0);
        writer.input.silent = writer.input.now + 4000;
        writer.late = false;
        writer.reopen();
        // 낱말이 바뀌면 읽을 수 있을 때까지 기다리고, 이어지면 뒤만 더한다.
        speak(&mut writer, "오늘 점심에");
        assert_eq!(writer.text(), if lost { "앞말 오늘" } else { "앞말 오늘 저녁에" });
        writer.want("오늘 저녁에 봐요", 0);
        writer.wait(2000);
        assert_eq!(writer.text(), if lost { "앞말 오늘 봐요" } else { "앞말 오늘 저녁에 봐요" });
        writer.want("오늘 점심에 봐요.", 0);
        writer.wait(3000);
        assert_eq!(writer.text(), "앞말 오늘 점심에 봐요.");
    }
}

/// 보내서 비워진 칸에는 다음에 한 말만 들어간다.
#[test]
fn what_was_sent_does_not_come_back() {
    for app in [App::Plain, App::Messenger, App::Restless] {
        let mut writer = Writer::new(app, "");
        speak(&mut writer, "내일 봐요");
        writer.input.clear();
        writer.reopen();
        assert_eq!(writer.text(), "", "{app:?}");
        speak(&mut writer, "내일 봐요. 네");
        assert_eq!(writer.text(), ". 네", "{app:?}");
    }
}

#[test]
fn speech_goes_on_where_the_cursor_was_moved() {
    for at in [0, 5] {
        let mut writer = Writer::new(App::Plain, AHEAD);
        speak(&mut writer, "오늘 저녁");
        writer.input.touch(at);
        speak(&mut writer, "오늘 저녁 일곱 시");
        let whole: Vec<char> = "앞말 오늘 저녁".chars().collect();
        let [before, after] = [&whole[..at], &whole[at..]].map(|part| part.iter().collect::<String>());
        assert_eq!(writer.text(), format!("{before} 일곱 시{after}"));
    }
}

/// 글자 수를 제한하는 칸은 버려진 것처럼 보이지만 끝없이 다시 쓰지 않는다.
#[test]
fn a_field_that_takes_no_more_is_left_alone() {
    let mut writer = Writer::new(App::Plain, "");
    writer.input.limit = 3;
    speak(&mut writer, "가나다");
    writer.want("가나다라", 0);
    for _ in 0..10 {
        writer.reopen();
    }
    assert_eq!(writer.text(), "가나다");
    writer.wait(3000);
    assert_eq!((writer.text().as_str(), writer.due), ("가나다", None));
}

/// 답하지 않는 동안 더한 것 가운데 일부만 들어갔어도, 읽을 수 있게 되면 빠진 것만 채운다.
#[test]
fn pieces_lost_while_the_app_is_silent_are_filled_in() {
    for lost in 0..8 {
        let mut writer = Writer::new(App::Plain, AHEAD);
        speak(&mut writer, "하나");
        writer.input.silent = writer.input.now + 6000;
        let mut want = "하나".to_owned();
        for (at, word) in [" 둘", " 셋", " 넷"].into_iter().enumerate() {
            want += word;
            writer.want(&want, 0);
            writer.input.cut = lost & (1 << at) != 0;
            writer.wait(1600);
            if writer.input.cut {
                writer.input.cut = false;
                writer.reopen();
            }
        }
        writer.wait(3000);
        assert_eq!(writer.text(), "앞말 하나 둘 셋 넷", "{lost:03b}");
    }
}

/// 바꿀 글을 고른 뒤에 연결이 끊기면 고른 채 남는다. 다음에 넣는 글이 그것을 덮지 않는다.
#[test]
fn a_selection_that_was_left_is_not_overwritten() {
    for silent in [false, true] {
        let mut writer = Writer::new(App::Plain, AHEAD);
        writer.want("하나 둘", 0);
        writer.wait(300);
        (writer.drops, writer.late) = (true, true);
        writer.want("하나 셋", 0);
        assert!(writer.input.chosen.is_some(), "the word is left selected");
        writer.late = false;
        if silent {
            writer.input.silent = writer.input.now + 3000;
        }
        writer.reopen();
        writer.want(if silent { "하나 셋 넷" } else { "하나 둘" }, 0);
        writer.wait(5000);
        assert_eq!(writer.text(), if silent { "앞말 하나 셋 넷" } else { "앞말 하나 둘" });
        assert_eq!(writer.input.chosen, None);
    }
}
