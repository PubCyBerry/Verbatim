//! 설정.

use verbatim_core::{
    catalog::{self, Model},
    ipc::Command,
    keyboard::Setup,
    record::{Keep, describe_tape},
    settings::Change,
    state::TidyNeed,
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
const DROP_STOP: u64 = 6;
const KEEP: u64 = 7;
const CLEAR: u64 = 8;
const TUNING: u64 = 9;
const GESTURES: u64 = 10;
const TIDY: u64 = 11;
const SECOND: u64 = 12;
const TAPE: u64 = 13;
const TYPING: u64 = 14;
const ENDING: u64 = 15;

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
        let mut rows = vec![Row::new(MODEL, "모델").value(settings.model.name).opens(Act::Open(PageName::Models))];
        // 고를 모델이 없으면 두지 않는다.
        if !state.second_choices().is_empty() {
            let second = state.second_model().map_or("하지 않음".to_owned(), |model| model.name.to_owned());
            let row = Row::new(SECOND, "말이 끝나면 다시 받아쓰기").value(second).opens(Act::Show(Window::Second));
            let note = state.second.note();
            rows.push(if note.is_empty() { row } else { row.detail(note) });
        }
        rows.extend([
            Row::new(LANGUAGE, "언어").value(language).opens(Act::Show(Window::Language)),
            Row::new(DIARIZE, "화자 구분").detail("두 명 이상 말하면 화자를 표시합니다").switch(settings.diarize),
        ]);
        stack.group("받아쓰기", rows, living, room);

        let mut rows = vec![Row::new(CLEAN, "자동 포맷").switch(settings.clean)];
        // 켜 두었지만 언어 모델로는 정리하지 못하면, 할 수 있게 하는 곳을 연다.
        rows.extend(state.tidy_need().map(|need| {
            let models = Act::OpenAt(PageName::Models, row_of(Model::tidier()));
            Row::new(TIDY, TidyNeed::TITLE).detail(TidyNeed::DETAIL).value(need.label()).opens(models)
        }));
        if state.keyboard != Setup::Unsupported {
            rows.push(
                Row::new(DROP_STOP, "문장 끝 부호 빼기")
                    .detail("음성 키보드로 말한 글의 끝에 마침표와 느낌표를 넣지 않습니다")
                    .switch(settings.drop_stop),
            );
        }
        stack.group("글 정리", rows, living, room);

        let setup = match state.keyboard {
            Setup::Chosen => Some("사용 중"),
            Setup::On => Some("켜짐"),
            Setup::Off => Some("꺼짐"),
            Setup::Unsupported => None,
        };
        if let Some(setup) = setup {
            let set_up = Act::Do(Order::Ask(Command::SetUpKeyboard));
            let rows = vec![
                Row::new(KEYBOARD, "음성 키보드").detail("입력란에 말로 적습니다").value(setup).opens(set_up),
                Row::new(TYPING, "자판 및 입력 옵션").opens(Act::Open(PageName::Typing)),
                Row::new(GESTURES, "제스처 및 피드백").opens(Act::Open(PageName::Gestures)),
            ];
            stack.group("음성 키보드", rows, living, room);
        }

        let tape = Row::new(TAPE, "녹음도 저장").detail(describe_tape(settings.keep));
        let rows = vec![
            // 기록을 남기지 않으면 켜도 저장하지 않는다.
            match settings.keep {
                Keep::Never => tape.opens(Act::Show(Window::Keep)),
                _ => tape.switch(settings.tape),
            },
            Row::new(KEEP, "이 기기에 두는 기간").value(settings.keep.label()).opens(Act::Show(Window::Keep)),
            Row::new(ENDING, "회의가 끝난 것 같으면").value(settings.ending.label()).opens(Act::Show(Window::Ending)),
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
            DROP_STOP => (settings.drop_stop, Change::DropStop),
            TAPE => (settings.tape, Change::Tape),
            _ => return Vec::new(),
        };
        flip(!on, Command::Change(change(!on)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeCalendar;

    #[test]
    fn the_sound_can_be_turned_off_unless_nothing_is_kept() {
        let mut data = Data::new(Box::new(FakeCalendar));
        let acts = Settings::default().act("row", TAPE, &data, Time::ZERO);
        assert!(format!("{acts:?}").contains("Tape(false)"), "{acts:?}");
        data.state.settings.apply(Change::Tape(false));
        let acts = Settings::default().act("row", TAPE, &data, Time::ZERO);
        assert!(format!("{acts:?}").contains("Tape(true)"), "{acts:?}");
        assert_ne!(describe_tape(Keep::Never), describe_tape(Keep::Forever));
    }
}
