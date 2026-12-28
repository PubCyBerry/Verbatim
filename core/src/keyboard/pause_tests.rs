//! 마이크를 켠 채 쉬는 순서를 모두 이어 본다. 쉬고, 정리하고, 정리하는 도중에 말하고, 되돌려도 말한 글이 빠지거나 두 번 적히지 않아야 한다.

use std::fmt::Write as _;

use super::*;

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
}

const ACTS: [Act; 11] = [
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
];

/// 구간마다 다른 말. 센 수가 말한 수와 다르면 빠졌거나 두 번 적힌 것이다.
const WORDS: [&str; 6] = ["가방", "나무", "다리", "라면", "마늘", "바지"];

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
        let keyboard = Keyboard::new(app, FIELD, true, (BEFORE_TEXT, ""));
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
            Act::Pause => keyboard.wait(2000),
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
    for app in [App::Plain, App::Restless, App::Messenger, App::Paragraphs, App::Blind] {
        let (mut bits, mut counts, mut first) = (String::new(), [0_u32; 6], [const { None }; 6]);
        let mut order = vec![0; length];
        loop {
            let mut pause = Pause::new(app);
            let mut stopped = None;
            for (at, act) in order.iter().enumerate() {
                if !pause.act(ACTS[*act]) {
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
