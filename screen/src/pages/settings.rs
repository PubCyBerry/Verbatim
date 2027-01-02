//! 설정.

use verbatim_core::{
    appearance::Appearance,
    catalog,
    ipc::Command,
    keyboard::Setup,
    record::Keep,
    say::{self, Locale, terms},
    settings::Change,
    state::TidyNeed,
};

use crate::{
    data::Data,
    item::{Act, Order},
    page::{Page, PageName, Plan, Room, Window},
    pages::about::VERSION,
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
const WRITER: u64 = 11;
const TAPE: u64 = 13;
const TYPING: u64 = 14;
const ENDING: u64 = 15;
const AUTOFILL: u64 = 16;
const LOCALE: u64 = 17;
const APPEARANCE: u64 = 18;
const ABOUT: u64 = 20;
const LEARN: u64 = 21;
const PEOPLE: u64 = 22;

#[derive(Default)]
pub struct Settings {
    living: Living,
}

impl Page for Settings {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let (state, settings, living) = (&data.state, &data.state.settings, &mut self.living);
        let mut stack = Stack::new(room);
        stack.title(terms::settings(), room);

        let writer = match state.writer_model() {
            Some(model) => model.label().to_owned(),
            None => state.writer_need().map_or_else(String::new, TidyNeed::label),
        };
        let rows = vec![
            Row::new(MODEL, say::settings::model()).value(settings.model.label()).opens(Act::Open(PageName::Models)),
            Row::new(WRITER, say::home::language_models()).value(writer).opens(Act::Open(PageName::Writers)),
        ];
        stack.group(terms::models(), rows, living, room);

        let language = catalog::language_label(settings.language.as_deref());
        let mut rows = vec![
            Row::new(LANGUAGE, terms::language()).value(language).opens(Act::Show(Window::Language)),
            Row::new(CLEAN, terms::auto_format()).detail(say::settings::clean_note()).switch(settings.clean),
            Row::new(LEARN, say::records::learn_fixes())
                .detail(say::records::learn_fixes_note())
                .switch(settings.lessons),
        ];
        if !data.people.is_empty() {
            let count = say::records::people_count(data.people.len());
            rows.push(Row::new(PEOPLE, say::records::people()).value(count).opens(Act::Open(PageName::People)));
        }
        if state.keyboard != Setup::Unsupported {
            rows.push(Row::new(DROP_STOP, terms::drop_stop()).switch(settings.drop_stop));
        }
        rows.push(Row::new(ENDING, terms::auto_stop()).value(settings.ending.label()).opens(Act::Show(Window::Ending)));
        stack.group(terms::dictation(), rows, living, room);

        if state.keyboard != Setup::Unsupported {
            let chosen = if state.keyboard == Setup::Chosen { terms::in_use() } else { say::settings::keyboard_off() };
            let set_up = Act::Do(Order::Ask(Command::SetUpKeyboard));
            let autofill = Row::new(AUTOFILL, terms::autofill()).opens(Act::Open(PageName::Autofill));
            let rows = vec![
                Row::new(KEYBOARD, say::settings::keyboard_setup()).value(chosen).opens(set_up),
                Row::new(TYPING, terms::typing()).opens(Act::Open(PageName::Typing)),
                Row::new(GESTURES, terms::gestures()).opens(Act::Open(PageName::Gestures)),
                match &state.autofill {
                    Some(name) => autofill.value(name),
                    None => autofill,
                },
            ];
            stack.group(say::settings::keyboard(), rows, living, room);
        }

        let tape = Row::new(TAPE, terms::save_recording());
        let rows = vec![
            // 기록을 남기지 않으면 켜도 저장하지 않는다.
            match settings.keep {
                Keep::Never => tape.detail(say::common::tape_not_kept()).opens(Act::Show(Window::Keep)),
                _ => tape.switch(settings.tape),
            },
            Row::new(KEEP, terms::keep_for()).value(settings.keep.label()).opens(Act::Show(Window::Keep)),
            Row::new(CLEAR, say::settings::delete_all()).opens(Act::Show(Window::ClearRecords)),
        ];
        stack.group(terms::records(), rows, living, room);

        let locale = settings.locale.map_or_else(|| Appearance::System.label(), Locale::name);
        let appearance = Row::new(APPEARANCE, terms::appearance()).value(settings.appearance.label());
        let rows = vec![
            Row::new(LOCALE, terms::locale()).value(locale).opens(Act::Show(Window::Locale)),
            appearance.opens(Act::Show(Window::Appearance)),
            Row::new(ABOUT, say::settings::about()).value(VERSION).opens(Act::Open(PageName::About)),
        ];
        stack.group(say::settings::general(), rows, living, room);
        stack.finish(room)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let settings = &data.state.settings;
        let (on, change): (bool, fn(bool) -> Change) = match number {
            CLEAN => (settings.clean, Change::Clean),
            LEARN => (settings.lessons, Change::Lessons),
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
    fn automatic_learning_is_turned_off_and_on_here() {
        let mut data = Data::new(Box::new(FakeCalendar));
        for on in [false, true] {
            let acts = Settings::default().act("row", LEARN, &data, Time::ZERO);
            assert!(format!("{acts:?}").contains(&format!("Lessons({on})")), "{acts:?}");
            data.state.settings.apply(Change::Lessons(on));
        }
    }

    #[test]
    fn the_sound_can_be_turned_off_unless_nothing_is_kept() {
        let mut data = Data::new(Box::new(FakeCalendar));
        let acts = Settings::default().act("row", TAPE, &data, Time::ZERO);
        assert!(format!("{acts:?}").contains("Tape(false)"), "{acts:?}");
        data.state.settings.apply(Change::Tape(false));
        let acts = Settings::default().act("row", TAPE, &data, Time::ZERO);
        assert!(format!("{acts:?}").contains("Tape(true)"), "{acts:?}");
    }
}
