//! 여러 값 가운데 하나를 고르는 패널의 내용.

use std::time::Duration;

use verbatim_core::{
    catalog::LANGUAGES,
    haptic::Haptic,
    ipc::Command,
    keys::{Gestures, Hangul, Pace, Switch},
    record::Keep,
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
    /// 첫째 값의 이름 아래에 적는 설명.
    detail: fn(&State) -> String,
    read: fn(&Settings) -> T,
    change: fn(&Settings, T) -> Change,
    /// 이 값으로 바꾸면 되돌릴 수 없어 먼저 물어야 할 때 여는 창.
    asks: fn(&Data, &T) -> Option<Window>,
    /// 방금 고른 값. 앱이 답하기 전에 바로 표시한다.
    picked: Option<T>,
    closes: Option<Time>,
}

pub fn language() -> Choices<Option<String>> {
    Choices {
        title: "언어",
        options: LANGUAGES.iter().map(|language| (language.code.map(str::to_owned), language.label)).collect(),
        detail: State::heard_names,
        read: |settings| settings.language.clone(),
        change: |_, value| Change::Language(value),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

pub fn keep() -> Choices<Keep> {
    Choices {
        title: "기록을 두는 기간",
        options: Keep::ALL.map(|keep| (keep, keep.label())).to_vec(),
        detail: |_| String::new(),
        read: |settings| settings.keep,
        change: |_, value| Change::Keep(value),
        asks: |data, &keep| {
            let asks = keep.asking(&data.records, data.state.learned, data.calendar.now()).is_some();
            asks.then_some(Window::Shorten(keep))
        },
        picked: None,
        closes: None,
    }
}

pub fn hangul() -> Choices<Hangul> {
    Choices {
        title: "한글 자판",
        options: Hangul::ALL.map(|hangul| (hangul, hangul.label())).to_vec(),
        detail: |_| String::new(),
        read: |settings| settings.hangul,
        change: |_, value| Change::Hangul(value),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

pub fn switch() -> Choices<Switch> {
    Choices {
        title: "언어 변경 방법",
        options: Switch::ALL.map(|switch| (switch, switch.label())).to_vec(),
        detail: |_| String::new(),
        read: |settings| settings.gestures.switch,
        change: |settings, switch| Change::Gestures(Gestures { switch, ..settings.gestures }),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

pub fn pace() -> Choices<Pace> {
    Choices {
        title: "지우기 속도",
        options: Pace::ALL.map(|pace| (pace, pace.label())).to_vec(),
        detail: |_| String::new(),
        read: |settings| settings.gestures.erase,
        change: |settings, erase| Change::Gestures(Gestures { erase, ..settings.gestures }),
        asks: |_, _| None,
        picked: None,
        closes: None,
    }
}

impl<T: Clone + PartialEq> Choices<T> {
    fn chosen(&self, data: &Data) -> T {
        self.picked.clone().unwrap_or_else(|| (self.read)(&data.state.settings))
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
            let detail = if i == 0 { (self.detail)(&data.state) } else { String::new() };
            let item = choice(id, name, &detail, *value == chosen, lined, (0.0, y, width), act, room);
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
