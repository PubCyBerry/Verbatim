//! 설정의 "제스처 및 피드백". 음성 키보드의 키를 밀거나 길게 누를 때의 동작과 진동이다.

use verbatim_core::{haptic::Haptic, ipc::Command, keys, settings::Change};

use crate::{
    data::Data,
    item::{Act, Drag, Id, Order},
    page::{Page, Plan, Room, Window},
    stage::Time,
    widgets::{CAPTION, Living, Row, Slid, Slider, Stack, flip},
};

const SLIDE: u64 = 1;
const SPACE: u64 = 2;
const HOLD: u64 = 3;
const ERASE: u64 = 4;
const BUZZ: u64 = 5;
const SWITCH: u64 = 6;
const GRIP: u64 = 7;

#[derive(Default)]
pub struct Gestures {
    living: Living,
}

impl Page for Gestures {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let (gestures, living) = (data.state.settings.gestures, &mut self.living);
        let mut stack = Stack::new(room);
        stack.back("제스처 및 피드백", room);

        let hold = Slider {
            value: gestures.hold_ms,
            min: *keys::Gestures::HOLDS.start(),
            max: *keys::Gestures::HOLDS.end(),
            step: keys::Gestures::HOLD_STEP,
            show: keys::Gestures::hold_label,
        };
        let cursor = keys::Gestures::cursor_label;
        let rows = vec![
            Row::new(SWITCH, "언어 변경 방법").detail(gestures.switch.label()).opens(Act::Show(Window::Switch)),
            Row::new(GRIP, "한 손에 맞춰 버튼 옮기기").detail(gestures.grip.label()).opens(Act::Show(Window::Grip)),
            Row::new(SLIDE, "키 위에서 밀기").detail(cursor(gestures.slide)).switch(gestures.slide),
            Row::new(SPACE, "띄어쓰기 키를 길게 누르기").detail(cursor(gestures.space)).switch(gestures.space),
            Row::new(HOLD, "길게 누르기 반응 시간").slider_below(hold),
            Row::new(ERASE, "지우기 속도").detail(gestures.erase.label()).opens(Act::Show(Window::Pace)),
        ];
        stack.group("키보드의 키", rows, living, room);
        stack.space(16.0, room);
        let note = "띄어쓰기와 한/영 키는 0.3초보다 짧아지지 않습니다";
        stack.words(Id::one("note"), note, CAPTION, room.colors.ink_3, room);
        if let Some(note) = gestures.switch.note() {
            stack.space(4.0, room);
            stack.words(Id::one("switch-note"), note, CAPTION, room.colors.ink_3, room);
        }

        let buzz = Slider {
            value: gestures.buzz.into(),
            min: 0,
            max: keys::Gestures::STRONGEST.into(),
            step: 1,
            show: keys::Gestures::buzz_label,
        };
        stack.group("", vec![Row::new(BUZZ, "진동").slider_below(buzz)], living, room);
        stack.finish(room)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let mut gestures = data.state.settings.gestures;
        let on = match number {
            SLIDE => &mut gestures.slide,
            SPACE => &mut gestures.space,
            _ => return Vec::new(),
        };
        *on = !*on;
        flip(*on, Command::Change(Change::Gestures(gestures)))
    }

    fn dragged(&mut self, id: Id, drag: Drag, data: &Data, now: Time) -> Vec<Act> {
        let Some((number, slid)) = self.living.drag(id, drag, now) else { return Vec::new() };
        match slid {
            // 세기는 고르는 동안 그 세기로 울린다.
            Slid::Step(level) if number == BUZZ => vec![try_buzz(level)],
            Slid::Step(_) => vec![Act::Do(Order::Feel(Haptic::Tick))],
            Slid::Still => Vec::new(),
            Slid::Done(value) => choose(number, value, data),
        }
    }

    fn adjusted(&mut self, id: Id, up: bool, data: &Data) -> Vec<Act> {
        let Some((number, value)) = self.living.adjust(id, up) else { return Vec::new() };
        let felt = (number == BUZZ).then(|| try_buzz(value));
        felt.into_iter().chain(choose(number, value, data)).collect()
    }
}

fn try_buzz(level: u32) -> Act {
    Act::Do(Order::Ask(Command::TryBuzz(level as u8)))
}

/// 슬라이더로 고른 값을 적용한다.
fn choose(number: u64, value: u32, data: &Data) -> Vec<Act> {
    let mut gestures = data.state.settings.gestures;
    match number {
        HOLD => gestures.hold_ms = value,
        BUZZ => gestures.buzz = value as u8,
        _ => return Vec::new(),
    }
    vec![Act::Do(Order::Ask(Command::Change(Change::Gestures(gestures))))]
}
