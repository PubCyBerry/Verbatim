//! 앱에 담은 글꼴의 `Typeface`. 앱의 화면과 키보드가 함께 쓴다.

use std::{collections::HashMap, sync::Mutex};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JValue},
};
use verbatim_core::font::{FILE, WEIGHTS};
use verbatim_engine::error;

/// 굵기가 `weight`인 글꼴. 이 글꼴에 없는 글자는 시스템의 글꼴로 이어진다.
///
/// 굵기마다 한 번만 만든다. 글꼴 파일은 라이브러리에 들어 있는 것을 복사하지 않고 읽는다. 읽지 못하면 시스템의 글꼴을 쓴다. 키보드를 아예 쓰지
/// 못하는 것보다 낫다.
pub fn typeface(env: &mut JNIEnv, weight: i32) -> JniResult<GlobalRef> {
    static MADE: Mutex<Option<HashMap<i32, GlobalRef>>> = Mutex::new(None);
    let weight = weight.clamp(WEIGHTS[0], WEIGHTS[1]);
    let mut made = MADE.lock().unwrap();
    let made = made.get_or_insert_default();
    if let Some(typeface) = made.get(&weight) {
        return Ok(typeface.clone());
    }
    let typeface = env.with_local_frame(16, |env| make(env, weight)).or_else(|e| {
        env.exception_clear()?;
        error!("Verbatim", "could not open the bundled font at {weight}: {e}");
        env.with_local_frame(8, |env| usual(env, weight))
    })?;
    made.insert(weight, typeface.clone());
    Ok(typeface)
}

/// 시스템의 글꼴.
fn usual(env: &mut JNIEnv, weight: i32) -> JniResult<GlobalRef> {
    const TYPEFACE: &str = "android/graphics/Typeface";
    let usual = env.get_static_field(TYPEFACE, "DEFAULT", "Landroid/graphics/Typeface;")?.l()?;
    let form = "(Landroid/graphics/Typeface;IZ)Landroid/graphics/Typeface;";
    let arguments = [(&usual).into(), JValue::Int(weight), JValue::Bool(0)];
    let typeface = env.call_static_method(TYPEFACE, "create", form, &arguments)?.l()?;
    env.new_global_ref(typeface)
}

fn make(env: &mut JNIEnv, weight: i32) -> JniResult<GlobalRef> {
    const FONT: &str = "android/graphics/fonts/Font$Builder";
    const FAMILY: &str = "android/graphics/fonts/FontFamily$Builder";
    const TYPEFACE: &str = "android/graphics/Typeface$CustomFallbackBuilder";
    // SAFETY: 글꼴 파일은 프로세스가 끝날 때까지 그 자리에 있고, Android는 읽기만 한다.
    let file = unsafe { env.new_direct_byte_buffer(FILE.as_ptr().cast_mut(), FILE.len())? };
    let font = env.new_object(FONT, "(Ljava/nio/ByteBuffer;)V", &[(&file).into()])?;
    let axes = env.new_string(format!("'wght' {weight}"))?;
    let form = format!("(Ljava/lang/String;)L{FONT};");
    env.call_method(&font, "setFontVariationSettings", form, &[(&axes).into()])?;
    // 적어 두지 않으면 Android가 400으로 보고 굵은 글을 한 번 더 굵게 만든다.
    env.call_method(&font, "setWeight", format!("(I)L{FONT};"), &[JValue::Int(weight)])?;
    let font = env.call_method(&font, "build", "()Landroid/graphics/fonts/Font;", &[])?.l()?;
    let family = env.new_object(FAMILY, "(Landroid/graphics/fonts/Font;)V", &[(&font).into()])?;
    let family = env.call_method(&family, "build", "()Landroid/graphics/fonts/FontFamily;", &[])?.l()?;
    let typeface = env.new_object(TYPEFACE, "(Landroid/graphics/fonts/FontFamily;)V", &[(&family).into()])?;
    let system = env.new_string("sans-serif")?;
    let form = format!("(Ljava/lang/String;)L{TYPEFACE};");
    env.call_method(&typeface, "setSystemFallback", form, &[(&system).into()])?;
    // FontStyle.FONT_SLANT_UPRIGHT
    let style = [JValue::Int(weight), JValue::Int(0)];
    let style = env.new_object("android/graphics/fonts/FontStyle", "(II)V", &style)?;
    let form = format!("(Landroid/graphics/fonts/FontStyle;)L{TYPEFACE};");
    env.call_method(&typeface, "setStyle", form, &[(&style).into()])?;
    let typeface = env.call_method(&typeface, "build", "()Landroid/graphics/Typeface;", &[])?.l()?;
    env.new_global_ref(typeface)
}
