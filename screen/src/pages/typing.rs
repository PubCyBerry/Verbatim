//! 설정의 "자판 및 입력 옵션". 음성 키보드에서 손으로 치는 것에 관한 설정이다.

use verbatim_core::{ipc::Command, keys::Hangul, screenshot, settings::Change};

use crate::{
    data::Data,
    item::Act,
    page::{Page, Plan, Room, Window},
    stage::Time,
    widgets::{Living, Row, Stack, flip},
};

const HANGUL: u64 = 1;
const NUMBER_ROW: u64 = 2;
const EMOJIS: u64 = 3;
const CAPITALS: u64 = 4;
const DOUBLE_SPACE: u64 = 5;
const SCREENSHOTS: u64 = 6;
const LEARNED: u64 = 7;
const SPLIT_TALL: u64 = 8;
const SPLIT_WIDE: u64 = 9;
const CHEONJIIN_LEFT: u64 = 10;

#[derive(Default)]
pub struct Typing {
    living: Living,
}

impl Page for Typing {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let (state, settings, living) = (&data.state, &data.state.settings, &mut self.living);
        let mut stack = Stack::new(room);
        stack.back("자판 및 입력 옵션", room);

        let mut rows = vec![
            Row::new(HANGUL, "한글 자판").value(settings.hangul.label()).opens(Act::Show(Window::Hangul)),
            Row::new(NUMBER_ROW, "숫자 줄")
                .detail("쿼티의 맨 위에 숫자를 둡니다. 천지인은 글자를 길게 눌러 적습니다")
                .switch(settings.number_row),
            Row::new(EMOJIS, "이모지 버튼").detail("키보드의 위쪽 줄에 둡니다").switch(settings.emojis),
        ];
        // 앱을 좁은 창으로 띄워도 자판은 화면의 폭을 쓰므로, 켜 두었으면 끌 수 있게 늘 보인다.
        if room.large() || settings.split_tall || settings.split_wide {
            rows.push(
                Row::new(SPLIT_TALL, "세로에서 자판 나누기")
                    .detail("자판을 둘로 나눠 화면의 양쪽 끝에 둡니다")
                    .switch(settings.split_tall),
            );
            rows.push(
                Row::new(SPLIT_WIDE, "가로에서 자판 나누기")
                    .detail("자판을 둘로 나눠 화면의 양쪽 끝에 둡니다")
                    .switch(settings.split_wide),
            );
            if settings.hangul == Hangul::Cheonjiin && (settings.split_tall || settings.split_wide) {
                rows.push(
                    Row::new(CHEONJIIN_LEFT, "나눈 천지인을 왼쪽에 두기")
                        .detail("다른 쪽에는 숫자와 자주 쓰는 부호를 둡니다")
                        .switch(settings.cheonjiin_left),
                );
            }
        }
        stack.group("자판", rows, living, room);

        let mut rows = vec![
            Row::new(CAPITALS, "자동 대문자")
                .detail("영어 문장의 첫 글자를 대문자로 적습니다")
                .switch(settings.capitals),
            Row::new(DOUBLE_SPACE, "띄어쓰기 두 번으로 마침표")
                .detail("띄어쓰기를 두 번 누르면 마침표를 적습니다")
                .switch(settings.double_space),
            Row::new(SCREENSHOTS, "스크린샷을 클립보드에 저장")
                .detail(screenshot::describe(state.sees_images))
                .switch(settings.screenshots && state.sees_images),
        ];
        if state.learned {
            rows.push(Row::new(LEARNED, "배운 낱말 지우기").opens(Act::Show(Window::ForgetWords)));
        }
        stack.group("기타 입력 옵션", rows, living, room);
        stack.finish(room)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let settings = &data.state.settings;
        let (on, change): (bool, fn(bool) -> Change) = match number {
            NUMBER_ROW => (settings.number_row, Change::NumberRow),
            SPLIT_TALL => (settings.split_tall, Change::SplitTall),
            SPLIT_WIDE => (settings.split_wide, Change::SplitWide),
            CHEONJIIN_LEFT => (settings.cheonjiin_left, Change::CheonjiinLeft),
            EMOJIS => (settings.emojis, Change::Emojis),
            CAPITALS => (settings.capitals, Change::Capitals),
            DOUBLE_SPACE => (settings.double_space, Change::DoubleSpace),
            SCREENSHOTS if !data.state.sees_images => return flip(true, Command::AllowImages),
            SCREENSHOTS => (settings.screenshots, Change::Screenshots),
            _ => return Vec::new(),
        };
        flip(!on, Command::Change(change(!on)))
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::state::State;

    use super::*;
    use crate::fake::FakeCalendar;

    #[test]
    fn the_screenshot_switch_asks_when_the_photos_cannot_be_seen() {
        let mut data = Data::new(Box::new(FakeCalendar));
        let mut press = |state: State| {
            data.state = state;
            Typing::default().act("row", SCREENSHOTS, &data, Time::ZERO)
        };
        let state = |on, sees_images| {
            let settings = verbatim_core::settings::Settings { screenshots: on, ..Default::default() };
            State { sees_images, ..State::new(settings) }
        };
        for on in [false, true] {
            assert_eq!(press(state(on, false)), flip(true, Command::AllowImages));
            assert_eq!(press(state(on, true)), flip(!on, Command::Change(Change::Screenshots(!on))));
        }
    }
}
