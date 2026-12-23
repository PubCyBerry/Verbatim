//! 다른 앱의 입력란에 말로 적는 음성 키보드.
//!
//! 사용자가 입력란을 누르면 시스템이 이 서비스에 키보드의 화면을 요청한다. 화면은 입력란을 누를 때마다 바로 나타나야 하므로 WebView가
//! 아니라 View로 만든다(`app/android/res/layout/keyboard.xml`). 클래스 파일은 xtask가 만들고(xtask/src/class.rs), 메서드는
//! 이 파일의 함수다. View와 입력란은 모두 메인 스레드에서만 다룬다.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use jni::{
    JNIEnv,
    errors::{Error, Result as JniResult},
    objects::{GlobalRef, JObject, JString, JValue},
    sys::{jboolean, jint},
};
use verbatim_core::{
    catalog::{self, LANGUAGES},
    fmt,
    ipc::{Event, Level},
    keyboard::{Edit, Face, Field, Setup, Typing},
    settings::Change,
    state::State,
};
use verbatim_engine::error;

use super::{APP, App, Permission, allowed, describe, load_class, resource, sdk, service, system_service, to_text};
use crate::{audio::Playback, controller};

const SERVICE: &str = "android/inputmethodservice/InputMethodService";
const CLASS: &str = "dev.verbatim.demo.VoiceKeyboard";

/// 이보다 오래 누르고 있으면 누르는 동안만 받아쓰는 것으로 보고, 손을 떼는 순간 멈춘다.
const HOLD: Duration = Duration::from_millis(400);

/// 지우기를 누르고 있을 때 되풀이하기 시작하는 시간과 되풀이하는 간격(ms).
const REPEAT_AFTER: i64 = 400;
const REPEAT_EVERY: i64 = 55;

/// 알림을 보여 주는 시간(ms).
const NOTICE: i64 = 4000;

/// 파형의 막대 수.
const BARS: usize = 22;

/// 막대의 높이가 0이 되는 입력의 크기(dB)와 1이 되는 크기.
const QUIET_DB: f32 = -56.0;
const LOUD_DB: f32 = -14.0;

/// 언어 목록에 있는 버튼의 번호. 여기에 목록의 순서를 더한다. resource의 번호(0x7f로 시작)와 겹치지 않는다.
const LANGUAGE_ID: i32 = 1000;
const LANGUAGES_PER_ROW: usize = 3;

thread_local! {
    /// 열려 있는 키보드. 메인 스레드에만 있다.
    static KEYBOARD: RefCell<Option<Keyboard>> = const { RefCell::new(None) };
}

struct Keyboard {
    service: GlobalRef,
    views: Views,
    /// 지금 적는 입력란.
    field: Field,
    /// 지금 받아쓰는 글. 입력란이 바뀌면 더 넣지 않는다.
    typing: Option<Typing>,
    face: Option<Face>,
    levels: VecDeque<f32>,
    /// 마이크 버튼을 눌러 받아쓰기를 시작한 때.
    pressed: Option<Instant>,
    /// 누르기 시작할 때 이미 처리한 버튼의 click을 무시한다.
    handled: bool,
    /// 지우기 버튼을 누를 때마다 바뀌는 번호. 되풀이하던 것을 멈추는 데 쓴다.
    erasing: u32,
    /// 알림을 띄울 때마다 바뀌는 번호.
    notice: u32,
}

/// 시스템의 `Handler`로 메인 스레드에 일을 넘긴다.
struct Main {
    handler: GlobalRef,
    listener: GlobalRef,
}

static MAIN: OnceLock<Main> = OnceLock::new();

type Task = Box<dyn FnOnce(&mut JNIEnv) -> JniResult<()> + Send>;

/// 메인 스레드가 아직 하지 않은 일과 다음 일의 번호.
static TASKS: Mutex<(i32, Option<HashMap<i32, Task>>)> = Mutex::new((0, None));

fn main(env: &mut JNIEnv, context: &JObject) -> JniResult<&'static Main> {
    if let Some(main) = MAIN.get() {
        return Ok(main);
    }
    let class = load_class(env, context, "dev.verbatim.demo.KeyListener")?;
    let listener = env.new_object(class, "()V", &[])?;
    let looper = env.call_static_method("android/os/Looper", "getMainLooper", "()Landroid/os/Looper;", &[])?.l()?;
    let signature = "(Landroid/os/Looper;Landroid/os/Handler$Callback;)V";
    let handler = env.new_object("android/os/Handler", signature, &[(&looper).into(), (&listener).into()])?;
    let main = Main { handler: env.new_global_ref(handler)?, listener: env.new_global_ref(listener)? };
    Ok(MAIN.get_or_init(|| main))
}

/// `delay_ms` 뒤에 메인 스레드에서 실행한다. 늦추지 않은 일은 넘긴 순서대로 실행된다.
fn post(delay_ms: i64, task: impl FnOnce(&mut JNIEnv) -> JniResult<()> + Send + 'static) {
    let Some(main) = MAIN.get() else { return };
    let mut tasks = TASKS.lock().unwrap();
    tasks.0 = tasks.0.wrapping_add(1);
    let what = tasks.0;
    tasks.1.get_or_insert_default().insert(what, Box::new(task));
    drop(tasks);
    let sent = super::with_env(|env, _| {
        let arguments = [JValue::Int(what), JValue::Long(delay_ms)];
        env.call_method(&main.handler, "sendEmptyMessageDelayed", "(IJ)Z", &arguments).map(drop)
    });
    if let Err(e) = sent {
        error!("Verbatim", "keyboard: {e}");
    }
}

/// 열려 있는 키보드로 `run`을 실행한다.
fn with_keyboard(env: &mut JNIEnv, run: impl FnOnce(&mut Keyboard, &mut JNIEnv) -> JniResult<()>) {
    let result = KEYBOARD.with_borrow_mut(|keyboard| keyboard.as_mut().map(|keyboard| run(keyboard, env)));
    if let Some(Err(e)) = result {
        error!("Verbatim", "keyboard: {}", describe(env, e));
    }
}

/// 화면의 부품. 이름은 layout의 `id`에서 `keyboard_`를 뺀 것이다.
struct Views {
    root: GlobalRef,
    content: Part,
    status: Part,
    language: Part,
    main: Part,
    pill: Part,
    mic: Part,
    discard: Part,
    wave: Part,
    time: Part,
    done: Part,
    busy: Part,
    message: Part,
    switch: Part,
    space: Part,
    delete: Part,
    enter: Part,
    languages: Part,
    bars: Vec<GlobalRef>,
}

struct Part {
    id: i32,
    view: GlobalRef,
}

impl Views {
    fn inflate(env: &mut JNIEnv, service: &JObject, listener: &GlobalRef) -> JniResult<Self> {
        let layout = resource(env, service, "layout", "keyboard")?;
        let inflater = env.call_method(service, "getLayoutInflater", "()Landroid/view/LayoutInflater;", &[])?.l()?;
        let signature = "(ILandroid/view/ViewGroup;)Landroid/view/View;";
        let none = JObject::null();
        let root = env.call_method(&inflater, "inflate", signature, &[JValue::Int(layout), (&none).into()])?.l()?;
        let mut part = |name: &str| -> JniResult<Part> {
            let id = resource(env, service, "id", &format!("keyboard_{name}"))?;
            let view = env.call_method(&root, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(id)])?.l()?;
            Ok(Part { id, view: env.new_global_ref(view)? })
        };
        let mut views = Self {
            content: part("content")?,
            status: part("status")?,
            language: part("language")?,
            main: part("main")?,
            pill: part("pill")?,
            mic: part("mic")?,
            discard: part("discard")?,
            wave: part("wave")?,
            time: part("time")?,
            done: part("done")?,
            busy: part("busy")?,
            message: part("message")?,
            switch: part("switch")?,
            space: part("space")?,
            delete: part("delete")?,
            enter: part("enter")?,
            languages: part("languages")?,
            bars: Vec::new(),
            root: env.new_global_ref(&root)?,
        };
        let Views { language, pill, discard, done, switch, space, delete, enter, .. } = &views;
        for part in [language, pill, discard, done, switch, space, delete, enter] {
            listen(env, &part.view, "setOnClickListener", "OnClickListener", listener)?;
        }
        for part in [pill, delete] {
            listen(env, &part.view, "setOnTouchListener", "OnTouchListener", listener)?;
        }
        views.bars = views.add_bars(env, service)?;
        views.add_languages(env, service, &root, listener)?;
        Ok(views)
    }

    /// 파형의 막대. 높이는 `setScaleY`로만 바꿔 다시 배치하지 않는다.
    fn add_bars(&self, env: &mut JNIEnv, service: &JObject) -> JniResult<Vec<GlobalRef>> {
        let drawable = resource(env, service, "drawable", "keyboard_bar")?;
        let (width, height, gap) = (dp(env, service, 3.0)?, dp(env, service, 32.0)?, dp(env, service, 3.0)?);
        let mut bars = Vec::new();
        for _ in 0..BARS {
            let bar = env.with_local_frame_returning_local(8, |env| {
                let bar = env.new_object("android/view/View", "(Landroid/content/Context;)V", &[service.into()])?;
                call(env, &bar, "setBackgroundResource", "(I)V", &[JValue::Int(drawable)])?;
                let size = [JValue::Int(width), JValue::Int(height)];
                let layout = env.new_object("android/widget/LinearLayout$LayoutParams", "(II)V", &size)?;
                call(env, &layout, "setMarginStart", "(I)V", &[JValue::Int(gap)])?;
                let signature = "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V";
                call(env, &self.wave.view, "addView", signature, &[(&bar).into(), (&layout).into()])?;
                Ok::<_, Error>(bar)
            })?;
            bars.push(env.new_global_ref(bar)?);
        }
        Ok(bars)
    }

    /// 언어를 고르는 버튼.
    fn add_languages(
        &self,
        env: &mut JNIEnv,
        service: &JObject,
        root: &JObject,
        listener: &GlobalRef,
    ) -> JniResult<()> {
        // Gravity.CENTER, LayoutParams.MATCH_PARENT
        const CENTER: i32 = 17;
        const FULL: i32 = -1;
        let id = resource(env, service, "id", "keyboard_language_list")?;
        let list = env.call_method(root, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(id)])?.l()?;
        let drawable = resource(env, service, "drawable", "keyboard_key")?;
        let ink = color(env, service, "keyboard_ink")?;
        let (height, gap) = (dp(env, service, 40.0)?, dp(env, service, 8.0)?);
        let add = "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V";
        for (row_index, languages) in LANGUAGES.chunks(LANGUAGES_PER_ROW).enumerate() {
            env.with_local_frame(32, |env| {
                let row =
                    env.new_object("android/widget/LinearLayout", "(Landroid/content/Context;)V", &[service.into()])?;
                for column in 0..LANGUAGES_PER_ROW {
                    let button =
                        env.new_object("android/widget/TextView", "(Landroid/content/Context;)V", &[service.into()])?;
                    let arguments = [JValue::Int(0), JValue::Int(height), JValue::Float(1.0)];
                    let layout = env.new_object("android/widget/LinearLayout$LayoutParams", "(IIF)V", &arguments)?;
                    if column > 0 {
                        call(env, &layout, "setMarginStart", "(I)V", &[JValue::Int(gap)])?;
                    }
                    call(env, &row, "addView", add, &[(&button).into(), (&layout).into()])?;
                    // 마지막 줄의 남는 자리는 비워 둔다.
                    let Some(language) = languages.get(column) else { continue };
                    let number = row_index * LANGUAGES_PER_ROW + column;
                    call(env, &button, "setId", "(I)V", &[JValue::Int(LANGUAGE_ID + number as i32)])?;
                    call(env, &button, "setBackgroundResource", "(I)V", &[JValue::Int(drawable)])?;
                    call(env, &button, "setGravity", "(I)V", &[JValue::Int(CENTER)])?;
                    call(env, &button, "setTextColor", "(I)V", &[JValue::Int(ink)])?;
                    call(env, &button, "setTextSize", "(F)V", &[JValue::Float(14.0)])?;
                    set_text(env, &button, language.label)?;
                    listen(env, &button, "setOnClickListener", "OnClickListener", listener)?;
                }
                let size = [JValue::Int(FULL), JValue::Int(height)];
                let layout = env.new_object("android/widget/LinearLayout$LayoutParams", "(II)V", &size)?;
                let margins = [JValue::Int(0), JValue::Int(0), JValue::Int(0), JValue::Int(gap)];
                call(env, &layout, "setMargins", "(IIII)V", &margins)?;
                call(env, &list, "addView", add, &[(&row).into(), (&layout).into()])
            })?;
        }
        Ok(())
    }
}

fn call(env: &mut JNIEnv, object: &JObject, name: &str, form: &str, arguments: &[JValue]) -> JniResult<()> {
    env.call_method(object, name, form, arguments).map(drop)
}

fn listen(env: &mut JNIEnv, view: &JObject, method: &str, kind: &str, listener: &GlobalRef) -> JniResult<()> {
    call(env, view, method, &format!("(Landroid/view/View${kind};)V"), &[listener.into()])
}

fn set_text(env: &mut JNIEnv, view: &JObject, text: &str) -> JniResult<()> {
    let text = env.new_string(text)?;
    call(env, view, "setText", "(Ljava/lang/CharSequence;)V", &[(&text).into()])
}

/// 보이지 않으면 자리도 차지하지 않는다.
fn show_when(env: &mut JNIEnv, part: &Part, visible: bool) -> JniResult<()> {
    // View.VISIBLE, View.GONE
    call(env, &part.view, "setVisibility", "(I)V", &[JValue::Int(if visible { 0 } else { 8 })])
}

fn color(env: &mut JNIEnv, context: &JObject, name: &str) -> JniResult<i32> {
    let id = resource(env, context, "color", name)?;
    env.call_method(context, "getColor", "(I)I", &[JValue::Int(id)])?.i()
}

fn dp(env: &mut JNIEnv, context: &JObject, value: f32) -> JniResult<i32> {
    let resources = env.call_method(context, "getResources", "()Landroid/content/res/Resources;", &[])?.l()?;
    let metrics = env.call_method(&resources, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?.l()?;
    Ok((value * env.get_field(&metrics, "density", "F")?.f()?).round() as i32)
}

impl Keyboard {
    fn open(env: &mut JNIEnv, service: &JObject) -> JniResult<Self> {
        let main = main(env, service)?;
        let views = Views::inflate(env, service, &main.listener)?;
        super::insets::watch(env, service, &views.root)?;
        Ok(Self {
            service: env.new_global_ref(service)?,
            views,
            field: Field::default(),
            typing: None,
            face: None,
            levels: VecDeque::from([0.0; BARS]),
            pressed: None,
            handled: false,
            erasing: 0,
            notice: 0,
        })
    }

    fn connection<'a>(&self, env: &mut JNIEnv<'a>) -> JniResult<Option<JObject<'a>>> {
        let signature = "()Landroid/view/inputmethod/InputConnection;";
        let connection = env.call_method(&self.service, "getCurrentInputConnection", signature, &[])?.l()?;
        Ok((!connection.is_null()).then_some(connection))
    }

    /// 커서 앞의 글. UTF-16 단위로 `length`까지 읽는다.
    fn text_before(&self, env: &mut JNIEnv, length: usize) -> JniResult<String> {
        let Some(connection) = self.connection(env)? else { return Ok(String::new()) };
        let arguments = [JValue::Int(length as i32), JValue::Int(0)];
        let signature = "(II)Ljava/lang/CharSequence;";
        let text = env.call_method(&connection, "getTextBeforeCursor", signature, &arguments)?.l()?;
        if text.is_null() { Ok(String::new()) } else { to_text(env, &text) }
    }

    fn type_text(&self, env: &mut JNIEnv, edits: Vec<Edit>) -> JniResult<()> {
        let Some(connection) = self.connection(env)?.filter(|_| !edits.is_empty()) else { return Ok(()) };
        call(env, &connection, "beginBatchEdit", "()Z", &[])?;
        for edit in edits {
            let (method, text) = match edit {
                Edit::Commit(text) => ("commitText", text),
                Edit::Compose(text) => ("setComposingText", text),
            };
            let text = env.new_string(text)?;
            call(env, &connection, method, "(Ljava/lang/CharSequence;I)Z", &[(&text).into(), JValue::Int(1)])?;
        }
        call(env, &connection, "endBatchEdit", "()Z", &[])
    }

    fn start(&mut self, env: &mut JNIEnv, sample: Option<Playback>) -> JniResult<bool> {
        let before = self.text_before(env, 1)?.chars().last();
        let saved = !self.field.secret && sample.is_none();
        let started = controller().listen_for_keyboard(saved, sample);
        if started {
            self.typing = Some(Typing::new(before, self.field));
            self.levels = VecDeque::from([0.0; BARS]);
        }
        Ok(started)
    }

    /// 이번에 말한 글을 입력란에서도 없앤다.
    fn discard(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        controller().discard();
        let Some(typing) = self.typing.take() else { return Ok(()) };
        self.type_text(env, vec![Edit::Compose(String::new())])?;
        let typed = typing.typed();
        let length = typed.encode_utf16().count();
        // 그 사이에 사용자가 고쳤으면 그대로 둔다.
        if length > 0
            && self.text_before(env, length)? == typed
            && let Some(connection) = self.connection(env)?
        {
            let arguments = [JValue::Int(length as i32), JValue::Int(0)];
            call(env, &connection, "deleteSurroundingText", "(II)Z", &arguments)?;
        }
        Ok(())
    }

    fn on_event(&mut self, env: &mut JNIEnv, event: Event) -> JniResult<()> {
        match event {
            Event::State(state) => self.on_state(env, &state),
            Event::Segment(segment) => {
                let edits = self.typing.as_mut().map(|typing| typing.update(&segment)).unwrap_or_default();
                self.type_text(env, edits)
            }
            Event::Dropped(id) => {
                let edits = self.typing.as_mut().map(|typing| typing.drop(id)).unwrap_or_default();
                self.type_text(env, edits)
            }
            Event::Level(level) => self.on_level(env, level),
            Event::Notice(text) => self.notify(env, &text),
            _ => Ok(()),
        }
    }

    fn on_state(&mut self, env: &mut JNIEnv, state: &State) -> JniResult<()> {
        set_text(env, &self.views.language.view, catalog::language_label(state.settings.language.as_deref()))?;
        let face = Face::of(state, allowed(Permission::Microphone));
        if self.face.as_ref() != Some(&face) {
            self.show(env, &face)?;
            self.face = Some(face);
        }
        Ok(())
    }

    fn show(&self, env: &mut JNIEnv, face: &Face) -> JniResult<()> {
        // ViewGroup.LayoutParams.MATCH_PARENT
        const FULL: i32 = -1;
        let Views { pill, mic, discard, wave, time, done, busy, message, .. } = &self.views;
        if self.face.is_some() {
            self.animate(env)?;
        }
        let listening = matches!(face, Face::Listening { .. });
        for part in [discard, wave, time, done] {
            show_when(env, part, listening)?;
        }
        show_when(env, mic, *face == Face::Ready)?;
        let waiting = matches!(face, Face::Transcribing | Face::Blocked { fix: false, .. });
        show_when(env, busy, waiting)?;
        let (text, back, ink, label) = match face {
            Face::Ready => ("", "keyboard_ink", "keyboard_on_ink", "받아쓰기 시작"),
            Face::Listening { .. } => ("", "keyboard_pill", "keyboard_on_pill", "듣는 중"),
            Face::Transcribing => ("전사 중", "keyboard_key", "keyboard_ink", "전사 중"),
            Face::Blocked { reason, fix: false } => (*reason, "keyboard_key", "keyboard_ink", *reason),
            Face::Blocked { reason, fix: true } => (*reason, "keyboard_key", "keyboard_ink", "앱 열기"),
        };
        show_when(env, message, !text.is_empty())?;
        let action = matches!(face, Face::Blocked { fix: true, .. });
        set_text(env, &message.view, &if action { format!("{text}. 눌러서 앱 열기") } else { text.to_owned() })?;
        let (back, ink) = (color(env, &self.service, back)?, color(env, &self.service, ink)?);
        call(env, &message.view, "setTextColor", "(I)V", &[JValue::Int(ink)])?;
        let signature = "(I)Landroid/content/res/ColorStateList;";
        let class = "android/content/res/ColorStateList";
        let tint = env.call_static_method(class, "valueOf", signature, &[JValue::Int(back)])?.l()?;
        let signature = "(Landroid/content/res/ColorStateList;)V";
        call(env, &pill.view, "setBackgroundTintList", signature, &[(&tint).into()])?;
        let label = env.new_string(label)?;
        call(env, &pill.view, "setContentDescription", "(Ljava/lang/CharSequence;)V", &[(&label).into()])?;

        let width = if *face == Face::Ready { dp(env, &self.service, 184.0)? } else { FULL };
        let signature = "()Landroid/view/ViewGroup$LayoutParams;";
        let layout = env.call_method(&pill.view, "getLayoutParams", signature, &[])?.l()?;
        env.set_field(&layout, "width", "I", JValue::Int(width))?;
        call(env, &pill.view, "requestLayout", "()V", &[])?;
        call(env, &self.views.root, "setKeepScreenOn", "(Z)V", &[JValue::Bool(listening.into())])
    }

    /// 다음에 바꾸는 모양이 부드럽게 바뀌게 한다.
    fn animate(&self, env: &mut JNIEnv) -> JniResult<()> {
        let id = resource(env, &self.service, "transition", "keyboard")?;
        let class = "android/transition/TransitionInflater";
        let signature = "(Landroid/content/Context;)Landroid/transition/TransitionInflater;";
        let inflater = env.call_static_method(class, "from", signature, &[(&self.service).into()])?.l()?;
        let signature = "(I)Landroid/transition/Transition;";
        let transition = env.call_method(&inflater, "inflateTransition", signature, &[JValue::Int(id)])?.l()?;
        let signature = "(Landroid/view/ViewGroup;Landroid/transition/Transition;)V";
        let arguments = [(&self.views.main.view).into(), (&transition).into()];
        env.call_static_method("android/transition/TransitionManager", "beginDelayedTransition", signature, &arguments)
            .map(drop)
    }

    fn on_level(&mut self, env: &mut JNIEnv, level: Level) -> JniResult<()> {
        let Some(Face::Listening { since }) = self.face else { return Ok(()) };
        let height = ((level.db - QUIET_DB) / (LOUD_DB - QUIET_DB)).clamp(0.0, 1.0);
        self.levels.pop_front();
        self.levels.push_back(height);
        for (bar, height) in self.views.bars.iter().zip(&self.levels) {
            call(env, bar, "setScaleY", "(F)V", &[JValue::Float(height.max(0.1))])?;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        set_text(env, &self.views.time.view, &fmt::clock(now.saturating_sub(since)))
    }

    /// 왼쪽 위에 잠깐 보여 준다.
    fn notify(&mut self, env: &mut JNIEnv, text: &str) -> JniResult<()> {
        self.notice += 1;
        let notice = self.notice;
        post(NOTICE, move |env| {
            with_keyboard(
                env,
                |keyboard, env| {
                    if keyboard.notice == notice { keyboard.set_status(env, "Verbatim") } else { Ok(()) }
                },
            );
            Ok(())
        });
        self.set_status(env, text)
    }

    fn set_status(&self, env: &mut JNIEnv, text: &str) -> JniResult<()> {
        set_text(env, &self.views.status.view, text)
    }

    fn on_touch(&mut self, env: &mut JNIEnv, view: i32, action: i32) -> JniResult<()> {
        // MotionEvent.ACTION_DOWN, ACTION_UP, ACTION_CANCEL
        const DOWN: i32 = 0;
        const UP: i32 = 1;
        const CANCEL: i32 = 3;
        let Views { pill, delete, .. } = &self.views;
        let (is_pill, is_delete) = (view == pill.id, view == delete.id);
        match action {
            DOWN if is_pill && self.face == Some(Face::Ready) => {
                self.buzz(env)?;
                if self.start(env, None)? {
                    (self.pressed, self.handled) = (Some(Instant::now()), true);
                }
            }
            UP | CANCEL if is_pill => {
                if self.pressed.take().is_some_and(|at| at.elapsed() >= HOLD) {
                    controller().stop();
                }
            }
            DOWN if is_delete => {
                self.handled = true;
                self.erasing += 1;
                self.buzz(env)?;
                self.erase(env)?;
                erase_again(self.erasing, REPEAT_AFTER);
            }
            UP | CANCEL if is_delete => self.erasing += 1,
            _ => {}
        }
        Ok(())
    }

    fn on_click(&mut self, env: &mut JNIEnv, view: i32) -> JniResult<()> {
        if std::mem::take(&mut self.handled) {
            return Ok(());
        }
        self.buzz(env)?;
        let views = &self.views;
        match view {
            id if id == views.pill.id => match self.face {
                Some(Face::Ready) => self.start(env, None).map(drop),
                Some(Face::Blocked { fix: true, .. }) => self.open_app(env),
                _ => Ok(()),
            },
            id if id == views.discard.id => self.discard(env),
            id if id == views.done.id => {
                controller().stop();
                Ok(())
            }
            id if id == views.switch.id => self.leave(env),
            id if id == views.space.id => self.type_text(env, vec![Edit::Commit(" ".to_owned())]),
            id if id == views.delete.id => self.erase(env),
            id if id == views.enter.id => self.enter(env),
            id if id == views.language.id => self.toggle_languages(env),
            id => {
                let chosen = usize::try_from(id - LANGUAGE_ID).ok().and_then(|number| LANGUAGES.get(number));
                let Some(language) = chosen else { return Ok(()) };
                controller().change([Change::Language(language.code.map(str::to_owned))]);
                self.toggle_languages(env)
            }
        }
    }

    /// 언어 목록을 열거나 닫는다.
    fn toggle_languages(&self, env: &mut JNIEnv) -> JniResult<()> {
        let Views { main, languages, .. } = &self.views;
        let open = env.call_method(&languages.view, "getVisibility", "()I", &[])?.i()? == 0;
        show_when(env, languages, !open)?;
        show_when(env, main, open)
    }

    fn erase(&self, env: &mut JNIEnv) -> JniResult<()> {
        // KeyEvent.KEYCODE_DEL. 고른 글이 있으면 그 글을, 없으면 커서 앞의 글자를 입력란이 지운다.
        const DELETE: i32 = 67;
        call(env, &self.service, "sendDownUpKeyEvents", "(I)V", &[JValue::Int(DELETE)])
    }

    /// 보내기나 찾기처럼 입력란이 정한 일을 한다. 정한 일이 없으면 줄을 바꾼다.
    fn enter(&self, env: &mut JNIEnv) -> JniResult<()> {
        let done = env.call_method(&self.service, "sendDefaultEditorAction", "(Z)Z", &[JValue::Bool(1)])?.z()?;
        if done { Ok(()) } else { self.type_text(env, vec![Edit::Commit("\n".to_owned())]) }
    }

    /// 앞에서 쓰던 키보드로 바꾼다. 없으면 고르게 한다.
    fn leave(&self, env: &mut JNIEnv) -> JniResult<()> {
        let switched = env.call_method(&self.service, "switchToPreviousInputMethod", "()Z", &[])?.z()?;
        if switched { Ok(()) } else { pick(env, &self.service) }
    }

    fn open_app(&self, env: &mut JNIEnv) -> JniResult<()> {
        // Intent.FLAG_ACTIVITY_NEW_TASK
        const NEW_TASK: i32 = 0x1000_0000;
        let intent = service::intent(env, &self.service, service::ACTIVITY, None)?;
        call(env, &intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(NEW_TASK)])?;
        call(env, &self.service, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])
    }

    /// 눌렸음을 진동으로 알린다. 시스템 설정에서 껐으면 진동하지 않는다.
    fn buzz(&self, env: &mut JNIEnv) -> JniResult<()> {
        // HapticFeedbackConstants.KEYBOARD_TAP
        const TAP: i32 = 3;
        call(env, &self.views.content.view, "performHapticFeedback", "(I)Z", &[JValue::Int(TAP)])
    }

    /// 듣고 있으면 멈추고, 남은 글을 더 넣지 않는다.
    fn finish(&mut self) {
        if self.typing.take().is_some() {
            controller().stop_typing();
        }
        self.pressed = None;
        self.erasing += 1;
    }
}

/// 지우기를 계속 누르고 있으면 되풀이한다.
fn erase_again(erasing: u32, delay_ms: i64) {
    post(delay_ms, move |env| {
        with_keyboard(env, |keyboard, env| {
            if keyboard.erasing != erasing {
                return Ok(());
            }
            erase_again(erasing, REPEAT_EVERY);
            keyboard.erase(env)
        });
        Ok(())
    });
}

/// 키보드를 고르는 시스템 창을 연다.
fn pick(env: &mut JNIEnv, context: &JObject) -> JniResult<()> {
    let manager = system_service(env, context, "input_method")?;
    call(env, &manager, "showInputMethodPicker", "()V", &[])
}

/// 시스템에서 음성 키보드를 쓸 수 있는지 여부.
pub fn setup() -> Setup {
    let read = super::with_env(|env, context| {
        let manager = system_service(env, context, "input_method")?;
        let enabled = env.call_method(&manager, "getEnabledInputMethodList", "()Ljava/util/List;", &[])?.l()?;
        let count = env.call_method(&enabled, "size", "()I", &[])?.i()?;
        let mut on = false;
        for i in 0..count {
            let method = env.call_method(&enabled, "get", "(I)Ljava/lang/Object;", &[JValue::Int(i)])?.l()?;
            let name = env.call_method(&method, "getServiceName", "()Ljava/lang/String;", &[])?.l()?;
            on |= to_text(env, &name)? == CLASS;
        }
        if !on {
            return Ok(Setup::Off);
        }
        let resolver =
            env.call_method(context, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        let key = env.new_string("default_input_method")?;
        let signature = "(Landroid/content/ContentResolver;Ljava/lang/String;)Ljava/lang/String;";
        let arguments = [(&resolver).into(), (&key).into()];
        let class = "android/provider/Settings$Secure";
        let chosen = env.call_static_method(class, "getString", signature, &arguments)?.l()?;
        let chosen = if chosen.is_null() { String::new() } else { env.get_string(&JString::from(chosen))?.into() };
        Ok(if chosen.starts_with("dev.verbatim.demo/") { Setup::Chosen } else { Setup::On })
    });
    read.unwrap_or_default()
}

/// 켜지 않았으면 키보드를 켜는 시스템 설정을, 켰으면 키보드를 고르는 창을 연다.
pub fn set_up() {
    let current = setup();
    super::on_ui_thread(move |env, activity| {
        if current != Setup::Off {
            return pick(env, activity);
        }
        let action = env.new_string("android.settings.INPUT_METHOD_SETTINGS")?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[(&action).into()])?;
        call(env, activity, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])
    });
}

/// 열려 있는 키보드에 마이크 대신 샘플 음성을 넣는다. 키보드가 열려 있지 않으면 아무 일도 하지 않는다.
pub fn play(playback: Playback) {
    post(0, move |env| {
        with_keyboard(env, |keyboard, env| keyboard.start(env, Some(playback)).map(drop));
        Ok(())
    });
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onCreateInputView")]
extern "system" fn on_create_input_view<'a>(mut env: JNIEnv<'a>, service: JObject<'a>) -> JObject<'a> {
    match create(&mut env, &service) {
        Ok(root) => root,
        Err(e) => {
            error!("Verbatim", "keyboard: {}", describe(&mut env, e));
            JObject::null()
        }
    }
}

fn create<'a>(env: &mut JNIEnv<'a>, service: &JObject<'a>) -> JniResult<JObject<'a>> {
    if APP.get().is_none() {
        let signature = "()Landroid/content/Context;";
        let context = env.call_method(service, "getApplicationContext", signature, &[])?.l()?;
        let app = App { vm: env.get_java_vm()?, context: env.new_global_ref(context)? };
        let _ = APP.set(app);
    }
    let keyboard = Keyboard::open(env, service)?;
    let root = env.new_local_ref(keyboard.views.root.as_obj())?;
    KEYBOARD.set(Some(keyboard));
    Ok(root)
}

/// 가로로 돌려도 입력란을 가리지 않게 한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onEvaluateFullscreenMode")]
extern "system" fn on_evaluate_fullscreen_mode(_: JNIEnv, _: JObject) -> jboolean {
    0
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onStartInputView")]
extern "system" fn on_start_input_view(mut env: JNIEnv, _: JObject, editor: JObject, restarting: jboolean) {
    with_keyboard(&mut env, |keyboard, env| {
        let mut value = |name| env.get_field(&editor, name, "I")?.i();
        let (input_type, ime_options) = (value("inputType")?, value("imeOptions")?);
        // 앱이 같은 입력란을 다시 읽게 한 것이면 받아쓰던 글을 이어 넣는다.
        if restarting == 0 {
            keyboard.finish();
        }
        keyboard.field = Field::from_editor(input_type, ime_options);
        keyboard.set_enter(env, ime_options)
    });
    controller().set_keyboard(Some(Box::new(|event| {
        post(0, |env| {
            with_keyboard(env, |keyboard, env| env.with_local_frame(64, |env| keyboard.on_event(env, event)));
            Ok(())
        });
    })));
}

impl Keyboard {
    /// 줄바꿈 버튼을 입력란이 정한 일에 맞춘다.
    fn set_enter(&self, env: &mut JNIEnv, ime_options: i32) -> JniResult<()> {
        // EditorInfo.IME_MASK_ACTION, IME_FLAG_NO_ENTER_ACTION, IME_ACTION_GO, IME_ACTION_DONE
        const ACTION: i32 = 0xff;
        const NO_ENTER_ACTION: i32 = 0x4000_0000;
        const GO: i32 = 2;
        const DONE: i32 = 6;
        let acts = ime_options & NO_ENTER_ACTION == 0 && (GO..=DONE).contains(&(ime_options & ACTION));
        let (icon, label) = if acts { ("ic_keyboard_go", "보내기") } else { ("ic_keyboard_enter", "줄바꿈") };
        let icon = resource(env, &self.service, "drawable", icon)?;
        call(env, &self.views.enter.view, "setImageResource", "(I)V", &[JValue::Int(icon)])?;
        let label = env.new_string(label)?;
        call(env, &self.views.enter.view, "setContentDescription", "(Ljava/lang/CharSequence;)V", &[(&label).into()])
    }
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onFinishInputView")]
extern "system" fn on_finish_input_view(mut env: JNIEnv, service: JObject, finishing: jboolean) {
    controller().set_keyboard(None);
    with_keyboard(&mut env, |keyboard, _| {
        keyboard.finish();
        Ok(())
    });
    let arguments = [JValue::Bool(finishing)];
    call_parent(&mut env, &service, "onFinishInputView", "(Z)V", &arguments);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onDestroy")]
extern "system" fn on_destroy(mut env: JNIEnv, service: JObject) {
    controller().set_keyboard(None);
    // 듣는 중에 다른 키보드로 바꾸면 onFinishInputView보다 먼저 올 수 있다.
    controller().stop_typing();
    KEYBOARD.set(None);
    call_parent(&mut env, &service, "onDestroy", "()V", &[]);
}

/// 이 파일의 함수로 바꾼 메서드의 원래 동작. 반환값이 없는 메서드만 부를 수 있다.
fn call_parent(env: &mut JNIEnv, service: &JObject, name: &str, form: &str, arguments: &[JValue]) {
    let mut run = || {
        let class = env.find_class(SERVICE)?;
        let method = env.get_method_id(&class, name, form)?.into_raw();
        let arguments: Vec<_> = arguments.iter().map(JValue::as_jni).collect();
        let raw = env.get_raw();
        // SAFETY: method는 service가 상속한 class의 메서드이고, form에 적은 형식대로 인자를 넘긴다.
        unsafe {
            let call = (**raw).CallNonvirtualVoidMethodA.expect("every JVM has this function");
            call(raw, service.as_raw(), class.as_raw(), method, arguments.as_ptr());
        }
        if env.exception_check()? { Err(Error::JavaException) } else { Ok(()) }
    };
    if let Err(e) = run() {
        error!("Verbatim", "keyboard: {}", describe(env, e));
    }
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyListener_onClick")]
extern "system" fn on_click(mut env: JNIEnv, _: JObject, view: JObject) {
    with_keyboard(&mut env, |keyboard, env| {
        let id = env.call_method(&view, "getId", "()I", &[])?.i()?;
        keyboard.on_click(env, id)
    });
}

/// 누른 모양은 View가 그리도록 처리하지 않은 것으로 돌려준다.
#[unsafe(export_name = "Java_dev_verbatim_demo_KeyListener_onTouch")]
extern "system" fn on_touch(mut env: JNIEnv, _: JObject, view: JObject, event: JObject) -> jboolean {
    with_keyboard(&mut env, |keyboard, env| {
        let id = env.call_method(&view, "getId", "()I", &[])?.i()?;
        let action = env.call_method(&event, "getActionMasked", "()I", &[])?.i()?;
        keyboard.on_touch(env, id, action)
    });
    0
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyListener_handleMessage")]
extern "system" fn handle_message(mut env: JNIEnv, _: JObject, message: JObject) -> jboolean {
    let what: JniResult<jint> = env.get_field(&message, "what", "I").and_then(|what| what.i());
    let task = what.ok().and_then(|what| TASKS.lock().unwrap().1.as_mut()?.remove(&what));
    if let Some(task) = task
        && let Err(e) = task(&mut env)
    {
        error!("Verbatim", "keyboard: {}", describe(&mut env, e));
    }
    1
}

/// 시스템의 내비게이션 막대가 키보드의 버튼을 가리지 않게 한다.
pub(super) fn avoid_bars(env: &mut JNIEnv, root: &JObject, insets: &JObject) -> JniResult<()> {
    let bottom = if sdk(env)? >= 30 {
        let kinds = env.call_static_method("android/view/WindowInsets$Type", "systemBars", "()I", &[])?.i()?;
        let signature = "(I)Landroid/graphics/Insets;";
        let covered = env.call_method(insets, "getInsets", signature, &[JValue::Int(kinds)])?.l()?;
        env.get_field(&covered, "bottom", "I")?.i()?
    } else {
        env.call_method(insets, "getSystemWindowInsetBottom", "()I", &[])?.i()?
    };
    call(env, root, "setPadding", "(IIII)V", &[JValue::Int(0), JValue::Int(0), JValue::Int(0), JValue::Int(bottom)])
}
