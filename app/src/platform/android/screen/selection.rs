//! 받아쓴 글을 고르고 복사하는 것.
//!
//! 화면의 글과 같은 자리에 글자가 투명한 시스템의 `TextView`를 화면의 아래에 겹친다. 고른 면, 손잡이, 확대경, 메뉴는 시스템이
//! 맡고, 손가락은 화면이 받는다. 창은 불투명해 아래에 깐 것이 보이지 않으므로, 창의 글을 고를 때는 화면의 위에 겹친다.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JValue},
    sys::{jboolean, jint},
};
use verbatim_core::{paint::Color, say};
use verbatim_engine::info;
use verbatim_screen::{Cover, Row, Selection, TextBlock, Trail, reach};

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
    /// 손가락이 지금 끄는 손잡이.
    grip: Option<Grip>,
    /// `grip`이 끄는 손잡이.
    dragged: Option<GlobalRef>,
    /// 손가락을 지켜보는 손잡이의 수.
    watched: usize,
    /// 손잡이를 찾았는지를 이번에 고르는 동안 로그에 적었는지 여부.
    logged: bool,
}

/// 손잡이를 끄는 손가락. 자리는 화면의 왼쪽 위에서 잰다.
#[derive(Clone, Copy, Debug)]
struct Grip {
    at: (f32, f32),
    /// 손가락에서, 가리키는 글자까지의 거리. 손가락은 글자보다 아래에 있고, 시스템은 끄는 동안 이 거리를 조금씩 바꾼다.
    away: (f32, f32),
    /// 잡을 때 가리키던 줄의 자리.
    held: f32,
    /// 고른 것의 처음과 끝.
    ends: (i32, i32),
    /// 끄는 것이 고른 것의 처음이면 참, 끝이면 거짓.
    first: bool,
    /// 끌어서 고른 것이 바뀌었는지 여부.
    pulls: bool,
    /// 끌기를 시스템에서 넘겨받았는지 여부. 시스템은 끄는 동안 글이 움직인 만큼을 몰라 예전 자리를 고르므로, 화면을 한 번 밀면 놓을 때까지 이
    /// 파일의 코드가 고른다. 도중에 돌려주면 One UI는 거리를 새로 재지 않고 예전 자리를 고른다.
    ours: bool,
    /// 손잡이가 손가락을 따라오는지, 글자에 맞춰 서는지 가린 것.
    trail: Trail,
}

/// 고르고 있는 글.
struct Held {
    blocks: Vec<TextBlock>,
    cover: Cover,
}

/// `MotionEvent`의 `ACTION_DOWN`과 `ACTION_MOVE`.
const DOWN: i32 = 0;
const MOVE: i32 = 2;

/// 메뉴의 "고치기". 시스템이 쓰는 번호와 겹치지 않는다.
const FIX: i32 = 1;

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    /// 고른 것을 손잡이가 아니라 이 파일의 코드가 바꾸는 중인지 여부.
    static OURS: Cell<bool> = const { Cell::new(false) };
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
    OVERLAY.set(Some(Overlay {
        band,
        view,
        held: None,
        menu: None,
        grip: None,
        dragged: None,
        watched: 0,
        logged: false,
    }));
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
    let Some(Selection { blocks, from, to, seen, veil }) = selection else { return close(env) };
    let same = OVERLAY.with_borrow(|overlay| {
        overlay.as_ref().and_then(|overlay| overlay.held.as_ref()).is_some_and(|held| held.blocks == blocks)
    });
    if !same {
        let Some(cover) = Cover::new(&blocks) else { return close(env) };
        lay(env, &view, &blocks, &cover, seen)?;
        color(env, &view, veil)?;
        let held = Held { blocks, cover };
        OVERLAY.with_borrow_mut(|overlay| overlay.as_mut().expect("it has a view").held = Some(held));
    }
    let places = OVERLAY.with_borrow(|overlay| {
        let cover = &overlay.as_ref()?.held.as_ref()?.cover;
        Some((cover.place(from), cover.place(to)))
    });
    let Some(places) = places else { return Ok(()) };
    select(env, &view, places)?;
    // 손잡이는 다음 프레임에 나온다.
    keyboard::post(AFTER_FRAME, watch);
    Ok(())
}

/// 화면이 스크롤된 만큼 옮긴다. 손잡이와 메뉴는 시스템이 따라 옮긴다.
pub fn slide(env: &mut JNIEnv, by: f32) -> JniResult<()> {
    let Some(view) = view() else { return Ok(()) };
    let top = env.call_method(&view, "getTranslationY", "()F", &[])?.f()?;
    call(env, &view, "setTranslationY", "(F)V", &[JValue::Float(top + by)])?;
    watch(env)?;
    pull(env, &view)
}

/// 시스템이 손잡이를 띄울 때까지 기다리는 시간(ms).
const AFTER_FRAME: u64 = 50;

fn grip() -> Option<Grip> {
    OVERLAY.with_borrow(|overlay| overlay.as_ref()?.grip)
}

fn set_grip(grip: Option<Grip>) {
    OVERLAY.with_borrow_mut(|overlay| overlay.iter_mut().for_each(|overlay| overlay.grip = grip));
}

/// 손잡이마다 손가락을 지켜본다. 손잡이는 시스템이 따로 띄우는 창이라 손가락이 화면에 오지 않는다. 찾지 못하면 끝까지 끌어도 글이 움직이지
/// 않을 뿐이다.
fn watch(env: &mut JNIEnv) -> JniResult<()> {
    let wants = |overlay: &Option<Overlay>| {
        overlay.as_ref().filter(|overlay| overlay.held.is_some() && overlay.watched < 2).map(|o| o.view.clone())
    };
    let Some(view) = OVERLAY.with_borrow(wants) else { return Ok(()) };
    let (found, _) = search(env, &view)?;
    OVERLAY.with_borrow_mut(|overlay| overlay.iter_mut().for_each(|overlay| overlay.watched = found));
    Ok(())
}

/// 앱의 창에서 손잡이를 찾아 `view`가 손가락을 보게 한다. 찾은 수와, 손잡이가 아닌 창의 클래스 이름을 돌려준다.
fn search(env: &mut JNIEnv, view: &GlobalRef) -> JniResult<(usize, Vec<String>)> {
    let (mut found, mut others) = (0, Vec::new());
    env.with_local_frame(32, |env| {
        const INSPECTOR: &str = "android/view/inspector/WindowInspector";
        let windows = env.call_static_method(INSPECTOR, "getGlobalWindowViews", "()Ljava/util/List;", &[])?.l()?;
        for i in 0..env.call_method(&windows, "size", "()I", &[])?.i()? {
            let mut part = env.call_method(&windows, "get", "(I)Ljava/lang/Object;", &[JValue::Int(i)])?.l()?;
            let mut names = Vec::new();
            // 창의 바탕을 두 겹까지 벗긴다.
            for _ in 0..3 {
                let name = class_name(env, &part)?;
                // 시스템이 글을 고를 때 띄우는 손잡이다. 제조사가 이름을 바꿨으면 찾지 못한다.
                let is_handle = name.ends_with("HandleView");
                names.push(name);
                if is_handle {
                    names.clear();
                    let form = "(Landroid/view/View$OnTouchListener;)V";
                    call(env, &part, "setOnTouchListener", form, &[view.as_obj().into()])?;
                    found += 1;
                    break;
                }
                if !env.is_instance_of(&part, "android/view/ViewGroup")?
                    || env.call_method(&part, "getChildCount", "()I", &[])?.i()? != 1
                {
                    break;
                }
                part = env.call_method(&part, "getChildAt", "(I)Landroid/view/View;", &[JValue::Int(0)])?.l()?;
            }
            if !names.is_empty() {
                others.push(names.join(" > "));
            }
        }
        JniResult::Ok(())
    })?;
    Ok((found, others))
}

fn class_name(env: &mut JNIEnv, view: &JObject) -> JniResult<String> {
    let class = env.get_object_class(view)?;
    let name = env.call_method(&class, "getName", "()Ljava/lang/String;", &[])?.l()?;
    super::super::to_text(env, &name)
}

/// 손잡이를 처음 끌 때, 그 손잡이를 찾았는지 로그에 한 번 적는다. 찾지 못했으면 끝까지 끌어도 글이 움직이지 않는다.
fn report(env: &mut JNIEnv, found: bool) -> JniResult<()> {
    let first = OVERLAY.with_borrow_mut(|overlay| {
        let overlay = overlay.as_mut().filter(|overlay| overlay.held.is_some())?;
        (!std::mem::replace(&mut overlay.logged, true)).then(|| overlay.view.clone())
    });
    let Some(view) = first else { return Ok(()) };
    if found {
        info!("Verbatim", "selection: found the handle being dragged");
    } else {
        let (_, others) = search(env, &view)?;
        info!("Verbatim", "selection: no handle to watch among the windows {others:?}");
    }
    Ok(())
}

/// View의 왼쪽 위가 화면에서 있는 자리.
fn corner(env: &mut JNIEnv, view: &JObject) -> JniResult<(f32, f32)> {
    let place = env.new_int_array(2)?;
    call(env, view, "getLocationOnScreen", "([I)V", &[(&place).into()])?;
    let mut corner = [0; 2];
    env.get_int_array_region(&place, 0, &mut corner)?;
    env.delete_local_ref(place)?;
    Ok((corner[0] as f32, corner[1] as f32))
}

/// 고른 것의 처음과 끝.
fn ends(env: &mut JNIEnv, view: &JObject) -> JniResult<(i32, i32)> {
    let start = env.call_method(view, "getSelectionStart", "()I", &[])?.i()?;
    Ok((start, env.call_method(view, "getSelectionEnd", "()I", &[])?.i()?))
}

/// 겹친 글의 `at`번째 글자가 화면에서 있는 자리. 가로와, 줄의 위와 아래다.
fn spot(env: &mut JNIEnv, view: &JObject, at: i32) -> JniResult<(f32, f32, f32)> {
    let (left, top) = corner(env, view)?;
    env.with_local_frame(4, |env| {
        let layout = env.call_method(view, "getLayout", "()Landroid/text/Layout;", &[])?.l()?;
        let x = env.call_method(&layout, "getPrimaryHorizontal", "(I)F", &[JValue::Int(at)])?.f()?;
        let line = env.call_method(&layout, "getLineForOffset", "(I)I", &[JValue::Int(at)])?.i()?;
        let mut edge = |name| env.call_method(&layout, name, "(I)I", &[JValue::Int(line)])?.i();
        Ok((left + x, top + edge("getLineTop")? as f32, top + edge("getLineBottom")? as f32))
    })
}

/// 손잡이를 잡거나 끌거나 놓았다. 시스템이 이 이벤트를 처리하기 전이다.
fn feel(env: &mut JNIEnv, view: &JObject, handle: &JObject, event: &JObject) -> JniResult<bool> {
    let at = (env.call_method(event, "getRawX", "()F", &[])?.f()?, env.call_method(event, "getRawY", "()F", &[])?.f()?);
    // 나머지는 놓은 것으로 본다.
    match env.call_method(event, "getActionMasked", "()I", &[])?.i()? {
        DOWN => {
            let ends = ends(env, view)?;
            let middle = |(x, top, bottom): (f32, f32, f32)| (x, (top + bottom) / 2.0);
            let spots = [middle(spot(env, view, ends.0)?), middle(spot(env, view, ends.1)?)];
            let far = |(x, y): (f32, f32)| (x - at.0).hypot(y - at.1);
            let first = far(spots[0]) < far(spots[1]);
            let (x, y) = spots[usize::from(!first)];
            let away = (x - at.0, y - at.1);
            let trail = Trail::new(at.1, corner(env, handle)?.1);
            set_grip(Some(Grip { at, away, held: y, ends, first, pulls: false, ours: false, trail }));
            let handle = env.new_global_ref(handle)?;
            OVERLAY.with_borrow_mut(|overlay| overlay.as_mut().map(|overlay| overlay.dragged = Some(handle)));
            Ok(false)
        }
        MOVE => {
            let Some(mut held) = grip() else { return Ok(false) };
            let known = held.ours && held.trail.stands();
            if !known {
                held.trail.saw(at.1, corner(env, handle)?.1);
            }
            set_grip(Some(Grip { at, ..held }));
            run(env, view)?;
            let Some(held) = grip().filter(|grip| grip.ours) else { return Ok(false) };
            if held.trail.stands() {
                if !known {
                    close_magnifier(env, held)?;
                }
            } else {
                // 알리지 않으면 손잡이가 그 자리에 멈춘다. 시스템이 고른 것이 한 프레임이라도 보이지 않게, 여기서 알리고 이어서 바로잡는다.
                env.call_method(handle, "onTouchEvent", "(Landroid/view/MotionEvent;)Z", &[event.into()])?;
            }
            aim(env, view, held)?;
            Ok(true)
        }
        _ => {
            // 아래의 일이 오래 걸리거나 실패해도 글이 더 가지 않게 먼저 놓고 세운다.
            let last = grip().filter(|grip| grip.pulls);
            set_grip(None);
            with_ui(|ui| ui.screen.drift(0.0, clock()));
            let (first, ours) = (last.map(|grip| grip.first), last.is_some_and(|grip| grip.ours));
            let mut kept = None;
            if let Some(grip) = last.filter(|_| ours) {
                // 시스템은 손을 뗄 때 조금 전에 고른 것으로 되돌린다. 지금 고른 것에서 다시 시작하게 한다.
                aim(env, view, grip)?;
                kept = Some(ends(env, view)?);
                let (with, seen) = grip.trail.counts();
                info!("Verbatim", "selection: the handle kept its distance from the finger {with} of {seen} times");
                tell(env, DOWN, grip.at)?;
            }
            let menu = OVERLAY.with_borrow_mut(|overlay| {
                let overlay = overlay.as_mut()?;
                overlay.dragged = None;
                overlay.menu.clone().filter(|_| ours)
            });
            if let Some(menu) = menu {
                call(env, &menu, "hide", "(J)V", &[JValue::Long(0)])?;
            }
            if let Some(first) = first {
                // 시스템은 손을 뗄 때 흔들린 것을 되돌린다. 그 뒤에 본다.
                keyboard::post(0, move |env| {
                    if let (Some(kept), Some(view)) = (kept, self::view()) {
                        choose_ends(env, &view, kept)?;
                    }
                    reveal(env, first)
                });
            }
            wait_vsync(env)?;
            Ok(false)
        }
    }
}

/// 손잡이에 손가락이 `at`에서 `action`을 했다고 알린다.
fn tell(env: &mut JNIEnv, action: i32, at: (f32, f32)) -> JniResult<()> {
    let dragged = OVERLAY.with_borrow(|overlay| overlay.as_ref()?.dragged.clone());
    let Some(handle) = dragged else { return Ok(()) };
    if action == DOWN {
        // 시스템은 손잡이의 자리에서 손가락까지의 거리를 잰다. 그 자리는 다음 프레임에야 지금 고른 끝으로 바뀌므로 먼저 바꾼다.
        call(env, &handle, "invalidate", "()V", &[])?;
    }
    let now = env.call_static_method("android/os/SystemClock", "uptimeMillis", "()J", &[])?.j()?;
    let class = "android/view/MotionEvent";
    let arguments = [
        JValue::Long(now),
        JValue::Long(now),
        JValue::Int(action),
        JValue::Float(at.0),
        JValue::Float(at.1),
        JValue::Int(0),
    ];
    let event = env.call_static_method(class, "obtain", "(JJIFFI)Landroid/view/MotionEvent;", &arguments)?.l()?;
    // 이 파일이 지켜보는 `onTouch`를 거치지 않는다.
    env.call_method(&handle, "onTouchEvent", "(Landroid/view/MotionEvent;)Z", &[(&event).into()])?;
    call(env, &event, "recycle", "()V", &[])
}

/// 끌기를 넘겨받은 뒤의 자리로 고른 끝을 옮긴다.
fn take_over(env: &mut JNIEnv) -> JniResult<()> {
    let (Some(grip), Some(view)) = (grip().filter(|grip| grip.ours), view()) else { return Ok(()) };
    if grip.trail.stands() {
        close_magnifier(env, grip)?;
    }
    aim(env, &view, grip)
}

/// 시스템의 확대경을 닫는다. 두면 글이 움직이는 동안 엉뚱한 자리에 남는다. 시스템은 손가락이 줄에서 옆으로 멀어지면 확대경을 닫는다. 손을 뗐다고
/// 알리면 가려진 손잡이가 숨어 끌기가 끝난다. 손가락을 따라오는 손잡이는 함께 멀어지므로, 글자에 맞춰 서는 손잡이에만 한다.
fn close_magnifier(env: &mut JNIEnv, grip: Grip) -> JniResult<()> {
    const FAR: f32 = -100_000.0;
    tell(env, MOVE, (FAR, grip.at.1))
}

/// 글이 보이는 곳의 위와 아래. 화면의 맨 위에서 잰다.
fn seen(env: &mut JNIEnv) -> JniResult<Option<(f32, f32)>> {
    let Some(band) = OVERLAY.with_borrow(|overlay| overlay.as_ref().map(|overlay| overlay.band.clone())) else {
        return Ok(None);
    };
    let from = corner(env, &band)?.1;
    Ok(Some((from, from + env.call_method(&band, "getHeight", "()I", &[])?.i()? as f32)))
}

/// 놓은 손잡이의 줄이 가려져 있으면 보이게 민다. 가려진 채로 두면 시스템이 손잡이를 숨겨 다시 잡을 수 없다.
fn reveal(env: &mut JNIEnv, first: bool) -> JniResult<()> {
    /// 가려졌던 줄의 바깥에 두는 여백(dp).
    const APART: f32 = 12.0;
    let held = OVERLAY.with_borrow(|overlay| overlay.as_ref().is_some_and(|o| o.held.is_some() && o.grip.is_none()));
    let (Some(view), true) = (view(), held) else { return Ok(()) };
    let Some((from, to)) = seen(env)? else { return Ok(()) };
    let ends = ends(env, &view)?;
    let (_, top, bottom) = spot(env, &view, if first { ends.0 } else { ends.1 })?;
    let apart = APART * with_ui(|ui| ui.shape.density).unwrap_or(1.0);
    let by = if top < from { top - from - apart } else { (bottom - to + apart).max(0.0) };
    if by != 0.0 && (top < from || bottom > to) {
        with_ui(|ui| ui.screen.nudge(by, clock()));
        wait_vsync(env)?;
    }
    Ok(())
}

/// 손가락이 가리키는 줄이 글의 끝에 닿은 만큼 화면을 민다. 겹친 글이 끝나면 더 밀지 않는다.
fn run(env: &mut JNIEnv, view: &JObject) -> JniResult<()> {
    let Some(grip) = grip().filter(|grip| grip.pulls) else { return Ok(()) };
    let Some(seen) = seen(env)? else { return Ok(()) };
    let all = env.call_method(view, "getHeight", "()I", &[])?.i()? as f32;
    let top = corner(env, view)?.1;
    let density = with_ui(|ui| ui.shape.density).unwrap_or(1.0);
    let wanted = reach(grip.at.1 + grip.away.1, grip.held, seen, density);
    let more = if wanted > 0.0 { top + all > seen.1 } else { top < seen.0 };
    with_ui(|ui| ui.screen.drift(if more { wanted } else { 0.0 }, clock()));
    if more && wanted != 0.0 && !grip.ours {
        set_grip(Some(Grip { ours: true, ..grip }));
        // 시스템이 손가락을 처리하는 도중일 수 있다.
        keyboard::post(0, take_over);
    }
    if (wanted != 0.0 || grip.ours)
        && let Some(menu) = OVERLAY.with_borrow(|overlay| overlay.as_ref()?.menu.clone())
    {
        // 손가락이 멈춰 있으면 시스템이 끄는 도중에 메뉴를 다시 띄운다.
        const WHILE: i64 = 1_000;
        call(env, &menu, "hide", "(J)V", &[JValue::Long(WHILE)])?;
    }
    wait_vsync(env)
}

/// 글이 움직였으면 손가락이 멈춰 있어도 고른 끝을 손가락이 가리키는 글자로 옮긴다.
fn pull(env: &mut JNIEnv, view: &JObject) -> JniResult<()> {
    let Some(grip) = grip().filter(|grip| grip.pulls) else { return Ok(()) };
    aim(env, view, grip)?;
    run(env, view)
}

/// 고른 끝을 손가락이 가리키는 글자로 옮긴다.
fn aim(env: &mut JNIEnv, view: &JObject, grip: Grip) -> JniResult<()> {
    let (left, top) = corner(env, view)?;
    let place = [grip.at.0 + grip.away.0 - left, grip.at.1 + grip.away.1 - top].map(JValue::Float);
    let at = env.call_method(view, "getOffsetForPosition", "(FF)I", &place)?.i()?;
    let (start, end) = grip.ends;
    let (from, to) = if grip.first { (at.min(end - 1), end) } else { (start, at.max(start + 1)) };
    choose_ends(env, view, (from, to))
}

/// `from`부터 `to`까지 고른다. 고르기가 끝났으면 다시 고르지 않는다.
fn choose_ends(env: &mut JNIEnv, view: &JObject, (from, to): (i32, i32)) -> JniResult<()> {
    let now = ends(env, view)?;
    if now.0 != now.1 && now != (from, to) {
        env.with_local_frame(4, |env| {
            let text = env.call_method(view, "getText", "()Ljava/lang/CharSequence;", &[])?.l()?;
            let arguments = [(&text).into(), JValue::Int(from), JValue::Int(to)];
            let form = "(Landroid/text/Spannable;II)V";
            OURS.set(true);
            let done = env.call_static_method("android/text/Selection", "setSelection", form, &arguments);
            OURS.set(false);
            done?.v()
        })?;
    }
    Ok(())
}

/// 손잡이를 끌어 시스템이 고른 것을 바꿨다. 시스템이 고른 줄에 맞춰 손가락과의 거리를 고친다. 맞추지 않으면 글이 움직일 때 다른 줄이 골라진다.
fn follow_system(env: &mut JNIEnv, view: &JObject, ends: (i32, i32)) -> JniResult<()> {
    let Some(grip) = grip() else {
        // 손잡이를 잡은 것을 모르는데 고른 것이 바뀌었으면 그 손잡이를 찾지 못한 것이다. 고르기를 끝내며 비운 것과, 손잡이를 다 찾아 두고 다른
        // 방법으로 바꾼 것은 뺀다.
        let watched = OVERLAY.with_borrow(|overlay| overlay.as_ref().map_or(0, |overlay| overlay.watched));
        return if ends.0 == ends.1 || watched == 2 { Ok(()) } else { report(env, false) };
    };
    report(env, true)?;
    if grip.ours {
        return Ok(());
    }
    let first = if grip.ends.1 == ends.1 { grip.ends.0 != ends.0 || grip.first } else { false };
    let (_, top, bottom) = spot(env, view, if first { ends.0 } else { ends.1 })?;
    let y = (grip.at.1 + grip.away.1).clamp(top + 1.0, (bottom - 1.0).max(top + 1.0));
    set_grip(Some(Grip { away: (grip.away.0, y - grip.at.1), ends, first, pulls: true, ..grip }));
    run(env, view)
}

/// 고른 것이 바뀌었다.
#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_onSelectionChanged")]
extern "system" fn on_selected(mut env: JNIEnv, view: JObject, start: jint, end: jint) {
    let arguments = [JValue::Int(start), JValue::Int(end)];
    let done = call_parent(&mut env, &view, "android/widget/TextView", "onSelectionChanged", "(II)V", &arguments);
    check(&mut env, "onSelectionChanged", done.map(drop));
    if !OURS.get() {
        let done = follow_system(&mut env, &view, (start, end));
        check(&mut env, "onSelectionChanged", done);
    }
}

/// 손잡이에 닿은 손가락. 화면을 미는 동안이 아니면 보기만 하고 시스템이 처리하게 둔다.
#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_onTouch")]
extern "system" fn on_touch(mut env: JNIEnv, view: JObject, handle: JObject, event: JObject) -> jboolean {
    let done = feel(&mut env, &view, &handle, &event);
    let taken = matches!(done, Ok(true));
    check(&mut env, "onTouch", done.map(drop));
    taken.into()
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

/// 고른 면의 색과, 화면의 위와 아래 가운데 어디에 겹칠지 정한다. `veil`은 글이 불투명한 면에 있을 때 글의 위에 덮는 색이다.
fn color(env: &mut JNIEnv, view: &JObject, veil: Option<Color>) -> JniResult<()> {
    let color = veil.unwrap_or(colors().accent_soft);
    call(env, view, "setHighlightColor", "(I)V", &[JValue::Int(color.0 as i32)])?;
    let Some(band) = OVERLAY.with_borrow(|overlay| overlay.as_ref().map(|overlay| overlay.band.clone())) else {
        return Ok(());
    };
    // 틀에 바탕이 없으므로 그림자는 생기지 않는다.
    let above = if veil.is_some() { 1.0 } else { 0.0 };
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
        OURS.set(true);
        let done = call(env, view, "performAccessibilityAction", "(ILandroid/os/Bundle;)Z", &arguments);
        OURS.set(false);
        done
    })
}

/// 고르기를 끝내고 겹친 글을 치운다. 화면은 그동안 모아 둔 글을 보여 준다.
fn close(env: &mut JNIEnv) -> JniResult<()> {
    let open = OVERLAY.with_borrow_mut(|overlay| {
        let overlay = overlay.as_mut()?;
        overlay.held.take()?;
        (overlay.grip, overlay.dragged, overlay.watched, overlay.logged) = (None, None, 0, false);
        Some((overlay.view.clone(), overlay.menu.take()))
    });
    let Some((view, menu)) = open else { return Ok(()) };
    if let Some(menu) = menu {
        call(env, &menu, "finish", "()V", &[])?;
    }
    set_shown(env, &view, false)?;
    let nothing = env.new_string("")?;
    call(env, &view, "setText", "(Ljava/lang/CharSequence;)V", &[(&nothing).into()])?;
    with_ui(|ui| {
        ui.screen.drift(0.0, clock());
        ui.screen.deselected(clock());
    });
    wait_vsync(env)
}

/// 고른 범위의 원래 글.
fn chosen(env: &mut JNIEnv, view: &JObject) -> JniResult<String> {
    let range = chosen_range(env, view)?;
    let text = OVERLAY.with_borrow(|overlay| {
        let Held { blocks, cover } = overlay.as_ref()?.held.as_ref()?;
        Some(cover.text(blocks, range))
    });
    Ok(text.unwrap_or_default())
}

/// 겹친 글에서 고른 범위.
fn chosen_range(env: &mut JNIEnv, view: &JObject) -> JniResult<Range<usize>> {
    let start = env.call_method(view, "getSelectionStart", "()I", &[])?.i()?.max(0) as usize;
    let end = env.call_method(view, "getSelectionEnd", "()I", &[])?.i()?.max(0) as usize;
    Ok(start.min(end)..start.max(end))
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
    if item == FIX {
        let range = chosen_range(env, view)?;
        let ends = OVERLAY.with_borrow(|overlay| overlay.as_ref()?.held.as_ref()?.cover.ends(range));
        close(env)?;
        if let Some((from, to)) = ends {
            with_ui(|ui| ui.screen.fix(from, to, clock()));
        }
        keyboard::post(0, follow);
        return Ok(true);
    }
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

/// 메뉴의 맨 앞에 "고치기"를 더한다. 누르면 시스템의 항목처럼 `onTextContextMenuItem`이 불린다.
fn offer_fix(env: &mut JNIEnv, menu: &JObject) -> JniResult<()> {
    /// `MenuItem.SHOW_AS_ACTION_ALWAYS`
    const ALWAYS: i32 = 2;
    let name = env.new_string(say::terms::fix())?;
    let form = "(IIILjava/lang/CharSequence;)Landroid/view/MenuItem;";
    let arguments = [JValue::Int(0), JValue::Int(FIX), JValue::Int(0), (&name).into()];
    let item = env.call_method(menu, "add", form, &arguments)?.l()?;
    env.call_method(item, "setShowAsAction", "(I)V", &[JValue::Int(ALWAYS)])?.v()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_CoverText_onCreateActionMode")]
extern "system" fn on_open(mut env: JNIEnv, _: JObject, mode: JObject, menu: JObject) -> jboolean {
    let mode = env.new_global_ref(mode).ok();
    OVERLAY.with_borrow_mut(|overlay| overlay.iter_mut().for_each(|overlay| overlay.menu.clone_from(&mode)));
    if with_ui(|ui| ui.screen.can_fix()) == Some(true) {
        let added = offer_fix(&mut env, &menu);
        check(&mut env, "onCreateActionMode", added);
    }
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
