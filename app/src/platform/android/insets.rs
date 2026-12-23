//! 시스템 막대와 화면 키보드가 가리는 곳.
//!
//! WebView는 시스템 막대의 뒤까지 그리고, 막대가 가리는 폭을 받아 글을 그 안쪽에 둔다. 화면 키보드가 열리면 WebView를 키보드의
//! 위까지로 줄인다. Tauri의 activity는 키보드를 다루지 않아서, 그대로 두면 입력란이 키보드에 가려진다.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{JObject, JValue},
};
use verbatim_core::ipc::Look;
use verbatim_engine::error;

use super::{describe, keyboard, load_class, sdk};
use crate::controller;

/// android.R.id.content. activity에서 WebView를 담은 view다.
const CONTENT: i32 = 0x0102_0002;

/// 시스템이 가리는 곳이 바뀔 때마다 [`Look`]과 WebView의 크기를 고치게 한다.
pub fn listen(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    let content = env.call_method(activity, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(CONTENT)])?.l()?;
    watch(env, activity, &content)
}

/// 시스템이 가리는 곳이 바뀔 때마다 `view`로 [`on_apply`]를 부르게 한다.
pub fn watch(env: &mut JNIEnv, context: &JObject, view: &JObject) -> JniResult<()> {
    let class = load_class(env, context, "dev.verbatim.demo.InsetsListener")?;
    let listener = env.new_object(class, "()V", &[])?;
    let signature = "(Landroid/view/View$OnApplyWindowInsetsListener;)V";
    env.call_method(view, "setOnApplyWindowInsetsListener", signature, &[(&listener).into()])?;
    env.call_method(view, "requestApplyInsets", "()V", &[])?.v()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_InsetsListener_onApplyWindowInsets")]
extern "system" fn on_apply<'a>(
    mut env: JNIEnv<'a>,
    _: JObject<'a>,
    view: JObject<'a>,
    insets: JObject<'a>,
) -> JObject<'a> {
    let applied = match env.call_method(&view, "getId", "()I", &[]).and_then(|id| id.i()) {
        Ok(CONTENT) => apply(&mut env, &view, &insets).map(Some),
        Ok(_) => keyboard::avoid_bars(&mut env, &view, &insets).map(|()| None),
        Err(e) => Err(e),
    };
    match applied {
        Ok(rest) => rest.unwrap_or(insets),
        Err(e) => {
            error!("Verbatim", "insets: {}", describe(&mut env, e));
            insets
        }
    }
}

/// 가려진 곳을 모두 처리하고, WebView가 다시 처리하지 않도록 남은 것이 없음을 돌려준다.
fn apply<'a>(env: &mut JNIEnv<'a>, content: &JObject, insets: &JObject) -> JniResult<JObject<'a>> {
    let modern = sdk(env)? >= 30;
    let (mut edges, keyboard) = if modern {
        let bars = kind(env, "systemBars")? | kind(env, "displayCutout")?;
        let keyboard = kind(env, "ime")?;
        (covered(env, insets, bars)?, covered(env, insets, keyboard)?[BOTTOM])
    } else {
        let mut edges = [0; 4];
        for (edge, name) in edges.iter_mut().zip(["Top", "Right", "Bottom", "Left"]) {
            *edge = env.call_method(insets, format!("getStableInset{name}"), "()I", &[])?.i()?;
        }
        (edges, env.call_method(insets, "getSystemWindowInsetBottom", "()I", &[])?.i()?)
    };
    // 키보드의 높이에는 그 아래에 있는 내비게이션 막대가 들어 있다.
    let typing = keyboard > edges[BOTTOM];
    if typing {
        edges[BOTTOM] = 0;
    }
    let padding = [0, 0, 0, if typing { keyboard } else { 0 }].map(JValue::Int);
    env.call_method(content, "setPadding", "(IIII)V", &padding)?;

    let resources = env.call_method(content, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let metrics = env.call_method(&resources, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?.l()?;
    let density = env.get_field(&metrics, "density", "F")?.f()?;
    controller().view.set_look(Look { insets: edges.map(|px| px as f32 / density), typing });
    if modern {
        env.get_static_field("android/view/WindowInsets", "CONSUMED", "Landroid/view/WindowInsets;")?.l()
    } else {
        env.call_method(insets, "consumeSystemWindowInsets", "()Landroid/view/WindowInsets;", &[])?.l()
    }
}

/// [`covered`]가 돌려주는 순서.
const EDGES: [&str; 4] = ["top", "right", "bottom", "left"];
const BOTTOM: usize = 2;

fn kind(env: &mut JNIEnv, name: &str) -> JniResult<i32> {
    env.call_static_method("android/view/WindowInsets$Type", name, "()I", &[])?.i()
}

/// `kinds`가 가리는 폭(px).
fn covered(env: &mut JNIEnv, insets: &JObject, kinds: i32) -> JniResult<[i32; 4]> {
    let covered = env.call_method(insets, "getInsets", "(I)Landroid/graphics/Insets;", &[JValue::Int(kinds)])?.l()?;
    let mut edges = [0; 4];
    for (edge, name) in edges.iter_mut().zip(EDGES) {
        *edge = env.get_field(&covered, name, "I")?.i()?;
    }
    Ok(edges)
}
