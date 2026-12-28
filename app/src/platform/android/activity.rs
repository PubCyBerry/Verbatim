//! 화면이 있는 activity와 WebView.
//!
//! wry와 tauri에는 이 일을 하는 Kotlin 클래스가 들어 있고, 두 crate의 Rust 코드는 그 클래스를 이름으로 찾아 쓴다. 여기서는 xtask가
//! 만든 같은 이름의 클래스가 그 자리에 있고(xtask/src/class.rs), 메서드는 이 파일의 함수다. 두 crate가 Kotlin에서 부르도록
//! 내보낸 함수(`Java_dev_verbatim_demo_Rust_*`)는 여기서 바로 부른다.
//!
//! wry와 tauri가 공개하지 않은 약속에 기대므로 두 crate의 버전을 올릴 때마다 Kotlin 클래스에서 달라진 것을 확인한다.

use std::{
    sync::{
        Mutex, Once, OnceLock,
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JClass, JObject, JString, JValue},
    sys::{jboolean, jint, jobject},
};
use verbatim_engine::error;

use super::{
    SETTINGS, app, call_parent, describe, insets, load_class, opened_as, picking, read_extras, resource, screen,
};
use crate::{CONTROLLER, controller};

const ACTIVITY: &str = "android/app/Activity";

/// tauri.conf.json에 있는 창의 이름. wry는 WebView를 이 이름으로 구분한다.
const WINDOW: &str = "main";

/// 화면의 주소. [`override_url`]이 다른 주소로 나가지 못하게 하므로 모든 요청은 이 주소에서 온다.
const PAGE: &str = "http://tauri.localhost/";

/// 화면이 보이는지 여부. UI 스레드만 바꾼다.
static VISIBLE: AtomicBool = AtomicBool::new(false);

/// 마지막으로 보이기 시작한 activity의 번호. UI 스레드만 쓴다.
static SHOWN: AtomicI32 = AtomicI32::new(0);

/// 이 시간 안에 WebView의 렌더러가 다시 끝나면 바로 되살리지 않는다. 화면을 그릴 때마다 끝나면 멈추지 않고 되풀이한다.
const REVIVE_AGAIN: Duration = Duration::from_secs(10);

/// activity를 다시 만들 때 넘겨받는 번호의 이름.
const ID: &str = "id";

unsafe extern "C" {
    fn Java_dev_verbatim_demo_Rust_onFirstActivityCreate(env: JNIEnv, class: JClass);
    fn Java_dev_verbatim_demo_Rust_onFirstActivityCreateWry(env: JNIEnv, class: JClass);
    fn Java_dev_verbatim_demo_Rust_onCreate(env: JNIEnv, class: JClass, activity: JObject);
    fn Java_dev_verbatim_demo_Rust_onStart(env: JNIEnv, class: JClass, activity: JObject);
    fn Java_dev_verbatim_demo_Rust_onResume(env: JNIEnv, class: JClass, activity: JObject);
    fn Java_dev_verbatim_demo_Rust_onPause(env: JNIEnv, class: JClass, activity: JObject);
    fn Java_dev_verbatim_demo_Rust_onStop(env: JNIEnv, class: JClass, activity: JObject);
    fn Java_dev_verbatim_demo_Rust_onDestroy(env: JNIEnv, class: JClass, activity: JObject);
    fn Java_dev_verbatim_demo_Rust_onWindowFocusChanged(env: JNIEnv, class: JClass, activity: JObject, focused: i32);
    fn Java_dev_verbatim_demo_Rust_onWebviewDestroy(env: JNIEnv, class: JClass, activity: JObject, id: JString);
    fn Java_dev_verbatim_demo_Rust_onEval(env: JNIEnv, class: JClass, webview: JString, id: jint, result: JString);
    fn Java_dev_verbatim_demo_Rust_ipc(env: JNIEnv, class: JClass, webview: JString, url: JString, body: JString);
    fn Java_dev_verbatim_demo_Rust_handleRequest(
        env: JNIEnv,
        class: JClass,
        webview: JString,
        request: JObject,
        scripts_added: jboolean,
    ) -> jobject;
}

/// tao나 wry가 내보낸 함수를 부른다. 두 crate는 class를 쓰지 않는다.
macro_rules! tell {
    ($function:ident, $env:expr $(, $argument:expr)*) => {
        // SAFETY: 지금 스레드의 env와, 이 함수가 끝날 때까지 유효한 객체를 넘긴다.
        unsafe { $function($env.unsafe_clone(), JClass::default() $(, $argument)*) }
    };
}

/// 같은 객체를 가리키는 값. tao와 wry의 함수는 객체를 값으로 받는다.
fn same<'a>(object: &JObject<'a>) -> JObject<'a> {
    // SAFETY: 원래 값과 같은 동안만 유효한 local reference를 옮겨 적는다. JObject는 버려질 때 아무것도 하지 않는다.
    unsafe { JObject::from_raw(object.as_raw()) }
}

/// 오류가 났으면 기록하고 이어 간다.
fn check<T: Default>(env: &mut JNIEnv, name: &str, result: JniResult<T>) -> T {
    result.unwrap_or_else(|e| {
        error!("Verbatim", "{name}: {}", describe(env, e));
        T::default()
    })
}

fn text<'a>(env: &mut JNIEnv<'a>, text: &str) -> JString<'a> {
    let made = env.new_string(text);
    check(env, "new_string", made)
}

/// activity가 다시 정한 메서드의 원래 동작.
fn parent(env: &mut JNIEnv, activity: &JObject, name: &str, form: &str, arguments: &[JValue]) {
    let done = call_parent(env, activity, ACTIVITY, name, form, arguments).map(drop);
    check(env, name, done);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onCreate")]
extern "system" fn on_create(mut env: JNIEnv, activity: JObject, saved: JObject) {
    parent(&mut env, &activity, "onCreate", "(Landroid/os/Bundle;)V", &[(&saved).into()]);
    let chosen = screen::chosen(&mut env, &activity);
    let ready = set_up(&mut env, &activity, &saved);
    check(&mut env, "onCreate", ready);
    let intent = env.call_method(&activity, "getIntent", "()Landroid/content/Intent;", &[]);
    let intent = intent.and_then(|intent| screen::read_choice(&mut env, &activity, &intent.l()?));
    check(&mut env, "getIntent", intent);
    // 다시 만든 activity에는 앞서 받은 intent가 그대로 있다.
    if saved.is_null() {
        let intent =
            env.call_method(&activity, "getIntent", "()Landroid/content/Intent;", &[]).and_then(|intent| intent.l());
        let intent = check(&mut env, "getIntent", intent);
        picking::share(&mut env, &intent);
        open_settings(&mut env, &intent);
    }
    if chosen {
        return screen::on_create(&mut env, &activity, !saved.is_null());
    }
    tell!(Java_dev_verbatim_demo_Rust_onCreate, env, same(&activity));
    static FIRST: Once = Once::new();
    FIRST.call_once(|| {
        tell!(Java_dev_verbatim_demo_Rust_onFirstActivityCreate, env);
        tell!(Java_dev_verbatim_demo_Rust_onFirstActivityCreateWry, env);
    });
}

fn set_up(env: &mut JNIEnv, activity: &JObject, saved: &JObject) -> JniResult<()> {
    // tao와 wry는 activity를 번호로 구분하고, 설정이 바뀌어 다시 만든 activity에는 앞의 번호가 이어지기를 기대한다.
    let mut id = 0;
    if !saved.is_null() {
        let name = env.new_string(ID)?;
        id = env.call_method(saved, "getInt", "(Ljava/lang/String;)I", &[(&name).into()])?.i()?;
    }
    if id == 0 {
        let form = "(Ljava/lang/Object;)I";
        id = env.call_static_method("java/lang/System", "identityHashCode", form, &[activity.into()])?.i()?;
    }
    env.set_field(activity, "id", "I", JValue::Int(id))?;

    let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    env.call_method(&window, "setDecorFitsSystemWindows", "(Z)V", &[JValue::Bool(0)])?;

    // OnBackInvokedDispatcher.PRIORITY_DEFAULT
    const DEFAULT: i32 = 0;
    let form = "()Landroid/window/OnBackInvokedDispatcher;";
    let back = env.call_method(activity, "getOnBackInvokedDispatcher", form, &[])?.l()?;
    let form = "(ILandroid/window/OnBackInvokedCallback;)V";
    env.call_method(&back, "registerOnBackInvokedCallback", form, &[JValue::Int(DEFAULT), activity.into()])?.v()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onSaveInstanceState")]
extern "system" fn on_save_instance_state(mut env: JNIEnv, activity: JObject, state: JObject) {
    parent(&mut env, &activity, "onSaveInstanceState", "(Landroid/os/Bundle;)V", &[(&state).into()]);
    let name = text(&mut env, ID);
    let id = env.get_field(&activity, "id", "I");
    let saved = id.and_then(|id| {
        env.call_method(&state, "putInt", "(Ljava/lang/String;I)V", &[(&name).into(), id.borrow()])?.v()
    });
    check(&mut env, "onSaveInstanceState", saved);
}

fn show(visible: bool) {
    VISIBLE.store(visible, Ordering::SeqCst);
    if let Some(controller) = CONTROLLER.get() {
        controller.set_visible(visible);
    }
}

/// 화면이 보이는지를 제어부에 넘긴다. activity의 첫 onStart와 onStop은 제어부가 만들어지기 전에 올 수 있다.
///
/// 넘기는 사이에 UI 스레드가 [`show`]로 새 값을 넘겼으면 이전 값으로 덮어썼을 수 있으므로 다시 넘긴다.
pub(super) fn share_visible() {
    loop {
        let visible = VISIBLE.load(Ordering::SeqCst);
        controller().set_visible(visible);
        if VISIBLE.load(Ordering::SeqCst) == visible {
            break;
        }
    }
}

/// 화면이 다시 보인다.
#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onStart")]
extern "system" fn on_start(mut env: JNIEnv, activity: JObject) {
    parent(&mut env, &activity, "onStart", "()V", &[]);
    if screen::active() {
        return screen::on_start(&mut env);
    }
    SHOWN.store(id_of(&mut env, &activity), Ordering::Relaxed);
    show(true);
    tell!(Java_dev_verbatim_demo_Rust_onStart, env, same(&activity));
}

/// 다른 앱으로 넘어갔거나 화면이 꺼졌다.
#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onStop")]
extern "system" fn on_stop(mut env: JNIEnv, activity: JObject) {
    parent(&mut env, &activity, "onStop", "()V", &[]);
    if screen::active() {
        return screen::on_stop();
    }
    // 앱이 켜지는 도중에 다시 열면 새 activity가 보인 뒤에 앞의 activity가 가려진다.
    if SHOWN.load(Ordering::Relaxed) == id_of(&mut env, &activity) {
        show(false);
    }
    tell!(Java_dev_verbatim_demo_Rust_onStop, env, same(&activity));
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onResume")]
extern "system" fn on_resume(mut env: JNIEnv, activity: JObject) {
    parent(&mut env, &activity, "onResume", "()V", &[]);
    if screen::active() {
        return screen::on_resume();
    }
    tell!(Java_dev_verbatim_demo_Rust_onResume, env, same(&activity));
    call_web_view(&mut env, &activity, "onResume");
    let lost = env.get_field(&activity, "lost", "Z").and_then(|lost| lost.z());
    if check(&mut env, "onResume", lost) {
        revive(&mut env, &activity);
    }
}

/// activity를 다시 만든다. 설정이 바뀌었을 때처럼 tao는 창을 그대로 두고, wry는 같은 창에 WebView를 새로 만든다.
fn revive(env: &mut JNIEnv, activity: &JObject) {
    let started = env.call_method(activity, "recreate", "()V", &[]).map(drop);
    check(env, "recreate", started);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onPause")]
extern "system" fn on_pause(mut env: JNIEnv, activity: JObject) {
    parent(&mut env, &activity, "onPause", "()V", &[]);
    if screen::active() {
        return;
    }
    tell!(Java_dev_verbatim_demo_Rust_onPause, env, same(&activity));
    call_web_view(&mut env, &activity, "onPause");
}

/// WebView가 있으면 인자와 반환값이 없는 메서드를 부른다.
fn call_web_view(env: &mut JNIEnv, activity: &JObject, method: &str) {
    let called = env.get_field(activity, "webView", "Landroid/webkit/WebView;").and_then(|view| view.l());
    let called =
        called.and_then(|view| if view.is_null() { Ok(()) } else { env.call_method(&view, method, "()V", &[])?.v() });
    check(env, method, called);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onDestroy")]
extern "system" fn on_destroy(mut env: JNIEnv, activity: JObject) {
    parent(&mut env, &activity, "onDestroy", "()V", &[]);
    if screen::active() {
        return screen::on_destroy(&mut env, &activity);
    }
    let told = tell_destroyed(&mut env, &activity);
    check(&mut env, "onDestroy", told);
}

/// tao와 wry에 activity가 없어졌다고 알린다.
///
/// wry는 UI 스레드가 할 일을 여덟 개까지만 쌓아 두고, 가득 차 있으면 자리가 날 때까지 기다린다. 앱이 켜지는 도중에는 가득 찰 수
/// 있고, 그때 UI 스레드에서 알리면 자리를 낼 스레드가 기다리게 되어 앱이 멈춘다. tao가 알린 뒤에는 새 창이 만들어질 수 있으므로
/// wry에 먼저 알린다.
fn tell_destroyed(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    let (vm, activity) = (env.get_java_vm()?, env.new_global_ref(activity)?);
    let spawned = thread::Builder::new().name("destroyed".to_owned()).spawn(move || {
        let mut env = vm.attach_current_thread().expect("the VM is running");
        let window = text(&mut env, WINDOW);
        tell!(Java_dev_verbatim_demo_Rust_onWebviewDestroy, env, same(activity.as_obj()), window);
        tell!(Java_dev_verbatim_demo_Rust_onDestroy, env, same(activity.as_obj()));
    });
    spawned.expect("a thread can be started");
    Ok(())
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onWindowFocusChanged")]
extern "system" fn on_window_focus_changed(mut env: JNIEnv, activity: JObject, focused: jboolean) {
    parent(&mut env, &activity, "onWindowFocusChanged", "(Z)V", &[JValue::Bool(focused)]);
    if screen::active() {
        return screen::on_focus(focused != 0);
    }
    tell!(Java_dev_verbatim_demo_Rust_onWindowFocusChanged, env, same(&activity), focused.into());
}

/// 열려 있는 앱을 다시 열었다. 다른 앱이 공유한 음성 파일이면 받아쓰고, 자동 시험의 값이 들어 있으면 그 시험을 시작한다.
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

#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onNewIntent")]
extern "system" fn on_new_intent(mut env: JNIEnv, activity: JObject, intent: JObject) {
    parent(&mut env, &activity, "onNewIntent", "(Landroid/content/Intent;)V", &[(&intent).into()]);
    let chosen = screen::read_choice(&mut env, &activity, &intent);
    check(&mut env, "onNewIntent", chosen);
    picking::share(&mut env, &intent);
    open_settings(&mut env, &intent);
    let extras = read_extras(&mut env, &intent);
    controller().run_autotest(&check(&mut env, "onNewIntent", extras));
}

/// 뒤로 가기. 화면이 처리하고, 아직 화면이 없으면 홈 화면으로 나간다.
#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_onBackInvoked")]
extern "system" fn on_back(mut env: JNIEnv, activity: JObject) {
    let went = if screen::active() {
        screen::on_back(&mut env)
    } else {
        CONTROLLER.get().is_some_and(|controller| controller.view.back())
    };
    if !went {
        let left = env.call_method(&activity, "moveTaskToBack", "(Z)Z", &[JValue::Bool(1)]).map(drop);
        check(&mut env, "onBackInvoked", left);
    }
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_getId")]
extern "system" fn get_id(mut env: JNIEnv, activity: JObject) -> jint {
    id_of(&mut env, &activity)
}

fn id_of(env: &mut JNIEnv, activity: &JObject) -> jint {
    let id = env.get_field(activity, "id", "I").and_then(|id| id.i());
    check(env, "getId", id)
}

/// WebView의 버전. tauri가 앱을 시작할 때 묻는다.
#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_getVersion")]
extern "system" fn get_version<'a>(mut env: JNIEnv<'a>, _: JObject<'a>) -> JObject<'a> {
    let version = web_view_version(&mut env);
    check(&mut env, "getVersion", version)
}

fn web_view_version<'a>(env: &mut JNIEnv<'a>) -> JniResult<JObject<'a>> {
    let form = "()Landroid/content/pm/PackageInfo;";
    let package = env.call_static_method("android/webkit/WebView", "getCurrentWebViewPackage", form, &[])?.l()?;
    env.get_field(&package, "versionName", "Ljava/lang/String;")?.l()
}

/// tao와 wry가 앱의 클래스를 찾는다.
#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_getAppClass")]
extern "system" fn get_app_class<'a>(mut env: JNIEnv<'a>, activity: JObject<'a>, name: JString<'a>) -> JObject<'a> {
    let name: JniResult<String> = env.get_string(&name).map(Into::into);
    let class = name.and_then(|name| load_class(&mut env, &activity, &name)).map(JObject::from);
    check(&mut env, "getAppClass", class)
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_getPluginManager")]
extern "system" fn get_plugin_manager<'a>(mut env: JNIEnv<'a>, activity: JObject<'a>) -> JObject<'a> {
    let class = load_class(&mut env, &activity, "app.tauri.plugin.PluginManager");
    let manager = class.and_then(|class| env.new_object(class, "()V", &[]));
    check(&mut env, "getPluginManager", manager)
}

/// tauri의 plugin은 activity가 있어야 하는 일을 이 클래스에 맡긴다. 앱은 그런 일을 쓰지 않는다.
#[unsafe(export_name = "Java_app_tauri_plugin_PluginManager_load")]
extern "system" fn load_plugin(_: JNIEnv, _: JObject, _: JObject, _: JObject, _: JObject, _: JObject) {}

/// wry가 WebView를 만들고 주소를 읽기 전에 부른다.
#[unsafe(export_name = "Java_dev_verbatim_demo_WryActivity_setWebView")]
extern "system" fn set_web_view(mut env: JNIEnv, activity: JObject, view: JObject) {
    let ready = set_up_web_view(&mut env, &activity, &view);
    check(&mut env, "setWebView", ready);
}

fn set_up_web_view(env: &mut JNIEnv, activity: &JObject, view: &JObject) -> JniResult<()> {
    env.set_field(activity, "webView", "Landroid/webkit/WebView;", view.into())?;
    let settings = env.call_method(view, "getSettings", "()Landroid/webkit/WebSettings;", &[])?.l()?;
    env.call_method(&settings, "setJavaScriptEnabled", "(Z)V", &[JValue::Bool(1)])?;
    insets::listen(env, activity)?;

    // 페이지를 읽기 시작한 뒤에 넣은 객체는 그 페이지에서 보이지 않는다. wry가 만드는 Ipc는 너무 늦게 생긴다.
    let class = load_class(env, activity, "dev.verbatim.demo.Ipc")?;
    let none = JObject::null();
    let form = "(Ldev/verbatim/demo/RustWebView;Ldev/verbatim/demo/RustWebViewClient;)V";
    let ipc = env.new_object(class, form, &[(&none).into(), (&none).into()])?;
    let name = env.new_string("ipc")?;
    let form = "(Ljava/lang/Object;Ljava/lang/String;)V";
    env.call_method(view, "addJavascriptInterface", form, &[(&ipc).into(), (&name).into()])?;

    // WebView의 바탕은 처음에 흰색이라 어두운 모드에서 화면을 열 때 잠깐 보인다.
    let canvas = resource(env, activity, "color", "canvas")?;
    let canvas = env.call_method(activity, "getColor", "(I)I", &[JValue::Int(canvas)])?;
    env.call_method(view, "setBackgroundColor", "(I)V", &[canvas.borrow()])?.v()
}

/// wry는 WebView에 client를 넣기 전에 주소를 넘긴다. client가 있어야 화면의 파일을 읽을 수 있으므로 [`load_page`]까지 미룬다.
#[unsafe(export_name = "Java_dev_verbatim_demo_RustWebView_loadUrlMainThread")]
extern "system" fn load_url_main_thread(mut env: JNIEnv, view: JObject, url: JObject) {
    let kept = env.set_field(&view, "url", "Ljava/lang/String;", (&url).into());
    check(&mut env, "loadUrlMainThread", kept);
}

/// WebView가 준비되고 activity에 들어갔다.
#[unsafe(export_name = "Java_app_tauri_plugin_PluginManager_onWebViewCreated")]
extern "system" fn load_page(mut env: JNIEnv, _: JObject, view: JObject) {
    let url = env.get_field(&view, "url", "Ljava/lang/String;").and_then(|url| url.l());
    let loaded = url.and_then(|url| env.call_method(&view, "loadUrl", "(Ljava/lang/String;)V", &[(&url).into()])?.v());
    check(&mut env, "loadUrl", loaded);
}

/// 화면에 메시지를 보낸다.
#[unsafe(export_name = "Java_dev_verbatim_demo_RustWebView_evalScript")]
extern "system" fn eval_script(mut env: JNIEnv, view: JObject, id: jint, script: JObject) {
    let form = "(Ljava/lang/String;Landroid/webkit/ValueCallback;)V";
    let no_callback = JObject::null();
    let arguments = [(&script).into(), (&no_callback).into()];
    let run = env.call_method(&view, "evaluateJavascript", form, &arguments).map(drop);
    check(&mut env, "evaluateJavascript", run);
    // wry는 결과를 받을 때까지 요청을 기억해 둔다. 앱은 결과를 쓰지 않으므로 기다리지 않고 바로 지우게 한다.
    let result = text(&mut env, "null");
    tell!(Java_dev_verbatim_demo_Rust_onEval, env, JString::default(), id, result);
}

/// 화면의 파일을 Tauri가 앱에 넣어 둔 것으로 답한다. WebView의 백그라운드 스레드에서 실행된다.
#[unsafe(export_name = "Java_dev_verbatim_demo_RustWebViewClient_shouldInterceptRequest")]
extern "system" fn intercept_request<'a>(
    mut env: JNIEnv<'a>,
    _: JObject<'a>,
    _: JObject<'a>,
    request: JObject<'a>,
) -> JObject<'a> {
    let window = text(&mut env, WINDOW);
    // 0이면 Tauri의 초기화 스크립트를 wry가 HTML에 넣어 보낸다.
    let response = tell!(Java_dev_verbatim_demo_Rust_handleRequest, env, window, request, 0);
    // SAFETY: wry가 방금 만든 local reference이거나 null이다.
    let response = unsafe { JObject::from_raw(response) };
    if !response.is_null() {
        let marked = forbid_cache(&mut env, &response);
        check(&mut env, "shouldInterceptRequest", marked);
    }
    response
}

/// 앱을 업데이트한 뒤에 WebView가 지난 버전의 파일을 쓰지 않게 한다.
fn forbid_cache(env: &mut JNIEnv, response: &JObject) -> JniResult<()> {
    let headers = env.call_method(response, "getResponseHeaders", "()Ljava/util/Map;", &[])?.l()?;
    let (name, value) = (env.new_string("Cache-Control")?, env.new_string("no-store")?);
    let form = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
    env.call_method(&headers, "put", form, &[(&name).into(), (&value).into()]).map(drop)
}

/// WebView를 그리는 프로세스가 끝났다. 처리했다고 알리지 않으면 시스템이 받아쓰기와 음성 키보드가 있는 앱까지 끝낸다.
#[unsafe(export_name = "Java_dev_verbatim_demo_RustWebViewClient_onRenderProcessGone")]
extern "system" fn on_render_process_gone(mut env: JNIEnv, _: JObject, view: JObject, _: JObject) -> jboolean {
    error!("Verbatim", "the WebView renderer is gone");
    if let Some(controller) = CONTROLLER.get() {
        controller.view.detach();
    }
    let dropped = drop_web_view(&mut env, &view);
    check(&mut env, "onRenderProcessGone", dropped);
    1
}

/// 더 쓸 수 없는 WebView를 버린다. 화면이 보이면 바로 새로 만들고, 가려져 있으면 다시 보일 때 만든다.
fn drop_web_view(env: &mut JNIEnv, view: &JObject) -> JniResult<()> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let activity = env.call_method(view, "getContext", "()Landroid/content/Context;", &[])?.l()?;
    let none = JObject::null();
    env.set_field(&activity, "webView", "Landroid/webkit/WebView;", (&none).into())?;
    env.set_field(&activity, "lost", "Z", JValue::Bool(1))?;
    let parent = env.call_method(view, "getParent", "()Landroid/view/ViewParent;", &[])?.l()?;
    if !parent.is_null() {
        env.call_method(&parent, "removeView", "(Landroid/view/View;)V", &[view.into()])?;
    }
    env.call_method(view, "destroy", "()V", &[])?;

    let last = LAST.lock().unwrap().replace(Instant::now());
    if VISIBLE.load(Ordering::SeqCst) && last.is_none_or(|last| last.elapsed() > REVIVE_AGAIN) {
        revive(env, &activity);
    }
    Ok(())
}

/// 화면이 다른 주소로 나가려는 것을 모두 막는다. 앱이 직접 여는 주소에는 불리지 않는다.
#[unsafe(export_name = "Java_dev_verbatim_demo_RustWebViewClient_shouldOverrideUrlLoading")]
extern "system" fn override_url(_: JNIEnv, _: JObject, _: JObject, _: JObject) -> jboolean {
    1
}

/// 화면이 보낸 요청. 답할 때까지 화면이 멈추므로 다른 스레드에 넘기고 바로 돌아간다.
#[unsafe(export_name = "Java_dev_verbatim_demo_Ipc_postMessage")]
extern "system" fn post_message(mut env: JNIEnv, _: JObject, message: JObject) {
    static REQUESTS: OnceLock<mpsc::Sender<GlobalRef>> = OnceLock::new();
    let requests = REQUESTS.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        let spawned = thread::Builder::new().name("ipc".to_owned()).spawn(move || answer(&receiver));
        spawned.expect("a thread can be started");
        sender
    });
    match env.new_global_ref(message) {
        Ok(message) => requests.send(message).expect("the thread runs until the process ends"),
        Err(e) => check(&mut env, "postMessage", Err(e)),
    }
}

fn answer(requests: &mpsc::Receiver<GlobalRef>) {
    let mut env = app().vm.attach_current_thread_permanently().expect("the VM is running");
    for message in requests {
        let answered = env.with_local_frame(8, |env| {
            let (window, page) = (env.new_string(WINDOW)?, env.new_string(PAGE)?);
            let body = JString::from(env.new_local_ref(message.as_obj())?);
            tell!(Java_dev_verbatim_demo_Rust_ipc, env, window, page, body);
            Ok(())
        });
        check(&mut env, "ipc", answered);
    }
}
