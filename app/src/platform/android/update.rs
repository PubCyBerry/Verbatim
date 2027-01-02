//! 받은 APK를 읽고, 시스템의 `PackageInstaller`에 설치를 맡기고, 하루에 한 번 새 버전을 찾게 한다.
//!
//! 클래스는 xtask가 만들고(xtask/src/class.rs), 메서드는 이 파일의 함수다. 어느 것이든 시스템이 프로세스를 새로 켜서 부를 수 있다.

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::atomic::Ordering,
    thread,
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JByteArray, JObject, JObjectArray, JValue},
    sys::{jboolean, jbyte},
};
use verbatim_core::{
    inflate::sha256,
    record::Source,
    say,
    update::{Package, Release},
};
use verbatim_engine::{error, info};

use super::{
    APP, App, describe, dirs, language_tags, on_ui_thread, package_uri, service, system_service, to_text, with_env,
};
use crate::{
    CONTROLLER, VERSION, prefs,
    update::{self, Reply, STOPPED},
};

const RECEIVER: &str = "dev.verbatim.demo.Updated";
const JOB: &str = "dev.verbatim.demo.UpdateJob";
const JOB_ID: i32 = 1;

/// 한 번에 옮기는 크기.
const BUFFER: usize = 1 << 18;

/// 설치를 맡길 때 함께 보내, 결과를 받을 때 읽는 것.
const BY_USER: &str = "by_user";
const NUMBER: &str = "version";

// PackageManager.GET_SIGNING_CERTIFICATES
const CERTIFICATES: i32 = 0x0800_0000;

fn manager<'a>(env: &mut JNIEnv<'a>, context: &JObject) -> JniResult<JObject<'a>> {
    env.call_method(context, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()
}

fn installer<'a>(env: &mut JNIEnv<'a>, context: &JObject) -> JniResult<JObject<'a>> {
    let manager = manager(env, context)?;
    env.call_method(&manager, "getPackageInstaller", "()Landroid/content/pm/PackageInstaller;", &[])?.l()
}

fn read_package(env: &mut JNIEnv, info: &JObject) -> JniResult<Package> {
    let name = env.get_field(info, "packageName", "Ljava/lang/String;")?.l()?;
    let version = env.get_field(info, "versionName", "Ljava/lang/String;")?.l()?;
    let code = env.call_method(info, "getLongVersionCode", "()J", &[])?.j()?;
    let mut signers = Vec::new();
    let signing = env.get_field(info, "signingInfo", "Landroid/content/pm/SigningInfo;")?.l()?;
    if !signing.is_null() {
        let form = "()[Landroid/content/pm/Signature;";
        let found: JObjectArray = env.call_method(&signing, "getApkContentsSigners", form, &[])?.l()?.into();
        let count = if found.is_null() { 0 } else { env.get_array_length(&found)? };
        for i in 0..count {
            let signer = env.get_object_array_element(&found, i)?;
            let bytes: JByteArray = env.call_method(&signer, "toByteArray", "()[B", &[])?.l()?.into();
            signers.push(env.convert_byte_array(&bytes)?);
        }
    }
    let version = if version.is_null() { String::new() } else { to_text(env, &version)? };
    Ok(Package { name: to_text(env, &name)?, version, code, signers })
}

/// 파일로 있는 APK. 서명한 인증서는 시스템이 서명을 확인하면서 읽는다.
pub fn inspect(path: &Path) -> Result<Package, String> {
    let package = with_env(|env, context| {
        let manager = manager(env, context)?;
        let path = env.new_string(path.to_string_lossy())?;
        let form = "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;";
        let arguments = [(&path).into(), JValue::Int(CERTIFICATES)];
        let info = env.call_method(&manager, "getPackageArchiveInfo", form, &arguments)?.l()?;
        if info.is_null() { Ok(None) } else { read_package(env, &info).map(Some) }
    })?;
    package.ok_or_else(|| "it is not an app".to_owned())
}

/// 지금 설치된 이 앱.
pub fn installed() -> Result<Package, String> {
    with_env(|env, context| {
        let manager = manager(env, context)?;
        let name = env.call_method(context, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
        let form = "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;";
        let arguments = [(&name).into(), JValue::Int(CERTIFICATES)];
        let info = env.call_method(&manager, "getPackageInfo", form, &arguments)?.l()?;
        read_package(env, &info)
    })
}

/// 파일을 읽으면서 설치할 곳에도 적는다. 읽은 것으로 구한 해시가 곧 설치할 것의 해시가 된다.
struct Copying {
    file: File,
    stream: GlobalRef,
    buffer: GlobalRef,
}

impl Read for Copying {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let most = out.len().min(BUFFER);
        let count = self.file.read(&mut out[..most])?;
        if count > 0 {
            let written = with_env(|env, _| {
                let buffer: &JByteArray = self.buffer.as_obj().into();
                // SAFETY: u8과 i8은 크기와 정렬이 같고, 모든 bit 값이 두 형식에서 유효하다.
                let bytes = unsafe { &*(&raw const out[..count] as *const [jbyte]) };
                env.set_byte_array_region(buffer, 0, bytes)?;
                let arguments = [buffer.into(), JValue::Int(0), JValue::Int(count as i32)];
                env.call_method(&self.stream, "write", "([BII)V", &arguments)?.v()
            });
            written.map_err(io::Error::other)?;
        }
        Ok(count)
    }
}

/// 설치할 파일을 시스템에 옮기고 그 번호를 돌려준다.
pub fn copy_for_install(path: &Path, release: &Release) -> Result<i32, String> {
    // SessionParams.MODE_FULL_INSTALL, USER_ACTION_NOT_REQUIRED
    const WHOLE: i32 = 1;
    const WITHOUT_ASKING: i32 = 2;
    // 사용자가 답하지 않고 둔 앞의 것이 남아 있을 수 있다. 읽은 사이에 끝난 것은 버려지지 않지만 새로 설치하는 데는 상관없다.
    left_over()?.into_iter().for_each(abandon);
    let (id, session) = with_env(|env, context| {
        let installer = installer(env, context)?;
        let params =
            env.new_object("android/content/pm/PackageInstaller$SessionParams", "(I)V", &[JValue::Int(WHOLE)])?;
        let name = env.call_method(context, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
        env.call_method(&params, "setAppPackageName", "(Ljava/lang/String;)V", &[(&name).into()])?;
        env.call_method(&params, "setSize", "(J)V", &[JValue::Long(release.bytes as i64)])?;
        env.call_method(&params, "setRequireUserAction", "(I)V", &[JValue::Int(WITHOUT_ASKING)])?;
        let form = "(Landroid/content/pm/PackageInstaller$SessionParams;)I";
        let id = env.call_method(&installer, "createSession", form, &[(&params).into()])?.i()?;
        let session = open_session(env, &installer, id)?;
        Ok((id, env.new_global_ref(session)?))
    })?;
    let copied = copy(path, release, &session);
    _ = with_env(|env, _| env.call_method(&session, "close", "()V", &[])?.v());
    copied.map(|()| id).inspect_err(|_| abandon(id))
}

fn open_session<'a>(env: &mut JNIEnv<'a>, installer: &JObject, id: i32) -> JniResult<JObject<'a>> {
    let form = "(I)Landroid/content/pm/PackageInstaller$Session;";
    env.call_method(installer, "openSession", form, &[JValue::Int(id)])?.l()
}

/// 앞에서 맡기고 끝나지 않은 설치의 번호.
fn left_over() -> Result<Vec<i32>, String> {
    with_env(|env, context| {
        let installer = installer(env, context)?;
        let sessions = env.call_method(&installer, "getMySessions", "()Ljava/util/List;", &[])?.l()?;
        let count = env.call_method(&sessions, "size", "()I", &[])?.i()?;
        let mut found = Vec::new();
        for i in 0..count {
            let one = env.call_method(&sessions, "get", "(I)Ljava/lang/Object;", &[JValue::Int(i)])?.l()?;
            found.push(env.call_method(&one, "getSessionId", "()I", &[])?.i()?);
        }
        Ok(found)
    })
}

/// 맡긴 설치를 버린다. 시스템이 확인하는 중이면 확인이 끝난 뒤 설치하지 않는다. 이미 설치하기 시작했으면 버려지지 않는다.
pub fn abandon(session: i32) {
    let done = with_env(|env, context| {
        let installer = installer(env, context)?;
        env.call_method(&installer, "abandonSession", "(I)V", &[JValue::Int(session)])?.v()
    });
    if let Err(e) = done {
        info!("Verbatim", "update: the session was not abandoned: {e}");
    }
}

fn copy(path: &Path, release: &Release, session: &JObject) -> Result<(), String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let (stream, buffer) = with_env(|env, _| {
        let name = env.new_string("verbatim.apk")?;
        let arguments = [(&name).into(), JValue::Long(0), JValue::Long(release.bytes as i64)];
        let stream =
            env.call_method(session, "openWrite", "(Ljava/lang/String;JJ)Ljava/io/OutputStream;", &arguments)?.l()?;
        let buffer = env.new_byte_array(BUFFER as i32)?;
        Ok((env.new_global_ref(stream)?, env.new_global_ref(buffer)?))
    })?;
    let hash = sha256(Copying { file, stream: stream.clone(), buffer }, || Ok(())).map_err(|e| e.to_string());
    with_env(|env, _| {
        if hash.is_ok() {
            env.call_method(session, "fsync", "(Ljava/io/OutputStream;)V", &[(&stream).into()])?;
        }
        env.call_method(&stream, "close", "()V", &[])?.v()
    })?;
    // 확인한 뒤 옮기는 사이에 파일이 바뀌었으면 설치하지 않는다.
    if hash? == release.sha256 { Ok(()) } else { Err("the file changed while it was copied".to_owned()) }
}

/// 옮긴 것의 설치를 맡긴다. 결과는 [`on_updated`]로 온다. 시스템이 허락하면 묻지 않고 설치한다.
pub fn commit_install(id: i32, release: &Release, by_user: bool) -> Result<(), String> {
    with_env(|env, context| {
        let installer = installer(env, context)?;
        let session = open_session(env, &installer, id)?;
        // PendingIntent.FLAG_UPDATE_CURRENT, FLAG_MUTABLE. 시스템이 결과를 적어 넣는다. 받을 클래스를 정해 두어 다른 앱이 가로채지 못한다.
        const FLAGS: i32 = 0x0800_0000 | 0x0200_0000;
        let intent = service::intent(env, context, RECEIVER, Some("dev.verbatim.demo.UPDATED"))?;
        let (key, number) = (env.new_string(NUMBER)?, env.new_string(release.version.to_string())?);
        let form = "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;";
        env.call_method(&intent, "putExtra", form, &[(&key).into(), (&number).into()])?;
        let key = env.new_string(BY_USER)?;
        let arguments = [(&key).into(), JValue::Bool(by_user.into())];
        env.call_method(&intent, "putExtra", "(Ljava/lang/String;Z)Landroid/content/Intent;", &arguments)?;
        let form = "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;";
        let arguments = [context.into(), JValue::Int(id), (&intent).into(), JValue::Int(FLAGS)];
        let pending = env.call_static_method("android/app/PendingIntent", "getBroadcast", form, &arguments)?.l()?;
        let sender = env.call_method(&pending, "getIntentSender", "()Landroid/content/IntentSender;", &[])?.l()?;
        env.call_method(&session, "commit", "(Landroid/content/IntentSender;)V", &[(&sender).into()])?;
        env.call_method(&session, "close", "()V", &[])?.v()
    })
}

/// 시스템이 불러 켜진 프로세스일 수 있다.
fn keep_app(env: &mut JNIEnv, context: &JObject) -> JniResult<()> {
    if APP.get().is_none() {
        let context = env.call_method(context, "getApplicationContext", "()Landroid/content/Context;", &[])?.l()?;
        let _ = APP.set(App { vm: env.get_java_vm()?, context: env.new_global_ref(context)? });
    }
    Ok(())
}

/// 설치를 맡긴 결과가 왔다. manifest에서 다른 앱이 부르지 못하게 막아 둔다.
#[unsafe(export_name = "Java_dev_verbatim_demo_Updated_onReceive")]
extern "system" fn on_updated<'a>(mut env: JNIEnv<'a>, _: JObject<'a>, context: JObject<'a>, intent: JObject<'a>) {
    if let Err(e) = keep_app(&mut env, &context).and_then(|()| updated(&mut env, &intent)) {
        error!("Verbatim", "update: {}", describe(&mut env, e));
    }
}

fn extra_text(env: &mut JNIEnv, intent: &JObject, key: &str) -> JniResult<String> {
    let key = env.new_string(key)?;
    let form = "(Ljava/lang/String;)Ljava/lang/String;";
    let text = env.call_method(intent, "getStringExtra", form, &[(&key).into()])?.l()?;
    if text.is_null() { Ok(String::new()) } else { to_text(env, &text) }
}

fn updated(env: &mut JNIEnv, intent: &JObject) -> JniResult<()> {
    // PackageInstaller.STATUS_PENDING_USER_ACTION, STATUS_SUCCESS, STATUS_FAILURE_ABORTED
    const ASKS: i32 = -1;
    const DONE: i32 = 0;
    const ABORTED: i32 = 3;
    let key = env.new_string("android.content.pm.extra.STATUS")?;
    let arguments = [(&key).into(), JValue::Int(i32::MIN)];
    let status = env.call_method(intent, "getIntExtra", "(Ljava/lang/String;I)I", &arguments)?.i()?;
    let key = env.new_string(BY_USER)?;
    let arguments = [(&key).into(), JValue::Bool(0)];
    let by_user = env.call_method(intent, "getBooleanExtra", "(Ljava/lang/String;Z)Z", &arguments)?.z()?;
    let number = extra_text(env, intent, NUMBER)?;
    let key = env.new_string("android.content.pm.extra.SESSION_ID")?;
    let arguments = [(&key).into(), JValue::Int(0)];
    let session = env.call_method(intent, "getIntExtra", "(Ljava/lang/String;I)I", &arguments)?.i()?;
    // 묻는 창은 사용자가 시켰고 앱을 보고 있을 때만 연다.
    let seen = by_user && CONTROLLER.get().is_some_and(|controller| controller.view.watches(Source::App));
    match status {
        ASKS if seen => {
            let key = env.new_string("android.intent.extra.INTENT")?;
            let form = "(Ljava/lang/String;)Landroid/os/Parcelable;";
            let asks = env.call_method(intent, "getParcelableExtra", form, &[(&key).into()])?.l()?;
            let asks = env.new_global_ref(asks)?;
            on_ui_thread(move |env, activity| {
                env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[(&asks).into()])?.v()
            });
        }
        ASKS => update::answer(session, Reply::Asks),
        DONE => {
            info!("Verbatim", "update: installed");
            update::tidy(&dirs().files, VERSION);
            if by_user {
                follow_locale();
                service::tell_received(&say::app::updated(&number));
            }
        }
        _ => {
            let why = extra_text(env, intent, "android.content.pm.extra.STATUS_MESSAGE")?;
            error!("Verbatim", "update: status {status}, {why}");
            update::answer(session, if status == ABORTED { Reply::Canceled } else { Reply::Failed });
        }
    }
    Ok(())
}

/// 알림에 적을 글의 언어를 정한다. 제어부가 없으면 아직 고르지 않았다.
pub fn follow_locale() {
    if CONTROLLER.get().is_none() {
        let chosen = prefs::saved_settings(&dirs().files).locale;
        say::choose(say::pick(chosen, &language_tags()));
    }
}

/// 이 앱이 앱을 설치해도 된다고 사용자가 허용했는지 여부.
pub fn may_install() -> bool {
    let may = with_env(|env, context| {
        let manager = manager(env, context)?;
        env.call_method(&manager, "canRequestPackageInstalls", "()Z", &[])?.z()
    });
    may.unwrap_or_else(|e| {
        error!("Verbatim", "update: {e}");
        false
    })
}

/// 이 앱이 앱을 설치해도 되는지 정하는 시스템의 설정을 연다.
pub fn ask_to_install() {
    on_ui_thread(|env, activity| {
        let uri = package_uri(env, activity)?;
        let action = env.new_string("android.settings.MANAGE_UNKNOWN_APP_SOURCES")?;
        let form = "(Ljava/lang/String;Landroid/net/Uri;)V";
        let intent = env.new_object("android/content/Intent", form, &[(&action).into(), (&uri).into()])?;
        env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])?.v()
    });
}

/// 화면이 켜져 있는지 여부.
pub fn is_awake() -> bool {
    let awake = with_env(|env, context| {
        let power = system_service(env, context, "power")?;
        env.call_method(&power, "isInteractive", "()Z", &[])?.z()
    });
    awake.unwrap_or(true)
}

/// 하루에 한 번 새 버전을 찾게 하거나 그만두게 한다.
///
/// 기기를 쓰지 않고, 요금이 들지 않는 연결이 있고, 배터리가 넉넉할 때 시스템이 [`on_start`]를 부른다. 이미 시켰으면 그대로 둔다. 다시 시키면 하루를
/// 처음부터 센다. 기기를 다시 켜면 없어지지만 음성 키보드나 앱을 열 때 다시 시킨다.
pub fn schedule_updates(on: bool) {
    // JobInfo.NETWORK_TYPE_UNMETERED
    const FREE: i32 = 2;
    const DAY: i64 = 86_400_000;
    let done = with_env(|env, context| {
        let scheduler = system_service(env, context, "jobscheduler")?;
        if !on {
            return env.call_method(&scheduler, "cancel", "(I)V", &[JValue::Int(JOB_ID)])?.v();
        }
        let form = "(I)Landroid/app/job/JobInfo;";
        let known = env.call_method(&scheduler, "getPendingJob", form, &[JValue::Int(JOB_ID)])?.l()?;
        if !known.is_null() {
            return Ok(());
        }
        let class = env.new_string(JOB)?;
        let form = "(Landroid/content/Context;Ljava/lang/String;)V";
        let name = env.new_object("android/content/ComponentName", form, &[context.into(), (&class).into()])?;
        let arguments = [JValue::Int(JOB_ID), (&name).into()];
        let form = "(ILandroid/content/ComponentName;)V";
        let builder = env.new_object("android/app/job/JobInfo$Builder", form, &arguments)?;
        for (name, form, value) in [
            ("setPeriodic", "J", JValue::Long(DAY)),
            ("setRequiredNetworkType", "I", JValue::Int(FREE)),
            ("setRequiresDeviceIdle", "Z", JValue::Bool(1)),
            ("setRequiresBatteryNotLow", "Z", JValue::Bool(1)),
        ] {
            env.call_method(&builder, name, format!("({form})Landroid/app/job/JobInfo$Builder;"), &[value])?;
        }
        let job = env.call_method(&builder, "build", "()Landroid/app/job/JobInfo;", &[])?.l()?;
        let taken = env.call_method(&scheduler, "schedule", "(Landroid/app/job/JobInfo;)I", &[(&job).into()])?.i()?;
        if taken != 1 {
            error!("Verbatim", "update: the daily check was not scheduled");
        }
        Ok(())
    });
    if let Err(e) = done {
        error!("Verbatim", "update: {e}");
    }
}

#[unsafe(export_name = "Java_dev_verbatim_demo_UpdateJob_onStartJob")]
extern "system" fn on_start(mut env: JNIEnv, service: JObject, parameters: JObject) -> jboolean {
    let kept = keep_app(&mut env, &service)
        .and_then(|()| Ok((env.new_global_ref(&service)?, env.new_global_ref(&parameters)?)));
    let (service, parameters) = match kept {
        Ok(kept) => kept,
        Err(e) => {
            error!("Verbatim", "update: {}", describe(&mut env, e));
            return 0;
        }
    };
    STOPPED.store(false, Ordering::Relaxed);
    thread::spawn(move || {
        update::by_itself(&STOPPED);
        let form = "(Landroid/app/job/JobParameters;Z)V";
        let done = with_env(|env, _| {
            env.call_method(&service, "jobFinished", form, &[(&parameters).into(), JValue::Bool(0)])?.v()
        });
        if let Err(e) = done {
            error!("Verbatim", "update: {e}");
        }
    });
    1
}

/// 기기를 다시 쓰기 시작했거나 연결이 바뀌었다. 다음 날 이어 받으므로 바로 다시 부르지 않아도 된다.
#[unsafe(export_name = "Java_dev_verbatim_demo_UpdateJob_onStopJob")]
extern "system" fn on_stop(_: JNIEnv, _: JObject, _: JObject) -> jboolean {
    STOPPED.store(true, Ordering::Relaxed);
    0
}
