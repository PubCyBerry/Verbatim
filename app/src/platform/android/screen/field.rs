//! 글을 적는 칸. 시스템의 `EditText` 하나를 누른 칸의 자리로 옮겨 쓴다.
//!
//! 한글의 조합, 커서, 붙여넣기, 자동 완성은 시스템이 한다. 칸의 바탕과 안내 글은 화면이 그리므로 `EditText`에는 글만 보인다.

use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JValue},
    sys::{jboolean, jint},
};
use verbatim_core::spring::FADE_OUT;
use verbatim_screen::{Field, Keys};

use super::{
    super::{keyboard, load_class, system_service, to_text},
    call, check, clock, colors, follow, put_in, resize, set_shown, text, wait_vsync, with_ui,
};

struct Input {
    /// activity가 모두 없어졌으면 `None`.
    view: Option<GlobalRef>,
    /// 지금 보이는 칸.
    field: Option<Field>,
}

thread_local! {
    static INPUT: RefCell<Option<Input>> = const { RefCell::new(None) };
    /// 사용자가 아니라 화면이 글을 바꾸는 중인지 여부. 시스템은 생성자 안에서도 글이 바뀌었음을 알린다.
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

fn quietly<T>(run: impl FnOnce() -> T) -> T {
    let last = QUIET.replace(true);
    let done = run();
    QUIET.set(last);
    done
}

/// 입력란을 만들어 `frame`의 맨 위에 둔다. activity를 다시 만들었으면 적던 칸을 다시 연다.
pub fn open(env: &mut JNIEnv, activity: &JObject, frame: &JObject) -> JniResult<()> {
    let class = load_class(env, activity, "dev.verbatim.demo.FieldText")?;
    let view = quietly(|| env.new_object(class, "(Landroid/content/Context;)V", &[activity.into()]))?;
    let nothing = JObject::null();
    call(env, &view, "setBackground", "(Landroid/graphics/drawable/Drawable;)V", &[(&nothing).into()])?;
    let form = "(Landroid/widget/TextView$OnEditorActionListener;)V";
    call(env, &view, "setOnEditorActionListener", form, &[(&view).into()])?;
    // View.IMPORTANT_FOR_AUTOFILL_NO, IMPORTANT_FOR_CONTENT_CAPTURE_NO. 이 앱에는 자동 완성 서비스가 채울 칸이 없다.
    for method in ["setImportantForAutofill", "setImportantForContentCapture"] {
        call(env, &view, method, "(I)V", &[JValue::Int(2)])?;
    }
    set_shown(env, &view, false)?;
    put_in(env, frame, &view, -1)?;
    let view = env.new_global_ref(view)?;
    let last = INPUT.replace(Some(Input { view: Some(view), field: None })).and_then(|last| last.field);
    if last.is_some() { apply(env, last) } else { Ok(()) }
}

/// activity가 모두 없어졌다. View는 activity를 잡고 있으므로 놓고, 적던 칸은 다시 열 때 쓰도록 남긴다.
pub fn release() {
    INPUT.with_borrow_mut(|input| input.iter_mut().for_each(|input| input.view = None));
}

/// `view`가 지금 쓰는 입력란인지 여부. 앞 activity의 것이 보낸 일은 받지 않는다.
fn is_shown(env: &mut JNIEnv, view: &JObject) -> bool {
    let shown = INPUT.with_borrow(|input| input.as_ref().and_then(|input| input.view.clone()));
    shown.is_some_and(|shown| env.is_same_object(view, &shown).unwrap_or(false))
}

/// 화면이 시킨 대로 입력란을 놓거나 옮기거나 없앤다.
pub fn apply(env: &mut JNIEnv, field: Option<Field>) -> JniResult<()> {
    let last = INPUT.with_borrow_mut(|input| {
        let input = input.as_mut()?;
        Some((input.view.clone(), std::mem::replace(&mut input.field, field.clone())))
    });
    let Some((Some(view), last)) = last else { return Ok(()) };
    let Some(field) = field else {
        if last.is_some() {
            show_keyboard(env, &view, false)?;
            set_shown(env, &view, false)?;
        }
        return Ok(());
    };
    let kind = |field: &Field| (field.name.clone(), field.face, field.keys);
    let is_new = last.as_ref().is_none_or(|last| kind(last) != kind(&field));
    if is_new {
        dress(env, &view, &field)?;
    }
    let shown = env.call_method(&view, "getText", "()Landroid/text/Editable;", &[])?.l()?;
    if to_text(env, &shown)? != field.text {
        write(env, &view, &field.text)?;
    }
    if is_new || last.as_ref().is_none_or(|last| last.rect != field.rect) {
        place(env, &view, &field)?;
    }
    if is_new {
        appear(env, &view, field.waits)?;
    }
    set_shown(env, &view, true)?;
    // 같은 것을 다시 받았으면 그 칸을 다시 누른 것이다. 닫힌 키보드를 연다.
    if is_new || last.as_ref() == Some(&field) {
        call(env, &view, "requestFocus", "()Z", &[])?;
        if is_new {
            // 같은 View가 다른 칸이 되었으므로 키보드가 완료 버튼과 글을 다시 읽게 한다.
            let context = env.call_method(&view, "getContext", "()Landroid/content/Context;", &[])?.l()?;
            let manager = system_service(env, &context, "input_method")?;
            call(env, &manager, "restartInput", "(Landroid/view/View;)V", &[view.as_obj().into()])?;
        }
        keyboard::post(0, move |env| show_keyboard(env, &view, true));
    }
    Ok(())
}

/// 화면의 모드나 글꼴이 바뀌었다.
pub fn restyle(env: &mut JNIEnv) -> JniResult<()> {
    let shown = INPUT.with_borrow(|input| input.as_ref().map(|input| (input.view.clone(), input.field.clone())));
    let Some((Some(view), Some(field))) = shown else { return Ok(()) };
    dress(env, &view, &field)?;
    call(env, &view, "requestLayout", "()V", &[])
}

fn write(env: &mut JNIEnv, view: &JObject, text: &str) -> JniResult<()> {
    let given = env.new_string(text)?;
    quietly(|| call(env, view, "setText", "(Ljava/lang/CharSequence;)V", &[(&given).into()]))?;
    let end = text.encode_utf16().count() as i32;
    call(env, view, "setSelection", "(I)V", &[JValue::Int(end)])
}

/// 글자의 모양과 색, 키보드의 완료 버튼을 정한다.
fn dress(env: &mut JNIEnv, view: &JObject, field: &Field) -> JniResult<()> {
    // EditorInfo.IME_FLAG_NO_FULLSCREEN. 가로 화면에서 키보드가 화면 전체를 덮지 않게 한다.
    const NO_FULLSCREEN: i32 = 0x200_0000;
    // EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING. 키보드가 적은 글을 배우거나 기록하지 않게 한다.
    const PRIVATE: i32 = 0x100_0000;
    // InputType.TYPE_CLASS_TEXT, TYPE_TEXT_FLAG_MULTI_LINE
    const TEXT: i32 = 1;
    const LINES: i32 = 0x2_0000;
    // Gravity.START, TOP, CENTER_VERTICAL
    const START: i32 = 0x80_0003;
    const TOP: i32 = 0x30;
    const MIDDLE: i32 = 0x10;
    let lines = field.keys == Keys::Enter;
    // EditorInfo.IME_ACTION_*
    let action = match field.keys {
        Keys::Search => 3,
        Keys::Next => 5,
        Keys::Done => 6,
        // IME_ACTION_NONE | IME_FLAG_NO_ENTER_ACTION
        Keys::Enter => 1 | 0x4000_0000,
    };
    let private = if field.private { PRIVATE } else { 0 };
    call(env, view, "setImeOptions", "(I)V", &[JValue::Int(action | NO_FULLSCREEN | private)])?;
    let kind = if lines { TEXT | LINES } else { TEXT };
    quietly(|| {
        call(env, view, "setInputType", "(I)V", &[JValue::Int(kind)])?;
        call(env, view, "setSingleLine", "(Z)V", &[JValue::Bool((!lines).into())])
    })?;
    call(env, view, "setGravity", "(I)V", &[JValue::Int(START | if lines { TOP } else { MIDDLE })])?;
    text::dress(env, view, field.face)?;
    let (above, below) =
        if lines { (space_lines(env, view, field)?, field.above.round() as i32) } else { lower(env, view, field)? };
    let sides = [0, above, 0, below].map(JValue::Int);
    call(env, view, "setPadding", "(IIII)V", &sides)?;
    let colors = colors();
    call(env, view, "setTextColor", "(I)V", &[JValue::Int(colors.ink.0 as i32)])?;
    call(env, view, "setHighlightColor", "(I)V", &[JValue::Int(colors.accent_soft.0 as i32)])?;
    // 안내 글은 화면이 그린다. 여기에는 화면 낭독기가 읽을 이름만 둔다.
    let name = env.new_string(&field.name)?;
    call(env, view, "setHint", "(Ljava/lang/CharSequence;)V", &[(&name).into()])?;
    call(env, view, "setHintTextColor", "(I)V", &[JValue::Int(0)])
}

/// 줄의 높이를 화면의 글과 같게 하고, 첫 줄의 밑선이 맞도록 위에 비울 높이를 돌려준다.
fn space_lines(env: &mut JNIEnv, view: &JObject, field: &Field) -> JniResult<i32> {
    let metrics = with_ui(|ui| ui.tools.fonts.metrics(env, field.face)).transpose()?;
    let Some(metrics) = metrics else { return Ok(0) };
    call(env, view, "setLineHeight", "(I)V", &[JValue::Int(metrics.line.round() as i32)])?;
    let paint = env.call_method(view, "getPaint", "()Landroid/text/TextPaint;", &[])?.l()?;
    // 글자의 위 끝까지의 높이. 음수로 준다.
    let ascent = env.call_method(&paint, "ascent", "()F", &[])?.f()?;
    Ok((field.above + metrics.baseline + ascent).round() as i32)
}

/// 한 줄을 적는 칸에서 화면의 안내 글과 밑선이 맞도록 위와 아래에 비울 높이. 시스템은 글꼴이 알려 주는 위아래 폭의 가운데에 놓는다.
fn lower(env: &mut JNIEnv, view: &JObject, field: &Field) -> JniResult<(i32, i32)> {
    let metrics = with_ui(|ui| ui.tools.fonts.metrics(env, field.face)).transpose()?;
    let Some(metrics) = metrics else { return Ok((0, 0)) };
    let paint = env.call_method(view, "getPaint", "()Landroid/text/TextPaint;", &[])?.l()?;
    let ascent = env.call_method(&paint, "ascent", "()F", &[])?.f()?;
    let descent = env.call_method(&paint, "descent", "()F", &[])?.f()?;
    // 한쪽을 비우면 글은 그 절반만큼 옮겨진다.
    let by = (2.0 * (metrics.baseline - metrics.line / 2.0) + ascent + descent).round() as i32;
    Ok((by.max(0), (-by).max(0)))
}

/// 칸이 움직이는 동안 입력란을 그 자리에서 `by`만큼 옮긴다.
pub fn carry(env: &mut JNIEnv, (x, y): (f32, f32)) -> JniResult<()> {
    let placed = INPUT.with_borrow(|input| {
        let input = input.as_ref()?;
        Some((input.view.clone()?, input.field.as_ref()?.rect))
    });
    let Some((view, rect)) = placed else { return Ok(()) };
    call(env, &view, "setTranslationX", "(F)V", &[JValue::Float(rect.x.round() + x)])?;
    call(env, &view, "setTranslationY", "(F)V", &[JValue::Float(rect.y.round() + y)])
}

fn place(env: &mut JNIEnv, view: &JObject, field: &Field) -> JniResult<()> {
    let rect = field.rect;
    resize(env, view, (rect.w.round() as i32, rect.h.round() as i32))?;
    call(env, view, "setTranslationX", "(F)V", &[JValue::Float(rect.x.round())])?;
    call(env, view, "setTranslationY", "(F)V", &[JValue::Float(rect.y.round())])
}

/// `waits`가 지난 뒤에 드러낸다. 보이지 않는 동안에도 초점을 받고 글을 적을 수 있다.
fn appear(env: &mut JNIEnv, view: &JObject, waits: Duration) -> JniResult<()> {
    const ANIMATOR: &str = "()Landroid/view/ViewPropertyAnimator;";
    let animator = env.call_method(view, "animate", ANIMATOR, &[])?.l()?;
    // 앞의 칸을 드러내던 중이었을 수 있다.
    call(env, &animator, "cancel", "()V", &[])?;
    let hidden = !waits.is_zero();
    call(env, view, "setAlpha", "(F)V", &[JValue::Float(if hidden { 0.0 } else { 1.0 })])?;
    if !hidden {
        return Ok(());
    }
    for (method, time) in [("setStartDelay", waits), ("setDuration", FADE_OUT)] {
        let time = JValue::Long(time.as_millis() as i64);
        env.call_method(&animator, method, "(J)Landroid/view/ViewPropertyAnimator;", &[time])?;
    }
    env.call_method(&animator, "alpha", "(F)Landroid/view/ViewPropertyAnimator;", &[JValue::Float(1.0)])?;
    Ok(())
}

fn show_keyboard(env: &mut JNIEnv, view: &JObject, on: bool) -> JniResult<()> {
    let form = "()Landroid/view/WindowInsetsController;";
    let controller = env.call_method(view, "getWindowInsetsController", form, &[])?.l()?;
    if controller.is_null() {
        return Ok(());
    }
    let ime = env.call_static_method("android/view/WindowInsets$Type", "ime", "()I", &[])?.i()?;
    call(env, &controller, if on { "show" } else { "hide" }, "(I)V", &[JValue::Int(ime)])
}

fn submit(env: &mut JNIEnv, key: &JObject) -> JniResult<()> {
    // KeyEvent.ACTION_DOWN
    if !key.is_null()
        && (env.call_method(key, "getAction", "()I", &[])?.i()? != 0
            || env.call_method(key, "getRepeatCount", "()I", &[])?.i()? > 0)
    {
        return Ok(());
    }
    with_ui(|ui| ui.screen.submitted(clock()));
    follow(env)?;
    wait_vsync(env)
}

#[unsafe(export_name = "Java_dev_verbatim_demo_FieldText_onTextChanged")]
extern "system" fn on_text(mut env: JNIEnv, view: JObject, text: JObject, _: jint, _: jint, _: jint) {
    if QUIET.get() || !is_shown(&mut env, &view) {
        return;
    }
    let done = to_text(&mut env, &text).map(|text| {
        INPUT.with_borrow_mut(|input| {
            if let Some(field) = input.as_mut().and_then(|input| input.field.as_mut()) {
                field.text.clone_from(&text);
            }
        });
        with_ui(|ui| ui.screen.typed(&text, clock()));
        // 키보드가 글을 넣는 도중이다. 화면이 글을 고치더라도 키보드의 일이 끝난 뒤에 한다.
        keyboard::post(0, |env| {
            follow(env)?;
            wait_vsync(env)
        });
    });
    check(&mut env, "onTextChanged", done);
}

/// 키보드의 완료 버튼이나 Enter를 눌렀다. Enter는 누를 때와 뗄 때 모두 불리므로 누를 때만 받는다. 다음에 할 일은 화면이 정하므로 시스템의 동작은 하지 않는다.
#[unsafe(export_name = "Java_dev_verbatim_demo_FieldText_onEditorAction")]
extern "system" fn on_action(mut env: JNIEnv, view: JObject, _: JObject, _: jint, key: JObject) -> jboolean {
    let field =
        INPUT.with_borrow(|input| input.as_ref().and_then(|input| input.field.as_ref()).map(|field| field.keys));
    if field == Some(Keys::Enter) {
        // 여러 줄을 적는 칸이다. 시스템이 줄을 바꾼다.
        return 0;
    }
    if !is_shown(&mut env, &view) {
        return 1;
    }
    let done = submit(&mut env, &key);
    check(&mut env, "onEditorAction", done);
    1
}
