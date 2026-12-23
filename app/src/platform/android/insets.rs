//! 시스템 막대와 화면 키보드가 가리는 곳.
//!
//! WebView는 시스템 막대의 뒤까지 그리고, 막대가 가리는 폭을 받아 글을 그 안쪽에 둔다. 화면 키보드가 열리면 WebView를 키보드의
//! 위까지로 줄인다. 시스템은 막대의 뒤까지 그리는 창을 줄이지 않으므로, 그대로 두면 입력란이 키보드에 가려진다.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{JObject, JValue},
};
use verbatim_core::ipc::Look;
use verbatim_engine::error;

use super::{describe, load_class};
use crate::controller;

/// android.R.id.content. activity에서 WebView를 담은 view다.
const CONTENT: i32 = 0x0102_0002;

/// 시스템이 가리는 곳이 바뀔 때마다 [`Look`]과 WebView의 크기를 고치게 한다.
pub fn listen(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    let content = env.call_method(activity, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(CONTENT)])?.l()?;
    let class = load_class(env, activity, "dev.verbatim.demo.InsetsListener")?;
    let listener = env.new_object(class, "()V", &[])?;
    let signature = "(Landroid/view/View$OnApplyWindowInsetsListener;)V";
    env.call_method(&content, "setOnApplyWindowInsetsListener", signature, &[(&listener).into()])?;
    env.call_method(&content, "requestApplyInsets", "()V", &[])?.v()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_InsetsListener_onApplyWindowInsets")]
extern "system" fn on_apply<'a>(
    mut env: JNIEnv<'a>,
    _: JObject<'a>,
    view: JObject<'a>,
    insets: JObject<'a>,
) -> JObject<'a> {
    apply(&mut env, &view, &insets).unwrap_or_else(|e| {
        error!("Verbatim", "insets: {}", describe(&mut env, e));
        insets
    })
}

/// 가려진 곳을 모두 처리하고, WebView가 다시 처리하지 않도록 남은 것이 없음을 돌려준다.
fn apply<'a>(env: &mut JNIEnv<'a>, content: &JObject, insets: &JObject) -> JniResult<JObject<'a>> {
    let (mut edges, keyboard) = edges(env, insets)?;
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
    let insets = edges.map(|px| px as f32 / density);
    controller().view.change_look(|look| *look = Look { insets, typing, ..*look });
    consumed(env)
}

/// 시스템 막대와 화면 모서리가 가리는 폭(위, 오른쪽, 아래, 왼쪽)과 화면 키보드의 높이(px).
pub fn edges(env: &mut JNIEnv, insets: &JObject) -> JniResult<([i32; 4], i32)> {
    let bars = kind(env, "systemBars")? | kind(env, "displayCutout")?;
    let keyboard = kind(env, "ime")?;
    Ok((covered(env, insets, bars)?, covered(env, insets, keyboard)?[BOTTOM]))
}

/// 가려진 곳을 모두 처리했다는 값.
pub fn consumed<'a>(env: &mut JNIEnv<'a>) -> JniResult<JObject<'a>> {
    env.get_static_field("android/view/WindowInsets", "CONSUMED", "Landroid/view/WindowInsets;")?.l()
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
