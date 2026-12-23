//! 다른 앱의 입력란에 말하거나 쳐서 적는 음성 키보드.
//!
//! 사용자가 입력란을 누르면 시스템이 이 서비스에 키보드의 화면을 요청한다. 화면은 입력란을 누를 때마다 바로 나타나야 하므로 WebView가
//! 아니라 View 하나에 직접 그린다. 무엇을 그리고 누르면 무엇을 할지는 [`Scene`]이 정하고, 이 파일은 그 결과를 입력란과 앱에
//! 옮긴다. 클래스 파일은 xtask가 만들고(xtask/src/class.rs), 메서드는 이 파일과 `keyboard/view.rs`의 함수다. View와 입력란은
//! 모두 메인 스레드에서만 다룬다.

mod buzz;
mod pen;
mod view;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JString, JValue},
    sys::{jboolean, jint},
};
use verbatim_core::{
    catalog::{self, LANGUAGES},
    haptic::Haptic,
    ipc::Event,
    keyboard::{
        BEFORE, Edit, Face, Field, HELD, Reading, Setup, Site, Turn, Typing, Watch, is_chat,
        scene::{Enter, Order, Scene, Shape},
        spacing::{AFTER, Around, LIST},
    },
    keys::{Action, Cursor, Editor},
    record::Source,
    settings::Change,
    state::{Segment, SegmentState, State},
};
use verbatim_engine::error;

use self::{buzz::Buzzer, view::View};
use super::{APP, App, Permission, allowed, call_parent, describe, load_class, service, system_service, to_text};
use crate::{audio::Playback, controller, prefs};

const SERVICE: &str = "android/inputmethodservice/InputMethodService";
const PACKAGE: &str = "dev.verbatim.demo";
const CLASS: &str = "dev.verbatim.demo.VoiceKeyboard";

/// 마지막에 음성 판을 썼는지 여부를 적는 파일. 앱 내부 저장소에 둔다.
const VOICE: &str = "keyboard-voice.json";

thread_local! {
    /// 열려 있는 키보드. 메인 스레드에만 있다.
    static KEYBOARD: RefCell<Option<Keyboard>> = const { RefCell::new(None) };
}

struct Keyboard {
    service: GlobalRef,
    view: View,
    /// 진동 장치를 쓸 수 없으면 `None`.
    buzzer: Option<Buzzer>,
    scene: Scene,
    shape: Shape,
    /// 앱 내부 저장소.
    folder: PathBuf,
    /// 마지막에 음성 판을 썼는지 여부.
    voice: bool,
    /// 지금 적는 입력란.
    field: Field,
    site: Site,
    /// 앱이 엔터에 따로 이름을 붙인 동작의 번호.
    action: Option<i32>,
    /// 이 앱의 입력란인지 여부. 키보드와 앱의 화면이 같은 스레드를 쓰므로, 입력란을 읽으려고 기다리면 답을 받지 못하고 멈춘다.
    ours: bool,
    /// 마지막으로 넣은 글의 끝 글자. 입력란을 읽을 수 없을 때 쓴다.
    tail: Cell<Option<char>>,
    /// 지금 받아쓰는 글. 입력란이 바뀌면 더 넣지 않는다.
    typing: Option<Typing>,
    /// 손으로 조합하고 있는 글.
    composing: String,
    /// 손으로 치거나 커서를 옮겨서, 받아쓴 글을 이을 자리를 다시 읽어야 하는지 여부.
    stale: bool,
    /// 화면의 방향이나 모드가 바뀌어 새로 만들었고, 아직 입력란을 다시 읽지 않았는지 여부.
    renewed: bool,
    turn: Turn,
    watch: Watch,
    /// 닫힌 입력란이 다시 열리기를 기다리는 동안 바뀐, 말한 글.
    missed: Vec<Event>,
    /// 입력란과의 연결. 화면을 새로 만든 뒤에도 같으면 입력란은 그대로다.
    link: Option<GlobalRef>,
    /// 시스템이 키보드를 닫았는지 여부. 닫혀 있는 동안에는 깨어나지 않는다.
    closed: bool,
    /// [`Scene::tick`]을 부르기로 한 시각.
    armed: Option<u64>,
}

/// 시스템의 `Handler`로 메인 스레드에 일을 넘긴다.
struct Main {
    handler: GlobalRef,
}

static MAIN: OnceLock<Main> = OnceLock::new();

type Task = Box<dyn FnOnce(&mut JNIEnv) -> JniResult<()> + Send>;

/// 메인 스레드가 아직 하지 않은 일과 다음 일의 번호.
static TASKS: Mutex<(i32, Option<HashMap<i32, Task>>)> = Mutex::new((0, None));

fn prepare_main(env: &mut JNIEnv, context: &JObject) -> JniResult<()> {
    if MAIN.get().is_some() {
        return Ok(());
    }
    let class = load_class(env, context, "dev.verbatim.demo.KeyTasks")?;
    let callback = env.new_object(class, "()V", &[])?;
    let looper = env.call_static_method("android/os/Looper", "getMainLooper", "()Landroid/os/Looper;", &[])?.l()?;
    let signature = "(Landroid/os/Looper;Landroid/os/Handler$Callback;)V";
    let handler = env.new_object("android/os/Handler", signature, &[(&looper).into(), (&callback).into()])?;
    let _ = MAIN.set(Main { handler: env.new_global_ref(handler)? });
    Ok(())
}

/// `delay_ms` 뒤에 메인 스레드에서 실행한다. 늦추지 않은 일은 넘긴 순서대로 실행된다.
fn post(delay_ms: u64, task: impl FnOnce(&mut JNIEnv) -> JniResult<()> + Send + 'static) {
    let Some(main) = MAIN.get() else { return };
    let mut tasks = TASKS.lock().unwrap();
    tasks.0 = tasks.0.wrapping_add(1);
    let what = tasks.0;
    tasks.1.get_or_insert_default().insert(what, Box::new(task));
    drop(tasks);
    let sent = super::with_env(|env, _| {
        let arguments = [JValue::Int(what), JValue::Long(delay_ms as i64)];
        env.call_method(&main.handler, "sendEmptyMessageDelayed", "(IJ)Z", &arguments).map(drop)
    });
    if let Err(e) = sent {
        error!("Verbatim", "keyboard: {e}");
    }
}

/// 메인 스레드가 지금까지 받은 일을 마친 뒤에 메인 스레드에서 실행한다.
pub fn after_main(run: impl FnOnce() + Send + 'static) {
    if let Err(e) = super::with_env(prepare_main) {
        error!("Verbatim", "main: {e}");
    }
    post(0, |_| {
        run();
        Ok(())
    });
}

/// 열려 있는 키보드로 `run`을 실행한다.
fn with_keyboard(env: &mut JNIEnv, run: impl FnOnce(&mut Keyboard, &mut JNIEnv) -> JniResult<()>) {
    let result = KEYBOARD.with(|keyboard| match keyboard.try_borrow_mut() {
        Ok(mut keyboard) => keyboard.as_mut().map_or(Ok(()), |keyboard| run(keyboard, env)),
        // 키보드가 부른 시스템의 함수가 다시 키보드를 불렀다.
        Err(_) => {
            error!("Verbatim", "keyboard: called while busy");
            Ok(())
        }
    });
    if let Err(e) = result {
        error!("Verbatim", "keyboard: {}", describe(env, e));
    }
    view::report(env);
}

/// 열려 있는 키보드에서 읽는다. 키보드가 다른 일을 하는 중이면 `None`이다.
fn peek<T>(read: impl FnOnce(&Keyboard) -> T) -> Option<T> {
    KEYBOARD.with(|keyboard| keyboard.try_borrow().ok()?.as_ref().map(read))
}

/// 손가락의 움직임과 화면에 쓰는 시계(ms). `SystemClock.uptimeMillis()`와 같다.
fn uptime() -> u64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: now는 쓸 수 있는 변수다.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    now.tv_sec as u64 * 1000 + now.tv_nsec as u64 / 1_000_000
}

fn call(env: &mut JNIEnv, object: &JObject, name: &str, form: &str, arguments: &[JValue]) -> JniResult<()> {
    env.call_method(object, name, form, arguments).map(drop)
}

/// 넣으면 받아쓴 글과 순서를 맞춰야 하는, 손으로 친 글인지 여부.
fn text_of(action: &Action) -> Option<(&str, bool)> {
    match action {
        Action::Commit(text) => Some((text, true)),
        Action::Compose(text) => Some((text, false)),
        _ => None,
    }
}

impl Keyboard {
    fn open(env: &mut JNIEnv, service: &JObject) -> JniResult<Self> {
        prepare_main(env, service)?;
        let folder = super::dirs().files;
        let (shape, dark) = view::read_shape(env, service)?;
        let mut scene = Scene::new(controller().learned());
        scene.resize(shape);
        scene.set_theme(dark);
        view::match_bar(env, service, dark)?;
        let buzzer = match Buzzer::new(env, service) {
            Ok(buzzer) => Some(buzzer),
            Err(e) => {
                error!("Verbatim", "keyboard vibration: {}", describe(env, e));
                None
            }
        };
        Ok(Self {
            service: env.new_global_ref(service)?,
            view: View::new(env, service)?,
            buzzer,
            scene,
            shape,
            voice: prefs::read(&folder.join(VOICE)).unwrap_or(true),
            folder,
            field: Field::default(),
            site: Site::default(),
            action: None,
            ours: false,
            tail: Cell::new(None),
            typing: None,
            composing: String::new(),
            stale: false,
            renewed: false,
            turn: Turn::default(),
            watch: Watch::default(),
            missed: Vec::new(),
            link: None,
            closed: true,
            armed: None,
        })
    }

    /// 화면의 방향이나 모드가 바뀌기 전의 키보드를 이어받는다. 받아쓰던 글은 같은 입력란에 이어 넣는다.
    fn succeed(&mut self, env: &mut JNIEnv, last: Self) -> JniResult<()> {
        self.scene.set_face(last.scene.face().clone(), 0);
        self.keep_screen_on(env, matches!(last.scene.face(), Face::Listening { .. }))?;
        (self.voice, self.field, self.site, self.typing) = (last.voice, last.field, last.site, last.typing);
        (self.ours, self.tail, self.stale, self.renewed) = (last.ours, last.tail, last.stale, true);
        (self.turn, self.missed, self.link) = (last.turn, last.missed, last.link);
        self.turn.begin(uptime());
        Ok(())
    }

    fn keep_screen_on(&self, env: &mut JNIEnv, on: bool) -> JniResult<()> {
        call(env, &self.view.view, "setKeepScreenOn", "(Z)V", &[JValue::Bool(on.into())])
    }

    // 입력란 ------------------------------------------------------------------

    fn connection<'a>(&self, env: &mut JNIEnv<'a>) -> JniResult<Option<JObject<'a>>> {
        let signature = "()Landroid/view/inputmethod/InputConnection;";
        let connection = env.call_method(&self.service, "getCurrentInputConnection", signature, &[])?.l()?;
        Ok((!connection.is_null()).then_some(connection))
    }

    /// 커서 앞의 글. UTF-16 단위로 `length`까지 읽는다. 읽을 수 없으면 `None`.
    fn text_before(&self, env: &mut JNIEnv, length: usize) -> JniResult<Option<String>> {
        self.text_near(env, "getTextBeforeCursor", length)
    }

    fn text_near(&self, env: &mut JNIEnv, method: &str, length: usize) -> JniResult<Option<String>> {
        let Some(connection) = self.connection(env)?.filter(|_| !self.ours) else { return Ok(None) };
        let arguments = [JValue::Int(length as i32), JValue::Int(0)];
        let text = env.call_method(&connection, method, "(II)Ljava/lang/CharSequence;", &arguments)?.l()?;
        if text.is_null() { Ok(None) } else { to_text(env, &text).map(Some) }
    }

    /// 커서 앞의 글이 `text`인지 여부. 읽을 수 없으면 아닌 것으로 본다. 다른 글을 지우는 것보다 남겨 두는 편이 낫다.
    fn is_before(&self, env: &mut JNIEnv, text: &str) -> JniResult<bool> {
        Ok(self.text_before(env, text.encode_utf16().count())?.is_some_and(|before| before == text))
    }

    /// 커서의 앞뒤에 있는 글. 읽지 못하면 마지막으로 넣은 글자만 안다.
    fn around(&self, env: &mut JNIEnv) -> JniResult<Around> {
        let length = if self.field.lines { LIST } else { BEFORE };
        let Some(before) = self.text_before(env, length)? else { return Ok(self.tail.get().into()) };
        let after = self.text_near(env, "getTextAfterCursor", AFTER)?.unwrap_or_default();
        Ok(Around::new(before, after))
    }

    fn put(&self, env: &mut JNIEnv, connection: &JObject, method: &str, text: &str) -> JniResult<()> {
        if let Some(last) = text.chars().last() {
            self.tail.set(Some(last));
        }
        let text = env.new_string(text)?;
        call(env, connection, method, "(Ljava/lang/CharSequence;I)Z", &[(&text).into(), JValue::Int(1)])
    }

    fn remove_before(&self, env: &mut JNIEnv, connection: &JObject, length: usize) -> JniResult<()> {
        call(env, connection, "deleteSurroundingText", "(II)Z", &[JValue::Int(length as i32), JValue::Int(0)])
    }

    /// 받아쓴 글을 넣는다. 확정된 글이 있으면 true.
    fn write(&mut self, env: &mut JNIEnv, edits: Vec<Edit>) -> JniResult<bool> {
        let Some(connection) = self.connection(env)?.filter(|_| !edits.is_empty()) else { return Ok(false) };
        let committed = edits.iter().any(|edit| matches!(edit, Edit::Commit(_)));
        call(env, &connection, "beginBatchEdit", "()Z", &[])?;
        for edit in edits {
            match edit {
                Edit::Commit(text) => self.put(env, &connection, "commitText", &text)?,
                Edit::Compose(text) => self.put(env, &connection, "setComposingText", &text)?,
                Edit::Settle => call(env, &connection, "finishComposingText", "()Z", &[])?,
                Edit::Remove(text) => {
                    if self.is_before(env, &text)? {
                        self.remove_before(env, &connection, text.encode_utf16().count())?;
                    }
                }
                Edit::Retake(text) => {
                    if !self.is_before(env, &text)? {
                        break;
                    }
                    self.remove_before(env, &connection, text.encode_utf16().count())?;
                }
            }
        }
        call(env, &connection, "endBatchEdit", "()Z", &[])?;
        Ok(committed)
    }

    /// 손으로 한 일을 입력란에 한다.
    fn act(&mut self, env: &mut JNIEnv, action: Action) -> JniResult<()> {
        match &action {
            Action::Compose(text) => self.composing = text.to_string(),
            Action::Commit(_) | Action::Finish => self.composing.clear(),
            _ => {}
        }
        let mut action = action;
        if let Some(typing) = self.typing.as_mut().filter(|typing| typing.speaks()) {
            // 말한 글이 아직 확정되지 않았으므로 손으로 친 글을 그 뒤에 줄 세운다.
            let edits = match action {
                Action::Commit(_) | Action::Compose(_) => {
                    let (text, done) = text_of(&action).expect("both carry text");
                    Some(typing.hand(text, done))
                }
                Action::Finish => Some(typing.finish_hand()),
                Action::Erase => typing.erase(1),
                Action::Delete(length) => typing.erase(length.into()),
                _ => None,
            };
            if let Some(edits) = edits {
                return self.write(env, edits).map(drop);
            }
            // 말한 글을 고치거나 떠나는 일이다. 보이는 대로 확정하고 나서 한다.
            let edits = typing.settle();
            self.write(env, edits)?;
            if let Action::Delete(_) = action {
                // 자판의 로직이 센 길이는 말한 글의 글자와 맞지 않는다.
                action = Action::Erase;
            }
        } else if let (Action::Commit(text), Some(typing)) = (&action, &mut self.typing)
            && !self.stale
            && typing.takes(text)
        {
            // 방금 말한 글의 마침표를 손으로 친 문장 부호로 바꿀 수 있다.
            let edits = typing.hand(text, true);
            return self.write(env, edits).map(drop);
        }
        // 여기부터는 자판이 입력란을 직접 고친다.
        self.typing.iter_mut().for_each(|typing| typing.moved(""));
        self.stale = true;
        self.scene.set_undo(false);
        let Some(connection) = self.connection(env)? else { return Ok(()) };
        // KeyEvent.KEYCODE_DPAD_LEFT, KEYCODE_DPAD_RIGHT, KEYCODE_DEL
        const LEFT: i32 = 21;
        const RIGHT: i32 = 22;
        const DELETE: i32 = 67;
        match action {
            Action::Commit(text) => self.put(env, &connection, "commitText", &text),
            Action::Compose(text) => self.put(env, &connection, "setComposingText", &text),
            Action::Finish => call(env, &connection, "finishComposingText", "()Z", &[]),
            Action::Delete(length) => self.remove_before(env, &connection, length.into()),
            Action::Erase => self.press(env, DELETE),
            Action::Cursor(step) => {
                let (method, key) =
                    if step < 0 { ("getTextBeforeCursor", LEFT) } else { ("getTextAfterCursor", RIGHT) };
                if self.text_near(env, method, 1)?.is_some_and(|text| text.is_empty()) {
                    Ok(())
                } else {
                    self.press(env, key)
                }
            }
            Action::Submit if let Some(action) = self.action => {
                call(env, &connection, "performEditorAction", "(I)Z", &[JValue::Int(action)])
            }
            Action::Submit => {
                let form = "(Z)Z";
                let done = env.call_method(&self.service, "sendDefaultEditorAction", form, &[JValue::Bool(1)])?.z()?;
                if done { Ok(()) } else { self.put(env, &connection, "commitText", "\n") }
            }
            Action::Keyboards => pick(env, &self.service),
            // Scene이 받아 처리한다.
            Action::Voice | Action::VoiceEnd => Ok(()),
        }
    }

    fn press(&self, env: &mut JNIEnv, key: i32) -> JniResult<()> {
        call(env, &self.service, "sendDownUpKeyEvents", "(I)V", &[JValue::Int(key)])
    }

    /// 커서가 옮겨졌다.
    fn select(&mut self, env: &mut JNIEnv, cursor: Cursor) -> JniResult<()> {
        if let Some(typing) = self.typing.as_mut().filter(|typing| typing.speaks()) {
            let composed = typing.composed().to_owned();
            let at_end = cursor.start == cursor.end && cursor.composed == cursor.start;
            if composed.is_empty() {
                let before = self.text_before(env, BEFORE)?;
                self.compare(before);
                return Ok(());
            }
            if at_end {
                return Ok(());
            }
            // 확정한 직후처럼 밑줄 친 글이 없을 때의 알림은 늦게 온 것일 수 있어 입력란을 직접 읽어 확인한다.
            let read = self.text_before(env, composed.encode_utf16().count())?;
            if read.is_none_or(|before| before == composed) {
                return Ok(());
            }
            // 사용자가 커서를 옮겼다. 말한 글은 보이는 대로 두고, 다음에 말하는 것을 새 자리에 이어 적는다.
            if let Some(typing) = &mut self.typing {
                typing.settle();
            }
            if let Some(connection) = self.connection(env)? {
                call(env, &connection, "finishComposingText", "()Z", &[])?;
            }
            self.stale = true;
        }
        if self.scene.keys().selected(cursor) {
            let before = self.text_before(env, BEFORE)?;
            // 읽지 못했어도 커서가 조합하는 글의 바로 뒤에 있으면 이어서 조합한다.
            let composing = cursor.start == cursor.end && cursor.composed == cursor.end;
            if before.is_some() || !composing {
                for action in self.scene.keys().sync(before.as_deref().unwrap_or_default()).to_vec() {
                    self.act(env, action)?;
                }
            }
            self.compare(before);
            self.scene.refresh(uptime());
        }
        self.follow(env)
    }

    /// 커서 앞의 글이 말해서 넣은 글이 아니면, 다음에 말한 글을 넣을 때 커서 앞을 다시 읽게 한다.
    fn compare(&mut self, before: Option<String>) {
        if let (Some(before), Some(typing)) = (before, &self.typing) {
            self.stale |= !typing.is_at(&before);
        }
    }

    // 받아쓰기 ----------------------------------------------------------------

    fn start(&mut self, env: &mut JNIEnv, sample: Option<Playback>) -> JniResult<()> {
        if self.closed {
            // 늦게 온 일이다. 닫힌 키보드로는 듣지 않는다.
            return Ok(());
        }
        self.finish_hand(env)?;
        let around = self.around(env)?;
        let saved = !self.field.secret && sample.is_none();
        controller().type_into(self.field);
        if let Some(first) = controller().listen_for_keyboard(saved, sample) {
            // 마이크를 다시 눌러 이어 말하면 앞에서 넣지 않은 마침표부터 넣는다.
            let held = self.typing.as_ref().and_then(|typing| typing.held(&around.before));
            self.typing = Some(Typing::new(around, self.field, first).resume(held));
            self.stale = false;
        }
        Ok(())
    }

    /// 손으로 조합하던 글을 확정한다. 그대로 두면 말한 글이 그 글을 덮는다.
    fn finish_hand(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        for action in self.scene.keys().finish().to_vec() {
            self.act(env, action)?;
        }
        Ok(())
    }

    /// 말한 글이 바뀌었다.
    fn hear(&mut self, env: &mut JNIEnv, segment: &Segment) -> JniResult<()> {
        let Some(typing) = self.typing.as_ref().filter(|typing| typing.expects(segment.id)) else { return Ok(()) };
        let new = !typing.shows(segment.id);
        let silent = segment.text.trim().is_empty();
        if new && silent && segment.state != SegmentState::Queued {
            // 아직 넣을 글이 없다. 키를 누르는 소리에도 구간이 열린다.
            return Ok(());
        }
        if new && silent && !self.composing.is_empty() {
            // 글이 올 때까지 자리만 잡아 두고, 손으로 조합하는 글은 끊지 않는다.
            if !typing.speaks() {
                let mut around = self.around(env)?;
                let rest = around.before.strip_suffix(self.composing.as_str()).unwrap_or_default().len();
                around.before.truncate(rest);
                self.typing.iter_mut().for_each(|typing| typing.adopt(&self.composing, around.clone()));
                self.stale = false;
            }
        } else if new {
            self.finish_hand(env)?;
        }
        if !silent && self.typing.as_ref().is_some_and(|typing| typing.holds() && typing.composed().is_empty()) {
            // 보낸 뒤 비워졌거나 커서를 옮긴 것을 시스템이 아직 알리지 않았을 수 있다.
            let before = self.text_before(env, BEFORE)?;
            let there = before.zip(self.typing.as_ref()).is_some_and(|(before, typing)| typing.held(&before).is_some());
            self.stale |= !there;
        }
        if self.stale && self.typing.as_ref().is_some_and(|typing| typing.composed().is_empty()) {
            self.stale = false;
            let around = self.around(env)?;
            self.typing.iter_mut().for_each(|typing| typing.follow(around.clone()));
        }
        let edits = self.typing.as_mut().map(|typing| typing.update(segment)).unwrap_or_default();
        if self.write(env, edits)? {
            self.scene.landed(uptime());
        }
        Ok(())
    }

    /// 말소리가 아니어서 구간이 없어졌다.
    fn unhear(&mut self, env: &mut JNIEnv, id: i32) -> JniResult<()> {
        let Some(typing) = self.typing.as_mut().filter(|typing| typing.shows(id)) else { return Ok(()) };
        let edits = typing.drop(id);
        self.write(env, edits).map(drop)
    }

    /// 이번에 말한 글을 입력란에서 없앤다.
    fn take_back(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        self.scene.set_undo(false);
        let Some(typing) = self.typing.take() else { return Ok(()) };
        // 그 사이에 사용자가 고쳤으면 그대로 둔다.
        self.write(env, typing.retract()).map(drop)
    }

    /// 키보드가 사용자에게 보이는지 여부. 시스템이 닫혔다고 알리지 않은 것까지 안다.
    fn is_shown(&self, env: &mut JNIEnv) -> JniResult<bool> {
        Ok(env.call_method(&self.service, "isInputViewShown", "()Z", &[])?.z()?
            && env.call_method(&self.view.view, "isShown", "()Z", &[])?.z()?)
    }

    /// 듣고 있으면 멈추고, 남은 글을 더 넣지 않는다.
    fn finish(&mut self) {
        (self.turn, self.missed) = (Turn::default(), Vec::new());
        if self.typing.take().is_some() {
            controller().stop_typing();
        }
    }

    fn on_event(&mut self, env: &mut JNIEnv, event: Event) -> JniResult<()> {
        let now = uptime();
        match event {
            Event::Segment(_) | Event::Dropped(_) if self.turn.waits() => self.missed.push(event),
            Event::State(state) => self.on_state(env, &state)?,
            Event::Segment(segment) => self.hear(env, &segment)?,
            Event::Dropped(id) => self.unhear(env, id)?,
            Event::Level(level) => self.scene.level(level, now),
            Event::Notice(text) => self.scene.notify(text, now),
            Event::Dictionary(entries) => self.scene.keys().set_dictionary(&entries),
            _ => {}
        }
        self.follow(env)
    }

    fn on_state(&mut self, env: &mut JNIEnv, state: &State) -> JniResult<()> {
        self.scene.set_number_row(state.settings.number_row);
        self.scene.set_speech(catalog::language_label(state.settings.language.as_deref()));
        let face = Face::of(state, allowed(Permission::Microphone));
        let last = self.scene.face().clone();
        if last == face {
            return Ok(());
        }
        let listening = matches!(face, Face::Listening { .. });
        self.keep_screen_on(env, listening)?;
        match &face {
            Face::Ready if matches!(last, Face::Listening { .. } | Face::Transcribing) => {
                if self.typing.as_ref().is_some_and(|typing| !typing.typed().is_empty()) {
                    self.scene.set_undo(!self.stale && !self.ours);
                }
                self.view.announce(env, "받아쓰기를 마쳤습니다")?;
            }
            Face::Blocked { reason, .. } => self.view.announce(env, reason)?,
            _ => {}
        }
        self.scene.set_face(face, uptime());
        Ok(())
    }

    // 화면 --------------------------------------------------------------------

    /// 화면이 시킨 일을 하고, 바뀐 화면을 그리게 하고, 다음에 깨어날 시각을 정한다.
    fn follow(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        // 글을 넣는 동안 기다리지 않도록 그리기를 먼저 예약한다.
        if self.scene.take_dirty() {
            self.view.invalidate(env)?;
        }
        let orders = self.scene.take_orders();
        let typed = orders.iter().filter(|order| matches!(order, Order::Type(_))).count();
        // 한 번에 하는 일을 묶어야 앱이 중간의 모습을 그리지 않는다.
        let batch = if typed > 1 { self.connection(env)? } else { None };
        if let Some(connection) = &batch {
            call(env, connection, "beginBatchEdit", "()Z", &[])?;
        }
        for order in orders {
            self.obey(env, order)?;
        }
        if let Some(connection) = &batch {
            call(env, connection, "endBatchEdit", "()Z", &[])?;
        }
        if self.scene.take_dirty() {
            self.view.invalidate(env)?;
        }
        if self.scene.take_resized() {
            self.view.request_layout(env)?;
        }
        if self.scene.take_renamed() {
            self.view.changed(&self.scene);
        }
        self.arm();
        Ok(())
    }

    fn obey(&mut self, env: &mut JNIEnv, order: Order) -> JniResult<()> {
        match order {
            Order::Type(action) => self.act(env, action),
            Order::Listen => self.start(env, None),
            Order::Stop => {
                controller().stop();
                Ok(())
            }
            Order::Discard => {
                controller().discard(Source::Keyboard);
                self.take_back(env)
            }
            Order::Undo => self.take_back(env),
            Order::OpenApp => self.open_app(env),
            Order::Language(index) => {
                controller().change([Change::Language(LANGUAGES[index].code.map(str::to_owned))]);
                Ok(())
            }
            Order::Tap => self.buzz(env, None),
            Order::Feel(haptic) => self.buzz(env, Some(haptic)),
        }
    }

    /// `feel`이 `None`이면 키를 누른 것이다.
    fn buzz(&self, env: &mut JNIEnv, feel: Option<Haptic>) -> JniResult<()> {
        self.buzzer.as_ref().map_or(Ok(()), |buzzer| buzzer.play(env, feel))
    }

    /// 길게 누르기나 파형처럼 시간이 지나야 하는 일을 예약한다.
    fn arm(&mut self) {
        let Some(at) = self.scene.wake().filter(|_| !self.closed) else { return self.armed = None };
        if self.armed == Some(at) {
            return;
        }
        self.armed = Some(at);
        post(at.saturating_sub(uptime()), move |env| {
            with_keyboard(env, |keyboard, env| {
                if keyboard.armed != Some(at) {
                    return Ok(());
                }
                keyboard.armed = None;
                keyboard.scene.tick(uptime().max(at));
                keyboard.follow(env)
            });
            Ok(())
        });
    }

    fn open_app(&self, env: &mut JNIEnv) -> JniResult<()> {
        // Intent.FLAG_ACTIVITY_NEW_TASK
        const NEW_TASK: i32 = 0x1000_0000;
        let intent = service::intent(env, &self.service, service::ACTIVITY, None)?;
        call(env, &intent, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(NEW_TASK)])?;
        call(env, &self.service, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])
    }

    /// 입력란이 열렸다. `again`이면 앱이 같은 입력란을 다시 읽게 한 것이다.
    fn open_field(&mut self, env: &mut JNIEnv, info: &JObject, again: bool) -> JniResult<()> {
        // 새 칸을 읽다가 오류가 나도 앞의 칸에 말하던 글이 여기에 들어가지 않도록 받아쓰던 글부터 뺀다.
        let typing = self.typing.take();
        let missed = std::mem::take(&mut self.missed);
        let renewed = std::mem::take(&mut self.renewed);
        let turned = self.turn.open(uptime());
        self.closed = false;
        let link = self.connection(env)?;
        let same = match (&self.link, &link) {
            (Some(last), Some(link)) => env.is_same_object(last, link)?,
            _ => false,
        };
        // 키보드의 화면만 새로 만들었다. 앱이 화면을 다시 만드는 중이라 입력란이 답하지 못할 수 있다.
        let untouched = renewed && same;
        self.link = link.map(|link| env.new_global_ref(link)).transpose()?;
        let mut value = |name: &str| env.get_field(info, name, "I")?.i();
        let field_id = value("fieldId")?;
        let (input_type, ime_options) = (value("inputType")?, value("imeOptions")?);
        let cursor = Cursor { start: value("initialSelStart")?, end: value("initialSelEnd")?, composed: -1 };
        let package = env.get_field(info, "packageName", "Ljava/lang/String;")?.l()?;
        let package = if package.is_null() { String::new() } else { to_text(env, &package)? };
        self.ours = package == PACKAGE;
        let mut editor = Editor::from_editor(input_type, ime_options);
        editor.field.chat = is_chat(&package) && controller().view.settings().drop_stop;
        let site = Site { package, field_id, input_type, secret: editor.field.secret };
        let mut stays = self.site.stays(&site, again || turned);
        (self.site, self.field) = (site, editor.field);
        self.composing.clear();
        let typing = typing.filter(|_| stays);
        let listening = typing.is_some();
        if typing.is_none() {
            // 글을 읽는 동안에도 녹음이 이어지지 않게 먼저 멈춘다.
            controller().stop_typing();
            if self.field.secret && !stays {
                controller().abandon_typing();
            }
        }
        let read = self.text_before(env, BEFORE).unwrap_or_else(|e| {
            error!("Verbatim", "keyboard: {}", describe(env, e));
            None
        });
        // 읽지 못했으면 앱이 입력란을 열면서 알려 준 글을 쓴다.
        let told = read.is_none();
        let read = match read {
            None => self.initial_text(env, info)?,
            read => read,
        };
        let edits = typing.and_then(|mut typing| {
            let reading = match &read {
                _ if untouched => Reading::Untouched,
                Some(before) if told && self.ours => Reading::Told(before),
                Some(before) => Reading::Text(before),
                None => Reading::Failed,
            };
            let next = controller().next_typed();
            let edits = match again || untouched {
                true => typing.reopen(self.field, reading, next),
                false => typing.rejoin(self.field, reading, next)?,
            };
            if let Some(before) = read.as_deref().filter(|_| untouched && !told && self.stale)
                && !typing.speaks()
            {
                // 앱이 화면을 다시 만들면 이 글로 같은 칸인지 알아본다.
                typing.follow(before);
            }
            // 커서 뒤는 읽지 않았으므로 다음에 말한 글을 새 자리에 넣을 때 앞뒤를 다시 읽는다.
            self.stale |= typing.typed().is_empty() && typing.composed().is_empty();
            self.typing = Some(typing);
            Some(edits)
        });
        if stays && listening && self.typing.is_none() {
            // 화면을 돌린 사이에 다른 칸으로 옮겼다.
            stays = false;
            controller().stop_typing();
            if self.field.secret {
                controller().abandon_typing();
            }
        }
        // EditorInfo.IME_FLAG_NO_ENTER_ACTION
        const NO_ENTER_ACTION: i32 = 0x4000_0000;
        let label = env.get_field(info, "actionLabel", "Ljava/lang/CharSequence;")?.l()?;
        let named = !label.is_null() && ime_options & NO_ENTER_ACTION == 0;
        self.action = if named { Some(env.get_field(info, "actionId", "I")?.i()?) } else { None };
        editor.submits |= named;
        let (mode, language) = self.subtype(env)?;
        editor.latin |= language.starts_with("en") || self.hinted(env, info)?.starts_with("en");
        let voice = match renewed {
            true => self.voice,
            false if again || stays && turned => self.scene.choice().unwrap_or(self.voice),
            false => self.voice || mode == "voice",
        };
        if read.is_some() || !renewed {
            self.tail.set(read.as_ref().and_then(|before| before.chars().last()));
        }
        let before = read.unwrap_or_default();
        self.write(env, edits.unwrap_or_default())?;
        self.scene.set_still(view::is_still(env)?);
        let enter = Enter::from_editor(ime_options, editor.submits);
        self.scene.open(editor, &before, cursor, enter, voice);
        for event in missed {
            self.on_event(env, event)?;
        }
        self.follow(env)
    }

    /// 앱이 입력란을 열면서 함께 알려 준, 커서 앞의 글.
    fn initial_text(&self, env: &mut JNIEnv, info: &JObject) -> JniResult<Option<String>> {
        let arguments = [JValue::Int(BEFORE as i32), JValue::Int(0)];
        let form = "(II)Ljava/lang/CharSequence;";
        let text = env.call_method(info, "getInitialTextBeforeCursor", form, &arguments)?.l()?;
        if text.is_null() { Ok(None) } else { to_text(env, &text).map(Some) }
    }

    /// 시스템에서 고른 이 키보드의 종류와 언어. 다른 키보드의 마이크 키로 열었으면 종류가 `voice`다.
    fn subtype(&self, env: &mut JNIEnv) -> JniResult<(String, String)> {
        let manager = system_service(env, &self.service, "input_method")?;
        let form = "()Landroid/view/inputmethod/InputMethodSubtype;";
        let subtype = env.call_method(&manager, "getCurrentInputMethodSubtype", form, &[])?.l()?;
        if subtype.is_null() {
            return Ok(Default::default());
        }
        let mut read = |method| {
            let text = env.call_method(&subtype, method, "()Ljava/lang/String;", &[])?.l()?;
            if text.is_null() { Ok(String::new()) } else { to_text(env, &text) }
        };
        Ok((read("getMode")?, read("getLanguageTag")?))
    }

    /// 앱이 이 입력란에 적기를 바라는 언어. 알리지 않았으면 비어 있다.
    fn hinted(&self, env: &mut JNIEnv, info: &JObject) -> JniResult<String> {
        let locales = env.get_field(info, "hintLocales", "Landroid/os/LocaleList;")?.l()?;
        if locales.is_null() || env.call_method(&locales, "isEmpty", "()Z", &[])?.z()? {
            return Ok(String::new());
        }
        let locale = env.call_method(&locales, "get", "(I)Ljava/util/Locale;", &[JValue::Int(0)])?.l()?;
        let language = env.call_method(&locale, "getLanguage", "()Ljava/lang/String;", &[])?.l()?;
        to_text(env, &language)
    }

    /// 마지막에 쓴 판과 자판이 배운 것을 저장한다.
    fn save(&mut self) {
        if let Some(voice) = self.scene.choice().filter(|voice| *voice != self.voice) {
            self.voice = voice;
            if let Err(e) = prefs::write(&self.folder.join(VOICE), &voice) {
                error!("Verbatim", "keyboard: {e}");
            }
        }
        controller().save_learned();
    }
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
    // 앱은 화면을 여는 동안 입력란을 두 번 열기도 한다. 그 사이에 시작하면 두 번째로 열 때 멈춘다.
    const SETTLED: u64 = 1000;
    post(SETTLED, move |env| {
        with_keyboard(env, |keyboard, env| {
            keyboard.start(env, Some(playback))?;
            keyboard.follow(env)
        });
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
    let mut last = KEYBOARD.take();
    if let Some(last) = &mut last {
        // 조합하던 글을 확정해 두지 않으면 새 키보드가 처음 조합하는 글이 그 글을 덮는다. 마지막 낱말도 이때 배운다.
        if let Err(e) = last.finish_hand(env) {
            error!("Verbatim", "keyboard: {}", describe(env, e));
        }
        last.save();
    }
    let mut keyboard = Keyboard::open(env, service).inspect_err(|_| controller().stop_typing())?;
    if let Some(last) = last {
        keyboard.succeed(env, last).inspect_err(|_| controller().stop_typing())?;
    }
    let root = env.new_local_ref(keyboard.view.view.as_obj())?;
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
    with_keyboard(&mut env, |keyboard, env| keyboard.view.request_insets(env));
    with_keyboard(&mut env, |keyboard, env| {
        // 어떤 칸인지 읽지 못했으면 비밀번호 칸일 수 있으므로 앞의 칸에서 하던 받아쓰기를 이어 가지 않는다.
        keyboard.open_field(env, &editor, restarting != 0).inspect_err(|_| {
            keyboard.typing = None;
            controller().stop_typing();
            controller().abandon_typing();
        })
    });
    controller().set_keyboard(Some(Box::new(|event| {
        post(0, |env| {
            let listens = matches!(event, Event::Level(_));
            with_keyboard(env, |keyboard, env| env.with_local_frame(64, |env| keyboard.on_event(env, event)));
            if listens && is_lost(env) {
                error!("Verbatim", "keyboard: it was listening without being seen");
                close(env, false);
            }
            Ok(())
        });
    })));
}

/// 키보드의 화면이 없거나 한동안 보이지 않았는지 여부. 듣는 동안 입력의 크기가 올 때마다 묻는다.
fn is_lost(env: &mut JNIEnv) -> bool {
    let mut lost = true;
    with_keyboard(env, |keyboard, env| {
        // 물을 수 없으면 보이지 않는 것으로 센다.
        let shown = keyboard.is_shown(env);
        lost = keyboard.watch.check(*shown.as_ref().unwrap_or(&false), uptime());
        shown.map(drop)
    });
    lost
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onUpdateSelection")]
extern "system" fn on_update_selection(
    mut env: JNIEnv,
    service: JObject,
    old_start: jint,
    old_end: jint,
    start: jint,
    end: jint,
    composed_start: jint,
    composed_end: jint,
) {
    let arguments = [old_start, old_end, start, end, composed_start, composed_end].map(JValue::Int);
    run_parent(&mut env, &service, "onUpdateSelection", "(IIIIII)V", &arguments);
    with_keyboard(&mut env, |keyboard, env| keyboard.select(env, Cursor { start, end, composed: composed_end }));
}

/// 듣던 것을 멈추고, 조합하던 글을 확정하고, 배운 것을 저장한다.
///
/// `turning`이면 화면을 돌린 직후에 닫힌 입력란은 [`HELD`]만큼 기다린다. 그 안에 받아쓰던 칸이 다시 열리면 이어 간다.
fn close(env: &mut JNIEnv, turning: bool) {
    let mut waits = false;
    with_keyboard(env, |keyboard, _| {
        waits = turning && keyboard.typing.is_some() && keyboard.turn.close(uptime());
        Ok(())
    });
    if !waits {
        controller().set_keyboard(None);
    }
    with_keyboard(env, |keyboard, env| {
        (keyboard.closed, keyboard.armed) = (true, None);
        if !waits {
            keyboard.finish();
        }
        let finished = keyboard.finish_hand(env);
        keyboard.scene.keys().leave();
        keyboard.scene.cancel(uptime());
        keyboard.scene.take_orders();
        keyboard.save();
        finished
    });
    if waits {
        return post(HELD, |env| {
            if peek(|keyboard| keyboard.turn.lapsed(uptime())) == Some(true) {
                close(env, false);
            }
            Ok(())
        });
    }
    // 키보드의 화면이 없어도 듣고 있을 수 있다.
    controller().stop_typing();
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onFinishInputView")]
extern "system" fn on_finish_input_view(mut env: JNIEnv, service: JObject, finishing: jboolean) {
    close(&mut env, true);
    let arguments = [JValue::Bool(finishing)];
    run_parent(&mut env, &service, "onFinishInputView", "(Z)V", &arguments);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onDestroy")]
extern "system" fn on_destroy(mut env: JNIEnv, service: JObject) {
    // 듣는 중에 다른 키보드로 바꾸면 onFinishInputView보다 먼저 올 수 있다.
    close(&mut env, false);
    KEYBOARD.set(None);
    run_parent(&mut env, &service, "onDestroy", "()V", &[]);
}

/// 이 파일의 함수로 바꾼 메서드의 원래 동작.
fn run_parent(env: &mut JNIEnv, service: &JObject, name: &str, form: &str, arguments: &[JValue]) {
    if let Err(e) = call_parent(env, service, SERVICE, name, form, arguments) {
        error!("Verbatim", "keyboard: {}", describe(env, e));
    }
}

#[unsafe(export_name = "Java_dev_verbatim_demo_KeyTasks_handleMessage")]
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
