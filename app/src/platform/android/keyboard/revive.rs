//! 음성 키보드를 다루다 panic이 났을 때, 앱을 끝내지 않고 키보드를 새로 만든다.
//!
//! 도중에 끝난 일은 반쯤 바뀐 값을 남긴다. 어느 값이 온전한지 알 수 없으므로 [`Keyboard`]를 통째로 버리고, 입력란은 처음 여는 것처럼 다시
//! 연다. 이미 들어간 글은 그대로 두고, 듣던 것은 멈춘다. 그때까지 한 말은 전사되어 기록에 남지만 입력란에는 들어가지 않는다.
//!
//! 되살리지 못하면 앱을 끝낸다. 시스템이 키보드를 다시 시작한다.
//!
//! `panic-switch` feature를 켜고 빌드하면 [`stumble`]이 일부러 panic을 낸다. 앱 내부 저장소의 `files/panic`에 `hear`, `touch`, `draw`,
//! `batch`, `open`, `create` 가운데 하나를 적으면 다음에 그 일을 할 때 한 번 낸다. 뒤에 `!`를 붙이면 할 때마다 낸다.

use std::cell::Cell;

use jni::{JNIEnv, errors::Result as JniResult, objects::JObject};
use verbatim_core::guard::Falls;
use verbatim_engine::{error, info};

use super::{KEYBOARD, Keyboard, TASKS, call, create, describe, enter, post, uptime, with_keyboard};
use crate::controller;

const NOTICE: &str = "문제가 생겨 받아쓰기를 끝냈습니다";

/// 되살아난 뒤 이만큼(ms) 안에 여는 입력란마다 알린다. 화면을 돌리면 앱이 입력란을 거듭 열고, 그때마다 앞의 알림이 없어진다.
const TELLING: u64 = 5000;

thread_local! {
    static FALLS: Cell<Falls> = Cell::default();
    /// 지금 하는 일에서 시작하고 끝내지 않은 묶음 편집의 수. 끝내지 않으면 앱이 입력란을 갱신하지 않는다.
    static BATCHES: Cell<u32> = const { Cell::new(0) };
    /// 버린 키보드를 대신할 것을 아직 만들지 않았는지 여부.
    static REPLACING: Cell<bool> = const { Cell::new(false) };
    /// 받아쓰기가 끝났다고 알리는 때의 끝.
    static TELLS: Cell<u64> = const { Cell::new(0) };
    /// 마지막으로 보인 판이 음성 판인지 여부. 버린 키보드는 입력란을 열기 전일 수 있어 그것에 묻지 않는다.
    static VOICE: Cell<Option<bool>> = const { Cell::new(None) };
    /// 다음에 만드는 키보드가 이어받을 판.
    static INHERITS: Cell<Option<bool>> = const { Cell::new(None) };
}

/// 버리는 키보드가 하던 일.
#[derive(Default)]
pub struct Doing {
    /// 글을 남기면 안 되는 입력란인지 여부.
    secret: bool,
    /// 받아쓰거나 고치는 중인지 여부. 입력란을 여는 도중에는 받아쓰던 글을 빼 두므로 거짓일 수 있다.
    dictates: bool,
    /// 언어 모델에 맡긴 물음의 번호. 멈추지 않으면 늦게 온 답이 새 키보드의 물음의 답으로 쓰일 수 있다.
    questions: [Option<u64>; 2],
}

impl Doing {
    pub fn of(keyboard: &Keyboard) -> Self {
        Self {
            secret: keyboard.field.secret,
            dictates: keyboard.typing.is_some() || keyboard.fixing.is_some() || keyboard.asking.is_some(),
            questions: [keyboard.question, keyboard.tidy_question.map(|(_, question)| question)],
        }
    }
}

/// 키보드로 할 일을 시작한다. 묶음 편집은 그 안에서 시작하고 끝낸다.
pub fn begin() {
    BATCHES.set(0);
}

/// 묶음 편집을 시작했거나(`true`) 끝낸다.
pub fn batch(begins: bool) {
    let open = BATCHES.get();
    BATCHES.set(if begins { open + 1 } else { open.saturating_sub(1) });
}

pub fn is_replacing() -> bool {
    REPLACING.get()
}

/// 지금 보이는 판이 음성 판인지 여부. 비밀번호와 숫자를 적는 곳이면 `None`이고, 앞의 것을 그대로 기억한다.
pub fn remember(voice: Option<bool>) {
    VOICE.set(voice.or(VOICE.get()));
}

/// 키보드를 만들었다. 버린 것을 대신하면 쓰던 판을 이어받는다.
pub fn made(keyboard: &mut Keyboard) {
    REPLACING.set(false);
    if let Some(voice) = INHERITS.take() {
        keyboard.voice = voice;
    }
}

/// 시스템이 키보드의 서비스를 끝냈다. 버린 키보드를 대신할 것을 만들지 않는다.
pub fn forget() {
    REPLACING.set(false);
    TELLS.set(0);
    INHERITS.set(None);
}

/// 키보드로 일하다가 panic이 났다. 그 키보드를 버리고 다음 차례에 새로 만든다.
pub fn replace(env: &mut JNIEnv) {
    let last = KEYBOARD.with(|keyboard| keyboard.try_borrow_mut().ok()?.take());
    let Some(last) = last else { end("there is no keyboard to replace") };
    let service = last.service.clone();
    give_up(env, &service, &Doing::of(&last));
    drop(last);
    REPLACING.set(true);
    post(0, move |env| {
        // 그 사이에 시스템이 새로 만들게 했거나 서비스를 끝냈을 수 있다.
        if !is_replacing() {
            return Ok(());
        }
        if let Err(e) = open_again(env, &service) {
            error!("Verbatim", "keyboard: {}", describe(env, e));
            end("the keyboard cannot be made again");
        }
        Ok(())
    });
}

/// 하던 일을 끝내고, 입력란을 새 키보드가 쓸 수 있는 상태로 둔다. 되살리면 안 되면 앱을 끝낸다.
pub fn give_up(env: &mut JNIEnv, service: &JObject, doing: &Doing) {
    let mut falls = FALLS.get();
    if !falls.rises(uptime()) {
        end("it happened again");
    }
    FALLS.set(falls);
    if controller().is_broken() || TASKS.is_poisoned() {
        end("a lock was held");
    }
    info!("Verbatim", "keyboard: making it again");
    INHERITS.set(VOICE.get());
    if doing.dictates || controller().is_typing() {
        TELLS.set(uptime() + TELLING);
    }
    // panic이 나기 전에 난 Java의 오류가 남아 있으면 아래의 호출이 모두 실패한다.
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    if let Err(e) = release_field(env, service) {
        error!("Verbatim", "keyboard: {}", describe(env, e));
    }
    controller().stop_typing();
    if doing.secret {
        controller().abandon_typing();
    }
    doing.questions.into_iter().flatten().for_each(|question| controller().stop_writer(question));
}

/// 시작한 묶음 편집을 끝내고 밑줄 친 글을 확정한다. 밑줄을 두면 새 키보드가 처음 조합하는 글이 그 글을 덮는다.
fn release_field(env: &mut JNIEnv, service: &JObject) -> JniResult<()> {
    let form = "()Landroid/view/inputmethod/InputConnection;";
    let connection = env.call_method(service, "getCurrentInputConnection", form, &[])?.l()?;
    if connection.is_null() {
        return Ok(());
    }
    for _ in 0..BATCHES.take() {
        call(env, &connection, "endBatchEdit", "()Z", &[])?;
    }
    call(env, &connection, "finishComposingText", "()Z", &[])
}

/// 키보드를 새로 만들어 끼우고, 보이고 있으면 입력란을 다시 연다. 시스템은 끼운 것을 보고 입력란을 다시 알려 주지 않는다.
fn open_again(env: &mut JNIEnv, service: &JObject) -> JniResult<()> {
    let root = create(env, service)?;
    call(env, service, "setInputView", "(Landroid/view/View;)V", &[(&root).into()])?;
    if !env.call_method(service, "isInputViewShown", "()Z", &[])?.z()? {
        return Ok(());
    }
    let form = "()Landroid/view/inputmethod/EditorInfo;";
    let editor = env.call_method(service, "getCurrentInputEditorInfo", form, &[])?.l()?;
    if !editor.is_null() {
        enter(env, &editor, false);
    }
    Ok(())
}

/// 입력란을 연 뒤에 부른다. 받아쓰다가 되살아났으면 받아쓰기가 끝났다고 알린다.
pub fn tell(env: &mut JNIEnv) {
    if uptime() < TELLS.get() {
        with_keyboard(env, |keyboard, env| {
            keyboard.scene.notify(NOTICE.to_owned(), uptime());
            keyboard.follow(env)
        });
    }
}

/// 다시 듣기 시작했으므로, 앞의 받아쓰기가 끝났다고 더 알리지 않는다.
pub fn hush() {
    TELLS.set(0);
}

/// 앱을 끝낸다. 감싸지 않은 panic으로 끝내야 panic으로 끝났다는 것이 다음 실행에 전해진다.
fn end(why: &str) -> ! {
    error!("Verbatim", "keyboard: ending the app, {why}");
    panic!("{why}")
}

/// `place`에서 일부러 panic을 낸다.
#[cfg(feature = "panic-switch")]
pub fn stumble(place: &str) {
    let switch = super::super::dirs().files.join("panic");
    let Ok(order) = std::fs::read_to_string(&switch) else { return };
    let (wanted, always) = order.trim().strip_suffix('!').map_or((order.trim(), false), |wanted| (wanted, true));
    if wanted == place {
        if !always {
            let _ = std::fs::remove_file(&switch);
        }
        panic!("asked to");
    }
}

#[cfg(not(feature = "panic-switch"))]
pub fn stumble(_: &str) {}
