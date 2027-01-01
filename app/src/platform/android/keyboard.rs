//! 다른 앱의 입력란에 말하거나 쳐서 적는 음성 키보드.
//!
//! 사용자가 입력란을 누르면 시스템이 이 서비스에 키보드의 화면을 요청한다. 화면은 View 하나에 직접
//! 그린다. 무엇을 그리고 누르면 무엇을 할지는 [`Scene`]이 정하고, 이 파일은 그 결과를 입력란과 앱에
//! 옮긴다. 클래스 파일은 xtask가 만들고(xtask/src/class.rs), 메서드는 이 파일과 `keyboard/view.rs`의 함수다. View와 입력란은
//! 커서의 자리를 부탁하는 것([`ask_caret`]) 말고는 메인 스레드에서만 다룬다.

mod buzz;
mod inline;
mod pen;
mod revive;
mod view;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, OnceLock, mpsc},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use jni::{
    JNIEnv,
    errors::Result as JniResult,
    objects::{GlobalRef, JObject, JObjectArray, JString, JValue},
    sys::{jboolean, jint},
};
use verbatim_core::{
    appearance::Appearance,
    catalog::{self, LANGUAGES},
    clip::{self, Paste, Preview},
    guard::guard,
    habits::TalkPermit,
    haptic::Haptic,
    ipc::Event,
    keyboard::{
        ASKED, BEFORE, Edit, Face, Field, HELD, Parting, Reading, Setup, Site, Turn, Typing, Watch,
        arranging::Room,
        asking::{Asking, Model, Proposal},
        card::Card,
        caret::{Caret, PLACING, Spot},
        caution::Caution,
        completion::Completion,
        fixing::{Fixed, Fixing, Miss, Outcome, Undo, Unread},
        flick::{Flicks, upright},
        hand::Seat,
        hinting::Hinting,
        leaving::Leaving,
        left_out::LeftOut,
        listing::Listing,
        marks::Marks,
        nearest,
        pen::{Grip, Line, Pen, SLOW, Tidied, Written},
        resuming::Resuming,
        returning::Pressed,
        scene::{Caption, Enter, Order, Scene, Shape, Tap, Target},
        sending::{self, Sending, is_enter},
        spacing::{AFTER, Around, LIST, Style},
        swap::{
            Left, Paper, Place, Put, Seen, Swap, ending, pick_behind, reach_end, underline_behind, underline_last_line,
        },
        tidying::{Answer, Ear, Step as TidyStep, Tidying},
        trail::{self, Sent, Trail},
        watching::Watching,
    },
    keys::{Action, Carried, Cursor, Editor, Gestures, Hangul, Standing, Swiped},
    lessons::Change as WordChange,
    manner,
    phrases::{self, Phrase},
    polish,
    record::{Keep, Source},
    rewrite, say, screenshot,
    settings::{Change, Settings},
    state::{Segment, SegmentState, State},
    vad::VadConfig,
    writer::{Reply, Status, Step},
};
use verbatim_engine::{error, info};

use self::{
    buzz::{Buzzer, Feel},
    view::View,
};
use super::{
    APP, App, Permission, allowed, call_parent, describe, load_class,
    motion::{GYROSCOPE, Motion, Rate, watch_sensors},
    screenshots, service, system_service, to_text,
};
use crate::{audio::Playback, controller, prefs};

const SERVICE: &str = "android/inputmethodservice/InputMethodService";
const PACKAGE: &str = "dev.verbatim.demo";
const CLASS: &str = "dev.verbatim.demo.VoiceKeyboard";

/// 마지막에 음성 판을 썼는지 여부를 적는 파일. 앱 내부 저장소에 둔다.
const VOICE: &str = "keyboard-voice.json";
/// 마지막으로 알아낸 손과 버튼을 끌어다 둔 자리.
const SEAT: &str = "keyboard-seat.json";

/// 부르는 말을 자주 쓰는 글로 바꾸거나, 바꾼 것을 확인하려고 기다리는 가장 긴 시간(ms). 그동안 뒤에 말한 글을 넣지 않는다.
const CALLING: u64 = 2000;

/// 말이 끝나거나 다시 받아쓴 뒤, 언어를 바꿔 다시 받아쓸 수 있는 시간(ms). 그 뒤에는 소리를 지운다.
const ECHO: u64 = 60_000;

thread_local! {
    /// 열려 있는 키보드. 메인 스레드에만 있다.
    static KEYBOARD: RefCell<Option<Keyboard>> = const { RefCell::new(None) };
}

struct Keyboard {
    service: GlobalRef,
    /// 넣은 글의 뒤를 앱이 채웠는지 여부.
    completion: Completion,
    /// 줄 전체를 고치려고 커서를 옮겼으면 옮기기 전과 뒤의 자리.
    came_from: Option<(i32, i32)>,
    view: View,
    /// 진동 장치를 쓸 수 없으면 `None`.
    buzzer: Option<Buzzer>,
    scene: Scene,
    shape: Shape,
    /// 휴대폰을 옆으로 돌리는 것을 보고 있으면 그때의 화면의 방향과 센서. 자이로가 없는 기기에서는 센서가 `None`이다.
    flicks: Option<(i32, Option<Motion>)>,
    /// 앱 내부 저장소.
    folder: PathBuf,
    /// 마지막에 음성 판을 썼는지 여부.
    voice: bool,
    /// 저장해 둔 버튼의 자리.
    seat: Seat,
    /// 지금 적는 입력란.
    field: Field,
    site: Site,
    /// 입력란의 안내 글과 이름. 번호가 같은 칸을 가린다.
    hint: String,
    /// 웹의 칸에서, 말한 글이 아직 보이지 않을 때 받은 커서의 자리와 그때 칸에 있던 글.
    spot: Option<Spot>,
    /// 고리를 띄워 입력란의 자리를 받고 있는지 여부.
    floats: bool,
    /// 뒤로 가기를 먼저 받고 있는지 여부.
    catches: bool,
    /// 커서의 자리를 알려 달라고 했는지 여부.
    placed: bool,
    /// 다시 열린 웹의 칸이 받아쓰던 칸인지, 커서의 자리가 오기를 기다린다. 그동안 온 결과는 `missed`에 둔다.
    placing: Option<Placing>,
    /// 듣는 동안 손으로 친 때. 엔터를 받은 웹페이지는 칸을 비우고 다시 열기도 한다.
    struck: Option<u64>,
    /// 이 칸이 비어 있을 때 커서가 있던 자리. 페이지가 보낸 글을 비우면 커서가 여기로 돌아온다.
    home: Option<Caret>,
    /// 칸이 빈 채로 열린 뒤 아직 아무 글도 들어가지 않았는지 여부.
    blank: bool,
    /// 엔터를 친 때. 듣지 않는 동안에 친 것도 센다.
    sent: Option<u64>,
    /// 말하는 중에 눌러 미룬 보내기.
    sending: Option<Sending>,
    /// 미뤘던 보내기를 한 때.
    sent_late: Option<u64>,
    /// 칸을 떠나 넣지 못한 말.
    left_out: LeftOut,
    /// 듣기 시작할 때 앱이 멈춰 있었는지 여부. 그사이에 다른 칸을 눌렀을 수 있다.
    stuck: bool,
    /// 앱이 엔터에 따로 이름을 붙인 동작의 번호.
    action: Option<i32>,
    /// 마지막으로 받은 설정의 화면 모드.
    appearance: Appearance,
    /// 이 앱의 입력란인지 여부. 키보드와 앱의 화면이 같은 스레드를 쓰므로, 입력란을 읽으려고 기다리면 답을 받지 못하고 멈춘다.
    ours: bool,
    /// 이 입력란이 글 말고 받는 것의 종류. 예: `image/*`.
    accepted: Vec<String>,
    /// 마지막으로 붙여넣은 것이 클립보드에 들어간 시각(epoch ms).
    pasted: Option<u64>,
    /// 말하기 시작할 때 커서 앞의 글을 읽을 수 있었는지 여부.
    readable: bool,
    /// 마지막으로 넣은 글의 끝 글자. 입력란을 읽을 수 없을 때 쓴다.
    tail: Cell<Option<char>>,
    /// 방금 입력란에 보낸 말한 글.
    trail: Trail,
    /// 지금 받아쓰는 글. 입력란이 바뀌면 더 넣지 않는다.
    typing: Option<Typing>,
    /// 떠난 입력란에 넣지 않고 둔 끝 마침표.
    leaving: Leaving,
    /// 입력란에 넣은 `- ` 목록.
    listing: Listing,
    /// 지시를 듣고 있는, 글을 고치는 일.
    fixing: Option<Fixing>,
    /// 언어 모델의 답을 기다리는 지시.
    asking: Option<Asking>,
    /// 언어 모델에 맡긴 물음의 번호.
    question: Option<u64>,
    /// 말이 끝난 글을 저절로 다듬는 일.
    tidying: Tidying,
    /// 뒤가 빠졌거나 틀렸을 수 있는 구간이 있었다고 알리는 안내.
    caution: Caution,
    /// 정리한 글을 넣었지만 들어갔는지 읽지 못했으면 그 글과, 넣지 않은 마침표.
    unsure: Option<Unsure>,
    /// 부르는 말을 확정했지만 아직 등록한 글로 바꾸지 못했으면 그것. 앱이 입력란을 다시 여느라 답하지 않았으면 다시 해 본다.
    calling: Option<Calling>,
    /// 등록한 글을 넣었지만 들어갔는지 읽지 못했으면, 더 기다리지 않는 시각. 그때까지 뒤에 말한 글을 넣지 않는다.
    called: Option<u64>,
    /// 듣는 동안 정리하거나 되돌린 글이 들어갔는지 읽지 못했으면, 더 기다리지 않는 시각. 그때까지 이어 말한 글을 넣지 않는다.
    holds: Option<u64>,
    /// 이 입력란의 글에서 낱말을 배워도 되는지 여부.
    learns: bool,
    /// 말투를 배워도 되는 칸이면 있다.
    talk: Option<TalkPermit>,
    /// 이번에 말한 글을 말투로 바꿔 보았는지 여부.
    wore: bool,
    /// 말해서 넣은 글을 사용자가 이어서 고치는지 보는 일.
    watching: Watching,
    /// 자주 쓰는 글.
    phrases: Vec<Phrase>,
    /// 이 입력란이 글 전체를 늦지 않게 알려 주는지 여부. 이번 받아쓰기에서 아직 읽어 보지 않았으면 `None`.
    whole: Option<bool>,
    /// `whole`을 듣는 동안 쟀는지 여부. 언어 모델과 겹쳐 늦었을 수 있으므로, 거짓이면 말이 끝난 뒤에 한 번 다시 잰다.
    rushed: bool,
    /// 줄을 나눈 글을 받지 않은 앱의 패키지.
    unlined: Vec<String>,
    /// 지금의 웹페이지 칸이 줄을 나눈 글을 받지 않았는지 여부. 페이지마다 편집기가 다르므로 브라우저 전체로 기억하지 않는다.
    unlined_page: bool,
    /// 언어 모델에 맡긴, 다듬는 글의 번호와 물음의 번호.
    tidy_question: Option<(u64, u64)>,
    /// 소리가 났지만 아직 글이 없는 구간.
    unheard: Vec<i32>,
    /// 이번에 말하는 글을 다듬으려고 언어 모델을 열게 했는지 여부. 다듬지 않으면 `None`.
    warmed: Option<bool>,
    pen: Pen,
    /// 사전의 단어.
    words: Vec<String>,
    /// 자동 시험에서 언어 모델의 답 대신 쓰는 글.
    answer: Option<String>,
    again: Again,
    /// 지금 칸에 있는 말한 글을 받아쓸 때의 "말하는 언어". 구간에 적힌 언어는 들은 글을 보고 정한 것이라 이것과 다를 수 있다.
    tongue: Option<String>,
    /// 다른 언어로 다시 받아쓴 횟수. 마지막 것의 번호다.
    agains: u64,
    /// 소리를 지우기로 한 횟수. 마지막으로 정한 것만 지운다.
    fades: u64,
    /// 이어서 고친 글. 먼저 고친 것부터 있고, 되돌릴 수 있는 동안만 있다.
    fixed: Vec<Reversible>,
    /// 받아쓴 말을 사전의 단어로 바꾸는 제안.
    hinting: Hinting,
    /// 글을 바꾸다가 연결이 끊겨 확인하지 못한 채 두고 온 것.
    left: Option<Left>,
    /// 글을 바꾸는 사이에 앱이 칸을 비워 없어진 글. 보낸 것일 수 있으므로 사용자가 되돌리기를 눌러야 다시 넣는다.
    lost: Option<String>,
    /// 선택한 범위의 길이(UTF-16). 선택하지 않았으면 `None`.
    selected: Option<usize>,
    /// 손으로 조합하고 있는 글.
    composing: String,
    /// 입력란이 다시 열렸을 때 조합을 이어 가는 일.
    resuming: Resuming,
    /// 키보드가 닫히거나 화면을 새로 만들 때 조합하던 글. 화면을 돌리거나 접고 펴면 앱이 곧 같은 입력란을 새로 연다.
    carried: Option<Carry>,
    /// 손으로 치거나 커서를 옮겨서, 받아쓴 글을 이을 자리를 다시 읽어야 하는지 여부.
    stale: bool,
    /// 화면의 방향이나 모드가 바뀌어 새로 만들었고, 아직 입력란을 다시 읽지 않았는지 여부.
    renewed: bool,
    /// 화면을 돌린 뒤 앱이 처음 연 입력란을 막 열었는지 여부.
    first: bool,
    turn: Turn,
    /// 화면을 돌린 뒤 키보드를 다시 보여 달라고 한 때와, 그때 받아쓰던 칸.
    asked: Option<(u64, Site)>,
    /// 화면을 돌려 닫힐 때 받아쓰거나 고치는 중이었는지 여부. 그때만 키보드를 다시 보여 달라고 한다.
    busy: bool,
    /// 화면을 돌려 입력란이 닫힐 때 듣던 지시를 버렸고, 아직 알리지 않았는지 여부.
    dropped: bool,
    /// 녹음을 허용하지 않은 채 누른 마이크. 듣기 시작하면 비운다.
    pressed: Option<Pressed>,
    watch: Watch,
    /// 닫힌 입력란이 다시 열리기를 기다리는 동안 바뀐, 말한 글.
    missed: Vec<Event>,
    /// 입력란과의 연결. 화면을 새로 만든 뒤에도 같으면 입력란은 그대로다.
    link: Option<GlobalRef>,
    /// 시스템이 키보드를 닫았는지 여부. 닫혀 있는 동안에는 깨어나지 않는다.
    closed: bool,
    /// 말하는 도중에 키보드만 닫혀 마지막 결과를 기다리고 있으면 그것.
    parting: Option<Parting>,
    /// [`Scene::tick`]을 부르기로 한 시각.
    armed: Option<u64>,
}

struct Reversible {
    undo: Undo,
    /// 다음 지시에 이어서 넘길 것.
    turn: rewrite::Turn,
    summary: String,
    /// 이번에 받아쓴 글을 고쳤는지 여부.
    dictated: bool,
    /// 고치기 전에 그 글의 뒤에 넣지 않은 마침표.
    held: Option<char>,
    /// 고친 글이 입력란에 들어간 것을 읽어서 확인했는지 여부.
    sure: bool,
    /// 다른 언어로 다시 받아쓴 것이면, 첫 구간의 번호와 그 전의 구간들과 [`Keyboard::tongue`].
    again: Option<(i32, Vec<Segment>, Option<String>)>,
}

/// 언어를 바꿔 방금 한 말을 다시 받아쓰는 일.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Again {
    #[default]
    None,
    /// 말이 끝나고 글을 다 넣으면 시작한다.
    Wanted,
    /// 이 번호의 답을 기다린다.
    Running(u64),
}

/// 닫힌 입력란에서 조합하던 글.
struct Carry {
    composition: Carried,
    site: Site,
    hint: String,
    /// 닫힌 시각.
    at: u64,
}

impl Carry {
    /// `now`에 열린 입력란이 닫힌 것과 같을 수 있는지 여부. 같은지는 커서 앞의 글로 마저 가린다.
    fn fits(&self, site: &Site, hint: &str, now: u64) -> bool {
        !self.is_late(now) && self.site == *site && self.hint == hint
    }

    /// 닫힌 지 오래되어 이어 갈 수 없는지 여부.
    fn is_late(&self, now: u64) -> bool {
        now.saturating_sub(self.at) >= HELD
    }
}

/// 확정했지만 아직 등록한 글로 바꾸지 못한, 부르는 말.
struct Calling {
    /// 넣은 부르는 말.
    from: String,
    /// 등록한 글.
    text: String,
    /// 이때까지 바꾸지 못하면 말한 글로 둔다.
    until: u64,
}

/// 정리한 글로 바꿨지만 들어갔는지 읽지 못한 것.
struct Unsure {
    /// 바꾸기 전에 말한 글. 그 사이에 손을 댔거나 다른 칸이면 [`Typing::typed`]가 이것과 다르다.
    from: String,
    to: String,
    held: Option<char>,
    /// 정리한 글이 아니라, 그것을 되돌린 글인지 여부.
    reverts: bool,
}

/// 입력란의 글을 바꾼 결과.
struct Swapped {
    /// 커서를 둔 자리.
    end: i32,
    /// 바꾼 뒤에 다시 읽은 글. 읽지 못했으면 넣으려던 글이다. 다음에 찾을 글은 이것이다.
    text: String,
    /// 읽어서 확인했는지 여부.
    sure: bool,
}

/// 입력란과 이어진 연결.
struct Connected<'a, 'b> {
    env: &'a mut JNIEnv<'b>,
    connection: JObject<'b>,
    /// 읽지 않는 입력란인지 여부.
    ours: bool,
    tail: &'a Cell<Option<char>>,
    trail: &'a mut Trail,
    /// 한 번에 할 일을 묶기 시작했는지 여부. 읽기만 하면 묶지 않는다.
    batched: bool,
}

impl Connected<'_, '_> {
    fn begin(&mut self) -> JniResult<()> {
        if !self.batched {
            self.call("beginBatchEdit")?;
            self.batched = true;
            revive::batch(true);
        }
        Ok(())
    }

    fn put(&mut self, method: &str, text: &str) -> JniResult<()> {
        self.begin()?;
        put(self.env, &self.connection, self.tail, method, text)
    }

    fn call(&mut self, method: &str) -> JniResult<()> {
        call(self.env, &self.connection, method, "()Z", &[])
    }
}

impl Line for Connected<'_, '_> {
    type Error = jni::errors::Error;

    fn reach_end(&mut self, text: &str) -> JniResult<bool> {
        reach_end(self, text)
    }

    fn underline_last_line(&mut self, text: &str) -> JniResult<bool> {
        underline_last_line(self, text)
    }

    fn underline_behind(&mut self, text: &str) -> JniResult<bool> {
        self.begin()?;
        underline_behind(self, text)
    }

    fn pick_behind(&mut self, before: &str, text: &str) -> JniResult<Option<bool>> {
        self.begin()?;
        pick_behind(self, before, text)
    }

    fn now(&self) -> u64 {
        uptime()
    }

    fn before(&mut self, units: usize) -> JniResult<Option<String>> {
        if self.ours { Ok(None) } else { read_near(self.env, &self.connection, "getTextBeforeCursor", units) }
    }

    fn commit(&mut self, text: &str) -> JniResult<()> {
        self.trail.send(Sent::Commit(text.to_owned()), uptime());
        self.put("commitText", text)
    }

    fn compose(&mut self, text: &str) -> JniResult<()> {
        self.trail.send(Sent::Compose(text.to_owned()), uptime());
        self.put("setComposingText", text)
    }

    fn finish(&mut self) -> JniResult<()> {
        self.begin()?;
        self.trail.send(Sent::Finish, uptime());
        self.call("finishComposingText")
    }

    fn delete(&mut self, units: usize) -> JniResult<()> {
        self.begin()?;
        self.trail.send(Sent::Delete(units), uptime());
        remove_before(self.env, &self.connection, units)
    }
}

impl Paper for Connected<'_, '_> {
    type Error = jni::errors::Error;

    fn seen(&mut self) -> JniResult<Option<Seen>> {
        if self.ours { Ok(None) } else { read_whole(self.env, &self.connection) }
    }

    fn select(&mut self, range: [i32; 2]) -> JniResult<()> {
        select(self.env, &self.connection, range)
    }

    fn underline(&mut self, range: [i32; 2]) -> JniResult<()> {
        call(self.env, &self.connection, "setComposingRegion", "(II)Z", &range.map(JValue::Int))
    }

    fn commit(&mut self, text: &str) -> JniResult<()> {
        self.trail.send(Sent::Commit(text.to_owned()), uptime());
        self.put("commitText", text)
    }

    fn begin(&mut self) -> JniResult<()> {
        Self::begin(self)
    }

    fn end(&mut self) -> JniResult<()> {
        if !std::mem::take(&mut self.batched) {
            return Ok(());
        }
        revive::batch(false);
        self.call("endBatchEdit")
    }
}

/// 입력란의 글과 선택한 범위를 한 번에 읽는다. 앱이 알려 주지 않으면 `None`.
fn read_whole(env: &mut JNIEnv, connection: &JObject) -> JniResult<Option<Seen>> {
    let request = env.new_object("android/view/inputmethod/ExtractedTextRequest", "()V", &[])?;
    let form = "(Landroid/view/inputmethod/ExtractedTextRequest;I)Landroid/view/inputmethod/ExtractedText;";
    let seen = env.call_method(connection, "getExtractedText", form, &[(&request).into(), JValue::Int(0)])?.l()?;
    if seen.is_null() {
        return Ok(None);
    }
    let text = env.get_field(&seen, "text", "Ljava/lang/CharSequence;")?.l()?;
    if text.is_null() {
        return Ok(None);
    }
    let text = to_text(env, &text)?;
    let mut value = |name: &str| env.get_field(&seen, name, "I")?.i();
    Ok(Seen::new(&text, value("startOffset")?, value("selectionStart")?, value("selectionEnd")?))
}

fn select(env: &mut JNIEnv, connection: &JObject, range: [i32; 2]) -> JniResult<()> {
    call(env, connection, "setSelection", "(II)Z", &range.map(JValue::Int))
}

/// `connection`에서 `method`로 커서 가까이의 글을 `length`까지 읽는다. 읽을 수 없으면 `None`.
fn read_near(env: &mut JNIEnv, connection: &JObject, method: &str, length: usize) -> JniResult<Option<String>> {
    let arguments = [JValue::Int(length as i32), JValue::Int(0)];
    let text = env.call_method(connection, method, "(II)Ljava/lang/CharSequence;", &arguments)?.l()?;
    if text.is_null() { Ok(None) } else { to_text(env, &text).map(Some) }
}

/// `connection`의 `method`로 글을 넣는다. 넣은 글의 끝 글자를 `tail`에 적는다.
fn put(env: &mut JNIEnv, connection: &JObject, tail: &Cell<Option<char>>, method: &str, text: &str) -> JniResult<()> {
    if let Some(last) = text.chars().last() {
        tail.set(Some(last));
    }
    let text = env.new_string(text)?;
    call(env, connection, method, "(Ljava/lang/CharSequence;I)Z", &[(&text).into(), JValue::Int(1)])
}

fn remove_before(env: &mut JNIEnv, connection: &JObject, length: usize) -> JniResult<()> {
    call(env, connection, "deleteSurroundingText", "(II)Z", &[JValue::Int(length as i32), JValue::Int(0)])
}

/// 선택한 범위의 길이(UTF-16).
fn length(cursor: Cursor) -> Option<usize> {
    let known = cursor.start >= 0 && cursor.end >= 0 && cursor.start != cursor.end;
    known.then(|| cursor.start.abs_diff(cursor.end) as usize)
}

/// 시스템의 `Handler`로 메인 스레드에 일을 넘긴다.
struct Main {
    handler: GlobalRef,
}

static MAIN: OnceLock<Main> = OnceLock::new();

type Task = Box<dyn FnOnce(&mut JNIEnv) -> JniResult<()> + Send>;

/// 메인 스레드가 아직 하지 않은 일과 다음 일의 번호.
static TASKS: Mutex<(i32, Option<HashMap<i32, Task>>)> = Mutex::new((0, None));

pub(super) fn prepare_main(env: &mut JNIEnv, context: &JObject) -> JniResult<()> {
    if MAIN.get().is_some() {
        return Ok(());
    }
    let class = load_class(env, context, "dev.verbatim.demo.KeyTasks")?;
    let callback = env.new_object(class, "()V", &[])?;
    let looper = env.call_static_method("android/os/Looper", "getMainLooper", "()Landroid/os/Looper;", &[])?.l()?;
    let signature = "(Landroid/os/Looper;Landroid/os/Handler$Callback;)V";
    let handler = env.new_object("android/os/Handler", signature, &[(&looper).into(), (&callback).into()])?;
    let _ = MAIN.set(Main { handler: env.new_global_ref(&handler)? });
    // 키보드가 닫힌 뒤에도 프로세스가 끝날 때까지 듣는다. 키보드의 context로 들으면 없어진 키보드가 메모리에 남는다.
    let app = env.call_method(context, "getApplicationContext", "()Landroid/content/Context;", &[])?.l()?;
    let clipboard = system_service(env, &app, "clipboard")?;
    let signature = "(Landroid/content/ClipboardManager$OnPrimaryClipChangedListener;)V";
    call(env, &clipboard, "addPrimaryClipChangedListener", signature, &[(&callback).into()])?;
    screenshots::listen(env, &app, &handler)
}

/// `delay_ms` 뒤에 메인 스레드에서 실행한다. 늦추지 않은 일은 넘긴 순서대로 실행된다.
pub(super) fn post(delay_ms: u64, task: impl FnOnce(&mut JNIEnv) -> JniResult<()> + Send + 'static) {
    try_post(delay_ms, task);
}

/// [`post`]와 같고, 넘기지 못했으면 `false`다.
pub(super) fn try_post(delay_ms: u64, task: impl FnOnce(&mut JNIEnv) -> JniResult<()> + Send + 'static) -> bool {
    let Some(main) = MAIN.get() else { return false };
    let mut tasks = TASKS.lock().unwrap();
    tasks.0 = tasks.0.wrapping_add(1);
    let what = tasks.0;
    tasks.1.get_or_insert_default().insert(what, Box::new(task));
    drop(tasks);
    let sent = super::with_env(|env, _| {
        let arguments = [JValue::Int(what), JValue::Long(delay_ms as i64)];
        env.call_method(&main.handler, "sendEmptyMessageDelayed", "(IJ)Z", &arguments).map(drop)
    });
    if let Err(e) = &sent {
        error!("Verbatim", "keyboard: {e}");
        TASKS.lock().unwrap().1.get_or_insert_default().remove(&what);
    }
    sent.is_ok()
}

/// 휴대폰을 빠르게 돌렸다가 되돌리면 버튼을 반대쪽으로 옮긴다. `rotation`은 화면이 돌아간 방향이다.
fn watch_flicks(rotation: i32) -> Option<Motion> {
    // 한 번 돌리는 데 0.1초 넘게 걸린다. 몇 개씩 모아 받아 CPU를 덜 깨운다.
    const RATE: Rate = Rate { period: 10_000, batch: 50_000 };
    let mut flicks = Flicks::default();
    watch_sensors(&[GYROSCOPE], RATE, move |_, at, turning| {
        if let Some(hand) = flicks.feed(at / 1_000_000, upright(rotation, turning)) {
            post(0, move |env| {
                with_keyboard(env, |keyboard, env| {
                    // 그사이에 화면을 돌려 들었으면 어느 쪽인지 알 수 없다.
                    if keyboard.view.rotation(env)? == Some(rotation) {
                        keyboard.scene.flick(hand, uptime());
                    }
                    keyboard.follow(env)
                });
                Ok(())
            });
        }
    })
}

/// 열려 있는 키보드로 `run`을 실행한다. 도중에 panic이 나면 키보드를 버리고 새로 만든다.
fn with_keyboard(env: &mut JNIEnv, run: impl FnOnce(&mut Keyboard, &mut JNIEnv) -> JniResult<()>) {
    let result = guard(|| {
        KEYBOARD.with(|keyboard| match keyboard.try_borrow_mut() {
            Ok(mut keyboard) => keyboard.as_mut().map_or(Ok(()), |keyboard| {
                revive::begin();
                run(keyboard, env)
            }),
            // 키보드가 부른 시스템의 함수가 다시 키보드를 불렀다.
            Err(_) => {
                error!("Verbatim", "keyboard: called while busy");
                Ok(())
            }
        })
    });
    match result {
        Some(Ok(())) => {}
        Some(Err(e)) => error!("Verbatim", "keyboard: {}", describe(env, e)),
        None => return revive::replace(env),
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
        // 상태는 입력란이 열린 뒤에 온다. 그때 줄의 수가 바뀌면 앱의 화면이 움직인다.
        let settings = controller().view.settings();
        arrange(&mut scene, &settings);
        let seat = prefs::read(&folder.join(SEAT)).unwrap_or_default();
        scene.recall_seat(seat);
        view::match_bar(env, service, dark)?;
        let buzzer = match Buzzer::new(env, service, controller().view.settings().gestures.buzz) {
            Ok(buzzer) => Some(buzzer),
            Err(e) => {
                error!("Verbatim", "keyboard vibration: {}", describe(env, e));
                None
            }
        };
        Ok(Self {
            service: env.new_global_ref(service)?,
            completion: Completion::default(),
            came_from: None,
            view: View::new(env, service)?,
            buzzer,
            scene,
            shape,
            flicks: None,
            voice: prefs::read(&folder.join(VOICE)).unwrap_or(true),
            seat,
            folder,
            field: Field::default(),
            site: Site::default(),
            hint: String::new(),
            spot: None,
            floats: false,
            catches: false,
            placed: false,
            placing: None,
            struck: None,
            home: None,
            blank: false,
            sent: None,
            sending: None,
            sent_late: None,
            left_out: LeftOut::default(),
            stuck: false,
            action: None,
            appearance: settings.appearance,
            ours: false,
            accepted: Vec::new(),
            pasted: None,
            readable: false,
            tail: Cell::new(None),
            trail: Trail::default(),
            typing: None,
            leaving: Leaving::default(),
            listing: Listing::default(),
            fixing: None,
            asking: None,
            question: None,
            tidying: Tidying::default(),
            caution: Caution::default(),
            unsure: None,
            calling: None,
            called: None,
            holds: None,
            learns: false,
            talk: None,
            wore: false,
            watching: Watching::default(),
            phrases: Vec::new(),
            whole: None,
            rushed: false,
            unlined: Vec::new(),
            unlined_page: false,
            tidy_question: None,
            unheard: Vec::new(),
            warmed: None,
            pen: Pen::default(),
            words: Vec::new(),
            answer: None,
            again: Again::None,
            tongue: None,
            agains: 0,
            fades: 0,
            fixed: Vec::new(),
            hinting: Hinting::default(),
            left: None,
            lost: None,
            selected: None,
            composing: String::new(),
            resuming: Resuming::default(),
            carried: None,
            stale: false,
            renewed: false,
            first: false,
            turn: Turn::default(),
            asked: None,
            busy: false,
            dropped: false,
            pressed: None,
            watch: Watch::default(),
            missed: Vec::new(),
            link: None,
            closed: true,
            parting: None,
            armed: None,
        })
    }

    /// 화면의 방향이나 모드가 바뀌기 전의 키보드를 이어받는다. 받아쓰던 글은 같은 입력란에 이어 넣는다.
    fn succeed(&mut self, env: &mut JNIEnv, mut last: Self) -> JniResult<()> {
        self.carried = last.carried.take();
        self.scene.set_face(last.scene.face().clone(), 0);
        self.caution = last.caution.hand_over(&mut last.scene);
        self.scene.take_after(&last.scene, uptime());
        self.keep_screen_on(env, matches!(last.scene.face(), Face::Listening { .. }))?;
        (self.voice, self.field, self.site, self.typing) = (last.voice, last.field, last.site, last.typing);
        (self.ours, self.tail, self.stale, self.renewed) = (last.ours, last.tail, last.stale, true);
        // 등록은 서비스에 남아 있다. 다시 등록하면 둘이 쌓여, 닫은 뒤에도 하나가 뒤로 가기를 받는다.
        self.catches = last.catches;
        (self.turn, self.missed, self.link, self.readable) = (last.turn, last.missed, last.link, last.readable);
        (self.dropped, self.hint) = (last.dropped, last.hint);
        (self.accepted, self.pasted) = (last.accepted, last.pasted);
        self.listing = last.listing;
        (self.fixing, self.fixed, self.selected) = (last.fixing, last.fixed, last.selected);
        self.hinting = last.hinting;
        (self.left, self.lost) = (last.left, last.lost);
        self.came_from = last.came_from;
        // 기다리던 답은 입력란이 열릴 때 멈추고 알린다.
        (self.asking, self.question) = (last.asking, last.question);
        // 화면을 돌리는 사이에 온 답은 버리므로 처음부터 다시 받아쓴다.
        self.again = if last.again == Again::None { Again::None } else { Again::Wanted };
        (self.agains, self.fades, self.tongue) = (last.agains, last.fades, last.tongue);
        // 다듬던 글은 같은 칸이 열리면 이어 간다.
        (self.tidying, self.tidy_question) = (last.tidying, last.tidy_question);
        (self.unsure, self.unlined, self.unlined_page) = (last.unsure, last.unlined, last.unlined_page);
        (self.calling, self.called, self.holds) = (last.calling, last.called, last.holds);
        (self.unheard, self.warmed, self.pen) = (last.unheard, last.warmed, last.pen);
        (self.learns, self.talk, self.watching) = (last.learns, last.talk, last.watching);
        self.turn.begin(uptime());
        (self.asked, self.left_out) = (last.asked, last.left_out);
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
        read_near(env, &connection, method, length)
    }

    /// 선택한 글. 읽을 수 없거나 선택하지 않았으면 `None`.
    fn selection(&self, env: &mut JNIEnv) -> JniResult<Option<String>> {
        let Some(connection) = self.connection(env)?.filter(|_| !self.ours) else { return Ok(None) };
        let form = "(I)Ljava/lang/CharSequence;";
        let text = env.call_method(&connection, "getSelectedText", form, &[JValue::Int(0)])?.l()?;
        if text.is_null() { Ok(None) } else { to_text(env, &text).map(Some) }
    }

    /// 입력란의 글을 바꾸고, 커서를 바꾼 글의 뒤에 둔다. 새 글이 그대로 들어가지 않았으면 원래의 글로 되돌린다.
    fn swap(&mut self, env: &mut JNIEnv, swap: &Swap) -> JniResult<Result<Swapped, Miss>> {
        // 바꿀 글을 확인한 뒤에는 앱의 답을 기다리지 않도록 먼저 읽는다.
        let after = self.text_near(env, "getTextAfterCursor", 1)?;
        let last = self.tail.get();
        let put = self.with_line(env, Put::Moved, |_, line| swap.put(line))?;
        self.tail.set(last);
        if !matches!(put, Put::Moved | Put::Unanswered) {
            self.completion = Completion::at(after.as_deref());
            self.completion.write(uptime());
        }
        (self.left, self.lost) = (None, None);
        let done = match put {
            Put::Whole(end, text) => Ok(Swapped { end, text, sure: true }),
            // 글이 바뀔 때 앱이 입력란을 다시 열었으면, 다시 열린 뒤에 확인한다.
            Put::Unsure(end, left) => {
                self.left = Some(*left);
                Ok(Swapped { end, text: swap.to.clone(), sure: false })
            }
            Put::Moved => Err(Miss::Moved),
            Put::Unanswered => Err(Miss::Unanswered),
            Put::Refused => Err(Miss::Refused),
            // 줄바꿈을 받지 않는 앱이 아니다. 짧은 글이나 다른 칸에는 줄을 나눠 넣을 수 있다.
            Put::Cut => Err(Miss::Cut),
            Put::Gone => {
                self.lost = Some(swap.from.clone()).filter(|text| !text.is_empty());
                self.show_undo();
                Err(Miss::Moved)
            }
        };
        if let Ok(Swapped { text, .. }) = &done {
            self.tail.set(text.chars().last().or(last));
            self.listing.put(&self.site, text);
        }
        Ok(done)
    }

    /// 글을 바꾸다가 두고 온 것이 있으면, 고른 채 남은 글을 풀고 커서를 말한 글의 끝에 둔다. 그대로 두면 다음에 넣는 글이 그것을 덮는다.
    /// 여러 줄 가운데 일부만 바뀌었으면 나머지를 마저 바꾸고, 새 글이 잘렸으면 되돌린다. 그러면 앱이 입력란을 또 열 수 있고, 그때 이어서 한다.
    fn release(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        if self.left.is_none() {
            return Ok(());
        }
        let Some(connection) = self.connection(env)? else { return Ok(()) };
        let Some(seen) = read_whole(env, &connection)? else { return Ok(()) };
        let Some(left) = self.left.take() else { return Ok(()) };
        let tail = self.tail.get();
        let (ours, left) = self.with_line(env, (false, None), |_, line| left.settle(line, &seen))?;
        self.left = left;
        self.tail.set(tail);
        if ours {
            // 바꾸려고 고른 글이었다. 그 밖의 것은 사용자가 골랐으므로 그대로 둔다.
            self.selected = None;
        }
        Ok(())
    }

    /// 새로 연 비밀번호 칸의 커서 앞이 `before`일 때, 앞의 칸에 보낸 말한 글이 거기에 들어갔으면 지운다. 지우고 남은 글을 돌려준다.
    ///
    /// 웹페이지는 글이 닿는 순간의 칸에 넣으므로, 칸을 옮긴 것을 키보드가 알기 전에 보낸 글이 들어갈 수 있다.
    fn take_out_strayed(&mut self, env: &mut JNIEnv, before: Option<String>) -> JniResult<Option<String>> {
        let Some(mut before) = before else { return Ok(None) };
        let after = self.text_near(env, "getTextAfterCursor", 1)?;
        let whole = before.encode_utf16().count() < BEFORE && after.is_some_and(|after| after.is_empty());
        let strayed = self.trail.strayed(&before, whole, uptime());
        let Some(connection) = self.connection(env)?.filter(|_| strayed > 0) else { return Ok(Some(before)) };
        remove_before(env, &connection, strayed)?;
        let mut left = strayed;
        while left > 0
            && let Some(c) = before.pop()
        {
            left = left.saturating_sub(c.len_utf16());
        }
        // 글은 로그에 적지 않는다.
        info!("Verbatim", "keyboard: took speech out of a password field");
        Ok(Some(before))
    }

    /// 앱이 칸을 비워 없어진 글을 다시 넣는다. 칸이 비어 있을 때만 넣는다.
    fn restore(&mut self, env: &mut JNIEnv, text: &str) -> JniResult<()> {
        let near = |method| self.text_near(env, method, 1);
        let around = ["getTextBeforeCursor", "getTextAfterCursor"].map(near);
        let [before, after] = around;
        let empty = [before?, after?].iter().all(|text| text.as_deref() == Some(""));
        let connection = self.connection(env)?.filter(|_| empty && !self.ours);
        self.typing.iter_mut().for_each(|typing| typing.moved(""));
        self.stale = true;
        self.show_undo();
        let Some(connection) = connection else { return self.miss(env, &Miss::Moved) };
        self.put(env, &connection, "commitText", text)?;
        self.view.announce(say::keyboard::reverted());
        Ok(())
    }

    /// 커서의 앞뒤에 있는 글. 읽지 못하면 마지막으로 넣은 글자만 안다.
    fn around(&mut self, env: &mut JNIEnv) -> JniResult<Around> {
        self.completion = Completion::default();
        let length = if self.field.lines { LIST } else { BEFORE };
        let before = self.text_before(env, length)?;
        self.readable = before.is_some();
        let Some(before) = before else { return Ok(self.tail.get().into()) };
        let after = self.text_near(env, "getTextAfterCursor", AFTER)?;
        self.completion = Completion::at(after.as_deref());
        Ok(self.listing.read(&self.site, before, after.unwrap_or_default()))
    }

    fn put(&self, env: &mut JNIEnv, connection: &JObject, method: &str, text: &str) -> JniResult<()> {
        put(env, connection, &self.tail, method, text)
    }

    /// 입력란이 열려 있으면 `run`을 부르고, 아니면 `closed`를 돌려준다. 그 안에서 한 일은 앱에 한 번에 보인다.
    fn with_line<R>(
        &mut self,
        env: &mut JNIEnv,
        closed: R,
        run: impl FnOnce(&mut Pen, &mut Connected) -> JniResult<R>,
    ) -> JniResult<R> {
        env.with_local_frame(16, |env| {
            let Some(connection) = self.connection(env)? else { return Ok(closed) };
            let (tail, trail) = (&self.tail, &mut self.trail);
            let mut line = Connected { env, connection, ours: self.ours, tail, trail, batched: false };
            let result = run(&mut self.pen, &mut line)?;
            Paper::end(&mut line)?;
            Ok(result)
        })
    }

    /// 확정한 글의 끝에 커서를 두지 못했으면 다시 둔다. `last`는 바로 뒤에 글을 넣는지 여부다.
    fn catch_up(&mut self, env: &mut JNIEnv, last: bool) -> JniResult<()> {
        // 키를 누를 때마다 부르므로, 할 일이 있을 때만 입력란과의 연결을 얻는다.
        if self.pen.is_short() { self.with_line(env, (), |pen, line| pen.catch_up(line, last)) } else { Ok(()) }
    }

    /// 앱이 답하지 않아 짐작한, 말한 글의 앞에 있는 글을 앱이 다시 답할 때 바로잡는다.
    fn learn(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let Some(mut typing) = self.typing.take_if(|typing| !self.stale && typing.is_guessing()) else {
            self.pen.stop_learning();
            return Ok(());
        };
        let learned = self.with_line(env, (), |pen, line| pen.learn(line, &mut typing));
        self.typing = Some(typing);
        learned
    }

    /// 밑줄 친 글이 그대로 있는지 읽는다. 말한 글이나 손으로 조합하는 글을 바꾸기 직전에 부른다. 그대로 있지 않으면 그 글을 잊고,
    /// 다음에 말한 글은 커서의 앞뒤를 다시 읽고 넣는다.
    fn grip(&mut self, env: &mut JNIEnv) -> JniResult<Grip> {
        let Some(mut typing) = self.typing.take_if(|typing| !typing.composed().is_empty()) else {
            return Ok(Grip::Held);
        };
        let grip = self.with_line(env, Grip::Unread, |pen, line| pen.grip(line, &mut typing));
        self.typing = Some(typing);
        let grip = grip?;
        self.stale |= grip == Grip::Moved;
        Ok(grip)
    }

    /// 밑줄 친 글이 그대로 있는지 읽지 못했다. 보내서 없을 수도 있으므로, 정리를 기다리던 글은 다음 글과 함께 바꾸지 않는다.
    fn let_be(&mut self, env: &mut JNIEnv) -> JniResult<bool> {
        let Some(mut typing) = self.typing.take() else { return Ok(false) };
        let done = self.with_line(env, (Grip::Unread, false), |pen, line| {
            let grip = pen.grip_again(line, &mut typing)?;
            Ok((grip, grip == Grip::Unread && pen.let_be(line, &mut typing)?))
        });
        self.typing = Some(typing);
        let (grip, settled) = done?;
        self.stale |= grip == Grip::Moved;
        Ok(settled)
    }

    /// 말한 글을 넣는다.
    fn write(&mut self, env: &mut JNIEnv, edits: Vec<Edit>) -> JniResult<Written> {
        if edits.is_empty() {
            return Ok(Written::Kept);
        }
        // `typing`은 이미 쓴 뒤의 모습이므로 그것을 보고 가리지 않는다. 다시 열린 뒤 처음 쓸 때 늘 먼저 푼다.
        self.loosen(env)?;
        self.blank = false;
        self.completion.write(uptime());
        let Some(mut typing) = self.typing.take() else { return Ok(Written::Lost) };
        let written = self.with_line(env, Written::Kept, |pen, line| pen.write(line, &mut typing, edits));
        self.typing = Some(typing);
        let written = written?;
        self.stale |= written == Written::Lost;
        Ok(written)
    }

    /// 다시 열린 입력란에 남아 있을 수 있는 밑줄을 푼다. 글을 넣거나 지우기 직전에 부른다.
    fn loosen(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        if self.resuming.must_loosen()
            && let Some(connection) = self.connection(env)?
        {
            call(env, &connection, "finishComposingText", "()Z", &[])?;
        }
        Ok(())
    }

    /// 손으로 한 일을 입력란에 한다.
    fn act(&mut self, env: &mut JNIEnv, action: Action) -> JniResult<()> {
        let begins = self.composing.is_empty() && text_of(&action).is_some_and(|(text, _)| !text.is_empty());
        let fresh = self.composing.is_empty() && action != Action::Finish;
        match &action {
            Action::Compose(text) => self.composing = text.to_string(),
            Action::Commit(_) | Action::Finish => self.composing.clear(),
            _ => {}
        }
        match &action {
            // 보내면 칸이 비므로 그 전에 읽는다.
            _ if is_enter(&action) => self.look_at_fixes(env)?,
            Action::Commit(_) | Action::Compose(_) | Action::Delete(_) | Action::Erase | Action::Paste => {
                self.watching.touch(uptime());
            }
            _ => {}
        }
        if action != Action::Finish {
            self.resuming.typed();
            self.keep();
            self.release(env)?;
            // 지우거나 떠나는 키는 넣지 않은 말을 잊게 한다.
            self.give_in(env)?;
            self.catch_up(env, true)?;
            if self.lost.take().is_some() {
                self.scene.set_tidied(false, uptime());
            }
        }
        let mut action = action;
        let types = matches!(action, Action::Commit(_) | Action::Compose(_));
        // 확정한 말의 뒤에 친 글까지 알아야, 화면을 돌린 뒤에 같은 칸인지 가릴 수 있다.
        let follows = self.grip(env)? == Grip::Unread && types && self.let_be(env)?;
        if begins {
            self.hold_words(env)?;
        }
        if let Some(typing) = self.typing.as_mut().filter(|typing| typing.speaks() || typing.withholds() || follows) {
            // 말한 글이 아직 확정되지 않았거나 등록한 글로 바꾸는 중이므로 손으로 친 글을 그 뒤에 줄 세운다.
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
                // 말한 글을 잃었어도 친 글은 아래에서 넣는다.
                if self.write(env, edits)? != Written::Lost {
                    if *self.scene.face() == Face::Ready {
                        self.show_undo();
                    }
                    return Ok(());
                }
            } else {
                // 말한 글을 고치거나 떠나는 일이다. 보이는 대로 확정하고 나서 한다.
                let edits = typing.settle();
                self.write(env, edits)?;
            }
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
            if self.write(env, edits)? != Written::Lost {
                self.show_undo();
                return Ok(());
            }
        }
        // 여기부터는 자판이 입력란을 직접 고친다.
        self.unsure = None;
        self.typing.iter_mut().for_each(|typing| typing.moved(""));
        self.stale = true;
        self.scene.set_undo(false);
        self.scene.set_tidied(false, uptime());
        if fresh {
            self.loosen(env)?;
        }
        let Some(connection) = self.connection(env)? else { return Ok(()) };
        // KeyEvent.KEYCODE_DPAD_LEFT, KEYCODE_DPAD_RIGHT, KEYCODE_DEL
        const LEFT: i32 = 21;
        const RIGHT: i32 = 22;
        const DELETE: i32 = 67;
        match action {
            Action::Commit(text) => self.put(env, &connection, "commitText", &text),
            Action::Compose(text) => self.put(env, &connection, "setComposingText", &text),
            Action::Finish => call(env, &connection, "finishComposingText", "()Z", &[]),
            Action::Delete(length) => remove_before(env, &connection, length.into()),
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
            Action::Paste => self.paste(env, &connection),
            // Scene이 받아 처리한다.
            Action::Voice | Action::VoiceEnd => Ok(()),
        }
    }

    /// 모델이 열리기 전에 한 말이 있으면, 이제부터 손으로 치는 글이 그 뒤에 들어가게 한다.
    fn hold_words(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let free = |typing: &Typing| !typing.speaks() && !typing.withholds() && !typing.has_ended();
        let free = self.typing.as_ref().is_some_and(free) && self.fixing.is_none() && self.placing.is_none();
        if !free || !controller().is_catching_up() {
            return Ok(());
        }
        self.look_around(env)?;
        let next = controller().next_typed();
        self.typing.iter_mut().for_each(|typing| typing.hold(next));
        Ok(())
    }

    /// 모델이 열리기 전에 한 말이 모두 들어갔으면, 그 뒤에서 기다리던 손으로 친 글을 확정한다.
    fn let_in(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let Some((typing, next)) = self.typing.as_ref().and_then(|typing| Some((typing, typing.holding()?))) else {
            return Ok(());
        };
        if controller().owes_before(next, |id| typing.expects(id) && !typing.shows(id)) {
            return Ok(());
        }
        self.grip(env)?;
        let edits = self.typing.as_mut().map(Typing::let_in).unwrap_or_default();
        self.write(env, edits).map(drop)
    }

    fn press(&self, env: &mut JNIEnv, key: i32) -> JniResult<()> {
        call(env, &self.service, "sendDownUpKeyEvents", "(I)V", &[JValue::Int(key)])
    }

    /// 커서가 옮겨졌다.
    fn select(&mut self, env: &mut JNIEnv, cursor: Cursor) -> JniResult<()> {
        let had = std::mem::replace(&mut self.selected, length(cursor)).is_some();
        self.blank &= cursor.start == 0;
        if self.selected.is_some() != had && !self.closed {
            // 글을 고르면 그림을 받는지 모르는 앱에는 붙여넣지 않는다.
            self.look_for_copied(env);
        }
        if self.parting.is_some() {
            // 커서를 옮겼는지는 결과를 넣기 직전에 입력란을 읽어 안다.
            self.pen.told(cursor.composed);
            return Ok(());
        }
        self.completion.select(cursor, uptime());
        self.pen.told(cursor.composed);
        self.typing.iter_mut().for_each(Typing::stand);
        // 앱의 버튼으로 이미 보냈다. 두면 뒤에 한 말이 들어간 다음 저절로 한 번 더 보낸다.
        let told = self.typing.as_ref().is_some_and(|typing| !typing.is_unseen());
        if self.sending.is_some() && told && cursor.end == 0 && self.text_before(env, 1)?.is_some_and(|t| t.is_empty())
        {
            self.forget_sending();
        }
        self.release(env)?;
        self.insert_called(env)?;
        if self.called.is_some() || self.calling.is_some() || self.holds.is_some() {
            // 등록한 글이나 정리한 글이 들어갔는지 아직 모르므로 커서가 옮겨졌는지도 알 수 없다.
            return Ok(());
        }
        if let Some(typing) = self.typing.as_mut().filter(|typing| typing.speaks()) {
            let composed = typing.composed().to_owned();
            let at_end = cursor.start == cursor.end && cursor.composed == cursor.start;
            if composed.is_empty() {
                let before = self.text_before(env, BEFORE)?;
                if !self.trim_late(env, before.as_deref())? {
                    self.compare(before);
                }
                return Ok(());
            }
            if at_end {
                return Ok(());
            }
            // 확정한 직후처럼 밑줄 친 글이 없을 때의 알림은 늦게 온 것일 수 있어 입력란을 직접 읽어 확인한다.
            // 사용자가 커서를 옮겼으면 말한 글은 보이는 대로 두고, 다음에 말하는 것을 새 자리에 이어 적는다.
            if let Some(mut typing) = self.typing.take() {
                let stays = self.with_line(env, true, |pen, line| pen.stays(line, &typing));
                if !matches!(stays, Ok(false)) {
                    self.typing = Some(typing);
                    return stays.map(drop);
                }
                let left = self.with_line(env, (), |pen, line| pen.leave(line, &mut typing));
                self.typing = Some(typing);
                left?;
            }
            self.stale = true;
        }
        if self.unsure.is_some() {
            let before = self.text_before(env, BEFORE)?;
            let mut typing = self.typing.take();
            self.make_sure(typing.as_mut(), before.as_deref());
            self.typing = typing;
            self.show_undo();
        }
        if self.closed {
            // 자판은 입력란을 열 때 다시 읽는다. 닫힌 동안 읽으면 그 글이 다음에 열 때까지 메모리에 남는다.
            return Ok(());
        }
        if self.scene.keys().selected(cursor) {
            let length = self.scene.keys().reading();
            let before = self.text_before(env, length)?;
            // 읽지 못했어도 커서가 조합하는 글의 바로 뒤에 있으면 이어서 조합한다.
            let composing = cursor.start == cursor.end && cursor.composed == cursor.end;
            if before.is_some() || !composing {
                for action in self.scene.keys().sync(before.as_deref().unwrap_or_default()).to_vec() {
                    self.act(env, action)?;
                }
            }
            let before = before.map(|before| nearest(&before).to_owned());
            if !self.trim_late(env, before.as_deref())? {
                self.compare(before);
            }
            self.scene.refresh(uptime());
        }
        // 고친 글을 넣은 뒤에도 알림이 온다. 커서가 그 글의 뒤에 있으면 되돌릴 수 있다.
        self.check_fixed(env)?;
        self.check_target(env)?;
        self.follow(env)
    }

    /// 복사한 것이 있는지 본다. 내용은 미리 보일 때만 앞부분을 읽는다.
    fn look_for_copied(&mut self, env: &mut JNIEnv) {
        self.show_copied(env).unwrap_or_else(|e| {
            error!("Verbatim", "keyboard clipboard: {}", describe(env, e));
            self.scene.set_copied(false);
        });
    }

    fn show_copied(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let copied = copied(env, &self.service)?;
        if let Some((_, at)) = &copied {
            // 다른 것을 복사했으면 앞서 찍은 화면의 작은 그림은 더 쓰지 않는다.
            screenshots::forget_pictures(Some(*at));
        }
        let way = copied.as_ref().and_then(|(kinds, _)| self.way(kinds));
        let preview = self.preview(env, copied.as_ref().filter(|_| way.is_some()))?;
        self.scene.set_preview(preview);
        let Some((_, at)) = copied.filter(|_| matches!(way, Some(Paste::Image | Paste::Try))) else {
            self.view.set_picture(env, None)?;
            self.scene.set_copied(way.is_some());
            return Ok(());
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let picture = screenshots::picture(at);
        let pictured = picture.is_some();
        self.view.set_picture(env, picture)?;
        // 받는지 모르는 입력란에서는 낱말의 제안보다 먼저 나오지 않는다.
        let recent = way == Some(Paste::Image) && now.saturating_sub(at) <= screenshot::RECENT_SECONDS * 1000;
        self.scene.set_image(at, recent, pictured);
        Ok(())
    }

    /// 붙여넣기 버튼에 보일 글. 한 번 붙여넣었거나 복사한 지 오래되었으면 보이지 않는다.
    fn preview(&self, env: &mut JNIEnv, copied: Option<&(Vec<String>, u64)>) -> JniResult<Option<Preview>> {
        /// 복사한 뒤 이만큼(ms) 지나면 붙여넣으려고 복사한 것이 아닐 때가 많다. 버튼만 둔다.
        const FRESH: u64 = 10 * 60_000;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let fresh = |at: u64| self.pasted != Some(at) && now.saturating_sub(at) <= FRESH;
        let Some((kinds, _)) = copied.filter(|(_, at)| fresh(*at)) else { return Ok(None) };
        if kinds.iter().any(|kind| clip::is_image(kind)) {
            let name = if screenshots::picture(copied.map_or(0, |(_, at)| *at)).is_some() {
                say::app::screenshot()
            } else {
                say::keyboard::image()
            };
            return Ok(Some(Preview::Line(name.to_owned())));
        }
        // 비밀번호를 적는 칸에 넣을 것은 표시가 없어도 비밀번호일 수 있다.
        if self.field.password || is_sensitive(env, &self.service)? {
            return Ok(Some(Preview::Hidden));
        }
        Ok(copied_head(env, &self.service)?.as_deref().and_then(Preview::of))
    }

    /// 복사한 것을 이 입력란에 넣는 방법. `kinds`는 복사한 것의 종류다.
    fn way(&self, kinds: &[String]) -> Option<Paste> {
        let plain = self.ours || self.field.phrase;
        Paste::of(kinds, clip::Place { accepted: &self.accepted, plain, selected: self.selected.is_some() })
    }

    /// 복사한 것을 붙여넣는다. 앱에 시키면 앱이 스스로 클립보드를 읽는다.
    fn paste(&mut self, env: &mut JNIEnv, connection: &JObject) -> JniResult<()> {
        // android.R.id.paste
        const PASTE: i32 = 0x0102_0022;
        // 누르는 사이에 클립보드가 바뀌었을 수 있다.
        let Some((kinds, at)) = copied(env, &self.service)? else { return Ok(()) };
        let Some(way) = self.way(&kinds) else { return Ok(()) };
        let address = clip::is_address(&kinds);
        let uri = if address || way == Paste::Image { copied_uri(env, &self.service)? } else { None };
        // 종류가 적혀 있으면 묻지 않는다. 그림을 가진 앱이 꺼져 있으면 답이 늦다.
        let vague = address || way == Paste::Image && clip::image_kind(&kinds, None, &self.accepted).is_none();
        let own = match &uri {
            Some(uri) if vague => ask_kind(env, uri)?,
            _ => None,
        };
        // 주소만 적힌 것이 그림이면, 그림이라고 적힌 것과 똑같이 넣는다.
        let way = match &own {
            Some(own) if way == Paste::App && clip::is_image(own) => self.way(std::slice::from_ref(own)),
            _ => Some(way),
        };
        let selected = self.selected.is_some();
        // 앱에 붙여넣기를 시키면 고른 글만 지워지는지 여부.
        let erases = match &uri {
            Some(uri) if selected => clip::erases(&uri_scheme(env, uri)?),
            None if selected => address || way == Some(Paste::Image),
            _ => false,
        };
        let Some(way) = way.filter(|way| *way == Paste::Image || !erases) else {
            let text = if selected { say::keyboard::selection_kept() } else { say::keyboard::no_pictures_here() };
            self.view.announce(text);
            self.scene.refuse(Target::Paste, uptime());
            return Ok(());
        };
        let kind = clip::image_kind(&kinds, own.as_deref(), &self.accepted).filter(|_| way == Paste::Image);
        let done = match (&uri, kind) {
            (Some(uri), Some(kind)) => put_image(env, connection, uri, &kind)?,
            _ => false,
        };
        // 그림이 아니거나, 받는다고 알린 앱이 거절했다.
        if !done && erases {
            self.view.announce(say::keyboard::selection_kept());
            self.scene.refuse(Target::Paste, uptime());
        } else if !done {
            call(env, connection, "performContextMenuAction", "(I)Z", &[JValue::Int(PASTE)])?;
        }
        if done || !erases {
            // 넣은 것은 다시 크게 보이지 않는다.
            self.pasted = Some(at);
            self.scene.set_preview(None);
        }
        if way == Paste::Try {
            self.scene.notify(say::keyboard::may_not_take_pictures().to_owned(), uptime());
        }
        if way != Paste::App {
            screenshots::forget_pictures(None);
            self.look_for_copied(env);
        }
        Ok(())
    }

    /// 사진을 볼 수 없어 찍은 화면을 붙여넣지 못하면, 그림을 받는 입력란에서 한 번 알린다. `shown`은 입력란을 다시 열기 전에 보이던
    /// 알림이다.
    fn tell_of_images(&mut self, shown: Option<(String, u64)>) {
        if !screenshot::accepts(&self.accepted, "image/png") || self.scene.is_notifying() {
            return;
        }
        if let Some((text, until)) = shown {
            self.scene.ask_until(text, until);
        } else if controller().tells_of_images() {
            self.scene.ask(say::keyboard::allow_photos().to_owned(), uptime());
        }
    }

    /// 앱이 글을 비우는 사이에 넣은 글이 비운 칸에 늦게 들어갔으면 앞 문장의 마침표를 떼고 `true`를 돌려준다.
    fn trim_late(&mut self, env: &mut JNIEnv, before: Option<&str>) -> JniResult<bool> {
        let edits = before.and_then(|before| self.typing.as_mut()?.trim_late(before));
        let Some(edits) = edits.filter(|_| self.fixing.is_none()) else { return Ok(false) };
        self.stale = false;
        self.write(env, edits).map(|_| true)
    }

    /// 커서 앞의 글이 말해서 넣은 글이 아니면, 다음에 말한 글을 넣을 때 커서 앞을 다시 읽게 한다.
    fn compare(&mut self, before: Option<String>) {
        if let (Some(before), Some(typing)) = (before, &self.typing)
            && !self.stale
            && !typing.is_at(&before)
        {
            self.stale = true;
            // 커서가 옮겨져 더는 지울 수 없다.
            self.show_undo();
        }
    }

    // 받아쓰기 ----------------------------------------------------------------

    /// 마이크를 눌렀다. 다시 받아쓰는 중이면 처음 글로 확정하고 듣는다.
    fn listen(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        if *self.scene.face() != Face::Transcribing {
            return self.start(env, None);
        }
        controller().settle_typing();
        // 확정한 글의 알림이 먼저 와 있다. 그것을 넣고 나서 듣기 시작해야 이번 글과 섞이지 않는다.
        Self::later(0, |keyboard, env| keyboard.start(env, None));
        Ok(())
    }

    /// 마이크를 눌렀다가 녹음을 허용하고 그 입력란으로 바로 돌아왔으면 다시 누르지 않아도 듣는다.
    fn take_up_listening(&mut self) {
        // 앱은 다시 보이는 동안 입력란을 두 번 열기도 한다. 그 사이에 시작하면 두 번째로 열 때 멈춘다.
        const SETTLED: u64 = 400;
        if self.is_back() {
            // 그때 닫혀 있거나 아직 들을 수 없으면 `pressed`를 남겨, 다시 열릴 때 시작한다.
            Self::later(SETTLED, |keyboard, env| {
                let ready = *keyboard.scene.face() == Face::Ready && keyboard.is_back();
                if ready { keyboard.start(env, None) } else { Ok(()) }
            });
        } else {
            self.pressed = None;
        }
    }

    /// 녹음을 허용하지 않은 채 마이크를 누른 입력란에 돌아와 있는지 여부.
    fn is_back(&self) -> bool {
        self.pressed.as_ref().is_some_and(|pressed| pressed.is_at(&self.site, self.field, &self.hint, uptime()))
    }

    fn start(&mut self, env: &mut JNIEnv, sample: Option<Playback>) -> JniResult<()> {
        if self.closed {
            // 늦게 온 일이다. 닫힌 키보드로는 듣지 않는다.
            return Ok(());
        }
        // 사용자는 누르자마자 말한다. 앱이 늦게 답하면 입력란을 읽는 데 2초까지 걸리므로 마이크부터 켠다. 말한 글은 이 스레드에 넘겨져
        // 이 함수가 끝난 뒤에 온다.
        let saved = self.field.keeps(self.ours) && sample.is_none();
        controller().type_into(self.field);
        let first = controller().listen_for_keyboard(saved, self.learns, sample);
        let since = uptime();
        self.look_at_fixes(env)?;
        let sent = self.has_sent();
        let around = self.make_room(env).inspect_err(|_| {
            if first.is_some() {
                // 어디에 적을지 알 수 없다. 앞에서 받아쓰던 글에 이어 적지 않게 한다.
                controller().abandon_typing();
            }
        })?;
        if let Some(first) = first {
            (self.again, self.pressed) = (Again::None, None);
            // 마이크를 다시 눌러 이어 말하면 앞에서 넣지 않은 마침표부터 넣는다.
            let held = self.typing.as_ref().and_then(|typing| typing.held(&around.before));
            let held = held.or_else(|| self.leaving.held(&self.site, &around.before));
            // 읽을 수 없는 칸에서는 다듬은 글을 넣기 전에 확인하지 못한다. 연필의 답을 기다리는 동안에는 언어 모델을 쓰고 있다.
            let free = self.asking.is_none();
            let tidies = self.readable && free && controller().can_tidy();
            // 사전의 단어에 든 부호는 그 말의 일부다.
            self.typing = Some(Typing::new(around, self.field, first).resume(held).tidy(tidies).spare(&self.words));
            revive::hush();
            self.tongue = controller().view.settings().language;
            self.tidying.speak(self.tongue.as_deref());
            (self.stale, self.warmed) = (false, tidies.then_some(false));
            self.unheard.clear();
            self.left_out.forget();
            // 듣는 동안에는 칸의 글도 함께 알아야 하므로 자리를 다시 묻는다. 그 전에 앱이 멈추면 듣기 전의 자리와 견준다.
            (self.placed, self.floats, self.struck) = (false, false, None);
            self.spot.iter_mut().for_each(|spot| spot.text.clear());
            self.stuck = self.field.web && !self.ours && uptime() - since > SLOW;
            if self.stuck {
                // 멈춰 있던 앱은 이제부터 보낸 글을 비운다.
                self.sent = sent.then(uptime);
                // 앱이 답하지 않는 동안 다른 칸으로 옮겼을 수 있다. 그동안 들은 말은 듣기 전의 자리와 견준 뒤에 넣는다.
                let was = self.spot.take();
                self.place(was, self.home, false, sent, false);
            }
        }
        Ok(())
    }

    /// 커서의 자리가 올 때까지 결과를 붙들어 둔다. `was`는 받아쓰던 칸이다.
    fn place(&mut self, was: Option<Spot>, home: Option<Caret>, reopened: bool, sent: bool, filled: bool) {
        let since = uptime();
        let next = controller().next_typed();
        self.placing = Some(Placing { was, home, reopened, sent, filled, emptied: false, apart: false, next, since });
        Self::settle_later(STUCK, since);
    }

    /// `since`에 기다리기 시작한 것이 `limit`(ms) 뒤에도 정해지지 않았으면 받아쓰던 칸으로 본다.
    fn settle_later(limit: u64, since: u64) {
        Self::later(limit, move |keyboard, env| match keyboard.placing.take_if(|placing| placing.since == since) {
            Some(placing) => {
                info!("Verbatim", "keyboard: stopped waiting to tell the field after {} ms", uptime() - since);
                keyboard.settle_place(env, &placing, !placing.apart)
            }
            None => Ok(()),
        });
    }

    /// 말하는 중에 누른 보내기를 미룬다. `order`를 지금 하지 않아야 하면 `true`다. `again`은 미루는 동안 보내기를 다시 눌렀는지 여부다.
    fn postpone(&mut self, env: &mut JNIEnv, order: &Order, again: bool) -> JniResult<bool> {
        match order {
            Order::Tap(_) | Order::Feel(_) | Order::Stop => Ok(false),
            Order::Type(Action::Finish) => Ok(again),
            Order::Type(action) if is_enter(action) => {
                let (next, now) = (controller().next_typed(), uptime());
                if again || self.sent_late.take().is_some_and(|at| now - at < sending::AGAIN) {
                    return Ok(true);
                }
                let typing = self.typing.as_ref().filter(|_| self.fixing.is_none() && !self.ours);
                self.sending =
                    typing.and_then(|typing| Sending::new(action, self.field, typing, &self.unheard, next, now));
                if self.sending.is_none() {
                    return Ok(false);
                }
                // 다시 받아쓰는 말은 처음 글로 보낸다.
                controller().stop_rewriting(next);
                self.scene.set_sending(true, now);
                self.view.announce(say::keyboard::will_send());
                // 때가 되면 follow가 보낸다.
                Self::later(sending::MOST, |_, _| Ok(()));
                Ok(true)
            }
            Order::Discard | Order::Undo => {
                self.forget_sending();
                Ok(false)
            }
            _ => {
                self.send_now(env)?;
                self.sent_late = None;
                Ok(false)
            }
        }
    }

    fn forget_sending(&mut self) {
        if self.sending.take().is_some() {
            self.scene.set_sending(false, uptime());
        }
    }

    /// 미룬 보내기를 한다. 아직 확정되지 않은 글은 보이는 대로 확정한다. 줄바꿈만 따로 넣어야 웹페이지가 엔터로 안다.
    fn send_now(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let Some(sending) = self.sending.take() else { return Ok(()) };
        info!("Verbatim", "keyboard: sent {} ms after the key", sending.waited(uptime()));
        self.scene.set_sending(false, uptime());
        self.end_placing(env)?;
        self.grip(env)?;
        let edits = self.typing.as_mut().filter(|typing| typing.speaks()).map(Typing::settle).unwrap_or_default();
        self.write(env, edits)?;
        let hears = self.hears();
        (self.sent, self.struck) = (Some(uptime()), hears.then(uptime));
        (self.blank, self.spot) = (false, None);
        self.placed &= !hears;
        self.act(env, sending.action)?;
        self.sent_late = Some(uptime());
        self.check_target(env)
    }

    /// 앞에서 적던 글을 마무리하고, 새로 말한 글이 들어갈 커서의 앞뒤를 읽는다.
    fn make_room(&mut self, env: &mut JNIEnv) -> JniResult<Around> {
        self.finish_hand(env)?;
        self.give_in(env)?;
        // 새로 말한 글은 밑줄 친 글을 덮으므로 다듬던 글을 먼저 확정한다.
        self.confirm(env)?;
        self.catch_up(env, true)?;
        if self.came_from.is_some() {
            // 물어본 것에 답하지 않고 새로 말한다. 커서가 있던 자리에 적는다.
            self.end_asking(env)?;
            self.put_back(env)?;
        }
        // 앞의 글이 골라진 채 남아 있으면 새로 말한 글이 그것을 덮는다. 앞의 글에 정리한 글이 들어갔는지는 더 볼 일이 없다.
        self.release(env)?;
        (self.unsure, self.holds) = (None, None);
        self.keep();
        self.lost = None;
        // 앞에서 한 번 늦게 답했을 뿐일 수 있으므로 다시 재어 본다.
        self.whole.take_if(|whole| !*whole);
        self.around(env)
    }

    /// 방금 엔터를 쳤는지 여부. 웹의 대화창은 보낸 글을 조금 뒤에 비우면서 칸을 다시 연다.
    fn has_sent(&self) -> bool {
        self.sent.is_some_and(|at| uptime() - at < STUCK)
    }

    /// 듣고 있거나 기다리는 결과가 있는지 여부.
    fn hears(&self) -> bool {
        matches!(self.scene.face(), Face::Listening { .. } | Face::Transcribing) || self.placing.is_some()
    }

    /// 웹의 칸에서 커서의 자리를 알려 달라고 한다. 말한 글이 보이면 그 글로 가릴 수 있으므로 그만 받는다.
    ///
    /// 마이크를 누를 때 앱이 멈춰 있으면 그때는 물어도 답이 없으므로, 듣지 않는 동안에도 받아 둔다.
    /// 고리를 띄운 동안에는 뒤로 가기를 먼저 받아 [`on_request_hide`]로 닫는다. Android 17의 시스템은 키보드에 알리지 않고 바로 밀어서, 옅어지게 할
    /// 틈이 없다.
    fn catch_back(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let catches = self.view.is_raised() && !self.closed;
        if catches == self.catches { Ok(()) } else { self.set_back(env, catches) }
    }

    /// 뒤로 가기를 먼저 받게 등록하거나 푼다.
    fn set_back(&mut self, env: &mut JNIEnv, catches: bool) -> JniResult<()> {
        // 시스템이 등록하는 OnBackInvokedDispatcher.PRIORITY_DEFAULT보다 먼저 받는다.
        const FIRST: i32 = 1;
        let dialog = env.call_method(&self.service, "getWindow", "()Landroid/app/Dialog;", &[])?.l()?;
        let window = env.call_method(&dialog, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
        let form = "()Landroid/window/OnBackInvokedDispatcher;";
        let back = env.call_method(&window, "getOnBackInvokedDispatcher", form, &[])?.l()?;
        self.catches = catches;
        if catches {
            let arguments = [JValue::Int(FIRST), (&self.service).into()];
            let form = "(ILandroid/window/OnBackInvokedCallback;)V";
            return env.call_method(&back, "registerOnBackInvokedCallback", form, &arguments)?.v();
        }
        let form = "(Landroid/window/OnBackInvokedCallback;)V";
        env.call_method(&back, "unregisterOnBackInvokedCallback", form, &[(&self.service).into()])?.v()
    }

    fn watch_caret(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let unseen = self.typing.as_ref().is_some_and(Typing::is_unseen);
        let useful = if self.hears() { unseen } else { !self.closed && !self.field.password };
        // 우리 앱의 칸은 키보드와 같은 스레드라, 물어보면 답을 기다리다 멈춘다.
        let wants = self.field.web && !self.ours && useful;
        // 고리를 띄우면 입력란과 그 옆의 보내기 버튼을 가리지 않게 입력란의 자리도 받는다.
        let floats = self.view.is_raised() && !self.ours && !self.closed && !self.field.password;
        if (wants, floats) == (self.placed, self.floats) {
            return Ok(());
        }
        // InputConnection.CURSOR_UPDATE_IMMEDIATE, CURSOR_UPDATE_MONITOR, CURSOR_UPDATE_FILTER_INSERTION_MARKER
        const WATCH: i32 = 1 | 2 | 1 << 4;
        // CURSOR_UPDATE_FILTER_EDITOR_BOUNDS
        const BOUNDS: i32 = 1 << 2;
        let flags = if floats {
            WATCH | BOUNDS
        } else if wants {
            WATCH
        } else {
            0
        };
        self.floats = floats;
        let Some(connection) = self.connection(env)? else { return Ok(()) };
        // 받아 주지 않는 앱에서는 자리가 오지 않는다. 그러면 다시 열린 칸을 받아쓰던 칸으로 본다.
        ask_caret(env.new_global_ref(connection)?, flags);
        self.placed = wants;
        if !wants {
            self.spot = None;
        }
        Ok(())
    }

    /// 커서의 자리를 알려 왔다.
    fn see_caret(&mut self, env: &mut JNIEnv, caret: Caret) -> JniResult<()> {
        let mut text = String::new();
        if self.hears() {
            // 글자를 칠 때마다 칸의 글을 읽으면 자판이 느려지므로 듣는 동안에만 한 번 읽는다.
            text = self.spot.take().map(|spot| spot.text).unwrap_or_default();
            if text.is_empty() {
                text = self.whole_text(env)?.unwrap_or_default();
            }
        }
        self.spot = Some(Spot { caret, text });
        if self.blank {
            self.home = Some(caret.or_home(self.home));
        }
        let Some(placing) = self.placing.take() else { return Ok(()) };
        // 다른 칸으로 옮겼으면 다시 연 것부터 알려 온다. 아직 알리지 않았으면 듣기 시작한 칸의 자리다.
        let Some(was) = &placing.was else { return self.settle_place(env, &placing, true) };
        // 읽다가 오류가 나도 붙들어 둔 결과를 잃지 않게 한다.
        let same = was.is_same(caret, || self.whole_text(env)).unwrap_or_else(|e| {
            error!("Verbatim", "keyboard: {}", describe(env, e));
            true
        });
        let same = same || !placing.filled && was.is_cleared(caret, placing.home, placing.sent);
        if placing.emptied {
            // 글을 비우기 전이나 다른 칸으로 옮기기 전의 자리가 늦게 온 것일 수 있다. 정해 둔 시간까지 온 것 가운데 마지막 것으로 정한다.
            self.placing = Some(Placing { apart: !same, ..placing });
            return Ok(());
        }
        if !same && !placing.reopened {
            // 페이지가 밀렸거나, 옮긴 것을 앱이 아직 알리지 않았다.
            Self::settle_later(PLACING, placing.since);
            self.placing = Some(placing);
            return Ok(());
        }
        self.settle_place(env, &placing, same)
    }

    /// 앱이 답했지만 커서가 화면에 없어 자리를 모른다. 멈춰 있지는 않으므로 오래 기다리지 않는다.
    fn miss_caret(&mut self) {
        if !self.hears() {
            // 듣기 시작할 때의 자리가 아니게 됐다.
            self.spot = None;
        }
        if let Some(placing) = self.placing.as_ref().filter(|placing| placing.was.is_some()) {
            Self::settle_later(PLACING, placing.since);
        }
    }

    /// 커서의 자리를 더 기다리지 않는다. 비워진 칸을 확인하고 있었으면 지금까지 온 자리로 정하고, 아니면 받아쓰던 칸으로 본다.
    fn end_placing(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        match self.placing.take() {
            Some(placing) => self.settle_place(env, &placing, !placing.apart),
            None => Ok(()),
        }
    }

    /// 칸에 있는 글 전체. 읽을 수 없으면 `None`이다.
    fn whole_text(&self, env: &mut JNIEnv) -> JniResult<Option<String>> {
        let Some(connection) = self.connection(env)? else { return Ok(None) };
        Ok(read_whole(env, &connection)?.map(|seen| seen.text()))
    }

    /// 다시 열린 칸이 받아쓰던 칸인지 정해졌다. 기다리는 동안 온 결과를 처리한다.
    fn settle_place(&mut self, env: &mut JNIEnv, placing: &Placing, same: bool) -> JniResult<()> {
        if !same {
            self.abandon(placing.next);
        }
        for event in std::mem::take(&mut self.missed) {
            self.on_event(env, event)?;
        }
        self.follow(env)
    }

    /// 번호가 `next`보다 앞선 구간의 말을 넣지 않는다.
    fn abandon(&mut self, next: i32) {
        if let Some(typing) = self.typing.take() {
            let kept = self.keeps_words();
            self.leave_words(&typing, next, kept);
            self.typing = Some(typing);
        }
        if let Some(typing) = &mut self.typing {
            typing.abandon(next);
            // 버린 구간의 결과는 처리하지 않으므로, 두면 듣기가 끝날 때까지 말하는 중으로 본다.
            self.unheard.retain(|id| *id >= next);
        }
    }

    /// 받아썼거나, 고쳤거나, 고른 글이 있는지 여부. 고른 글은 버튼을 누를 때 읽는다.
    fn has_target(&self) -> bool {
        let dictated = || {
            let typing = self.typing.as_ref().filter(|typing| !self.stale && !typing.speaks());
            typing.is_some_and(|typing| !typing.typed().trim().is_empty())
        };
        let fixed = || self.fixed.last().is_some_and(|fixed| !fixed.undo.now().is_empty());
        !self.ours && !self.field.password && (self.selected.is_some() || fixed() || dictated())
    }

    /// 고칠 글을 정하고 지시를 듣기 시작한다. `sample`은 자동 시험에서 마이크 대신 넣는 음성과, 그 말 대신 읽는 지시다.
    fn fix(&mut self, env: &mut JNIEnv, sample: Option<(Playback, String)>) -> JniResult<()> {
        self.finish_hand(env)?;
        if self.closed || self.field.password {
            return Ok(());
        }
        if self.ours {
            return self.miss(env, &Miss::Unreadable);
        }
        // 다듬던 글을 고칠 글로 쓰려면 확정되어 있어야 한다.
        self.give_in(env)?;
        self.confirm(env)?;
        let own = self.own_text();
        self.drop_completion(env, own.as_deref())?;
        // 글 전체를 알려 주지 않는 앱에서는 바꿀 수 없다. 지시를 다 듣기 전에 알린다.
        let connection = self.connection(env)?;
        let seen = connection.map(|connection| read_whole(env, &connection)).transpose()?.flatten();
        if seen.is_none() {
            return self.miss(env, &Miss::Unreadable);
        }
        let fixing = match self.selected {
            Some(length) => {
                let before = self.text_before(env, BEFORE)?.unwrap_or_default();
                let text = self.selection(env)?;
                text.ok_or(Miss::Unreadable).and_then(|text| Fixing::selected(&text, length, &before))
            }
            None => self.fix_behind(env, own.as_deref())?,
        };
        let fixing = match fixing {
            Ok(fixing) => fixing,
            Err(miss) => return self.miss(env, &miss),
        };
        // 비밀번호처럼 말한 그대로 받는다. 글을 다듬으면 지시의 말이 바뀔 수 있다.
        controller().type_into(Field { secret: true, password: true, phrase: true, ..Field::default() });
        let (playback, script) = sample.unzip();
        if let Some(first) = controller().listen_for_keyboard(false, false, playback) {
            // 지시를 말하는 동안 모델을 열어 두면 답을 기다리는 시간이 줄어든다. 모델이 없으면 아무 일도 하지 않는다.
            controller().prepare_writer();
            self.typing.iter_mut().for_each(Typing::end);
            self.scene.set_fixing(Some(Caption::Target(fixing.target().to_owned())), uptime());
            let silence = VadConfig::default().min_silence_ms;
            let fixing = fixing.listen(first, silence, uptime()).scripted(script);
            self.scene.clear_notice();
            self.scene.set_quiet(fixing.quiet());
            self.fixing = Some(fixing);
            return Ok(());
        }
        // 모델이나 마이크가 준비되지 않아 듣지 못한다. 까닭은 키보드의 가운데에 나온다.
        self.put_back(env)
    }

    /// 이 키보드로 방금 고쳤거나 받아쓴, 커서 앞의 글.
    fn own_text(&self) -> Option<String> {
        let fixed = self.fixed.last().map(|fixed| fixed.undo.now());
        let typed = || self.typing.as_ref().filter(|typing| !self.stale && !typing.speaks()).map(Typing::typed);
        fixed.or_else(typed).filter(|text| !text.trim().is_empty()).map(str::to_owned)
    }

    /// 커서 앞의 글을 고칠 준비를 한다. `own`이 그 자리에 없으면 커서가 있는 줄을 고친다. 앱이 받아쓴 글을 바꿨을 수도 있고, 이
    /// 키보드로 적지 않은 글일 수도 있다.
    fn fix_behind(&mut self, env: &mut JNIEnv, own: Option<&str>) -> JniResult<Result<Fixing, Miss>> {
        if let Some(own) = own
            && let Some(before) = self.text_before(env, Fixing::reach(own))?
            && let Ok(fixing) = Fixing::behind(own, &before)
        {
            return Ok(Ok(fixing));
        }
        self.fix_line(env)
    }

    /// 커서가 있는 줄을 고칠 준비를 한다. 고칠 글이 커서의 바로 앞에 오게 커서를 옮기고, 고치지 않고 끝나면 되돌려 놓는다.
    fn fix_line(&mut self, env: &mut JNIEnv) -> JniResult<Result<Fixing, Miss>> {
        let Some(before) = self.text_before(env, Fixing::NEAR)? else { return Ok(Err(Miss::Unreadable)) };
        let after = self.text_near(env, "getTextAfterCursor", Fixing::NEAR)?.unwrap_or_default();
        let Some(line) = Fixing::line(&before, &after) else { return Ok(Err(Miss::Empty)) };
        if line.ahead != 0 {
            let Some(connection) = self.connection(env)? else { return Ok(Err(Miss::Unreadable)) };
            let Some(seen) = read_whole(env, &connection)? else { return Ok(Err(Miss::Unreadable)) };
            let (from, to) = (seen.cursor(), seen.cursor() + line.ahead);
            call(env, &connection, "setSelection", "(II)Z", &[JValue::Int(to), JValue::Int(to)])?;
            self.came_from = Some((from, to));
        }
        let before = self.text_before(env, Fixing::reach(&line.target))?;
        Ok(before.ok_or(Miss::Unreadable).and_then(|before| Fixing::behind(&line.target, &before)))
    }

    /// 고치지 않았으므로, 고치려고 옮긴 커서를 제자리로 돌려놓는다. 그 사이에 커서가 옮겨졌으면 그대로 둔다.
    fn put_back(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        if let Some((from, to)) = self.came_from.take()
            && self.selected.is_none()
            && let Some(connection) = self.connection(env)?
            && read_whole(env, &connection)?.is_some_and(|seen| seen.cursor() == to)
        {
            call(env, &connection, "setSelection", "(II)Z", &[JValue::Int(from), JValue::Int(from)])?;
        }
        Ok(())
    }

    /// 고른 글이 주소창이 `own`의 뒤에 스스로 채운 글인지 여부.
    fn is_completion(&self, env: &mut JNIEnv, own: &str) -> JniResult<bool> {
        if !self.field.phrase || self.selected.is_none() {
            return Ok(false);
        }
        let before = self.text_before(env, Fixing::reach(own))?;
        let after = self.text_near(env, "getTextAfterCursor", 1)?;
        Ok(self.completion.is_filled(own, before.as_deref(), after.as_deref()))
    }

    /// 주소창이 채운 글을 지운다. 되돌릴 수 없으므로 앱이 채운 것이 확실할 때만 한다.
    fn drop_completion(&mut self, env: &mut JNIEnv, own: Option<&str>) -> JniResult<()> {
        let Some(own) = own.filter(|own| !own.is_empty()) else { return Ok(()) };
        if self.is_completion(env, own)?
            && let Some(connection) = self.connection(env)?
        {
            self.put(env, &connection, "commitText", "")?;
            self.selected = None;
        }
        Ok(())
    }

    fn miss(&mut self, env: &mut JNIEnv, miss: &Miss) -> JniResult<()> {
        self.put_back(env)?;
        let text = miss.text();
        self.view.announce(&text);
        if miss.is_plain() {
            self.scene.refuse(Target::Fix, uptime());
        } else {
            self.scene.notify(text, uptime());
        }
        Ok(())
    }

    /// 커서가 고친 글의 뒤에 없으면 더는 되돌리지 않는다. 고친 글이 들어간 것을 확인하지 못했던 것이면 알린다.
    fn check_fixed(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let Some(last) = self.fixed.last() else { return Ok(()) };
        let (length, sure) = (Fixing::reach(last.undo.now()), last.sure);
        let Some(before) = self.text_before(env, length)? else { return Ok(()) };
        if !sure && let Some(last) = self.fixed.last_mut() {
            let was = last.undo.now().to_owned();
            last.undo.find(&before);
            let (dictated, now) = (last.dictated, last.undo.now().to_owned());
            if dictated && now != was {
                let held = self.typing.as_ref().and_then(Typing::unsaid);
                self.rewrite(true, &now, held);
            }
        }
        let Some(last) = self.fixed.last() else { return Ok(()) };
        // 글을 바꾸면서 선택했던 범위를 늦게 알리는 앱이 있다. 지금도 선택되어 있는지 읽는다.
        if self.selected.is_some() && self.selection(env)?.is_none_or(|text| text.is_empty()) {
            self.selected = None;
        }
        let completed = last.undo.fits(&before) && self.is_completion(env, last.undo.now())?;
        if completed || self.selected.is_none() && last.undo.fits(&before) {
            self.fixed.iter_mut().for_each(|fixed| fixed.sure = true);
            return Ok(());
        }
        self.keep();
        if sure {
            return Ok(());
        }
        self.typing.iter_mut().for_each(|typing| typing.moved(""));
        self.stale = true;
        self.miss(env, &Miss::Unsure)
    }

    /// 고칠 글이 제자리에 없으면 듣기를 멈춘다. 무엇을 말해도 고칠 수 없는데 마이크를 켜 두지 않는다.
    fn check_target(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        if let Some(target) = self.fixing.as_ref().filter(|fixing| fixing.place() == Place::Behind).map(Fixing::target)
        {
            // 듣는 동안 주소창이 뒤를 채웠을 수 있다.
            let target = target.to_owned();
            self.drop_completion(env, Some(&target))?;
        }
        let waiting = self.asking.as_ref().map(Asking::unread);
        let (place, target) = match (&self.fixing, waiting) {
            (Some(fixing), _) => (fixing.place(), fixing.target()),
            (_, Some(unread)) => (unread.place(), unread.target()),
            _ => return Ok(()),
        };
        let there = match place {
            Place::Behind if self.selected.is_some() => Some(false),
            Place::Behind => {
                self.text_before(env, Fixing::reach(target))?.map(|before| match (&self.fixing, waiting) {
                    (Some(fixing), _) => fixing.stands(&before),
                    (_, unread) => unread.is_some_and(|unread| unread.stands(&before)),
                })
            }
            Place::Selected if self.selected.is_none() => Some(false),
            Place::Selected => self.selection(env)?.map(|text| text == target),
        };
        if there != Some(false) {
            return Ok(());
        }
        // 주소창처럼 글을 넣은 직후에 앱이 스스로 바꾸는 칸이 있다. 들은 것은 두고 바뀐 글을 고친다.
        let behind = place == Place::Behind && self.selected.is_none();
        if self.fixing.is_some() && behind && self.completion.is_fresh(uptime()) {
            self.came_from = None;
            if let Ok(other) = self.fix_line(env)?
                && let Some(fixing) = &mut self.fixing
            {
                fixing.turn_to(other);
                if fixing.said().is_empty() {
                    self.scene.set_fixing(Some(Caption::Target(fixing.target().to_owned())), uptime());
                }
                return Ok(());
            }
        }
        if self.end_fixing().is_some() {
            controller().stop_typing();
        }
        self.end_asking(env)?;
        self.miss(env, &Miss::Moved)
    }

    /// 지시를 더 듣지 않는다.
    fn end_fixing(&mut self) -> Option<Fixing> {
        self.scene.set_fixing(None, uptime());
        self.scene.set_quiet(None);
        self.fixing.take()
    }

    /// 지시를 다 들었다. 그대로 고친다.
    fn apply(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let Some(fixing) = self.end_fixing() else { return Ok(()) };
        let done = match fixing.finish() {
            Ok(Outcome::Undo) => return self.unfix(env),
            Ok(Outcome::Fixed(done)) => *done,
            Ok(Outcome::Unread(unread)) => return self.think(env, *unread),
            Err(Miss::Told) => {
                self.show_undo();
                return self.put_back(env);
            }
            Err(miss) => {
                self.show_undo();
                return self.miss(env, &miss);
            }
        };
        let (done, held) = self.trim(done);
        self.insert(env, done, held).map(drop)
    }

    /// 이번에 받아쓴 글을 고친 것인지 여부.
    fn is_dictated(&self, fixed: &Fixed) -> bool {
        let typed = self.typing.as_ref().map(|typing| typing.typed());
        fixed.swap.place == Place::Behind && typed == Some(fixed.swap.from.as_str())
    }

    /// 문장 부호를 넣지 않는 입력란이면 고친 글에서도 뺀다. 그 뒤에 넣지 않은 마침표도 돌려준다.
    fn trim(&self, fixed: Fixed) -> (Fixed, Option<char>) {
        let trims = self.is_dictated(&fixed) && !fixed.names_marks();
        let Some(typing) = self.typing.as_ref().filter(|_| trims) else { return (fixed, None) };
        let (text, stop) = typing.trimmed(fixed.undo.now());
        (fixed.with_text(&text), stop)
    }

    /// 고친 글을 입력란에 넣는다. 넣었으면 `true`다. `held`는 그 뒤에 넣지 않은 마침표다.
    fn insert(&mut self, env: &mut JNIEnv, done: Fixed, held: Option<char>) -> JniResult<bool> {
        let dictated = self.is_dictated(&done);
        if done.swap.place == Place::Behind {
            self.drop_completion(env, Some(&done.swap.from))?;
        }
        let Swapped { end, text, sure } = match self.swap(env, &done.swap)? {
            Ok(landed) => landed,
            Err(miss) => {
                if miss == Miss::Moved {
                    self.keep();
                }
                self.show_undo();
                return self.miss(env, &miss).map(|()| false);
            }
        };
        self.came_from = None;
        let before = self.typing.as_ref().and_then(Typing::unsaid);
        self.rewrite(dictated, &text, held);
        self.selected = None;
        self.view.announce(&done.summary);
        self.fixed.push(Reversible {
            turn: done.turn(),
            undo: done.undo.lands(text, end),
            summary: done.summary,
            dictated,
            held: before,
            sure,
            again: None,
        });
        self.show_undo();
        Ok(true)
    }

    // 저절로 다듬기 --------------------------------------------------------------

    /// 다듬을 글과 맡긴 글을 맞추고, 온 답을 넣고, 확정할 때가 된 글을 확정한다. 일을 하나 마칠 때마다 부른다.
    fn tidy(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        // 화면을 돌리는 동안에는 입력란이 없다. 다시 열리면 이어 간다.
        if self.closed || self.turn.waits() {
            return Ok(());
        }
        self.catch_up(env, false)?;
        self.learn(env)?;
        self.insert_called(env)?;
        self.undouble(env)?;
        let listening = matches!(self.scene.face(), Face::Listening { .. });
        let partials = controller().view.settings().partials;
        let speaking = listening && !self.unheard.is_empty();
        let ear = Ear { listening, speaking, partials, end: self.room(env)?, rests: self.pause(env, speaking)? };
        let (mut typing, mut tidying) = (self.typing.take(), std::mem::take(&mut self.tidying));
        let heard = typing.as_ref().is_some_and(|typing| typing.bundle().is_some());
        let mut none = Typing::default();
        let now = uptime();
        let tidied = if heard {
            let typing = typing.as_mut().unwrap_or(&mut none);
            self.with_line(env, Tidied::default(), |pen, line| pen.tidy(line, typing, &mut tidying, ear, now))
        } else {
            Ok(self.pen.tidy_nothing(typing.as_mut().unwrap_or(&mut none), &mut tidying, ear, now))
        };
        (self.typing, self.tidying) = (typing, tidying);
        let Tidied { steps, replaced, settled, moved } = tidied?;
        self.stale |= moved;
        if replaced || settled || moved {
            // 글의 내용은 로그에 적지 않는다. 시각은 로그의 줄마다 있다.
            let speaks = self.typing.as_ref().is_some_and(Typing::speaks);
            let counts = self.tidying.counts();
            info!(
                "Verbatim",
                "tidy wrote: replaced={replaced} settled={settled} moved={moved} left={speaks} {counts:?}"
            );
            self.completion.write(now);
            self.show_undo();
        }
        let mut refused = false;
        for step in steps {
            match step {
                TidyStep::Ask { number, text, language } => refused |= !self.ask_to_tidy(number, text, language),
                TidyStep::Put { swap, held } => self.arrange(env, &swap, held, say::keyboard::tidied())?,
                TidyStep::Stop => {
                    info!("Verbatim", "tidy stopped");
                    self.stop_tidying();
                }
                TidyStep::Write { .. } => {}
            }
        }
        // 듣는 동안에는 듣고 있다는 것을 보여 준다.
        if matches!(self.again, Again::Running(_)) && !listening {
            self.scene.show_rehearing(uptime());
        } else {
            self.scene.set_arranging(self.tidying.arranges() && !listening, uptime());
        }
        self.show_undo();
        self.write_in_manner(env)?;
        self.tell_cut_short(env)?;
        // 맡지 않았다는 것도 답이다. 다시 묻지 않으므로 끝난다.
        if refused { self.tidy(env) } else { Ok(()) }
    }

    /// 말이 끝났으면 말한 글 전체를 정리할 입력란.
    fn room(&mut self, env: &mut JNIEnv) -> JniResult<Option<Room>> {
        let ended = *self.scene.face() == Face::Ready && self.scene.choice().is_some();
        if ended { self.open_room(env) } else { Ok(None) }
    }

    /// 마이크를 켠 채 쉬고 있으면 말한 글 전체를 정리할 입력란. 말하는 동안에는 쓰지 않으므로 입력란을 읽지 않는다.
    fn pause(&mut self, env: &mut JNIEnv, speaking: bool) -> JniResult<Option<Room>> {
        let listening = matches!(self.scene.face(), Face::Listening { .. });
        let speaks = speaking || self.typing.as_ref().is_some_and(|typing| typing.is_hearing() || typing.is_unheard());
        if listening && !speaks { self.open_room(env) } else { Ok(None) }
    }

    /// 말해서 넣은 글을 사용자가 고쳤는지 본다. 일을 하나 마칠 때마다 부른다.
    fn watch_fixes(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        // 주소와 이메일에는 낱말로 볼 것이 없다.
        let learns = self.learns && self.field.style == Style::Prose;
        let typed = self.typing.as_ref().filter(|_| learns).map_or("", |typing| typing.typed());
        let changes = self.watching.follow(typed, uptime());
        learn_fixes(changes, self.talk);
        if self.watching.next().is_some_and(|at| at <= uptime()) { self.look_at_fixes(env) } else { Ok(()) }
    }

    /// 고치던 글이 있으면 입력란을 읽어 둔다. 답이 늦은 앱에서는 읽지 않는다.
    fn look_at_fixes(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        if self.watching.next().is_none() {
            return Ok(());
        }
        let connection = if self.pen.rests(uptime()) { None } else { self.connection(env)? };
        let seen = match connection.filter(|_| !self.ours) {
            Some(connection) => env.with_local_frame(16, |env| read_whole(env, &connection))?,
            None => None,
        };
        self.watching.read(seen.map(|seen| seen.text()).as_deref());
        Ok(())
    }

    /// 말한 글을 정리해도 되는 입력란.
    fn open_room(&mut self, env: &mut JNIEnv) -> JniResult<Option<Room>> {
        let pencil = self.fixing.is_some() || self.asking.is_some();
        let open = !self.ours && !self.stale && self.selected.is_none() && !self.pen.rests(uptime());
        // 글자 판이 열려 있어도 정리한다. 손으로 고치기 시작하면 말한 글이 그대로가 아니므로 그만둔다.
        let spoke = self.typing.as_ref().is_some_and(|typing| typing.speaks() || !typing.typed().is_empty());
        // 두 번 적힌 채로 정리하면 언어 모델이 같은 글을 두 번 받는다.
        let doubled = self.typing.as_ref().is_some_and(Typing::is_doubled);
        if !open || pencil || !spoke || doubled {
            return Ok(None);
        }
        let listening = matches!(self.scene.face(), Face::Listening { .. });
        if self.whole == Some(false) && !listening && std::mem::take(&mut self.rushed) {
            self.whole = None;
        }
        if self.whole.is_none() {
            self.rushed = listening;
            // 글 전체를 알려 주지 않거나 늦게 알려 주는 칸에서는 정리한 글을 넣을 수 없으므로 묻지 않는다.
            let since = uptime();
            let seen = match self.connection(env)? {
                Some(connection) => read_whole(env, &connection)?.is_some(),
                None => return Ok(None),
            };
            let took = uptime() - since;
            info!("Verbatim", "tidy room: seen={seen} readMs={took}");
            self.whole = Some(seen && took <= SLOW);
        }
        Ok(self.whole.filter(|whole| *whole).map(|_| Room { lines: self.breaks(), waits: self.field.web }))
    }

    /// 여러 줄로 나눈 글을 넣어도 되는 입력란인지 여부.
    fn breaks(&self) -> bool {
        self.field.breaks() && !self.unlined_page && !self.unlined.contains(&self.site.package)
    }

    /// 확정한 말한 글을 정리한 글로 바꾼다. 시키지 않은 일이므로 못 해도 알리지 않는다. 바꿨으면 화면
    /// 낭독기로 `told`를 읽는다.
    fn arrange(&mut self, env: &mut JNIEnv, swap: &Swap, held: Option<char>, told: &str) -> JniResult<()> {
        let stands = !self.stale && self.with_line(env, false, |pen, line| pen.stands(line, &swap.from))?;
        let done = if stands { self.swap(env, swap)? } else { Err(Miss::Moved) };
        info!("Verbatim", "tidy arranged: stands={stands} done={:?}", done.as_ref().map(|done| done.sure).ok());
        match done {
            Ok(Swapped { text, sure: true, .. }) => {
                self.scene.keys().rewritten(&swap.from, &text);
                self.typing.iter_mut().for_each(|typing| typing.retell(&text, held));
                self.show_undo();
                // 듣는 동안 소리 내어 읽으면 마이크에 들어간다.
                if !matches!(self.scene.face(), Face::Listening { .. }) {
                    self.view.announce(told);
                }
                Ok(())
            }
            Ok(Swapped { text, .. }) => {
                self.unsure = Some(Unsure { from: swap.from.clone(), to: text, held, reverts: false });
                self.hold_on();
                Ok(())
            }
            Err(Miss::Refused) if swap.to.contains('\n') => {
                self.refuse_lines();
                Ok(())
            }
            Err(_) => Ok(()),
        }
    }

    /// 정리한 글이 들어갔는지 읽지 못했으면, 다시 읽은 커서 앞의 글 `before`로 정한다.
    fn make_sure(&mut self, typing: Option<&mut Typing>, before: Option<&str>) {
        let Some(before) = before else { return };
        let Some(Unsure { from, to, held, reverts }) = self.unsure.take() else { return };
        let Some(typing) = typing.filter(|typing| typing.typed() == from) else { return };
        let longer = || before.encode_utf16().count() >= BEFORE && to.ends_with(before);
        // 줄바꿈의 수를 다르게 읽어 주는 입력란이면, 다음에 찾을 글은 읽은 글이다.
        if let Some(text) = ending(before, &to).or_else(|| longer().then_some(to.as_str())) {
            if self.called.is_some() {
                return typing.inserted(text);
            }
            if reverts {
                return typing.revert();
            }
            typing.retell(text, held);
        }
    }

    /// 앱이 답하지 않을 때 두 번 적힌 글에서 앞의 것을 지운다.
    fn undouble(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let busy = self.stale || self.ours || self.selected.is_some() || self.unsure.is_some();
        if busy || self.calling.is_some() || self.fixing.is_some() || self.asking.is_some() {
            self.pen.stop_undoubling();
            return Ok(());
        }
        let Some(mut typing) = self.typing.take_if(|typing| typing.is_doubled()) else {
            self.pen.stop_undoubling();
            return Ok(());
        };
        if !self.readable {
            // 늘 읽을 수 없는 칸에서는 기다려도 확인하지 못한다.
            typing.leave_doubled();
        }
        let swap = self.with_line(env, None, |pen, line| pen.undouble(line, &mut typing));
        self.typing = Some(typing);
        let Some(swap) = swap? else { return Ok(()) };
        let done = self.swap(env, &swap)?;
        info!("Verbatim", "keyboard: took out a text put twice: {:?}", done.as_ref().map(|done| done.sure).ok());
        match done {
            Ok(Swapped { text, sure: true, .. }) => {
                self.scene.keys().rewritten(&swap.from, &text);
                self.typing.iter_mut().for_each(Typing::undoubled);
                self.show_undo();
            }
            // 지웠는지는 다시 읽어 안다.
            Ok(_) | Err(Miss::Unanswered) => {}
            Err(_) => self.typing.iter_mut().for_each(Typing::leave_doubled),
        }
        if self.unsure.is_some() || !self.typing.as_ref().is_some_and(Typing::is_doubled) {
            self.pen.stop_undoubling();
        }
        Ok(())
    }

    /// 언어 모델에 `text`를 다듬게 한다. 맡지 않으면 `false`이고, 답하지 못한 것으로 적는다.
    fn ask_to_tidy(&mut self, number: u64, text: String, language: Option<String>) -> bool {
        self.stop_tidying();
        let (length, asked, lines) = (text.chars().count(), text.clone(), self.breaks());
        // 언어 모델의 스레드에서 불린다. 글에 따라 확인하는 데 오래 걸리므로 여기에서 한다.
        let question = controller().ask_tidier(&text, language.as_deref(), move |answer| {
            let answer = answer.map_or(Answer::Missing, |answer| Answer::check(&asked, &answer, lines));
            let kind = match answer {
                Answer::Tidied(_) => "tidied",
                Answer::Unsure(_) => "unsure",
                Answer::Same => "same",
                Answer::Refused => "refused",
                Answer::Missing => "missing",
            };
            info!("Verbatim", "tidy answered: number={number} {kind}");
            Self::take_answer(number, answer);
        });
        info!("Verbatim", "tidy asked: number={number} chars={length} taken={}", question.is_some());
        self.await_answer(number, question)
    }

    /// 언어 모델의 스레드에서 온 답을 키보드의 스레드로 넘긴다.
    fn take_answer(number: u64, answer: Answer) {
        post(0, move |env| {
            with_keyboard(env, |keyboard, env| {
                // 그만둔 물음의 답이 새로 맡긴 뒤에 올 수 있다.
                if keyboard.tidy_question.take_if(|(asked, _)| *asked == number).is_some() {
                    keyboard.pen.answer(number, answer);
                }
                // 화면을 돌리는 동안에는 적어 두기만 하고, 입력란이 다시 열리면 넣는다.
                if keyboard.closed { Ok(()) } else { keyboard.follow(env) }
            });
            Ok(())
        });
    }

    fn await_answer(&mut self, number: u64, question: Option<u64>) -> bool {
        self.tidy_question = question.map(|question| (number, question));
        if question.is_none() {
            self.pen.answer(number, Answer::Missing);
        }
        question.is_some()
    }

    fn stop_tidying(&mut self) {
        if let Some((_, question)) = self.tidy_question.take() {
            controller().stop_writer(question);
        }
    }

    /// 다듬던 글을 보이는 대로 확정한다.
    fn confirm(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let Some(mut typing) = self.typing.take_if(|typing| typing.bundle().is_some()) else { return Ok(()) };
        let written = self.with_line(env, Written::Kept, |pen, line| pen.confirm(line, &mut typing));
        self.typing = Some(typing);
        self.stale |= written? == Written::Lost;
        Ok(())
    }

    /// 말하고 있는 글이 다듬을 만해 보이면 언어 모델을 연다. "네"처럼 짧은 말이나, 검색창처럼 다듬지 않는 자리에 하는 말에는 열지
    /// 않는다.
    fn warm(&mut self, segment: &Segment) {
        const WORDS: usize = 3;
        let long = || segment.text.split_whitespace().count() > WORDS;
        let used = self.typing.as_ref().is_some_and(Typing::can_tidy);
        if self.warmed == Some(false) && used && (long() || polish::worth(&segment.text, segment.language.as_deref())) {
            self.warmed = Some(true);
            controller().prepare_tidier();
        }
    }

    /// 저절로 다듬은 글을 다듬기 전의 글로 되돌린다.
    fn untidy(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        self.scene.set_tidied(false, uptime());
        if let Some(text) = self.lost.take() {
            return self.restore(env, &text);
        }
        let Some(swap) = self.typing.as_ref().and_then(Typing::untidy).filter(|_| !self.stale) else { return Ok(()) };
        match self.swap(env, &swap)? {
            Ok(Swapped { sure, .. }) => {
                let swaps = self.typing.iter().flat_map(Typing::swaps);
                if self.talk.is_some() {
                    let habits = controller().learned().habits;
                    habits.change_manner(|manner| manner.undone(&swap.from, &swap.to));
                }
                controller().undo_swaps(swaps.map(|(now, said)| (said.to_owned(), now.to_owned())));
                let listening = matches!(self.scene.face(), Face::Listening { .. });
                if !sure && listening {
                    // 이어 말한 글을 넣기 전에 되돌아갔는지 읽어 본다. 되돌리라고 했으므로 그 답은 기다리지 않고 다시 정리하지도 않는다.
                    self.typing.iter_mut().for_each(Typing::close);
                    self.unsure = Some(Unsure { from: swap.from, to: swap.to, held: None, reverts: true });
                } else if let Some(typing) = &mut self.typing {
                    typing.revert();
                }
                self.show_undo();
                if sure {
                    if !matches!(self.scene.face(), Face::Listening { .. }) {
                        self.view.announce(say::keyboard::reverted());
                    }
                    Ok(())
                } else {
                    self.hold_on();
                    self.miss(env, &Miss::Unsure)
                }
            }
            Err(miss) => {
                self.show_undo();
                self.miss(env, &miss)
            }
        }
    }

    // 사전의 단어로 바꾸기 --------------------------------------------------------

    /// 받아쓴 말이 사전의 단어로도 들리면 누를 수 있게 보여 준다. 정리가 끝나 글이 더 바뀌지 않을 때만 한다.
    fn show_hint(&mut self) {
        let waits = self.tidying.next().is_some() || self.unsure.is_some() || self.again != Again::None;
        let pencil = self.fixing.is_some() || self.asking.is_some();
        let here = !self.closed && !self.ours && !self.stale && self.selected.is_none();
        let ready = here && !waits && !pencil && *self.scene.face() == Face::Ready;
        if let Some(passed) = self.hinting.follow(&mut self.scene, self.typing.as_mut(), ready, uptime()) {
            controller().pass_offer(&passed);
        }
    }

    /// 알약에 보인 말을 사전의 단어로 바꾼다.
    fn take_hint(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let Some(offer) = self.hinting.take() else { return Ok(()) };
        let swap = self.typing.as_ref().and_then(|typing| typing.offering(&offer)).filter(|_| !self.stale);
        let Some(swap) = swap else { return Ok(()) };
        match self.swap(env, &swap)? {
            Ok(Swapped { text, sure, .. }) => {
                self.scene.keys().rewritten(&swap.from, &text);
                self.typing.iter_mut().for_each(|typing| typing.take(&offer, &text));
                controller().tap_offer(&offer);
                self.show_undo();
                if !sure {
                    return self.miss(env, &Miss::Unsure);
                }
                self.view.announce(&say::keyboard::word_swapped(&offer.right));
                Ok(())
            }
            Err(miss) => {
                self.typing.iter_mut().for_each(Typing::forget_offers);
                self.miss(env, &miss)
            }
        }
    }

    // 다른 언어로 다시 받아쓰기 -----------------------------------------------------

    /// 언어를 바꿨다. 이번에 한 말이 있으면 그 언어로 다시 받아쓴다. 말하는 중이면 말이 끝난 뒤에 한다.
    fn want_again(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        controller().stop_rehearing();
        self.again = Again::None;
        let Some(typing) = self.typing.as_ref().filter(|typing| typing.whole_from().is_some()) else { return Ok(()) };
        let speaks = matches!(self.scene.face(), Face::Listening { .. } | Face::Transcribing);
        if typing.typed().is_empty() && !typing.speaks() {
            // 아직 한 말이 없다. 이제부터 하는 말은 바꾼 언어로 받아쓴다.
            return Ok(());
        }
        self.again = Again::Wanted;
        if speaks {
            let settings = controller().view.settings();
            let label = catalog::spoken(settings.language.as_deref()).short();
            self.scene.tell(say::keyboard::will_rehear(label), uptime());
        }
        self.hear_again(env)
    }

    /// 다시 받아쓰기로 했고 말이 끝나 글을 다 넣었으면 시작한다.
    fn hear_again(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let free = self.fixing.is_none() && self.asking.is_none() && self.sending.is_none();
        let idle = *self.scene.face() == Face::Ready && free;
        if self.again != Again::Wanted || !idle || self.closed || self.turn.waits() || self.placing.is_some() {
            return Ok(());
        }
        let Some(typing) = self.typing.as_ref().filter(|typing| typing.is_all_heard()) else { return Ok(()) };
        let first = typing.whole_from();
        self.again = Again::None;
        // 정리하던 글이 나중에 들어오면 다시 받아쓴 글을 덮는다.
        self.stop_tidying();
        self.tidying.forget();
        self.confirm(env)?;
        self.typing.iter_mut().for_each(Typing::close);
        let Some(first) = first.filter(|_| !self.stale && !self.ours) else { return Ok(()) };
        if controller().view.settings().language == self.tongue {
            // 이미 그렇게 받아쓴 글이다.
            return Ok(());
        }
        self.agains += 1;
        let number = self.agains;
        let started = controller().rehear(first, move |segments| {
            post(0, move |env| {
                with_keyboard(env, |keyboard, env| {
                    if keyboard.closed || keyboard.again != Again::Running(number) {
                        return Ok(());
                    }
                    keyboard.again = Again::None;
                    env.with_local_frame(64, |env| keyboard.heard_again(env, first, segments))?;
                    keyboard.follow(env)
                });
                Ok(())
            });
        });
        // 말한 지 오래되어 소리를 지웠으면 다음 말의 언어만 바꾼 것이다.
        if started {
            self.again = Again::Running(number);
        }
        Ok(())
    }

    /// 다시 받아쓴 글이 왔다. 그 사이에 손을 댔으면 그대로 둔다.
    fn heard_again(&mut self, env: &mut JNIEnv, first: i32, segments: Option<Vec<Segment>>) -> JniResult<()> {
        let Some(segments) = segments else {
            self.scene.tell(say::keyboard::rehear_failed().to_owned(), uptime());
            return Ok(());
        };
        let typing = self.typing.as_ref().filter(|typing| typing.whole_from() == Some(first) && !self.stale);
        let Some((swap, held)) = typing.and_then(|typing| typing.again(&segments)) else { return Ok(()) };
        if swap.from == swap.to {
            self.tongue = controller().view.settings().language;
            controller().put_typed(segments);
            self.scene.tell(say::keyboard::rehear_same().to_owned(), uptime());
            return Ok(());
        }
        let settings = controller().view.settings();
        let label = catalog::spoken(settings.language.as_deref()).short();
        let Some(before) = self.text_before(env, Fixing::reach(&swap.from))? else {
            return self.miss(env, &Miss::Unanswered);
        };
        let Some(fixed) = Fixed::again(swap, &before, label) else { return self.miss(env, &Miss::Moved) };
        let ids: Vec<i32> = segments.iter().map(|segment| segment.id).collect();
        let old = controller().view.typed().into_iter().filter(|segment| ids.contains(&segment.id)).collect();
        if self.insert(env, fixed, held)? {
            self.typing.iter_mut().for_each(|typing| typing.stays_whole(first));
            if let Some(fixed) = self.fixed.last_mut() {
                fixed.again = Some((first, old, std::mem::replace(&mut self.tongue, settings.language.clone())));
            }
            controller().put_typed(segments);
        }
        self.forget_later();
        Ok(())
    }

    /// 지금부터 [`ECHO`]가 지나면 소리를 지운다. 그 사이에 새로 말하거나 다시 받아썼으면 그때부터 다시 센다.
    fn forget_later(&mut self) {
        self.fades += 1;
        let number = self.fades;
        Self::later(ECHO, move |keyboard, _| {
            if keyboard.fades == number && keyboard.again == Again::None && *keyboard.scene.face() == Face::Ready {
                controller().forget_spoken(false);
            }
            Ok(())
        });
    }

    /// 이번에 한 말을 다시 받아쓸 수 없게 되었으면 그 소리를 지운다. 보냈거나 손을 댔을 때다.
    fn forget_spoken(&mut self) {
        if self.typing.as_ref().is_none_or(|typing| typing.whole_from().is_none()) {
            self.again = Again::None;
            controller().forget_spoken(false);
        }
    }

    // 언어 모델 ----------------------------------------------------------------

    /// 규칙이 읽지 못한 지시를 언어 모델에 맡긴다. 모델이 없으면 할 수 있는 말을 알린다.
    fn think(&mut self, env: &mut JNIEnv, unread: Unread) -> JniResult<()> {
        self.show_undo();
        let chosen = controller().view.read(|state| {
            let model = state.writer_model()?;
            let writer = model.writer?.kind;
            Some(Model { writer, think: state.settings.thinks(model) })
        });
        let script = self.answer.take();
        let scripted = script.as_ref().map(|_| Model { writer: rewrite::Writer::Lfm3, think: false });
        let Some(model) = scripted.or(chosen) else {
            // 듣는 동안 깨진 모델을 지웠다고 알렸으면, 모델을 받으라는 글로 덮지 않는다.
            return if self.scene.is_notifying() { self.put_back(env) } else { self.miss(env, &unread.miss()) };
        };
        let turns: Vec<rewrite::Turn> = self.fixed.iter().map(|fixed| fixed.turn.clone()).collect();
        let since = uptime();
        let asking = match Asking::new(unread, model, &turns, since) {
            Ok(asking) => asking,
            Err(miss) => return self.miss(env, &miss),
        };
        self.scene.clear_notice();
        self.scene.think(asking.unread().said().to_owned(), since);
        self.keep_screen_on(env, true)?;
        let ask = asking.ask().clone();
        self.asking = Some(asking);
        // 미리 열던 중이면 그것이 끝난 뒤에 답하기 시작한다.
        self.set_opening(controller().view.read(|state| state.writer));
        self.watch_answer(since);
        // 고친 글은 고리의 옆에 보인다. 이 글은 화면 낭독기가 읽는다.
        let told = || say::keyboard::fixed().to_owned();
        if let Some(answer) = script {
            // 시험용 답이 오는 데 걸리는 시간.
            const SCRIPTED: u64 = 3000;
            Self::later(SCRIPTED, move |keyboard, env| keyboard.answered(env, since, Ok((answer, told()))));
            return Ok(());
        }
        // 언어 모델의 스레드에서 불린다.
        let question = controller().ask_writer(&ask, move |reply| {
            let answer = match reply {
                Reply::Step(step) => {
                    let status = if step == Step::Opening { Status::Opening } else { Status::Busy };
                    return Self::later(0, move |keyboard, _| {
                        keyboard.set_opening(status);
                        Ok(())
                    });
                }
                Reply::Done(done) if done.cut => Err(Miss::Failed(say::keyboard::answer_cut().to_owned())),
                Reply::Done(done) => Ok((done.text, told())),
                Reply::Failed(failure) => Err(Miss::Failed(failure.text().to_owned())),
            };
            Self::later(0, move |keyboard, env| keyboard.answered(env, since, answer));
        });
        self.question = Some(question);
        Ok(())
    }

    /// 답을 기다리는 동안 모델이 열리는 중인지 알린다.
    fn set_opening(&mut self, status: Status) {
        if let Some(asking) = &mut self.asking {
            let opening = status == Status::Opening;
            let since = asking.since();
            let changed = asking.set_opening(opening, uptime());
            self.scene.set_opening(opening);
            if changed {
                self.watch_answer(since);
            }
        }
    }

    /// 정해진 때까지 답이 없으면 그만둔다. 모델을 여는 동안 그때가 늦춰질 수 있다.
    fn watch_answer(&self, since: u64) {
        let Some(asking) = self.asking.as_ref().filter(|asking| asking.since() == since) else { return };
        Self::later(asking.left(uptime()), move |keyboard, env| {
            let left = keyboard.asking.as_ref().filter(|asking| asking.since() == since).map(|a| a.left(uptime()));
            match left {
                Some(0) => keyboard.answered(env, since, Err(Miss::Late)),
                Some(_) => {
                    keyboard.watch_answer(since);
                    Ok(())
                }
                None => Ok(()),
            }
        });
    }

    /// `delay_ms` 뒤에 메인 스레드에서 `run`을 부르고 화면을 맞춘다. 키보드가 닫혔으면 부르지 않는다.
    fn later(delay_ms: u64, run: impl FnOnce(&mut Self, &mut JNIEnv) -> JniResult<()> + Send + 'static) {
        post(delay_ms, move |env| {
            with_keyboard(env, |keyboard, env| {
                if keyboard.closed {
                    return Ok(());
                }
                run(keyboard, env)?;
                keyboard.follow(env)
            });
            Ok(())
        });
    }

    /// 입력란에 보낸 말한 글을 메모리에 오래 두지 않는다.
    fn forget_sent(&mut self) {
        if self.trail.forget(uptime()) {
            Self::later(trail::LATEST, |keyboard, _| {
                keyboard.forget_sent();
                Ok(())
            });
        }
    }

    /// `since`에 맡긴 지시의 답이 왔다. 그 사이에 멈췄거나 다른 지시를 맡겼으면 버린다.
    ///
    /// `answer`는 생각을 뺀 답과, 넣은 뒤에 보여 줄 짧은 글이다.
    fn answered(&mut self, env: &mut JNIEnv, since: u64, answer: Result<(String, String), Miss>) -> JniResult<()> {
        let Some(asking) = self.asking.take_if(|asking| asking.since() == since) else { return Ok(()) };
        self.end_asking(env)?;
        let proposal = match answer.and_then(|(text, summary)| asking.answer(&text, summary)) {
            Ok(proposal) => proposal,
            Err(miss) => return self.miss(env, &miss),
        };
        self.propose(env, proposal)
    }

    /// 언어 모델의 글을 넣고, 바뀐 곳을 판에 보여 준다.
    fn propose(&mut self, env: &mut JNIEnv, proposal: Proposal) -> JniResult<()> {
        let note = proposal.noted;
        let card = Card::new(&proposal.fixed.change).with_note(note.clone());
        let dictated = self.is_dictated(&proposal.fixed);
        let held = self.typing.as_ref().filter(|_| dictated).and_then(|typing| typing.left(proposal.fixed.undo.now()));
        self.scene.show_card(None, uptime());
        if self.insert(env, proposal.fixed, held)? {
            self.scene.show_card(Some(card), uptime());
            if let Some(note) = &note {
                self.view.announce(note);
            }
            self.buzz(env, Feel::Haptic(Haptic::Done))?;
        }
        Ok(())
    }

    /// 언어 모델이 답하던 것을 멈춘다. 이미 끝났으면 아무 일도 없다.
    fn stop_asking(&mut self) {
        self.asking = None;
        if let Some(question) = self.question.take() {
            controller().stop_writer(question);
        }
    }

    /// 답을 더 기다리지 않는다.
    fn end_asking(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let now = uptime();
        self.stop_asking();
        self.scene.rest(now);
        let listening = matches!(self.scene.face(), Face::Listening { .. });
        self.keep_screen_on(env, listening)
    }

    /// 고친 글을 되돌린다.
    fn unfix(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let now = self.fixed.last().map(|fixed| fixed.undo.now().to_owned());
        self.drop_completion(env, now.as_deref())?;
        let Some(fixed) = self.fixed.last() else {
            self.show_undo();
            return self.miss(env, &Miss::Nothing);
        };
        let there = self.text_before(env, Fixing::reach(fixed.undo.now()))?.map(|before| fixed.undo.fits(&before));
        let undo = fixed.undo.swap();
        let done = match there {
            None => Err(Miss::Unanswered),
            Some(false) => Err(Miss::Moved),
            Some(true) => self.swap(env, &undo)?,
        };
        let Swapped { end, text, sure } = match done {
            Ok(swapped) => swapped,
            Err(miss) => {
                if miss == Miss::Moved {
                    self.keep();
                }
                self.show_undo();
                return self.miss(env, &miss);
            }
        };
        if let Some(fixed) = self.fixed.pop() {
            self.rewrite(fixed.dictated, &text, fixed.held);
            if let Some((first, segments, tongue)) = fixed.again {
                self.tongue = tongue;
                self.typing.iter_mut().for_each(|typing| typing.stays_whole(first));
                controller().put_typed(segments);
                self.forget_later();
            }
            // 글을 모두 뺐던 동안에는 커서가 받아쓴 글의 뒤에 있는지 알 수 없었다. 지금은 읽어서 확인했다.
            self.stale &= !fixed.dictated;
        }
        if let Some(last) = self.fixed.pop() {
            self.fixed.push(Reversible { undo: last.undo.lands(text, end), ..last });
        }
        self.scene.show_card(None, uptime());
        self.show_undo();
        if self.fixed.is_empty() {
            // 같은 자리를 거듭 눌러 받아쓴 글을 지우지 않게, 지우기는 다른 일을 한 뒤에 보여 준다.
            self.scene.set_undo(false);
        }
        if !sure {
            return self.miss(env, &Miss::Unsure);
        }
        self.view.announce(say::keyboard::reverted());
        Ok(())
    }

    /// 입력란의 글을 `text`로 바꿨다. `dictated`면 이번에 받아쓴 글을 바꾼 것이다. `held`는 그 뒤에 넣지 않은 마침표다.
    fn rewrite(&mut self, dictated: bool, text: &str, held: Option<char>) {
        match &mut self.typing {
            Some(typing) if dictated => typing.rewrite(text, held),
            Some(typing) => {
                typing.moved("");
                self.stale = true;
            }
            None => {}
        }
    }

    /// 메신저에 한 말이 끝나고 정리한 글까지 들어갔으면 한 번, 사용자가 메신저에서 쓰는 말투로 바꾼다.
    fn write_in_manner(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let speaks = self.typing.as_ref().is_some_and(Typing::speaks);
        let asks = self.fixing.is_some() || self.asking.is_some() || self.unsure.is_some();
        if *self.scene.face() != Face::Ready || self.tidying.next().is_some() || speaks || asks {
            self.wore = false;
            return Ok(());
        }
        if std::mem::replace(&mut self.wore, true) || self.talk.is_none() || self.stale || self.ours {
            return Ok(());
        }
        let manner = controller().learned().habits.manner();
        let Some((swap, held)) = self.typing.as_ref().and_then(|typing| typing.wear(&manner)) else { return Ok(()) };
        self.arrange(env, &swap, held, say::keyboard::in_my_manner())?;
        let put = self.typing.as_ref().is_some_and(|typing| typing.typed() == swap.to);
        if put && controller().first_manner_notice() {
            self.scene.tell_after(say::keyboard::in_my_manner().to_owned(), uptime());
        }
        Ok(())
    }

    /// 뒤가 빠졌거나 틀렸을 수 있는 구간이 있었음을 말이 끝난 뒤 한 번 알린다. 정리한 글이 들어간 다음이다.
    fn tell_cut_short(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let said = !self.stale && self.typing.as_ref().is_some_and(|typing| !typing.is_unseen());
        self.caution.follow(said, &self.scene);
        let settled = *self.scene.face() == Face::Ready && self.tidying.next().is_none();
        if !settled || self.fixing.is_some() || self.asking.is_some() || !self.caution.is_open() {
            return Ok(());
        }
        // 손을 댄 뒤에는 어느 글이 말한 글인지 알 수 없다. 보냈거나 모두 지워 칸이 비었을 때만 없어진 것으로 본다.
        let stands = said || !self.is_blank(env)?;
        if self.caution.tell(&mut self.scene, stands, uptime()) {
            self.view.announce(verbatim_core::say::models::cut_short());
        }
        Ok(())
    }

    /// 입력란에 글이 없는지 여부. 읽지 못했으면 `false`다.
    fn is_blank(&self, env: &mut JNIEnv) -> JniResult<bool> {
        for method in ["getTextBeforeCursor", "getTextAfterCursor"] {
            if self.text_near(env, method, BEFORE)?.is_none_or(|text| !text.trim().is_empty()) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// 고친 글을 그대로 둔다. 더는 되돌릴 수 없다.
    fn keep(&mut self) {
        self.fixed.clear();
        self.tidying.forget();
        self.scene.set_fixed(None, uptime());
        if self.asking.is_none() && self.fixing.is_none() {
            self.scene.show_card(None, uptime());
        }
    }

    /// 고친 글을 되돌리거나 받아쓴 글을 지우는 버튼을 상태에 맞춘다.
    fn show_undo(&mut self) {
        self.scene.set_fixed(self.fixed.last().map(|fixed| fixed.summary.clone()), uptime());
        let typed = self.typing.as_ref().is_some_and(|typing| !typing.typed().is_empty());
        self.scene.set_undo(typed && !self.stale && !self.ours);
        let tidied = self.typing.as_ref().is_some_and(|typing| typing.untidy().is_some());
        let undoes = tidied && !self.stale && !self.ours || self.lost.is_some();
        self.scene.set_tidied(undoes, uptime());
        self.scene.set_paused(self.typing.as_ref().is_some_and(Typing::is_arranged));
        // 넣고 확인하지 못한 글은 되돌릴 수 없다.
        let unsure = self.unsure.as_ref().filter(|unsure| self.called.is_none() && !unsure.reverts);
        let unsure = unsure.zip(self.typing.as_ref());
        let put = unsure.and_then(|(Unsure { from, to, held, .. }, typing)| typing.putting(from, to, *held));
        let landing = put.is_some_and(|typing| typing.untidy().is_some());
        self.scene.set_landing(landing && !self.stale && !self.ours, uptime());
    }

    /// 조합하는 글이 있으면 떼어 둔다. 비밀번호처럼 남기면 안 되는 글은 두지 않는다.
    fn carry(&mut self) {
        if let Some(composition) = self.scene.keys().carry().filter(|_| !self.field.secret) {
            let (site, hint) = (self.site.clone(), self.hint.clone());
            self.carried = Some(Carry { composition, site, hint, at: uptime() });
            forget_later();
        }
    }

    /// 손으로 조합하던 글을 확정한다. 그대로 두면 말한 글이 그 글을 덮는다.
    fn finish_hand(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        for action in self.scene.keys().finish().to_vec() {
            self.act(env, action)?;
        }
        Ok(())
    }

    /// 이 칸을 다른 칸과 가릴 수 있는지 여부. View.NO_ID이거나 앱이 적지 않은 번호로는 가릴 수 없다.
    fn is_named(&self) -> bool {
        !matches!(self.site.field_id, -1 | 0) && !self.hint.is_empty()
    }

    /// 말한 글이 바뀌었다.
    fn hear(&mut self, env: &mut JNIEnv, segment: &Segment) -> JniResult<()> {
        if let Some(fixing) = self.fixing.as_mut().filter(|fixing| fixing.owns(segment.id)) {
            fixing.update(segment, uptime());
            self.scene.set_quiet(fixing.quiet());
            let said = fixing.said();
            if !said.is_empty() {
                self.scene.set_fixing(Some(Caption::Said(said)), uptime());
            }
            return Ok(());
        }
        self.insert_called(env)?;
        // 밑줄 친 글이 그대로 있지 않으면 앞의 글을 그 자리에 두고, 이 글은 커서의 자리에 새로 넣는다.
        let grip = self.grip(env)?;
        let silent = segment.text.trim().is_empty();
        let adds = |typing: &Typing| !silent && typing.expects(segment.id) && !typing.has_heard(segment.id);
        let settled = grip == Grip::Unread && self.typing.as_ref().is_some_and(adds) && self.let_be(env)?;
        let Some(typing) = self.typing.as_ref().filter(|typing| typing.expects(segment.id)) else { return Ok(()) };
        let new = !typing.shows(segment.id);
        self.unheard.retain(|id| *id != segment.id);
        if silent && segment.pending() {
            self.unheard.push(segment.id);
        }
        if self.warmed.is_some() && segment.state != SegmentState::Listening {
            info!("Verbatim", "tidy heard: segment={} state={:?}", segment.id, segment.state);
        }
        if new && silent && segment.state != SegmentState::Queued {
            // 아직 넣을 글이 없다. 키를 누르는 소리에도 구간이 열린다.
            self.typing.iter_mut().for_each(|typing| typing.open(segment.id, &self.composing));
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
        } else if new && !typing.is_held_for(segment.id)
            || !silent && self.typing.as_mut().is_some_and(|typing| typing.put_hand_first(segment.id))
        {
            self.finish_hand(env)?;
        }
        if !silent && !self.stale && self.typing.as_ref().is_some_and(Typing::needs_look) {
            // 보낸 뒤 비워졌거나 커서를 옮긴 것을 시스템이 아직 알리지 않았을 수 있다.
            // 방금 읽지 못했으면 또 기다리지 않는다.
            let before = if settled { None } else { self.text_before(env, BEFORE)? };
            self.stale = self.typing.as_mut().is_some_and(|typing| typing.has_left(before.as_deref()));
        }
        self.look_around(env)?;
        if self.call(env, segment)? {
            return Ok(());
        }
        self.warm(segment);
        self.caution.hear(segment, &mut self.scene);
        revive::stumble("hear");
        let edits = self.typing.as_mut().map(|typing| typing.update(segment)).unwrap_or_default();
        let heard = self.warmed.is_some() && segment.state == SegmentState::Done && !silent;
        if self.write(env, edits)? == Written::Committed || heard {
            self.scene.landed(uptime());
        }
        Ok(())
    }

    /// 앞서 넣은 글의 뒤를 떠났으면, 다음에 넣을 자리의 앞뒤를 다시 읽는다.
    fn look_around(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        if !self.stale || self.typing.as_ref().is_none_or(|typing| !typing.composed().is_empty()) {
            return Ok(());
        }
        self.stale = false;
        let around = self.around(env)?;
        if let Some(typing) = &mut self.typing {
            typing.follow(around);
            if typing.starts_over() {
                // 보낸 글의 답은 새로 하는 말에 맞지 않는다.
                self.tidying.forget();
                // 끊긴 글도 남아 있지 않다.
                self.caution.withdraw(&mut self.scene);
            }
        }
        Ok(())
    }

    /// 구간 전체가 자주 쓰는 글을 부르는 말이면 앞의 글을 확정하고 그 글을 넣는다. 부르는 말로 다루지 않았으면 `false`다.
    fn call(&mut self, env: &mut JNIEnv, segment: &Segment) -> JniResult<bool> {
        // 다듬으면 숫자의 표기나 간투어가 달라져 부르는 말과 다를 수 있으므로 말한 그대로의 글부터 본다.
        let found = [segment.said(), segment.text.as_str()].iter().find_map(|said| phrases::find(&self.phrases, said));
        let found = found.filter(|_| segment.state == SegmentState::Done && !self.field.password);
        let Some(text) = found.map(|phrase| phrase.text.clone()) else { return Ok(false) };
        let Some(edits) = self.typing.as_mut().and_then(|typing| typing.call(segment)) else { return Ok(false) };
        self.write(env, edits)?;
        let from = self.typing.as_ref().map(|typing| typing.typed().to_owned()).unwrap_or_default();
        self.calling = Some(Calling { from, text, until: uptime() + CALLING });
        self.insert_called(env)?;
        self.scene.landed(uptime());
        Ok(true)
    }

    /// 부르는 말을 자주 쓰는 글로 바꾼다. 넣은 것을 확인했거나 그만두었으면, 그동안 기다리던 뒤의 글을 이어 넣는다.
    ///
    /// 글을 넣을 때마다 입력란을 다시 여는 앱에서는 말을 확정한 직후에 읽지 못하므로 다시 열린 뒤에 바꾼다. 끝내 넣지 못하면 말한 글이
    /// 남는다.
    fn insert_called(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        if let Some(until) = self.holds {
            let before = self.text_before(env, BEFORE)?;
            if before.is_none() && uptime() < until {
                return Ok(());
            }
            self.resume(env, before.as_deref())?;
        }
        if let Some(until) = self.called {
            if self.unsure.is_some() {
                let before = self.text_before(env, BEFORE)?;
                let mut typing = self.typing.take();
                self.make_sure(typing.as_mut(), before.as_deref());
                self.typing = typing;
            }
            if self.unsure.is_some() && uptime() < until {
                return Ok(());
            }
            self.called = None;
            return self.go_on(env);
        }
        let Some(calling) = self.calling.take() else { return Ok(()) };
        let stands = !self.stale && uptime() <= calling.until;
        let typing = self.typing.as_ref().filter(|typing| stands && typing.typed() == calling.from);
        let Some(mut swap) = typing.and_then(|typing| typing.insertion(&calling.text, self.breaks())) else {
            return self.go_on(env);
        };
        let mut done = self.swap(env, &swap)?;
        if matches!(done, Err(Miss::Refused)) && swap.to.contains('\n') {
            // 줄바꿈을 받지 않는 칸이다. 한 줄로 넣는다.
            self.refuse_lines();
            let flat = self.typing.as_ref().and_then(|typing| typing.insertion(&calling.text, false));
            if let Some(flat) = flat {
                swap = flat;
                done = self.swap(env, &swap)?;
            }
        }
        // 글의 내용은 로그에 적지 않는다.
        info!("Verbatim", "phrase put: sure={:?}", done.as_ref().map(|done| done.sure).ok());
        match done {
            Ok(Swapped { text, sure, .. }) => {
                // 등록한 글이 목록이어도 뒤에 말한 글을 그 항목으로 보지 않는다.
                self.listing.forget(&self.site, &text);
                if !sure {
                    self.unsure = Some(Unsure { from: swap.from, to: text, held: None, reverts: false });
                    self.called = Some(uptime() + CALLING);
                    return Ok(());
                }
                self.scene.keys().rewritten(&swap.from, &text);
                self.typing.iter_mut().for_each(|typing| typing.inserted(&text));
                self.view.announce(say::keyboard::phrase_inserted());
            }
            Err(Miss::Unanswered) if !self.typing.as_ref().is_some_and(Typing::is_kept_out) => {
                self.calling = Some(calling);
                return Ok(());
            }
            Err(_) => {}
        }
        self.go_on(env)
    }

    /// 듣는 동안 바꾼 글이 들어갔는지 읽지 못했다. 읽을 때까지 이어 말한 글을 넣지 않고 기다린다. 앱이 입력란을 다시 여는 사이에 넣은 글은
    /// 없어진다.
    fn hold_on(&mut self) {
        if matches!(self.scene.face(), Face::Listening { .. }) {
            self.typing.iter_mut().for_each(Typing::hold_on);
            self.holds = Some(uptime() + CALLING);
        }
    }

    /// 기다리게 한 말이 있으면 더 기다리지 않고 넣는다. 마이크를 다시 누르거나, 키를 누르거나, 키보드가 닫히면 뒤에 넣을 때가 없다.
    fn give_in(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        if self.holds.is_none() && self.called.is_none() && self.calling.is_none() {
            return Ok(());
        }
        // 앱이 멈춰 있으면 읽을 때마다 오래 기다리므로 한 번만 읽어 본다. 고른 글을 풀라는 말은 고를 때 이미 이어 보냈다.
        let mut before = self.text_before(env, BEFORE)?;
        if before.is_some() && self.left.is_some() {
            self.release(env)?;
            before = self.text_before(env, BEFORE)?;
        }
        self.resume(env, before.as_deref())
    }

    /// 지금의 연결이 마지막으로 연 입력란의 것인지 여부. 키보드가 닫힌 사이에 다른 칸으로 옮겨 가면 연결이 먼저 바뀐다.
    fn is_linked(&self, env: &mut JNIEnv) -> JniResult<bool> {
        match (&self.link, self.connection(env)?) {
            (Some(last), Some(link)) => env.is_same_object(last, link),
            _ => Ok(false),
        }
    }

    /// 읽은 커서 앞의 글 `before`로 바꾼 글이 들어갔는지 정하고, 기다리던 글을 넣는다. 그사이에 칸을 비웠거나 커서를 옮겼으면 앞뒤를 다시 읽는다.
    fn resume(&mut self, env: &mut JNIEnv, before: Option<&str>) -> JniResult<()> {
        let mut typing = self.typing.take();
        self.make_sure(typing.as_mut(), before);
        self.typing = typing;
        (self.holds, self.called, self.calling) = (None, None, None);
        self.typing.iter_mut().for_each(Typing::let_go);
        // 읽지 못했으면 커서가 그대로 있는 것으로 본다.
        if before.is_some() && self.typing.as_ref().is_some_and(Typing::needs_look) {
            self.stale |= self.typing.as_mut().is_some_and(|typing| typing.has_left(before));
        }
        self.look_around(env)?;
        self.go_on(env)
    }

    /// 자주 쓰는 글을 넣는 동안 기다리던 글을 넣는다.
    fn go_on(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let edits = self.typing.as_mut().map(Typing::go_on).unwrap_or_default();
        self.write(env, edits)?;
        self.show_undo();
        Ok(())
    }

    /// 이 입력란은 줄을 나눈 글을 받지 않는다.
    fn refuse_lines(&mut self) {
        if self.field.web {
            self.unlined_page = true;
        } else {
            self.unlined.push(self.site.package.clone());
        }
    }

    /// 말소리가 아니어서 구간이 없어졌다.
    fn unhear(&mut self, env: &mut JNIEnv, id: i32) -> JniResult<()> {
        if let Some(fixing) = self.fixing.as_mut().filter(|fixing| fixing.owns(id)) {
            fixing.drop(id, uptime());
            self.scene.set_quiet(fixing.quiet());
            return Ok(());
        }
        self.unheard.retain(|unheard| *unheard != id);
        self.grip(env)?;
        let Some(typing) = self.typing.as_mut().filter(|typing| typing.shows(id)) else { return Ok(()) };
        let edits = typing.drop(id);
        self.write(env, edits).map(drop)
    }

    /// 이번에 말한 글을 입력란에서 없앤다.
    fn take_back(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        self.scene.set_undo(false);
        self.caution.take_back(&mut self.scene);
        self.grip(env)?;
        let Some(mut typing) = self.typing.take() else { return Ok(()) };
        self.completion.write(uptime());
        // 그 사이에 사용자가 고쳤으면 그대로 둔다.
        let taken = self.with_line(env, (), |pen, line| pen.take_back(line, &mut typing));
        controller().settle_typing();
        taken
    }

    /// 키보드가 사용자에게 보이는지 여부. 시스템이 닫혔다고 알리지 않은 것까지 안다.
    fn is_shown(&self, env: &mut JNIEnv) -> JniResult<bool> {
        Ok(env.call_method(&self.service, "isInputViewShown", "()Z", &[])?.z()?
            && env.call_method(&self.view.view, "isShown", "()Z", &[])?.z()?)
    }

    /// 받아쓰던 칸으로 보이는지 여부. 번호를 주지 않는 앱의 다른 칸은 안내 글로 가린다.
    fn is_same_field(&self, env: &mut JNIEnv, editor: &JObject) -> JniResult<bool> {
        let (site, ..) = read_site(env, editor)?;
        Ok(self.site.stays(&site, true) && self.hint == read_hint(env, editor)?)
    }

    /// 말한 글을 보냈거나 손대서 최종 결과를 넣지 않게 되었으면 다시 받아쓰지 않게 한다.
    ///
    /// 글을 읽을 수 없는 칸에서는 보냈는지 알 수 없어, 보낸 뒤에 바뀐 글이 빈 칸에 다시 적힌다. 그런 칸에서는 처음부터 다시 받아쓰지 않는다.
    fn let_go(&mut self) {
        self.forget_spoken();
        let Some(typing) = &self.typing else { return };
        if !self.readable || self.pen.rests(uptime()) {
            controller().settle_typing();
        } else {
            controller().settle_forgotten(|id| !typing.expects(id));
        }
    }

    /// 입력란을 떠나기 전에, 돌아와 이어 말할 때 넣을 마침표를 기억한다.
    fn leave(&mut self) {
        if let Some(mut typing) = self.typing.clone() {
            // 다듬던 글은 떠난 뒤에도 보이는 대로 남는다. 그 글의 마침표까지 기억한다.
            typing.confirm();
            self.leaving.leave(&self.site, &typing);
        }
    }

    /// 듣고 있으면 멈추고, 남은 글을 더 넣지 않는다.
    fn finish(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        (self.turn, self.missed, self.dropped) = (Turn::default(), Vec::new(), false);
        (self.spot, self.placing) = (None, None);
        (self.calling, self.called, self.holds) = (None, None, None);
        self.caution.withdraw(&mut self.scene);
        // 화면이 생각하는 중인지는 `end_fixing`이 지우므로 그보다 먼저 끝낸다.
        let ended = self.end_asking(env);
        self.stop_tidying();
        self.again = Again::None;
        controller().forget_spoken(true);
        self.keep();
        self.leave();
        learn_fixes(self.watching.end(), self.talk);
        if let Some(passed) = self.hinting.end(uptime()) {
            controller().pass_offer(&passed);
        }
        let typing = self.typing.take();
        if let Some(typing) = &typing {
            let kept = self.keeps_words();
            self.leave_words(typing, i32::MAX, kept);
        }
        if self.end_fixing().is_some() | typing.is_some() {
            controller().stop_typing();
        }
        self.put_back(env).and(ended)
    }

    /// `typing`이 칸을 떠나 번호가 `until`보다 작은 구간을 더 넣지 않는다. `kept`는 기록에 남는 말인지 여부이고, 그러면 다음에 열었을 때
    /// 알린다.
    fn leave_words(&mut self, typing: &Typing, until: i32, kept: bool) {
        if !kept {
            return;
        }
        let mut typing = typing.clone();
        // 보이던 글은 그대로 남는다.
        typing.settle();
        self.left_out.leave(&typing, until, &controller().view.typed(), hears_typing(), uptime());
    }

    /// 이 칸에서 한 말이 앱의 기록에 남는지 여부.
    fn keeps_words(&self) -> bool {
        self.field.keeps(self.ours) && controller().view.settings().keep != Keep::Never
    }

    /// 넣지 못한 말을 다 받아썼으면 알린다.
    fn tell_left_out(&mut self) {
        // 글쇠와 소리의 크기마다 부르므로 알릴 것이 있을 때만 구간을 읽는다.
        if self.closed || !self.left_out.is_open(uptime()) {
            return;
        }
        // 떠난 뒤에 두는 기간을 바꿨으면 기록이 없다.
        if controller().view.settings().keep == Keep::Never {
            return self.left_out.forget();
        }
        if self.left_out.is_ready(&controller().view.typed(), hears_typing()) {
            self.scene.tell(say::keyboard::left_out().to_owned(), uptime());
        }
    }

    /// 말하는 도중에 키보드만 닫힌다. 이미 들은 말의 결과를 기다려야 하면 `true`다.
    fn part(&mut self, env: &mut JNIEnv) -> JniResult<bool> {
        let hears = matches!(self.scene.face(), Face::Listening { .. } | Face::Transcribing);
        if !hears || self.fixing.is_some() || self.asking.is_some() || self.ours || !self.field.waits() {
            return Ok(false);
        }
        self.finish_hand(env)?;
        self.typing.take_if(|typing| typing.has_ended());
        self.look_around(env)?;
        let Some(mut typing) = self.typing.take() else { return Ok(false) };
        self.stop_tidying();
        self.keep();
        self.warmed = None;
        self.with_line(env, (), |pen, line| pen.part(line, &mut typing))?;
        self.typing = Some(typing);
        self.parting = Some(Parting::new(uptime()));
        Ok(true)
    }

    /// 닫힌 뒤에 온 결과를 넣는다. 더 넣지 않아야 하면 `false`다.
    fn hear_late(&mut self, env: &mut JNIEnv, event: &Event) -> JniResult<bool> {
        let Some(mut typing) = self.typing.take().filter(|_| self.selected.is_none()) else { return Ok(false) };
        if let Event::Segment(segment) = event
            && typing.expects(segment.id)
        {
            // 결과를 기다리는 동안([`Parting`]) 같은 칸을 다시 열면 알린다.
            self.caution.hear(segment, &mut self.scene);
        }
        let goes_on = self.with_line(env, false, |pen, line| match event {
            Event::Segment(segment) => pen.hear_late(line, &mut typing, segment),
            Event::Dropped(id) => pen.unhear_late(line, &mut typing, *id),
            _ => Ok(true),
        });
        self.typing = Some(typing);
        goes_on
    }

    fn on_event(&mut self, env: &mut JNIEnv, event: Event) -> JniResult<()> {
        let now = uptime();
        match event {
            Event::Segment(_) | Event::Dropped(_) if self.turn.waits() || self.placing.is_some() => {
                self.missed.push(event)
            }
            Event::State(state) => self.on_state(env, &state)?,
            Event::Segment(segment) => self.hear(env, &segment)?,
            Event::Dropped(id) => self.unhear(env, id)?,
            Event::Level(level) => self.scene.level(level, now),
            Event::Notice(text) => {
                self.fixing.iter_mut().for_each(Fixing::tell);
                self.scene.tell(text, now);
            }
            Event::Dictionary(entries) => {
                self.scene.keys().set_dictionary(&entries);
                self.words = entries.into_iter().map(|entry| entry.word).collect();
            }
            Event::Phrases(phrases) => self.phrases = phrases,
            _ => {}
        }
        self.follow(env)
    }

    /// 화면 모드가 바뀌었으면 색을 맞춘다. 시스템은 모드를 바꾼 것을 키보드에 늘 알리지는 않는다.
    fn match_appearance(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let (_, dark) = view::read_shape(env, &self.service)?;
        if self.scene.set_theme(dark) {
            view::match_bar(env, &self.service, dark)?;
        }
        Ok(())
    }

    fn on_state(&mut self, env: &mut JNIEnv, state: &State) -> JniResult<()> {
        if self.appearance != state.settings.appearance {
            self.appearance = state.settings.appearance;
            self.match_appearance(env)?;
        }
        arrange(&mut self.scene, &state.settings);
        if let Some(buzzer) = &mut self.buzzer {
            buzzer.set_level(env, state.settings.gestures.buzz)?;
        }
        self.set_opening(state.writer);
        self.scene.set_speech(catalog::language_label(state.settings.language.as_deref()));
        self.scene.set_rewriting(state.rewriting, uptime());
        let face = Face::of(state, allowed(Permission::Microphone));
        let last = self.scene.face().clone();
        if last == face {
            return Ok(());
        }
        let listening = matches!(face, Face::Listening { .. });
        self.keep_screen_on(env, listening)?;
        let fixed = self.fixing.is_some() && !listening && face != Face::Transcribing;
        if matches!(last, Face::Listening { .. } | Face::Transcribing) && !listening && face != Face::Transcribing {
            // 말이 끝난 뒤에도 정리한 글을 넣을 수 있다.
            Self::later(trail::LATEST, |keyboard, _| {
                keyboard.forget_sent();
                Ok(())
            });
        }
        match &face {
            Face::Ready if fixed => {}
            Face::Ready if matches!(last, Face::Listening { .. } | Face::Transcribing) => {
                self.forget_later();
                self.show_undo();
                self.view.announce(say::keyboard::dictation_ended());
            }
            // 허용했다는 상태가 입력란이 열린 것보다 늦게 오기도 한다.
            Face::Ready => self.take_up_listening(),
            Face::Blocked { reason, .. } => self.view.announce(reason),
            _ => {}
        }
        self.scene.set_face(face, uptime());
        if fixed { self.apply(env) } else { Ok(()) }
    }

    // 화면 --------------------------------------------------------------------

    /// 자이로는 휴대폰을 돌려 버튼을 옮길 수 있는 동안에만 읽는다. 화면의 방향을 아직 모르면 다음에 다시 보고, 거꾸로 돌려 들었으면 새 방향으로 다시 읽는다.
    fn watch_flicks(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        let watches = !self.closed && self.scene.watches_flicks();
        let rotation = if watches { self.view.rotation(env)? } else { None };
        if rotation != self.flicks.as_ref().map(|(rotation, _)| *rotation) {
            self.stop_flicks();
            self.flicks = rotation.map(|rotation| (rotation, watch_flicks(rotation)));
        }
        Ok(())
    }

    /// 센서를 끄고 스레드가 끝나기를 기다리는 일은 다른 스레드에서 한다. 판을 바꾸는 순간이라 메인 스레드가 기다리면 화면이 멈칫한다.
    fn stop_flicks(&mut self) {
        if let Some((_, Some(motion))) = self.flicks.take() {
            thread::spawn(move || drop(motion));
        }
    }

    /// 화면이 시킨 일을 하고, 바뀐 화면을 그리게 하고, 다음에 깨어날 시각을 정한다.
    fn follow(&mut self, env: &mut JNIEnv) -> JniResult<()> {
        // 글을 넣는 동안 기다리지 않도록 그리기를 먼저 예약한다.
        if self.scene.take_dirty() {
            self.view.invalidate(env)?;
        }
        // 제안은 따로 있는 View라 위의 줄이 바뀔 때마다 자리를 맞춘다.
        inline::place(env, &self.view.view, self.scene.offer_area(uptime()), self.scene.headroom())?;
        // 비밀번호 칸에서는 띄어쓰기를 눌렀다는 것도 남기지 않는다.
        if let Some(swiped) = self.scene.keys().take_swiped().filter(|_| !self.field.secret) {
            let Swiped { dx, dy, ms, switched, rolled } = swiped;
            info!("Verbatim", "space swiped: dx={dx:.0} dy={dy:.0} dp, {ms} ms, switched={switched} rolled={rolled}");
        }
        if let Err(e) = self.watch_flicks(env) {
            // 글자를 넣는 일은 이어 간다.
            error!("Verbatim", "keyboard: flick: {}", describe(env, e));
        }
        let orders = self.scene.take_orders();
        let typed = orders.iter().filter(|order| matches!(order, Order::Type(_))).count();
        // 한 번에 하는 일을 묶어야 앱이 중간의 모습을 그리지 않는다.
        let batch = if typed > 1 { self.connection(env)? } else { None };
        if let Some(connection) = &batch {
            call(env, connection, "beginBatchEdit", "()Z", &[])?;
            revive::batch(true);
        }
        // 기다리는 동안 글자를 쳤는지 여부. 조합하던 글자를 끝내고 마이크를 누르면 한 묶음이라, 새로 시작한 기다림은 끝내지 않는다.
        let mut moved = false;
        let hears = self.hears();
        // 듣지 않는 동안 친 엔터는 앞의 자리를 남긴다. 멈춘 앱에서는 새 자리가 오지 않는다.
        let moves = |action: &Action| *action != Action::Finish && (hears || !is_enter(action));
        let letters = orders.iter().any(|order| matches!(order, Order::Type(action) if moves(action)));
        let again = self.sending.is_some()
            && orders.iter().any(|order| matches!(order, Order::Type(action) if is_enter(action)));
        for order in orders {
            if self.postpone(env, &order, again)? {
                continue;
            }
            match &order {
                Order::Tap(_) | Order::Feel(_) => {}
                Order::Type(action) => {
                    moved = true;
                    if *action != Action::Finish {
                        self.sent = is_enter(action).then(uptime);
                        self.struck = self.hears().then(uptime);
                    }
                    if moves(action) {
                        self.blank = false;
                        self.spot = None;
                    }
                }
                _ => {
                    // 마이크를 다시 누르면 붙들어 둔 결과를 넣을 곳이 없어진다. 그 전에 넣는다.
                    self.end_placing(env)?;
                    moved = false;
                }
            }
            self.obey(env, order)?;
        }
        if batch.is_some() {
            revive::stumble("batch");
        }
        if moved {
            // 글자를 치면 커서의 자리가 달라져 더 가릴 수 없다. 붙들어 둔 말을 먼저 넣으면 자판의 조합이 끝나 방금 친 글자가 없어진다.
            self.end_placing(env)?;
        }
        if let Some(connection) = &batch {
            revive::batch(false);
            call(env, connection, "endBatchEdit", "()Z", &[])?;
        }
        self.let_in(env)?;
        self.tell_left_out();
        let due = |sending: &Sending| {
            self.typing.as_ref().is_none_or(|typing| sending.is_due(typing, &self.unheard, uptime()))
        };
        if self.sending.as_ref().is_some_and(due) {
            self.send_now(env)?;
        }
        self.hear_again(env)?;
        self.tidy(env)?;
        self.show_hint();
        self.watch_fixes(env)?;
        if typed > 0 {
            // 마침표를 물음표로 바꾼 것처럼 커서의 자리가 그대로면 시스템이 알리지 않는다.
            self.check_target(env)?;
        }
        if letters {
            // 친 글자만큼 커서가 옮겨 갔다. 앞의 자리와 견주면 같은 칸도 다른 칸으로 보인다. 듣지 않는 동안에는 다시 묻지 않아도 새 자리가
            // 온다.
            self.spot = None;
            self.placed &= !self.hears();
        }
        // 고칠 글이 없으면 누를 때 알린다. 입력란에 따라 버튼이 있다가 없으면 까닭을 알 수 없다.
        self.scene.set_fixable(!self.field.password, self.selected.is_some());
        if self.scene.take_dirty() {
            self.view.invalidate(env)?;
        }
        if self.scene.take_resized() {
            self.view.request_layout(env)?;
        }
        if self.scene.take_renamed() {
            self.view.changed(&self.scene);
        }
        revive::remember(self.scene.choice());
        self.watch_caret(env)?;
        self.arm();
        Ok(())
    }

    fn obey(&mut self, env: &mut JNIEnv, order: Order) -> JniResult<()> {
        // 돌아와서 다른 것을 눌렀으면 말하려는 것이 아니다.
        self.pressed = None;
        match order {
            Order::Type(action) => self.act(env, action),
            Order::Listen => self.listen(env),
            Order::Stop => {
                controller().stop();
                Ok(())
            }
            Order::Discard => {
                controller().discard(Source::Keyboard);
                // 빠르게 두 번 누르면 두 번째는 지시를 이미 버린 뒤에 온다.
                if self.end_fixing().is_some() || self.typing.as_ref().is_some_and(Typing::has_ended) {
                    // 버린 것은 지시다. 앞서 받아쓴 글은 그대로 둔다.
                    self.put_back(env)?;
                    self.show_undo();
                    return Ok(());
                }
                self.take_back(env)
            }
            Order::Fix => self.fix(env, None),
            Order::Unfix => self.unfix(env),
            Order::Untidy => self.untidy(env),
            Order::Take => self.take_hint(env),
            Order::Cease => {
                self.end_asking(env)?;
                self.put_back(env)?;
                self.show_undo();
                Ok(())
            }
            Order::Undo => self.take_back(env),
            Order::OpenApp(speaks) => {
                let speaks = speaks && !self.ours && !allowed(Permission::Microphone);
                controller().ask_when_opened(speaks);
                self.pressed = speaks.then(|| Pressed::new(&self.site, &self.hint, uptime()));
                self.open_app(env)
            }
            Order::Language(index) => {
                let code = LANGUAGES[index].code;
                let changed = controller().view.settings().language.as_deref() != code;
                controller().change([Change::Language(code.map(str::to_owned))]);
                if changed { self.want_again(env) } else { Ok(()) }
            }
            Order::Place(grip, height) => {
                let gestures = controller().view.settings().gestures;
                controller().change([Change::Gestures(Gestures { grip, height, ..gestures })]);
                Ok(())
            }
            Order::Tap(tap) => self.buzz(env, Feel::Tap(tap)),
            Order::Feel(haptic) => self.buzz(env, Feel::Haptic(haptic)),
        }
    }

    fn buzz(&self, env: &mut JNIEnv, feel: Feel) -> JniResult<()> {
        self.buzzer.as_ref().map_or(Ok(()), |buzzer| buzzer.play(env, feel))
    }

    /// 길게 누르기나 파형, 다듬던 글을 확정하는 일처럼 시간이 지나야 하는 일을 예약한다.
    fn arm(&mut self) {
        let calls = self.called.or(self.calling.as_ref().map(|calling| calling.until + 1)).or(self.holds);
        let wakes =
            [self.scene.wake(), self.pen.next(&self.tidying), calls, self.watching.next()].into_iter().flatten().min();
        let Some(at) = wakes.filter(|_| !self.closed) else { return self.armed = None };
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
        // 다시 열린 칸에서는 뒤에 글이 있었는지 알 수 없다.
        self.completion = Completion::default();
        self.pen.open(self.typing.as_mut());
        self.scene.keys().keep(Standing::Changed);
        self.whole = None;
        let came_from = self.came_from.take();
        // 새 칸을 읽다가 오류가 나도 앞의 칸에 말하던 글이 여기에 들어가지 않도록 받아쓰던 글부터 뺀다.
        self.leave();
        let typing = self.typing.take();
        revive::stumble("open");
        // 답을 기다리는 동안 입력란이 다시 열리면 기다리지 않는다. 글은 그대로다.
        let waited = self.asking.is_some() || std::mem::take(&mut self.dropped);
        let ended = self.end_asking(env);
        let (fixing, fixed) = (self.end_fixing(), std::mem::take(&mut self.fixed));
        let missed = std::mem::take(&mut self.missed);
        // 자리가 오기 전에 또 다시 열었으면 처음의 자리와 견준다.
        let placing = self.placing.take();
        // 듣기 시작한 칸의 자리를 알기 전이다.
        let unplaced = placing.as_ref().is_some_and(|placing| placing.was.is_none());
        // 비운 칸을 앱이 한 번 더 열었다.
        let waits_empty = placing.as_ref().is_some_and(|placing| placing.emptied);
        if !again {
            // 앞의 칸에서 친 엔터다.
            self.sent = None;
        }
        // 웹에서는 다른 칸으로 옮겨도 다시 연 것으로 알리므로, 앞의 칸의 자리를 새 칸에 쓰지 않는다.
        let last = self.home.take();
        let home = placing.as_ref().and_then(|placing| placing.home).or(last);
        let sent = self.has_sent() || placing.as_ref().is_some_and(|placing| placing.sent);
        let was = placing.and_then(|placing| placing.was).or(self.spot.take());
        let struck = self.struck.is_some_and(|at| uptime() - at < STUCK);
        (self.placed, self.floats) = (false, false);
        let renewed = std::mem::take(&mut self.renewed);
        // 마지막 결과를 기다리는 사이에 다시 열었으면 화면을 돌린 것처럼, 글이 그대로 있는지 보고 이어 간다.
        let turned = self.turn.open(uptime());
        let parted = self.parting.take().is_some();
        let turned = turned | parted;
        if self.closed {
            self.scene.arrive_anew();
        } else {
            self.scene.stay(uptime());
        }
        self.closed = false;
        ended?;
        let link = self.connection(env)?;
        let same = match (&self.link, &link) {
            (Some(last), Some(link)) => env.is_same_object(last, link)?,
            _ => false,
        };
        // 키보드의 화면만 새로 만들었다. 앱이 화면을 다시 만드는 중이라 입력란이 답하지 못할 수 있다.
        let untouched = renewed && same;
        self.link = link.map(|link| env.new_global_ref(link)).transpose()?;
        // 화면을 돌린 뒤 새로 만든 칸을 다시 연 것으로 알리는 앱도 있다.
        let first = !untouched && self.turn.is_first();
        self.first = first;
        let restless = !untouched && !first && again;
        // 앱이 화면을 늦게 만들면 그사이에 보낸 글은 옛 연결로 가서 없어진다.
        let renews = first && again && turned && !parted;
        let (site, mut editor, ime_options) = read_site(env, info)?;
        let mut value = |name: &str| env.get_field(info, name, "I")?.i();
        let cursor = Cursor { start: value("initialSelStart")?, end: value("initialSelEnd")?, composed: -1 };
        // 떠난 칸에서 한 말이 기록에 남는지 여부.
        let kept = self.keeps_words();
        self.ours = site.package == PACKAGE;
        editor.learns &= editor.field.keeps(self.ours);
        self.learns = editor.learns;
        let talked = std::mem::replace(&mut self.talk, TalkPermit::of(&editor));
        // 끝 마침표는 규칙과 언어 모델이 읽는 글에서도 따로 다룬다. 끊긴 말의 뒤에 붙은 마침표를 알려 주지 않기 위해서다.
        editor.field.drops_stop = controller().view.settings().drop_stop;
        editor.field.marks = if editor.field.drops_stop { Marks::ENDS } else { Marks::default() };
        self.accepted = if editor.field.password { Vec::new() } else { accepted_kinds(env, info)? };
        let mut stays = self.site.stays(&site, again || turned);
        (self.site, self.field) = (site, editor.field);
        let hint = read_hint(env, info)?;
        let strange = self.hint != hint;
        self.hint = hint;
        if !untouched {
            // 키보드의 화면만 새로 만들었으면 `info`에 있는 것은 입력란을 처음 열 때의 커서다.
            self.selected = length(cursor);
        }
        self.composing.clear();
        let spoken = typing.as_ref().is_some_and(|typing| !typing.composed().is_empty());
        // 말한 글과 함께 넣지 않고 붙들어 둔 글자는 입력란에 없다. 없어진 것으로 보고 다시 넣지 않는다.
        let withheld = typing.as_ref().is_some_and(Typing::withholds);
        // 웹에서는 다른 칸으로 옮겨도 다시 연 것으로 알리므로 안내 글도 본다.
        // 화면을 돌리거나 접고 펴면 새 입력란이 열린다. 방금 닫힌 것과 종류와 안내 글이 같으면 글을 읽어 보고 이어 간다.
        let carried = self.carried.take().filter(|carried| carried.fits(&self.site, &self.hint, uptime()));
        let returns = again && stays || carried.is_some();
        let resumes = returns && !strange && !spoken && !withheld && self.left.is_none();
        if !resumes {
            self.scene.keys().leave_aside();
        } else if let Some(carried) = carried.as_ref().filter(|_| self.scene.keys().composed().is_empty()) {
            self.scene.keys().take_over(carried.composition.clone());
        }
        // 이어 갈 말한 글의 밑줄은 풀지 않는다. 풀면 그 글이 남고 확정한 글이 뒤에 한 번 더 적힌다.
        if again && !resumes && !(spoken && stays) {
            self.resuming.let_go();
        }
        let early = resumes.then(|| {
            self.resume_composing(env).unwrap_or_else(|e| {
                error!("Verbatim", "keyboard: {}", describe(env, e));
                (None, false)
            })
        });
        // 앱이 아직 답하지 못하면 또 열릴 때 이어 간다.
        self.carried = carried.filter(|_| matches!(early, Some((None, false))));
        let resumed = matches!(early, Some((_, true)));
        if resumed {
            self.composing = self.scene.keys().composed().to_string();
        } else if again && (!stays || !spoken) {
            // 칸을 다시 열면서 밑줄을 풀지 않는 앱이 있다. 자판은 처음부터 다시 조합하므로, 두면 다음에 친 글자가 그 글자를 덮는다. 말한 글과
            // 한 밑줄이면 받아쓰던 글이 맡는다. 입력 종류가 바뀌어 받아쓰던 글을 버릴 때는 여기에서 푼다. 조합하는
            // 글이 없다고 알고 있어도 푼다. 앱이 잇달아 두 번 다시 열면 첫 번째에 푼 것은 이미 바뀐 연결로 가서 버려진다.
            if let Some(connection) = self.connection(env)? {
                call(env, &connection, "finishComposingText", "()Z", &[])?;
            }
        }
        // 입력란이 그대로이거나, 글이 바뀔 때마다 입력란을 다시 여는 앱이면 이어 간다. 다른 칸이면 지시를 버린다.
        let goes_on = (again || untouched) && stays;
        let dropped = fixing.is_some() && !goes_on || waited;
        self.fixing = fixing.filter(|_| goes_on);
        if dropped && self.fixing.is_none() {
            controller().stop_typing();
        }
        let turned_away = dropped && stays;
        if let Some(typing) = typing.as_ref().filter(|_| !stays) {
            self.leave_words(typing, i32::MAX, kept);
        }
        let typing = typing.filter(|_| stays);
        let listening = typing.is_some();
        if typing.is_none() && self.fixing.is_none() {
            // 글을 읽는 동안에도 녹음이 이어지지 않게 먼저 멈춘다.
            controller().stop_typing();
            if self.field.secret && !stays {
                controller().abandon_typing();
            }
            controller().settle_typing();
        }
        let skip = |env: &mut JNIEnv, e| {
            error!("Verbatim", "keyboard: {}", describe(env, e));
            None
        };
        // 다른 칸에서 두고 온 것은 버린다.
        self.left.take_if(|_| !stays);
        self.lost.take_if(|_| !stays);
        self.unlined_page &= stays;
        self.release(env).unwrap_or_else(|e| drop(skip(env, e)));
        // 조합을 이어 가려고 읽었으면 또 읽지 않는다. 답하지 않는 앱에서는 읽을 때마다 오래 기다린다.
        let read = match early {
            Some((read, _)) => read,
            None => self.text_before(env, BEFORE).unwrap_or_else(|e| skip(env, e)),
        };
        let read = if self.field.password && again && !stays { self.take_out_strayed(env, read)? } else { read };
        self.trail.open(cursor.end);
        // 읽지 못했으면 앱이 입력란을 열면서 알려 준 글을 쓴다.
        let told = read.is_none();
        self.readable |= !told;
        let read = match read {
            None => self.initial_text(env, info)?,
            read => read,
        };
        let mut typing = typing;
        self.make_sure(typing.as_mut(), read.as_deref());
        if untouched
            && told
            && let Some(typing) = &mut typing
        {
            // 앱이 화면을 다시 만들면 보낸 글이 없어진 것인지, 옮기지 못한 것인지 가릴 수 없다.
            let done = self.with_line(env, false, |pen, line| pen.let_be(line, typing));
            done.map(drop).unwrap_or_else(|e| drop(skip(env, e)));
        }
        // 앱이 답하지 않으면 또 기다리지 않는다.
        let rejoins = typing.is_some() && (parted || !again || renews) && !untouched && !told;
        let after = match rejoins {
            true => self.text_near(env, "getTextAfterCursor", BEFORE).unwrap_or_else(|e| skip(env, e)),
            false => None,
        };
        // 커서를 옮긴 알림보다 다시 열리는 것이 먼저 오면, 밑줄 친 글이 커서 뒤에 있다. 앞만 보면 없어진 것과 구별할 수 없다.
        let lost = again && !told && !untouched && !rejoins;
        let apart = match (&typing, &read) {
            (Some(typing), Some(before)) if lost && typing.seems_lost(before) => {
                let after = self.text_near(env, "getTextAfterCursor", BEFORE).unwrap_or_else(|e| skip(env, e));
                after.is_some_and(|after| typing.is_apart(&after))
            }
            _ => false,
        };
        // 닫힌 사이에 사용자가 글을 골랐으면 그 글을 말한 글로 덮지 않는다.
        let touched = parted && self.selected.is_some();
        let empty = read.as_ref().is_some_and(String::is_empty);
        // 엔터를 치면 칸을 비우고 다시 여는 대화창이 있다. 친 글자가 반영되기 전의 자리가 오기도 하고 칸이 밀리기도 하므로 견주지 않는다.
        // 다음 칸으로 넘어갔더라도 이미 시작한 말은 거기에 할 말이다.
        // 엔터를 친 다음 마이크를 눌렀어도 보낸 글이 없어졌으면 같다. 멈춰 있던 앱에서는 그사이에 다른 칸을 눌렀을 수 있어 자리를 본다.
        let cleared = sent && !self.stuck && empty;
        // 말한 글이 보이던 칸이 비었다. 웹에서는 다른 빈 칸도 똑같이 알리므로, 이 칸이 비었을 때의 자리를 알아야 견줄 수 있다.
        let web = self.field.web && !self.ours;
        let emptied = restless && !turned && !strange && !told && empty;
        let emptied = emptied && typing.as_ref().is_some_and(|typing| !typing.is_unseen());
        let emptied = emptied && (!web || cleared || home.is_some());
        let edits = typing.filter(|_| !touched).and_then(|mut typing| {
            let reading = match &read {
                _ if untouched => Reading::Untouched,
                Some(before) if told && self.ours => Reading::Told(before),
                Some(_) if emptied => Reading::Emptied,
                Some(before) if apart => Reading::Apart(before),
                Some(before) => Reading::Text(before),
                None => Reading::Failed,
            };
            let next = controller().next_typed();
            if restless {
                typing.restless();
            }
            if strange && !untouched {
                typing.strange();
            }
            let was = typing.clone();
            let edits = match again && !parted || untouched {
                true if renews => Some(typing.renew(self.field, reading, after.as_deref(), next)),
                true => Some(typing.reopen(self.field, reading, next)),
                false => typing.rejoin(self.field, reading, after.as_deref(), next),
            };
            // 말하던 칸인지 알 수 없어 넣지 않는 말은 앱의 기록에 있다고 알린다.
            if edits.is_none() {
                self.leave_words(&was, i32::MAX, kept);
            } else if typing.gave_up(&was, next) {
                self.leave_words(&was, next, kept);
            }
            let edits = edits?;
            if let Some(before) = read.as_deref().filter(|_| untouched && !told) {
                // 앱이 화면을 다시 만들면 이 글로 같은 칸인지 알아본다.
                if self.stale && !typing.speaks() {
                    typing.follow(before);
                } else {
                    typing.recall(before);
                }
            }
            if untouched && (!told || !self.stale) {
                let named = self.is_named();
                typing.turn(self.field, read.as_deref().filter(|_| !told), named);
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
            controller().settle_typing();
        }
        if !stays {
            learn_fixes(self.watching.end(), talked);
        }
        // 다른 칸이면 고치려고 옮긴 커서가 아니다.
        self.came_from = came_from.filter(|_| stays);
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
        let filled = read.as_ref().is_some_and(|before| !before.is_empty());
        self.blank = empty;
        let before = read.unwrap_or_default();
        self.write(env, edits.unwrap_or_default())?;
        self.scene.set_still(view::is_still(env)?);
        let enter = Enter::from_editor(ime_options, editor.submits);
        // 화면을 돌리면 키보드의 화면이 새로 만들어진 다음 앱이 입력란을 한 번 더 연다. 첫 번째에 알린 것이 두 번째에 지워지지 않게
        // 한다.
        let ask = self.scene.take_ask(uptime());
        self.caution.reopen(&mut self.scene, stays);
        let notice = self.scene.take_notice().filter(|_| stays && (turned || renewed));
        if !stays {
            self.scene.move_on();
        }
        self.scene.set_grounded(self.ours);
        if again && stays || resumed {
            self.scene.keys().hold_on();
        }
        self.scene.open(editor, &before, cursor, enter, voice);
        self.scene.wait_again(uptime());
        if let Some(notice) = notice {
            self.scene.notify(notice, uptime());
        }
        controller().save_instruction();
        self.look_for_copied(env);
        self.tell_of_images(ask);
        if let Some(fixing) = &self.fixing {
            self.scene.set_fixing(Some(Caption::Target(fixing.target().to_owned())), uptime());
            self.scene.set_quiet(fixing.quiet());
        }
        // 글을 모두 뺐으면 다른 빈 칸과 구별할 수 없다.
        if goes_on && fixed.last().is_some_and(|last| !last.undo.now().is_empty()) {
            self.fixed = fixed;
            self.check_fixed(env)?;
        }
        // 받아쓴 글이 커서 앞에 그대로 있으면 화면을 돌린 뒤에도 지우거나 되돌릴 수 있다.
        self.show_undo();
        if turned_away {
            self.miss(env, if turned || renewed { &Miss::Turned } else { &Miss::Moved })?;
        }
        self.check_target(env)?;
        // 화면을 돌리면 같은 칸도 자리가 달라진다.
        let unseen = web && self.typing.as_ref().is_some_and(Typing::is_unseen);
        // 글이 보인 뒤에는 자리를 묻지 않으므로, 비었을 때의 자리와 견준다.
        let was = if emptied { home.map(|caret| Spot { caret, text: String::new() }) } else { was };
        if waits_empty && filled {
            // 비운 칸을 확인하는 사이에 글이 있는 칸이 열렸다. 다른 칸이다.
            self.abandon(controller().next_typed());
        } else if restless && !turned && unseen && (emptied || waits_empty || !struck) && !cleared {
            if !unplaced && was.is_some() {
                self.place(was, home, true, sent, filled);
                if let Some(placing) = self.placing.as_mut().filter(|_| emptied || waits_empty) {
                    // 자리가 오지 않으면 같은 칸인지 알 수 없으므로 넣지 않는다.
                    (placing.emptied, placing.apart) = (true, true);
                    Self::settle_later(PLACING, placing.since);
                }
            } else if unplaced && let Some(caret) = home {
                self.place(Some(Spot { caret, text: String::new() }), home, true, sent, filled);
            } else if unplaced {
                // 같은 칸인지 알 수 없다. 앞의 칸에서 한 말일 수 있으므로 넣지 않는다.
                self.abandon(controller().next_typed());
            }
        }
        // 앱의 버튼으로 이미 보냈거나 다른 칸일 수 있으면 보내지 않는다. 말한 글이 커서 앞에 그대로 있어야 누른 칸인 것을 안다. 다른 칸에 엔터를
        // 넣으면 거기에 적어 둔 글을 보낸다.
        let seen = self.typing.as_ref().is_some_and(|typing| !typing.is_unseen());
        if !goes_on || self.placing.is_some() || restless && !seen || self.typing.is_none() {
            self.sending = None;
        }
        self.scene.set_sending(self.sending.is_some(), uptime());
        for event in missed {
            self.on_event(env, event)?;
        }
        self.follow(env)
    }

    /// 같은 입력란이 다시 열렸을 때 조합하던 글을 이어 간다. 읽은 커서 앞의 글과, 이어 갔는지 여부를 돌려준다.
    fn resume_composing(&mut self, env: &mut JNIEnv) -> JniResult<(Option<String>, bool)> {
        let read = self.text_before(env, BEFORE)?;
        let before = read.as_deref().filter(|_| self.selected.is_none());
        let goes_on = env.with_local_frame(16, |env| {
            let Some(connection) = self.connection(env)? else { return Ok(false) };
            let (tail, trail) = (&self.tail, &mut self.trail);
            let mut line = Connected { env, connection, ours: self.ours, tail, trail, batched: false };
            let goes_on = self.resuming.resume(&mut line, self.scene.keys(), before);
            Paper::end(&mut line)?;
            goes_on
        })?;
        Ok((read, goes_on))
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

    /// 마지막에 쓴 판과 버튼의 자리, 자판이 배운 것을 저장한다.
    fn save(&mut self) {
        let seat = self.scene.seat();
        if seat != self.seat {
            self.seat = seat;
            if let Err(e) = prefs::write(&self.folder.join(SEAT), &seat) {
                error!("Verbatim", "keyboard: {e}");
            }
        }
        if let Some(voice) = self.scene.choice().filter(|voice| *voice != self.voice) {
            self.voice = voice;
            if let Err(e) = prefs::write(&self.folder.join(VOICE), &voice) {
                error!("Verbatim", "keyboard: {e}");
            }
        }
        // 저장 장치에 다 옮겨질 때까지 기다리므로 메인 스레드에서 하지 않는다.
        thread::spawn(|| controller().save_learned());
    }
}

/// 음성 키보드로 듣고 있거나, 들은 것이 아직 구간이 되지 않았는지 여부.
fn hears_typing() -> bool {
    controller().view.read(|s| s.typing() && (s.recording || s.held))
}

/// 사용자가 고친 낱말과 말끝을 배우게 한다. 저장하는 동안 자판이 멈추지 않게 따로 한다.
fn learn_fixes(changes: Vec<WordChange>, talk: Option<TalkPermit>) {
    if !changes.is_empty() {
        thread::spawn(move || controller().learn_fixes(&changes, talk));
    }
}

/// 클립보드에 있는 것의 종류와, 클립보드에 들어간 시각(epoch ms). 비어 있으면 `None`이다.
///
/// 내용은 읽지 않는다.
fn copied(env: &mut JNIEnv, context: &JObject) -> JniResult<Option<(Vec<String>, u64)>> {
    let clipboard = system_service(env, context, "clipboard")?;
    let form = "()Landroid/content/ClipDescription;";
    let description = env.call_method(&clipboard, "getPrimaryClipDescription", form, &[])?.l()?;
    if description.is_null() {
        return Ok(None);
    }
    let at = env.call_method(&description, "getTimestamp", "()J", &[])?.j()?.max(0) as u64;
    let mut kinds = Vec::new();
    for i in 0..env.call_method(&description, "getMimeTypeCount", "()I", &[])?.i()? {
        let kind = env.call_method(&description, "getMimeType", "(I)Ljava/lang/String;", &[JValue::Int(i)])?.l()?;
        kinds.push(to_text(env, &kind)?);
        env.delete_local_ref(kind)?;
    }
    Ok(Some((kinds, at)))
}

/// 복사한 앱이 민감하다고 표시했는지 여부. 비밀번호 관리자가 쓴다.
fn is_sensitive(env: &mut JNIEnv, context: &JObject) -> JniResult<bool> {
    // ClipDescription.EXTRA_IS_SENSITIVE
    const SENSITIVE: &str = "android.content.extra.IS_SENSITIVE";
    let clipboard = system_service(env, context, "clipboard")?;
    let form = "()Landroid/content/ClipDescription;";
    let description = env.call_method(&clipboard, "getPrimaryClipDescription", form, &[])?.l()?;
    if description.is_null() {
        return Ok(true);
    }
    let extras = env.call_method(&description, "getExtras", "()Landroid/os/PersistableBundle;", &[])?.l()?;
    if extras.is_null() {
        return Ok(false);
    }
    let name = env.new_string(SENSITIVE)?;
    env.call_method(&extras, "getBoolean", "(Ljava/lang/String;)Z", &[(&name).into()])?.z()
}

/// 클립보드에 있는 글의 앞부분. 글이 아니면 `None`이다. 기본 키보드가 읽으면 시스템이 사용자에게 알리지 않는다.
fn copied_head(env: &mut JNIEnv, context: &JObject) -> JniResult<Option<String>> {
    let clipboard = system_service(env, context, "clipboard")?;
    let clip = env.call_method(&clipboard, "getPrimaryClip", "()Landroid/content/ClipData;", &[])?.l()?;
    if clip.is_null() || env.call_method(&clip, "getItemCount", "()I", &[])?.i()? == 0 {
        return Ok(None);
    }
    let form = "(I)Landroid/content/ClipData$Item;";
    let item = env.call_method(&clip, "getItemAt", form, &[JValue::Int(0)])?.l()?;
    let text = env.call_method(&item, "getText", "()Ljava/lang/CharSequence;", &[])?.l()?;
    if text.is_null() {
        return Ok(None);
    }
    let length = env.call_method(&text, "length", "()I", &[])?.i()?.min(clip::HEAD as i32);
    let form = "(II)Ljava/lang/CharSequence;";
    let head = env.call_method(&text, "subSequence", form, &[JValue::Int(0), JValue::Int(length)])?.l()?;
    let head = env.call_method(&head, "toString", "()Ljava/lang/String;", &[])?.l()?;
    to_text(env, &head).map(Some)
}

/// 입력란이 글 말고 받는 것의 종류.
fn accepted_kinds(env: &mut JNIEnv, info: &JObject) -> JniResult<Vec<String>> {
    let kinds = env.get_field(info, "contentMimeTypes", "[Ljava/lang/String;")?.l()?;
    if kinds.is_null() {
        return Ok(Vec::new());
    }
    let kinds = JObjectArray::from(kinds);
    let mut accepted = Vec::new();
    for i in 0..env.get_array_length(&kinds)? {
        let kind = env.get_object_array_element(&kinds, i)?;
        if !kind.is_null() {
            accepted.push(to_text(env, &kind)?);
        }
    }
    Ok(accepted)
}

/// 클립보드에 있는 주소. 내용은 열지 않는다.
fn copied_uri<'a>(env: &mut JNIEnv<'a>, context: &JObject) -> JniResult<Option<JObject<'a>>> {
    let clipboard = system_service(env, context, "clipboard")?;
    let clip = env.call_method(&clipboard, "getPrimaryClip", "()Landroid/content/ClipData;", &[])?.l()?;
    if clip.is_null() {
        return Ok(None);
    }
    let form = "(I)Landroid/content/ClipData$Item;";
    let item = env.call_method(&clip, "getItemAt", form, &[JValue::Int(0)])?.l()?;
    let uri = env.call_method(&item, "getUri", "()Landroid/net/Uri;", &[])?.l()?;
    Ok((!uri.is_null()).then_some(uri))
}

fn uri_scheme(env: &mut JNIEnv, uri: &JObject) -> JniResult<String> {
    let scheme = env.call_method(uri, "getScheme", "()Ljava/lang/String;", &[])?.l()?;
    if scheme.is_null() { Ok(String::new()) } else { to_text(env, &scheme) }
}

/// 주소의 앱에 종류를 물어본다. 그 앱이 꺼져 있으면 시스템이 띄울 때까지 답이 오지 않으므로 다른 스레드에서 묻고, 늦으면 모르는 것으로 친다.
fn ask_kind(env: &mut JNIEnv, uri: &JObject) -> JniResult<Option<String>> {
    const PATIENCE: Duration = Duration::from_millis(500);
    let uri = env.new_global_ref(uri)?;
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let asked = super::with_env(|env, context| {
            let form = "()Landroid/content/ContentResolver;";
            let resolver = env.call_method(context, "getContentResolver", form, &[])?.l()?;
            let form = "(Landroid/net/Uri;)Ljava/lang/String;";
            let kind = env.call_method(&resolver, "getType", form, &[uri.as_obj().into()])?.l()?;
            if kind.is_null() { Ok(None) } else { to_text(env, &kind).map(Some) }
        });
        // 오류의 글에는 주소가 있을 수 있어 적지 않는다.
        let _ = send.send(asked.unwrap_or_default());
    });
    Ok(receive.recv_timeout(PATIENCE).ok().flatten())
}

/// 그림을 입력란에 넘긴다. 입력란에는 이 그림만 읽을 권한을 준다. 앱이 바로 거절했으면 `false`다.
fn put_image(env: &mut JNIEnv, connection: &JObject, uri: &JObject, kind: &str) -> JniResult<bool> {
    // InputConnection.INPUT_CONTENT_GRANT_READ_URI_PERMISSION
    const GRANT_READ: i32 = 1;
    /// 시스템은 앱이 2초 안에 답하지 않아도 거절로 친다. 그런 앱은 늦게라도 받을 수 있어, 다시 붙여넣으면 두 번 들어간다.
    const LATE: u64 = 1500;
    let (label, kind) = (env.new_string(say::keyboard::picture())?, env.new_string(kind)?);
    let kinds = env.new_object_array(1, "java/lang/String", &kind)?;
    let form = "(Ljava/lang/CharSequence;[Ljava/lang/String;)V";
    let arguments = [(&label).into(), (&kinds).into()];
    let description = env.new_object("android/content/ClipDescription", form, &arguments)?;
    let class = "android/view/inputmethod/InputContentInfo";
    let form = "(Landroid/net/Uri;Landroid/content/ClipDescription;)V";
    let content = env.new_object(class, form, &[uri.into(), (&description).into()])?;
    let none = JObject::null();
    let form = "(Landroid/view/inputmethod/InputContentInfo;ILandroid/os/Bundle;)Z";
    let arguments = [(&content).into(), JValue::Int(GRANT_READ), (&none).into()];
    let since = uptime();
    let taken = env.call_method(connection, "commitContent", form, &arguments)?.z()?;
    let took = uptime() - since;
    if !taken {
        error!("Verbatim", "keyboard: the field did not take the image in {took} ms");
    }
    Ok(taken || took >= LATE)
}

/// 키를 누를 때의 진동을 이 세기로 한 번 낸다. 설정에서 고를 때 느껴 보게 한다.
pub fn try_buzz(level: u8) {
    let played = super::with_env(|env, context| {
        env.with_local_frame(32, |env| Buzzer::new(env, context, level)?.play(env, Feel::Tap(Tap::Letter)))
    });
    if let Err(e) = played {
        error!("Verbatim", "keyboard vibration: {e}");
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
    let doing = peek(revive::Doing::of).unwrap_or_default();
    let root = guard(|| create(&mut env, &service)).unwrap_or_else(|| {
        // 이어받던 키보드는 이미 버렸다. 앞의 것 없이 만들다가 또 panic이 나면 앱이 끝난다.
        revive::give_up(&mut env, &service, &doing);
        create(&mut env, &service)
    });
    match root {
        Ok(root) => root,
        Err(e) => {
            error!("Verbatim", "keyboard: {}", describe(&mut env, e));
            JObject::null()
        }
    }
}

/// 고칠 글이 있으면 고치기 버튼으로 `playback`을 넣고 `true`를 돌려준다. 메인 스레드가 아닌 곳에서 부른다.
///
/// `answer`는 규칙이 지시를 읽지 못했을 때 언어 모델의 답 대신 쓰는 글이다. `near`면 받아쓰거나 고른 글이 없어도 커서 앞의 글을
/// 고친다.
pub fn fix(playback: &mut Option<Playback>, script: &str, answer: Option<&str>, near: bool) -> bool {
    const RETRY: u64 = 500;
    let (send, receive) = mpsc::channel();
    let (sample, script, answer) = (playback.take(), script.to_owned(), answer.map(str::to_owned));
    post(RETRY, move |env| {
        let mut sample = sample;
        with_keyboard(env, |keyboard, env| {
            let ready = !keyboard.closed && *keyboard.scene.face() == Face::Ready && keyboard.asking.is_none();
            if !ready || !near && !keyboard.has_target() {
                return Ok(());
            }
            keyboard.answer = answer;
            keyboard.fix(env, sample.take().map(|sample| (sample, script)))?;
            keyboard.follow(env)
        });
        let _ = send.send(sample);
        Ok(())
    });
    *playback = receive.recv().ok().flatten();
    playback.is_none()
}

/// 시스템이 키보드의 서비스를 시작했다. 입력란을 누르기 전에도 스크린샷을 알아차리도록 여기서 듣기 시작한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onCreate")]
extern "system" fn on_create(mut env: JNIEnv, service: JObject) {
    run_parent(&mut env, &service, "onCreate", "()V", &[]);
    if let Err(e) = keep_app(&mut env, &service).and_then(|()| prepare_main(&mut env, &service)) {
        error!("Verbatim", "keyboard: {}", describe(&mut env, e));
    }
}

fn keep_app(env: &mut JNIEnv, service: &JObject) -> JniResult<()> {
    if APP.get().is_none() {
        let signature = "()Landroid/content/Context;";
        let context = env.call_method(service, "getApplicationContext", signature, &[])?.l()?;
        let app = App { vm: env.get_java_vm()?, context: env.new_global_ref(context)? };
        let _ = APP.set(app);
    }
    Ok(())
}

fn create<'a>(env: &mut JNIEnv<'a>, service: &JObject) -> JniResult<JObject<'a>> {
    keep_app(env, service)?;
    let mut last = KEYBOARD.take();
    revive::stumble("create");
    if let Some(last) = &mut last {
        // 확정하면 이어서 조합할 수 없으므로 먼저 떼어 둔다.
        last.carry();
        // 조합하던 글을 확정해 두지 않으면 새 키보드가 처음 조합하는 글이 그 글을 덮는다. 마지막 낱말도 이때 배운다.
        if let Err(e) = last.finish_hand(env) {
            error!("Verbatim", "keyboard: {}", describe(env, e));
        }
        last.save();
        if last.parting.take().is_some() {
            // 새 키보드로 이어 가지 않는다. 닫힌 채로는 결과를 받을 곳이 없다.
            last.finish(env).unwrap_or_else(|e| error!("Verbatim", "keyboard: {}", describe(env, e)));
        }
    }
    let mut keyboard = Keyboard::open(env, service).inspect_err(|_| controller().stop_typing())?;
    if let Some(last) = last {
        keyboard.succeed(env, last).inspect_err(|_| controller().stop_typing())?;
    }
    let root = env.new_local_ref(keyboard.view.view.as_obj())?;
    revive::made(&mut keyboard);
    KEYBOARD.set(Some(keyboard));
    Ok(root)
}

/// 가로로 돌려도 입력란을 가리지 않게 한다.
#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onEvaluateFullscreenMode")]
extern "system" fn on_evaluate_fullscreen_mode(_: JNIEnv, _: JObject) -> jboolean {
    0
}

/// 창을 화면 전체의 높이로 두고 키보드를 아래에 붙인다.
///
/// 화면을 돌린 직후에는 앱이 키보드의 앞의 높이를 받는다. 창이 키보드의 높이만큼이면 세로의 높이가 가로 화면을 거의 다 덮어, 높이가 0이 된
/// 입력란이 초점을 잃고 키보드가 닫힌다. 창의 나머지는 비어 있어, 누르면 뒤의 앱에 닿는다.
#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onConfigureWindow")]
extern "system" fn on_configure_window(
    mut env: JNIEnv,
    _: JObject,
    window: JObject,
    _fullscreen: jboolean,
    _candidates: jboolean,
) {
    if let Err(e) = fill_screen(&mut env, &window) {
        error!("Verbatim", "keyboard: {}", describe(&mut env, e));
    }
}

/// 고리를 띄운 동안 뒤로 가기를 눌렀다.
#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onBackInvoked")]
extern "system" fn on_back(mut env: JNIEnv, service: JObject) {
    if peek(|keyboard| keyboard.closed) != Some(false) {
        // 풀지 못한 등록이 남았다. 앱의 뒤로 가기를 더 막지 않게 푼다.
        with_keyboard(&mut env, |keyboard, env| keyboard.set_back(env, false));
        return;
    }
    if let Err(e) = call(&mut env, &service, "requestHideSelf", "(I)V", &[JValue::Int(0)]) {
        error!("Verbatim", "keyboard: {}", describe(&mut env, e));
    }
}

/// 키보드를 닫아 달라는 부탁. 떠 있는 고리는 점으로 줄어든 뒤에 시스템에 넘긴다. 시스템이 먼저 밀면 줄어드는 것이 밀리는 것과 섞인다.
#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_requestHideSelf")]
extern "system" fn on_request_hide(mut env: JNIEnv, service: JObject, flags: jint) {
    /// 이만큼(ms) 지나도 닫히지 않았으면 다시 보인다.
    const REFUSED: u64 = 600;
    let mut leaves = false;
    with_keyboard(&mut env, |keyboard, env| {
        leaves = keyboard.scene.is_floating() && !keyboard.closed;
        if leaves {
            keyboard.scene.fade_away(uptime());
            keyboard.view.invalidate(env)?;
        }
        Ok(())
    });
    if !leaves {
        run_parent(&mut env, &service, "requestHideSelf", "(I)V", &[JValue::Int(flags)]);
        return;
    }
    post(Scene::LEAVING, move |env| {
        // 그 사이에 다시 열렸으면 닫지 않는다.
        let service =
            peek(|keyboard| (!keyboard.closed && !keyboard.scene.is_floating()).then(|| keyboard.service.clone()));
        if let Some(Some(service)) = service {
            run_parent(env, &service, "requestHideSelf", "(I)V", &[JValue::Int(flags)]);
        }
        Ok(())
    });
    post(Scene::LEAVING + REFUSED, |env| {
        with_keyboard(env, |keyboard, env| {
            if keyboard.closed {
                return Ok(());
            }
            keyboard.scene.stay(uptime());
            keyboard.view.invalidate(env)
        });
        Ok(())
    });
}

/// 띄운 고리의 뒤로 앱이 보이고 눌리게, 키보드가 가리는 높이를 직접 알린다.
#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onComputeInsets")]
extern "system" fn on_compute_insets(mut env: JNIEnv, service: JObject, insets: JObject) {
    const FORM: &str = "(Landroid/inputmethodservice/InputMethodService$Insets;)V";
    run_parent(&mut env, &service, "onComputeInsets", FORM, &[(&insets).into()]);
    if let Err(e) = view::tell_insets(&mut env, &insets) {
        error!("Verbatim", "keyboard: {}", describe(&mut env, e));
    }
}

fn fill_screen(env: &mut JNIEnv, window: &JObject) -> JniResult<()> {
    const MATCH_PARENT: i32 = -1;
    // Gravity.BOTTOM
    const BOTTOM: i32 = 80;
    let area = env.get_static_field("android/R$id", "inputArea", "I")?.i()?;
    let area = env.call_method(window, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(area)])?.l()?;
    if area.is_null() {
        // 제조사가 틀을 바꿨으면 창을 그대로 둔다. 키보드가 화면의 위에 붙는 것보다 낫다.
        error!("Verbatim", "keyboard: the window has no input area");
        return Ok(());
    }
    // 시스템의 틀은 위에서부터 놓는다.
    let frame = env.call_method(&area, "getParent", "()Landroid/view/ViewParent;", &[])?.l()?;
    call(env, &frame, "setGravity", "(I)V", &[JValue::Int(BOTTOM)])?;
    call(env, window, "setLayout", "(II)V", &[JValue::Int(MATCH_PARENT); 2])
}

/// 입력란의 안내 글과 이름. 둘 다 없으면 비어 있다.
fn read_hint(env: &mut JNIEnv, info: &JObject) -> JniResult<String> {
    let mut hint = String::new();
    for name in ["hintText", "label"] {
        let text = env.get_field(info, name, "Ljava/lang/CharSequence;")?.l()?;
        if !text.is_null() {
            let text = env.call_method(&text, "toString", "()Ljava/lang/String;", &[])?.l()?;
            hint += &to_text(env, &text)?;
        }
        hint.push('\n');
    }
    Ok(if hint.trim().is_empty() { String::new() } else { hint })
}

/// 입력란을 구별하는 값과 그 종류, `imeOptions`.
fn read_site(env: &mut JNIEnv, info: &JObject) -> JniResult<(Site, Editor, i32)> {
    let mut value = |name: &str| env.get_field(info, name, "I")?.i();
    let field_id = value("fieldId")?;
    let (input_type, ime_options) = (value("inputType")?, value("imeOptions")?);
    let package = env.get_field(info, "packageName", "Ljava/lang/String;")?.l()?;
    let package = if package.is_null() { String::new() } else { to_text(env, &package)? };
    let mut editor = Editor::from_editor(input_type, ime_options);
    editor.talks = manner::Place::of(&package, input_type, ime_options) == manner::Place::Messenger
        && controller().view.settings().lessons;
    Ok((Site { package, field_id, input_type, secret: editor.field.secret }, editor, ime_options))
}

/// 입력란이 정해졌다. 키보드가 닫혀 있으면 이것만 온다.
///
/// 웹페이지에서는 다른 칸으로 옮겨도 떠났다고 알리지 않고 이것을 `restarting`으로 부른다. 기다리던 결과를 그 칸에 넣지 않는다.
#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onStartInput")]
extern "system" fn on_start_input(mut env: JNIEnv, service: JObject, editor: JObject, restarting: jboolean) {
    if peek(|keyboard| keyboard.parting.is_some()) == Some(true) {
        let mut stays = false;
        with_keyboard(&mut env, |keyboard, env| {
            let (site, ..) = read_site(env, &editor)?;
            stays = keyboard.site.stays(&site, restarting != 0)
                && keyboard.typing.as_ref().is_some_and(|typing| !typing.is_blank());
            Ok(())
        });
        if !stays {
            close(&mut env, Closing::Now);
        }
    }
    if peek(|keyboard| keyboard.busy && keyboard.turn.waits()) == Some(true) {
        let mut stays = false;
        with_keyboard(&mut env, |keyboard, env| {
            // 글이 바뀔 때마다 입력란을 다시 여는 앱은 사용자가 키보드를 닫은 뒤에도 이것을 부른다.
            let restless = keyboard.typing.as_ref().is_some_and(Typing::is_restless);
            stays = !(restarting != 0 && restless) && keyboard.is_same_field(env, &editor)?;
            Ok(())
        });
        if stays {
            show_again();
        }
    }
    let arguments = [JValue::Object(&editor), JValue::Bool(restarting)];
    run_parent(&mut env, &service, "onStartInput", "(Landroid/view/inputmethod/EditorInfo;Z)V", &arguments);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onStartInputView")]
extern "system" fn on_start_input_view(mut env: JNIEnv, _: JObject, editor: JObject, restarting: jboolean) {
    enter(&mut env, &editor, restarting != 0);
}

/// 자판의 모양과 조작을 설정에 맞춘다.
fn arrange(scene: &mut Scene, settings: &Settings) {
    let now = uptime();
    scene.set_number_row(settings.number_row);
    scene.set_split(settings.splits());
    scene.set_emojis(settings.emojis);
    scene.set_helps(settings.capitals, settings.double_space, now);
    scene.set_gestures(settings.gestures, now);
    scene.set_cheonjiin(settings.hangul == Hangul::Cheonjiin, now);
}

/// 보이는 키보드로 입력란을 연다.
fn enter(env: &mut JNIEnv, editor: &JObject, restarting: bool) {
    with_keyboard(env, |keyboard, env| keyboard.view.request_insets(env));
    with_keyboard(env, |keyboard, env| keyboard.match_appearance(env));
    with_keyboard(env, |keyboard, env| {
        // 상태는 이 뒤에 온다. 닫혀 있는 동안 바꾼 설정으로 처음부터 그려야 한다.
        arrange(&mut keyboard.scene, &controller().view.settings());
        // 어떤 칸인지 읽지 못했으면 비밀번호 칸일 수 있으므로 앞의 칸에서 하던 받아쓰기를 이어 가지 않는다.
        keyboard.open_field(env, editor, restarting).inspect_err(|_| {
            (keyboard.typing, keyboard.fixing) = (None, None);
            controller().stop_typing();
            controller().abandon_typing();
            controller().settle_typing();
        })?;
        if keyboard.catches {
            // 다른 앱으로 넘어왔으면 등록은 아직 앞의 앱에 있다. 연결이 바뀌기 전인 지금 풀어야 거기에 남지 않는다.
            keyboard.set_back(env, false)?;
        }
        // 시스템은 이 뒤에 새 앱으로 연결을 바꾼다.
        post(0, |env| {
            with_keyboard(env, |keyboard, env| keyboard.catch_back(env));
            Ok(())
        });
        keyboard.let_go();
        keyboard.take_up_listening();
        if keyboard.first {
            keyboard.turn.show(uptime());
        }
        // 부탁하는 사이에 사용자가 홈 화면처럼 글을 적지 않는 곳으로 갔으면, 시스템은 부탁한 키보드를 그 위에 보여 준다. 받아쓰던 칸으로
        // 먼저 열렸다가 그리로 옮겨 갈 수도 있어 한 번 열린 뒤에도 본다. 터미널처럼 글을 읽을 수 없는 칸도 종류는 같으므로 칸을 견준다.
        keyboard.asked.take_if(|(at, _)| uptime() - *at >= ASKED);
        // InputType.TYPE_NULL
        let outside = keyboard.site.input_type == 0;
        if outside && keyboard.asked.take_if(|(_, site)| *site != keyboard.site).is_some() {
            info!("Verbatim", "keyboard: hiding, asked for after a turn but shown outside a field");
            call(env, &keyboard.service, "requestHideSelf", "(I)V", &[JValue::Int(0)])?;
        }
        Ok(())
    });
    revive::tell(env);
    // 프로세스가 끝나 있던 동안 찍은 것이 있을 수 있다.
    screenshots::look();
    controller().set_keyboard(Some(Box::new(|event| {
        post(0, |env| {
            if peek(|keyboard| keyboard.parting.is_some()) == Some(true) {
                let mut goes_on = false;
                with_keyboard(env, |keyboard, env| {
                    goes_on = env.with_local_frame(64, |env| keyboard.hear_late(env, &event))?;
                    Ok(())
                });
                if !goes_on {
                    close(env, Closing::Now);
                }
                return Ok(());
            }
            let listens = matches!(event, Event::Level(_));
            with_keyboard(env, |keyboard, env| {
                env.with_local_frame(64, |env| keyboard.on_event(env, event))?;
                keyboard.let_go();
                Ok(())
            });
            if listens && is_lost(env) {
                error!("Verbatim", "keyboard: it was listening without being seen");
                close(env, Closing::Now);
            }
            Ok(())
        });
    })));
}

/// 키보드의 화면이 없거나 한동안 보이지 않았는지 여부. 듣는 동안 입력의 크기가 올 때마다 묻는다.
fn is_lost(env: &mut JNIEnv) -> bool {
    if revive::is_replacing() {
        return false;
    }
    let mut lost = true;
    with_keyboard(env, |keyboard, env| {
        // 물을 수 없으면 보이지 않는 것으로 센다.
        let shown = keyboard.is_shown(env);
        lost = keyboard.watch.check(*shown.as_ref().unwrap_or(&false), uptime());
        shown.map(drop)
    });
    lost
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onUpdateCursorAnchorInfo")]
extern "system" fn on_update_cursor_anchor_info(mut env: JNIEnv, _: JObject, info: JObject) {
    with_keyboard(&mut env, |keyboard, env| {
        if keyboard.floats
            && let Some((top, bottom)) = read_editor(env, &info)?
        {
            let base = keyboard.view.top_on_screen(env)? + keyboard.scene.headroom();
            let caret =
                read_caret(env, &info)?.map(|caret| caret.rows()).map(|(top, bottom)| (top - base, bottom - base));
            keyboard.scene.set_editor((top - base, bottom - base), caret, uptime());
            keyboard.arm();
            if keyboard.scene.take_dirty() {
                keyboard.view.invalidate(env)?;
            }
        }
        Ok(())
    });
    with_keyboard(&mut env, |keyboard, env| match read_caret(env, &info)? {
        Some(caret) if keyboard.placed => keyboard.see_caret(env, caret),
        None if keyboard.placed => {
            keyboard.miss_caret();
            Ok(())
        }
        _ => Ok(()),
    });
}

/// 화면에서 입력란의 위 끝과 아래 끝. 알려 주지 않는 앱에서는 `None`이다.
fn read_editor(env: &mut JNIEnv, info: &JObject) -> JniResult<Option<(f32, f32)>> {
    let form = "()Landroid/view/inputmethod/EditorBoundsInfo;";
    let bounds = env.call_method(info, "getEditorBoundsInfo", form, &[])?.l()?;
    if bounds.is_null() {
        return Ok(None);
    }
    let bounds = env.call_method(&bounds, "getEditorBounds", "()Landroid/graphics/RectF;", &[])?.l()?;
    if bounds.is_null() {
        return Ok(None);
    }
    let bounds = env.new_object("android/graphics/RectF", "(Landroid/graphics/RectF;)V", &[(&bounds).into()])?;
    let matrix = env.call_method(info, "getMatrix", "()Landroid/graphics/Matrix;", &[])?.l()?;
    env.call_method(&matrix, "mapRect", "(Landroid/graphics/RectF;)Z", &[(&bounds).into()])?;
    let (top, bottom) = (env.get_field(&bounds, "top", "F")?.f()?, env.get_field(&bounds, "bottom", "F")?.f()?);
    Ok((top.is_finite() && bottom.is_finite() && bottom > top).then_some((top, bottom)))
}

/// 화면에서 커서가 있는 자리.
fn read_caret(env: &mut JNIEnv, info: &JObject) -> JniResult<Option<Caret>> {
    let mut read = |name: &str| env.call_method(info, name, "()F", &[])?.f();
    let x = read("getInsertionMarkerHorizontal")?;
    let (top, bottom) = (read("getInsertionMarkerTop")?, read("getInsertionMarkerBottom")?);
    let points = env.new_float_array(4)?;
    env.set_float_array_region(&points, 0, &[x, top, x, bottom])?;
    let matrix = env.call_method(info, "getMatrix", "()Landroid/graphics/Matrix;", &[])?.l()?;
    call(env, &matrix, "mapPoints", "([F)V", &[JValue::Object(&points)])?;
    let mut points_on_screen = [0.0; 4];
    env.get_float_array_region(&points, 0, &mut points_on_screen)?;
    let [x, top, _, bottom] = points_on_screen;
    Ok(Caret::new(x, top, bottom))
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
    with_keyboard(&mut env, |keyboard, env| {
        keyboard.trail.told(end);
        keyboard.select(env, Cursor { start, end, composed: composed_end })?;
        keyboard.let_go();
        Ok(())
    });
}

/// 앱이 커서의 자리를 알려 주기를 기다리는 시간(ms). 자리를 알려 준 적이 있거나 멈춰 있던 앱에서만 기다린다. 오지 않으면 받아쓰던 칸으로 본다.
const STUCK: u64 = 2000;

/// 커서의 자리를 알려 달라고 하거나 그만 받는다. 자리는 `onUpdateCursorAnchorInfo`로 온다.
///
/// 앱이 멈춰 있으면 이 호출은 2초를 기다린다. 그동안 자판이 멈추지 않도록 다른 스레드 하나에서 한다. 그사이에 쌓인 부탁은
/// 마지막 것만 하면 된다. 칸이 바뀌었으면 앞의 칸에 한 부탁은 쓸모가 없다.
fn ask_caret(connection: GlobalRef, flags: i32) {
    static QUEUE: OnceLock<mpsc::Sender<(GlobalRef, i32)>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (queue, asked) = mpsc::channel::<(GlobalRef, i32)>();
        thread::spawn(move || {
            while let Ok(first) = asked.recv() {
                let (connection, flags) = asked.try_iter().last().unwrap_or(first);
                let asked = super::with_env(|env, _| {
                    call(env, &connection, "requestCursorUpdates", "(I)Z", &[JValue::Int(flags)])
                });
                if let Err(e) = asked {
                    error!("Verbatim", "requestCursorUpdates: {e}");
                }
            }
        });
        queue
    });
    let _ = queue.send((connection, flags));
}

/// 웹의 칸이 받아쓰던 칸인지 가리는 중이다.
#[derive(Debug)]
struct Placing {
    /// 받아쓰던 칸. 듣기 전에 앱이 자리를 알려 준 적이 없으면 `None`이다.
    was: Option<Spot>,
    /// 받아쓰던 칸이 비어 있을 때의 자리. 글이 있는 채로 열렸으면 모른다.
    home: Option<Caret>,
    /// 칸이 다시 열렸는지 여부. 듣기 시작한 앱이 멈춰 있어 기다리는 중이면 거짓이다.
    reopened: bool,
    /// 엔터를 친 직후인지 여부. 보낸 글이 비워졌을 수 있다.
    sent: bool,
    /// 다시 열린 칸에 글이 있는지 여부. 글이 있으면 보낸 글을 비운 칸이 아니다.
    filled: bool,
    /// 말한 글이 보이던 칸이 빈 채로 다시 열렸는지 여부.
    emptied: bool,
    /// 다시 열린 뒤에 온 자리가 `was`와 달랐는지 여부.
    apart: bool,
    /// 기다리기 시작할 때, 다음에 열릴 구간의 번호.
    next: i32,
    since: u64,
}

/// 키보드가 닫히는 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closing {
    /// 키보드만 닫히고 입력란은 그대로 있다.
    View,
    /// 입력란도 떠났다. 화면을 돌리는 중이면 곧 다시 열린다.
    Field,
    /// 더 기다릴 것이 없다.
    Now,
}

/// 듣던 것을 멈추고, 조합하던 글을 확정하고, 배운 것을 저장한다.
///
/// 화면을 돌린 직후에 닫힌 입력란은 [`HELD`]만큼 기다린다. 그 안에 받아쓰던 칸이 다시 열리면 이어 간다. 키보드만 닫혔으면 이미 들은 말의
/// 결과를 잠시 기다려 넣는다.
fn close(env: &mut JNIEnv, closing: Closing) {
    if closing == Closing::View && peek(|keyboard| keyboard.parting.is_some()) == Some(true) {
        return;
    }
    let turning = closing != Closing::Now;
    // 닫힌 뒤에는 커서의 자리가 오지 않으므로 더 기다리지 않는다.
    with_keyboard(env, |keyboard, env| keyboard.end_placing(env));
    with_keyboard(env, |keyboard, env| if keyboard.is_linked(env)? { keyboard.look_at_fixes(env) } else { Ok(()) });
    let (mut waits, mut seen) = (false, None);
    with_keyboard(env, |keyboard, _| {
        // 지시를 버린 것은 다시 열린 입력란에서 알린다. 이미 알렸으면 그 알림을 이어서 보인다.
        let tells = keyboard.fixing.is_some() || keyboard.scene.is_notifying();
        let busy = keyboard.typing.is_some() || keyboard.asking.is_some() || tells;
        seen = keyboard.turn.seen_for(uptime());
        waits = turning && busy && keyboard.parting.is_none() && keyboard.turn.close(uptime());
        let hears = matches!(keyboard.scene.face(), Face::Listening { .. } | Face::Transcribing);
        keyboard.busy = waits && (hears || keyboard.asking.is_some());
        if waits && keyboard.end_fixing().is_some() {
            keyboard.dropped = true;
            controller().stop_typing();
        }
        Ok(())
    });
    let mut parting = None;
    with_keyboard(env, |keyboard, env| {
        keyboard.parting = None;
        // 화면을 돌린 뒤 받아쓰던 칸이 다시 열리지 않았으면 다른 칸에 연결되어 있을 수 있다. 거기에는 넣지 않는다.
        if !waits && keyboard.is_linked(env)? {
            keyboard.give_in(env)?;
        }
        if closing == Closing::View && !waits && keyboard.part(env)? {
            parting = keyboard.parting;
        }
        Ok(())
    });
    if !waits && parting.is_none() {
        controller().set_keyboard(None);
    }
    with_keyboard(env, |keyboard, env| {
        (keyboard.closed, keyboard.armed) = (true, None);
        keyboard.stop_flicks();
        info!("Verbatim", "keyboard: hand {:?} score={:.2}", keyboard.scene.seat().hand(), keyboard.scene.hand_score());
        keyboard.forget_sending();
        if turning {
            keyboard.carry();
        }
        let ended = if waits || parting.is_some() { Ok(()) } else { keyboard.finish(env) };
        let finished = keyboard.finish_hand(env).and(ended);
        keyboard.trail.open(-1);
        let finished = finished.and(keyboard.catch_back(env));
        keyboard.scene.keys().leave();
        keyboard.scene.cancel(uptime());
        keyboard.scene.take_orders();
        keyboard.save();
        finished
    });
    forget_later();
    if waits {
        let misses = peek(|keyboard| keyboard.turn.misses_keyboard()) == Some(true);
        // 새 칸에 보인 뒤에 닫혔으면 그동안의 시간(ms)도 적는다. 시스템이 닫는 데 걸리는 시간은 기기마다 다를 수 있다.
        info!("Verbatim", "keyboard: closed after a turn, {closing:?}, seen for={seen:?}, by the system={misses}");
        if seen.is_some() {
            // 새 칸은 이미 열렸으므로 더 알려 올 것이 없다.
            show_again();
        }
        return wait_for_turn(HELD);
    }
    if let Some(parting) = parting {
        wait_for_words(parting);
    }
    // 키보드의 화면이 없어도 듣고 있을 수 있다.
    controller().stop_typing();
    // 닫힌 뒤에는 최종 결과를 잠깐만 기다린다.
    controller().settle_typing();
}

/// 키보드가 닫힌 뒤에 모델이 열렸는지 보는 간격(ms).
const OPENING: u64 = 200;

/// 닫힌 뒤에 온 결과를 넣는 시간이 다 되면 끝낸다. 그때도 모델이 열리지 않았으면 열릴 때까지 미룬다.
fn wait_for_words(parting: Parting) {
    post(parting.until().saturating_sub(uptime()).min(OPENING), move |env| {
        // 그 사이에 다시 열었다가 또 닫았으면 그때 예약한 것이 끝낸다.
        if peek(|keyboard| keyboard.parting.is_some_and(|now| now.until() == parting.until())) != Some(true) {
            return Ok(());
        }
        let mut parting = parting;
        if controller().view.read(State::waits_for_model) {
            parting.put_off(uptime());
            with_keyboard(env, |keyboard, _| {
                keyboard.parting = Some(parting);
                Ok(())
            });
        }
        if uptime() < parting.until() {
            wait_for_words(parting);
        } else {
            close(env, Closing::Now);
        }
        Ok(())
    });
}

/// 닫힌 입력란에서 이어서 조합할 수 있는 시간이 지나면, 친 글과 읽은 글을 메모리에서 지운다. 입력란을 열면 다시 읽는다.
fn forget_later() {
    post(HELD, |env| {
        with_keyboard(env, |keyboard, _| {
            keyboard.carried.take_if(|carried| carried.is_late(uptime()));
            if keyboard.closed && keyboard.carried.is_none() {
                keyboard.scene.forget_text();
            }
            Ok(())
        });
        Ok(())
    });
}

/// 화면을 돌려 닫힌 입력란이 `time`(ms) 뒤까지 다시 열리지 않고 기다릴 만큼 기다렸으면 멈춘다.
fn wait_for_turn(time: u64) {
    post(time, |env| {
        if peek(|keyboard| keyboard.turn.lapsed(uptime())) == Some(true) {
            close(env, Closing::Now);
        }
        Ok(())
    });
}

/// 화면이 다시 만들어진 뒤 시스템이 키보드를 닫은 채로 두는 첫 버전. 그보다 낮은 버전에서 닫힌 것은 앱이 숨긴 것이므로 그대로 둔다.
///
/// 낮은 버전의 에뮬레이터에서 시험하려면 이 값을 낮추고, 다시 만들 때 키보드를 숨기는(`stateAlwaysHidden`) 앱에서 화면을 돌린다.
const LEAVES_HIDDEN: i32 = 37;

/// 받아쓰는 도중에 화면을 돌렸는데 시스템이 키보드를 닫은 채로 두면 다시 보여 달라고 한다. 보이면 `onStartInputView`에서 이어 간다.
///
/// 앱이 받아쓰던 칸을 열었을 때와, 그 칸에 보인 키보드가 닫혔을 때 부른다.
fn show_again() {
    /// 시스템이 스스로 보여 줄 때까지 기다리는 시간(ms).
    const SOON: u64 = 100;
    thread_local! {
        /// 부탁하려고 기다리는 중인지 여부.
        static CALLS: Cell<bool> = const { Cell::new(false) };
    }
    let misses = |keyboard: &Keyboard| keyboard.busy && !keyboard.ours && keyboard.turn.misses_keyboard();
    // 닫힌 때와 앱이 칸을 또 새로 연 때가 겹치면 한 번만 부탁한다.
    if peek(misses) != Some(true) || CALLS.replace(true) {
        return;
    }
    post(SOON, |env| {
        CALLS.set(false);
        if env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()? < LEAVES_HIDDEN {
            return Ok(());
        }
        with_keyboard(env, |keyboard, env| {
            // 기다리는 사이에 시스템이 보여 주었거나, 이미 부탁했거나, 다른 칸이나 다른 앱으로 옮겨 갔을 수 있다.
            let form = "()Landroid/view/inputmethod/EditorInfo;";
            let editor = env.call_method(&keyboard.service, "getCurrentInputEditorInfo", form, &[])?.l()?;
            if !keyboard.turn.misses_keyboard() || editor.is_null() || !keyboard.is_same_field(env, &editor)? {
                return Ok(());
            }
            keyboard.turn.ask(&mut keyboard.watch, uptime());
            keyboard.asked = Some((uptime(), keyboard.site.clone()));
            info!("Verbatim", "keyboard: asking to be shown after a turn");
            call(env, &keyboard.service, "requestShowSelf", "(I)V", &[JValue::Int(0)])
        });
        wait_for_turn(ASKED);
        Ok(())
    });
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onFinishInputView")]
extern "system" fn on_finish_input_view(mut env: JNIEnv, service: JObject, finishing: jboolean) {
    close(&mut env, if finishing == 0 { Closing::View } else { Closing::Field });
    inline::forget(&mut env);
    let arguments = [JValue::Bool(finishing)];
    run_parent(&mut env, &service, "onFinishInputView", "(Z)V", &arguments);
}

/// 입력란을 떠났다. 키보드가 먼저 닫혀 있었으면 이것만 온다. 기다리던 결과를 다음 입력란에 넣지 않는다.
#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onFinishInput")]
extern "system" fn on_finish_input(mut env: JNIEnv, service: JObject) {
    if peek(|keyboard| keyboard.parting.is_some()) == Some(true) {
        close(&mut env, Closing::Now);
    }
    run_parent(&mut env, &service, "onFinishInput", "()V", &[]);
}

#[unsafe(export_name = "Java_dev_verbatim_demo_VoiceKeyboard_onDestroy")]
extern "system" fn on_destroy(mut env: JNIEnv, service: JObject) {
    // 듣는 중에 다른 키보드로 바꾸면 onFinishInputView보다 먼저 올 수 있다.
    close(&mut env, Closing::Now);
    KEYBOARD.set(None);
    revive::forget();
    run_parent(&mut env, &service, "onDestroy", "()V", &[]);
}

/// 찍은 화면의 작은 그림이 준비되었다.
pub fn look_again() {
    post(0, |env| {
        with_keyboard(env, |keyboard, env| {
            if keyboard.closed {
                return Ok(());
            }
            keyboard.look_for_copied(env);
            keyboard.follow(env)
        });
        Ok(())
    });
}

/// 이 파일의 함수로 바꾼 메서드의 원래 동작.
fn run_parent(env: &mut JNIEnv, service: &JObject, name: &str, form: &str, arguments: &[JValue]) {
    if let Err(e) = call_parent(env, service, SERVICE, name, form, arguments) {
        error!("Verbatim", "keyboard: {}", describe(env, e));
    }
}

/// 글을 복사했거나 복사한 것이 없어졌다. 닫혀 있을 때 바뀐 것은 입력란을 열 때 본다.
#[unsafe(export_name = "Java_dev_verbatim_demo_KeyTasks_onPrimaryClipChanged")]
extern "system" fn on_primary_clip_changed(mut env: JNIEnv, _: JObject) {
    with_keyboard(&mut env, |keyboard, env| {
        if keyboard.closed {
            return Ok(());
        }
        keyboard.look_for_copied(env);
        keyboard.follow(env)
    });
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
