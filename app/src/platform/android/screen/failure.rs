//! 화면을 열지 못했을 때 하는 일.
//!
//! 바탕색만 보이는 채로 두지 않는다. 하던 일이 없으면 프로세스를 한 번 새로 시작해 보고, 그래도 열지 못하면 할 일을 글로 보여 준다. 이 글은
//! 시스템의 View로 그린다. 앱의 화면을 그리지 못하는 때이기 때문이다.

use std::sync::atomic::{AtomicBool, Ordering};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{JObject, JValue},
};
use verbatim_engine::error;

use super::{call, release};
use crate::{
    CONTROLLER,
    platform::android::{describe, exit, is_night, match_system_bars, resource, service},
};

/// 프로세스를 새로 시작해서 연 것임을 intent에 적는 이름. 있으면 다시 시작하지 않는다.
const RESTARTED: &str = "restarted";

/// 지금 activity의 화면을 열지 못해 글을 보이고 있는지 여부.
static FAILED: AtomicBool = AtomicBool::new(false);

pub fn failed() -> bool {
    FAILED.load(Ordering::SeqCst)
}

/// 새 activity가 화면을 처음부터 연다.
pub fn reset() {
    FAILED.store(false, Ordering::SeqCst);
}

/// 화면을 열지 못했다. UI 스레드에서, 시스템이 그리는 도중이 아닐 때 부른다.
pub fn give_up(env: &mut JNIEnv, activity: &JObject) {
    if FAILED.swap(true, Ordering::SeqCst) {
        return;
    }
    // 받아쓰는 중이면 끝까지 받아쓰게 둔다.
    let working = CONTROLLER.get().is_some_and(|controller| controller.is_working());
    let restarted = if working { Ok(()) } else { restart(env, activity) };
    log(env, "restart", restarted);
    let told = tell(env, activity);
    log(env, "tell", told);
}

fn log(env: &mut JNIEnv, name: &str, result: JniResult<()>) {
    if let Err(e) = result {
        error!("Verbatim", "{name}: {}", describe(env, e));
    }
}

/// 앱을 새 프로세스에서 다시 연다. 이미 그렇게 연 것이면 아무 일도 하지 않고 돌아온다.
fn restart(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    let name = env.new_string(RESTARTED)?;
    let intent = env.call_method(activity, "getIntent", "()Landroid/content/Intent;", &[])?.l()?;
    let arguments = [(&name).into(), JValue::Bool(0)];
    if env.call_method(&intent, "getBooleanExtra", "(Ljava/lang/String;Z)Z", &arguments)?.z()? {
        return Ok(());
    }
    error!("Verbatim", "the screen failed to open, starting the app again");
    let package = env.call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
    let class = env.new_string(service::ACTIVITY)?;
    let form = "(Ljava/lang/String;Ljava/lang/String;)V";
    let component = env.new_object("android/content/ComponentName", form, &[(&package).into(), (&class).into()])?;
    let form = "(Landroid/content/ComponentName;)Landroid/content/Intent;";
    let made =
        env.call_static_method("android/content/Intent", "makeRestartActivityTask", form, &[(&component).into()])?;
    let intent = made.l()?;
    let form = "(Ljava/lang/String;Z)Landroid/content/Intent;";
    env.call_method(&intent, "putExtra", form, &[(&name).into(), JValue::Bool(1)])?;
    call(env, activity, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])?;
    exit()
}

/// 할 일을 글로 보여 준다.
fn tell(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    // Gravity.CENTER
    const CENTER: i32 = 17;
    const MARGIN: f32 = 32.0;
    error!("Verbatim", "the screen failed to open");
    release();
    let resources = env.call_method(activity, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let metrics = env.call_method(&resources, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?.l()?;
    let margin = (env.get_field(&metrics, "density", "F")?.f()? * MARGIN) as i32;
    let view = env.new_object("android/widget/TextView", "(Landroid/content/Context;)V", &[activity.into()])?;
    let text = resource(env, activity, "string", "screen_failed")?;
    call(env, &view, "setText", "(I)V", &[JValue::Int(text)])?;
    call(env, &view, "setTextSize", "(F)V", &[JValue::Float(16.0)])?;
    call(env, &view, "setGravity", "(I)V", &[JValue::Int(CENTER)])?;
    call(env, &view, "setPadding", "(IIII)V", &[JValue::Int(margin); 4])?;
    call(env, activity, "setContentView", "(Landroid/view/View;)V", &[(&view).into()])?;
    // 바탕과 글의 색은 시스템의 자원을 따른다.
    let form = "()Landroid/content/res/Configuration;";
    let configuration = env.call_method(&resources, "getConfiguration", form, &[])?.l()?;
    let dark = is_night(env, &configuration)?;
    match_system_bars(env, activity, dark)
}
