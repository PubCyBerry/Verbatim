//! 화면 낭독기가 읽을 항목과, 바뀐 것 가운데 알릴 일. 음성 키보드와 앱의 화면이 함께 쓴다.
//!
//! 시스템에 알리는 것은 앱의 `reader.rs`가 한다. 번호는 Android의 것이다.

use crate::paint::Rect;

/// AccessibilityNodeInfo.ACTION_*
pub const CLICK: i32 = 16;
pub const HOLD: i32 = 32;
/// 막대는 값을 올리고 내리고, 화면은 한 화면쯤 민다.
pub const FORWARD: i32 = 4096;
pub const BACKWARD: i32 = 8192;
pub const FOCUS: i32 = 64;
pub const CLEAR_FOCUS: i32 = 128;

/// AccessibilityEvent.TYPE_*
const CLICKED: i32 = 0x1;
const HELD: i32 = 0x2;
const HOVER_ENTER: i32 = 0x80;
const HOVER_EXIT: i32 = 0x100;
pub const CONTENT_CHANGED: i32 = 0x800;
pub const FOCUSED: i32 = 0x8000;
const UNFOCUSED: i32 = 0x1_0000;

/// 여럿 가운데 하나를 고르는 것의 클래스.
pub const RADIO: &str = "android.widget.RadioButton";

/// 항목 하나.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: i32,
    /// View의 왼쪽 위에서 잰 자리(px).
    pub rect: Rect,
    /// 화면 낭독기가 역할을 아는 시스템의 클래스.
    pub class: &'static str,
    pub name: String,
    /// 이름을 보이는 글로 알릴지 여부. 아니면 그림의 설명으로 알린다.
    pub is_text: bool,
    pub value: Option<String>,
    pub check: Check,
    pub heading: bool,
    pub enabled: bool,
    pub clicks: bool,
    pub holds: bool,
    /// 막대로 고르는 값의 처음과 끝, 지금 값.
    pub range: Option<(f32, f32, f32)>,
    /// 바뀌면 초점이 없어도 읽을지 여부.
    pub live: bool,
    /// 글을 적는 키인지 여부. 화면 낭독기의 설정에 따라 손을 떼는 것만으로 누르게 한다.
    pub types: bool,
    /// 누르기와 따로 고를 수 있는 일의 번호와 이름.
    pub more: Option<(i32, &'static str)>,
}

/// 켜졌는지를 알리는 방법.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    None,
    /// 켜고 끄거나 여럿 가운데 고르는 것.
    Checked(bool),
    /// 지금 보고 있는 탭.
    Selected(bool),
}

impl Entry {
    /// 누르는 버튼.
    pub fn button(id: i32, rect: Rect, name: String) -> Self {
        Self {
            id,
            rect,
            class: "android.widget.Button",
            name,
            is_text: false,
            value: None,
            check: Check::None,
            heading: false,
            enabled: true,
            clicks: true,
            holds: false,
            range: None,
            live: false,
            types: false,
            more: None,
        }
    }

    /// 이름 뒤에 읽는 지금 상태. 켜고 끄는 것은 상태를 글로도 적어야 화면 낭독기가 바뀐 것을 읽는다.
    pub fn state(&self) -> Option<String> {
        let on = match self.check {
            Check::Checked(on) if self.class == RADIO => Some(if on { "선택됨" } else { "선택 안 됨" }),
            Check::Checked(on) => Some(if on { "켜짐" } else { "꺼짐" }),
            Check::Selected(_) | Check::None => None,
        };
        match (&self.value, on) {
            (Some(value), Some(on)) => Some(format!("{value}, {on}")),
            (value, on) => value.clone().or(on.map(str::to_owned)),
        }
    }

    /// 눌러서 상태를 바꾸는 것인지 여부. 진행률이나 시간처럼 저절로 바뀌는 것은 그때마다 읽으면 다른 말을 끊는다.
    fn is_set_by_hand(&self) -> bool {
        self.range.is_some() || matches!(self.check, Check::Checked(_))
    }
}

/// 화면 낭독기에 알릴 일.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// `AccessibilityEvent`의 종류와 그 일이 일어난 항목.
    One(i32, Entry),
    /// 초점이 있는 것의 상태가 바뀌었다.
    State(Entry),
    /// 읽을 것이 바뀌었다.
    Content,
}

/// 화면 낭독기가 가리키는 것과 손가락이 닿아 있는 것, 그리고 아직 알리지 않은 일.
#[derive(Debug, Default)]
pub struct Focus {
    /// 마지막으로 본 모습이다. 없어진 뒤에도 자리를 안다.
    focused: Option<Entry>,
    hovered: Option<i32>,
    told: Vec<Told>,
}

impl Focus {
    /// 읽을 것이 `entries`로 바뀌었다. 시스템도 초점을 기억하므로, 초점이 있던 항목이 없어졌을 때만 지운다.
    ///
    /// 글을 적는 키는 판이 바뀌면 없어진다. 초점을 잃으면 처음부터 다시 찾아야 하므로 그 자리에 놓인 키로 옮긴다.
    pub fn changed(&mut self, entries: impl FnOnce() -> Vec<Entry>) {
        if self.focused.is_some() || self.hovered.is_some() {
            let entries = entries();
            let find = |id: i32| entries.iter().find(|entry| entry.id == id);
            self.hovered = self.hovered.filter(|id| find(*id).is_some());
            if let Some(old) = self.focused.take() {
                let (x, y) = old.rect.center();
                let beneath = || entries.iter().find(|entry| old.types && entry.types && entry.rect.contains(x, y));
                self.focused = find(old.id).cloned();
                if let Some(now) =
                    self.focused.as_ref().filter(|now| now.is_set_by_hand() && now.state() != old.state())
                {
                    self.told.push(Told::State(now.clone()));
                }
                if self.focused.is_none()
                    && let Some(new) = beneath()
                {
                    self.focused = Some(new.clone());
                    self.told.push(Told::One(FOCUSED, new.clone()));
                }
            }
        }
        self.told.push(Told::Content);
    }

    /// 초점이 있는 항목의 가운데.
    pub fn at(&self) -> Option<(f32, f32)> {
        self.focused.as_ref().map(|entry| entry.rect.center())
    }

    /// 초점이 없어도 읽을 것 가운데 새로 생기거나 바뀐 것을 알린다.
    pub fn spoke(&mut self, before: &[Entry], now: &[Entry]) {
        let news = now.iter().filter(|entry| {
            entry.live
                && !before
                    .iter()
                    .any(|old| old.id == entry.id && (&old.name, &old.value) == (&entry.name, &entry.value))
        });
        self.told.extend(news.map(|entry| Told::One(CONTENT_CHANGED, entry.clone())));
    }

    /// 초점이 없어도 `entry`를 읽게 한다. 같은 글을 다시 알려도 읽는다.
    pub fn speak(&mut self, entry: Entry) {
        self.told.push(Told::One(CONTENT_CHANGED, entry));
    }

    /// 화면을 더듬는 손가락이 `at`에 있다. 화면을 떠났으면 `None`.
    pub fn hover(&mut self, entries: &[Entry], at: Option<(f32, f32)>) {
        // 뒤에 적은 것이 위에 있다.
        let next = at.and_then(|(x, y)| entries.iter().rev().find(|entry| entry.rect.contains(x, y)));
        let next = next.map(|entry| entry.id);
        let last = std::mem::replace(&mut self.hovered, next);
        if last != next {
            self.tell(HOVER_ENTER, next, entries);
            self.tell(HOVER_EXIT, last, entries);
        }
    }

    fn tell(&mut self, kind: i32, id: Option<i32>, entries: &[Entry]) {
        let entry = entries.iter().find(|entry| Some(entry.id) == id);
        self.told.extend(entry.map(|entry| Told::One(kind, entry.clone())));
    }

    /// 화면 낭독기가 시킨 일을 한다. 초점을 옮기는 것 말고는 `act`가 하고, 하지 못하면 `false`를 돌려준다.
    pub fn perform(&mut self, entries: &[Entry], id: i32, action: i32, act: impl FnOnce() -> bool) -> bool {
        match action {
            FOCUS if !self.is_on(id) => {
                let Some(entry) = entries.iter().find(|entry| entry.id == id) else { return false };
                self.focused = Some(entry.clone());
                self.tell(FOCUSED, Some(id), entries);
            }
            CLEAR_FOCUS if self.is_on(id) => {
                self.focused = None;
                self.tell(UNFOCUSED, Some(id), entries);
            }
            FOCUS | CLEAR_FOCUS => return false,
            _ => {
                if !act() {
                    return false;
                }
                match action {
                    CLICK => self.tell(CLICKED, Some(id), entries),
                    HOLD => self.tell(HELD, Some(id), entries),
                    _ => {}
                }
            }
        }
        true
    }

    /// 초점이 있는 항목.
    pub fn focused(&self) -> Option<&Entry> {
        self.focused.as_ref()
    }

    pub fn is_on(&self, id: i32) -> bool {
        self.focused.as_ref().is_some_and(|entry| entry.id == id)
    }

    /// 알릴 일을 가져간다.
    pub fn take(&mut self) -> Vec<Told> {
        std::mem::take(&mut self.told)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn switch(on: bool) -> Entry {
        let class = "android.widget.Switch";
        Entry {
            class,
            check: Check::Checked(on),
            ..Entry::button(1, Rect::new(0.0, 0.0, 50.0, 50.0), "진동".to_owned())
        }
    }

    /// `old`에 초점을 두고 `new`로 바뀌었을 때 알리는 상태.
    fn told(old: Entry, new: Entry) -> Vec<Option<String>> {
        let mut focus = Focus::default();
        focus.perform(std::slice::from_ref(&old), old.id, FOCUS, || false);
        focus.take();
        focus.changed(|| vec![new]);
        let state = |told| if let Told::State(entry) = told { Some(entry.state()) } else { None };
        focus.take().into_iter().filter_map(state).collect()
    }

    #[test]
    fn the_new_state_of_what_was_pressed_is_told() {
        assert_eq!(told(switch(false), switch(true)), [Some("켜짐".to_owned())]);
        assert_eq!(told(switch(true), switch(true)), []);
        let radio = |on| Entry { class: RADIO, ..switch(on) };
        assert_eq!(told(radio(false), radio(true)), [Some("선택됨".to_owned())]);
        let slider = |value: &str, at| Entry {
            check: Check::None,
            range: Some((0.0, 9.0, at)),
            value: Some(value.to_owned()),
            ..switch(false)
        };
        assert_eq!(told(slider("4", 4.0), slider("5", 5.0)), [Some("5".to_owned())]);
    }

    #[test]
    fn the_focus_stays_when_told_to_go_to_what_is_gone() {
        let mut focus = Focus::default();
        assert!(focus.perform(&[switch(true)], 1, FOCUS, || false));
        assert!(!focus.perform(&[switch(true)], 2, FOCUS, || false));
        assert!(focus.is_on(1));
    }

    #[test]
    fn what_changes_by_itself_is_not_told() {
        let playing = |at: &str| Entry { check: Check::None, value: Some(at.to_owned()), ..switch(false) };
        assert_eq!(told(playing("0:01"), playing("0:02")), []);
    }

    #[test]
    fn only_a_key_hands_its_focus_to_what_took_its_place() {
        let lands = |types: bool| {
            let entry =
                |id, types| Entry { types, ..Entry::button(id, Rect::new(0.0, 0.0, 9.0, 9.0), "가".to_owned()) };
            let mut focus = Focus::default();
            focus.perform(&[entry(1, types)], 1, FOCUS, || false);
            focus.changed(|| vec![entry(2, true)]);
            focus.focused().map(|entry| entry.id)
        };
        assert_eq!((lands(true), lands(false)), (Some(2), None));
    }
}
