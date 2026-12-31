//! 설정의 "자판 및 입력 옵션". 음성 키보드에서 손으로 치는 것에 관한 설정이다.

use verbatim_core::{
    ipc::Command,
    keys::Hangul,
    say::{self, terms},
    screenshot,
    settings::Change,
};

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
        stack.back(terms::typing(), room);

        let mut rows = vec![
            Row::new(HANGUL, terms::korean_layout()).value(settings.hangul.label()).opens(Act::Show(Window::Hangul)),
            Row::new(NUMBER_ROW, say::settings::number_row())
                .detail(say::settings::number_row_note())
                .switch(settings.number_row),
            Row::new(EMOJIS, say::settings::emoji_button())
                .detail(say::settings::emoji_button_note())
                .switch(settings.emojis),
        ];
        // 앱을 좁은 창으로 띄워도 자판은 화면의 폭을 쓰므로, 켜 두었으면 끌 수 있게 늘 보인다.
        if room.large() || settings.split_tall || settings.split_wide {
            rows.push(
                Row::new(SPLIT_TALL, say::settings::split_tall())
                    .detail(say::settings::split_note())
                    .switch(settings.split_tall),
            );
            rows.push(
                Row::new(SPLIT_WIDE, say::settings::split_wide())
                    .detail(say::settings::split_note())
                    .switch(settings.split_wide),
            );
            if settings.hangul == Hangul::Cheonjiin && (settings.split_tall || settings.split_wide) {
                rows.push(
                    Row::new(CHEONJIIN_LEFT, say::settings::cheonjiin_left())
                        .detail(say::settings::cheonjiin_left_note())
                        .switch(settings.cheonjiin_left),
                );
            }
        }
        stack.group(terms::key_layout(), rows, living, room);

        let mut rows = vec![
            Row::new(CAPITALS, say::settings::capitals())
                .detail(say::settings::capitals_note())
                .switch(settings.capitals),
            Row::new(DOUBLE_SPACE, say::settings::double_space())
                .detail(say::settings::double_space_note())
                .switch(settings.double_space),
            Row::new(SCREENSHOTS, say::settings::save_screenshots())
                .detail(screenshot::describe(state.sees_images))
                .switch(settings.screenshots && state.sees_images),
        ];
        if state.learned {
            rows.push(Row::new(LEARNED, say::settings::delete_learned()).opens(Act::Show(Window::ForgetWords)));
        }
        stack.group(say::settings::more_typing(), rows, living, room);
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
