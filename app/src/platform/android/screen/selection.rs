//! 받아쓴 글을 고르고 복사하는 것.
//!
//! 화면의 글과 같은 자리에 글자가 투명한 시스템의 `TextView`를 화면의 아래에 겹친다. 고른 면, 손잡이, 확대경, 메뉴는 시스템이
//! 맡고, 손가락은 화면이 받는다. 창은 불투명해 아래에 깐 것이 보이지 않으므로, 창의 글을 고를 때는 화면의 위에 겹친다.

use std::cell::RefCell;

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JValue},
    sys::{jboolean, jint},
};
use verbatim_core::paint::Color;
use verbatim_screen::{Cover, Row, Selection, TextBlock, veil};

use super::{
    super::{call_parent, keyboard, load_class},
    call, check, clock, colors, copy, follow, put_in, resize, set_shown, text, wait_vsync, with_ui,
};

struct Overlay {
    /// 글이 보이는 곳만큼의 틀. 시스템은 이 밖으로 나간 손잡이와 메뉴를 숨긴다.
    band: GlobalRef,
    view: GlobalRef,
    held: Option<Held>,
    /// 떠 있는 메뉴.
    menu: Option<GlobalRef>,
}

/// 고르고 있는 글.
struct Held {
    blocks: Vec<TextBlock>,
    cover: Cover,
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

/// 겹칠 View를 만들어 `frame`의 맨 아래에 둔다. 고르던 것은 이어지지 않는다.
pub fn open(env: &mut JNIEnv, activity: &JObject, frame: &JObject) -> JniResult<()> {
    let class = load_class(env, activity, "dev.verbatim.demo.CoverText")?;
    let view = env.new_object(class, "(Landroid/content/Context;)V", &[activity.into()])?;
    call(env, &view, "setTextIsSelectable", "(Z)V", &[JValue::Bool(1)])?;
    let form = "(Landroid/view/ActionMode$Callback;)V";
    call(env, &view, "setCustomSelectionActionModeCallback", form, &[(&view).into()])?;
    // 글을 분류하는 작업이 끝날 때까지 메뉴가 늦어지지 않게 한다.
    const CLASSIFIER: &str = "android/view/textclassifier/TextClassifier";
    let none = env.get_static_field(CLASSIFIER, "NO_OP", format!("L{CLASSIFIER};"))?.l()?;
    call(env, &view, "setTextClassifier", &format!("(L{CLASSIFIER};)V"), &[(&none).into()])?;
    set_shown(env, &view, false)?;
    let band = env.new_object("android/widget/FrameLayout", "(Landroid/content/Context;)V", &[activity.into()])?;
    put_in(env, &band, &view, 0)?;
    put_in(env, frame, &band, 0)?;
    let (band, view) = (env.new_global_ref(band)?, env.new_global_ref(view)?);
    OVERLAY.set(Some(Overlay { band, view, held: None, menu: None }));
    with_ui(|ui| ui.screen.deselected(clock()));
    Ok(())
}

/// activity가 모두 없어졌다. View는 activity를 잡고 있으므로 놓는다.
pub fn release() {
    OVERLAY.set(None);
}

/// 화면이 시킨 대로 고르기를 시작하거나 끝낸다.
pub fn apply(env: &mut JNIEnv, selection: Option<Selection>) -> JniResult<()> {
    let Some(view) = view() else { return Ok(()) };
    let Some(Selection { blocks, from, to, seen, panel }) = selection else { return close(env) };
    let same = OVERLAY.with_borrow(|overlay| {
        overlay.as_ref().and_then(|overlay| overlay.held.as_ref()).is_some_and(|held| held.blocks == blocks)
    });
    if !same {
        let Some(cover) = Cover::new(&blocks) else { return close(env) };
        lay(env, &view, &blocks, &cover, seen)?;
        color(env, &view, panel)?;
        let held = Held { blocks, cover };
        OVERLAY.with_borrow_mut(|overlay| overlay.as_mut().expect("it has a view").held = Some(held));
    }
    let places = OVERLAY.with_borrow(|overlay| {
        let cover = &overlay.as_ref()?.held.as_ref()?.cover;
        Some((cover.place(from), cover.place(to)))
    });
    places.map_or(Ok(()), |places| select(env, &view, places))
}

/// 화면이 스크롤된 만큼 옮긴다. 손잡이와 메뉴는 시스템이 따라 옮긴다.
pub fn slide(env: &mut JNIEnv, by: f32) -> JniResult<()> {
    let Some(view) = view() else { return Ok(()) };
    let top = env.call_method(&view, "getTranslationY", "()F", &[])?.f()?;
    call(env, &view, "setTranslationY", "(F)V", &[JValue::Float(top + by)])
}

fn view() -> Option<GlobalRef> {
    OVERLAY.with_borrow(|overlay| overlay.as_ref().map(|overlay| overlay.view.clone()))
}

/// 글을 넣고 화면의 글과 같은 자리에 놓는다.
fn lay(env: &mut JNIEnv, view: &JObject, blocks: &[TextBlock], cover: &Cover, (from, to): (f32, f32)) -> JniResult<()> {
    if let Some(band) = OVERLAY.with_borrow(|overlay| overlay.as_ref().map(|overlay| overlay.band.clone())) {
        // ViewGroup.LayoutParams.MATCH_PARENT
        resize(env, &band, (-1, (to - from).round() as i32))?;
        call(env, &band, "setTranslationY", "(F)V", &[JValue::Float(from)])?;
    }
    let face = blocks[0].face;
    text::dress(env, view, face)?;
    call(env, view, "setTextColor", "(I)V", &[JValue::Int(0)])?;
    // 화면이 나눈 줄을 시스템이 더 나누지 않게 폭을 넉넉히 준다.
    let em = env.call_method(view, "getTextSize", "()F", &[])?.f()?;
    // 오른쪽에 맞추는 줄은 남는 폭이 왼쪽에 있어야 한다.
    let before = if cover.rows.iter().any(|row| row.leftward) { em.ceil() as i32 } else { 0 };
    let (width, height) = (before + (cover.width + em).ceil() as i32, cover.height());
    env.with_local_frame(16, |env| {
        let text = spanned(env, cover, (before, width - before - cover.width.round() as i32))?;
        call(env, view, "setText", "(Ljava/lang/CharSequence;)V", &[(&text).into()])
    })?;
    resize(env, view, (width, height))?;
    set_shown(env, view, true)?;
    // 고르기를 시작하려면 배치가 있어야 한다. 창에 붙은 뒤에 재지 않으면 시스템이 손잡이와 메뉴를 켜지 않는다.
    // View.MeasureSpec.EXACTLY
    let exactly = [width, height].map(|size| JValue::Int(size | 1 << 30));
    call(env, view, "measure", "(II)V", &exactly)?;

    // 줄의 높이를 나누는 방법이 화면과 다르므로 첫 글의 밑선을 맞춘다.
    let layout = env.call_method(view, "getLayout", "()Landroid/text/Layout;", &[])?.l()?;
    let theirs = env.call_method(&layout, "getLineBaseline", "(I)I", &[JValue::Int(0)])?.i()?;
    let ours = with_ui(|ui| ui.tools.fonts.metrics(env, face)).transpose()?.map_or(0.0, |metrics| metrics.baseline);
    let top = cover.top as f32 + ours - theirs as f32 - from;
    call(env, view, "setTranslationX", "(F)V", &[JValue::Float(cover.left - before as f32)])?;
    call(env, view, "setTranslationY", "(F)V", &[JValue::Float(top)])
}

/// 고른 면의 색과, 화면의 위와 아래 가운데 어디에 겹칠지 정한다.
fn color(env: &mut JNIEnv, view: &JObject, panel: Option<Color>) -> JniResult<()> {
    let goal = colors().accent_soft;
    let color = panel.map_or(goal, |panel| veil(panel, goal));
    call(env, view, "setHighlightColor", "(I)V", &[JValue::Int(color.0 as i32)])?;
    let Some(band) = OVERLAY.with_borrow(|overlay| overlay.as_ref().map(|overlay| overlay.band.clone())) else {
        return Ok(());
    };
    // 틀에 바탕이 없으므로 그림자는 생기지 않는다.
    let above = if panel.is_some() { 1.0 } else { 0.0 };
    call(env, &band, "setTranslationZ", "(F)V", &[JValue::Float(above)])
}

/// 줄마다 화면과 같은 높이와 들여쓰기를 준 글. `left`와 `right`는 화면의 글보다 왼쪽과 오른쪽으로 넓힌
/// 폭이다.
fn spanned<'a>(env: &mut JNIEnv<'a>, cover: &Cover, (left, right): (i32, i32)) -> JniResult<JObject<'a>> {
    let letters = env.new_char_array(cover.units.len() as i32)?;
    env.set_char_array_region(&letters, 0, &cover.units)?;
    let form = "([C)Ljava/lang/String;";
    let text = env.call_static_method("java/lang/String", "valueOf", form, &[(&letters).into()])?.l()?;
    let form = "(Ljava/lang/CharSequence;)V";
    let spanned = env.new_object("android/text/SpannableString", form, &[(&text).into()])?;
    // 모양이 같은 줄은 한 번에 정한다.
    let form = |row: &Row| (row.height, row.indent, row.leftward, row.tab);
    for rows in cover.rows.chunk_by(|a, b| form(a) == form(b)) {
        let row = &rows[0];
        let indent = row.indent + if row.leftward { right } else { left };
        let range = row.range.start..rows[rows.len() - 1].range.end;
        let mut mark = |class: &str, value: i32| {
            env.with_local_frame(4, |env| {
                // Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
                const EXCLUSIVE: i32 = 33;
                let span = env.new_object(class, "(I)V", &[JValue::Int(value)])?;
                let (from, to) = (JValue::Int(range.start as i32), JValue::Int(range.end as i32));
                let arguments = [(&span).into(), from, to, JValue::Int(EXCLUSIVE)];
                call(env, &spanned, "setSpan", "(Ljava/lang/Object;III)V", &arguments)
            })
        };
        mark("android/text/style/LineHeightSpan$Standard", row.height)?;
        if indent > 0 {
            mark("android/text/style/LeadingMarginSpan$Standard", indent)?;
        }
        if let Some(tab) = row.tab {
            mark("android/text/style/TabStopSpan$Standard", tab)?;
        }
    }
    Ok(spanned)
}

/// 범위를 고르고 손잡이와 메뉴를 연다.
fn select(env: &mut JNIEnv, view: &JObject, (start, end): (usize, usize)) -> JniResult<()> {
    // AccessibilityNodeInfo.ACTION_SET_SELECTION
    const SET_SELECTION: i32 = 0x2_0000;
    env.with_local_frame(8, |env| {
        let range = env.new_object("android/os/Bundle", "()V", &[])?;
        let ends = [("ACTION_ARGUMENT_SELECTION_START_INT", start), ("ACTION_ARGUMENT_SELECTION_END_INT", end)];
        for (key, value) in ends {
            let key = env.new_string(key)?;
            call(env, &range, "putInt", "(Ljava/lang/String;I)V", &[(&key).into(), JValue::Int(value as i32)])?;
        }
        let arguments = [JValue::Int(SET_SELECTION), (&range).into()];
        call(env, view, "performAccessibilityAction", "(ILandroid/os/Bundle;)Z", &arguments)
    })
}

/// 고르기를 끝내고 겹친 글을 치운다. 화면은 그동안 모아 둔 글을 보여 준다.
fn close(env: &mut JNIEnv) -> JniResult<()> {
    let open = OVERLAY.with_borrow_mut(|overlay| {
        let overlay = overlay.as_mut()?;
        overlay.held.take()?;
        Some((overlay.view.clone(), overlay.menu.take()))
    });
    let Some((view, menu)) = open else { return Ok(()) };
    if let Some(menu) = menu {
        call(env, &menu, "finish", "()V", &[])?;
    }
    set_shown(env, &view, false)?;
    let nothing = env.new_string("")?;
    call(env, &view, "setText", "(Ljava/lang/CharSequence;)V", &[(&nothing).into()])?;
    with_ui(|ui| ui.screen.deselected(clock()));
    wait_vsync(env)
}

/// 고른 범위의 원래 글.
fn chosen(env: &mut JNIEnv, view: &JObject) -> JniResult<String> {
    let start = env.call_method(view, "getSelectionStart", "()I", &[])?.i()?.max(0) as usize;
    let end = env.call_method(view, "getSelectionEnd", "()I", &[])?.i()?.max(0) as usize;
    let text = OVERLAY.with_borrow(|overlay| {
        let Held { blocks, cover } = overlay.as_ref()?.held.as_ref()?;
        Some(cover.text(blocks, start.min(end)..start.max(end)))
    });
    Ok(text.unwrap_or_default())
}

fn share(env: &mut JNIEnv, view: &JObject, text: &str) -> JniResult<()> {
    const INTENT: &str = "android/content/Intent";
    let action = env.new_string("android.intent.action.SEND")?;
    let intent = env.new_object(INTENT, "(Ljava/lang/String;)V", &[(&action).into()])?;
    let kind = env.new_string("text/plain")?;
    call(env, &intent, "setType", &format!("(Ljava/lang/String;)L{INTENT};"), &[(&kind).into()])?;
    let (key, text) = (env.new_string("android.intent.extra.TEXT")?, env.new_string(text)?);
    let form = format!("(Ljava/lang/String;Ljava/lang/String;)L{INTENT};");
    call(env, &intent, "putExtra", &form, &[(&key).into(), (&text).into()])?;
    let title = JObject::null();
    let form = format!("(L{INTENT};Ljava/lang/CharSequence;)L{INTENT};");
    let chooser = env.call_static_method(INTENT, "createChooser", form, &[(&intent).into(), (&title).into()])?.l()?;
    let context = env.call_method(view, "getContext", "()Landroid/content/Context;", &[])?.l()?;
    call(env, &context, "startActivity", &format!("(L{INTENT};)V"), &[(&chooser).into()])
}

/// 메뉴를 골랐다. 겹친 글에는 화면의 줄바꿈이 들어 있으므로 복사와 공유는 원래 글로 한다.
fn choose(env: &mut JNIEnv, view: &JObject, item: i32) -> JniResult<bool> {
    // android.R.id.selectAll, copy, shareText
    const ALL: i32 = 0x0102_001f;
    const COPY: i32 = 0x0102_0021;
    const SHARE: i32 = 0x0102_0035;
    if item == ALL && with_ui(|ui| ui.screen.copy_all()) == Some(true) {
        // 겹친 글은 보이는 곳의 가까이만 들어 있어, 모두 고르면 글의 일부만 골라진다.
        close(env)?;
        keyboard::post(0, follow);
        return Ok(true);
    }
    if item != COPY && item != SHARE {
        let arguments = [JValue::Int(item)];
        return call_parent(env, view, "android/widget/TextView", "onTextContextMenuItem", "(I)Z", &arguments)?.z();
    }
    let text = chosen(env, view)?;
    if item == COPY {
        copy(env, &text)?;
    } else {
        share(env, view, &text)?;
    }
    close(env)?;
    Ok(true)
}

/// 화면의 위에 겹쳤어도 손가락은 화면이 받게 한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_dispatchTouchEvent")]
extern "system" fn pass_touch(_: JNIEnv, _: JObject, _: JObject) -> jboolean {
    0
}

/// 화면 낭독기의 손가락도 화면이 받게 한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_dispatchHoverEvent")]
extern "system" fn pass_hover(_: JNIEnv, _: JObject, _: JObject) -> jboolean {
    0
}

#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_onTextContextMenuItem")]
extern "system" fn on_menu(mut env: JNIEnv, view: JObject, item: jint) -> jboolean {
    let done = choose(&mut env, &view, item);
    let handled = *done.as_ref().unwrap_or(&false);
    check(&mut env, "onTextContextMenuItem", done.map(drop));
    handled.into()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_onCreateActionMode")]
extern "system" fn on_open(env: JNIEnv, _: JObject, menu: JObject, _: JObject) -> jboolean {
    let menu = env.new_global_ref(menu).ok();
    OVERLAY.with_borrow_mut(|overlay| overlay.iter_mut().for_each(|overlay| overlay.menu.clone_from(&menu)));
    1
}

#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_onPrepareActionMode")]
extern "system" fn on_prepare(_: JNIEnv, _: JObject, _: JObject, _: JObject) -> jboolean {
    1
}

#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_onActionItemClicked")]
extern "system" fn on_item(_: JNIEnv, _: JObject, _: JObject, _: JObject) -> jboolean {
    0
}

/// 메뉴가 닫혔다. 시스템은 이어서 고른 것을 지우므로 그 뒤에 본다. 다른 창에 가려졌을 때처럼 고른 것이 남아 있으면 이어서 고른다.
#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_onDestroyActionMode")]
extern "system" fn on_close(_: JNIEnv, _: JObject, _: JObject) {
    OVERLAY.with_borrow_mut(|overlay| overlay.iter_mut().for_each(|overlay| overlay.menu = None));
    keyboard::post(0, |env| {
        let Some(view) = view() else { return Ok(()) };
        if env.call_method(&view, "hasSelection", "()Z", &[])?.z()? { Ok(()) } else { close(env) }
    });
}
