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
    options: Vec<(T, String)>,
    read: fn(&State) -> T,
    change: fn(&Settings, T) -> Change,
    /// 이 값으로 바꾸면 되돌릴 수 없어 먼저 물어야 할 때 여는 창.
    asks: fn(&Data, &T) -> Option<Window>,
    /// 방금 고른 값. 앱이 답하기 전에 바로 표시한다.
    picked: Option<T>,
    closes: Option<Time>,
}

pub fn language() -> Choices<Option<String>> {
    Choices {
        title: terms::language(),
        options: LANGUAGES
            .iter()
            .map(|language| (language.code.map(str::to_owned), language.label().to_owned()))
            .collect(),
        read: |state| state.settings.language.clone(),
        change: |_, value| Change::Language(value),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

/// 화면 언어. 확인한 번역만 고를 수 있다.
pub fn locale() -> Choices<Option<Locale>> {
    let phone = (None, say::settings::follow_phone().to_owned());
    Choices {
        title: terms::locale(),
        options: [phone].into_iter().chain(OFFERED.iter().map(|&one| (Some(one), one.name().to_owned()))).collect(),
        read: |state| state.settings.locale,
        change: |_, value| Change::Locale(value),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

/// 넓은 화면을 세로와 가로로 들었을 때 가운데 자판을 나누는 때.
pub fn split() -> Choices<[bool; 2]> {
    Choices {
        title: say::settings::split(),
        options: SPLITS.map(|splits| (splits, split_label(splits).to_owned())).to_vec(),
        read: |state| state.settings.splits(),
        change: |_, value| Change::Split(value),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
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
        title: say::settings::keep_records(),
        options: Keep::ALL.map(|keep| (keep, keep.label().to_owned())).to_vec(),
        read: |state| state.settings.keep,
        change: |_, value| Change::Keep(value),
        asks: |data, &keep| data.asking(keep).is_some().then_some(Window::Shorten(keep)),
        picked: None,
        closes: None,
    }
}

pub fn ending() -> Choices<Ending> {
    Choices {
        title: terms::auto_stop(),
        options: Ending::ALL.map(|ending| (ending, ending.label().to_owned())).to_vec(),
        read: |state| state.settings.ending,
        change: |_, value| Change::Ending(value),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

pub fn appearance() -> Choices<Appearance> {
    Choices {
        title: terms::appearance(),
        options: Appearance::ALL.map(|appearance| (appearance, appearance.label().to_owned())).to_vec(),
        read: |state| state.settings.appearance,
        change: |_, value| Change::Appearance(value),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

pub fn hangul() -> Choices<Hangul> {
    Choices {
        title: terms::korean_layout(),
        options: Hangul::ALL.map(|hangul| (hangul, hangul.label().to_owned())).to_vec(),
        read: |state| state.settings.hangul,
        change: |_, value| Change::Hangul(value),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

pub fn switch() -> Choices<Switch> {
    Choices {
        title: terms::switch_languages(),
        options: Switch::ALL.map(|switch| (switch, switch.label().to_owned())).to_vec(),
        read: |state| state.settings.gestures.switch,
        change: |settings, switch| Change::Gestures(Gestures { switch, ..settings.gestures }),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

pub fn grip() -> Choices<Grip> {
    Choices {
        title: terms::one_hand(),
        options: Grip::ALL.map(|grip| (grip, grip.label().to_owned())).to_vec(),
        read: |state| state.settings.gestures.grip,
        change: |settings, grip| Change::Gestures(Gestures { grip, ..settings.gestures }),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

pub fn pace() -> Choices<Pace> {
    Choices {
        title: terms::erase_speed(),
        options: Pace::ALL.map(|pace| (pace, pace.label().to_owned())).to_vec(),
        read: |state| state.settings.gestures.erase,
        change: |settings, erase| Change::Gestures(Gestures { erase, ..settings.gestures }),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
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
