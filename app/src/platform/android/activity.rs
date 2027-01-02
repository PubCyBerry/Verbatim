//! 화면이 있는 activity. 클래스는 xtask가 만들고(xtask/src/class.rs), 메서드는 시스템의 원래 동작을 한 뒤 [`screen`]에 넘긴다.

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{JObject, JValue},
    sys::jboolean,
};
use verbatim_engine::error;

use super::{SETTINGS, call_parent, describe, opened_as, picking, read_extras, screen};
use crate::controller;

const ACTIVITY: &str = "android/app/Activity";

/// 오류가 났으면 기록하고 이어 간다.
fn check<T: Default>(env: &mut JNIEnv, name: &str, result: JniResult<T>) -> T {
    result.unwrap_or_else(|e| {
        error!("Verbatim", "{name}: {}", describe(env, e));
        T::default()
    })
}

/// activity가 다시 정한 메서드의 원래 동작.
fn parent(env: &mut JNIEnv, activity: &JObject, name: &str, form: &str, arguments: &[JValue]) {
    let done = call_parent(env, activity, ACTIVITY, name, form, arguments).map(drop);
    check(env, name, done);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onCreate")]
extern "system" fn on_create(mut env: JNIEnv, activity: JObject, saved: JObject) {
    parent(&mut env, &activity, "onCreate", "(Landroid/os/Bundle;)V", &[(&saved).into()]);
    let ready = set_up(&mut env, &activity);
    check(&mut env, "onCreate", ready);
    screen::on_create(&mut env, &activity, !saved.is_null());
    // 다시 만든 activity에는 앞서 받은 intent가 그대로 있다. 화면이 있어야 받은 것을 알릴 수 있으므로 화면을 연 뒤에 읽는다.
    if saved.is_null() {
        let intent =
            env.call_method(&activity, "getIntent", "()Landroid/content/Intent;", &[]).and_then(|intent| intent.l());
        let intent = check(&mut env, "getIntent", intent);
        picking::share(&mut env, &intent);
        open_settings(&mut env, &intent);
    }
}

fn set_up(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    env.call_method(&window, "setDecorFitsSystemWindows", "(Z)V", &[JValue::Bool(0)])?;

    // OnBackInvokedDispatcher.PRIORITY_DEFAULT
    const DEFAULT: i32 = 0;
    let form = "()Landroid/window/OnBackInvokedDispatcher;";
    let back = env.call_method(activity, "getOnBackInvokedDispatcher", form, &[])?.l()?;
    let form = "(ILandroid/window/OnBackInvokedCallback;)V";
    env.call_method(&back, "registerOnBackInvokedCallback", form, &[JValue::Int(DEFAULT), activity.into()])?.v()
}

/// 화면이 다시 보인다.
#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onStart")]
extern "system" fn on_start(mut env: JNIEnv, activity: JObject) {
    parent(&mut env, &activity, "onStart", "()V", &[]);
    screen::on_start(&mut env);
}

/// 다른 앱으로 넘어갔거나 화면이 꺼졌다.
#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onStop")]
extern "system" fn on_stop(mut env: JNIEnv, activity: JObject) {
    parent(&mut env, &activity, "onStop", "()V", &[]);
    screen::on_stop();
}

#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onResume")]
extern "system" fn on_resume(mut env: JNIEnv, activity: JObject) {
    parent(&mut env, &activity, "onResume", "()V", &[]);
    screen::on_resume();
}

#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onDestroy")]
extern "system" fn on_destroy(mut env: JNIEnv, activity: JObject) {
    parent(&mut env, &activity, "onDestroy", "()V", &[]);
    screen::on_destroy(&mut env, &activity);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onWindowFocusChanged")]
extern "system" fn on_window_focus_changed(mut env: JNIEnv, activity: JObject, focused: jboolean) {
    parent(&mut env, &activity, "onWindowFocusChanged", "(Z)V", &[JValue::Bool(focused)]);
    screen::on_focus(focused != 0);
}

/// [`SETTINGS`]로 열었으면 설정을 보인다. 이름만 보고 intent의 다른 값은 읽지 않는다.
fn open_settings(env: &mut JNIEnv, intent: &JObject) {
    if intent.is_null() {
        return;
    }
    let opened = opened_as(env, intent, SETTINGS);
    if check(env, "getComponent", opened) {
        screen::open_settings();
    }
}

/// 열려 있는 앱을 다시 열었다. 다른 앱이 공유한 음성 파일이면 받아쓰고, 자동 시험의 값이 들어 있으면 그 시험을 시작한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onNewIntent")]
extern "system" fn on_new_intent(mut env: JNIEnv, activity: JObject, intent: JObject) {
    parent(&mut env, &activity, "onNewIntent", "(Landroid/content/Intent;)V", &[(&intent).into()]);
    picking::share(&mut env, &intent);
    open_settings(&mut env, &intent);
    let extras = read_extras(&mut env, &intent);
    controller().run_autotest(&check(&mut env, "onNewIntent", extras));
}

/// 뒤로 가기. 화면에 닫거나 돌아갈 것이 없으면 홈 화면으로 나간다. 화면을 열지 못했으면 앱을 끝내, 다시 열 때 처음부터 시작하게 한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onBackInvoked")]
extern "system" fn on_back(mut env: JNIEnv, activity: JObject) {
    if !screen::on_back(&mut env) {
        let left = if screen::failed() {
            env.call_method(&activity, "finish", "()V", &[])
        } else {
            env.call_method(&activity, "moveTaskToBack", "(Z)Z", &[JValue::Bool(1)])
        };
        let left = left.map(drop);
        check(&mut env, "onBackInvoked", left);
    }
}

/// 예전 방식의 뒤로 가기. 새 방식을 켜지 않은 Android 14까지(`res/values/back.xml`)에서 [`on_back`] 대신 온다.
#[unsafe(export_name = "Java_dev_verbatim_demo_MainActivity_onBackPressed")]
extern "system" fn on_back_pressed(env: JNIEnv, activity: JObject) {
    on_back(env, activity);
}
