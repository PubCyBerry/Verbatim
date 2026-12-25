//! 화면 낭독기에 View 안의 항목을 하나씩 따로 있는 것처럼 알려 준다. 음성 키보드와 앱의 화면이 함께 쓴다.
//!
//! 시스템은 알림을 받는 도중에 다시 View에 항목의 내용을 묻는다. 화면을 빌린 채로 [`tell`]을 부르면 답하지 못해 초점을 잃으므로,
//! 알릴 일을 [`Focus`]에 모아 두었다가 돌려준 뒤에 알린다.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{JObject, JValue},
};
use verbatim_core::paint::Rect;

use super::system_service;

/// AccessibilityNodeProvider.HOST_VIEW_ID. 항목이 아니라 View 자신을 가리킨다.
pub const HOST: i32 = -1;

/// AccessibilityNodeInfo.ACTION_*
pub const CLICK: i32 = 16;
pub const HOLD: i32 = 32;
/// 막대는 값을 올리고 내리고, 화면은 한 화면쯤 민다.
pub const FORWARD: i32 = 4096;
pub const BACKWARD: i32 = 8192;
const FOCUS: i32 = 64;
const CLEAR_FOCUS: i32 = 128;

/// AccessibilityEvent.TYPE_*
const CLICKED: i32 = 0x1;
const HELD: i32 = 0x2;
const HOVER_ENTER: i32 = 0x80;
const HOVER_EXIT: i32 = 0x100;
const CONTENT_CHANGED: i32 = 0x800;
const FOCUSED: i32 = 0x8000;
const UNFOCUSED: i32 = 0x1_0000;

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
}

/// 화면 낭독기에 알릴 일.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// `AccessibilityEvent`의 종류와 그 일이 일어난 항목.
    One(i32, Entry),
    /// 읽을 것이 바뀌었다.
    Content,
}

/// 화면 낭독기가 가리키는 것과 손가락이 닿아 있는 것, 그리고 아직 알리지 않은 일.
#[derive(Debug, Default)]
pub struct Focus {
    focused: Option<i32>,
    hovered: Option<i32>,
    told: Vec<Told>,
}

impl Focus {
    /// 읽을 것이 `entries`로 바뀌었다. 시스템도 초점을 기억하므로, 초점이 있던 항목이 없어졌을 때만 지운다.
    pub fn changed(&mut self, entries: impl FnOnce() -> Vec<Entry>) {
        if self.focused.is_some() || self.hovered.is_some() {
            let entries = entries();
            let here = |id: &i32| entries.iter().any(|entry| entry.id == *id);
            (self.focused, self.hovered) = (self.focused.filter(here), self.hovered.filter(here));
        }
        self.told.push(Told::Content);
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
            FOCUS if self.focused != Some(id) => {
                self.focused = Some(id);
                self.tell(FOCUSED, Some(id), entries);
            }
            CLEAR_FOCUS if self.focused == Some(id) => {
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

    pub fn is_on(&self, id: i32) -> bool {
        self.focused == Some(id)
    }

    /// 알릴 일을 가져간다.
    pub fn take(&mut self) -> Vec<Told> {
        std::mem::take(&mut self.told)
    }
}

fn call(env: &mut JNIEnv, object: &JObject, name: &str, form: &str, arguments: &[JValue]) -> JniResult<()> {
    env.call_method(object, name, form, arguments).map(drop)
}

/// 화면 낭독기처럼 화면의 내용을 읽는 서비스가 켜져 있는지 여부.
pub fn reads_aloud(env: &mut JNIEnv, context: &JObject) -> JniResult<bool> {
    env.with_local_frame(4, |env| {
        let manager = system_service(env, context, "accessibility")?;
        env.call_method(&manager, "isEnabled", "()Z", &[])?.z()
    })
}

/// 모아 둔 일을 알린다. 읽는 서비스가 없으면 아무것도 하지 않는다.
pub fn tell(env: &mut JNIEnv, view: &JObject, told: &[Told]) -> JniResult<()> {
    env.with_local_frame(64, |env| {
        let context = env.call_method(view, "getContext", "()Landroid/content/Context;", &[])?.l()?;
        if told.is_empty() || !reads_aloud(env, &context)? {
            return Ok(());
        }
        told.iter().try_for_each(|told| env.with_local_frame(16, |env| tell_one(env, view, &context, told)))
    })
}

fn tell_one(env: &mut JNIEnv, view: &JObject, context: &JObject, told: &Told) -> JniResult<()> {
    const EVENT: &str = "android/view/accessibility/AccessibilityEvent";
    let (kind, entry) = match told {
        Told::Content => {
            return call(env, view, "sendAccessibilityEvent", "(I)V", &[JValue::Int(CONTENT_CHANGED)]);
        }
        Told::One(kind, entry) => (*kind, entry),
    };
    let event = env.call_static_method(EVENT, "obtain", format!("(I)L{EVENT};"), &[JValue::Int(kind)])?.l()?;
    call(env, &event, "setSource", "(Landroid/view/View;I)V", &[view.into(), JValue::Int(entry.id)])?;
    if kind == CONTENT_CHANGED {
        // AccessibilityEvent.CONTENT_CHANGE_TYPE_TEXT | CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION
        call(env, &event, "setContentChangeTypes", "(I)V", &[JValue::Int(2 | 4)])?;
    }
    describe(env, context, &event, entry)?;
    let parent = env.call_method(view, "getParent", "()Landroid/view/ViewParent;", &[])?.l()?;
    if parent.is_null() {
        return Ok(());
    }
    let form = format!("(Landroid/view/View;L{EVENT};)Z");
    call(env, &parent, "requestSendAccessibilityEvent", &form, &[view.into(), (&event).into()])
}

/// `AccessibilityEvent`와 `AccessibilityNodeInfo`에 함께 있는 것을 적는다.
fn describe(env: &mut JNIEnv, context: &JObject, object: &JObject, entry: &Entry) -> JniResult<()> {
    const TEXT: &str = "(Ljava/lang/CharSequence;)V";
    let package = env.call_method(context, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
    call(env, object, "setPackageName", TEXT, &[(&package).into()])?;
    for (method, text) in [("setClassName", entry.class), ("setContentDescription", &entry.name)] {
        let text = env.new_string(text)?;
        call(env, object, method, TEXT, &[(&text).into()])?;
    }
    Ok(())
}

/// `createAccessibilityNodeInfo`가 돌려줄 것. `id`가 [`HOST`]면 View 자신이고, 없는 항목이면 `None`이다. `scrolls`는 View의 내용을
/// 밀 수 있는지 여부다.
pub fn node_info<'a>(
    env: &mut JNIEnv<'a>,
    view: &JObject,
    entries: &[Entry],
    id: i32,
    focused: bool,
    scrolls: bool,
) -> JniResult<Option<JObject<'a>>> {
    const INFO: &str = "android/view/accessibility/AccessibilityNodeInfo";
    if id == HOST {
        let form = format!("(Landroid/view/View;)L{INFO};");
        let info = env.call_static_method(INFO, "obtain", form, &[view.into()])?.l()?;
        call(env, view, "onInitializeAccessibilityNodeInfo", &format!("(L{INFO};)V"), &[(&info).into()])?;
        for entry in entries {
            let child = [view.into(), JValue::Int(entry.id)];
            call(env, &info, "addChild", "(Landroid/view/View;I)V", &child)?;
        }
        if scrolls {
            call(env, &info, "setScrollable", "(Z)V", &[JValue::Bool(1)])?;
            for action in [FORWARD, BACKWARD] {
                call(env, &info, "addAction", "(I)V", &[JValue::Int(action)])?;
            }
        }
        return Ok(Some(info));
    }
    let Some(entry) = entries.iter().find(|entry| entry.id == id) else { return Ok(None) };
    let form = format!("(Landroid/view/View;I)L{INFO};");
    let info = env.call_static_method(INFO, "obtain", form, &[view.into(), JValue::Int(id)])?.l()?;
    let context = env.call_method(view, "getContext", "()Landroid/content/Context;", &[])?.l()?;
    describe(env, &context, &info, entry)?;
    call(env, &info, "setParent", "(Landroid/view/View;)V", &[view.into()])?;
    const TEXT: &str = "(Ljava/lang/CharSequence;)V";
    if entry.is_text {
        let text = env.new_string(&entry.name)?;
        call(env, &info, "setText", TEXT, &[(&text).into()])?;
        call(env, &info, "setContentDescription", TEXT, &[(&JObject::null()).into()])?;
    }
    if let Some(value) = &entry.value {
        let value = env.new_string(value)?;
        call(env, &info, "setStateDescription", TEXT, &[(&value).into()])?;
    }
    if let Some((first, last, now)) = entry.range {
        const RANGE: &str = "android/view/accessibility/AccessibilityNodeInfo$RangeInfo";
        // RangeInfo.RANGE_TYPE_FLOAT
        let values = [JValue::Int(1), JValue::Float(first), JValue::Float(last), JValue::Float(now)];
        let range = env.call_static_method(RANGE, "obtain", format!("(IFFF)L{RANGE};"), &values)?.l()?;
        call(env, &info, "setRangeInfo", &format!("(L{RANGE};)V"), &[(&range).into()])?;
    }
    if entry.live {
        // View.ACCESSIBILITY_LIVE_REGION_POLITE
        call(env, &info, "setLiveRegion", "(I)V", &[JValue::Int(1)])?;
    }

    let corner = env.new_int_array(2)?;
    call(env, view, "getLocationOnScreen", "([I)V", &[(&corner).into()])?;
    let mut origin = [0; 2];
    env.get_int_array_region(&corner, 0, &mut origin)?;
    let rect = entry.rect;
    let [left, top, right, bottom] = [rect.x, rect.y, rect.x + rect.w, rect.y + rect.h].map(|side| side.round() as i32);
    for (method, [x, y]) in [("setBoundsInParent", [0, 0]), ("setBoundsInScreen", origin)] {
        let sides = [left + x, top + y, right + x, bottom + y].map(JValue::Int);
        let rect = env.new_object("android/graphics/Rect", "(IIII)V", &sides)?;
        call(env, &info, method, "(Landroid/graphics/Rect;)V", &[(&rect).into()])?;
    }
    let (checkable, checked, selected) = match entry.check {
        Check::None => (false, false, false),
        Check::Checked(on) => (true, on, false),
        Check::Selected(on) => (false, false, on),
    };
    for (method, on) in [
        ("setEnabled", entry.enabled),
        ("setVisibleToUser", true),
        ("setClickable", entry.clicks),
        ("setLongClickable", entry.holds),
        ("setFocusable", true),
        ("setCheckable", checkable),
        ("setChecked", checked),
        ("setSelected", selected),
        ("setHeading", entry.heading),
        ("setAccessibilityFocused", focused),
        ("setTextEntryKey", entry.types),
    ] {
        call(env, &info, method, "(Z)V", &[JValue::Bool(on.into())])?;
    }
    let slides = entry.range.is_some() && entry.enabled;
    let actions = [
        (CLICK, entry.clicks && entry.enabled),
        (HOLD, entry.holds && entry.enabled),
        (FORWARD, slides),
        (BACKWARD, slides),
        (FOCUS, !focused),
        (CLEAR_FOCUS, focused),
    ];
    for (action, _) in actions.into_iter().filter(|(_, can)| *can) {
        call(env, &info, "addAction", "(I)V", &[JValue::Int(action)])?;
    }
    if let Some((action, name)) = entry.more {
        const ACTION: &str = "android/view/accessibility/AccessibilityNodeInfo$AccessibilityAction";
        let name = env.new_string(name)?;
        let arguments = [JValue::Int(action), (&name).into()];
        let action = env.new_object(ACTION, "(ILjava/lang/CharSequence;)V", &arguments)?;
        call(env, &info, "addAction", &format!("(L{ACTION};)V"), &[(&action).into()])?;
    }
    Ok(Some(info))
}
