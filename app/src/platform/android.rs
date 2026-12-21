//! JNI로 부르는 Android API.

mod service;

use std::{
    ffi::{CString, c_void},
    mem::MaybeUninit,
    path::{Path, PathBuf},
    sync::Mutex,
};

use jni::{
    JNIEnv, JavaVM, NativeMethod,
    errors::{Error, Result as JniResult},
    objects::{GlobalRef, JClass, JObject, JObjectArray, JString, JValue},
};
use tauri::WebviewWindow;
use verbatim_core::{
    audio::{AudioChunk, CHUNK_SAMPLES, SAMPLE_RATE, StereoDownmix},
    autotest::{Extra, Extras},
    ipc::Look,
};
use verbatim_engine::{error, info};

pub use self::service::set_work;
use super::{Battery, BatteryStatus, Dirs, Permission};
use crate::{audio::AudioSource, controller};

/// 열려 있는 activity의 창. 하던 일이 남아 있으면 activity가 없어져도 앱은 계속 실행된다.
static WINDOW: Mutex<Option<WebviewWindow>> = Mutex::new(None);

/// UI 스레드에서 실행한다. `run`이 받는 객체는 activity다. activity가 없으면 실행하지 않는다.
fn on_ui_thread(run: impl FnOnce(&mut JNIEnv, &JObject) -> JniResult<()> + Send + 'static) {
    let Some(window) = WINDOW.lock().unwrap().clone() else { return };
    let posted = window.with_webview(move |webview| {
        webview.jni_handle().exec(move |env, activity, _| {
            if let Err(e) = run(env, activity) {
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
    let android = ndk_context::android_context();
    // SAFETY: 프로세스가 끝날 때까지 바뀌지 않는 JavaVM이다.
    let vm = unsafe { JavaVM::from_raw(android.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread_permanently().map_err(|e| e.to_string())?;
    // SAFETY: 이 context도 프로세스가 끝날 때까지 유지되는 전역 참조다.
    let context = unsafe { JObject::from_raw(android.context().cast()) };
    let result = env.with_local_frame(16, |env| run(env, &context));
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

fn sdk(env: &mut JNIEnv) -> JniResult<i32> {
    env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()
}

fn system_service<'a>(env: &mut JNIEnv<'a>, context: &JObject, name: &str) -> JniResult<JObject<'a>> {
    let name = env.new_string(name)?;
    env.call_method(context, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&name).into()])?.l()
}

pub fn dirs() -> Dirs {
    with_env(|env, context| {
        let mut folder = |method: &str, signature: &str, arguments: &[JValue]| -> JniResult<Option<PathBuf>> {
            let file = env.call_method(context, method, signature, arguments)?.l()?;
            if file.is_null() { Ok(None) } else { to_text(env, &file).map(|text| Some(text.into())) }
        };
        let files = folder("getFilesDir", "()Ljava/io/File;", &[])?.unwrap_or_default();
        let cache = folder("getCacheDir", "()Ljava/io/File;", &[])?.unwrap_or_default();
        let none = JObject::null();
        let external = folder("getExternalFilesDir", "(Ljava/lang/String;)Ljava/io/File;", &[(&none).into()])?;
        let app = env.call_method(context, "getApplicationInfo", "()Landroid/content/pm/ApplicationInfo;", &[])?.l()?;
        let native_libs = env.get_field(&app, "nativeLibraryDir", "Ljava/lang/String;")?.l()?;
        let native_libs = to_text(env, &native_libs)?.into();
        // 외부 저장소를 쓸 수 없는 기기에서는 내부 저장소에 둔다.
        let external = external.unwrap_or_else(|| files.clone());
        Ok(Dirs { files, cache, models: external.join("models"), external, native_libs })
    })
    .expect("the application context has its folders")
}

/// 기기의 CPU 코어 수. 앱에 지금 허용된 코어의 수는 앱이 가려져 있는 동안 줄어들 수 있어 쓰지 않는다.
pub fn cores() -> usize {
    // SAFETY: 포인터를 받지 않는다.
    let count = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) };
    usize::try_from(count).unwrap_or(1).max(1)
}

unsafe extern "C" {
    fn Java_dev_verbatim_demo_Rust_onNewIntent(env: JNIEnv, class: JClass, intent: JObject);
    fn Java_dev_verbatim_demo_Rust_onStart(env: JNIEnv, class: JClass, activity: JObject);
    fn Java_dev_verbatim_demo_Rust_onStop(env: JNIEnv, class: JClass, activity: JObject);
}

extern "system" fn on_new_intent<'a>(mut env: JNIEnv<'a>, class: JClass<'a>, intent: JObject<'a>) {
    match read_extras(&mut env, &intent) {
        Ok(extras) => controller().run_autotest(&extras),
        Err(e) => error!("Verbatim", "{}", describe(&mut env, e)),
    }
    // SAFETY: 이 함수가 대신한 원래 함수에 받은 값을 그대로 넘긴다.
    unsafe { Java_dev_verbatim_demo_Rust_onNewIntent(env, class, intent) }
}

/// 화면이 다시 보인다.
extern "system" fn on_start<'a>(env: JNIEnv<'a>, class: JClass<'a>, activity: JObject<'a>) {
    controller().view.set_visible(true);
    // SAFETY: 위와 같다.
    unsafe { Java_dev_verbatim_demo_Rust_onStart(env, class, activity) }
}

/// 다른 앱으로 넘어갔거나 화면이 꺼졌다.
extern "system" fn on_stop<'a>(env: JNIEnv<'a>, class: JClass<'a>, activity: JObject<'a>) {
    controller().view.set_visible(false);
    // SAFETY: 위와 같다.
    unsafe { Java_dev_verbatim_demo_Rust_onStop(env, class, activity) }
}

/// activity의 이벤트를 받기 시작한다. 앱을 자동 시험으로 실행했으면 그 시험을 시작한다.
///
/// Tauri는 새 intent의 extra와 `onStart`, `onStop`을 앱에 전달하지 않는다. Tauri의 activity가 부르는 네이티브 함수를
/// 이 파일의 함수로 바꾸고, 원래 함수는 그 안에서 이어 부른다.
pub fn attach(window: WebviewWindow) {
    *WINDOW.lock().unwrap() = Some(window);
    on_ui_thread(|env, activity| {
        let name = env.new_string("dev.verbatim.demo.Rust")?;
        let class = env
            .call_method(activity, "getAppClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[(&name).into()])?
            .l()?;
        let method = |name: &str, signature: &str, function: *mut c_void| NativeMethod {
            name: name.into(),
            sig: signature.into(),
            fn_ptr: function,
        };
        env.register_native_methods(
            JClass::from(class),
            &[
                method("onNewIntent", "(Landroid/content/Intent;)V", on_new_intent as *mut c_void),
                method("onStart", "(Ldev/verbatim/demo/WryActivity;)V", on_start as *mut c_void),
                method("onStop", "(Ldev/verbatim/demo/WryActivity;)V", on_stop as *mut c_void),
            ],
        )?;
        let intent = env.call_method(activity, "getIntent", "()Landroid/content/Intent;", &[])?.l()?;
        let extras = read_extras(env, &intent)?;
        controller().run_autotest(&extras);
        Ok(())
    });
    refresh_look();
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

fn read_extras(env: &mut JNIEnv, intent: &JObject) -> JniResult<Extras> {
    // Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY. 최근 앱 목록에서 열면 지난 실행의 extra가 다시 온다.
    const FROM_HISTORY: i32 = 0x0010_0000;
    let mut extras = Extras::new();
    let flags = env.call_method(intent, "getFlags", "()I", &[])?.i()?;
    let bundle = env.call_method(intent, "getExtras", "()Landroid/os/Bundle;", &[])?.l()?;
    if bundle.is_null() || flags & FROM_HISTORY != 0 {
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

/// 화면이 쓰는 색의 이름과 그 색에 해당하는 시스템 색의 이름. 배경화면에서 뽑은 색이고 Android 14부터 있다.
const COLORS: [(&str, &str); 17] = [
    ("primary", "primary"),
    ("on-primary", "on_primary"),
    ("primary-container", "primary_container"),
    ("on-primary-container", "on_primary_container"),
    ("secondary-container", "secondary_container"),
    ("on-secondary-container", "on_secondary_container"),
    ("surface", "surface"),
    ("on-surface", "on_surface"),
    ("surface-variant", "surface_variant"),
    ("on-surface-variant", "on_surface_variant"),
    ("surface-container-low", "surface_container_low"),
    ("surface-container", "surface_container"),
    ("surface-container-high", "surface_container_high"),
    ("surface-container-highest", "surface_container_highest"),
    ("outline", "outline"),
    ("outline-variant", "outline_variant"),
    ("background", "background"),
];

/// 기기의 색과 화면 여백을 다시 읽고 상태 표시줄의 글자색을 맞춘다.
pub fn refresh_look() {
    on_ui_thread(|env, activity| {
        match_system_bars(env, activity)?;
        if let Some(insets) = read_insets(env, activity)? {
            controller().view.set_look(Look { colors: read_colors(env, activity)?, insets });
        }
        Ok(())
    });
}

/// 상태 표시줄과 내비게이션 막대의 글자를 밝은 화면에서는 어둡게, 어두운 화면에서는 밝게 한다.
///
/// 시스템의 화면 모드가 바뀌어도 activity를 다시 만들지 않으므로 처음 정해진 색이 남는다.
fn match_system_bars(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    // Configuration.UI_MODE_NIGHT_MASK, UI_MODE_NIGHT_YES
    const NIGHT_MASK: i32 = 0x30;
    const NIGHT: i32 = 0x20;
    let resources = env.call_method(activity, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let signature = "()Landroid/content/res/Configuration;";
    let configuration = env.call_method(&resources, "getConfiguration", signature, &[])?.l()?;
    let light = env.get_field(&configuration, "uiMode", "I")?.i()? & NIGHT_MASK != NIGHT;

    let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    if sdk(env)? >= 30 {
        // WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS, APPEARANCE_LIGHT_NAVIGATION_BARS
        const LIGHT_BARS: i32 = 8 | 16;
        let signature = "()Landroid/view/WindowInsetsController;";
        let bars = env.call_method(&window, "getInsetsController", signature, &[])?.l()?;
        if !bars.is_null() {
            let arguments = [JValue::Int(if light { LIGHT_BARS } else { 0 }), JValue::Int(LIGHT_BARS)];
            env.call_method(&bars, "setSystemBarsAppearance", "(II)V", &arguments)?;
        }
    } else {
        // View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR, SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        const LIGHT_BARS: i32 = 0x2000 | 0x10;
        let decor = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
        let flags = env.call_method(&decor, "getSystemUiVisibility", "()I", &[])?.i()? & !LIGHT_BARS;
        let flags = if light { flags | LIGHT_BARS } else { flags };
        env.call_method(&decor, "setSystemUiVisibility", "(I)V", &[JValue::Int(flags)])?;
    }
    Ok(())
}

/// 시스템에 없는 색은 뺀다.
fn read_colors(env: &mut JNIEnv, activity: &JObject) -> JniResult<Vec<(String, u32, u32)>> {
    let resources = env.call_method(activity, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let mut color = |role: &str, theme: &str| -> JniResult<Option<u32>> {
        env.with_local_frame(8, |env| {
            let name = env.new_string(format!("system_{role}_{theme}"))?;
            let (kind, package) = (env.new_string("color")?, env.new_string("android")?);
            let signature = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I";
            let arguments = [(&name).into(), (&kind).into(), (&package).into()];
            let id = env.call_method(&resources, "getIdentifier", signature, &arguments)?.i()?;
            if id == 0 {
                return Ok(None);
            }
            let argb = env.call_method(activity, "getColor", "(I)I", &[JValue::Int(id)])?.i()?;
            Ok(Some(argb as u32 & 0x00ff_ffff))
        })
    };
    let mut colors = Vec::new();
    for (name, role) in COLORS {
        if let (Some(light), Some(dark)) = (color(role, "light")?, color(role, "dark")?) {
            colors.push((name.to_owned(), light, dark));
        }
    }
    Ok(colors)
}

/// 화면이 아직 배치되지 않았으면 `None`.
fn read_insets(env: &mut JNIEnv, activity: &JObject) -> JniResult<Option<[f32; 4]>> {
    let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    let decor = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
    let insets = env.call_method(&decor, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?.l()?;
    if insets.is_null() {
        return Ok(None);
    }
    let mut edges = [0; 4];
    if sdk(env)? >= 30 {
        let mut kinds = 0;
        for kind in ["systemBars", "displayCutout"] {
            kinds |= env.call_static_method("android/view/WindowInsets$Type", kind, "()I", &[])?.i()?;
        }
        let covered =
            env.call_method(&insets, "getInsets", "(I)Landroid/graphics/Insets;", &[JValue::Int(kinds)])?.l()?;
        for (edge, name) in edges.iter_mut().zip(["top", "right", "bottom", "left"]) {
            *edge = env.get_field(&covered, name, "I")?.i()?;
        }
    } else {
        for (edge, name) in edges.iter_mut().zip(["Top", "Right", "Bottom", "Left"]) {
            *edge = env.call_method(&insets, format!("getSystemWindowInset{name}"), "()I", &[])?.i()?;
        }
    }
    let resources = env.call_method(activity, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let metrics = env.call_method(&resources, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?.l()?;
    let density = env.get_field(&metrics, "density", "F")?.f()?;
    Ok(Some(edges.map(|px| px as f32 / density)))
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

/// 앱을 끝내지 않고 홈 화면으로 나간다.
pub fn leave() {
    on_ui_thread(|env, activity| {
        env.call_method(activity, "moveTaskToBack", "(Z)Z", &[JValue::Bool(1)])?;
        Ok(())
    });
}

fn permission_name(permission: Permission) -> &'static str {
    match permission {
        Permission::Microphone => "android.permission.RECORD_AUDIO",
        Permission::Notifications => "android.permission.POST_NOTIFICATIONS",
    }
}

pub fn allowed(permission: Permission) -> bool {
    let granted = with_env(|env, context| {
        // Android 13부터 있는 권한이다. 그 전에는 허용을 받지 않아도 알림이 보인다.
        if permission == Permission::Notifications && sdk(env)? < 33 {
            return Ok(true);
        }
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

/// 기기를 켠 뒤 흐른 시간(ms). 절전 상태에서 보낸 시간도 포함한다.
pub fn uptime_ms() -> i64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: now는 쓸 수 있는 변수다.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
    now.tv_sec * 1000 + now.tv_nsec / 1_000_000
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
        if sdk(env)? < 29 {
            return Ok(-1);
        }
        let manager = system_service(env, context, "power")?;
        env.call_method(&manager, "getCurrentThermalStatus", "()I", &[])?.i()
    });
    read.unwrap_or(-1)
}

/// 마이크 입력. 열기 전에 녹음 권한이 있어야 한다.
pub struct Microphone {
    record: GlobalRef,
    channels: usize,
    /// 마이크 두 개로 녹음할 때 두 채널을 합친다.
    downmix: Option<StereoDownmix>,
}

impl Microphone {
    /// `notice`는 녹음은 되지만 사용자에게 알릴 일이 있을 때 부른다.
    pub fn open(stereo: bool, notice: &dyn Fn(String)) -> Result<Self, String> {
        const VOICE_RECOGNITION: i32 = 6;
        const CHANNEL_IN_MONO: i32 = 16;
        const CHANNEL_IN_STEREO: i32 = 12;
        const ENCODING_PCM_FLOAT: i32 = 4;
        const STATE_INITIALIZED: i32 = 1;
        const RECORDSTATE_RECORDING: i32 = 3;

        let rate = SAMPLE_RATE as i32;
        let channels = if stereo { 2 } else { 1 };
        let mask = if stereo { CHANNEL_IN_STEREO } else { CHANNEL_IN_MONO };
        let format = [JValue::Int(rate), JValue::Int(mask), JValue::Int(ENCODING_PCM_FLOAT)];
        let smallest = with_env(|env, _| {
            env.call_static_method("android/media/AudioRecord", "getMinBufferSize", "(III)I", &format)?.i()
        })?;
        if smallest <= 0 {
            let kind = if stereo { "스테레오" } else { "float" };
            return Err(format!("이 기기는 16 kHz {kind} 녹음을 지원하지 않습니다"));
        }
        // 추론이 CPU를 점유해 읽기가 밀려도 샘플이 유실되지 않도록 4초 분량을 잡는다.
        let bytes = smallest.max(4 * rate * channels as i32 * size_of::<f32>() as i32);
        let record = with_env(|env, _| {
            let arguments = [JValue::Int(VOICE_RECOGNITION), format[0], format[1], format[2], JValue::Int(bytes)];
            let record = env.new_object("android/media/AudioRecord", "(IIIII)V", &arguments)?;
            env.new_global_ref(record)
        })?;
        let microphone = Self { record, channels, downmix: stereo.then(StereoDownmix::default) };
        if microphone.state("getState")? != STATE_INITIALIZED {
            return Err("마이크를 열 수 없습니다".to_owned());
        }
        microphone.call("startRecording")?;
        if microphone.state("getRecordingState")? != RECORDSTATE_RECORDING {
            return Err("녹음을 시작할 수 없습니다. 다른 앱이 마이크를 사용 중일 수 있습니다".to_owned());
        }
        // 스테레오를 요청해도 기기가 마이크 하나로 녹음해 두 채널에 복사해 주는 경우가 있다.
        if stereo && let Some(recorded) = microphone.device_channels()? {
            info!("Verbatim", "stereo capture: device records {recorded} channel(s)");
            if recorded < 2 {
                notice("이 기기는 마이크 하나로 녹음해 두 채널에 같은 소리를 넣습니다".to_owned());
            }
        }
        Ok(microphone)
    }

    fn state(&self, method: &str) -> Result<i32, String> {
        with_env(|env, _| env.call_method(&self.record, method, "()I", &[])?.i())
    }

    fn call(&self, method: &str) -> Result<(), String> {
        with_env(|env, _| env.call_method(&self.record, method, "()V", &[])?.v())
    }

    /// 기기가 실제로 녹음하는 채널 수. 알 수 없으면 `None`.
    fn device_channels(&self) -> Result<Option<i32>, String> {
        with_env(|env, _| {
            if sdk(env)? < 29 {
                return Ok(None);
            }
            let signature = "()Landroid/media/AudioRecordingConfiguration;";
            let active = env.call_method(&self.record, "getActiveRecordingConfiguration", signature, &[])?.l()?;
            if active.is_null() {
                return Ok(None);
            }
            let format = env.call_method(&active, "getFormat", "()Landroid/media/AudioFormat;", &[])?.l()?;
            Ok(Some(env.call_method(&format, "getChannelCount", "()I", &[])?.i()?))
        })
    }
}

impl AudioSource for Microphone {
    fn next(&mut self) -> Result<Option<AudioChunk>, String> {
        // AudioRecord.READ_BLOCKING
        const READ_BLOCKING: i32 = 0;
        let len = (CHUNK_SAMPLES * self.channels) as i32;
        let samples = with_env(|env, _| {
            let buffer = env.new_float_array(len)?;
            let arguments = [(&buffer).into(), JValue::Int(0), JValue::Int(len), JValue::Int(READ_BLOCKING)];
            let read = env.call_method(&self.record, "read", "([FIII)I", &arguments)?.i()?;
            let mut samples = vec![0.0; read.max(0) as usize];
            env.get_float_array_region(&buffer, 0, &mut samples)?;
            Ok(if read < 0 { Err(read) } else { Ok(samples) })
        })?;
        let samples = samples.map_err(|code| format!("마이크 읽기 오류 ({code})"))?;
        Ok(Some(match &mut self.downmix {
            None => AudioChunk { samples, channel_peaks: None },
            Some(downmix) => {
                let samples = downmix.process(&samples);
                AudioChunk { samples, channel_peaks: Some(downmix.peaks()) }
            }
        }))
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // 녹음을 시작하지 못했으면 stop은 예외를 낸다.
        let _ = self.call("stop");
        let _ = self.call("release");
    }
}
