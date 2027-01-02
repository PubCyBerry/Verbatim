//! 페이지마다 파일 하나.

pub mod about;
pub mod autofill;
mod compare;
mod dictation;
pub mod dictionary;
mod finder;
mod gestures;
pub mod history;
pub(crate) mod home;
mod models;
pub mod people;
pub mod phrases;
mod record;
mod settings;
mod shortcut;
pub mod sound;
mod typing;

use crate::{
    data::Data,
    page::{Page, PageName},
};

pub fn open(name: PageName, data: &Data) -> Box<dyn Page> {
    match name {
        PageName::Home => Box::<home::Home>::default(),
        PageName::History => Box::<history::History>::default(),
        PageName::Dictionary => Box::<dictionary::Dictionary>::default(),
        PageName::Settings => Box::<settings::Settings>::default(),
        PageName::Models => Box::new(models::Models::speech()),
        PageName::Writers => Box::new(models::Models::writers()),
        PageName::About => Box::<about::About>::default(),
        PageName::Compare => Box::<compare::Compare>::default(),
        PageName::Autofill => Box::<autofill::Autofill>::default(),
        PageName::People => Box::<people::People>::default(),
        PageName::Gestures => Box::<gestures::Gestures>::default(),
        PageName::Typing => Box::<typing::Typing>::default(),
        PageName::Shortcut => Box::<shortcut::Shortcut>::default(),
        PageName::Dictation => Box::new(dictation::Dictation::new(data)),
        PageName::Record(id) => Box::new(record::Record::new(id)),
    }
}
