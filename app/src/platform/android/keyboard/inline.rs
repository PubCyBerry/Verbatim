//! 자동 완성 서비스의 제안을 키보드에 놓는다(Android의 inline suggestions). 문자로 온 인증번호와 비밀번호 관리자의 제안이 이 길로 온다.
//!
//! 제안은 시스템이 다른 프로세스에서 그린 그림이고 누르는 것도 시스템이 받는다. 키보드는 자리만 내주므로 누르기 전에는 내용을 알 수
//! 없다. 누르면 앱이 그 글을 칸에 넣고, 그 뒤로는 칸에 있는 다른 글과 같다.

use std::cell::{Cell, RefCell};

use jni::{
    JNIEnv,
    objects::{GlobalRef, JObject, JValue},
    sys::jboolean,
};
use verbatim_core::{
    keyboard::{offering::OfferColors, paint::Rect},
    say,
    spring::FADE_IN,
};
use verbatim_engine::{error, info};

use super::{JniResult, call, load_class, post, view, with_keyboard};
use crate::{controller, platform::android::describe};

/// 한 번에 받는 제안의 수.
const MOST: i32 = 3;

/// 제안의 높이와, 가장 좁은 폭과 넓은 폭(dp).
const TALL: f32 = 36.0;
const NARROW: f32 = 40.0;
const WIDE: f32 = 240.0;

/// androidx.autofill의 inline UI가 쓰는 이름. 자동 완성 서비스는 키보드가 이 모양을 안다고 알려야 제안을 만든다.
const VERSIONS: &str = "androidx.autofill.inline.ui.version:key";
const V1: &str = "androidx.autofill.inline.ui.version:v1";

/// 키보드의 View와 같은 틀에 놓은 제안들.
struct Row {
    view: GlobalRef,
    /// 제안마다 그림이 준비되면 알림을 받는 객체와, 그 그림을 놓았는지 여부. 서비스가 준 차례대로 있고, 그림은 이 차례와 다르게 온다. 늦게 온
    /// 앞의 제안은 여기에 없는 객체로 알려 온다.
    slots: Vec<(GlobalRef, bool)>,
    /// 제안이 쓴 폭(px).
    used: i32,
    /// 마지막으로 정한 크기와 자리. 크기는 배치로, 자리는 옮겨서 맞춘다. 그래야 고리와 함께 움직인다.
    size: Option<[i32; 2]>,
    at: [f32; 2],
}

thread_local! {
    /// 메인 스레드에서만 쓴다.
    static ROW: RefCell<Option<Row>> = const { RefCell::new(None) };
    /// 마지막 제안의 차례. 제안이 오거나 입력란을 떠날 때마다 하나씩 는다.
    static TURN: Cell<i32> = const { Cell::new(0) };
}

fn size<'a>(env: &mut JNIEnv<'a>, w: i32, h: i32) -> JniResult<JObject<'a>> {
    env.new_object("android/util/Size", "(II)V", &[JValue::Int(w), JValue::Int(h)])
}

/// androidx의 모양 하나를 적는 `Bundle`. `kind`는 그 모양의 이름이다.
struct Style<'a>(JObject<'a>);

impl<'a> Style<'a> {
    fn new(env: &mut JNIEnv<'a>, kind: &str) -> JniResult<Self> {
        let style = Self(env.new_object("android/os/Bundle", "()V", &[])?);
        style.put(env, kind, "putBoolean", "Z", JValue::Bool(1))?;
        Ok(style)
    }

    fn put(&self, env: &mut JNIEnv, name: &str, method: &str, form: &str, value: JValue) -> JniResult<()> {
        let name = env.new_string(name)?;
        call(env, &self.0, method, &format!("(Ljava/lang/String;{form})V"), &[(&name).into(), value])
    }

    fn put_style(&self, env: &mut JNIEnv, name: &str, style: &Style) -> JniResult<()> {
        self.put(env, name, "putBundle", "Landroid/os/Bundle;", (&style.0).into())
    }
}

fn style<'a>(env: &mut JNIEnv<'a>, service: &JObject, colors: OfferColors, dp: f32) -> JniResult<JObject<'a>> {
    let chip = Style::new(env, "view_style")?;
    let icon = super::super::resource(env, service, "drawable", "offer")?;
    let form = "(Landroid/content/Context;I)Landroid/graphics/drawable/Icon;";
    let arguments = [service.into(), JValue::Int(icon)];
    let icon = env.call_static_method("android/graphics/drawable/Icon", "createWithResource", form, &arguments)?.l()?;
    env.call_method(&icon, "setTint", "(I)Landroid/graphics/drawable/Icon;", &[JValue::Int(colors.back as i32)])?;
    chip.put(env, "background", "putParcelable", "Landroid/os/Parcelable;", (&icon).into())?;
    let padding = env.new_int_array(4)?;
    let side = (12.0 * dp) as i32;
    env.set_int_array_region(&padding, 0, &[side, 0, side, 0])?;
    chip.put(env, "padding", "putIntArray", "[I", (&padding).into())?;
    let mut words = |sp: f32, color: u32| -> JniResult<Style<'a>> {
        let words = Style::new(env, "text_view_style")?;
        words.put(env, "text_size", "putFloat", "F", JValue::Float(sp))?;
        words.put(env, "text_color", "putInt", "I", JValue::Int(color as i32))?;
        Ok(words)
    };
    let (title, subtitle) = (words(14.0, colors.ink)?, words(12.0, colors.faint)?);
    let v1 = Style::new(env, "style_v1")?;
    v1.put_style(env, "chip_style", &chip)?;
    v1.put_style(env, "title_style", &title)?;
    v1.put_style(env, "subtitle_style", &subtitle)?;

    let versions = env.new_object("java/util/ArrayList", "()V", &[])?;
    let version = env.new_string(V1)?;
    env.call_method(&versions, "add", "(Ljava/lang/Object;)Z", &[(&version).into()])?;
    let all = Style(env.new_object("android/os/Bundle", "()V", &[])?);
    all.put(env, VERSIONS, "putStringArrayList", "Ljava/util/ArrayList;", (&versions).into())?;
    all.put_style(env, V1, &v1)?;
    Ok(all.0)
}

fn request<'a>(env: &mut JNIEnv<'a>, service: &JObject) -> JniResult<JObject<'a>> {
    if !controller().view.settings().offers {
        // 시스템이 입력란의 아래에 목록으로 보여 준다.
        return Ok(JObject::null());
    }
    // 처음 여는 입력란에서는 키보드의 화면을 만들기 전에 묻는다.
    let (shape, dark) = view::read_shape(env, service)?;
    let (dp, colors) = (shape.dp, OfferColors::new(dark));
    let [narrow, wide, tall] = [NARROW, WIDE, TALL].map(|size| (size * dp).round() as i32);
    let style = style(env, service, colors, dp)?;
    let (least, most) = (size(env, narrow, tall)?, size(env, wide, tall)?);
    let form = "(Landroid/util/Size;Landroid/util/Size;)V";
    let kind = "android/widget/inline/InlinePresentationSpec$Builder";
    let builder = env.new_object(kind, form, &[(&least).into(), (&most).into()])?;
    let form = "(Landroid/os/Bundle;)Landroid/widget/inline/InlinePresentationSpec$Builder;";
    env.call_method(&builder, "setStyle", form, &[(&style).into()])?;
    let spec = env.call_method(&builder, "build", "()Landroid/widget/inline/InlinePresentationSpec;", &[])?.l()?;
    let specs = env.new_object("java/util/ArrayList", "()V", &[])?;
    env.call_method(&specs, "add", "(Ljava/lang/Object;)Z", &[(&spec).into()])?;
    let kind = "android/view/inputmethod/InlineSuggestionsRequest$Builder";
    let builder = env.new_object(kind, "(Ljava/util/List;)V", &[(&specs).into()])?;
    let form = "(I)Landroid/view/inputmethod/InlineSuggestionsRequest$Builder;";
    env.call_method(&builder, "setMaxSuggestionCount", form, &[JValue::Int(MOST)])?;
    env.call_method(&builder, "build", "()Landroid/view/inputmethod/InlineSuggestionsRequest;", &[])?.l()
}

/// 보이던 제안을 치운다.
fn clear(env: &mut JNIEnv) -> JniResult<()> {
    let Some(row) = ROW.take() else { return Ok(()) };
    let parent = env.call_method(&row.view, "getParent", "()Landroid/view/ViewParent;", &[])?.l()?;
    if !parent.is_null() {
        call(env, &parent, "removeView", "(Landroid/view/View;)V", &[row.view.as_obj().into()])?;
    }
    Ok(())
}

/// 입력란을 떠났거나 다른 제안이 온다.
pub(super) fn forget(env: &mut JNIEnv) {
    TURN.set(TURN.get().wrapping_add(1));
    let shown = ROW.with(|row| row.borrow().is_some());
    clear(env).unwrap_or_else(|e| error!("Verbatim", "keyboard: {}", describe(env, e)));
    if shown {
        with_keyboard(env, |keyboard, env| {
            keyboard.scene.set_offers(false);
            keyboard.follow(env)
        });
    }
}

/// 제안들을 `area`에 놓는다. 키보드의 View에서 잰 자리이고, `None`이면 숨긴다. 달라진 것이 없으면 아무 일도 하지 않는다.
pub(super) fn place(env: &mut JNIEnv, keyboard: &JObject, area: Option<Rect>, headroom: f32) -> JniResult<()> {
    let row = ROW.with(|row| row.borrow().as_ref().map(|row| (row.view.clone(), row.size)));
    let Some((view, last)) = row else { return Ok(()) };
    let size = area.map(|area| [area.w as i32, area.h as i32]);
    if size != last {
        // View.VISIBLE, View.GONE
        call(env, &view, "setVisibility", "(I)V", &[JValue::Int(if size.is_some() { 0 } else { 8 })])?;
        if let Some([w, h]) = size {
            // Gravity.TOP | Gravity.LEFT
            let sizes = [w, h, 51].map(JValue::Int);
            let params = env.new_object("android/widget/FrameLayout$LayoutParams", "(III)V", &sizes)?;
            call(env, &view, "setLayoutParams", "(Landroid/view/ViewGroup$LayoutParams;)V", &[(&params).into()])?;
        }
        ROW.with(|row| row.borrow_mut().iter_mut().for_each(|row| row.size = size));
    }
    carry(env, keyboard, area, headroom)
}

/// 이미 놓은 제안들을 `area`로 옮긴다. 그릴 때마다 불러 고리를 따라가게 한다.
pub(super) fn carry(env: &mut JNIEnv, keyboard: &JObject, area: Option<Rect>, headroom: f32) -> JniResult<()> {
    let row = ROW.with(|row| row.borrow().as_ref().map(|row| (row.view.clone(), row.at)));
    let (Some((view, last)), Some(area)) = (row, area) else { return Ok(()) };
    let [left, top] = ["getLeft", "getTop"].map(|side| env.call_method(keyboard, side, "()I", &[])?.i());
    let at = [left? as f32 + area.x.round(), top? as f32 + (area.y + headroom).round()];
    if at != last {
        for (name, to) in ["setTranslationX", "setTranslationY"].into_iter().zip(at) {
            call(env, &view, name, "(F)V", &[JValue::Float(to)])?;
        }
        ROW.with(|row| row.borrow_mut().iter_mut().for_each(|row| row.at = at));
    }
    Ok(())
}

/// 제안이 서서히 나타나게 한다. 그림은 다른 프로세스의 것이라 그것을 담은 면의 투명도를 바꾼다.
fn fade_in(env: &mut JNIEnv, view: &JObject) -> JniResult<()> {
    let surface = env.call_method(view, "getChildAt", "(I)Landroid/view/View;", &[JValue::Int(0)])?.l()?;
    if surface.is_null() || view::is_still(env)? {
        return Ok(());
    }
    call(env, &surface, "setAlpha", "(F)V", &[JValue::Float(0.0)])?;
    let animator = env.call_method(&surface, "animate", "()Landroid/view/ViewPropertyAnimator;", &[])?.l()?;
    let form = "(F)Landroid/view/ViewPropertyAnimator;";
    env.call_method(&animator, "alpha", form, &[JValue::Float(1.0)])?;
    let time = JValue::Long(FADE_IN.as_millis() as i64);
    env.call_method(&animator, "setDuration", "(J)Landroid/view/ViewPropertyAnimator;", &[time]).map(drop)
}

fn respond(env: &mut JNIEnv, service: &JObject, response: &JObject) -> JniResult<()> {
    forget(env);
    let list = env.call_method(response, "getInlineSuggestions", "()Ljava/util/List;", &[])?.l()?;
    let count = env.call_method(&list, "size", "()I", &[])?.i()?;
    // 무엇인지는 알 수 없고 수만 안다.
    info!("Verbatim", "keyboard: {count} inline suggestions");
    if count == 0 {
        return Ok(());
    }
    let (service, list) = (env.new_global_ref(service)?, env.new_global_ref(list)?);
    lay(env, service, list, TURN.get(), 0)
}

/// 받은 제안 `list`를 놓을 줄을 만들고 그림을 달라고 한다. 처음 여는 입력란에서는 키보드의 화면이 창에 붙기 전에 제안이 오기도 하므로, 붙을
/// 때까지 조금씩 기다린다.
fn lay(env: &mut JNIEnv, service: GlobalRef, list: GlobalRef, turn: i32, tries: u32) -> JniResult<()> {
    /// 다시 보는 간격(ms)과 횟수.
    const AGAIN: u64 = 50;
    const PATIENCE: u32 = 60;
    if TURN.get() != turn {
        // 그사이에 입력란을 떠났거나 다른 제안이 왔다.
        return Ok(());
    }
    let mut view = None;
    with_keyboard(env, |keyboard, _| {
        view = Some(keyboard.view.view.clone());
        Ok(())
    });
    let frame = match view {
        Some(view) => env.call_method(&view, "getParent", "()Landroid/view/ViewParent;", &[])?.l()?,
        None => JObject::null(),
    };
    if frame.is_null() {
        if tries < PATIENCE {
            post(AGAIN, move |env| lay(env, service, list, turn, tries + 1));
        } else {
            error!("Verbatim", "keyboard: no place for the inline suggestions");
        }
        return Ok(());
    }
    let service = service.as_obj();
    let count = env.call_method(&list, "size", "()I", &[])?.i()?;
    let row = env.new_object("android/widget/LinearLayout", "(Landroid/content/Context;)V", &[service.into()])?;
    // Gravity.CENTER, View.GONE
    call(env, &row, "setGravity", "(I)V", &[JValue::Int(17)])?;
    call(env, &row, "setVisibility", "(I)V", &[JValue::Int(8)])?;
    call(env, &frame, "addView", "(Landroid/view/View;)V", &[(&row).into()])?;
    let class = load_class(env, service, "dev.verbatim.demo.InlineReady")?;
    let mut slots = Vec::new();
    for _ in 0..count.min(MOST) {
        let ready = env.new_object(&class, "()V", &[])?;
        slots.push((env.new_global_ref(ready)?, false));
    }
    let view = env.new_global_ref(row)?;
    ROW.set(Some(Row { view, slots: slots.clone(), used: 0, size: None, at: [f32::NAN; 2] }));
    let tall = (TALL * view::read_shape(env, service)?.0.dp).round() as i32;
    let executor = env.call_method(service, "getMainExecutor", "()Ljava/util/concurrent/Executor;", &[])?.l()?;
    for (i, (ready, _)) in (0..).zip(&slots) {
        let suggestion = env.call_method(&list, "get", "(I)Ljava/lang/Object;", &[JValue::Int(i)])?.l()?;
        // ViewGroup.LayoutParams.WRAP_CONTENT
        let size = size(env, -2, tall)?;
        let form = "(Landroid/content/Context;Landroid/util/Size;Ljava/util/concurrent/Executor;Ljava/util/function/Consumer;)V";
        let arguments = [service.into(), (&size).into(), (&executor).into(), ready.as_obj().into()];
        call(env, &suggestion, "inflate", form, &arguments)?;
    }
    Ok(())
}

/// 제안 하나의 그림이 준비되었다. 남은 자리에 다 들어가지 않으면 넣지 않는다. 잘린 번호는 틀린 번호로 읽힌다.
fn add(env: &mut JNIEnv, ready: &JObject, view: &JObject) -> JniResult<()> {
    let row = ROW.with(|row| row.borrow().as_ref().map(|row| (row.view.clone(), row.slots.clone(), row.used)));
    let Some((row, slots, used)) = row.filter(|_| !view.is_null()) else { return Ok(()) };
    let mut found = None;
    for (i, (slot, _)) in slots.iter().enumerate() {
        if env.is_same_object(ready, slot)? {
            found = Some(i);
        }
    }
    let Some(slot) = found else { return Ok(()) };
    // 먼저 놓은 것 가운데 이것보다 앞의 것의 수.
    let index = slots[..slot].iter().filter(|(_, placed)| *placed).count() as i32;
    let params = env.call_method(view, "getLayoutParams", "()Landroid/view/ViewGroup$LayoutParams;", &[])?.l()?;
    let sizes = if params.is_null() {
        [0; 2]
    } else {
        [env.get_field(&params, "width", "I")?.i()?, env.get_field(&params, "height", "I")?.i()?]
    };
    let mut fits = false;
    with_keyboard(env, |keyboard, env| {
        keyboard.scene.set_offers(true);
        // 알림처럼 잠깐 자리를 쓰는 것이 있어도 버리지 않는다. 그것이 없어지면 보인다.
        let room = keyboard.scene.offer_room(super::uptime()) as i32;
        // 앞에 끼워 넣기도 하므로 사이의 절반씩을 양쪽에 둔다.
        let half = (keyboard.scene.offer_gap() / 2.0).round() as i32;
        let gap = 2 * half;
        fits = used + gap + sizes[0] <= room;
        keyboard.scene.set_offers(fits || used > 0);
        if fits {
            let place = env.new_object("android/widget/LinearLayout$LayoutParams", "(II)V", &sizes.map(JValue::Int))?;
            call(env, &place, "setMargins", "(IIII)V", &[half, 0, half, 0].map(JValue::Int))?;
            let form = "(Landroid/view/View;ILandroid/view/ViewGroup$LayoutParams;)V";
            call(env, &row, "addView", form, &[view.into(), JValue::Int(index), (&place).into()])?;
            fade_in(env, view)?;
            // 보이지 않아도 나온 것을 알게 한다. 내용은 시스템의 것이라 알 수 없고, 여러 개가 와도 한 번만 알린다.
            if used == 0 && keyboard.scene.offer_area(super::uptime()).is_some() {
                keyboard.view.announce(say::keyboard::has_offers());
            }
            ROW.with(|row| {
                if let Some(row) = row.borrow_mut().as_mut() {
                    row.used = used + gap + sizes[0];
                    row.slots[slot].1 = true;
                }
            });
        }
        keyboard.follow(env)
    });
    info!("Verbatim", "keyboard: an inline suggestion is ready, shown={fits}");
    Ok(())
}

#[unsafe(export_name = "Java_dev_verbatim_demo_InlineReady_accept")]
extern "system" fn on_ready(mut env: JNIEnv, this: JObject, view: JObject) {
    if let Err(e) = add(&mut env, &this, &view) {
        error!("Verbatim", "keyboard: {}", describe(&mut env, e));
    }
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onCreateInlineSuggestionsRequest")]
extern "system" fn on_request<'a>(mut env: JNIEnv<'a>, service: JObject<'a>, _: JObject<'a>) -> JObject<'a> {
    request(&mut env, &service).unwrap_or_else(|e| {
        error!("Verbatim", "keyboard: {}", describe(&mut env, e));
        JObject::null()
    })
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onInlineSuggestionsResponse")]
extern "system" fn on_response(mut env: JNIEnv, service: JObject, response: JObject) -> jboolean {
    if let Err(e) = respond(&mut env, &service, &response) {
        error!("Verbatim", "keyboard: {}", describe(&mut env, e));
        return 0;
    }
    1
}
