//! 화면이 꺼지거나 다른 앱으로 넘어가도 하던 일을 이어 가게 하는 foreground service.
//!
//! Android는 앱이 가려지면 마이크 입력을 끊고 잠시 뒤 프로세스를 멈춘다. foreground service가 실행 중이고 그 상태를 알림으로
//! 보여 주는 동안에는 그렇게 하지 않는다. 서비스의 클래스 파일은 xtask가 만들고(xtask/src/class.rs), 메서드는 이 파일의 함수다.

use std::{
    ptr,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JValue},
    sys::{jint, jobject},
};
use verbatim_core::work::Work;
use verbatim_engine::error;

use super::{describe, sdk, system_service, to_text, with_env};
use crate::CONTROLLER;

const ACTIVITY: &str = "dev.verbatim.demo.MainActivity";
const SERVICE: &str = "dev.verbatim.demo.WorkService";

/// 알림의 버튼이 서비스에 전하는 action.
const STOP: &str = "dev.verbatim.demo.STOP";
const CANCEL: &str = "dev.verbatim.demo.CANCEL";

const CHANNEL: &str = "work";
const NOTIFICATION_ID: i32 = 1;

// ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC, FOREGROUND_SERVICE_TYPE_MICROPHONE
const DATA_SYNC: i32 = 1;
const MICROPHONE: i32 = 128;

static KEEPER: Mutex<Keeper> = Mutex::new(Keeper {
    work: Work { listening: false, transcribing: false, receiving: None },
    listening_since: 0,
    running: None,
});

struct Keeper {
    work: Work,
    /// 듣기 시작한 시각(epoch ms).
    listening_since: i64,
    running: Option<Running>,
}

struct Running {
    service: GlobalRef,
    /// 시스템에 알린 서비스의 종류. 아직 알리지 않았으면 0.
    types: i32,
    /// 화면이 꺼진 동안 CPU가 잠들지 않게 한다.
    wake_lock: GlobalRef,
}

/// 앱이 하는 일이 달라졌음을 알린다. 일이 생기면 서비스를 시작하고 모두 끝나면 멈춘다.
pub fn set_work(work: Work) {
    let mut keeper = KEEPER.lock().unwrap();
    if work.listening && !keeper.work.listening {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        keeper.listening_since = now.as_millis() as i64;
    }
    keeper.work = work;
    let followed = with_env(|env, context| {
        if keeper.running.is_some() {
            keeper.follow(env, context)
        } else if !work.idle() {
            let intent = intent(env, context, SERVICE, None)?;
            let signature = "(Landroid/content/Intent;)Landroid/content/ComponentName;";
            env.call_method(context, "startService", signature, &[(&intent).into()]).map(drop)
        } else {
            Ok(())
        }
    });
    if let Err(e) = followed {
        error!("Verbatim", "foreground service: {e}");
    }
}

impl Keeper {
    /// 실행 중인 서비스의 종류와 알림을 지금 하는 일에 맞춘다. 남은 일이 없으면 멈춘다.
    fn follow(&mut self, env: &mut JNIEnv, context: &JObject) -> JniResult<()> {
        if self.work.idle() {
            let Some(running) = self.running.take() else { return Ok(()) };
            env.call_method(&running.wake_lock, "release", "()V", &[])?;
            return env.call_method(&running.service, "stopSelf", "()V", &[])?.v();
        }
        let notification = self.notification(env, context)?;
        let Some(running) = &mut self.running else { return Ok(()) };
        let types = types(self.work, running.types);
        if types == running.types {
            let manager = system_service(env, context, "notification")?;
            let arguments = [JValue::Int(NOTIFICATION_ID), (&notification).into()];
            return env.call_method(&manager, "notify", "(ILandroid/app/Notification;)V", &arguments)?.v();
        }
        let arguments = [JValue::Int(NOTIFICATION_ID), (&notification).into(), JValue::Int(types)];
        let (signature, count) =
            if sdk(env)? < 29 { ("(ILandroid/app/Notification;)V", 2) } else { ("(ILandroid/app/Notification;I)V", 3) };
        env.call_method(&running.service, "startForeground", signature, &arguments[..count])?;
        running.types = types;
        Ok(())
    }

    fn notification<'a>(&self, env: &mut JNIEnv<'a>, context: &JObject) -> JniResult<JObject<'a>> {
        // Notification.FOREGROUND_SERVICE_IMMEDIATE. 시스템이 알림을 최대 10초 늦추지 않게 한다.
        const IMMEDIATE: i32 = 1;

        let open = intent(env, context, ACTIVITY, None)?;
        let open = pending(env, context, "getActivity", &open)?;
        let title = env.new_string(self.work.title())?;
        let detail = env.new_string(self.work.detail().unwrap_or_default())?;
        let icon = icon(env, context)?;
        let mut buttons = Vec::new();
        if self.work.listening {
            buttons.push(button(env, context, "받아쓰기 멈춤", STOP)?);
        }
        if self.work.receiving.is_some() {
            buttons.push(button(env, context, "받기 취소", CANCEL)?);
        }
        let immediate = sdk(env)? >= 31;

        let channel = env.new_string(CHANNEL)?;
        let signature = "(Landroid/content/Context;Ljava/lang/String;)V";
        let arguments = [context.into(), (&channel).into()];
        let builder = env.new_object("android/app/Notification$Builder", signature, &arguments)?;
        let mut set = |name: &str, form: &str, values: &[JValue]| {
            env.call_method(&builder, name, format!("({form})Landroid/app/Notification$Builder;"), values).map(drop)
        };
        set("setSmallIcon", "I", &[JValue::Int(icon)])?;
        set("setContentTitle", "Ljava/lang/CharSequence;", &[(&title).into()])?;
        set("setContentText", "Ljava/lang/CharSequence;", &[(&detail).into()])?;
        set("setContentIntent", "Landroid/app/PendingIntent;", &[(&open).into()])?;
        set("setOngoing", "Z", &[JValue::Bool(1)])?;
        set("setOnlyAlertOnce", "Z", &[JValue::Bool(1)])?;
        // 듣는 동안에는 시작한 뒤 흐른 시간을 시스템이 1초마다 고쳐 보여 준다.
        set("setShowWhen", "Z", &[JValue::Bool(self.work.listening.into())])?;
        set("setUsesChronometer", "Z", &[JValue::Bool(self.work.listening.into())])?;
        set("setWhen", "J", &[JValue::Long(self.listening_since)])?;
        if let Some(percent) = self.work.receiving {
            set("setProgress", "IIZ", &[JValue::Int(100), JValue::Int(percent.into()), JValue::Bool(0)])?;
        }
        for button in &buttons {
            set("addAction", "Landroid/app/Notification$Action;", &[button.into()])?;
        }
        if immediate {
            set("setForegroundServiceBehavior", "I", &[JValue::Int(IMMEDIATE)])?;
        }
        env.call_method(&builder, "build", "()Landroid/app/Notification;", &[])?.l()
    }
}

/// 마이크를 쓰는 서비스는 앱이 가려진 뒤에 시작할 수 없으므로, 들은 음성을 다 전사할 때까지 처음의 종류를 유지한다.
fn types(work: Work, current: i32) -> i32 {
    let microphone = work.listening || (work.transcribing && current & MICROPHONE != 0);
    let data = work.receiving.is_some() || !microphone;
    (if microphone { MICROPHONE } else { 0 }) | (if data { DATA_SYNC } else { 0 })
}

/// 이 앱의 activity나 서비스를 가리키는 intent.
fn intent<'a>(env: &mut JNIEnv<'a>, context: &JObject, class: &str, action: Option<&str>) -> JniResult<JObject<'a>> {
    let intent = env.new_object("android/content/Intent", "()V", &[])?;
    let class = env.new_string(class)?;
    let signature = "(Landroid/content/Context;Ljava/lang/String;)Landroid/content/Intent;";
    env.call_method(&intent, "setClassName", signature, &[context.into(), (&class).into()])?;
    if let Some(action) = action {
        let action = env.new_string(action)?;
        env.call_method(&intent, "setAction", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&action).into()])?;
    }
    Ok(intent)
}

/// 시스템이 앱 대신 실행하는 intent. `kind`는 `getActivity`나 `getService`.
fn pending<'a>(env: &mut JNIEnv<'a>, context: &JObject, kind: &str, intent: &JObject) -> JniResult<JObject<'a>> {
    // PendingIntent.FLAG_UPDATE_CURRENT, FLAG_IMMUTABLE
    const FLAGS: i32 = 0x0800_0000 | 0x0400_0000;
    let signature = "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;";
    let arguments = [context.into(), JValue::Int(0), intent.into(), JValue::Int(FLAGS)];
    env.call_static_method("android/app/PendingIntent", kind, signature, &arguments)?.l()
}

fn button<'a>(env: &mut JNIEnv<'a>, context: &JObject, title: &str, action: &str) -> JniResult<JObject<'a>> {
    let intent = intent(env, context, SERVICE, Some(action))?;
    let intent = pending(env, context, "getService", &intent)?;
    let title = env.new_string(title)?;
    let no_icon = JObject::null();
    let signature = "(Landroid/graphics/drawable/Icon;Ljava/lang/CharSequence;Landroid/app/PendingIntent;)V";
    let arguments = [(&no_icon).into(), (&title).into(), (&intent).into()];
    let builder = env.new_object("android/app/Notification$Action$Builder", signature, &arguments)?;
    env.call_method(&builder, "build", "()Landroid/app/Notification$Action;", &[])?.l()
}

/// 알림 아이콘의 resource 번호.
fn icon(env: &mut JNIEnv, context: &JObject) -> JniResult<i32> {
    let resources = env.call_method(context, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let package = env.call_method(context, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
    let (name, kind) = (env.new_string("ic_notification")?, env.new_string("drawable")?);
    let signature = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I";
    let arguments = [(&name).into(), (&kind).into(), (&package).into()];
    env.call_method(&resources, "getIdentifier", signature, &arguments)?.i()
}

fn make_channel(env: &mut JNIEnv, context: &JObject) -> JniResult<()> {
    // NotificationManager.IMPORTANCE_LOW. 소리와 진동 없이 보여 준다.
    const LOW: i32 = 2;
    let (id, name) = (env.new_string(CHANNEL)?, env.new_string("받아쓰기와 모델 받기")?);
    let signature = "(Ljava/lang/String;Ljava/lang/CharSequence;I)V";
    let arguments = [(&id).into(), (&name).into(), JValue::Int(LOW)];
    let channel = env.new_object("android/app/NotificationChannel", signature, &arguments)?;
    let manager = system_service(env, context, "notification")?;
    let signature = "(Landroid/app/NotificationChannel;)V";
    env.call_method(&manager, "createNotificationChannel", signature, &[(&channel).into()])?.v()
}

fn stay_awake(env: &mut JNIEnv, context: &JObject) -> JniResult<GlobalRef> {
    // PowerManager.PARTIAL_WAKE_LOCK
    const PARTIAL: i32 = 1;
    let manager = system_service(env, context, "power")?;
    let tag = env.new_string("Verbatim:work")?;
    let signature = "(ILjava/lang/String;)Landroid/os/PowerManager$WakeLock;";
    let lock = env.call_method(&manager, "newWakeLock", signature, &[JValue::Int(PARTIAL), (&tag).into()])?.l()?;
    env.call_method(&lock, "acquire", "()V", &[])?;
    env.new_global_ref(lock)
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WorkService_onBind")]
extern "system" fn on_bind(_: JNIEnv, _: JObject, _: JObject) -> jobject {
    ptr::null_mut()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WorkService_onStartCommand")]
extern "system" fn on_start_command<'a>(
    mut env: JNIEnv<'a>,
    service: JObject<'a>,
    intent: JObject<'a>,
    _: jint,
    _: jint,
) -> jint {
    if let Err(e) = started(&mut env, &service, &intent) {
        error!("Verbatim", "foreground service: {}", describe(&mut env, e));
    }
    // Service.START_NOT_STICKY. 프로세스가 끝났으면 이어 갈 일도 없으므로 서비스만 다시 시작하지 않는다.
    2
}

fn started(env: &mut JNIEnv, service: &JObject, intent: &JObject) -> JniResult<()> {
    let action = env.call_method(intent, "getAction", "()Ljava/lang/String;", &[])?.l()?;
    let action = if action.is_null() { String::new() } else { to_text(env, &action)? };
    if let Some(controller) = CONTROLLER.get() {
        match action.as_str() {
            STOP => controller.stop(),
            CANCEL => controller.cancel_transfers(),
            _ => {}
        }
    }
    let mut keeper = KEEPER.lock().unwrap();
    if keeper.running.is_none() {
        make_channel(env, service)?;
        let wake_lock = stay_awake(env, service)?;
        keeper.running = Some(Running { service: env.new_global_ref(service)?, types: 0, wake_lock });
    }
    keeper.follow(env, service)
}

/// 시스템은 받기를 하루에 6시간까지만 이어 가게 하고, 이 함수를 부른 뒤 몇 초 안에 끝내지 않으면 앱을 종료한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_WorkService_onTimeout")]
extern "system" fn on_timeout(_: JNIEnv, _: JObject, _: jint, _: jint) {
    if let Some(controller) = CONTROLLER.get() {
        controller.cancel_transfers();
    }
    let work = KEEPER.lock().unwrap().work;
    set_work(Work { receiving: None, ..work });
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WorkService_onDestroy")]
extern "system" fn on_destroy(mut env: JNIEnv, _: JObject) {
    // 앱이 멈췄으면 이미 비어 있다. 시스템이 끝냈을 때만 정리할 것이 남아 있다.
    let running = KEEPER.lock().unwrap().running.take();
    if let Some(running) = running
        && let Err(e) = env.call_method(&running.wake_lock, "release", "()V", &[])
    {
        error!("Verbatim", "foreground service: {}", describe(&mut env, e));
    }
}
