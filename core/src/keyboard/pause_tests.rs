//! 마이크를 켠 채 쉬는 순서를 모두 이어 본다. 쉬고, 정리하고, 정리하는 도중에 말하고, 되돌려도 말한 글이 빠지거나 두 번 적히지 않아야 한다.

use std::fmt::Write as _;

use super::*;
use crate::polish;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// 한 구간을 다 말한다. 말하던 구간이 있으면 그것을 마친다.
    Say,
    /// 말하기 시작해 중간 결과만 보인다.
    Begin,
    /// 말없이 2초가 지난다.
    Pause,
    /// 맡긴 글의 답이 온다.
    Answer,
    /// 앞서 그만둔 물음의 답이 늦게 온다.
    Late,
    /// 글자를 하나 친다.
    Type,
    /// 커서를 처음부터 있던 글의 뒤로 옮긴다. 그 글을 보냈으면 맨 앞이다.
    Move,
    /// 앱의 보내기를 눌러 칸이 빈다.
    Send,
    /// 앱이 입력란을 다시 연다.
    Reopen,
    /// "되돌리기"를 누른다.
    Undo,
    /// "완료"를 누른다.
    Finish,
    /// 앱이 0.3초 동안 읽기에 답하지 않는다.
    Silent,
    /// 앱이 다음에 글을 바꿀 자리를 고르라는 말을 받자마자 2.5초 동안 답하지 않는다.
    Stall,
    /// 글이 바뀔 때마다 입력란을 다시 여는 앱이, 쉴 때까지 다시 열지 않는다.
    Lag,
}

const ACTS: [Act; 14] = [
    Act::Say,
    Act::Begin,
    Act::Pause,
    Act::Answer,
    Act::Late,
    Act::Type,
    Act::Move,
    Act::Send,
    Act::Reopen,
    Act::Undo,
    Act::Finish,
    Act::Silent,
    Act::Stall,
    Act::Lag,
];

/// 구간마다 다른 말. 센 수가 말한 수와 다르면 빠졌거나 두 번 적힌 것이다.
const WORDS: [&str; 6] = ["가방", "나무", "다리", "라면", "마늘", "바지"];

/// 두 구간을 말하고 쉬어, 말한 글 전체를 물은 채다.
const START: [Act; 3] = [Act::Say, Act::Say, Act::Pause];

const BEFORE_TEXT: &str = "메모 ";

/// 문장이 둘보다 많으면 줄을 나눈 답.
fn reply(asked: &str) -> Answer {
    let tasks: Vec<&str> = asked.split(['.', '\n']).map(str::trim).filter(|task| !task.is_empty()).collect();
    if tasks.len() < 2 || asked.contains("- ") {
        return Answer::Same;
    }
    Answer::Tidied(tasks.iter().map(|task| format!("- {task}")).collect::<Vec<_>>().join("\n"))
}

/// 한 순서를 마친 결과.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Outcome {
    /// 말했는데 입력란에도 보낸 글에도 없다.
    lost: bool,
    twice: bool,
    /// 앞에 있던 글이나 손으로 친 글자가 달라졌다.
    harmed: bool,
    /// 중간 결과만 남고 최종 글이 들어가지 않았다.
    partial: bool,
    /// 되돌린 뒤에 그 받아쓰기에서 다시 정리했다.
    again: bool,
    /// 마이크를 켠 채 정리했다.
    paused: bool,
}

impl Outcome {
    fn bits(self) -> u8 {
        [self.lost, self.twice, self.harmed, self.partial, self.again, self.paused]
            .iter()
            .rev()
            .fold(0, |bits, bad| bits * 2 + u8::from(*bad))
    }
}

struct Pause {
    keyboard: Keyboard,
    /// 다 말한 구간의 수와, 지금 말하는 중인지 여부.
    said: usize,
    speaking: bool,
    letters: usize,
    /// 지금까지 맡긴 것. 그만둔 물음의 답은 늦게 올 수 있다.
    asked: Vec<(u64, String)>,
    sent: String,
    undone: bool,
    outcome: Outcome,
}

impl Pause {
    fn new(app: App) -> Self {
        let mut keyboard = Keyboard::new(app, FIELD, true, (BEFORE_TEXT, ""));
        keyboard.pauses = std::env::var_os("NO_PAUSE").is_none();
        let (asked, sent) = (Vec::new(), String::new());
        Self { keyboard, said: 0, speaking: false, letters: 0, asked, sent, undone: false, outcome: Outcome::default() }
    }

    fn hear(&mut self, states: &[SegmentState]) {
        let id = i32::try_from(self.said).expect("few segments");
        self.keyboard.next = self.keyboard.next.max(id + 1);
        for state in states {
            let word = WORDS[self.said];
            let text = if *state == SegmentState::Done { format!("{word} 사기.") } else { word.to_owned() };
            let language = Some("ko".to_owned());
            self.keyboard.hear(&Segment { id, state: *state, text, language, ..Segment::default() });
            self.keyboard.tidy();
            self.keyboard.wait(100);
        }
    }

    fn finish_segment(&mut self) {
        if self.speaking {
            self.hear(&[SegmentState::Queued, SegmentState::Done]);
            (self.said, self.speaking) = (self.said + 1, false);
        }
    }

    /// 할 수 없는 일이면 `false`.
    fn act(&mut self, act: Act) -> bool {
        let lines = self.keyboard.input.text.iter().filter(|c| **c == '\n').count();
        let keyboard = &mut self.keyboard;
        match act {
            Act::Say if self.speaking => self.finish_segment(),
            Act::Say | Act::Begin if keyboard.listening && !self.speaking && self.said < WORDS.len() => {
                self.speaking = true;
                self.hear(&[SegmentState::Listening]);
                if act == Act::Say {
                    self.finish_segment();
                }
            }
            Act::Pause => {
                keyboard.late = false;
                keyboard.settle_down();
                keyboard.tidy();
                keyboard.wait(2000);
            }
            Act::Answer => {
                let Some((number, asked)) = keyboard.question.clone() else { return false };
                keyboard.answer(number, reply(&asked));
            }
            Act::Late => {
                let open = keyboard.question.as_ref().map(|(number, _)| *number);
                let Some((number, asked)) = self.asked.iter().rfind(|(number, _)| Some(*number) != open).cloned()
                else {
                    return false;
                };
                keyboard.answer(number, reply(&asked));
            }
            Act::Type => {
                keyboard.tidying.forget();
                keyboard.hand("퓁", Hand::Commit);
                keyboard.tidy();
                self.letters += 1;
            }
            Act::Move => {
                keyboard.touch();
                // 낱말의 가운데로 옮기면 그 말을 세지 못한다.
                let there = keyboard.input.text().starts_with(BEFORE_TEXT);
                keyboard.input.touch(if there { BEFORE_TEXT.chars().count() } else { 0 });
                keyboard.wait(300);
            }
            Act::Send if !keyboard.input.text.is_empty() => {
                self.sent += &keyboard.input.clear();
                self.sent.push('|');
                // 보낸 뒤에 말한 것은 새 글이다.
                self.undone = false;
                self.keyboard.wait(100);
            }
            Act::Reopen => {
                keyboard.input.updates.clear();
                keyboard.input.loosen();
                keyboard.reopen();
                keyboard.tidy();
            }
            Act::Undo => {
                if keyboard.untidy().is_none() {
                    return false;
                }
                keyboard.tidy();
                self.undone = true;
            }
            Act::Finish if keyboard.listening => {
                keyboard.listening = false;
                self.finish_segment();
                self.keyboard.tidy();
            }
            Act::Silent => keyboard.input.silent = keyboard.input.now + 300,
            Act::Stall => keyboard.input.stalls = 2500,
            Act::Lag if keyboard.input.app == App::Restless => keyboard.late = true,
            _ => return false,
        }
        if let Some(asked) = self.keyboard.question.clone().filter(|asked| !self.asked.contains(asked)) {
            self.asked.push(asked);
        }
        let more = self.keyboard.input.text.iter().filter(|c| **c == '\n').count() > lines;
        self.outcome.again |= more && self.undone && act != Act::Undo;
        self.outcome.paused |= more && self.keyboard.listening;
        true
    }

    fn end(mut self) -> (Outcome, String) {
        // 말을 마치고 답을 모두 받는다.
        self.act(Act::Pause);
        for act in [Act::Finish, Act::Answer, Act::Answer, Act::Pause, Act::Pause] {
            self.act(act);
        }
        let text = format!("{}{}", self.sent, self.keyboard.input.text());
        let count = |part: &str| text.matches(part).count();
        for word in &WORDS[..self.said] {
            self.outcome.lost |= count(word) == 0;
            self.outcome.twice |= count(word) > 1;
            self.outcome.partial |= count(word) > 0 && count(&format!("{word} 사기")) == 0;
        }
        self.outcome.harmed = count("메모") != 1 || count("퓁") != self.letters;
        (self.outcome, text)
    }
}

/// 순서마다 결과를 적는다. 두 판의 출력을 견주면 새로 나빠진 순서를 알 수 있다.
#[test]
#[ignore = "counts every order"]
fn every_order_with_a_pause() {
    let length = std::env::var("LENGTH").ok().and_then(|text| text.parse().ok()).unwrap_or(5);
    // 쉬며 정리한 뒤부터 셀지 여부. 바탕에서는 할 수 없는 일이므로 못 해도 이어 간다.
    let starts = std::env::var_os("STARTS").is_some();
    let only = std::env::var("APP").ok();
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs, App::Blind] {
        if only.as_ref().is_some_and(|only| !only.contains(&format!("{app:?}"))) {
            continue;
        }
        let (mut bits, mut counts, mut first) = (String::new(), [0_u32; 6], [const { None }; 6]);
        let mut order = vec![0; length];
        loop {
            let mut pause = Pause::new(app);
            for act in START.into_iter().chain([Act::Answer]).filter(|_| starts) {
                pause.act(act);
            }
            let mut stopped = None;
            for (at, act) in order.iter().enumerate() {
                // 바탕에서는 쉴 때 온 답과 그것을 되돌리는 일이 없으므로 하지 않은 것으로 본다.
                let skips = starts && matches!(ACTS[*act], Act::Answer | Act::Late | Act::Undo);
                if !pause.act(ACTS[*act]) && !skips {
                    stopped = Some(at);
                    break;
                }
            }
            if stopped.is_none() {
                let (outcome, text) = pause.end();
                let _ = write!(
                    bits,
                    "{} {:02x},",
                    order.iter().fold(String::new(), |all, at| all + &format!("{at:x}")),
                    outcome.bits()
                );
                for (at, count) in counts.iter_mut().enumerate().filter(|(at, _)| outcome.bits() >> at & 1 == 1) {
                    *count += 1;
                    first[at].get_or_insert_with(|| {
                        format!("{:?} {text:?}", order.iter().map(|at| ACTS[*at]).collect::<Vec<_>>())
                    });
                }
            }
            // 할 수 없는 일이 있으면 그 뒤만 다른 순서는 건너뛴다.
            let last = stopped.unwrap_or(length - 1);
            order[last + 1..].fill(ACTS.len() - 1);
            let Some(at) = (0..length).rev().find(|at| order[*at] + 1 < ACTS.len()) else { break };
            order[at] += 1;
            order[at + 1..].fill(0);
        }
        let all = bits.matches(',').count();
        println!("{app:?} | {all} | lost, twice, harmed, partial, again, paused {counts:?}");
        for (name, first) in ["lost", "twice", "harmed", "partial", "again", "paused"].iter().zip(first) {
            if let Some(first) = first {
                println!("   {name}: {first}");
            }
        }
        println!("BITS {app:?} {bits}");
    }
}

/// 마이크를 켠 채 쉬어 가며 말하는 받아쓰기.
struct Talk {
    keyboard: Keyboard,
    id: i32,
}

impl Talk {
    fn new(before: &str) -> Self {
        Self::on(App::Plain, before)
    }

    fn on(app: App, before: &str) -> Self {
        let mut keyboard = Keyboard::new(app, FIELD, true, (before, ""));
        keyboard.pauses = true;
        Self { keyboard, id: 0 }
    }

    /// 한 구간을 말하고 `rest`만큼 쉰다.
    fn say(&mut self, text: &str, rest: u64) {
        self.keyboard.next = self.id + 1;
        for state in [SegmentState::Listening, SegmentState::Queued, SegmentState::Done] {
            let language = Some("ko".to_owned());
            self.keyboard.hear(&Segment { id: self.id, state, text: text.to_owned(), language, ..Segment::default() });
            self.keyboard.tidy();
        }
        self.id += 1;
        self.keyboard.wait(rest);
    }

    fn asked(&self) -> Option<&str> {
        self.keyboard.question.as_ref().map(|(_, text)| text.as_str())
    }

    fn answer(&mut self, answer: Answer) {
        let (number, _) = self.keyboard.question.clone().expect("something is asked");
        self.keyboard.answer(number, answer);
    }

    fn tidied(&mut self, text: &str) {
        self.answer(Answer::Tidied(text.to_owned()));
    }

    fn finish(&mut self) {
        self.keyboard.listening = false;
        self.keyboard.tidy();
    }

    fn text(&self) -> String {
        assert_eq!(self.keyboard.broken, None);
        self.keyboard.input.text()
    }
}

const LIST: &str = "내일 할 일:\n- 보고서 마무리\n- 회의실 예약\n- 메일 보내기";

/// 할 일 셋을 쉬어 가며 말한 받아쓰기. 셋을 모두 묻고 답을 기다린다.
fn three_tasks() -> Talk {
    three_tasks_on(App::Plain)
}

fn three_tasks_on(app: App) -> Talk {
    let mut talk = Talk::on(app, "");
    for (text, whole) in [
        ("내일 할 일은 보고서 마무리.", "내일 할 일은 보고서 마무리."),
        ("회의실 예약.", "내일 할 일은 보고서 마무리. 회의실 예약."),
        ("메일 보내기.", "내일 할 일은 보고서 마무리. 회의실 예약. 메일 보내기."),
    ] {
        talk.say(text, 2000);
        assert_eq!(talk.asked(), Some(whole));
        if text != "메일 보내기." {
            talk.answer(Answer::Same);
        }
    }
    talk
}

#[test]
fn tasks_become_a_list_while_the_microphone_is_on() {
    let mut talk = three_tasks();
    talk.tidied(LIST);
    assert_eq!(talk.text(), LIST);
    // 넷째는 목록의 아래 줄에 적히고, 다시 쉬면 말한 그대로의 글 전체를 묻는다.
    talk.say("운동 가기.", 2000);
    assert_eq!(talk.text(), format!("{LIST}\n운동 가기"));
    assert_eq!(talk.asked(), Some("내일 할 일은 보고서 마무리. 회의실 예약. 메일 보내기. 운동 가기."));
    talk.tidied(&format!("{LIST}\n- 운동 가기"));
    talk.finish();
    // 같은 글을 끝난 뒤에 다시 묻지 않는다.
    assert_eq!((talk.asked(), talk.text()), (None, format!("{LIST}\n- 운동 가기")));
    talk.keyboard.untidy();
    assert_eq!(talk.text(), "내일 할 일은 보고서 마무리. 회의실 예약. 메일 보내기. 운동 가기");
}

#[test]
fn an_answer_is_dropped_when_more_is_spoken() {
    let mut talk = three_tasks();
    let (number, _) = talk.keyboard.question.clone().unwrap();
    talk.say("운동 가기.", 100);
    assert_ne!(talk.keyboard.question.as_ref().map(|(number, _)| *number), Some(number));
    talk.keyboard.answer(number, Answer::Tidied(LIST.to_owned()));
    assert_eq!(talk.text(), "내일 할 일은 보고서 마무리. 회의실 예약. 메일 보내기. 운동 가기");
    talk.keyboard.wait(2000);
    talk.tidied(&format!("{LIST}\n- 운동 가기"));
    assert_eq!(talk.text(), format!("{LIST}\n- 운동 가기"));
}

#[test]
fn nothing_is_arranged_again_after_it_is_taken_back() {
    let mut talk = three_tasks();
    talk.tidied(LIST);
    let said = "내일 할 일은 보고서 마무리. 회의실 예약. 메일 보내기";
    assert_eq!(talk.keyboard.untidy().as_deref(), Some(said));
    talk.say("운동 가기.", 4000);
    assert_eq!((talk.asked(), talk.text()), (None, format!("{said}. 운동 가기")));
    talk.finish();
    talk.keyboard.wait(4000);
    assert_eq!((talk.asked(), talk.text()), (None, format!("{said}. 운동 가기")));
}

#[test]
fn a_doubtful_answer_waits_for_the_end() {
    let said = ["은행에 가 줘.", "은행은 닫았겠다.", "우체국에 가 줘."];
    let doubtful = || {
        Answer::Unsure(polish::Unsure {
            text: "우체국에 가 줘.".to_owned(), dropped: "은행에 가 줘".to_owned()
        })
    };
    for goes_on in [false, true] {
        let mut talk = Talk::new("");
        for text in said {
            talk.say(text, 2000);
            if text != said[2] && talk.asked().is_some() {
                talk.answer(Answer::Same);
            }
        }
        talk.answer(doubtful());
        assert_eq!(talk.text(), "은행에 가 줘. 은행은 닫았겠다. 우체국에 가 줘");
        if goes_on {
            // 뺀 말을 다시 꺼냈으므로 받아 둔 답은 쓰지 않는다.
            talk.say("은행은 내일 갈게.", 2000);
            assert_eq!(talk.asked(), Some("은행에 가 줘. 은행은 닫았겠다. 우체국에 가 줘. 은행은 내일 갈게."));
            talk.answer(Answer::Refused);
            talk.finish();
            assert_eq!(talk.text(), "은행에 가 줘. 은행은 닫았겠다. 우체국에 가 줘. 은행은 내일 갈게");
        } else {
            talk.finish();
            assert_eq!((talk.asked(), talk.text()), (None, "우체국에 가 줘".to_owned()));
        }
    }
}

#[test]
fn what_was_arranged_stays_when_the_next_answer_is_refused() {
    let mut talk = three_tasks();
    talk.tidied(LIST);
    talk.say("운동 가기.", 2000);
    talk.answer(Answer::Refused);
    talk.finish();
    assert_eq!((talk.asked(), talk.text()), (None, format!("{LIST}\n운동 가기")));
}

#[test]
fn words_that_are_not_finished_are_not_asked() {
    let mut talk = Talk::new("");
    for text in ["마감은 이십일입니다.", "마감은 우리가."] {
        talk.say(text, 2000);
        // 그 문장만 다듬는 물음은 전과 같다.
        if talk.asked() == Some(text) {
            talk.answer(Answer::Same);
            talk.keyboard.wait(2000);
        }
    }
    assert_eq!(talk.asked(), None);
    talk.say("다시 정할게요.", 3000);
    assert_eq!(talk.asked(), Some("마감은 이십일입니다. 마감은 우리가 다시 정할게요."));
    // 마지막에 한 말을 뺀 답은 끝날 때까지 넣지 않는다.
    talk.tidied("마감은 이십일입니다.");
    assert_eq!(talk.text(), "마감은 이십일입니다. 마감은 우리가 다시 정할게요");
    talk.finish();
    assert_eq!(talk.text(), "마감은 이십일입니다");
}

#[test]
fn only_the_later_part_of_a_long_text_is_asked() {
    let mut talk = Talk::new("메모 ");
    let mut said = Vec::new();
    let mut asked = Vec::new();
    for at in 0..14 {
        said.push(format!("{at}번 창고에 있는 상자를 모두 사무실로 옮겨 주세요."));
        talk.say(&said[at], 2000);
        if let Some(text) = talk.asked().map(str::to_owned) {
            asked.push(text.chars().count());
            talk.tidied(&text.replace("모두 ", ""));
        }
    }
    assert!(asked.iter().all(|count| *count <= 250) && asked.windows(2).any(|pair| pair[1] < pair[0]), "{asked:?}");
    let expected = format!("메모 {}", said.join(" ").replace("모두 ", ""));
    assert_eq!(talk.text(), expected.trim_end_matches('.'));
    talk.finish();
    talk.keyboard.untidy();
    assert_eq!(talk.text(), format!("메모 {}", said.join(" ")).trim_end_matches('.'));
}

/// 바꿀 글을 고르라는 말을 받자마자 앱이 멈춰도, 이어 말한 글이 고른 글을 덮지 않는다. 되돌릴 때도 같다.
#[test]
fn what_is_said_while_the_app_is_stuck_does_not_replace_the_chosen_text() {
    for app in [App::Plain, App::Restless] {
        for undoes in [false, true] {
            for rest in [100, 3000] {
                let mut talk = three_tasks_on(app);
                if undoes {
                    talk.tidied(LIST);
                    talk.keyboard.wait(100);
                }
                talk.keyboard.input.stalls = 2500;
                if undoes {
                    talk.keyboard.untidy();
                    talk.keyboard.tidy();
                } else {
                    talk.tidied(LIST);
                }
                talk.say("운동 가기.", rest);
                talk.keyboard.wait(3000);
                talk.finish();
                talk.keyboard.wait(3000);
                let text = talk.keyboard.input.text();
                for word in ["보고서 마무리", "회의실 예약", "메일 보내기", "운동 가기"] {
                    assert_eq!(text.matches(word).count(), 1, "{app:?} {undoes} {rest}: {text:?}");
                }
            }
        }
    }
}

/// 정리한 글을 넣은 뒤 앱이 입력란을 다시 열기 전에 이어 말해도, 그 구간의 글이 끝까지 들어간다.
#[test]
fn what_is_said_before_the_field_opens_again_is_kept() {
    for undoes in [false, true] {
        // 몇 번째 결과까지 다시 열리기 전에 오는지.
        for early in 1..=3 {
            let mut talk = three_tasks_on(App::Restless);
            if undoes {
                talk.tidied(LIST);
                talk.keyboard.wait(100);
            }
            talk.keyboard.late = true;
            if undoes {
                talk.keyboard.untidy();
                talk.keyboard.tidy();
            } else {
                talk.tidied(LIST);
            }
            talk.keyboard.next = talk.id + 1;
            for (at, state) in
                [SegmentState::Listening, SegmentState::Queued, SegmentState::Done].into_iter().enumerate()
            {
                if at == early {
                    talk.keyboard.late = false;
                    talk.keyboard.settle_down();
                    talk.keyboard.tidy();
                }
                let language = Some("ko".to_owned());
                let text = "운동 가기.".to_owned();
                talk.keyboard.hear(&Segment { id: talk.id, state, text, language, ..Segment::default() });
                talk.keyboard.tidy();
                talk.keyboard.wait(50);
            }
            talk.keyboard.late = false;
            talk.keyboard.settle_down();
            talk.keyboard.tidy();
            talk.keyboard.wait(3000);
            let text = talk.keyboard.input.text();
            for word in ["보고서 마무리", "회의실 예약", "메일 보내기", "운동 가기"] {
                assert_eq!(text.matches(word).count(), 1, "{undoes} {early}: {text:?}");
            }
        }
    }
}

/// 정리한 글이 들어갔는지 기다리는 동안 이어 말한 것은, 그사이에 무엇을 해도 없어지지 않는다.
#[test]
fn what_waits_for_the_arranged_text_is_not_forgotten() {
    #[derive(Clone, Copy, Debug)]
    enum Then {
        /// 말을 마치고 마이크를 다시 눌러 이어 말한다.
        Again,
        /// 말하는 도중이나 마친 뒤에 키보드가 닫힌다.
        Close,
        CloseAfterEnd,
        Letter,
        Erase,
    }
    for app in [App::Plain, App::Restless] {
        for then in [Then::Again, Then::Close, Then::CloseAfterEnd, Then::Letter, Then::Erase] {
            for wait in [0, 500, 2500] {
                let mut talk = three_tasks_on(app);
                talk.keyboard.input.stalls = 2500;
                talk.tidied(LIST);
                talk.say("운동 가기.", wait);
                let keyboard = &mut talk.keyboard;
                match then {
                    Then::Again => {
                        talk.finish();
                        talk.keyboard.start();
                        talk.say("약국 가기.", 3000);
                    }
                    Then::Close | Then::CloseAfterEnd => {
                        keyboard.listening = matches!(then, Then::Close);
                        keyboard.tidy();
                        keyboard.part();
                    }
                    Then::Letter => keyboard.hand("퓁", Hand::Commit),
                    Then::Erase => keyboard.hand("", Hand::Erase),
                }
                if !talk.keyboard.closed {
                    talk.keyboard.wait(3000);
                }
                let text = talk.keyboard.input.text();
                // 지우기 키는 마지막 글자를 지울 수 있다.
                let words = ["보고서 마무리", "회의실 예약", "메일 보내기", "운동 가", "약국 가기"];
                let count = if matches!(then, Then::Again) { words.len() } else { words.len() - 1 };
                for word in &words[..count] {
                    assert!(text.contains(word), "{app:?} {then:?} {wait}: {text:?}");
                }
            }
        }
    }
}

/// 답이 오지 않거나 실패해도 쉬는 동안 같은 글을 되풀이해 묻지 않고, 말이 끝나면 한 번 더 묻는다.
#[test]
fn a_question_without_an_answer_is_asked_once_more_at_the_end() {
    for missing in [false, true] {
        let mut talk = three_tasks();
        talk.keyboard.doubts = false;
        let first = talk.keyboard.question.clone().unwrap().0;
        if missing {
            talk.answer(Answer::Missing);
        }
        talk.keyboard.wait(60_000);
        assert_eq!(talk.asked(), None, "{missing}");
        talk.finish();
        let second = talk.keyboard.question.clone().expect("it is asked again").0;
        assert_eq!(second, first + 1);
        if missing {
            talk.tidied(LIST);
            assert_eq!(talk.text(), LIST);
        }
        talk.keyboard.wait(60_000);
        assert_eq!((talk.asked(), talk.keyboard.tidying.arranges()), (None, false));
        assert_eq!(talk.keyboard.tidying.counts().asked, second);
    }
}

/// 앱이 늦어 넣지 못한 답은 말이 끝난 뒤에 넣는다.
#[test]
fn an_answer_the_app_was_too_slow_for_is_put_at_the_end() {
    let mut talk = three_tasks();
    talk.keyboard.input.silent = talk.keyboard.input.now + 400;
    talk.tidied(LIST);
    talk.keyboard.wait(3000);
    let said = "내일 할 일은 보고서 마무리. 회의실 예약. 메일 보내기";
    assert_eq!((talk.asked(), talk.text()), (None, said.to_owned()));
    talk.finish();
    assert_eq!(talk.text(), LIST);
}

/// 글 전체의 답이 막혀도, 문장에 받아 둔 확신할 수 없는 답은 말이 끝난 뒤에 넣는다.
#[test]
fn a_doubtful_sentence_is_put_at_the_end_when_the_whole_is_refused() {
    let mut talk = Talk::new("");
    talk.say("오늘은 바빠.", 3000);
    let second = "음 은행에 가 줘. 은행은 닫았겠다. 우체국에 가 줘.";
    talk.say(second, 100);
    assert_eq!(talk.asked(), Some(second));
    talk.answer(Answer::Unsure(polish::Unsure {
        text: "우체국에 가 줘.".to_owned(),
        dropped: "은행에 가 줘".to_owned(),
    }));
    talk.keyboard.wait(3000);
    assert_eq!(talk.asked(), Some(format!("오늘은 바빠. {second}").as_str()));
    talk.answer(Answer::Refused);
    talk.finish();
    talk.keyboard.wait(100);
    assert_eq!(talk.text(), "오늘은 바빠. 우체국에 가 줘");
}

/// 자주 쓰는 글을 부른 뒤에 말한 것은 정리한 글이 아니다.
#[test]
fn speech_after_a_called_phrase_is_not_arranged() {
    let mut typing = Typing::new("", FIELD, 0).tidy(false);
    let hear = |id, text: &str| Segment { id, state: SegmentState::Done, text: text.to_owned(), ..Segment::default() };
    typing.call(&hear(0, "우리 집 주소.")).expect("it is called");
    typing.inserted("한빛시 가온로 12");
    typing.go_on();
    typing.update(&hear(1, "여기로 와 주세요."));
    assert_eq!((typing.untidy(), typing.typed()), (None, " 여기로 와 주세요"));
}

/// 길어져 뒷부분만 물을 때도 앞에 글이 있으므로 "그리고"를 남긴다.
#[test]
fn a_link_to_the_part_before_stays_in_a_long_text() {
    let mut talk = Talk::new("");
    for at in 0..8 {
        talk.say(&format!("{at}번 창고에 있는 상자를 모두 사무실로 옮겨 주세요."), 3000);
        if talk.asked().is_some() {
            talk.answer(Answer::Same);
        }
    }
    talk.say("그리고 저녁에는 다 같이 밥 먹으러 가자.", 100);
    if talk.asked().is_some() {
        talk.answer(Answer::Same);
    }
    talk.keyboard.wait(3000);
    let asked = talk.asked().expect("the later part is asked").to_owned();
    assert!(asked.ends_with("그리고 저녁에는 다 같이 밥 먹으러 가자.") && asked.chars().count() < 100, "{asked}");
    talk.tidied(&asked.replace("그리고 ", ""));
    assert!(talk.text().ends_with("그리고 저녁에는 다 같이 밥 먹으러 가자"), "{:?}", talk.text());
}

/// 짧은 순서는 늘 모두 본다. 긴 순서와 앱이 답하지 않는 순서는 [`every_order_with_a_pause`]가 센다. 말하는 도중에 보낼 때 답하지 않으면 쉴 때
/// 정리하지 않아도 두 번 적힌다.
#[test]
fn words_are_written_once_in_every_short_order() {
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs] {
        for order in 0..(ACTS.len() - 3).pow(3) {
            let count = ACTS.len() - 3;
            let acts = [order / count / count, order / count % count, order % count].map(|at| ACTS[at]);
            // 목록이 될 만큼 먼저 말한다.
            let mut pause = Pause::new(app);
            let ran = START.into_iter().chain(acts).all(|act| pause.act(act));
            if ran {
                let broken = pause.keyboard.broken.clone();
                let (outcome, text) = pause.end();
                let bad = outcome.lost || outcome.twice || outcome.harmed || outcome.again;
                assert!(!bad && broken.is_none(), "{app:?} {acts:?} {outcome:?} {broken:?} {text:?}");
            }
        }
    }
}

/// 환경 변수 `ORDER`의 일을 차례로 하며 입력란을 출력한다. 예: `Plain Stall,Undo,Say`
#[test]
#[ignore = "prints one order"]
fn one_order() {
    let order = std::env::var("ORDER").expect("ORDER is set");
    for line in order.split(';') {
        let (app, acts) = line.split_once(' ').expect("an app and its acts");
        for pauses in [false, true] {
            let app = [App::Plain, App::Restless, App::Messenger, App::Paragraphs]
                .into_iter()
                .find(|a| format!("{a:?}") == app);
            let mut pause = Pause::new(app.expect("a known app"));
            pause.keyboard.pauses = pauses;
            println!("== {line} {pauses}");
            for act in START.into_iter().chain([Act::Answer]) {
                pause.act(act);
            }
            for name in acts.split(',') {
                let act = ACTS.into_iter().find(|act| format!("{act:?}") == name).expect("a known act");
                let did = pause.act(act);
                let k = &pause.keyboard;
                println!(
                    "{name} {did}: {:?} chosen={:?} typed={:?} composed={:?} stale={} holds={:?} silent={}",
                    k.input.text(),
                    k.input.chosen,
                    k.typing.typed(),
                    k.typing.composed(),
                    k.stale,
                    k.holds,
                    k.input.silent > k.input.now
                );
            }
            println!("끝 {:?}", pause.end());
        }
    }
}
