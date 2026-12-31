//! 시스템 막대와 화면 키보드가 가리는 곳.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{JObject, JValue},
};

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
