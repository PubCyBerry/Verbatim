//! 뺀 말을 알리는지 본다. 할 일이 빠진 글이 입력란에 있거나 나갔는데 한 번도 알리지 않은 순서가 없어야 한다.

use super::*;
use crate::polish::Unsure;

/// 하는 일. 처음에는 늘 말한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Say,
    Answer,
    /// 글자를 하나 친다.
    Type,
    /// 앱의 보내기를 눌러 칸이 빈다.
    Send,
    /// "완료"를 누른다.
    Finish,
    /// 키보드를 닫는다.
    Close,
    /// 화면을 돌린다.
    Turn,
    /// 말없이 1.5초가 지난다.
    Wait,
}

const ACTS: [Act; 8] = [Act::Say, Act::Answer, Act::Type, Act::Send, Act::Finish, Act::Close, Act::Turn, Act::Wait];

/// 거둔 곳과 새로 정한 곳. 둘째 말에는 거둔 것이 없다.
pub(super) const PLACES: [Option<(&str, &str)>; 3] = [Some(("은행", "우체국")), None, Some(("서점", "약국"))];

pub(super) fn spoken(at: usize) -> String {
    match PLACES[at % PLACES.len()] {
        Some((old, new)) => format!("음 {old}에 가 줘. {old}은 닫았겠다. {new}에 가 줘."),
        None => "음 내일은 집에 있을 거야.".to_owned(),
    }
}

/// 거둔 말을 뺀 답.
pub(super) fn reply(asked: &str) -> Answer {
    let (mut text, mut dropped) = (asked.replace("음 내일은", "내일은"), Vec::new());
    for (old, new) in PLACES.into_iter().flatten() {
        let gone = format!("{old}에 가 줘. {old}은 닫았겠다");
        if text.contains(&format!("{gone}. {new}")) {
            text = text.replace(&format!("음 {gone}. "), "").replace(&format!("{gone}. "), "");
            dropped.push(gone);
        }
    }
    match dropped.is_empty() {
        true if text == asked => Answer::Same,
        true => Answer::Tidied(text),
        false => Answer::Unsure(Unsure { text, dropped: dropped.join(" ") }),
    }
}

struct Watch {
    keyboard: Keyboard,
    said: usize,
    /// 지금까지 알린 말.
    told: String,
    /// "완료" 뒤에 글이 바뀌면 입력란을 늦게 다시 여는 앱인지 여부.
    late: bool,
}

impl Watch {
    /// 앱의 `tell_dropped`와 같다. 듣거나 전사하는 동안과, 손을 댄 뒤에는 알리지 않는다.
    fn tell(&mut self) {
        let keyboard = &self.keyboard;
        if !keyboard.listening && keyboard.pending.is_empty() && !keyboard.stale && !keyboard.closed {
            // 앱의 `told_about`과 같다.
            let unsure = keyboard.unsure.as_ref().filter(|_| !keyboard.called);
            let put = unsure.and_then(|(swap, held)| keyboard.typing.putting(&swap.from, &swap.to, *held));
            self.told += &keyboard.tidying.dropped(put.as_ref().unwrap_or(&keyboard.typing)).unwrap_or_default();
        }
    }

    /// `text`에서 빠졌는데 알리지 않은 말이 있는지 여부.
    fn hides(&self, text: &str) -> bool {
        let places = PLACES.into_iter().take(self.said).flatten();
        places.into_iter().any(|(old, new)| text.contains(new) && !text.contains(old) && !self.told.contains(old))
    }

    fn act(&mut self, act: Act) -> Result<(), &'static str> {
        let keyboard = &mut self.keyboard;
        match act {
            Act::Say if keyboard.listening && self.said < PLACES.len() => {
                let id = keyboard.next;
                keyboard.next += 1;
                for state in [SegmentState::Listening, SegmentState::Queued, SegmentState::Done] {
                    let text = spoken(self.said);
                    keyboard.hear(&Segment { id, state, text, language: Some("ko".to_owned()), ..Segment::default() });
                    keyboard.tidy();
                    keyboard.wait(100);
                }
                self.said += 1;
            }
            Act::Answer => {
                let Some((number, asked)) = keyboard.question.clone() else { return Err("nothing is asked") };
                keyboard.answer(number, reply(&asked));
            }
            Act::Type => {
                keyboard.tidying.forget();
                keyboard.voice = false;
                keyboard.hand("퓁", Hand::Commit);
                keyboard.tidy();
            }
            Act::Send if !keyboard.input.text.is_empty() => {
                let sent = keyboard.input.clear();
                keyboard.wait(100);
                if self.hides(&sent) {
                    return Err("it is sent");
                }
            }
            Act::Finish if keyboard.listening => {
                (keyboard.listening, keyboard.late) = (false, self.late);
                keyboard.tidy();
            }
            Act::Turn => {
                keyboard.late = false;
                keyboard.close(false);
                keyboard.wait(100);
                if !keyboard.turn() {
                    let text = keyboard.input.text();
                    return Err(if self.hides(&text) { "it stays" } else { "it stops" });
                }
                keyboard.tidy();
            }
            Act::Wait => {
                keyboard.late = false;
                keyboard.settle_down();
                keyboard.tidy();
                keyboard.wait(1500);
                keyboard.late = self.late && !keyboard.listening;
            }
            Act::Close => {
                let text = keyboard.input.text();
                return Err(if self.hides(&text) { "it is closed" } else { "the end" });
            }
            _ => return Err("nothing to do"),
        }
        self.tell();
        Ok(())
    }
}

/// 할 일이 빠진 것을 알리지 않은 순서와, 뺀 말을 알린 순서의 수.
fn watch(app: App, late: bool, length: usize) -> (Vec<String>, usize) {
    let (mut hidden, mut told) = (Vec::new(), 0);
    let mut order = vec![0; length];
    loop {
        let mut watch =
            Watch { keyboard: Keyboard::new(app, FIELD, true, ("", "")), said: 0, told: String::new(), late };
        watch.act(Act::Say).expect("it listens");
        let mut done = vec![Act::Say];
        let mut end = None;
        for at in &order {
            done.push(ACTS[*at]);
            if let Err(why) = watch.act(ACTS[*at]) {
                end = Some(why);
                break;
            }
        }
        if end.is_none() {
            // 말을 마치고 답을 모두 받는다.
            for act in [Act::Finish, Act::Answer, Act::Answer, Act::Wait] {
                let _ = watch.act(act);
            }
            end = watch.hides(&watch.keyboard.input.text()).then_some("it stays");
        }
        told += usize::from(!watch.told.is_empty());
        if let Some(why @ ("it is sent" | "it is closed" | "it stays")) = end {
            hidden.push(format!("{why}: {done:?} {:?}", watch.keyboard.input.text()));
        }
        // 일찍 끝난 순서의 뒤는 달라도 같은 순서다.
        let last = done.len() - 2;
        order[last + 1..].fill(0);
        let Some(at) = (0..=last).rev().find(|at| order[*at] + 1 < ACTS.len()) else { return (hidden, told) };
        order[at] += 1;
        order[at + 1..].fill(0);
    }
}

#[test]
fn nothing_is_left_out_without_telling_in_any_order() {
    let length = std::env::var("LENGTH").ok().and_then(|text| text.parse().ok()).unwrap_or(4);
    let mut report = String::new();
    let apps = [(App::Plain, false), (App::Restless, false), (App::Restless, true), (App::Paragraphs, false)];
    for (app, late) in apps {
        let (hidden, told) = watch(app, late, length);
        assert!(told > 0, "{app:?} {late}");
        if !hidden.is_empty() {
            let kinds = ["it is sent", "it is closed", "it stays"]
                .map(|kind| hidden.iter().filter(|one| one.starts_with(kind)).count());
            report += &format!(
                "{app:?} {late}: {kinds:?} of {} told\n  {}\n",
                told,
                hidden[..hidden.len().min(6)].join("\n  ")
            );
        }
    }
    assert!(report.is_empty(), "sent, closed, stays\n{report}");
}

/// 마이크를 켠 채 보내서 빈 칸에 이어 말하면 그 말도 처음 한 말처럼 정리하고 뺀 말을 알린다. 보낸 글은 함께 묻지 않는다.
#[test]
fn what_is_said_after_sending_is_arranged_on_its_own() {
    for app in [App::Plain, App::Messenger, App::Restless, App::Paragraphs] {
        for told_late in [false, true] {
            let mut watch = Watch {
                keyboard: Keyboard::new(app, FIELD, true, ("", "")),
                said: 1,
                told: String::new(),
                late: false,
            };
            watch.act(Act::Say).expect("it listens");
            let keyboard = &mut watch.keyboard;
            keyboard.wait(3000);
            keyboard.touch();
            keyboard.input.clear();
            keyboard.reopen_once();
            if !told_late {
                keyboard.wait(100);
            }
            watch.act(Act::Say).expect("it listens");
            let why = format!("{app:?} {told_late}");
            for act in [Act::Answer, Act::Finish, Act::Answer, Act::Answer, Act::Wait] {
                if let Some((_, asked)) = &watch.keyboard.question {
                    assert!(!asked.contains("내일은"), "{why}: the sent text is asked: {asked:?}");
                }
                let _ = watch.act(act);
            }
            let text = watch.keyboard.input.text();
            assert!(text.contains("약국") && !text.contains("서점"), "{why}: {text:?}");
            assert!(watch.told.contains("서점"), "{why}: it is not told");
        }
    }
}

/// 사용자가 글에 손을 댔으면 그 뒤에 한 말에서도 말을 빼지 않는다.
#[test]
fn what_is_said_after_the_text_is_touched_is_left_as_it_is() {
    for around in [("", ""), ("앞말 ", ""), ("", "\n뒷말")] {
        for act in ["erase", "move", "erase all but one"] {
            let mut watch = Watch {
                keyboard: Keyboard::new(App::Plain, FIELD, true, around),
                said: 1,
                told: String::new(),
                late: false,
            };
            watch.act(Act::Say).expect("it listens");
            let keyboard = &mut watch.keyboard;
            keyboard.wait(3000);
            keyboard.touch();
            match act {
                "erase" => keyboard.hand("", Hand::Erase),
                "move" => keyboard.input.touch(keyboard.input.cursor - 2),
                _ => {
                    keyboard.input.text.drain(1..);
                    keyboard.input.touch(1);
                }
            }
            keyboard.wait(100);
            watch.act(Act::Say).expect("it listens");
            for act in [Act::Answer, Act::Finish, Act::Answer, Act::Answer, Act::Wait] {
                let _ = watch.act(act);
            }
            let text = watch.keyboard.input.text();
            assert!(text.contains("서점"), "{around:?} {act}: {text:?}");
        }
    }
}
