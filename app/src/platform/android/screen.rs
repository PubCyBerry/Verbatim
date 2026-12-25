//! WebView 없이 그리는 화면. activity의 수명, View, vsync를 [`Screen`]에 잇는다.
//!
//! 프로세스가 시작할 때 이 화면과 WebView의 화면 가운데 하나를 고르고 끝날 때까지 바꾸지 않는다. 이 화면을 골랐으면 tao와 wry를
//! 부르지 않는다.
//!
//! ```text
//! 제어부의 스레드   Event를 INBOX에 넣고 UI 스레드를 한 번 깨움
//! UI 스레드         vsync를 기다렸다가 모인 Event를 넣고, 바뀐 층만 다시 그린 뒤 프레임을 요청함
//! ```
//!
//! [`UI`]를 빌린 채로 시스템의 메서드를 부르지 않는다. 시스템이 그 안에서 다시 View를 부를 수 있다.

mod field;
mod measure;
mod selection;
mod stage;
mod text;

use std::{
    cell::RefCell,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex, Once, OnceLock,
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, SystemTime},
};

use jni::{
    JNIEnv,
    errors::{Error, Result as JniResult},
    objects::{GlobalRef, JObject, JValue},
    sys::{jboolean, jint, jobject},
};
use verbatim_core::{
    autotest::Extra,
    ipc::{Command, Event},
    keyboard::Setup,
    paint::Colors,
};
use verbatim_engine::error;
use verbatim_screen::{
    Calendar, Gesture, Local, Next, Order, Placed, ROOT, Role, Screen, Shape, Time, Touch, TouchKind,
};

use super::{
    APP, App, call_parent, describe, insets, keyboard, load_class, match_system_bars, read_extras,
    reader::{self, Check, Entry, Focus},
    system_service, to_text,
};
use crate::{CONTROLLER, controller, platform};
use measure::Measuring;
use stage::{Hand, Tools};

const VIEW: &str = "android/view/View";

/// 있으면 이 화면을 쓴다. 제어부가 설정을 읽기 전에 알아야 하므로 설정과 따로 둔다.
///
/// 내용은 이 화면을 열다가 끝난 횟수다. 열 때마다 하나를 더하고, 열린 것을 확인하면 비운다.
const CHOICE: &str = "new-screen";

/// 이만큼 이어서 열지 못하면 지금까지 쓰던 화면으로 돌아간다. 돌아가지 않으면 앱의 데이터를 지워야 앱을 쓸 수 있다.
const MOST_FAILURES: u32 = 2;

/// 처음 그린 뒤 이만큼 지나면 열린 것으로 본다.
const SETTLED_MS: u64 = 3_000;

/// 처음 보일 내용이 모일 때까지 기다리는 시간. 기다리지 않으면 빈 화면이 먼저 보인다.
const FIRST_WAIT: Duration = Duration::from_millis(50);

/// 이만큼 이어서 그리지 못하면 무엇이 바뀔 때까지 다시 그리지 않는다.
const MOST_RETRIES: u32 = 2;

/// activity가 없어진 뒤 프로세스를 끝낼 때까지의 시간. 바로 이어서 새 activity가 열릴 수 있다.
const LINGER_MS: u64 = 300;

static CHOSEN: OnceLock<bool> = OnceLock::new();
/// 이어서 열지 못해 이 화면을 쓰지 않기로 했는지 여부.
static GAVE_UP: AtomicBool = AtomicBool::new(false);
/// 이 프로세스에서 한 번이라도 제대로 그렸는지 여부.
static DRAWN: AtomicBool = AtomicBool::new(false);

/// 화면이 아직 받지 않은 것.
static INBOX: Mutex<Vec<Event>> = Mutex::new(Vec::new());
/// UI 스레드를 깨워 두었지만 아직 받아 가지 않았는지 여부.
static WOKEN: AtomicBool = AtomicBool::new(false);

/// 지금 열려 있는 activity.
static ACTIVITY: Mutex<Option<GlobalRef>> = Mutex::new(None);
/// 열려 있는 activity와 보이는 activity의 수. 새 activity가 시작한 뒤에 앞 activity의 `onStop`과 `onDestroy`가 올 수 있다.
static OPEN: AtomicI32 = AtomicI32::new(0);
static VISIBLE: AtomicI32 = AtomicI32::new(0);

/// 제어부가 처음 상태를 모두 보냈는지 여부.
static READY: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

thread_local! {
    /// activity를 다시 만들어도 보던 곳이 남도록 프로세스에 하나만 둔다.
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    /// activity가 모두 없어진 뒤에 남겨 둔 화면. View와 그려 둔 것은 activity를 잡고 있으므로 함께 남기지 않는다.
    static LEFT: RefCell<Option<Screen>> = const { RefCell::new(None) };
}

struct Ui {
    screen: Screen,
    tools: Tools,
    shape: Shape,
    view: GlobalRef,
    choreographer: GlobalRef,
    /// vsync에 불리는 것.
    tick: GlobalRef,
    /// 정한 시각에 불리는 것. `View.removeCallbacks`는 Choreographer에 등록한 것까지 지우므로 `tick`과 나눈다. 같은 것을 쓰면 시각을
    /// 고칠 때 기다리던 vsync가 없어져 화면이 멈춘다.
    alarm: GlobalRef,
    /// vsync를 기다리는 중인지 여부.
    waiting: bool,
    /// 처음 그린 것을 시스템에 알렸는지 여부.
    reported: bool,
    /// 화면 낭독기에 항목을 알리는 객체와, 마지막으로 알린 항목.
    nodes: GlobalRef,
    entries: Vec<Entry>,
    /// 마지막으로 알린 페이지나 창의 이름.
    title: String,
    focus: Focus,
    /// 시스템이 View를 그린 적이 있는지 여부.
    placed: bool,
    /// 이어서 그리지 못한 프레임의 수.
    failures: u32,
    /// 다른 스레드에 맡긴 글의 폭.
    measuring: Measuring,
}

impl Ui {
    /// 재거나 그리다가 예외가 났다. 재지 못한 글의 폭은 0으로 남아 있으므로 모두 다시 재고 그리게 한다.
    fn start_over(&mut self, env: &mut JNIEnv, name: &str, error: Error) -> JniResult<()> {
        // 예외가 난 채로는 JNI를 부를 수 없다.
        error!("Verbatim", "{name}: {}", describe(env, error));
        self.tools.forget(env)?;
        self.screen.resize(self.shape, clock());
        Ok(())
    }
}

/// 이 화면을 쓰는 프로세스인지 여부. 처음 부를 때 정한다.
pub fn chosen(env: &mut JNIEnv, activity: &JObject) -> bool {
    *CHOSEN.get_or_init(|| match folder(env, activity) {
        Ok(files) => try_open(&files.join(CHOICE)),
        Err(e) => {
            error!("Verbatim", "screen: {}", describe(env, e));
            false
        }
    })
}

/// 이 화면을 열어도 되는지 정하고, 여는 중임을 적는다.
fn try_open(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else { return false };
    let failures = text.trim().parse().unwrap_or(0);
    let marked = if failures < MOST_FAILURES {
        fs::write(path, (failures + 1).to_string()).map(|()| true)
    } else {
        error!("Verbatim", "the new screen failed to open {failures} times, going back to the WebView");
        GAVE_UP.store(true, Ordering::SeqCst);
        fs::remove_file(path).map(|()| false)
    };
    let open = marked.unwrap_or_else(|e| {
        error!("Verbatim", "{}: {e}", path.display());
        false
    });
    // 음성 키보드가 먼저 시작했으면 제어부는 지우기 전의 값을 읽었다.
    if let Some(controller) = CONTROLLER.get().filter(|_| !open) {
        controller.view.update(|s| s.new_screen = false);
    }
    open
}

/// 화면이 제대로 열렸다. 그린 적이 없으면 아무것도 하지 않는다.
fn settle() {
    static SETTLED: Once = Once::new();
    if DRAWN.load(Ordering::SeqCst) {
        SETTLED.call_once(|| {
            let path = platform::dirs().files.join(CHOICE);
            // 그사이에 이 화면을 끄기로 했으면 파일이 없다.
            if path.exists()
                && let Err(e) = fs::write(&path, [])
            {
                error!("Verbatim", "{}: {e}", path.display());
            }
        });
    }
}

/// 다음 시작부터 이 화면을 쓰는지 여부.
pub fn wanted(files: &Path) -> bool {
    files.join(CHOICE).exists()
}

/// 이미 고른 것. activity가 열린 적이 없으면 `false`다.
pub fn active() -> bool {
    CHOSEN.get() == Some(&true)
}

/// 앱 내부 저장소. 제어부가 없어도 읽을 수 있다.
fn folder(env: &mut JNIEnv, context: &JObject) -> JniResult<PathBuf> {
    let folder = env.call_method(context, "getFilesDir", "()Ljava/io/File;", &[])?.l()?;
    Ok(to_text(env, &folder)?.into())
}

/// 자동 시험의 `newScreen`으로 다음 시작부터 쓸 화면을 고른다.
pub fn read_choice(env: &mut JNIEnv, activity: &JObject, intent: &JObject) -> JniResult<()> {
    // 방금 포기했으면 이 화면을 열려던 intent가 다시 켜지 않게 한다.
    let gave_up = GAVE_UP.swap(false, Ordering::SeqCst);
    if let Some(Extra::Bool(on)) = read_extras(env, intent)?.get("newScreen")
        && !(*on && gave_up)
        && let Err(e) = choose(&folder(env, activity)?, *on)
    {
        error!("Verbatim", "newScreen: {e}");
    }
    Ok(())
}

/// 다음 시작부터 이 화면을 쓸지 정한다.
pub fn choose(files: &Path, on: bool) -> io::Result<()> {
    let path = files.join(CHOICE);
    match (on, path.exists()) {
        // 이미 쓰고 있으면 열지 못한 횟수를 지우지 않는다.
        (true, true) | (false, false) => Ok(()),
        (true, false) => fs::write(path, []),
        (false, true) => fs::remove_file(path),
    }
}

/// UI 스레드에서 실행한다. activity가 없으면 실행하지 않는다.
pub fn on_ui_thread(run: impl FnOnce(&mut JNIEnv, &JObject) -> JniResult<()> + Send + 'static) {
    keyboard::post(0, move |env| {
        let activity = ACTIVITY.lock().unwrap().clone();
        activity.map_or(Ok(()), |activity| run(env, activity.as_obj()))
    });
}

/// 부팅 뒤의 시각. `System.nanoTime()`과 같은 시계다.
fn clock() -> Time {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: now는 쓸 수 있는 변수다.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

struct SystemCalendar;

impl Calendar for SystemCalendar {
    fn now(&self) -> u64 {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |past| past.as_millis() as u64)
    }

    fn local(&self, epoch_ms: u64) -> Local {
        let seconds = (epoch_ms / 1000) as libc::time_t;
        // SAFETY: 모든 필드가 0이어도 되는 구조체이고, localtime_r은 넘긴 두 변수만 읽고 쓴다.
        let time = unsafe {
            let mut time: libc::tm = std::mem::zeroed();
            libc::localtime_r(&seconds, &mut time);
            time
        };
        Local {
            year: time.tm_year + 1900,
            month: time.tm_mon as u32 + 1,
            day: time.tm_mday as u32,
            hour: time.tm_hour as u32,
            minute: time.tm_min as u32,
            days: (seconds as i64 + time.tm_gmtoff as i64).div_euclid(86_400),
        }
    }
}

fn check(env: &mut JNIEnv, name: &str, result: JniResult<()>) {
    if let Err(e) = result {
        error!("Verbatim", "{name}: {}", describe(env, e));
    }
}

/// 화면이 있으면 `run`을 실행한다.
fn with_ui<T>(run: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|ui| match ui.try_borrow_mut() {
        Ok(mut ui) => ui.as_mut().map(run),
        Err(_) => {
            error!("Verbatim", "screen: called while busy");
            None
        }
    })
}

// activity.rs의 같은 이름의 함수가 부모의 동작을 한 뒤에 부른다.

/// `again`이면 설정이 바뀌어 다시 만든 activity다.
pub fn on_create(env: &mut JNIEnv, activity: &JObject, again: bool) {
    let opened = open(env, activity, again);
    check(env, "onCreate", opened);
}

fn open(env: &mut JNIEnv, activity: &JObject, again: bool) -> JniResult<()> {
    if APP.get().is_none() {
        let context = env.call_method(activity, "getApplicationContext", "()Landroid/content/Context;", &[])?.l()?;
        let _ = APP.set(App { vm: env.get_java_vm()?, context: env.new_global_ref(context)? });
    }
    keyboard::prepare_main(env, activity)?;
    OPEN.fetch_add(1, Ordering::SeqCst);
    *ACTIVITY.lock().unwrap() = Some(env.new_global_ref(activity)?);

    let intent = env.call_method(activity, "getIntent", "()Landroid/content/Intent;", &[])?.l()?;
    let extras = read_extras(env, &intent)?;
    static FIRST: Once = Once::new();
    let first = !FIRST.is_completed();
    FIRST.call_once(|| {
        thread::spawn(|| {
            let controller = controller();
            controller.view.attach(Box::new(receive));
            share_visible();
            *READY.0.lock().unwrap() = true;
            READY.1.notify_all();
            controller.refresh_keyboard();
        });
    });
    if !first && let Some(controller) = CONTROLLER.get() {
        // 켜 둔 화면은 앞 activity의 창에만 적용된다.
        platform::keep_screen_on(controller.view.read(|s| s.needs_screen()));
    }
    if !again {
        thread::spawn(move || controller().run_autotest(&extras));
    }
    let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    // 세 버튼 내비게이션에서 시스템이 막대에 까는 반투명한 면을 없앤다.
    env.call_method(&window, "setNavigationBarContrastEnforced", "(Z)V", &[JValue::Bool(0)])?;

    let class = load_class(env, activity, "dev.verbatim.demo.ScreenView")?;
    let view = env.new_object(class, "(Landroid/content/Context;)V", &[activity.into()])?;
    let class = load_class(env, activity, "dev.verbatim.demo.ScreenTick")?;
    let (tick, alarm) = (env.new_object(&class, "()V", &[])?, env.new_object(&class, "()V", &[])?);
    let form = "()Landroid/view/Choreographer;";
    let choreographer = env.call_static_method("android/view/Choreographer", "getInstance", form, &[])?.l()?;
    let class = load_class(env, activity, "dev.verbatim.demo.ScreenNodes")?;
    let nodes = env.new_object(class, "()V", &[])?;
    listen(env, activity, &nodes)?;
    // View.IMPORTANT_FOR_ACCESSIBILITY_YES
    call(env, &view, "setImportantForAccessibility", "(I)V", &[JValue::Int(1)])?;
    let (view, tick, alarm) = (env.new_global_ref(view)?, env.new_global_ref(tick)?, env.new_global_ref(alarm)?);
    let nodes = env.new_global_ref(nodes)?;
    let choreographer = env.new_global_ref(choreographer)?;
    let last = UI.take();
    let ui = match last {
        Some(last) => Ui { view: view.clone(), choreographer, tick, alarm, nodes, waiting: false, ..last },
        None => {
            let shape = Shape {
                width: 0.0,
                height: 0.0,
                density: 1.0,
                insets: [0.0; 4],
                typing: false,
                dark: false,
                reduced: false,
            };
            let screen = LEFT.take().unwrap_or_else(|| Screen::new(Box::new(SystemCalendar), shape));
            let (tools, view) = (Tools::new(env)?, view.clone());
            Ui {
                screen,
                tools,
                shape,
                view,
                choreographer,
                tick,
                alarm,
                waiting: false,
                reported: false,
                placed: false,
                failures: 0,
                measuring: Measuring::default(),
                nodes,
                entries: Vec::new(),
                title: String::new(),
                focus: Focus::default(),
            }
        }
    };
    UI.set(Some(ui));
    if !first {
        // 앞 View에서 손가락을 뗀 것은 받지 않으므로 여기서 끝낸다. 마이크를 누르고 있었으면 듣기를 멈추는 일이 나온다.
        with_ui(|ui| ui.screen.cancel_touch(clock()));
        follow(env)?;
        // 새 View는 막대가 가리는 폭과 크기를 다시 받는다.
        wait_vsync(env)?;
    }
    let frame = env.new_object("android/widget/FrameLayout", "(Landroid/content/Context;)V", &[activity.into()])?;
    put_in(env, &frame, &view, -1)?;
    call(env, activity, "setContentView", "(Landroid/view/View;)V", &[(&frame).into()])?;
    // 막대의 색을 정하려면 창에 내용이 있어야 한다.
    configure(env, activity)?;
    selection::open(env, activity, &frame)?;
    field::open(env, activity, &frame)
}

fn call(env: &mut JNIEnv, object: &JObject, name: &str, form: &str, arguments: &[JValue]) -> JniResult<()> {
    env.call_method(object, name, form, arguments).map(drop)
}

/// `frame`의 `index`번째에 넣는다. -1이면 맨 뒤이고, 뒤에 있는 것이 위에 보인다.
fn put_in(env: &mut JNIEnv, frame: &JObject, view: &JObject, index: i32) -> JniResult<()> {
    call(env, frame, "addView", "(Landroid/view/View;I)V", &[view.into(), JValue::Int(index)])
}

fn set_shown(env: &mut JNIEnv, view: &JObject, on: bool) -> JniResult<()> {
    // View.VISIBLE, GONE
    call(env, view, "setVisibility", "(I)V", &[JValue::Int(if on { 0 } else { 8 })])
}

/// [`put_in`]으로 넣은 것의 크기를 정한다.
fn resize(env: &mut JNIEnv, view: &JObject, (width, height): (i32, i32)) -> JniResult<()> {
    const PARAMS: &str = "android/widget/FrameLayout$LayoutParams";
    let size = env.new_object(PARAMS, "(II)V", &[JValue::Int(width), JValue::Int(height)])?;
    call(env, view, "setLayoutParams", "(Landroid/view/ViewGroup$LayoutParams;)V", &[(&size).into()])
}

fn colors() -> Colors {
    if with_ui(|ui| ui.shape.dark) == Some(true) { Colors::DARK } else { Colors::LIGHT }
}

/// 화면이 보이는지를 제어부에 넘긴다. 넘기는 사이에 UI 스레드가 새 값을 넘겼으면 이전 값으로 덮어썼을 수 있으므로 다시 넘긴다.
fn share_visible() {
    loop {
        let visible = VISIBLE.load(Ordering::SeqCst) > 0;
        controller().set_visible(visible);
        if (VISIBLE.load(Ordering::SeqCst) > 0) == visible {
            break;
        }
    }
}

pub fn on_start(env: &mut JNIEnv) {
    if VISIBLE.fetch_add(1, Ordering::SeqCst) == 0 {
        show(true);
    }
    // 가려진 동안 시스템의 설정에서 바꿨을 수 있다. 바뀌어도 시스템이 알리지 않는다.
    let done = reduced(env).and_then(|reduced| reshape(env, |shape| Shape { reduced, ..shape }));
    check(env, "onStart", done);
    let ready = READY.0.lock().unwrap();
    drop(READY.1.wait_timeout_while(ready, FIRST_WAIT, |ready| !*ready).unwrap());
}

pub fn on_stop() {
    settle();
    if VISIBLE.fetch_sub(1, Ordering::SeqCst) == 1 {
        show(false);
    }
}

fn show(visible: bool) {
    if let Some(controller) = CONTROLLER.get() {
        controller.set_visible(visible);
    }
}

pub fn on_resume() {
    if let Some(controller) = CONTROLLER.get() {
        controller.on_resumed();
    }
}

/// 시스템의 창에서 키보드를 켜거나 고르고 돌아왔을 수 있다.
pub fn on_focus(focused: bool) {
    if let Some(controller) = CONTROLLER.get().filter(|_| focused) {
        controller.refresh_keyboard();
    }
}

/// 닫거나 돌아갈 것이 없으면 `false`.
pub fn on_back(env: &mut JNIEnv) -> bool {
    let went = with_ui(|ui| ui.screen.back(clock())).unwrap_or(false);
    let done = follow(env).and_then(|()| wait_vsync(env));
    check(env, "onBackInvoked", done);
    went
}

pub fn on_destroy(env: &mut JNIEnv, activity: &JObject) {
    let blank = !DRAWN.load(Ordering::SeqCst);
    let ended = ended(env, activity).unwrap_or_else(|e| {
        error!("Verbatim", "onDestroy: {}", describe(env, e));
        false
    });
    if ended {
        // 하던 일이 남았거나 음성 키보드를 쓰면 남겨 둔다. 끝내지 않으면 모델의 메모리가 오래 남는다. 한 번도 그리지 못했으면 음성
        // 키보드를 쓰더라도 끝낸다. 프로세스가 남으면 다시 열어도 같은 화면이라 열지 못한 횟수가 늘지 않는다.
        keyboard::post(LINGER_MS, move |_| {
            let used = CONTROLLER.get().is_some_and(|controller| controller.in_use());
            let kept = !blank && platform::keyboard_setup() == Setup::Chosen;
            if OPEN.load(Ordering::SeqCst) == 0 && !used && !kept {
                super::exit();
            }
            Ok(())
        });
    }
}

/// 마지막 activity가 다시 만들어지지 않고 없어졌는지 여부.
fn ended(env: &mut JNIEnv, activity: &JObject) -> JniResult<bool> {
    let open = OPEN.fetch_sub(1, Ordering::SeqCst) - 1;
    {
        let mut kept = ACTIVITY.lock().unwrap();
        if let Some(last) = &*kept
            && env.is_same_object(last, activity)?
        {
            *kept = None;
        }
    }
    if open == 0 {
        let ui = UI.take();
        LEFT.set(ui.map(|ui| ui.screen));
        field::release();
        selection::release();
    }
    let finishing = env.call_method(activity, "isFinishing", "()Z", &[])?.z()?;
    let changing = env.call_method(activity, "isChangingConfigurations", "()Z", &[])?.z()?;
    Ok(open == 0 && finishing && !changing)
}

/// 제어부가 보낸 것을 받는다. 상태를 잡은 채로 불리므로 여기서 화면이나 제어부를 부르지 않는다.
fn receive(event: Event) {
    INBOX.lock().unwrap().push(event);
    wake();
}

/// UI 스레드가 다음 vsync에 모인 것을 받아 가게 한다. 아무 스레드에서나 부른다.
fn wake() {
    if !WOKEN.swap(true, Ordering::SeqCst) {
        keyboard::post(0, |env| {
            WOKEN.store(false, Ordering::SeqCst);
            wait_vsync(env)
        });
    }
}

/// 다음 vsync에 [`step`]을 부르게 한다. 가려져 있으면 다시 보일 때 시스템이 View를 새로 그린다.
fn wait_vsync(env: &mut JNIEnv) -> JniResult<()> {
    let wanted = with_ui(|ui| {
        let wanted = !ui.waiting && VISIBLE.load(Ordering::SeqCst) > 0;
        ui.waiting |= wanted;
        wanted.then(|| (ui.choreographer.clone(), ui.tick.clone()))
    });
    if let Some((choreographer, tick)) = wanted.flatten() {
        let form = "(Landroid/view/Choreographer$VsyncCallback;)V";
        let posted = env.call_method(&choreographer, "postVsyncCallback", form, &[tick.as_obj().into()]);
        if posted.is_err() {
            // 오지 않을 vsync를 기다리면 화면이 멈춘다.
            with_ui(|ui| ui.waiting = false);
        }
        posted?;
    }
    Ok(())
}

/// 모인 것을 화면에 넣고 `now`의 모습을 그린다. 다음에 그릴 때와 제대로 그렸는지를 돌려준다. View가 아직 놓이지 않았으면 아무것도
/// 하지 않는다.
fn draw(env: &mut JNIEnv, now: Time) -> JniResult<Option<(Next, bool)>> {
    let drawn = with_ui(|ui| {
        if ui.shape.width <= 0.0 || ui.shape.height <= 0.0 {
            return Ok(None);
        }
        for widths in ui.measuring.take(&ui.tools.fonts) {
            ui.screen.measured(widths, now);
        }
        for event in std::mem::take(&mut *INBOX.lock().unwrap()) {
            ui.screen.apply(event, now);
        }
        let mut hand = Hand::new(env, &mut ui.tools);
        let next = ui.screen.frame(now, &mut hand);
        if let Err(e) = hand.finish() {
            ui.start_over(env, "frame", e)?;
            ui.failures += 1;
            return Ok(Some((if ui.failures <= MOST_RETRIES { Next::Vsync } else { Next::Rest }, false)));
        }
        ui.failures = 0;
        DRAWN.store(true, Ordering::SeqCst);
        Ok(Some((next, true)))
    });
    drawn.unwrap_or(Ok(None))
}

/// 프레임 하나.
fn step(env: &mut JNIEnv, now: Time) -> JniResult<()> {
    let Some((next, drawn)) = draw(env, now)? else { return Ok(()) };
    // 그리지 못했으면 화면에 앞의 모습을 남긴다.
    if drawn {
        present(env)?;
        report();
    }
    schedule(env, next)?;
    follow(env)?;
    read(env)
}

/// 처음 제대로 그린 것이 화면에 놓였으면 시스템에 알린다. 시스템은 앱을 연 때부터 걸린 시간을 logcat에 남긴다.
fn report() {
    let ready = |ui: &mut Ui| ui.placed && DRAWN.load(Ordering::SeqCst) && !std::mem::replace(&mut ui.reported, true);
    if with_ui(ready) == Some(true) {
        on_ui_thread(|env, activity| env.call_method(activity, "reportFullyDrawn", "()V", &[]).map(drop));
        keyboard::post(SETTLED_MS, |_| {
            settle();
            Ok(())
        });
    }
}

/// 그려 둔 층이 바뀌었음을 알린다. View를 무효로 만들지 않으므로 `onDraw`는 불리지 않고, 바뀐 범위만 다시 그린다.
fn present(env: &mut JNIEnv) -> JniResult<()> {
    let Some(view) = with_ui(|ui| ui.view.clone()) else { return Ok(()) };
    let parent = env.call_method(&view, "getParent", "()Landroid/view/ViewParent;", &[])?.l()?;
    if parent.is_null() {
        return Ok(());
    }
    let form = "(Landroid/view/View;Landroid/view/View;)V";
    env.call_method(&parent, "onDescendantInvalidated", form, &[view.as_obj().into(), view.as_obj().into()])?.v()
}

fn schedule(env: &mut JNIEnv, next: Next) -> JniResult<()> {
    match next {
        Next::Vsync => wait_vsync(env),
        Next::At(time) => {
            let Some((view, alarm)) = with_ui(|ui| (ui.view.clone(), ui.alarm.clone())) else { return Ok(()) };
            let form = "(Ljava/lang/Runnable;)Z";
            env.call_method(&view, "removeCallbacks", form, &[alarm.as_obj().into()])?;
            let later = time.saturating_sub(clock()).as_millis() as i64;
            let arguments = [alarm.as_obj().into(), JValue::Long(later)];
            env.call_method(&view, "postDelayed", "(Ljava/lang/Runnable;J)Z", &arguments).map(drop)
        }
        Next::Rest => Ok(()),
    }
}

/// 화면이 시킨 일을 하고, 달라진 화면을 그리게 한다.
fn follow(env: &mut JNIEnv) -> JniResult<()> {
    let orders = with_ui(|ui| ui.screen.take_orders()).unwrap_or_default();
    if orders.is_empty() {
        return Ok(());
    }
    for order in orders {
        match order {
            Order::Ask(command) => ask(command),
            Order::Measure(texts) => {
                with_ui(|ui| ui.measuring.ask(texts, &ui.tools.fonts));
            }
            Order::Copy(text) => copy(env, &text)?,
            Order::Feel(haptic) => platform::feel(haptic),
            Order::Leave => platform::leave(),
            Order::Edit(field) => field::apply(env, field)?,
            Order::Select(selection) => selection::apply(env, selection)?,
            Order::SlideSelection(by) => selection::slide(env, by)?,
        }
    }
    wait_vsync(env)
}

/// 제어부에 시킨다. 파일을 읽거나 다른 스레드를 기다릴 수 있어 UI 스레드에서 하지 않는다. 시킨 순서는 바뀌지 않는다.
fn ask(command: Command) {
    static ASKS: OnceLock<mpsc::Sender<Command>> = OnceLock::new();
    let asks = ASKS.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        let work = move || receiver.into_iter().for_each(|command| controller().act(command));
        let spawned = thread::Builder::new().name("verbatim-asks".to_owned()).spawn(work);
        spawned.expect("a thread can be started");
        sender
    });
    asks.send(command).expect("the thread runs until the process ends");
}

fn copy(env: &mut JNIEnv, text: &str) -> JniResult<()> {
    let Some(view) = with_ui(|ui| ui.view.clone()) else { return Ok(()) };
    let context = env.call_method(&view, "getContext", "()Landroid/content/Context;", &[])?.l()?;
    let clipboard = system_service(env, &context, "clipboard")?;
    let (label, text) = (env.new_string("Verbatim")?, env.new_string(text)?);
    let form = "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;";
    let arguments = [(&label).into(), (&text).into()];
    let clip = env.call_static_method("android/content/ClipData", "newPlainText", form, &arguments)?.l()?;
    env.call_method(&clipboard, "setPrimaryClip", "(Landroid/content/ClipData;)V", &[(&clip).into()])?.v()
}

/// 시스템에서 움직임을 없앴는지 여부.
fn reduced(env: &mut JNIEnv) -> JniResult<bool> {
    Ok(!env.call_static_method("android/animation/ValueAnimator", "areAnimatorsEnabled", "()Z", &[])?.z()?)
}

/// 시스템의 설정에서 화면의 모드, 글자의 크기, 움직임을 줄이는지를 다시 읽는다.
fn configure(env: &mut JNIEnv, activity: &JObject) -> JniResult<()> {
    // Configuration.UI_MODE_NIGHT_MASK, UI_MODE_NIGHT_YES
    const NIGHT_MASK: i32 = 0x30;
    const NIGHT: i32 = 0x20;
    let resources = env.call_method(activity, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let form = "()Landroid/content/res/Configuration;";
    let configuration = env.call_method(&resources, "getConfiguration", form, &[])?.l()?;
    let dark = env.get_field(&configuration, "uiMode", "I")?.i()? & NIGHT_MASK == NIGHT;
    let display = env.call_method(&resources, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?.l()?;
    let density = env.get_field(&display, "density", "F")?.f()?;
    let reduced = reduced(env)?;
    with_ui(|ui| {
        ui.tools.fonts.refresh(env, activity)?;
        ui.tools.set_density(density);
        ui.shape = Shape { density, dark, reduced, ..ui.shape };
        ui.screen.resize(ui.shape, clock());
        JniResult::Ok(())
    })
    .unwrap_or(Ok(()))?;

    // 화면을 돌리거나 창의 크기를 바꾸는 동안 View의 밖으로 보이는 색이다.
    let canvas = if dark { Colors::DARK } else { Colors::LIGHT }.canvas;
    let color = JValue::Int(canvas.0 as i32);
    let drawable = env.new_object("android/graphics/drawable/ColorDrawable", "(I)V", &[color])?;
    let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    let form = "(Landroid/graphics/drawable/Drawable;)V";
    env.call_method(&window, "setBackgroundDrawable", form, &[(&drawable).into()])?;
    match_system_bars(env, activity)?;
    field::restyle(env)
}

/// `object`가 지금 화면의 `part`인지 여부. 앱을 잇따라 열면 새 activity가 보인 뒤에도 앞 activity의 View와 vsync가 잠깐 불린다. 그것을
/// 받으면 새 화면의 크기가 바뀌거나 한 프레임을 두 번 그린다.
fn is_current(env: &mut JNIEnv, object: &JObject, part: impl FnOnce(&Ui) -> GlobalRef) -> bool {
    with_ui(|ui| part(ui)).is_some_and(|part| env.is_same_object(object, &part).unwrap_or(false))
}

fn is_shown(env: &mut JNIEnv, view: &JObject) -> bool {
    is_current(env, view, |ui| ui.view.clone())
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenView_onConfigurationChanged")]
extern "system" fn on_configuration(mut env: JNIEnv, view: JObject, new: JObject) {
    let form = "(Landroid/content/res/Configuration;)V";
    let done = call_parent(&mut env, &view, VIEW, "onConfigurationChanged", form, &[(&new).into()]).map(drop);
    let activity = if is_shown(&mut env, &view) { ACTIVITY.lock().unwrap().clone() } else { None };
    let done = done.and_then(|()| activity.map_or(Ok(()), |activity| configure(&mut env, activity.as_obj())));
    let done = done.and_then(|()| wait_vsync(&mut env));
    check(&mut env, "onConfigurationChanged", done);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenView_onSizeChanged")]
extern "system" fn on_size(mut env: JNIEnv, view: JObject, width: jint, height: jint, _: jint, _: jint) {
    if !is_shown(&mut env, &view) {
        return;
    }
    let done = reshape(&mut env, |shape| Shape { width: width as f32, height: height as f32, ..shape });
    check(&mut env, "onSizeChanged", done);
}

fn reshape(env: &mut JNIEnv, change: impl FnOnce(Shape) -> Shape) -> JniResult<()> {
    let changed = with_ui(|ui| {
        let shape = change(ui.shape);
        let changed = shape != ui.shape;
        if changed {
            ui.shape = shape;
            ui.screen.resize(shape, clock());
        }
        changed
    });
    if changed == Some(true) { wait_vsync(env) } else { Ok(()) }
}

/// 막대와 화면 키보드가 가리는 폭. 남은 것이 없다고 돌려준다.
#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenView_onApplyWindowInsets")]
extern "system" fn on_insets(mut env: JNIEnv, view: JObject, insets: JObject) -> jobject {
    if !is_shown(&mut env, &view) {
        return insets.into_raw();
    }
    let consumed = insets::edges(&mut env, &insets).and_then(|(edges, keyboard)| {
        reshape(&mut env, |shape| {
            let mut edges = edges.map(|px| px as f32);
            // 키보드의 높이에는 그 아래에 있는 내비게이션 막대가 들어 있다.
            let typing = keyboard as f32 > edges[2];
            if typing {
                edges[2] = keyboard as f32;
            }
            Shape { insets: edges, typing, ..shape }
        })?;
        insets::consumed(&mut env)
    });
    match consumed {
        Ok(consumed) => consumed.into_raw(),
        Err(e) => {
            error!("Verbatim", "onApplyWindowInsets: {}", describe(&mut env, e));
            insets.into_raw()
        }
    }
}

/// 시스템이 View를 새로 그린다. 가려진 동안 층의 내용이 지워졌으면 여기서 다시 그린다.
#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenView_onDraw")]
extern "system" fn on_draw(mut env: JNIEnv, view: JObject, canvas: JObject) {
    if !is_shown(&mut env, &view) {
        return;
    }
    let done = show_on(&mut env, &canvas);
    check(&mut env, "onDraw", done);
}

fn show_on(env: &mut JNIEnv, canvas: &JObject) -> JniResult<()> {
    let holds = with_ui(|ui| ui.tools.holds(env, ROOT)).unwrap_or(Ok(true))?;
    let next = if holds { None } else { draw(env, clock())? };
    let shown = with_ui(|ui| {
        ui.placed = true;
        ui.tools.show(env, canvas)
    });
    shown.unwrap_or(Ok(()))?;
    report();
    if let Some((next, _)) = next {
        schedule(env, next)?;
    }
    follow(env)?;
    // 시스템에 그리는 도중에 알리지 않는다.
    keyboard::post(0, read);
    Ok(())
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenView_onTouchEvent")]
extern "system" fn on_touch(mut env: JNIEnv, view: JObject, event: JObject) -> jboolean {
    if !is_shown(&mut env, &view) {
        return 1;
    }
    let done = touch(&mut env, &event);
    check(&mut env, "onTouchEvent", done);
    1
}

fn touch(env: &mut JNIEnv, event: &JObject) -> JniResult<()> {
    let index = env.call_method(event, "getActionIndex", "()I", &[])?.i()?;
    let count = env.call_method(event, "getPointerCount", "()I", &[])?.i()?;
    // 움직임은 모든 손가락의 것이 한 번에 오고, 취소는 첫 손가락의 것으로 넘긴다.
    let (kind, fingers) = match env.call_method(event, "getActionMasked", "()I", &[])?.i()? {
        // ACTION_DOWN, ACTION_POINTER_DOWN
        0 | 5 => (TouchKind::Down, index..index + 1),
        // ACTION_UP, ACTION_POINTER_UP
        1 | 6 => (TouchKind::Up, index..index + 1),
        2 => (TouchKind::Move, 0..count),
        3 => (TouchKind::Cancel, 0..1),
        _ => return Ok(()),
    };
    if kind == TouchKind::Move {
        // 한 프레임 사이에 움직인 것은 마지막 이벤트에 묶여 온다. 빼면 던지는 속도가 어긋난다.
        for past in 0..env.call_method(event, "getHistorySize", "()I", &[])?.i()? {
            let form = "(I)J";
            let at = env.call_method(event, "getHistoricalEventTime", form, &[JValue::Int(past)])?.j()?;
            for finger in 0..count {
                let which = [JValue::Int(finger), JValue::Int(past)];
                let pointer = env.call_method(event, "getPointerId", "(I)I", &which[..1])?.i()?;
                let x = env.call_method(event, "getHistoricalX", "(II)F", &which)?.f()?;
                let y = env.call_method(event, "getHistoricalY", "(II)F", &which)?.f()?;
                let at = Duration::from_millis(at as u64);
                with_ui(|ui| ui.screen.touch(Touch { kind, pointer, x, y, at }));
            }
        }
    }
    let at = Duration::from_millis(env.call_method(event, "getEventTime", "()J", &[])?.j()? as u64);
    for finger in fingers {
        let finger = [JValue::Int(finger)];
        let pointer = env.call_method(event, "getPointerId", "(I)I", &finger)?.i()?;
        let x = env.call_method(event, "getX", "(I)F", &finger)?.f()?;
        let y = env.call_method(event, "getY", "(I)F", &finger)?.f()?;
        with_ui(|ui| ui.screen.touch(Touch { kind, pointer, x, y, at }));
    }
    follow(env)?;
    wait_vsync(env)
}

/// 정한 시각이 되었다.
#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenTick_run")]
extern "system" fn on_time(mut env: JNIEnv, _: JObject) {
    let done = wait_vsync(&mut env);
    check(&mut env, "run", done);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenTick_onVsync")]
extern "system" fn on_vsync(mut env: JNIEnv, tick: JObject, data: JObject) {
    if !is_current(&mut env, &tick, |ui| ui.tick.clone()) {
        return;
    }
    with_ui(|ui| ui.waiting = false);
    let done = shown_at(&mut env, &data).and_then(|now| step(&mut env, now));
    check(&mut env, "onVsync", done);
}

/// 이 프레임이 화면에 나올 시각.
fn shown_at(env: &mut JNIEnv, data: &JObject) -> JniResult<Time> {
    let form = "()Landroid/view/Choreographer$FrameTimeline;";
    let line = env.call_method(data, "getPreferredFrameTimeline", form, &[])?.l()?;
    let at = env.call_method(&line, "getExpectedPresentationTimeNanos", "()J", &[])?.j()?;
    Ok(Duration::from_nanos(at.max(0) as u64))
}

// 화면 낭독기 --------------------------------------------------------------

fn entry(placed: &Placed) -> Entry {
    let Placed { key, rect, node, clicks, holds } = placed;
    let class = match node.role {
        Role::Text | Role::Heading => "android.widget.TextView",
        Role::Button | Role::Tab | Role::Link => "android.widget.Button",
        Role::Switch => "android.widget.Switch",
        Role::Radio => "android.widget.RadioButton",
        Role::Field => "android.widget.EditText",
        Role::Slider => "android.widget.SeekBar",
        Role::Progress => "android.widget.ProgressBar",
    };
    let check = match (node.on, node.role) {
        (None, _) => Check::None,
        (Some(on), Role::Tab) => Check::Selected(on),
        (Some(on), _) => Check::Checked(on),
    };
    Entry {
        class,
        is_text: matches!(node.role, Role::Text | Role::Heading),
        value: node.value.clone(),
        check,
        heading: node.role == Role::Heading,
        enabled: node.enabled,
        clicks: *clicks,
        holds: *holds,
        range: node.range,
        live: node.live,
        ..Entry::button(*key, *rect, node.name.clone())
    }
}

/// 화면 낭독기처럼 화면을 읽는 서비스가 켜져 있는지 여부. 켜고 끌 때 시스템이 알린다.
static HEARD: AtomicBool = AtomicBool::new(false);

/// 켜고 끄는 것을 앞으로 알리게 한다. 처음 부를 때만 등록한다.
fn listen(env: &mut JNIEnv, activity: &JObject, nodes: &JObject) -> JniResult<()> {
    static LISTENING: AtomicBool = AtomicBool::new(false);
    HEARD.store(reader::reads_aloud(env, activity)?, Ordering::SeqCst);
    if LISTENING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let manager = system_service(env, activity, "accessibility")?;
    let form = "(Landroid/view/accessibility/AccessibilityManager$AccessibilityStateChangeListener;)Z";
    call(env, &manager, "addAccessibilityStateChangeListener", form, &[nodes.into()])
}

impl Ui {
    /// 읽을 것을 다시 만든다. 꺼져 있는 동안 바뀐 것은 새로 생긴 것으로 알리지 않는다.
    fn catch_up(&mut self) {
        self.screen.set_heard(true, clock());
        self.entries = self.screen.nodes().iter().map(entry).collect();
    }
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenNodes_onAccessibilityStateChanged")]
extern "system" fn on_reader(_: JNIEnv, _: JObject, on: jboolean) {
    HEARD.store(on != 0, Ordering::SeqCst);
    with_ui(|ui| {
        ui.focus = Focus::default();
        if on != 0 {
            ui.catch_up();
            ui.focus.changed(Vec::new);
        }
    });
    keyboard::post(0, read);
}

/// 화면에 보이는 것이 바뀌었으면 화면 낭독기에 알린다.
fn read(env: &mut JNIEnv) -> JniResult<()> {
    if !HEARD.load(Ordering::SeqCst) {
        with_ui(|ui| ui.screen.set_heard(false, clock()));
        return Ok(());
    }
    let told = with_ui(|ui| {
        let entries: Vec<_> = ui.screen.nodes().iter().map(entry).collect();
        if ui.entries != entries {
            ui.focus.spoke(&ui.entries, &entries);
            ui.focus.changed(|| entries.clone());
            ui.entries = entries;
        }
        let title = (ui.title != ui.screen.title()).then(|| ui.screen.title().to_owned());
        if let Some(title) = &title {
            ui.title.clone_from(title);
        }
        (ui.view.clone(), ui.focus.take(), title)
    });
    let Some((view, told, title)) = told else { return Ok(()) };
    if let Some(title) = title {
        // 이름이 바뀌면 시스템이 새 화면이 열린 것으로 알린다.
        let title = env.new_string(title)?;
        call(env, &view, "setAccessibilityPaneTitle", "(Ljava/lang/CharSequence;)V", &[(&title).into()])?;
    }
    reader::tell(env, &view, &told)
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenView_dispatchHoverEvent")]
extern "system" fn on_hover(mut env: JNIEnv, view: JObject, event: JObject) -> jboolean {
    if !is_shown(&mut env, &view) {
        return 1;
    }
    let done = hover(&mut env, &event);
    check(&mut env, "dispatchHoverEvent", done);
    1
}

fn hover(env: &mut JNIEnv, event: &JObject) -> JniResult<()> {
    // MotionEvent.ACTION_HOVER_EXIT
    const EXIT: i32 = 10;
    let action = env.call_method(event, "getActionMasked", "()I", &[])?.i()?;
    let x = env.call_method(event, "getX", "()F", &[])?.f()?;
    let y = env.call_method(event, "getY", "()F", &[])?.f()?;
    with_ui(|ui| ui.focus.hover(&ui.entries, (action != EXIT).then_some((x, y))));
    read(env)
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenView_getAccessibilityNodeProvider")]
extern "system" fn node_provider(env: JNIEnv, _: JObject) -> jobject {
    // 시스템이 다른 일을 하는 도중에 물을 수 있으므로 화면을 빌리지 못하면 다음에 답한다.
    let nodes = UI.with(|ui| ui.try_borrow().ok()?.as_ref().map(|ui| ui.nodes.clone()));
    nodes.and_then(|nodes| env.new_local_ref(nodes.as_obj()).ok()).unwrap_or_default().into_raw()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenNodes_createAccessibilityNodeInfo")]
extern "system" fn create_node(mut env: JNIEnv, _: JObject, id: jint) -> jobject {
    let known = with_ui(|ui| {
        // 꺼져 있어도 화면의 글을 묻는 서비스가 있다.
        if !HEARD.load(Ordering::SeqCst) {
            ui.catch_up();
        }
        (ui.view.clone(), ui.entries.clone(), ui.focus.is_on(id))
    });
    let Some((view, entries, focused)) = known else { return JObject::null().into_raw() };
    let made = reader::node_info(&mut env, &view, &entries, id, focused, true).unwrap_or_else(|e| {
        error!("Verbatim", "createAccessibilityNodeInfo: {}", describe(&mut env, e));
        None
    });
    made.unwrap_or_default().into_raw()
}

#[unsafe(export_name = "Java_dev_verbatim_demo_ScreenNodes_performAction")]
extern "system" fn perform(mut env: JNIEnv, _: JObject, id: jint, action: jint, _: JObject) -> jboolean {
    let done = with_ui(|ui| {
        let Ui { screen, entries, focus, .. } = ui;
        focus.perform(entries, id, action, || match action {
            reader::FORWARD | reader::BACKWARD if id == reader::HOST => {
                screen.scroll(action == reader::FORWARD, clock())
            }
            reader::CLICK => screen.perform(id, Gesture::Click, clock()),
            reader::HOLD => screen.perform(id, Gesture::Hold, clock()),
            reader::FORWARD => screen.perform(id, Gesture::More, clock()),
            reader::BACKWARD => screen.perform(id, Gesture::Less, clock()),
            _ => false,
        })
    });
    let told = follow(&mut env).and_then(|()| wait_vsync(&mut env)).and_then(|()| read(&mut env));
    check(&mut env, "performAction", told);
    done.unwrap_or(false).into()
}
