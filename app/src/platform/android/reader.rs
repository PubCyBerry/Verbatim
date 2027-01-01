//! 화면 낭독기에 View 안의 항목을 하나씩 따로 있는 것처럼 알려 준다. 음성 키보드와 앱의 화면이 함께 쓴다.
//!
//! 무엇을 알릴지는 [`verbatim_core::reader`]가 정한다. 시스템은 알림을 받는 도중에 다시 View에 항목의 내용을 묻는다. 화면을 빌린
//! 채로 [`tell`]을 부르면 답하지 못해 초점을 잃으므로, 알릴 일을 [`Focus`]에 모아 두었다가 돌려준 뒤에 알린다.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{JObject, JValue},
};
pub use verbatim_core::reader::{BACKWARD, CLICK, Check, Entry, FORWARD, Focus, HOLD, RADIO};
use verbatim_core::reader::{CLEAR_FOCUS, CONTENT_CHANGED, FOCUS, Told};

use super::system_service;

/// AccessibilityNodeProvider.HOST_VIEW_ID. 항목이 아니라 View 자신을 가리킨다.
pub const HOST: i32 = -1;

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
        Told::State(entry) => (CONTENT_CHANGED, entry),
        Told::One(kind, entry) => (*kind, entry),
    };
    let event = env.call_static_method(EVENT, "obtain", format!("(I)L{EVENT};"), &[JValue::Int(kind)])?.l()?;
    call(env, &event, "setSource", "(Landroid/view/View;I)V", &[view.into(), JValue::Int(entry.id)])?;
    if kind == CONTENT_CHANGED {
        // AccessibilityEvent.CONTENT_CHANGE_TYPE_STATE_DESCRIPTION,
        // CONTENT_CHANGE_TYPE_TEXT | CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION
        let what = if matches!(told, Told::State(_)) { 64 } else { 2 | 4 };
        call(env, &event, "setContentChangeTypes", "(I)V", &[JValue::Int(what)])?;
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
    if let Some(value) = entry.state() {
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
