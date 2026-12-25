//! 설정.

use verbatim_core::{
    catalog::{self, Model},
    ipc::Command,
    keyboard::Setup,
    screenshot,
    settings::Change,
    state::{State, TidyNeed},
};

use crate::{
    data::Data,
    item::{Act, Order},
    page::{Page, PageName, Plan, Room, Window},
    pages::models::row_of,
    stage::Time,
    widgets::{Living, Row, Stack, flip},
};

const MODEL: u64 = 1;
const LANGUAGE: u64 = 2;
const CLEAN: u64 = 3;
const DIARIZE: u64 = 4;
const KEYBOARD: u64 = 5;
const NUMBER_ROW: u64 = 6;
const DROP_STOP: u64 = 7;
const LEARNED: u64 = 8;
const KEEP: u64 = 9;
const CLEAR: u64 = 10;
const TUNING: u64 = 11;
const HANGUL: u64 = 12;
const GESTURES: u64 = 13;
const TIDY: u64 = 14;
const SCREENSHOTS: u64 = 15;
const CAPITALS: u64 = 16;
const DOUBLE_SPACE: u64 = 17;
const DOUBTFUL: u64 = 18;

#[derive(Default)]
pub struct Settings {
    living: Living,
}

impl Page for Settings {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let (state, settings, living) = (&data.state, &data.state.settings, &mut self.living);
        let mut stack = Stack::new(room);
        stack.title("설정", room);

        let language = catalog::language_label(settings.language.as_deref());
        let rows = vec![
            Row::new(MODEL, "모델").value(settings.model.name).opens(Act::Open(PageName::Models)),
            Row::new(LANGUAGE, "언어").value(language).opens(Act::Show(Window::Language)),
            Row::new(CLEAN, "글 다듬기")
                .detail("간투어와 되풀이를 빼고 고친 말, 숫자, 목록을 정리합니다")
                .switch(settings.clean),
            Row::new(DIARIZE, "화자 구분").detail("두 명 이상 말하면 화자를 표시합니다").switch(settings.diarize),
        ];
        stack.group("받아쓰기", rows, living, room);

        let setup = match state.keyboard {
            Setup::Chosen => Some("사용 중"),
            Setup::On => Some("켜짐"),
            Setup::Off => Some("꺼짐"),
            Setup::Unsupported => None,
        };
        if let Some(setup) = setup {
            let set_up = Act::Do(Order::Ask(Command::SetUpKeyboard));
            let mut rows = vec![
                Row::new(KEYBOARD, "음성 키보드").detail("입력란에 말로 적습니다").value(setup).opens(set_up),
                Row::new(HANGUL, "한글 자판").value(settings.hangul.label()).opens(Act::Show(Window::Hangul)),
                Row::new(NUMBER_ROW, "숫자 줄").detail("자판의 맨 위에 숫자를 둡니다").switch(settings.number_row),
                Row::new(CAPITALS, "자동 대문자")
                    .detail("영어 문장의 첫 글자를 대문자로 적습니다")
                    .switch(settings.capitals),
                Row::new(DOUBLE_SPACE, "띄어쓰기 두 번으로 마침표")
                    .detail("띄어쓰기를 두 번 누르면 마침표를 적습니다")
                    .switch(settings.double_space),
                Row::new(GESTURES, "제스처 및 피드백").opens(Act::Open(PageName::Gestures)),
                tidy_row(state),
                doubtful_row(state),
                Row::new(DROP_STOP, "끝 마침표 빼기")
                    .detail("말한 글의 마지막 마침표를 뺍니다")
                    .switch(settings.drop_stop),
                Row::new(SCREENSHOTS, "스크린샷을 클립보드에 저장")
                    .detail(screenshot::describe(state.sees_images))
                    .switch(settings.screenshots && state.sees_images),
            ];
            if state.learned {
                rows.push(Row::new(LEARNED, "배운 낱말 지우기").opens(Act::Show(Window::ForgetWords)));
            }
            stack.group("다른 앱", rows, living, room);
        }

        let rows = vec![
            Row::new(KEEP, "이 기기에 두는 기간").value(settings.keep.label()).opens(Act::Show(Window::Keep)),
            Row::new(CLEAR, "모두 지우기").opens(Act::Show(Window::ClearRecords)),
        ];
        stack.group("기록", rows, living, room);
        stack.group("", vec![Row::new(TUNING, "고급").opens(Act::Open(PageName::Tuning))], living, room);
        stack.finish(room)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let settings = &data.state.settings;
        let (on, change): (bool, fn(bool) -> Change) = match number {
            CLEAN => (settings.clean, Change::Clean),
            DIARIZE => (settings.diarize, Change::Diarize),
            NUMBER_ROW => (settings.number_row, Change::NumberRow),
            CAPITALS => (settings.capitals, Change::Capitals),
            DOUBLE_SPACE => (settings.double_space, Change::DoubleSpace),
            TIDY => (settings.tidy, Change::Tidy),
            DOUBTFUL => (settings.doubtful, Change::Doubtful),
            DROP_STOP => (settings.drop_stop, Change::DropStop),
            SCREENSHOTS if !data.state.sees_images => return flip(true, Command::AllowImages),
            SCREENSHOTS => (settings.screenshots, Change::Screenshots),
            _ => return Vec::new(),
        };
        flip(!on, Command::Change(change(!on)))
    }
}

/// 말이 끝나면 저절로 다듬기. 언어 모델이 없으면 받는 곳을 열고, 글 다듬기를 끄면 꺼진 모양으로 흐려진다.
fn tidy_row(state: &State) -> Row {
    let row = Row::new(TIDY, "말이 끝나면 저절로 다듬기");
    match state.tidy_need() {
        None => row.detail("말한 글을 목록과 문단으로 정리합니다").switch(state.settings.tidy),
        Some(need @ TidyNeed::Clean) => row.detail(need.note()).switch(false).disabled(),
        Some(need) => row.detail(need.note()).opens(Act::OpenAt(PageName::Models, row_of(Model::tidier()))),
    }
}

/// 확실하지 않아도 고치고 알리기. 저절로 다듬지 않으면 꺼진 모양으로 흐려진다.
fn doubtful_row(state: &State) -> Row {
    let row = Row::new(DOUBTFUL, "확실하지 않아도 고치고 알리기");
    if state.tidies() { row.switch(state.settings.doubtful) } else { row.switch(false).disabled() }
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
            Settings::default().act("row", SCREENSHOTS, &data, Time::ZERO)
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
