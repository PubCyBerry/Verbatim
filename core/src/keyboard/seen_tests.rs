//! 뺀 말의 알림이 화면에 정말 보이는지 본다. 흉내 낸 키보드에 실제 [`Scene`]을 붙이고, 그릴 때마다 보이는 것과 눌리는 것을 살핀다.
//!
//! 끊긴 구간의 안내도 함께 본다. 앱의 `show_undo`, `tell_dropped`, `tell_cut_short`, `told_about`, `keep`을 옮겨 적었으므로 그 함수를 고치면 여기도 고친다.

use super::{
    told::{PLACES, reply, spoken},
    *,
};
use crate::{
    keyboard::{
        Face,
        card::{Card, Told},
        caution::Caution,
        scene::{Enter, Order, Scene, Shape, Target},
    },
    keys::{Cursor, Editor, Memory},
    state::CUT_SHORT,
};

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
    /// 마이크를 다시 누른다.
    Again,
    /// 되돌리기 버튼을 누른다.
    Untidy,
    /// 듣는 중이면 "버리기"를, 아니면 지우기 버튼을 누른다.
    TakeBack,
    /// 화면을 돌린다.
    Turn,
    /// 다른 칸으로 옮긴다.
    Leave,
    /// 말없이 1.5초가 지난다.
    Wait,
    /// 앱이 글이 바뀐 입력란을 뒤늦게 다시 연다.
    Reopen,
    /// 키보드를 닫는다.
    Close,
    /// 앱의 다른 곳에서 알리는 글이 뜬다.
    Notice,
}

const ACTS: [Act; 14] = [
    Act::Say,
    Act::Answer,
    Act::Type,
    Act::Send,
    Act::Finish,
    Act::Again,
    Act::Untidy,
    Act::TakeBack,
    Act::Turn,
    Act::Leave,
    Act::Wait,
    Act::Reopen,
    Act::Close,
    Act::Notice,
];

const SHAPE: Shape = Shape { width: 360.0, insets: [0.0; 3], dp: 1.0, font: 1.0, screen: 780.0 };
const LISTENING: Face = Face::Listening { since: 0, unheard: None };

/// 순서가 끝난 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// 할 수 없는 일이라 세지 않는다.
    Skipped,
    Over,
    /// 뺀 말이 보이지 않은 채로 글이 나갔거나 남았다.
    Hidden,
}

/// `text`에서 빠진 말.
fn gone(text: &str) -> impl Iterator<Item = &'static str> {
    let places = PLACES.into_iter().flatten();
    let gone = places.filter(|(old, new)| text.contains(&format!("{new}에")) && !text.contains(&format!("{old}은 닫")));
    gone.map(|(old, _)| old)
}

struct Watch {
    keyboard: Keyboard,
    scene: Scene,
    /// 지금까지 말한 수.
    said: usize,
    /// 앱의 `told`와 같다.
    told: Option<String>,
    /// 지금까지 화면에 보인 말.
    seen: Vec<String>,
    /// "완료" 뒤에 글이 바뀌면 입력란을 늦게 다시 여는 앱인지 여부.
    late: bool,
    /// "완료" 뒤에 정리한 글이 들어가지 않는지 여부.
    loses: bool,
    landing: bool,
    /// 말한 구간이 모두 끊겼는지 여부.
    cut: bool,
    caution: Caution,
    /// 지금 있는 글이 끊겼다는 안내가 보였는지와, 마지막으로 마이크를 누를 때의 값.
    noted: [bool; 2],
    /// 칸이 빈 시각.
    sent: Option<u64>,
    wrong: Vec<String>,
}

impl Watch {
    fn new(app: App, voice: bool, [late, loses, cut]: [bool; 3]) -> Self {
        let mut watch = Self {
            keyboard: Keyboard::new(app, FIELD, true, ("", "")),
            scene: Scene::new(Memory::default()),
            said: 0,
            told: None,
            seen: Vec::new(),
            late,
            loses,
            landing: false,
            cut,
            caution: Caution::default(),
            noted: [false; 2],
            sent: None,
            wrong: Vec::new(),
        };
        watch.keyboard.voice = voice;
        watch.scene.resize(SHAPE);
        watch.open_scene(voice);
        watch.scene.set_face(LISTENING, watch.now());
        watch
    }

    fn now(&self) -> u64 {
        self.keyboard.input.now
    }

    fn open_scene(&mut self, voice: bool) {
        let before = self.keyboard.input.text();
        let cursor = Cursor { start: 0, end: 0, composed: -1 };
        self.caution.reopen(&mut self.scene, true);
        self.scene.open(Editor::from_editor(1, 0), &before, cursor, Enter::Line, voice);
        self.told = None;
    }

    /// 앱의 `told_about`과 같다. 정리한 글을 넣고 아직 확인하지 못했으면 참이 함께 온다.
    fn told_about(&self) -> (Typing, bool) {
        let keyboard = &self.keyboard;
        let unsure = keyboard.unsure.as_ref().filter(|_| !keyboard.called);
        let put = unsure.and_then(|(swap, held)| keyboard.typing.putting(&swap.from, &swap.to, *held));
        put.map_or_else(|| (keyboard.typing.clone(), false), |typing| (typing, true))
    }

    /// 앱의 `show_undo`와 같다.
    fn show_undo(&mut self) {
        let (now, stale) = (self.now(), self.keyboard.stale);
        self.scene.set_undo(!self.keyboard.typing.typed().is_empty() && !stale);
        self.scene.set_tidied(self.keyboard.typing.untidy().is_some() && !stale, now);
        let (about, put) = self.told_about();
        self.landing = put && about.untidy().is_some() && !stale;
        self.scene.set_landing(self.landing, now);
        let dropped = self.keyboard.tidying.dropped(&about).filter(|_| !stale);
        if self.told.is_some() && self.told != dropped {
            self.told = None;
            self.scene.set_tidied_note(None, now);
            self.scene.drop_card(now);
        }
    }

    /// 앱의 `tell_dropped`와 같다.
    fn tell_dropped(&mut self) {
        self.show_undo();
        let (keyboard, now) = (&self.keyboard, self.now());
        let ready = !keyboard.listening && keyboard.pending.is_empty();
        if !ready || keyboard.stale || keyboard.closed || self.told.is_some() {
            return;
        }
        let (about, _) = self.told_about();
        let Some((dropped, undo)) = keyboard.tidying.dropped(&about).zip(about.untidy()) else { return };
        self.scene.set_tidied_note(Some(Told::new(&dropped, &undo.from)), now);
        if self.scene.choice() == Some(true) {
            self.scene.show_card(Some(Card::dropped(&undo.to, &undo.from, &dropped)), now);
        }
        self.told = Some(dropped);
    }

    /// 앱의 `tell_cut_short`와 같다.
    fn tell_cut_short(&mut self) {
        let keyboard = &self.keyboard;
        let said = !keyboard.stale && !keyboard.typing.is_unseen();
        self.caution.follow(said, &self.scene);
        let settled = !keyboard.listening && keyboard.pending.is_empty() && keyboard.tidying.next().is_none();
        if !settled || keyboard.closed || !self.caution.is_open() {
            return;
        }
        let stands = said || !keyboard.input.text().trim().is_empty();
        let now = self.now();
        self.caution.tell(&mut self.scene, stands, now);
    }

    /// 앱의 `take_back`과 같다.
    fn take_back(&mut self) {
        self.scene.set_undo(false);
        self.caution.take_back(&mut self.scene);
        let keyboard = &mut self.keyboard;
        keyboard.grip();
        let edits = std::mem::take(&mut keyboard.typing).retract();
        done(keyboard.pen.write(&mut keyboard.input, &mut keyboard.typing, edits));
        keyboard.typing.end();
        keyboard.stale = true;
    }

    /// 앱의 `keep`과 같다.
    fn keep(&mut self) {
        self.keyboard.tidying.forget();
        self.told = None;
        self.scene.show_card(None, self.now());
    }

    fn has(&self, target: Target) -> bool {
        self.scene.nodes(self.now()).iter().any(|node| node.target == target)
    }

    /// 한 차례의 일이 끝나 화면을 그린다.
    fn paint(&mut self) {
        let was = self.landing;
        let opened = std::mem::take(&mut self.keyboard.opened);
        self.tell_dropped();
        self.tell_cut_short();
        if opened {
            let voice = self.scene.choice().expect("a board is shown");
            self.open_scene(voice);
            self.tell_dropped();
            self.tell_cut_short();
        }
        let now = self.now();
        if self.has(Target::Card) {
            self.seen.extend(self.told.clone());
            let text = self.keyboard.input.text();
            let sending = self.sent.is_some_and(|sent| now <= sent + 500);
            if gone(&text).next().is_none() && !self.landing && !sending {
                self.wrong.push(format!("nothing is left out of {text:?} but it is told"));
            }
        }
        if self.scene.notice_shown() == Some(CUT_SHORT) {
            self.noted[0] = true;
            let sending = self.sent.is_some_and(|sent| now <= sent + 500);
            if self.keyboard.input.text().trim().is_empty() && !sending {
                self.wrong.push("a text that is gone is told to be cut short".to_owned());
            }
            if self.told.as_ref().is_some_and(|told| !self.seen.contains(told)) {
                self.wrong.push("the cut is told before what is left out".to_owned());
            }
        }
        if self.landing {
            if self.has(Target::Undo) {
                self.wrong.push("a button is there before the text is seen".to_owned());
            }
            let button = self.scene.undo_button();
            let end = (button.x + button.w - 4.0, button.y + button.h - 4.0);
            for (x, y) in [button.center(), (button.x + 4.0, button.y + 4.0), end] {
                self.scene.take_orders();
                self.scene.down(0, x, y, now);
                self.scene.up(0, x, y, now + 30);
                let orders = self.scene.take_orders();
                if let Some(order) = orders.iter().find(|order| !matches!(order, Order::Tap(_))) {
                    self.wrong.push(format!("the empty place does {order:?}"));
                }
            }
        } else if was && self.has(Target::Undo) && !self.scene.reverts() {
            self.wrong.push("the text can be erased where it was to be reverted".to_owned());
        }
    }

    /// `text`에서 빠졌는데 화면에 보인 적이 없는 말이 있으면 [`End::Hidden`].
    fn end(&self, text: &str) -> End {
        let hidden = gone(text).any(|old| !self.seen.iter().any(|seen| seen.contains(old)));
        if hidden { End::Hidden } else { End::Over }
    }

    fn wait(&mut self, time: u64) {
        for _ in 0..time / 50 {
            self.keyboard.wait(50);
            self.scene.tick(self.now());
            self.paint();
        }
    }

    /// 앱이 미루던 입력란을 다시 연다.
    fn reopen(&mut self) {
        if std::mem::take(&mut self.keyboard.late) {
            self.keyboard.settle_down();
            self.keyboard.tidy();
            self.paint();
        }
    }

    fn act(&mut self, act: Act) -> Result<(), End> {
        let now = self.now();
        let undoes = self.has(Target::Undo);
        let (reverts, erases) = (undoes && self.scene.reverts(), undoes && !self.scene.reverts());
        let keyboard = &mut self.keyboard;
        match act {
            Act::Say if keyboard.listening && self.said < PLACES.len() => {
                let id = keyboard.next;
                keyboard.next += 1;
                self.noted[0] &= !self.cut;
                for state in [SegmentState::Listening, SegmentState::Queued, SegmentState::Done] {
                    let text = spoken(self.said);
                    let note = self.cut.then(|| "끊김".to_owned());
                    let language = Some("ko".to_owned());
                    let segment = Segment { id, state, text, note, language, ..Segment::default() };
                    keyboard.hear(&segment);
                    if std::mem::take(&mut keyboard.restarted) {
                        self.caution.withdraw(&mut self.scene);
                    }
                    self.caution.hear(&segment, &mut self.scene);
                    keyboard.tidy();
                    keyboard.wait(100);
                }
                self.said += 1;
            }
            Act::Answer => {
                let Some((number, asked)) = keyboard.question.clone() else { return Err(End::Skipped) };
                keyboard.answer(number, reply(&asked));
            }
            Act::Type => {
                self.keep();
                self.keyboard.voice = false;
                self.keyboard.hand("퓁", Hand::Commit);
                self.keyboard.tidy();
            }
            Act::Send if !keyboard.input.text.is_empty() => {
                let sent = keyboard.input.clear();
                if self.end(&sent) == End::Hidden {
                    return Err(End::Hidden);
                }
                self.sent = Some(now);
                self.keyboard.wait(100);
            }
            Act::Finish if keyboard.listening => {
                keyboard.late = self.late || self.loses;
                keyboard.input.loses = self.loses;
                keyboard.listening = false;
                self.scene.set_face(Face::Ready, now);
                keyboard.tidy();
            }
            Act::Again if !keyboard.listening && keyboard.pending.is_empty() => {
                keyboard.late = false;
                keyboard.start();
                self.noted[1] = self.noted[0];
                self.keep();
                self.scene.set_face(LISTENING, now);
                self.keyboard.tidy();
            }
            Act::Untidy if reverts => {
                self.scene.set_tidied(false, now);
                self.keyboard.untidy();
                self.keyboard.tidy();
            }
            Act::TakeBack if keyboard.listening => {
                (keyboard.listening, keyboard.late) = (false, false);
                // 글이 바뀔 때마다 다시 여는 앱에서는 밑줄 친 글만 없어지고 앞서 확정한 글이 남기도 한다. 버린 글이므로 알리지 않는다.
                self.noted[0] = self.noted[1] || keyboard.input.app == App::Restless;
                self.scene.set_face(Face::Ready, now);
                self.take_back();
                self.keyboard.tidy();
            }
            Act::TakeBack if erases => {
                self.take_back();
                self.keyboard.tidy();
            }
            Act::Turn => {
                keyboard.late = false;
                keyboard.close(false);
                keyboard.wait(100);
                let goes_on = keyboard.turn();
                let voice = self.scene.choice().expect("a board is shown");
                let mut scene = Scene::new(Memory::default());
                scene.resize(SHAPE);
                scene.set_face(if self.keyboard.listening { LISTENING } else { Face::Ready }, self.now());
                self.caution = std::mem::take(&mut self.caution).hand_over(&mut self.scene);
                scene.take_after(&self.scene, self.now());
                self.scene = scene;
                self.open_scene(voice);
                if !goes_on {
                    return Err(self.end(&self.keyboard.input.text()));
                }
                self.keyboard.opened = false;
                self.keyboard.tidy();
            }
            Act::Leave | Act::Close => return Err(self.end(&self.keyboard.input.text())),
            Act::Wait => {
                self.reopen();
                self.wait(1500);
                return Ok(());
            }
            Act::Reopen if keyboard.late && keyboard.input.reopens => {
                self.reopen();
                self.keyboard.late = self.late;
                return Ok(());
            }
            Act::Notice => self.scene.notify("다른 안내".to_owned(), now),
            _ => return Err(End::Skipped),
        }
        self.paint();
        Ok(())
    }

    /// 말을 마치고 답을 모두 받는다.
    fn finish(&mut self) -> End {
        let _ = self.act(Act::Finish);
        self.wait(50);
        self.reopen();
        for _ in 0..4 {
            let _ = self.act(Act::Answer);
            self.wait(50);
        }
        let _ = self.act(Act::Wait);
        if self.landing {
            self.wrong.push("the place is left empty".to_owned());
        }
        if self.cut {
            // 뺀 말과 다른 안내가 먼저 보이는 시간까지 기다린다.
            for _ in 0..13 {
                self.wait(if self.noted[0] { 0 } else { 1000 });
            }
            let left = self.keyboard.input.text();
            if !self.noted[0] && left.chars().any(|c| !c.is_whitespace() && c != '퓁') {
                self.wrong.push(format!("{left:?} is cut short but it is not told"));
            }
        }
        self.end(&self.keyboard.input.text())
    }
}

/// 잘못된 순서와, 뺀 말이 보인 순서의 수. `begun`이면 앞서 정리한 글에 이어서 말한다.
fn watch(app: App, voice: bool, [late, loses, begun, cut]: [bool; 4], length: usize) -> (Vec<String>, usize) {
    let (mut wrong, mut seen) = (Vec::new(), 0);
    let mut order = vec![0; length];
    loop {
        let mut watch = Watch::new(app, voice, [late, loses, cut]);
        if begun {
            for act in [Act::Say, Act::Answer, Act::Wait].repeat(2) {
                watch.act(act).expect("it listens");
            }
        }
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
        let end = end.unwrap_or_else(|| watch.finish());
        if end != End::Skipped {
            seen += usize::from(!watch.seen.is_empty());
            if end == End::Hidden {
                watch.wrong.push("it is left out without being seen".to_owned());
            }
            wrong.extend(watch.wrong.first().map(|why| format!("{why}: {done:?}")));
        }
        // 일찍 끝난 순서의 뒤는 달라도 같은 순서다.
        let last = done.len() - 2;
        order[last + 1..].fill(0);
        let Some(at) = (0..=last).rev().find(|at| order[*at] + 1 < ACTS.len()) else { return (wrong, seen) };
        order[at] += 1;
        order[at + 1..].fill(0);
    }
}

/// 마이크를 켠 채 끊긴 글을 보냈으면, 뒤에 한 말도 끊겼을 때만 안내한다.
#[test]
fn a_cut_that_was_sent_is_not_told_after_the_next_speech() {
    for app in [App::Plain, App::Restless] {
        for at in 0..8 {
            let [voice, waits, cut_again] = [4, 2, 1].map(|bit| at & bit != 0);
            let mut watch = Watch::new(app, voice, [false, false, true]);
            for act in [Act::Say, Act::Answer, Act::Send] {
                // 맡긴 글이 없으면 답도 없다.
                let _ = watch.act(act);
                watch.paint();
            }
            assert!(watch.keyboard.input.text().is_empty());
            if waits {
                watch.wait(1500);
            }
            watch.cut = cut_again;
            watch.act(Act::Say).expect("it listens");
            watch.finish();
            watch.wait(13_000);
            assert_eq!(watch.noted[0], cut_again, "{app:?} voice={voice} waits={waits}");
            assert!(watch.wrong.is_empty(), "{:?}", watch.wrong);
        }
    }
}

/// 마이크를 켠 채 글을 보내고 이어 말하다가 키보드를 닫고 곧 다시 연다. 보낸 글이 아니라 남은 글이 끊겼을 때만 안내한다.
#[test]
fn a_cut_that_was_sent_is_not_told_when_the_keyboard_is_closed_and_opened_again() {
    for app in [App::Plain, App::Restless] {
        for at in 0..8 {
            let [voice, sends, cut_again] = [4, 2, 1].map(|bit| at & bit != 0);
            let mut watch = Watch::new(app, voice, [false, false, true]);
            watch.act(Act::Say).expect("it listens");
            watch.wait(1500);
            if sends {
                watch.act(Act::Send).expect("there is a text");
                watch.paint();
            }
            let (id, text) = (watch.keyboard.next, spoken(1));
            watch.keyboard.next += 1;
            watch.keyboard.hear(&Segment { id, ..Segment::default() });
            watch.keyboard.part();
            if std::mem::take(&mut watch.keyboard.restarted) {
                watch.caution.withdraw(&mut watch.scene);
            }
            watch.keyboard.tidying.forget();
            watch.keyboard.pending.clear();
            let note = cut_again.then(|| "끊김".to_owned());
            let segment = Segment { id, state: SegmentState::Done, text, note, ..Segment::default() };
            watch.caution.hear(&segment, &mut watch.scene);
            assert!(watch.keyboard.late(&segment));
            watch.scene.set_face(Face::Ready, watch.now());
            assert!(watch.keyboard.turn());
            watch.open_scene(voice);
            watch.keyboard.tidy();
            watch.wait(13_000);
            assert!(!watch.keyboard.input.text().is_empty());
            assert_eq!(watch.noted[0], !sends || cut_again, "{app:?} voice={voice} sends={sends}");
        }
    }
}

/// 끊긴 구간의 안내는 그 글이 있을 때만, 뺀 말을 알린 다음에 보인다. `LENGTH`로 일의 수를 늘려 볼 수 있다.
#[test]
fn whatever_is_left_out_is_seen_on_the_screen_in_any_order() {
    let length = std::env::var("LENGTH").ok().and_then(|text| text.parse().ok()).unwrap_or(2);
    let mut report = String::new();
    for (app, late, loses) in [
        (App::Plain, false, false),
        (App::Restless, false, false),
        (App::Restless, true, false),
        (App::Restless, false, true),
    ] {
        // 끊긴 구간은 시간이 오래 걸리지 않게 처음부터 말할 때만 본다.
        for at in 0..6 {
            let (voice, begun, cut) = (at % 2 == 1, at / 2 == 1, at / 2 == 2);
            // 들어가지 않은 뒤에 나오는 버튼은 일이 하나 더 있어야 드러난다.
            let length = length + usize::from(loses && !begun);
            let (wrong, seen) = watch(app, voice, [late, loses, begun, cut], length);
            let name = format!("{app:?} late={late} loses={loses} voice={voice} begun={begun} cut={cut}");
            assert!(seen > 0, "{name}");
            if !wrong.is_empty() {
                let some = wrong[..wrong.len().min(4)].join("\n  ");
                report += &format!("{name}: {} wrong, {seen} seen\n  {some}\n", wrong.len());
            }
        }
    }
    assert!(report.is_empty(), "\n{report}");
}
