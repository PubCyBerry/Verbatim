//! 여러 값 가운데 하나를 고르는 패널의 내용.

use std::time::Duration;

use verbatim_core::{
    appearance::Appearance,
    catalog::LANGUAGES,
    ending::Ending,
    haptic::Haptic,
    ipc::Command,
    keys::{Gestures, Grip, Hangul, Pace, Switch},
    record::Keep,
    say::{self, Locale, OFFERED, terms},
    settings::{Change, Settings},
    state::State,
};

use super::Body;
use crate::{
    data::Data,
    item::{Act, Id, Item, Order},
    page::{Room, Window},
    stage::Time,
    widgets::choice,
};

/// 고른 값에 표시가 옮겨 간 것을 보여 준 뒤 창을 닫을 때까지의 시간.
const CHOSEN: Duration = Duration::from_millis(140);

pub struct Choices<T> {
    title: &'static str,
    options: Vec<(T, &'static str)>,
    read: fn(&State) -> T,
    change: fn(&Settings, T) -> Change,
    /// 이 값으로 바꾸면 되돌릴 수 없어 먼저 물어야 할 때 여는 창.
    asks: fn(&Data, &T) -> Option<Window>,
    /// 방금 고른 값. 앱이 답하기 전에 바로 표시한다.
    picked: Option<T>,
    closes: Option<Time>,
}

impl<T> Choices<T> {
    fn new(
        title: &'static str,
        options: impl IntoIterator<Item = (T, &'static str)>,
        read: fn(&State) -> T,
        change: fn(&Settings, T) -> Change,
    ) -> Self {
        let options = options.into_iter().collect();
        Self { title, options, read, change, asks: |_, _| None, picked: None, closes: None }
    }
}

pub fn language() -> Choices<Option<String>> {
    Choices::new(
        terms::language(),
        LANGUAGES.iter().map(|language| (language.code.map(str::to_owned), language.label())),
        |state| state.settings.language.clone(),
        |_, value| Change::Language(value),
    )
}

/// 화면 언어. 확인한 번역만 고를 수 있다.
pub fn locale() -> Choices<Option<Locale>> {
    let phone = (None, Appearance::System.label());
    Choices::new(
        terms::locale(),
        [phone].into_iter().chain(OFFERED.iter().map(|&one| (Some(one), one.name()))),
        |state| state.settings.locale,
        |_, value| Change::Locale(value),
    )
}

/// 넓은 화면을 세로와 가로로 들었을 때 가운데 자판을 나누는 때.
pub fn split() -> Choices<[bool; 2]> {
    Choices::new(
        say::settings::split(),
        SPLITS.map(|splits| (splits, split_label(splits))),
        |state| state.settings.splits(),
        |_, value| Change::Split(value),
    )
}

const SPLITS: [[bool; 2]; 4] = [[false, false], [true, false], [false, true], [true, true]];

pub fn split_label(splits: [bool; 2]) -> &'static str {
    match splits {
        [false, false] => say::settings::split_never(),
        [true, false] => say::settings::split_tall(),
        [false, true] => say::settings::split_wide(),
        [true, true] => say::settings::split_both(),
    }
}

pub fn keep() -> Choices<Keep> {
    Choices {
        asks: |data, &keep| data.asking(keep).is_some().then_some(Window::Shorten(keep)),
        ..Choices::new(
            terms::keep_for(),
            Keep::ALL.map(|keep| (keep, keep.label())),
            |state| state.settings.keep,
            |_, value| Change::Keep(value),
        )
    }
}

pub fn ending() -> Choices<Ending> {
    Choices::new(
        terms::auto_stop(),
        Ending::ALL.map(|ending| (ending, ending.label())),
        |state| state.settings.ending,
        |_, value| Change::Ending(value),
    )
}

pub fn appearance() -> Choices<Appearance> {
    Choices::new(
        terms::appearance(),
        Appearance::ALL.map(|appearance| (appearance, appearance.label())),
        |state| state.settings.appearance,
        |_, value| Change::Appearance(value),
    )
}

pub fn hangul() -> Choices<Hangul> {
    Choices::new(
        terms::korean_layout(),
        Hangul::ALL.map(|hangul| (hangul, hangul.label())),
        |state| state.settings.hangul,
        |_, value| Change::Hangul(value),
    )
}

pub fn switch() -> Choices<Switch> {
    Choices::new(
        terms::switch_languages(),
        Switch::ALL.map(|switch| (switch, switch.label())),
        |state| state.settings.gestures.switch,
        |settings, switch| Change::Gestures(Gestures { switch, ..settings.gestures }),
    )
}

pub fn grip() -> Choices<Grip> {
    Choices::new(
        terms::one_hand(),
        Grip::ALL.map(|grip| (grip, grip.label())),
        |state| state.settings.gestures.grip,
        |settings, grip| Change::Gestures(Gestures { grip, ..settings.gestures }),
    )
}

pub fn pace() -> Choices<Pace> {
    Choices::new(
        terms::erase_speed(),
        Pace::ALL.map(|pace| (pace, pace.label())),
        |state| state.settings.gestures.erase,
        |settings, erase| Change::Gestures(Gestures { erase, ..settings.gestures }),
    )
}

impl<T: Clone + PartialEq> Choices<T> {
    fn chosen(&self, data: &Data) -> T {
        self.picked.clone().unwrap_or_else(|| (self.read)(&data.state))
    }
}

impl<T: Clone + PartialEq> Body for Choices<T> {
    fn title(&self, _: &Data) -> String {
        self.title.to_owned()
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let (chosen, mut y) = (self.chosen(data), 0.0);
        let mut items = Vec::new();
        for (i, (value, name)) in self.options.iter().enumerate() {
            let (id, act) = (Id("choice", i as u64), Act::Own("choose", i as u64));
            let lined = i + 1 < self.options.len();
            let item = choice(id, name, "", *value == chosen, lined, (0.0, y, width), act, room);
            y += item.rect.h;
            items.push(item);
        }
        (items, y)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, now: Time) -> Vec<Act> {
        let Some((value, _)) = self.options.get(number as usize) else { return Vec::new() };
        if *value == self.chosen(data) {
            self.closes = Some(now + CHOSEN);
            return Vec::new();
        }
        if let Some(window) = (self.asks)(data, value) {
            return vec![Act::Do(Order::Feel(Haptic::Tick)), Act::Back, Act::Show(window)];
        }
        self.closes = Some(now + CHOSEN);
        self.picked = Some(value.clone());
        let change = Command::Change((self.change)(&data.state.settings, value.clone()));
        vec![Act::Do(Order::Feel(Haptic::Tick)), Act::Do(Order::Ask(change))]
    }

    fn closes(&self) -> Option<Time> {
        self.closes
    }
}
