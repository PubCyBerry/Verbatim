//! 화면이 꺼지거나 다른 앱으로 넘어가도 하던 일을 이어 가게 하는 foreground service.
//!
//! Android는 앱이 가려지면 마이크 입력을 끊고 잠시 뒤 프로세스를 멈춘다. foreground service가 실행 중이고 그 상태를 알림으로
//! 보여 주는 동안에는 그렇게 하지 않는다. 서비스의 클래스 파일은 xtask가 만들고(xtask/src/class.rs), 메서드는 이 파일의 함수다.

use std::{
    ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JString, JValue},
    sys::{jint, jobject},
};
use verbatim_core::{
    ending::{Reason, stops_note},
    fmt,
    ipc::Command,
    say,
    work::Work,
};
use verbatim_engine::error;

use verbatim_screen::Calendar;

use super::{describe, keyboard, resource, screen::SystemCalendar, system_service, to_text, with_env};
use crate::CONTROLLER;

pub(super) const ACTIVITY: &str = "dev.verbatim.demo.MainActivity";
const SERVICE: &str = "dev.verbatim.demo.WorkService";

/// 알림의 버튼이 서비스에 전하는 action.
const FINISH: &str = "dev.verbatim.demo.FINISH";
const PAUSE: &str = "dev.verbatim.demo.PAUSE";
const RESUME: &str = "dev.verbatim.demo.RESUME";
const CANCEL: &str = "dev.verbatim.demo.CANCEL";
const STOP_FILE: &str = "dev.verbatim.demo.STOP_FILE";
const GO_ON: &str = "dev.verbatim.demo.GO_ON";

const CHANNEL: &str = "work";
const NOTIFICATION_ID: i32 = 1;
/// 다 받았다는 알림. 서비스가 멈춰도 남는다.
const RECEIVED_ID: i32 = 2;

// ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC, FOREGROUND_SERVICE_TYPE_MICROPHONE
const DATA_SYNC: i32 = 1;
const MICROPHONE: i32 = 128;

static KEEPER: Mutex<Keeper> = Mutex::new(Keeper {
    work: Work {
        listening: false,
        unheard: None,
        asks_end: None,
        transcribing: false,
        file: None,
        receiving: None,
        waiting: None,
    },
    listening_since: 0,
    heard_ms: 0,
    paused: false,
    lapsed: None,
    resuming: false,
    running: None,
});

struct Keeper {
    work: Work,
    /// 듣기 시작한 시각(epoch ms). 멈췄다가 이어서 들으면 멈춘 시간만큼 뒤로 미룬다.
    listening_since: i64,
    /// 마지막으로 멈출 때까지 들은 시간.
    heard_ms: i64,
    /// 알림에서 잠시 멈췄는지 여부. 앱이 가려진 뒤에는 마이크를 쓰는 서비스를 새로 시작할 수 없으므로, 이어서 들을 수 있게 남겨 둔다.
    paused: bool,
    /// 녹음을 끝낼지 물었는데 답이 없어 스스로 멈췄으면 물은 까닭. `paused`일 때만 본다.
    lapsed: Option<Reason>,
    /// 알림의 "이어서 녹음"를 눌렀는지 여부. 앱에서 새 기록을 시작하면 앞에서 들은 시간을 더하지 않는다.
    resuming: bool,
    running: Option<Running>,
}

struct Running {
    service: GlobalRef,
    /// 시스템에 알린 서비스의 종류. 아직 알리지 않았으면 0.
    types: i32,
    /// 화면이 꺼진 동안 CPU가 잠들지 않게 한다.
    wake_lock: GlobalRef,
    awake: bool,
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64
}

/// 녹음을 끝낼지 물었는데 답이 없어 곧 듣기를 멈춘다. 알림의 일시정지를 누른 것처럼 이어서 말할 수 있게 남긴다.
pub fn pause_work(reason: Reason) {
    let mut keeper = KEEPER.lock().unwrap();
    (keeper.paused, keeper.lapsed) = (true, Some(reason));
}

/// 앱이 하는 일이 달라졌음을 알린다. 일이 생기면 서비스를 시작하고 모두 끝나면 멈춘다.
pub fn set_work(work: Work) {
    let mut keeper = KEEPER.lock().unwrap();
    if work.listening && !keeper.work.listening {
        let before = if std::mem::take(&mut keeper.resuming) { keeper.heard_ms } else { 0 };
        (keeper.listening_since, keeper.paused) = (now_ms() - before, false);
    } else if !work.listening && keeper.work.listening {
        keeper.heard_ms = now_ms() - keeper.listening_since;
    }
    keeper.work = work;
    if work.listening {
        tick();
    }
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
        let rests = self.work.idle();
        if rests && !self.paused {
            let Some(running) = self.running.take() else { return Ok(()) };
            if running.awake {
                env.call_method(&running.wake_lock, "release", "()V", &[])?;
            }
            return env.call_method(&running.service, "stopSelf", "()V", &[])?.v();
        }
        let notification = self.notification(env, context)?;
        let Some(running) = &mut self.running else { return Ok(()) };
        if running.awake == rests {
            // 멈춰 있는 동안에는 CPU를 깨워 두지 않는다.
            env.call_method(&running.wake_lock, if rests { "release" } else { "acquire" }, "()V", &[])?;
            running.awake = !rests;
        }
        let types = types(self.work, self.paused, running.types);
        if types == running.types {
            let manager = system_service(env, context, "notification")?;
            let arguments = [JValue::Int(NOTIFICATION_ID), (&notification).into()];
            return env.call_method(&manager, "notify", "(ILandroid/app/Notification;)V", &arguments)?.v();
        }
        let arguments = [JValue::Int(NOTIFICATION_ID), (&notification).into(), JValue::Int(types)];
        let signature = "(ILandroid/app/Notification;I)V";
        env.call_method(&running.service, "startForeground", signature, &arguments)?;
        running.types = types;
        Ok(())
    }

    /// 묻는 것에 답이 없으면 언제 멈추는지.
    fn stops_note(&self) -> String {
        let at = self.work.asks_end.map(|question| SystemCalendar.local(question.stops_at));
        at.map(|at| stops_note(at.hour, at.minute)).unwrap_or_default()
    }

    fn notification<'a>(&self, env: &mut JNIEnv<'a>, context: &JObject) -> JniResult<JObject<'a>> {
        // Notification.FOREGROUND_SERVICE_IMMEDIATE. 시스템이 알림을 최대 10초 늦추지 않게 한다.
        const IMMEDIATE: i32 = 1;

        let open = intent(env, context, ACTIVITY, None)?;
        let open = pending(env, context, "getActivity", &open)?;
        let halted = self.paused && !self.work.listening;
        // 듣는 동안과 멈춘 동안에는 흐른 시간을 제목으로 크게 적는다. 시스템이 세는 시간은 작고 제목에 붙어 나온다.
        let heard = if self.work.listening { now_ms() - self.listening_since } else { self.heard_ms };
        let time = (self.work.listening || halted).then(|| timer(heard.max(0) as u64));
        let asks = self.work.asks_end.is_some();
        let lapsed = self.lapsed.filter(|_| halted);
        let (title, detail) = match &time {
            _ if asks => (self.work.title(), self.stops_note()),
            Some(_) if let Some(reason) = lapsed => (reason.stopped().to_owned(), say::app::paused().to_owned()),
            Some(time) => (time.clone(), if halted { say::app::paused().to_owned() } else { self.work.title() }),
            None => (self.work.title(), self.work.detail().unwrap_or_default()),
        };
        let (title, detail) = (env.new_string(title)?, env.new_string(detail)?);
        let title = if time.is_some() && !asks && lapsed.is_none() { enlarge(env, &title)? } else { title.into() };
        let icon = resource(env, context, "drawable", "ic_notification")?;
        let mut buttons = Vec::new();
        if asks {
            buttons.push(button(env, context, say::app::end(), FINISH)?);
            buttons.push(button(env, context, say::app::go_on(), GO_ON)?);
        } else if self.work.listening {
            buttons.push(button(env, context, say::terms::pause(), PAUSE)?);
            buttons.push(button(env, context, say::terms::done(), FINISH)?);
        } else if halted {
            let mut pair = [(say::app::resume(), RESUME), (say::terms::done(), FINISH)];
            if lapsed.is_some() {
                // 묻는 알림의 "종료"와 "계속 녹음"을 누르려던 손가락이 반대의 버튼을 누르지 않게 한다.
                pair.reverse();
            }
            for (name, action) in pair {
                buttons.push(button(env, context, name, action)?);
            }
        }
        if self.work.receiving.is_some() {
            buttons.push(button(env, context, say::app::cancel_download(), CANCEL)?);
        }
        if self.work.file.is_some() {
            buttons.push(button(env, context, say::app::stop_file(), STOP_FILE)?);
        }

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
        set("setShowWhen", "Z", &[JValue::Bool(0)])?;
        if let Some(percent) = self.work.file.or(self.work.receiving) {
            set("setProgress", "IIZ", &[JValue::Int(100), JValue::Int(percent.into()), JValue::Bool(0)])?;
        }
        for button in &buttons {
            set("addAction", "Landroid/app/Notification$Action;", &[button.into()])?;
        }
        set("setForegroundServiceBehavior", "I", &[JValue::Int(IMMEDIATE)])?;
        if self.work.listening || halted || self.work.file.is_some() {
            stand_out(env, &builder, time.as_deref())?;
        }
        env.call_method(&builder, "build", "()Landroid/app/Notification;", &[])?.l()
    }
}

/// 알림에 적는 흐른 시간. 예: "00:05", "1:02:03"
fn timer(ms: u64) -> String {
    let time = fmt::clock(ms);
    if time.len() < 5 { format!("0{time}") } else { time }
}

/// 글을 제목의 1.5배 크기로 적는다.
fn enlarge<'a>(env: &mut JNIEnv<'a>, text: &JString) -> JniResult<JObject<'a>> {
    const APART: i32 = 33; // Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
    let spanned = env.new_object("android/text/SpannableString", "(Ljava/lang/CharSequence;)V", &[text.into()])?;
    let span = env.new_object("android/text/style/RelativeSizeSpan", "(F)V", &[JValue::Float(1.5)])?;
    let length = env.call_method(&spanned, "length", "()I", &[])?.i()?;
    let arguments = [(&span).into(), JValue::Int(0), JValue::Int(length), JValue::Int(APART)];
    env.call_method(&spanned, "setSpan", "(Ljava/lang/Object;III)V", &arguments)?;
    Ok(spanned)
}

/// 1초마다 알림의 시간을 고친다. 화면이 꺼져 있으면 고치지 않는다.
fn tick() {
    static TICKING: AtomicBool = AtomicBool::new(false);
    fn again(since: i64) {
        let left = 1_000 - (now_ms() - since).rem_euclid(1_000);
        keyboard::post(left as u64 + 20, |env| {
            let mut keeper = KEEPER.lock().unwrap();
            let service =
                keeper.running.as_ref().filter(|_| keeper.work.listening).map(|running| running.service.clone());
            let Some(service) = service else {
                TICKING.store(false, Ordering::SeqCst);
                return Ok(());
            };
            let power = system_service(env, &service, "power")?;
            let shown = env.call_method(&power, "isInteractive", "()Z", &[])?.z()?;
            let done = if shown { keeper.follow(env, &service) } else { Ok(()) };
            again(keeper.listening_since);
            done
        });
    }
    if !TICKING.swap(true, Ordering::SeqCst) {
        again(now_ms());
    }
}

/// 상태 표시줄과 잠금 화면에 늘 보이는 실시간 알림으로 보여 달라고 한다. `brief`는 상태 표시줄에 적는 글이다. Android 16부터이고, 그 전의
/// Android는 이 값을 읽지 않아 보통 알림으로 보여 준다.
fn stand_out(env: &mut JNIEnv, builder: &JObject, brief: Option<&str>) -> JniResult<()> {
    const BRIEF: i32 = 36; // setShortCriticalText가 생긴 Android 16
    let version = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
    if let Some(brief) = brief.filter(|_| version >= BRIEF) {
        let brief = env.new_string(brief)?;
        let form = "(Ljava/lang/String;)Landroid/app/Notification$Builder;";
        env.call_method(builder, "setShortCriticalText", form, &[(&brief).into()])?;
    }
    // Notification.EXTRA_REQUEST_PROMOTED_ONGOING. 이것을 정하는 메서드는 Android 16의 첫 판에 없다.
    let extra = env.new_string("android.requestPromotedOngoing")?;
    let extras = env.call_method(builder, "getExtras", "()Landroid/os/Bundle;", &[])?.l()?;
    env.call_method(&extras, "putBoolean", "(Ljava/lang/String;Z)V", &[(&extra).into(), JValue::Bool(1)])?.v()
}

/// 마이크를 쓰는 서비스는 앱이 가려진 뒤에 시작할 수 없으므로, 들은 음성을 다 전사할 때까지 처음의 종류를 유지한다.
fn types(work: Work, paused: bool, current: i32) -> i32 {
    let microphone = work.listening || ((work.transcribing || paused) && current & MICROPHONE != 0);
    let data = work.receiving.is_some() || work.file.is_some() || !microphone;
    (if microphone { MICROPHONE } else { 0 }) | (if data { DATA_SYNC } else { 0 })
}

/// 녹음을 끝낼지 물을 때 진동을 한 번 낸다. 시스템의 알림 진동 설정을 따른다.
pub fn nudge() {
    /// 진동의 길이(ms)와 세기. 책상에 놓인 휴대폰도 알아차릴 만큼 길게 낸다.
    const LENGTH: i64 = 500;
    const DEFAULT: i32 = -1; // VibrationEffect.DEFAULT_AMPLITUDE
    const NOTIFICATION: i32 = 49; // VibrationAttributes.USAGE_NOTIFICATION
    let done = with_env(|env, context| {
        let manager = system_service(env, context, "vibrator_manager")?;
        let vibrator = env.call_method(&manager, "getDefaultVibrator", "()Landroid/os/Vibrator;", &[])?.l()?;
        let (class, form) = ("android/os/VibrationAttributes", "(I)Landroid/os/VibrationAttributes;");
        let attributes = env.call_static_method(class, "createForUsage", form, &[JValue::Int(NOTIFICATION)])?.l()?;
        let (class, form) = ("android/os/VibrationEffect", "(JI)Landroid/os/VibrationEffect;");
        let arguments = [JValue::Long(LENGTH), JValue::Int(DEFAULT)];
        let effect = env.call_static_method(class, "createOneShot", form, &arguments)?.l()?;
        let form = "(Landroid/os/VibrationEffect;Landroid/os/VibrationAttributes;)V";
        env.call_method(&vibrator, "vibrate", form, &[(&effect).into(), (&attributes).into()])?.v()
    });
    if let Err(e) = done {
        error!("Verbatim", "vibration: {e}");
    }
}

/// 앱을 보지 않는 동안 파일을 다 받았음을 알린다. 누르면 앱이 열린다.
pub fn tell_received(text: &str) {
    let told = with_env(|env, context| {
        make_channel(env, context)?;
        let open = intent(env, context, ACTIVITY, None)?;
        let open = pending(env, context, "getActivity", &open)?;
        let (title, channel) = (env.new_string(text)?, env.new_string(CHANNEL)?);
        let icon = resource(env, context, "drawable", "ic_notification")?;
        let signature = "(Landroid/content/Context;Ljava/lang/String;)V";
        let arguments = [context.into(), (&channel).into()];
        let builder = env.new_object("android/app/Notification$Builder", signature, &arguments)?;
        let mut set = |name: &str, form: &str, value: JValue| {
            env.call_method(&builder, name, format!("({form})Landroid/app/Notification$Builder;"), &[value]).map(drop)
        };
        set("setSmallIcon", "I", JValue::Int(icon))?;
        set("setContentTitle", "Ljava/lang/CharSequence;", (&title).into())?;
        set("setContentIntent", "Landroid/app/PendingIntent;", (&open).into())?;
        set("setAutoCancel", "Z", JValue::Bool(1))?;
        let notification = env.call_method(&builder, "build", "()Landroid/app/Notification;", &[])?.l()?;
        let manager = system_service(env, context, "notification")?;
        let arguments = [JValue::Int(RECEIVED_ID), (&notification).into()];
        env.call_method(&manager, "notify", "(ILandroid/app/Notification;)V", &arguments)?.v()
    });
    if let Err(e) = told {
        error!("Verbatim", "received notification: {e}");
    }
}

/// 이 앱의 activity나 서비스를 가리키는 intent.
pub(super) fn intent<'a>(
    env: &mut JNIEnv<'a>,
    context: &JObject,
    class: &str,
    action: Option<&str>,
) -> JniResult<JObject<'a>> {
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

fn make_channel(env: &mut JNIEnv, context: &JObject) -> JniResult<()> {
    // NotificationManager.IMPORTANCE_LOW. 소리와 진동 없이 보여 준다.
    const LOW: i32 = 2;
    let (id, name) = (env.new_string(CHANNEL)?, env.new_string(say::app::channel())?);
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
            PAUSE => {
                let mut keeper = KEEPER.lock().unwrap();
                (keeper.paused, keeper.lapsed) = (true, None);
                drop(keeper);
                controller.stop();
            }
            RESUME => {
                KEEPER.lock().unwrap().resuming = true;
                controller.act(Command::Start { resume: true });
            }
            FINISH => {
                KEEPER.lock().unwrap().paused = false;
                controller.stop();
            }
            GO_ON => {
                // 묻는 것을 보고 눌렀지만 그사이에 멈췄으면 이어서 듣는다.
                let mut keeper = KEEPER.lock().unwrap();
                keeper.resuming = keeper.paused;
                drop(keeper);
                controller.go_on();
            }
            CANCEL => controller.cancel_transfers(),
            STOP_FILE => controller.stop_import(),
            _ => {}
        }
    }
    let mut keeper = KEEPER.lock().unwrap();
    if keeper.running.is_none() {
        make_channel(env, service)?;
        let wake_lock = stay_awake(env, service)?;
        if keeper.work.listening {
            tick();
        }
        keeper.running = Some(Running { service: env.new_global_ref(service)?, types: 0, wake_lock, awake: true });
    }
    keeper.follow(env, service)
}

/// 시스템은 받기와 파일 받아쓰기를 하루에 6시간까지만 이어 가게 하고, 이 함수를 부른 뒤 몇 초 안에 끝내지 않으면 앱을 종료한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_WorkService_onTimeout")]
extern "system" fn on_timeout(_: JNIEnv, _: JObject, _: jint, _: jint) {
    if let Some(controller) = CONTROLLER.get() {
        controller.pause_transfers();
        controller.stop_import();
    }
    let work = KEEPER.lock().unwrap().work;
    set_work(Work { file: None, receiving: None, waiting: None, ..work });
}

#[unsafe(export_name = "Java_dev_verbatim_demo_WorkService_onDestroy")]
extern "system" fn on_destroy(mut env: JNIEnv, _: JObject) {
    // 앱이 멈췄으면 이미 비어 있다. 시스템이 끝냈을 때만 정리할 것이 남아 있다.
    let running = KEEPER.lock().unwrap().running.take();
    if let Some(running) = running.filter(|running| running.awake)
        && let Err(e) = env.call_method(&running.wake_lock, "release", "()V", &[])
    {
        error!("Verbatim", "foreground service: {}", describe(&mut env, e));
    }
}
