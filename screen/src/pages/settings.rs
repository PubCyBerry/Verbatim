//! 설정.

use verbatim_core::{
    appearance::Appearance,
    catalog,
    ipc::Command,
    keyboard::Setup,
    record::{Keep, describe_tape},
    say::{self, Locale, terms},
    settings::Change,
    state::{Second, State},
};

use crate::{
    data::Data,
    item::{Act, Order},
    page::{Page, PageName, Plan, Room, Window},
    pages::models::WRITERS,
    stage::Time,
    widgets::{Living, Row, Stack, flip},
};

const MODEL: u64 = 1;
const LANGUAGE: u64 = 2;
const CLEAN: u64 = 3;
const KEYBOARD: u64 = 5;
const DROP_STOP: u64 = 6;
const KEEP: u64 = 7;
const CLEAR: u64 = 8;
const GESTURES: u64 = 10;
const TIDY: u64 = 11;
const TAPE: u64 = 13;
const TYPING: u64 = 14;
const ENDING: u64 = 15;
const AUTOFILL: u64 = 16;
const LOCALE: u64 = 17;
const APPEARANCE: u64 = 18;
const SETTLE: u64 = 19;

#[derive(Default)]
pub struct Settings {
    living: Living,
}

impl Page for Settings {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let (state, settings, living) = (&data.state, &data.state.settings, &mut self.living);
        let mut stack = Stack::new(room);
        stack.title(terms::settings(), room);

        // 모르는 언어로 바뀌어도 되돌릴 곳을 찾을 수 있게 맨 앞에 둔다.
        let locale = settings.locale.map_or_else(|| Appearance::System.label(), Locale::name);
        let appearance = Row::new(APPEARANCE, terms::appearance()).value(settings.appearance.label());
        let rows = vec![
            Row::new(LOCALE, terms::locale()).value(locale).opens(Act::Show(Window::Locale)),
            appearance.opens(Act::Show(Window::Appearance)),
        ];
        stack.group(say::settings::display(), rows, living, room);

        let language = catalog::language_label(settings.language.as_deref());
        let mut rows = vec![
            Row::new(MODEL, say::settings::model()).value(settings.model.label()).opens(Act::Open(PageName::Models)),
            Row::new(LANGUAGE, terms::language()).value(language).opens(Act::Show(Window::Language)),
        ];
        rows.extend(settle(state));
        stack.group(terms::dictation(), rows, living, room);

        let mut rows = vec![Row::new(CLEAN, terms::auto_format()).switch(settings.clean)];
        // 켜 두었지만 언어 모델로는 정리하지 못하면, 할 수 있게 하는 곳을 연다.
        rows.extend(state.tidy_need().map(|need| {
            let models = Act::OpenAt(PageName::Models, WRITERS);
            let row = Row::new(TIDY, say::models::tidy_title()).value(need.label()).opens(models);
            if state.keyboard == Setup::Unsupported { row } else { row.detail(say::models::tidy_detail()) }
        }));
        if state.keyboard != Setup::Unsupported {
            rows.push(
                Row::new(DROP_STOP, terms::drop_stop())
                    .detail(say::settings::drop_stop_note())
                    .switch(settings.drop_stop),
            );
        }
        stack.group(terms::tidying(), rows, living, room);

        let setup = match state.keyboard {
            Setup::Chosen => Some(terms::in_use()),
            Setup::On => Some(say::settings::keyboard_on()),
            Setup::Off => Some(say::settings::keyboard_off()),
            Setup::Unsupported => None,
        };
        if let Some(setup) = setup {
            let set_up = Act::Do(Order::Ask(Command::SetUpKeyboard));
            let autofill = Row::new(AUTOFILL, terms::autofill()).opens(Act::Open(PageName::Autofill));
            let rows = vec![
                Row::new(KEYBOARD, say::settings::keyboard_setup()).value(setup).opens(set_up),
                Row::new(TYPING, terms::typing()).opens(Act::Open(PageName::Typing)),
                Row::new(GESTURES, terms::gestures()).opens(Act::Open(PageName::Gestures)),
                match &state.autofill {
                    Some(name) => autofill.value(name),
                    None => autofill,
                },
            ];
            stack.group(say::settings::keyboard(), rows, living, room);
        }

        let tape = Row::new(TAPE, terms::save_recording()).detail(describe_tape(settings.keep));
        let rows = vec![
            // 기록을 남기지 않으면 켜도 저장하지 않는다.
            match settings.keep {
                Keep::Never => tape.opens(Act::Show(Window::Keep)),
                _ => tape.switch(settings.tape),
            },
            Row::new(KEEP, terms::keep_for()).value(settings.keep.label()).opens(Act::Show(Window::Keep)),
            Row::new(ENDING, terms::auto_stop()).value(settings.ending.label()).opens(Act::Show(Window::Ending)),
            Row::new(CLEAR, say::settings::delete_all()).opens(Act::Show(Window::ClearRecords)),
        ];
        stack.group(terms::records(), rows, living, room);
        stack.finish(room)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let settings = &data.state.settings;
        let (on, change): (bool, fn(bool) -> Change) = match number {
            CLEAN => (settings.clean, Change::Clean),
            DROP_STOP => (settings.drop_stop, Change::DropStop),
            TAPE => (settings.tape, Change::Tape),
            SETTLE => (settings.settles, Change::Settles),
            _ => return Vec::new(),
        };
        flip(!on, Command::Change(change(!on)))
    }
}

/// 말이 끝난 글을 더 정확한 모델로 확정하는 줄. 지금 쓰는 모델보다 정확한 것을 받아 두지 않았으면 받는 곳을 열고, 목록에도 없으면 두지 않는다.
fn settle(state: &State) -> Option<Row> {
    state.more_accurate().next()?;
    let row = Row::new(SETTLE, say::home::settle_with());
    let model = catalog::ACCURATE;
    if state.most_accurate().is_none() {
        let row = row.detail(say::home::settle_note());
        return Some(match state.model(model).file.transfer {
            Some(transfer) => row.progress(transfer),
            None => row.value(terms::download()).opens(Act::Show(Window::Model(model))),
        });
    }
    let on = state.settings.settles;
    // 켜 두었지만 쓰지 못하면 설명 대신 까닭을 적는다.
    let stuck = on && matches!(state.second, Second::Short | Second::Slow | Second::Failed);
    Some(row.detail(if stuck { state.second.note() } else { say::home::settle_note() }).switch(on))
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
