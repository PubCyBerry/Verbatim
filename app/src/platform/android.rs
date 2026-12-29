//! JNI로 부르는 Android API.

mod activity;
mod export;
mod http;
mod insets;
mod keyboard;
mod media;
mod motion;
mod picking;
mod player;
mod reader;
mod screen;
mod screenshots;
mod sending;
mod service;

use std::{
    ffi::CString,
    fs::File,
    io,
    mem::MaybeUninit,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use jni::{
    JNIEnv, JavaVM,
    errors::{Error, Result as JniResult},
    objects::{GlobalRef, JClass, JFloatArray, JObject, JObjectArray, JString, JValue, JValueOwned},
};
use tauri::WebviewWindow;
use verbatim_core::{
    audio::{CHUNK_SAMPLES, SAMPLE_RATE},
    autotest::{Extra, Extras},
    haptic::Haptic,
    language,
    state::Unheard,
};
use verbatim_engine::{error, info};

pub use self::{
    http::{get, is_metered},
    keyboard::{
        after_main, fix as fix_on_keyboard, play as play_on_keyboard, set_up as set_up_keyboard,
        setup as keyboard_setup, try_buzz,
    },
    media::open_sound,
    motion::{Motion, watch_motion},
    picking::{Picked, pick_file},
    player::Player,
    sending::send,
    service::{nudge, pause_work, set_work},
};
use super::{Battery, BatteryStatus, Dirs, Permission};
use crate::{
    audio::{AudioSource, HIDDEN_CHUNKS},
    controller,
    driver::Exit,
    panics, screens,
};

/// 열려 있는 activity의 창. 하던 일이 남아 있으면 activity가 없어져도 앱은 계속 실행된다.
static WINDOW: Mutex<Option<WebviewWindow>> = Mutex::new(None);

/// 자동 시험을 실행할 때 쓰는 activity의 이름. adb와 시스템만 열 수 있다(app/android/AndroidManifest.xml).
const AUTOTEST: &str = "dev.verbatim.demo.Autotest";

/// 다른 앱의 "공유"로 여는 이름. `app/android/AndroidManifest.xml`에 있다.
const SHARE: &str = "dev.verbatim.demo.Share";
/// 시스템의 키보드 설정에서 앱의 설정을 여는 이름.
const SETTINGS: &str = "dev.verbatim.demo.Settings";

/// 시스템이 이 라이브러리를 읽었다. 다른 함수보다 먼저 불리므로, 제어부를 만들기 전에 난 panic도 앱을 끝낸다.
#[unsafe(export_name = "JNI_OnLoad")]
extern "system" fn on_load(_: *mut jni::sys::JavaVM, _: *mut std::ffi::c_void) -> jni::sys::jint {
    panics::end_the_app();
    jni::sys::JNI_VERSION_1_6
}

/// 프로세스가 끝날 때까지 바뀌지 않는 JavaVM과 application context.
struct App {
    vm: JavaVM,
    context: GlobalRef,
}

static APP: OnceLock<App> = OnceLock::new();

/// 음성 키보드가 화면보다 먼저 시작했으면 그때 넣어 둔 것이 있고, 아니면 Tauri가 아는 것을 쓴다.
fn app() -> &'static App {
    APP.get_or_init(|| {
        let android = ndk_context::android_context();
        // SAFETY: Tauri가 프로세스가 끝날 때까지 유지하는 JavaVM과 application context다.
        let (vm, context) =
            unsafe { (JavaVM::from_raw(android.vm().cast()), JObject::from_raw(android.context().cast())) };
        let vm = vm.expect("Tauri has the running VM");
        let context = vm.attach_current_thread_permanently().and_then(|env| env.new_global_ref(&context));
        App { vm, context: context.expect("the application context is alive") }
    })
}

/// UI 스레드에서 실행한다. `run`이 받는 객체는 activity다. activity가 없으면 실행하지 않는다.
fn on_ui_thread(run: impl FnOnce(&mut JNIEnv, &JObject) -> JniResult<()> + Send + 'static) {
    if screen::active() {
        screen::on_ui_thread(run);
    } else {
        on_webview(|env, activity, _| run(env, activity));
    }
}

/// [`on_ui_thread`]와 같고, `run`은 WebView도 받는다.
fn on_webview(run: impl FnOnce(&mut JNIEnv, &JObject, &JObject) -> JniResult<()> + Send + 'static) {
    let Some(window) = WINDOW.lock().unwrap().clone() else { return };
    let posted = window.with_webview(move |webview| {
        webview.jni_handle().exec(move |env, activity, webview| {
            if let Err(e) = run(env, activity, webview) {
                error!("Verbatim", "{}", describe(env, e));
            }
        });
    });
    if let Err(e) = posted {
        error!("Verbatim", "{e}");
    }
}

/// 지금 스레드에서 실행한다. `run`이 받는 객체는 application context다.
fn with_env<T>(run: impl FnOnce(&mut JNIEnv, &JObject) -> JniResult<T>) -> Result<T, String> {
    let App { vm, context } = app();
    let mut env = vm.attach_current_thread_permanently().map_err(|e| e.to_string())?;
    let result = env.with_local_frame(16, |env| run(env, context));
    result.map_err(|e| describe(&mut env, e))
}

/// 오류의 내용. Java 예외가 났으면 그 내용을 읽고 지운다. 지우지 않으면 다음 JNI 호출이 앱을 종료시킨다.
fn describe(env: &mut JNIEnv, error: Error) -> String {
    let exception = env.exception_occurred();
    let _ = env.exception_clear();
    match exception {
        Ok(exception) if !exception.is_null() => to_text(env, &exception).unwrap_or_else(|_| error.to_string()),
        _ => error.to_string(),
    }
}

/// `toString()`의 결과.
fn to_text(env: &mut JNIEnv, object: &JObject) -> JniResult<String> {
    let text = env.call_method(object, "toString", "()Ljava/lang/String;", &[])?.l()?;
    Ok(env.get_string(&JString::from(text))?.into())
}

fn system_service<'a>(env: &mut JNIEnv<'a>, context: &JObject, name: &str) -> JniResult<JObject<'a>> {
    let name = env.new_string(name)?;
    env.call_method(context, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&name).into()])?.l()
}

const FILES_DIR: &str = "(Ljava/lang/String;)Ljava/io/File;";

/// 모델을 둔 공유 저장소가 연결돼 있는지 여부. 연결돼 있으면 앱의 폴더도 만든다.
pub fn storage_ready() -> bool {
    let folder = with_env(|env, context| {
        let none = JObject::null();
        let folder = env.call_method(context, "getExternalFilesDir", FILES_DIR, &[(&none).into()])?.l()?;
        Ok(!folder.is_null())
    });
    folder.unwrap_or_else(|e| {
        error!("Verbatim", "getExternalFilesDir: {e}");
        false
    })
}

pub fn dirs() -> Dirs {
    with_env(|env, context| {
        let mut folder = |method: &str, signature: &str, arguments: &[JValue]| -> JniResult<Option<PathBuf>> {
            let file = env.call_method(context, method, signature, arguments)?.l()?;
            if file.is_null() { Ok(None) } else { to_text(env, &file).map(|text| Some(text.into())) }
        };
        let files = folder("getFilesDir", "()Ljava/io/File;", &[])?.unwrap_or_default();
        let none = JObject::null();
        let external = folder("getExternalFilesDir", FILES_DIR, &[(&none).into()])?;
        let app = env.call_method(context, "getApplicationInfo", "()Landroid/content/pm/ApplicationInfo;", &[])?.l()?;
        let native_libs = env.get_field(&app, "nativeLibraryDir", "Ljava/lang/String;")?.l()?;
        let native_libs = to_text(env, &native_libs)?.into();
        let external = match external {
            Some(external) => external,
            // 휴대폰을 켠 직후처럼 공유 저장소가 아직 연결되지 않았다. 연결되면 생길 폴더는 정해져 있다.
            None => {
                let environment = "android/os/Environment";
                let root =
                    env.call_static_method(environment, "getExternalStorageDirectory", "()Ljava/io/File;", &[])?;
                let name = env.call_method(context, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
                let root = PathBuf::from(to_text(env, &root.l()?)?);
                root.join("Android/data").join(to_text(env, &name)?).join("files")
            }
        };
        Ok(Dirs { files, models: external.join("models"), external, native_libs })
    })
    .expect("the application context has its folders")
}

/// 언어를 자동으로 정할 때의 후보.
///
/// 앱의 `Configuration`에 있는 목록은 시스템이 앱의 자원에 맞춰 차례를 바꿀 수 있어 쓰지 않는다.
pub fn languages() -> Vec<String> {
    let tags = with_env(|env, context| {
        let manager = system_service(env, context, "locale")?;
        let list = env.call_method(&manager, "getSystemLocales", "()Landroid/os/LocaleList;", &[])?.l()?;
        let tags = env.call_method(&list, "toLanguageTags", "()Ljava/lang/String;", &[])?.l()?;
        to_text(env, &tags)
    });
    match tags {
        Ok(tags) => language::candidates(tags.split(',').filter(|tag| !tag.is_empty())),
        Err(e) => {
            error!("Verbatim", "getSystemLocales: {e}");
            Vec::new()
        }
    }
}

/// 기기의 CPU 코어 수. 앱에 지금 허용된 코어의 수는 앱이 가려져 있는 동안 줄어들 수 있어 쓰지 않는다.
pub fn cores() -> usize {
    // SAFETY: 포인터를 받지 않는다.
    let count = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) };
    usize::try_from(count).unwrap_or(1).max(1)
}

/// activity의 창을 쓰기 시작한다. 앱을 자동 시험으로 실행했으면 그 시험을 시작한다.
pub fn attach(window: WebviewWindow) {
    *WINDOW.lock().unwrap() = Some(window);
    activity::share_visible();
    on_ui_thread(|env, activity| {
        let intent = env.call_method(activity, "getIntent", "()Landroid/content/Intent;", &[])?.l()?;
        let extras = read_extras(env, &intent)?;
        controller().run_autotest(&extras);
        Ok(())
    });
    match_theme();
}

/// 앱의 클래스. 네이티브 코드에서 시작한 호출은 시스템의 클래스만 찾으므로 앱의 class loader로 찾는다.
fn load_class<'a>(env: &mut JNIEnv<'a>, context: &JObject, name: &str) -> JniResult<JClass<'a>> {
    let name = env.new_string(name)?;
    let loader = env.call_method(context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
    let signature = "(Ljava/lang/String;)Ljava/lang/Class;";
    Ok(env.call_method(&loader, "loadClass", signature, &[(&name).into()])?.l()?.into())
}

/// `native` 메서드로 바꾼 메서드의 원래 동작. `class`는 부모 클래스의 이름(`android/view/View`)이고, 반환값은
/// 없거나 `boolean`이어야 한다.
fn call_parent<'a>(
    env: &mut JNIEnv<'a>,
    object: &JObject,
    class: &str,
    name: &str,
    form: &str,
    arguments: &[JValue],
) -> JniResult<JValueOwned<'a>> {
    let class = env.find_class(class)?;
    let method = env.get_method_id(&class, name, form)?.into_raw();
    let arguments: Vec<_> = arguments.iter().map(JValue::as_jni).collect();
    let (raw, object, class) = (env.get_raw(), object.as_raw(), class.as_raw());
    // SAFETY: method는 object가 상속한 class의 메서드이고, form에 적은 형식대로 인자를 넘기고 반환값을 받는다.
    let result = unsafe {
        if form.ends_with('Z') {
            let call = (**raw).CallNonvirtualBooleanMethodA.expect("every JVM has this function");
            JValueOwned::Bool(call(raw, object, class, method, arguments.as_ptr()))
        } else {
            assert!(form.ends_with('V'), "unsupported return type: {form}");
            let call = (**raw).CallNonvirtualVoidMethodA.expect("every JVM has this function");
            call(raw, object, class, method, arguments.as_ptr());
            JValueOwned::Void
        }
    };
    if env.exception_check()? { Err(Error::JavaException) } else { Ok(result) }
}

/// `res`에 있는 것의 번호. `kind`는 `layout`이나 `id` 같은 종류.
fn resource(env: &mut JNIEnv, context: &JObject, kind: &str, name: &str) -> JniResult<i32> {
    let resources = env.call_method(context, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let package = env.call_method(context, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
    let (name, kind) = (env.new_string(name)?, env.new_string(kind)?);
    let signature = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I";
    let arguments = [(&name).into(), (&kind).into(), (&package).into()];
    env.call_method(&resources, "getIdentifier", signature, &arguments)?.i()
}

/// 화면의 내용이 처음 그려졌음을 시스템에 알린다. 시스템은 앱을 연 때부터 걸린 시간을 logcat에 남긴다.
///
/// 알리지 않으면 시스템은 WebView가 빈 화면을 그린 때를 앱이 표시된 때로 본다.
pub fn report_drawn() {
    on_ui_thread(|env, activity| env.call_method(activity, "reportFullyDrawn", "()V", &[]).map(drop));
}

/// activity가 없어졌다.
pub fn detach() {
    *WINDOW.lock().unwrap() = None;
}

/// 화면이 있는 activity를 끝낸다. 이미 끝나는 중이면 아무 일도 하지 않는다.
pub fn close_screen() {
    on_ui_thread(|env, activity| env.call_method(activity, "finish", "()V", &[])?.v());
}

/// activity를 이 이름으로 새로 열었는지 여부.
fn opened_as(env: &mut JNIEnv, intent: &JObject, name: &str) -> JniResult<bool> {
    // Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY. 최근 앱 목록에서 열면 지난 실행의 intent가 다시 온다.
    const FROM_HISTORY: i32 = 0x0010_0000;
    let component = env.call_method(intent, "getComponent", "()Landroid/content/ComponentName;", &[])?.l()?;
    if component.is_null() {
        return Ok(false);
    }
    let class = env.call_method(&component, "getClassName", "()Ljava/lang/String;", &[])?.l()?;
    let flags = env.call_method(intent, "getFlags", "()I", &[])?.i()?;
    Ok(to_text(env, &class)? == name && flags & FROM_HISTORY == 0)
}

/// 자동 시험의 값. 다른 앱도 [`MainActivity`](service::ACTIVITY)는 열 수 있으므로 [`AUTOTEST`]로 연 것만 읽는다.
fn read_extras(env: &mut JNIEnv, intent: &JObject) -> JniResult<Extras> {
    let mut extras = Extras::new();
    if !opened_as(env, intent, AUTOTEST)? {
        return Ok(extras);
    }
    let bundle = env.call_method(intent, "getExtras", "()Landroid/os/Bundle;", &[])?.l()?;
    if bundle.is_null() {
        return Ok(extras);
    }
    let keys = env.call_method(&bundle, "keySet", "()Ljava/util/Set;", &[])?.l()?;
    let keys: JObjectArray = env.call_method(&keys, "toArray", "()[Ljava/lang/Object;", &[])?.l()?.into();
    for i in 0..env.get_array_length(&keys)? {
        let key = env.get_object_array_element(&keys, i)?;
        let value = env.call_method(&bundle, "get", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&key).into()])?.l()?;
        let value = if value.is_null() {
            continue;
        } else if env.is_instance_of(&value, "java/lang/String")? {
            Extra::Text(to_text(env, &value)?)
        } else if env.is_instance_of(&value, "java/lang/Integer")? {
            Extra::Int(env.call_method(&value, "intValue", "()I", &[])?.i()?)
        } else if env.is_instance_of(&value, "java/lang/Boolean")? {
            Extra::Bool(env.call_method(&value, "booleanValue", "()Z", &[])?.z()?)
        } else if env.is_instance_of(&value, "java/lang/Float")? {
            Extra::Float(env.call_method(&value, "floatValue", "()F", &[])?.f()?)
        } else {
            continue;
        };
        extras.insert(to_text(env, &key)?, value);
    }
    Ok(extras)
}

/// 상태 표시줄과 내비게이션 막대의 글자를 밝은 화면에서는 어둡게, 어두운 화면에서는 밝게 한다.
///
/// 시스템의 화면 모드가 바뀌어도 activity를 다시 만들지 않으므로 처음 정해진 색이 남는다.
pub fn match_theme() {
    on_ui_thread(match_system_bars);
}

/// 글자의 크기를 시스템 설정에 맞춘다.
///
/// WebView는 만들 때의 크기만 읽는다. 설정이 바뀌어도 activity를 다시 만들지 않으므로 직접 고친다.
pub fn match_text_size() {
    on_webview(|env, activity, webview| {
        let resources = env.call_method(activity, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
        let signature = "()Landroid/content/res/Configuration;";
        let configuration = env.call_method(&resources, "getConfiguration", signature, &[])?.l()?;
        let scale = env.get_field(&configuration, "fontScale", "F")?.f()?;
        let settings = env.call_method(webview, "getSettings", "()Landroid/webkit/WebSettings;", &[])?.l()?;
        let percent = JValue::Int((scale * 100.0).round() as i32);
        env.call_method(&settings, "setTextZoom", "(I)V", &[percent])?.v()?;
        controller().view.change_look(|look| look.text = scale);
        Ok(())
    });
}

fn match_system_bars(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    // Configuration.UI_MODE_NIGHT_MASK, UI_MODE_NIGHT_YES
    const NIGHT_MASK: i32 = 0x30;
    const NIGHT: i32 = 0x20;
    let resources = env.call_method(activity, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let signature = "()Landroid/content/res/Configuration;";
    let configuration = env.call_method(&resources, "getConfiguration", signature, &[])?.l()?;
    let light = env.get_field(&configuration, "uiMode", "I")?.i()? & NIGHT_MASK != NIGHT;

    let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    // WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS, APPEARANCE_LIGHT_NAVIGATION_BARS
    const LIGHT_BARS: i32 = 8 | 16;
    let bars = env.call_method(&window, "getInsetsController", "()Landroid/view/WindowInsetsController;", &[])?.l()?;
    if !bars.is_null() {
        let arguments = [JValue::Int(if light { LIGHT_BARS } else { 0 }), JValue::Int(LIGHT_BARS)];
        env.call_method(&bars, "setSystemBarsAppearance", "(II)V", &arguments)?;
    }
    Ok(())
}

pub fn keep_screen_on(on: bool) {
    // WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
    const KEEP_SCREEN_ON: i32 = 128;
    on_ui_thread(move |env, activity| {
        let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
        let method = if on { "addFlags" } else { "clearFlags" };
        env.call_method(&window, method, "(I)V", &[JValue::Int(KEEP_SCREEN_ON)])?;
        Ok(())
    });
}

/// 웹 브라우저로 연다.
pub fn open_url(url: String) {
    on_ui_thread(move |env, activity| {
        let url = env.new_string(url)?;
        let uri = env
            .call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[(&url).into()])?
            .l()?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let signature = "(Ljava/lang/String;Landroid/net/Uri;)V";
        let intent = env.new_object("android/content/Intent", signature, &[(&action).into(), (&uri).into()])?;
        env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])?;
        Ok(())
    });
}

/// 기기의 API level.
fn api_level() -> i32 {
    unsafe extern "C" {
        safe fn android_get_device_api_level() -> i32;
    }
    android_get_device_api_level()
}

/// 진동을 낸다. 시스템에서 터치 진동을 껐으면 시스템이 울리지 않는다.
pub fn feel(haptic: Haptic) {
    on_ui_thread(move |env, activity| {
        let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
        let decor = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
        let code = JValue::Int(haptic.code(api_level()));
        env.call_method(&decor, "performHapticFeedback", "(I)Z", &[code])?;
        Ok(())
    });
}

/// 앱을 끝내지 않고 홈 화면으로 나간다.
pub fn leave() {
    on_ui_thread(|env, activity| {
        env.call_method(activity, "moveTaskToBack", "(Z)Z", &[JValue::Bool(1)])?;
        Ok(())
    });
}

/// 프로세스를 바로 끝낸다. 끝낼 때 실행하는 정리 코드를 부르면, 아직 돌고 있는 시스템의 그리기 스레드가 이미 없어진 것을 써서
/// 비정상 종료로 남는다.
fn exit() -> ! {
    // SAFETY: 돌아오지 않고, 프로세스의 메모리를 더 쓰지 않는다.
    unsafe { libc::_exit(0) }
}

/// WebView 없이 그리는 화면을 쓰기로 했는지 여부. 음성 키보드가 프로세스를 시작했으면 어느 화면도 열려 있지 않으므로, 열린 화면이
/// 아니라 정해 둔 값을 본다.
pub fn new_screen() -> bool {
    screens::wanted(&dirs().files)
}

/// 이번에 앱을 열면서 새 화면을 열지 못해 WebView의 화면으로 바꿨는지 여부. 한 번만 `true`다.
pub fn gave_up_new_screen() -> bool {
    screen::take_gave_up()
}

/// 다음에 열 때 쓸 화면을 정하고 앱을 끝낸다. 음성 키보드를 골라 두면 앱을 닫아도 프로세스가 남아 화면이 바뀌지 않으므로 직접
/// 끝낸다.
pub fn use_new_screen(on: bool) -> io::Result<()> {
    /// 스위치가 바뀐 것이 보일 시간.
    const SWITCHING: Duration = Duration::from_millis(200);
    /// 앱이 닫히는 것이 보일 시간.
    const CLOSING: Duration = Duration::from_millis(300);
    screens::choose(&dirs().files, on)?;
    thread::spawn(|| {
        thread::sleep(SWITCHING);
        on_ui_thread(|env, activity| env.call_method(activity, "finish", "()V", &[]).map(drop));
        thread::sleep(CLOSING);
        exit();
    });
    Ok(())
}

fn permission_name(permission: Permission) -> &'static str {
    match permission {
        Permission::Microphone => "android.permission.RECORD_AUDIO",
        Permission::Notifications => "android.permission.POST_NOTIFICATIONS",
        Permission::Images => "android.permission.READ_MEDIA_IMAGES",
    }
}

pub fn allowed(permission: Permission) -> bool {
    let granted = with_env(|env, context| {
        let name = env.new_string(permission_name(permission))?;
        // PackageManager.PERMISSION_GRANTED는 0이다.
        Ok(env.call_method(context, "checkSelfPermission", "(Ljava/lang/String;)I", &[(&name).into()])?.i()? == 0)
    });
    granted.unwrap_or(false)
}

/// 권한을 요청하는 시스템 대화 상자를 띄운다. 사용자가 모두 답하면 activity가 다시 앞으로 나온다.
pub fn ask_for(permissions: Vec<Permission>) {
    on_ui_thread(move |env, activity| {
        let list = env.new_object_array(permissions.len() as i32, "java/lang/String", JObject::null())?;
        for (i, &permission) in permissions.iter().enumerate() {
            let name = env.new_string(permission_name(permission))?;
            env.set_object_array_element(&list, i as i32, name)?;
        }
        let arguments = [(&list).into(), JValue::Int(0)];
        env.call_method(activity, "requestPermissions", "([Ljava/lang/String;I)V", &arguments)?;
        Ok(())
    });
}

/// 지금까지 찍은 화면은 클립보드에 넣지 않는다.
pub fn skip_screenshots() {
    screenshots::skip();
}

/// 요청한 권한을 사용자가 허용하지 않았다. 시스템이 더는 묻지 않으면 앱의 시스템 설정을 연다.
///
/// 시스템은 묻지 않고 거부했는지 알려 주지 않는다. 방금 마지막으로 거부한 사용자에게 바로 설정을 열지 않도록, 이유를
/// 설명하라고 하지 않는 거부가 두 번 이어졌을 때 연다.
pub fn on_denied(permission: Permission) {
    static SILENT: [AtomicBool; 3] = [const { AtomicBool::new(false) }; 3];
    on_ui_thread(move |env, activity| {
        let name = env.new_string(permission_name(permission))?;
        let signature = "(Ljava/lang/String;)Z";
        let method = "shouldShowRequestPermissionRationale";
        let silent = !env.call_method(activity, method, signature, &[(&name).into()])?.z()?;
        if !SILENT[permission as usize].swap(silent, Ordering::Relaxed) || !silent {
            return Ok(());
        }
        let package = env.call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
        let scheme = env.new_string("package")?;
        let none = JObject::null();
        let signature = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;";
        let arguments = [(&scheme).into(), (&package).into(), (&none).into()];
        let uri = env.call_static_method("android/net/Uri", "fromParts", signature, &arguments)?.l()?;
        let action = env.new_string("android.settings.APPLICATION_DETAILS_SETTINGS")?;
        let signature = "(Ljava/lang/String;Landroid/net/Uri;)V";
        let intent = env.new_object("android/content/Intent", signature, &[(&action).into(), (&uri).into()])?;
        env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])?.v()
    });
}

/// 읽을 것이 오거나 보내던 쪽이 닫을 때까지 `most`까지 기다린다. 그동안 아무것도 오지 않았으면 false.
pub fn wait_readable(file: &File, most: Duration) -> bool {
    let mut waited = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: 부르는 동안 살아 있는 pollfd 하나를 넘긴다. 실패하면 이어서 읽을 때 까닭을 안다.
    unsafe { libc::poll(&mut waited, 1, most.as_millis() as libc::c_int) != 0 }
}

/// `path`가 있는 저장소에서 앱이 쓸 수 있는 크기.
pub fn free_bytes(path: &Path) -> u64 {
    let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else { return 0 };
    let mut stat = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path는 0으로 끝나는 문자열이고, 0을 돌려주면 stat이 채워져 있다.
    unsafe {
        if libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return 0;
        }
        let stat = stat.assume_init();
        stat.f_bavail * stat.f_frsize
    }
}

/// 파일을 `part`바이트씩 나눈 부분마다 page cache에 모두 올라와 있는지 여부. 알 수 없으면 올라와 있지 않은 것으로 본다.
pub fn cached_parts(file: &File, len: usize, part: usize) -> Vec<bool> {
    let missing = vec![false; len.div_ceil(part)];
    // 쓸 수 없는 파일은 kernel이 모두 올라와 있다고 답한다.
    // SAFETY: 경로는 0으로 끝나는 문자열이다.
    let writable = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0);
    if !writable {
        return missing;
    }
    // SAFETY: 포인터를 받지 않는다.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
    let mut pages = vec![0u8; len.div_ceil(page)];
    // SAFETY: 읽기 전용으로 새로 mmap한 범위를 이 안에서만 쓰고 푼다. pages에는 그 범위의 page마다 한 자리가 있다.
    let known = unsafe {
        let map = libc::mmap(ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, file.as_raw_fd(), 0);
        if map == libc::MAP_FAILED {
            return missing;
        }
        let known = libc::mincore(map, len, pages.as_mut_ptr().cast()) == 0;
        libc::munmap(map, len);
        known
    };
    if !known {
        return missing;
    }
    // 값의 마지막 bit만 정해져 있다.
    pages.chunks(part / page).map(|pages| pages.iter().all(|page| page & 1 == 1)).collect()
}

/// 기기를 켠 뒤 흐른 시간(ms). 절전 상태에서 보낸 시간도 포함한다.
pub fn uptime_ms() -> i64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: now는 쓸 수 있는 변수다.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
    now.tv_sec * 1000 + now.tv_nsec / 1_000_000
}

/// 앞서 실행된 프로세스가 끝난 까닭. 시스템이 아직 적지 않았거나 오래되어 지웠으면 `None`.
pub fn last_exit(pid: u32) -> Option<Exit> {
    let read = with_env(|env, context| {
        let manager = system_service(env, context, "activity")?;
        // 패키지의 이름이 null이면 이 앱의 것을 찾는다. 새것부터 하나만 받는다.
        let none = JObject::null();
        let arguments = [(&none).into(), JValue::Int(pid as i32), JValue::Int(1)];
        let signature = "(Ljava/lang/String;II)Ljava/util/List;";
        let found = env.call_method(&manager, "getHistoricalProcessExitReasons", signature, &arguments)?.l()?;
        if env.call_method(&found, "isEmpty", "()Z", &[])?.z()? {
            return Ok(None);
        }
        let exit = env.call_method(&found, "get", "(I)Ljava/lang/Object;", &[JValue::Int(0)])?.l()?;
        let mut value = |name| env.call_method(&exit, name, "()I", &[])?.i();
        let (reason, status) = (value("getReason")?, value("getStatus")?);
        info!("Verbatim", "process {pid} ended: reason={reason} status={status}");
        Ok(Some(Exit::from_android(reason, status)))
    });
    read.inspect_err(|e| error!("Verbatim", "exit reasons: {e}")).ok().flatten()
}

pub fn battery() -> Battery {
    // BatteryManager.BATTERY_PROPERTY_CHARGE_COUNTER, BATTERY_PROPERTY_CURRENT_NOW
    const CHARGE_COUNTER: i32 = 1;
    const CURRENT_NOW: i32 = 2;
    let read = with_env(|env, context| {
        let manager = system_service(env, context, "batterymanager")?;
        let mut property = |id| env.call_method(&manager, "getIntProperty", "(I)I", &[JValue::Int(id)])?.i();
        Ok(Battery { micro_amps: property(CURRENT_NOW)?, micro_amp_hours: property(CHARGE_COUNTER)? })
    });
    read.unwrap_or_default()
}

pub fn battery_status() -> BatteryStatus {
    let read = with_env(|env, context| {
        let action = env.new_string("android.intent.action.BATTERY_CHANGED")?;
        let filter = env.new_object("android/content/IntentFilter", "(Ljava/lang/String;)V", &[(&action).into()])?;
        let signature = "(Landroid/content/BroadcastReceiver;Landroid/content/IntentFilter;)Landroid/content/Intent;";
        let receiver = JObject::null();
        let arguments = [(&receiver).into(), (&filter).into()];
        let status = env.call_method(context, "registerReceiver", signature, &arguments)?.l()?;
        if status.is_null() {
            return Ok(BatteryStatus::default());
        }
        let mut extra = |name: &str| {
            let name = env.new_string(name)?;
            let arguments = [(&name).into(), JValue::Int(0)];
            env.call_method(&status, "getIntExtra", "(Ljava/lang/String;I)I", &arguments)?.i()
        };
        Ok(BatteryStatus { plugged: extra("plugged")? != 0, milli_volts: extra("voltage")? })
    });
    read.unwrap_or_default()
}

/// 기기가 발열 때문에 성능을 낮춘 정도. 0이면 낮추지 않은 상태이고, 알 수 없으면 -1.
pub fn thermal_status() -> i32 {
    let read = with_env(|env, context| {
        let manager = system_service(env, context, "power")?;
        env.call_method(&manager, "getCurrentThermalStatus", "()I", &[])?.i()
    });
    read.unwrap_or(-1)
}

/// 마이크 입력. 열기 전에 녹음 권한이 있어야 한다.
pub struct Microphone {
    record: GlobalRef,
    /// 조각을 받는 Java 배열. 조각마다 만들면 garbage collection이 자주 일어난다.
    buffer: GlobalRef,
}

impl Microphone {
    pub fn open() -> Result<Self, String> {
        // MediaRecorder.AudioSource.VOICE_RECOGNITION, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT
        const VOICE_RECOGNITION: i32 = 6;
        const MONO: i32 = 16;
        const PCM_FLOAT: i32 = 4;
        // AudioRecord.STATE_INITIALIZED, RECORDSTATE_RECORDING
        const INITIALIZED: i32 = 1;
        const RECORDING: i32 = 3;

        let rate = SAMPLE_RATE as i32;
        let format = [JValue::Int(rate), JValue::Int(MONO), JValue::Int(PCM_FLOAT)];
        let smallest = with_env(|env, _| {
            env.call_static_method("android/media/AudioRecord", "getMinBufferSize", "(III)I", &format)?.i()
        })?;
        if smallest <= 0 {
            return Err("이 기기는 16 kHz float 녹음을 지원하지 않습니다".to_owned());
        }
        // 추론이 CPU를 점유해 읽기가 밀려도 샘플이 유실되지 않도록 4초 분량을 잡는다.
        let bytes = smallest.max(4 * rate * size_of::<f32>() as i32);
        let (record, buffer) = with_env(|env, _| {
            let arguments = [JValue::Int(VOICE_RECOGNITION), format[0], format[1], format[2], JValue::Int(bytes)];
            let record = env.new_object("android/media/AudioRecord", "(IIIII)V", &arguments)?;
            let buffer = env.new_float_array((HIDDEN_CHUNKS * CHUNK_SAMPLES) as i32)?;
            Ok((env.new_global_ref(record)?, env.new_global_ref(buffer)?))
        })?;
        let microphone = Self { record, buffer };
        if microphone.state("getState")? != INITIALIZED {
            return Err("마이크를 열 수 없습니다".to_owned());
        }
        microphone.call("startRecording")?;
        if microphone.state("getRecordingState")? != RECORDING {
            return Err("녹음을 시작할 수 없습니다. 다른 앱이 마이크를 사용 중일 수 있습니다".to_owned());
        }
        Ok(microphone)
    }

    fn state(&self, method: &str) -> Result<i32, String> {
        with_env(|env, _| env.call_method(&self.record, method, "()I", &[])?.i())
    }

    fn call(&self, method: &str) -> Result<(), String> {
        with_env(|env, _| env.call_method(&self.record, method, "()V", &[])?.v())
    }
}

impl AudioSource for Microphone {
    fn next(&mut self, chunks: usize) -> Result<Option<Vec<f32>>, String> {
        // AudioRecord.READ_BLOCKING
        const READ_BLOCKING: i32 = 0;
        let len = (chunks * CHUNK_SAMPLES) as i32;
        let samples = with_env(|env, _| {
            let buffer: &JFloatArray = self.buffer.as_obj().into();
            let arguments = [buffer.into(), JValue::Int(0), JValue::Int(len), JValue::Int(READ_BLOCKING)];
            let read = env.call_method(&self.record, "read", "([FIII)I", &arguments)?.i()?;
            let mut samples = vec![0.0; read.max(0) as usize];
            env.get_float_array_region(buffer, 0, &mut samples)?;
            Ok(if read < 0 { Err(read) } else { Ok(samples) })
        })?;
        samples.map(Some).map_err(|code| format!("마이크 읽기 오류 ({code})"))
    }

    fn unheard(&self) -> Option<Unheard> {
        let asked = with_env(|env, context| {
            let form = "()Landroid/media/AudioRecordingConfiguration;";
            let own = env.call_method(&self.record, "getActiveRecordingConfiguration", form, &[])?.l()?;
            if own.is_null() || !env.call_method(&own, "isClientSilenced", "()Z", &[])?.z()? {
                return Ok(None);
            }
            // AudioManager.MODE_NORMAL. 전화나 인터넷 통화를 하는 동안에는 다른 값이다.
            const NORMAL: i32 = 0;
            let manager = system_service(env, context, "audio")?;
            let calling = env.call_method(&manager, "getMode", "()I", &[])?.i()? != NORMAL;
            // 다른 앱의 녹음도 함께 센다. 누구의 것인지는 알려 주지 않는다.
            let all = env.call_method(&manager, "getActiveRecordingConfigurations", "()Ljava/util/List;", &[])?.l()?;
            let others = env.call_method(&all, "size", "()I", &[])?.i()? > 1;
            Ok(Some(if calling || others { Unheard::Taken } else { Unheard::Blocked }))
        });
        asked.unwrap_or_else(|e| {
            error!("Verbatim", "silenced microphone: {e}");
            None
        })
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // 녹음을 시작하지 못했으면 stop은 예외를 낸다.
        let _ = self.call("stop");
        let _ = self.call("release");
    }
}
