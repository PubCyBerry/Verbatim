//! 다른 앱의 입력란에 말로 적는 음성 키보드.

#[cfg(test)]
mod again_tests;
#[cfg(test)]
mod any_screen_tests;
pub mod arranging;
pub mod caret;
pub mod caution;
mod clipping;
pub mod completion;
mod draw;
mod fading;
pub mod fan;
#[cfg(test)]
mod field_tests;
#[cfg(test)]
mod fit_tests;
pub mod hinting;
#[cfg(test)]
mod key_tests;
pub mod leaving;
pub mod left_out;
pub mod listing;
pub mod marks;
pub mod moving;
pub mod offering;
pub mod paint;
pub mod patch;
pub mod pen;
#[cfg(test)]
mod place_tests;
#[cfg(test)]
mod reader_tests;
pub mod resuming;
pub mod returning;
mod said;
pub mod scene;
#[cfg(test)]
mod scene_tests;
pub mod sending;
pub mod session;
mod sliding;
pub mod spacing;
#[cfg(test)]
mod sudden_tests;
pub mod swap;
#[cfg(test)]
mod swap_field_tests;
pub mod tidying;
pub mod trail;
pub mod undoing;
pub mod watching;

use std::{collections::VecDeque, ops::Range};

use serde::{Deserialize, Serialize};

use self::{
    arranging::Whole,
    marks::Marks,
    said::Said,
    spacing::{Around, Style},
    swap::{Place, Swap, ending},
};
use crate::state::{Engine, Segment, SegmentState, State, Unheard};
use crate::{
    dictionary, fix,
    manner::Manner,
    mishear::Offer,
    phrases::without_edge_lines,
    polish::{self, hangs},
    refine::{self, ListItem},
    rewrite::check::sentences,
    say,
};

/// 시스템에서 음성 키보드를 쓸 수 있는지 여부.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Setup {
    /// 이 운영체제에는 앱이 만드는 키보드가 없다.
    #[default]
    Unsupported,
    /// 시스템 설정에서 켜지 않았다.
    Off,
    /// 켰지만 지금 쓰는 키보드는 아니다.
    On,
    /// 지금 쓰는 키보드다.
    Chosen,
}

/// 키보드의 가운데에 보여 줄 것.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Face {
    /// 누르면 받아쓴다.
    Ready,
    /// `since`는 듣기 시작한 시각(epoch ms), `unheard`는 듣고 있지만 들리지 않는 까닭.
    Listening {
        since: u64,
        unheard: Option<Unheard>,
    },
    Transcribing,
    /// 받아쓸 수 없는 이유. `fix`면 앱을 열어 해결할 수 있다.
    Blocked {
        reason: &'static str,
        fix: bool,
    },
}

impl Face {
    /// `allowed`는 앱에 녹음 권한이 있는지 여부.
    pub fn of(state: &State, allowed: bool) -> Self {
        let blocked = |reason, fix| Self::Blocked { reason, fix };
        let ours = state.typing();
        match &state.engine {
            _ if state.recording && ours => Self::Listening { since: state.recording_since, unheard: state.unheard },
            _ if state.recording => blocked(say::keyboard::app_listens(), false),
            _ if state.owes_words() && ours => Self::Transcribing,
            _ if state.waits_for_model() => blocked(say::keyboard::app_transcribes(), false),
            _ if !allowed => blocked(say::keyboard::needs_microphone(), true),
            Engine::NoModel => blocked(say::keyboard::needs_model(), true),
            Engine::Failed(_) => blocked(say::keyboard::model_unopened(), true),
            // 모델을 여는 동안 한 말은 모아 두었다가 받아쓴다.
            Engine::Loading { .. } | Engine::Ready(_) => Self::Ready,
        }
    }
}

/// 글을 적을 입력란.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Field {
    /// 글을 남기면 안 되는 입력란인지 여부. 비밀번호를 적거나 앱이 기록하지 말라고 한 곳이다.
    pub secret: bool,
    /// 비밀번호를 적는 곳인지 여부. 이때는 `secret`이기도 하다.
    pub password: bool,
    /// 검색어나 주소처럼 문장이 아닌 글을 적는 곳인지 여부.
    pub phrase: bool,
    /// 여러 줄을 적을 수 있는지 여부.
    pub lines: bool,
    /// 웹페이지의 글 칸인지 여부.
    pub web: bool,
    pub style: Style,
    /// 글의 마지막 마침표를 넣지 않을지 여부. 이어서 말하면 그때 넣는다.
    pub drops_stop: bool,
    /// 말한 글에서 뺄 문장 부호.
    pub marks: Marks,
}

impl Field {
    /// 말한 글을 여러 줄로 나눠 넣어도 되는지 여부. 줄바꿈만 넣으면 보내기가 되는 웹페이지가 있으므로 [`swap`]이 다른 글자와 함께 넣는다.
    pub fn breaks(&self) -> bool {
        self.lines && !self.phrase
    }

    /// 적은 글을 기록에 남기고 낱말을 배워도 되는지 여부. `ours`는 이 앱의 입력란인지 여부다. 사전의 단어나 찾는 말은 기록으로 쌓일 까닭이
    /// 없고, 자주 쓰는 글에는 주소나 계좌가 있을 수 있다.
    ///
    /// 이 앱의 칸을 [`Self::secret`]으로 보지는 않는다. 그런 칸으로 옮기면 다른 앱에서 방금 말한 글까지 버린다.
    pub fn keeps(&self, ours: bool) -> bool {
        !self.secret && !ours
    }

    /// 키보드가 닫힌 뒤에 온 결과를 넣어도 되는지 여부.
    ///
    /// 웹의 칸은 초점이 다른 칸으로 옮겨진 것을 앱에 늦게 알린다. 그사이에 넣은 글은 옮겨 간 칸에 적히고, 비밀번호 칸일 수도 있다. 이메일이나
    /// 숫자를 적는 칸은 웹의 것인지 알 수 없는 때가 있어 함께 뺀다.
    pub fn waits(&self) -> bool {
        !self.web && !self.phrase
    }

    /// Android의 `EditorInfo`에 있는 `inputType`과 `imeOptions`를 읽는다.
    pub fn from_editor(input_type: i32, ime_options: i32) -> Self {
        // InputType.TYPE_CLASS_*, TYPE_TEXT_VARIATION_*, TYPE_NUMBER_VARIATION_PASSWORD
        const CLASS: i32 = 0x0f;
        const VARIATION: i32 = 0xff0;
        const TEXT: i32 = 1;
        const NUMBER: i32 = 2;
        // 비밀번호, 보이는 비밀번호, 웹의 비밀번호.
        const PASSWORDS: [i32; 3] = [0x80, 0x90, 0xe0];
        // 주소(URI), 이메일, 목록을 거르는 말, 웹의 이메일.
        const ADDRESSES: [i32; 4] = [0x10, 0x20, 0xb0, 0xd0];
        const URI: i32 = 0x10;
        const EMAILS: [i32; 2] = [0x20, 0xd0];
        // InputType.TYPE_TEXT_VARIATION_WEB_EDIT_TEXT
        const WEB: i32 = 0xa0;
        const NUMBER_PASSWORD: i32 = 0x10;
        // InputType.TYPE_TEXT_FLAG_MULTI_LINE
        const MULTI_LINE: i32 = 0x2_0000;
        // EditorInfo.IME_MASK_ACTION, IME_ACTION_GO, IME_ACTION_SEARCH, IME_FLAG_NO_PERSONALIZED_LEARNING
        const ACTION: i32 = 0xff;
        const GO: i32 = 2;
        const SEARCH: i32 = 3;
        const NO_LEARNING: i32 = 0x0100_0000;

        let (class, variation) = (input_type & CLASS, input_type & VARIATION);
        let password = match class {
            TEXT => PASSWORDS.contains(&variation),
            NUMBER => variation == NUMBER_PASSWORD,
            _ => false,
        };
        let address = class == TEXT && ADDRESSES.contains(&variation);
        let short = class != TEXT || address || [GO, SEARCH].contains(&(ime_options & ACTION));
        let lines = class == TEXT && input_type & MULTI_LINE != 0;
        let style = match variation {
            URI if class == TEXT => Style::Url,
            kind if class == TEXT && EMAILS.contains(&kind) => Style::Email,
            _ => Style::Prose,
        };
        Self {
            secret: password || ime_options & NO_LEARNING != 0,
            password,
            phrase: password || short,
            lines,
            web: class == TEXT && variation == WEB,
            style,
            drops_stop: false,
            marks: Marks::default(),
        }
    }
}

/// 입력란을 구별하는 값. Android의 `EditorInfo`에서 읽는다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Site {
    pub package: String,
    pub field_id: i32,
    pub input_type: i32,
    /// [`Field::secret`]. 같은 칸이라도 글을 남기면 안 되는 칸으로 바뀌면 다른 칸으로 본다.
    pub secret: bool,
}

impl Site {
    /// 받아쓰던 글을 다시 열린 칸에도 이어 넣을 수 있는지 여부. `again`은 앱이 같은 칸이라고 알렸는지 여부다.
    ///
    /// 웹페이지에서는 아이디 칸에서 비밀번호 칸으로 옮겨도 같은 칸이라고 알리므로 값도 비교한다.
    pub fn stays(&self, next: &Self, again: bool) -> bool {
        again && self == next
    }
}

/// 화면을 돌린 뒤 이 시간(ms) 안에 닫힌 입력란은 앱이 화면을 다시 만드느라 닫은 것일 수 있다.
const TURN: u64 = 8000;

/// 닫힌 입력란이 다시 열리기를 기다리는 시간(ms). 그동안에는 키보드가 없어도 계속 듣는다.
pub const HELD: u64 = 2000;

/// 키보드를 다시 보여 달라고 한 뒤 보이기를 기다리는 시간(ms). 새 입력란은 이미 열렸으므로 [`HELD`]보다 짧다.
pub const ASKED: u64 = 1000;

/// 화면을 돌린 뒤 새 입력란에 보인 키보드가 이 시간(ms) 안에 닫히면 시스템이 닫은 것으로 본다. 사용자가 보고 닫기에는 짧다. 대개는
/// 0.05초 안에 닫히지만 기기가 바쁘면 1초 가까이 걸린다.
const HIDDEN: u64 = 1000;

/// `since`부터 [`HELD`]를 세던 것을, 지금부터 적어도 [`ASKED`]는 남게 옮긴다.
fn later(since: u64, now: u64) -> u64 {
    since.max((now + ASKED).saturating_sub(HELD))
}

/// 화면을 돌리는 동안의 입력란.
///
/// 시스템은 키보드의 화면을 새로 만들어 입력란을 연다. 앱도 화면을 다시 만들면 입력란을 닫았다가 새로 연다. 새 입력란이 받아쓰던
/// 칸인지는 [`Typing::rejoin`]이 판단한다.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turn {
    turned: Option<u64>,
    closed: Option<u64>,
    /// 화면을 돌린 뒤 앱이 아직 입력란을 열지 않았거나, 연 입력란에서 시스템이 키보드를 바로 닫았는지 여부.
    expects: bool,
    /// 화면을 돌린 뒤 앱이 처음 연 입력란에 키보드가 보인 때.
    seen: Option<u64>,
    /// 키보드를 다시 보여 달라고 할 수 있는 횟수. 돌릴 때마다 한 번이다. 돌렸다가 바로 세우면 키보드가 두 번 다 바뀐 뒤에 앱이
    /// 입력란을 두 번 새로 만들 수 있다.
    asks: u8,
}

impl Turn {
    /// 키보드의 화면을 새로 만들었다.
    pub fn begin(&mut self, now: u64) {
        let asks = if self.recent(now) { self.asks.saturating_add(1) } else { 1 };
        *self = Self { turned: Some(now), closed: self.closed, expects: true, seen: None, asks };
    }

    fn recent(&self, now: u64) -> bool {
        self.turned.is_some_and(|turned| now.saturating_sub(turned) < TURN)
    }

    /// 입력란이 닫혔다. 멈추지 않고 다시 열리기를 기다려야 하면 `true`다.
    pub fn close(&mut self, now: u64) -> bool {
        if self.closed.is_none() && self.recent(now) {
            self.closed = Some(now);
        }
        // 앱이 입력란을 또 새로 만들 수 있으므로, 부탁하기 전에는 아직 열지 않은 것과 같다.
        self.expects |= self.seen.take().is_some_and(|seen| now.saturating_sub(seen) < HIDDEN);
        self.waits()
    }

    /// 닫힌 입력란이 다시 열리기를 기다리는지 여부.
    pub fn waits(&self) -> bool {
        self.closed.is_some()
    }

    /// 너무 오래 기다려 멈춰야 하는지 여부.
    pub fn lapsed(&self, now: u64) -> bool {
        self.closed.is_some_and(|closed| now.saturating_sub(closed) >= HELD)
    }

    /// 입력란이 열렸다. 화면을 돌려서 다시 열린 것일 수 있으면 `true`다.
    pub fn open(&mut self, now: u64) -> bool {
        let waited = self.closed.take().is_none_or(|closed| now.saturating_sub(closed) < HELD);
        waited && self.recent(now)
    }

    /// 앱이 입력란을 열었다. 화면을 돌린 뒤 처음 연 것이면 `true`다.
    pub fn is_first(&mut self) -> bool {
        std::mem::take(&mut self.expects)
    }

    /// 화면을 돌린 뒤 앱이 처음 연 입력란에 키보드를 보였다. 입력란을 여는 일이 다 끝난 뒤에 부른다. 앱이 답하지 않아 여는 데 오래
    /// 걸렸으면, 시스템이 닫은 것도 그 뒤에 알게 된다.
    pub fn show(&mut self, now: u64) {
        self.seen = Some(now);
    }

    /// 새 입력란에 보인 키보드가 닫힐 때까지 걸린 시간(ms). 아직 닫히지 않았으면 `now`까지다.
    pub fn seen_for(&self, now: u64) -> Option<u64> {
        self.seen.map(|seen| now.saturating_sub(seen))
    }

    /// 앱이 받아쓰던 칸을 열었는데 키보드가 보이지 않으면, 다시 보여 달라고 해야 하는지 여부.
    ///
    /// Android 17부터는 앱이 화면을 다시 만들면 시스템이 키보드를 닫는다. 새 칸이 열리기 전에 닫거나, 새 칸에 붙인 직후에 닫는다.
    /// 사용자가 닫은 것과는 [`HIDDEN`]으로 가린다. 뒤로 가기를 키보드에 알리지 않는 앱이 있어 사용자가 한 일로는 가릴 수 없다. 그래서
    /// 보이자마자 닫거나 앱이 멈춘 동안 닫으면 키보드가 한 번 더 나온다. 받아쓰기가 끊기는 것보다 낫다.
    pub fn misses_keyboard(&self) -> bool {
        self.waits() && self.expects && self.asks > 0
    }

    /// 키보드를 다시 보여 달라고 했다. 그때부터 적어도 [`ASKED`]만큼은 기다린다. 듣는 동안 지켜보는 `watch`도 함께 늦춘다.
    pub fn ask(&mut self, watch: &mut Watch, now: u64) {
        (self.closed, self.asks) = (self.closed.map(|closed| later(closed, now)), self.asks.saturating_sub(1));
        watch.again(now);
    }
}

/// 말하는 도중에 키보드만 닫혔을 때 마지막 결과를 기다리는 시간(ms). 더 늦으면 그때까지 보이던 글만 남긴다.
const LINGER: u64 = 2000;

/// 말하는 도중에 키보드만 닫히고 입력란은 그대로 있다. 듣기는 멈추고, 이미 들은 말의 결과만 [`pen::Pen::hear_late`]로 넣는다.
#[derive(Clone, Copy, Debug)]
pub struct Parting {
    closed: u64,
}

impl Parting {
    pub fn new(now: u64) -> Self {
        Self { closed: now }
    }

    /// 더 기다리지 않는 때.
    pub fn until(&self) -> u64 {
        self.closed + LINGER
    }

    /// 들은 말이 모델을 기다리고 있으면 부른다. 결과를 기다리는 시간은 모델이 열린 때부터 센다.
    pub fn put_off(&mut self, now: u64) {
        self.closed = self.closed.max(now);
    }
}

/// 키보드가 보이지 않는데 듣고 있는지 지켜본다.
///
/// 화면을 돌린 뒤 키보드를 다시 보여 주지 않으면 시스템은 닫혔다고 알리지 않는다. 알림만 믿으면 마이크가 켜진 채로 남는다.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watch {
    unseen: Option<u64>,
    /// 보이지 않는 동안 이미 한 번 늦췄는지 여부.
    again: bool,
}

impl Watch {
    /// 듣는 동안 되풀이해 부른다. [`HELD`]만큼 이어서 보이지 않았으면 `true`이고, 그러면 멈춰야 한다.
    pub fn check(&mut self, seen: bool, now: u64) -> bool {
        if seen {
            *self = Self::default();
        }
        !seen && now.saturating_sub(*self.unseen.get_or_insert(now)) >= HELD
    }

    /// 멈출 때를 늦춘다. 보이지 않는 채로 마이크가 오래 켜져 있지 않게, 다시 보일 때까지 한 번만 그렇게 한다.
    fn again(&mut self, now: u64) {
        if !std::mem::replace(&mut self.again, true) {
            self.unseen = self.unseen.map(|unseen| later(unseen, now));
        }
    }
}

/// 입력란에서 읽는, 커서 앞의 글의 길이(UTF-16).
pub const BEFORE: usize = 64;

/// 더 길게 읽은 커서 앞의 글에서 [`BEFORE`]만큼의 끝부분.
pub fn nearest(before: &str) -> &str {
    let mut left = BEFORE;
    let fits = |c: &char| left.checked_sub(c.len_utf16()).map(|rest| left = rest).is_some();
    let length: usize = before.chars().rev().take_while(fits).map(char::len_utf8).sum();
    &before[before.len() - length..]
}

/// 다시 열린 입력란에서 커서 앞을 읽은 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading<'a> {
    /// 커서 앞의 글. [`BEFORE`]까지 읽는다.
    Text(&'a str),
    /// 읽을 수 없어 앱이 입력란을 열면서 알려 준 글로 대신한다. 밑줄 친 글은 그대로 있다.
    Told(&'a str),
    /// 커서 앞의 글. 커서가 말한 글의 가운데에 있고, 밑줄 친 글은 그 뒤에 있다. [`Typing::is_apart`]로 가린다.
    Apart(&'a str),
    /// 받아쓰던 칸이 비어 있다. 글을 보냈거나 모두 지웠다. 다른 빈 칸일 수 있으면 [`Self::Text`]로 알린다.
    Emptied,
    /// 앱이 답하지 않았다.
    Failed,
    /// 키보드의 화면만 새로 만들었고 입력란은 그대로다.
    Untouched,
}

/// 입력란에 하는 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// 아직 바뀔 수 있는 글을 없애고 확정된 글을 넣는다.
    Commit(String),
    /// 아직 바뀔 수 있는 글을 이 글로 바꾼다.
    Compose(String),
    /// 아직 바뀔 수 있는 글을 그대로 확정한다.
    Settle,
    /// 커서 앞에 이 글이 있으면 지운다.
    Remove(String),
    /// 밑줄이 풀린 이 글을 지우고 뒤의 것을 넣는다. 커서 앞에 이 글이 없으면 뒤의 것도 넣지 않는다. 넣으면 같은 말이 두 번 적힌다.
    Retake(String),
}

/// 받아쓰기 한 번 동안 입력란에 넣는 글.
///
/// 확정된 글은 넣고 나면 고치지 않는다. 아직 바뀔 수 있는 글은 입력란이 밑줄을 그어 보여 주고, 다음 글이 오면 바꾼다.
/// 말한 글이 확정되기 전에 손으로 친 글은 말한 글의 뒤에서 함께 기다린다.
#[derive(Clone, Debug, Default)]
pub struct Typing {
    /// 커서의 앞뒤에 있는 글.
    around: Around,
    origin: Origin,
    /// 글의 끝에 마침표를 적지 않을지 여부.
    phrase: bool,
    /// 자동 포맷이 목록으로 나눌 수 있는 입력란인지 여부.
    lines: bool,
    style: Style,
    drops_stop: bool,
    marks: Marks,
    /// 부호까지 그대로 두는 말. 사전의 단어다.
    spared: Vec<String>,
    /// 정리하려고 한 글과, 거기에서 뺀 문장 부호까지 있는 것. 넣은 뒤 [`Self::retell`]이 쓴다.
    shaped: Option<(String, String)>,
    /// 넣지 않은 끝 마침표. 이어서 말하면 그 앞에 넣는다.
    held: Option<char>,
    /// 아직 넣지 않은 글. 말하거나 친 순서대로.
    waiting: Vec<Waiting>,
    /// 마지막으로 확정한 글. 입력란에 한 번에 넣은 만큼이다.
    put: String,
    /// 모델이 열리기 전에 한 말의 자리를 잡아 두었으면, 그 구간의 번호보다 큰 번호.
    holding: Option<i32>,
    /// 마지막으로 넣은 구간의 번호.
    last: Option<i32>,
    /// 커서 앞에 이어져 있는, 말해서 넣은 확정된 글.
    typed: Said,
    /// 확정하기 전에 언어 모델로 다듬을지 여부.
    tidies: bool,
    /// 이번에 말한 글을 아직 정리하지 않았고 사용자가 손대지 않았는지 여부. 글을 견줘서 정하면 손으로 고친 글을 새 글로 보게 된다.
    fresh: bool,
    /// `typed`가 이 번호부터의 구간에서 말한 글만으로 되어 있으면 그 번호. 손으로 고치거나 다른 글을 넣었으면 `None`이다.
    whole_from: Option<i32>,
    /// `typed`가 이번에 말한 글 전체이고 사용자가 손대거나 되돌리지 않았는지 여부. `fresh`와 달리 정리한 뒤에도 참이다.
    own: bool,
    /// 전사가 끝난 구간의 글과 앱이 바꾼 낱말. 말한 차례대로 있다. 같은 말이 여럿일 때 어느 것을 바꿨는지 알려고 바꾼 것이 없는 구간도 둔다.
    spoken: Vec<Spoken>,
    /// 마지막으로 확정한 구간의 언어.
    language: Option<String>,
    /// 말한 글을 정리한 글로 바꿨으면, 바꾸지 않았을 때의 끝. 이어서 말한 글을 여기에도 맞춰 모아야 되돌린 글에 목록의 표시가 남지 않는다.
    kept: Option<Kept>,
    composed: String,
    /// 말하기 시작할 때 읽은 커서 앞의 글의 길이. 앱이 이만큼은 준다.
    given: usize,
    /// 앞의 글이 `around`와 다를 수 있는지 여부. 지우지 못한 글을 남기고 이어 넣었거나, 말하기 시작한 자리에 있는지 보지 않고 글자를 쳤다.
    behind: bool,
    /// 앱이 입력란을 다시 열어 `composed`의 밑줄이 풀렸는지 여부.
    loose: bool,
    /// 말하는 도중에 키보드만 닫혔는지 여부. 다시 열면 `false`가 된다.
    parted: bool,
    /// 화면을 돌리지 않았는데 앱이 받아쓰던 칸을 다시 열었는지 여부.
    restless: bool,
    /// `typed`가 등록한 글이면, 뒤에 말한 글을 정리해도 되는지 여부. 등록한 글은 되돌릴 수만 있고, 뒤에 말한 글과 함께 정리하지 않는다.
    sealed: Option<bool>,
    /// 부르는 말을 등록한 글로 바꾸거나 정리한 글이 들어갔는지 확인하는 동안이라, 뒤의 글을 넣지 않고 기다리는지 여부. [`Self::go_on`]이나 손을 댄 것이 끝낸다.
    halted: bool,
    /// 마지막으로 소리가 나기 시작한 구간과, 그때 손으로 조합하던 글.
    opened: Option<(i32, String)>,
    /// 먼저 보여 준 `typed`와 `composed`. 새것부터 [`EARLIER`]개까지 있다.
    earlier: VecDeque<(String, String)>,
    /// `typed`가 칸에 있는지 읽지 못한 채 확정했는지 여부. 보내서 이미 없을 수 있다.
    maybe_sent: bool,
    /// 화면을 돌리기 직전의 입력란.
    turned: Option<Turned>,
    /// [`Self::strange`]. 칸이 한 번 열릴 때까지만 기억한다.
    strange: bool,
}

/// 정리하지 않은 말한 글의 끝.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    /// 그 뒤에 넣지 않은 마침표. [`Typing::held`]와 같다.
    held: Option<char>,
    /// 그 글이 목록의 항목으로 끝나면 그 항목. [`Around::item`]과 같다.
    item: Option<ListItem>,
}

/// 화면을 돌리기 직전의 입력란. 돌린 뒤에 열린 칸의 글이 이와 같으면 받아쓰던 칸이고, 그 뒤에 넣은 글은 옛 입력란으로 가서 없어진 것이다.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Turned {
    /// 커서 앞의 글.
    before: String,
    /// 그때의 [`Typing::composed`].
    composed: String,
    /// 그 뒤에 확정한 글.
    put: String,
}

/// 화면을 돌리는 동안 앱이 옛 화면에 있던 글을 새 화면으로 옮긴다. 그 뒤에 옛 화면에 넣은 결과의 수보다 넉넉해야 한다.
const EARLIER: usize = 8;

#[derive(Clone, Debug)]
struct Waiting {
    /// 구간의 번호. 손으로 친 글이면 `None`.
    id: Option<i32>,
    text: String,
    stage: Stage,
    /// 아직 말하는 중인지 여부.
    listening: bool,
    /// 함께 다듬어 이 글에 합친 앞 구간의 번호.
    merged: Vec<i32>,
    /// 언어 모델이 다듬었으면 그 전의 글.
    plain: Option<String>,
    /// 전사한 언어의 코드.
    language: Option<String>,
    /// 등록한 글을 부르는 말인지 여부. 앞의 글과 따로 넣는다.
    calls: bool,
    /// 이 구간이 열리기 전부터 조합하고 있는 글이면 그 구간의 번호.
    leads: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// 말하는 중이거나 전사를 기다리는 글, 손으로 조합하는 글.
    Open,
    /// 전사했지만 언어 모델이 다듬을 수 있어 아직 확정하지 않은 글.
    Heard,
    /// 확정할 글.
    Done,
}

impl Waiting {
    fn new(id: Option<i32>, text: &str, stage: Stage) -> Self {
        let text = text.to_owned();
        Self {
            id,
            text,
            stage,
            listening: false,
            merged: Vec::new(),
            plain: None,
            language: None,
            calls: false,
            leads: None,
        }
    }

    /// 손으로 친 글. `done`이 아니면 조합하고 있다.
    fn hand(text: &str, done: bool) -> Self {
        Self::new(None, text, if done { Stage::Done } else { Stage::Open })
    }

    /// 손으로 친 글이고, 말에 이어 붙는 문장 부호가 아닌지 여부.
    fn is_letter(&self) -> bool {
        self.id.is_none() && !self.text.is_empty() && !is_mark(&self.text)
    }

    fn is_done(&self) -> bool {
        self.stage == Stage::Done
    }

    fn is_heard(&self) -> bool {
        self.stage == Stage::Heard
    }

    fn covers(&self, id: i32) -> bool {
        self.id == Some(id) || self.merged.contains(&id)
    }

    fn shown(&self, plain: bool) -> &str {
        self.plain.as_deref().filter(|_| plain).unwrap_or(&self.text)
    }
}

/// 말한 글의 끝에 모델이 적은 문장 부호. 손으로 친 문장 부호가 이것을 대신한다.
const STOPS: [char; 4] = ['.', '?', '!', '。'];

/// 말한 글의 바로 뒤에 붙여 적는 문장 부호인지 여부.
fn is_mark(text: &str) -> bool {
    matches!(text, "." | "," | "?" | "!" | "~" | "…" | ":")
}

/// 말해서 넣은 글의 바로 앞에 있는 것.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Origin {
    #[default]
    Start,
    After(char),
    /// 읽지 못해 모른다.
    Unknown,
}

impl Origin {
    fn of(around: &Around) -> Self {
        match around.before.chars().last() {
            Some(last) => Self::After(last),
            None if around.unread => Self::Unknown,
            None => Self::Start,
        }
    }

    fn fits(self, last: Option<char>) -> bool {
        match self {
            Self::Start => last.is_none(),
            Self::After(origin) => last == Some(origin),
            Self::Unknown => true,
        }
    }
}

/// 목록의 뒤에 이어 말한 글 `text`가 그 목록의 다음 항목인지 여부. 다음 번호가 붙었거나 낱말 몇 개뿐이면 그렇다. 더 길면 따로 정리할 글이다.
fn is_item(text: &str) -> bool {
    refine::item_number(text).is_some() || text.split_whitespace().count() < arranging::ENOUGH_WORDS
}

/// 이어진 줄바꿈을 하나로 줄인 글. 줄마다 문단으로 나누는 웹의 편집기는 줄바꿈 하나를 둘로 읽어 주므로 견줄 때 쓴다.
fn one_break(text: &str) -> String {
    let mut one = String::with_capacity(text.len());
    for c in text.chars() {
        if c != '\n' || !one.ends_with('\n') {
            one.push(c);
        }
    }
    one
}

/// 커서 앞의 글 `before`가 `shown`으로 끝나고, 그 앞의 글자도 `origin`인지 여부. 다른 칸의 글이 우연히 같은 글로 끝날 수 있다.
fn is_after(before: &str, shown: &str, origin: Origin) -> bool {
    let whole = before.encode_utf16().count() < BEFORE;
    // 줄마다 문단으로 나누는 웹의 편집기는 줄바꿈 하나를 둘로 읽어 준다.
    match ending(before, shown) {
        Some(there) => {
            let rest = &before[..before.len() - there.len()];
            origin.fits(rest.chars().last()) || rest.is_empty() && !whole
        }
        None => !whole && one_break(shown).ends_with(&one_break(before)),
    }
}

/// 글의 끝에 있는 마침표. 말줄임표와 `p.m.` 같은 약어의 마침표는 그 말의 일부이므로 `None`이다.
fn final_stop(text: &str) -> Option<char> {
    let stop = text.chars().last().filter(|last| matches!(last, '.' | '。'))?;
    let rest = &text[..text.len() - stop.len_utf8()];
    let word = rest.rsplit(char::is_whitespace).next().unwrap_or_default();
    let short = word.contains('.') && word.split('.').all(|part| part.chars().count() == 1);
    (!rest.is_empty() && !rest.ends_with(['.', '。']) && !short).then_some(stop)
}

/// 앞뒤의 글에 맞춘 글.
#[derive(Default)]
struct Fitted {
    /// 입력란에 넣을 글.
    text: String,
    /// `text`에서 뺀 문장 부호까지 있는 글.
    marked: String,
    /// 넣지 않은 끝 마침표.
    stop: Option<char>,
    /// 이어서 말하면 그 앞에 넣을 마침표. 문장을 맺지 않고 끊긴 글이면 마침표를 뺐어도 `None`이다.
    held: Option<char>,
}

/// 앱이 바꾼 낱말.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Swapped {
    range: Range<usize>,
    /// 들은 말.
    said: String,
    /// 배운 것을 잊을 때 쓰는 들은 말과 바꾼 말.
    pair: (String, String),
}

/// 전사가 끝난 구간의 글과, 앱이 바꾼 낱말.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Spoken {
    id: i32,
    text: String,
    swaps: Vec<Swapped>,
    /// 눌러서 바꿀 수 있는 말.
    offers: Vec<Offer>,
}

impl Spoken {
    /// `offer`의 말을 바꾼다. 되돌리면 들은 말로 돌아가게 [`Self::swaps`]에도 적는다.
    fn take(&mut self, offer: &Offer) {
        self.offers.retain(|other| !other.is_same(offer));
        let mut places = offer.places(&self.text);
        places.retain(|(at, _)| {
            self.swaps.iter().all(|Swapped { range, .. }| range.end <= at.start || at.end <= range.start)
        });
        let moved = |at: usize| {
            let before = places.iter().filter(|(place, _)| place.end <= at);
            before.fold(at, |at, (place, new)| at + new.len() - place.len())
        };
        let mut swaps = self.swaps.clone();
        swaps.iter_mut().for_each(|swap| swap.range = moved(swap.range.start)..moved(swap.range.end));
        swaps.extend(places.iter().map(|(range, new)| {
            let start = moved(range.start);
            let pair = (offer.wrong.clone(), offer.right.clone());
            Swapped { range: start..start + new.len(), said: self.text[range.clone()].to_owned(), pair }
        }));
        swaps.sort_by_key(|swap| swap.range.start);
        self.text = dictionary::put(&self.text, &[], &places).0;
        self.swaps = swaps;
    }
}

/// 글에서 부호와 공백을 뺀 글자와 그 자리.
fn letters(text: &str) -> Vec<(usize, char)> {
    text.char_indices().filter(|(_, c)| c.is_alphanumeric()).collect()
}

/// 언어 모델에 한 번에 맡길 글.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub text: String,
    /// 마지막 구간의 번호.
    pub last: i32,
    /// 마지막 구간을 전사한 언어의 코드.
    pub language: Option<String>,
}

/// 마지막 문장과 그 앞의 글로 나눈다. 다듬은 글이면 다듬기 전의 글도 같은 문장으로 끝나야 나눌 수 있다.
fn halves(whole: &Waiting) -> Option<(Waiting, Waiting)> {
    let sentence = sentences(&whole.text).last()?;
    // "3.5"의 점에서 나누지 않는다.
    let parted = |front: &str, back: &str| {
        let ends = front.ends_with(['。', '？', '！'])
            || front.ends_with(char::is_whitespace)
            || back.starts_with(char::is_whitespace);
        ends && !front.trim().is_empty() && !back.trim().is_empty()
    };
    let front = |text: &str| {
        let front = text.trim_end().strip_suffix(sentence)?;
        parted(front, sentence).then(|| front.trim_end().to_owned())
    };
    let text = front(&whole.text)?;
    let (first, last) = match &whole.plain {
        None => (None, None),
        Some(plain) => match front(plain) {
            Some(first) => (Some(first), None),
            // 마지막 문장을 다듬었으면 그 앞이 그대로여야 한다.
            None => {
                let last = plain.strip_prefix(text.as_str()).filter(|last| parted(&text, last))?;
                (None, Some(last.trim().to_owned()))
            }
        },
    };
    let mut before = Waiting::new(whole.id, &text, Stage::Heard);
    before.plain = first.filter(|plain| *plain != text);
    let mut after = Waiting::new(whole.id, sentence, Stage::Heard);
    after.plain = last;
    (after.merged, after.language) = (whole.merged.clone(), whole.language.clone());
    Some((before, after))
}

impl Typing {
    /// `around`는 입력란에서 커서의 앞뒤에 있는 글, `first`는 이번 받아쓰기의 첫 구간이 받을 번호다.
    ///
    /// 앞의 받아쓰기에서 말한 구간이 뒤늦게 확정되어도 넣지 않는다. 다른 입력란에 말한 글일 수 있다.
    pub fn new(around: impl Into<Around>, field: Field, first: i32) -> Self {
        let around = around.into();
        let origin = Origin::of(&around);
        let Field { phrase, lines, style, drops_stop, marks, .. } = field;
        let lines = lines && !phrase;
        let given = around.before.encode_utf16().count();
        Self {
            around,
            origin,
            given,
            phrase,
            lines,
            style,
            drops_stop,
            marks,
            last: Some(first - 1),
            whole_from: Some(first),
            ..Self::default()
        }
    }

    /// 확정하기 전에 언어 모델로 다듬을지 정한다. 문장이 아닌 글을 적는 곳에서는 켜도 다듬지 않는다.
    ///
    /// 켜면 전사가 끝난 글도 밑줄 친 채로 남으므로, 일을 하나 마칠 때마다 [`tidying::Tidying::follow`]를 불러야 확정된다.
    pub fn tidy(self, tidies: bool) -> Self {
        Self { fresh: tidies && !self.phrase, own: tidies && !self.phrase, tidies, ..self }
    }

    /// 말하는 도중에 키보드만 닫혔다. 뒤에 오는 결과는 다듬지 않는다.
    fn shut(&mut self) {
        (self.fresh, self.tidies, self.halted, self.parted) = (false, false, false, true);
        self.whole_from = None;
        self.own = false;
        self.leave_doubled();
    }

    /// 말해서 넣었거나 보이는 글이 하나도 없는지 여부. 이때는 다시 열린 칸이 받아쓰던 칸인지 글로 가릴 수 없다.
    pub fn is_unseen(&self) -> bool {
        self.typed.is_empty() && self.composed.is_empty()
    }

    /// 다시 열린 칸이 받아쓰던 칸이 아니었다. 그 전에 열린 구간의 말은 앞의 칸에서 한 것이므로 넣지 않는다. `next`는 칸이 다시 열릴 때
    /// 다음에 열릴 구간의 번호였다.
    pub fn abandon(&mut self, next: i32) {
        self.whole_from = None;
        self.last = self.last.max(Some(next - 1));
        self.waiting.retain(|w| w.id.is_none_or(|id| id >= next));
    }

    /// 말해서 넣은 글도, 말하기 전에 커서 앞에 있던 글도 없는지 여부. 그러면 다른 빈 칸과 구별할 수 없다.
    pub fn is_blank(&self) -> bool {
        self.typed.is_empty() && self.composed.is_empty() && self.around.before.is_empty()
    }

    /// 문장 부호를 빼더라도 `words`에 든 부호는 그대로 둔다.
    pub fn spare(self, words: &[String]) -> Self {
        let marked = |word: &&String| self.marks.strip(word, &[]) != **word;
        let spared = words.iter().filter(marked).cloned().collect();
        Self { spared, ..self }
    }

    /// 앞의 받아쓰기에서 넣지 않은 끝 마침표를 이어받는다. `held`는 앞의 [`Self::held`]다.
    pub fn resume(self, held: Option<char>) -> Self {
        Self { held, ..self }
    }

    /// 커서 앞의 글이 `before`일 때, 이어서 말한 글의 앞에 넣을 마침표.
    ///
    /// 커서를 옮겼거나 글을 보내 비워졌으면 `None`이다. 그 자리에 넣으면 상관없는 글에 마침표가 찍힌다.
    pub fn held(&self, before: &str) -> Option<char> {
        let whole = before.encode_utf16().count() < BEFORE;
        let (before, known) = (one_break(before), one_break(&self.around.before));
        self.held.filter(|_| before.ends_with(&known) || !whole && known.ends_with(&before))
    }

    /// 넣지 않은 끝 마침표가 있는지 여부.
    pub fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// 다시 열린 칸의 커서 앞의 글 `before`만 보면 밑줄 친 글이 없어진 것 같은지 여부. 커서를 그 글의 앞으로 옮겼을 수도 있으므로, `true`면
    /// 커서 뒤의 글을 읽어 [`Self::is_apart`]로 가린다.
    pub fn seems_lost(&self, before: &str) -> bool {
        let shown = format!("{}{}", &*self.typed, self.composed);
        !self.typed.is_empty()
            && !self.composed.is_empty()
            && !is_after(before, &shown, self.origin)
            && is_after(before, &self.typed, self.origin)
    }

    /// 커서 뒤의 글 `after`가 밑줄 친 글로 시작하는지 여부. 없어진 것으로 보고 다시 넣으면 두 번 적힌다. `after`는 [`BEFORE`]까지 읽는다.
    ///
    /// 말하기 전부터 뒤에 있던 글도 우연히 같은 글자로 시작할 수 있으므로, 그 글까지 이어지는지 본다.
    pub fn is_apart(&self, after: &str) -> bool {
        if self.composed.is_empty() {
            return false;
        }
        let ahead = if self.around.unread { "" } else { self.around.after.as_str() };
        let expected = one_break(&format!("{}{ahead}", self.composed));
        // 이모지의 가운데에서 잘리면 하나 모자란다.
        let cut = after.encode_utf16().count() + 1 >= BEFORE;
        let after = one_break(after);
        after.starts_with(&expected) || cut && expected.starts_with(after.trim_end_matches('\u{fffd}'))
    }

    /// 앱이 받아쓰던 칸을 다시 열었다. [`Site::stays`]일 때만 부른다. `next`는 다음에 열릴 구간의 번호다.
    ///
    /// 값이 모두 같은 다른 칸일 수도 있다. 넣은 글이 커서 앞에 그대로 있지 않으면 그때까지 말하던 구간은 더 넣지 않고, 다음에 말하는
    /// 글부터 새 자리에 적는다. 넣은 글이 하나도 없으면 구별할 수 없으므로 말하던 글을 이어 넣는다.
    pub fn reopen(&mut self, field: Field, reading: Reading, next: i32) -> Vec<Edit> {
        (self.phrase, self.lines) = (field.phrase, field.lines && !field.phrase);
        (self.style, self.drops_stop, self.marks) = (field.style, field.drops_stop, field.marks);
        self.strange = false;
        // 글이 바뀔 때마다 다시 여는 앱에서는 짐작한 앞의 글을 바로잡기 전에 다시 열린다. 틀린 짐작으로 찾으면 말한 글을 찾지 못한다.
        // 말한 글이 읽은 글보다 길면 여기에서는 알 수 없으므로 나중에 길게 읽어 바로잡게 둔다.
        if let Reading::Text(before) = reading
            && self.restless
            && self.is_guessing()
            && ending(before, &format!("{}{}", &*self.typed, self.composed)).is_some()
        {
            self.learn(before);
        }
        let composed = self.composed.clone();
        let (typed, origin) = (self.typed.to_string(), self.origin);
        let shown = format!("{typed}{composed}");
        let edits = self.finish_hand();
        if let Reading::Text(before) = reading
            && let Some(edits) = self.trim_late(before)
        {
            return edits;
        }
        let reading = if reading == Reading::Emptied && shown.is_empty() { Reading::Text("") } else { reading };
        match reading {
            Reading::Untouched => edits,
            Reading::Failed if shown.is_empty() => edits,
            // 앱이 다시 답하면 글이 정확히 그대로 있는지 보고 앞의 것을 지운다. 그때까지 기억한다. 부르는 말을 바꾸던 중이면 뒤의 글이 기다리고
            // 있으므로 잊고 이어 간다.
            Reading::Failed if composed.is_empty() && self.is_doubled() && !self.halted => edits,
            // 같은 칸인지 알 수 없다. 말하던 글을 버리지 않고, 보이던 글이 그대로 있는 것으로 보고 이어 간다.
            Reading::Failed if composed.is_empty() => {
                // 넣지 않고 기다리는 말은 앱이 다시 답하면 넣는다.
                let (halted, waiting) = (self.halted, std::mem::take(&mut self.waiting));
                self.moved("");
                if halted {
                    (self.halted, self.waiting) = (halted, waiting);
                }
                edits
            }
            Reading::Failed => {
                self.loose = !self.composed.is_empty();
                vec![Edit::Settle]
            }
            Reading::Text(before) | Reading::Told(before) if shown.is_empty() => {
                // 앱이 넣은 목록의 뒤라는 것은 글만 읽어서는 알 수 없다. 글이 그대로면 잊지 않는다.
                let known = std::mem::take(&mut self.around);
                self.follow(before);
                // 이모지가 있으면 읽은 글이 아는 글보다 짧게 잘린다.
                let whole = before.encode_utf16().count() < BEFORE;
                let (now, was) = (one_break(&self.around.before), one_break(&known.before));
                if now == was || !whole && was.ends_with(&now) {
                    self.around.item = self.around.item.or(known.item);
                }
                edits
            }
            Reading::Told(before) if is_after(before, &shown, origin) => edits,
            // 글을 넣을 때마다 입력란을 다시 여는 앱이 있어, 여기에서 고치면 끝없이 되풀이된다. 말한 글이 바뀔 때 고친다.
            Reading::Text(before) if is_after(before, &shown, origin) => {
                if composed.is_empty() {
                    // 화면을 돌리는 사이에 없어진 글이 있으면 다시 넣는다. 없으면 할 일이 없다.
                    return edits;
                }
                self.loose = !self.composed.is_empty();
                vec![Edit::Settle]
            }
            // 앱이 다시 여는 사이에 보낸 글이 옛 입력란으로 가서 없어졌다. 말한 글이 바뀔 때 다시 넣는다.
            Reading::Text(before) | Reading::Told(before) if !typed.is_empty() && is_after(before, &typed, origin) => {
                self.composed.clear();
                self.loose = false;
                Vec::new()
            }
            Reading::Text(before) if !typed.is_empty() && !composed.is_empty() && before == composed => {
                // 앱이 글을 비우는 사이에 보낸 밑줄 친 글만 남았다. 앞 문장에 이어 붙인 마침표와 띄어쓰기는 다음 결과가 올 때 뗀다.
                self.follow("");
                self.loose = true;
                vec![Edit::Settle]
            }
            Reading::Emptied => {
                // 보이던 말은 보낸 글에 있다. 아직 보이지 않은 말은 빈 칸에 넣는다.
                self.last = self.last.max(self.last_shown());
                self.moved("");
                vec![Edit::Settle]
            }
            Reading::Text(before) | Reading::Told(before) | Reading::Apart(before) => {
                self.last = self.last.max(Some(next - 1));
                self.moved(before);
                // 다시 열리는 순간에 넣은 글이 옛 연결로 가서 없어졌으면, 그 전의 글이 밑줄 친 채 남아 있다. 두면 다음에 넣는 글이 덮는다.
                vec![Edit::Settle]
            }
        }
    }

    /// 앞서 넣은 글의 하나가 커서 앞에 있는지 여부. 넣은 글이 하나도 없으면, 웹페이지에서 옮겨 간 다른 빈 칸과 구별할 수 없다.
    fn is_partly_there(&self, before: &str) -> bool {
        let there = |text: &str| !text.is_empty() && is_after(before, text, self.origin);
        there(&self.typed) || self.earlier.iter().any(|(typed, composed)| there(&format!("{typed}{composed}")))
    }

    /// 화면을 돌린 뒤 앱이 새로 만든 칸을 다시 연 것으로 알렸다. `after`는 [`Self::rejoin`]과 같다.
    ///
    /// 앱이 화면을 늦게 만들면 그사이에 보낸 글은 옛 연결로 가서 없어진다. 넣은 글이 커서 앞에 없다고 버리기 전에, 그 앞까지 넣은 글이
    /// 있으면 이어 간다. 글이 바뀔 때마다 다시 여는 앱에서는 다시 넣으면 또 열려 뒤의 말을 잃을 수 있으므로 하지 않는다. 웹페이지는
    /// 옮겨 간 다른 칸도 같은 칸으로 알리고, 두 칸의 글이 우연히 같을 수 있어 하지 않는다. [`Field::waits`]와 같다.
    pub fn renew(&mut self, field: Field, reading: Reading, after: Option<&str>, next: i32) -> Vec<Edit> {
        if let Reading::Text(before) | Reading::Told(before) = reading
            && field.waits()
            && !self.restless
            && !self.is_untouched(before)
            && (self.is_partly_there(before) || self.is_as_turned(before, after))
            && let Some(edits) = self.rejoin(field, reading, after, next)
        {
            return edits;
        }
        (self.turned, self.strange) = (None, false);
        self.reopen(field, reading, next)
    }

    /// 화면을 돌린 뒤 앱이 새로 만든 칸을 열었다. [`Site`]의 값이 모두 같을 때만 부른다. 받아쓰던 칸이 아니면 `None`이다.
    ///
    /// 앱이 같은 칸이라고 알리지 않았으므로 [`Self::reopen`]과 달리, 넣은 글이 없으면 커서 앞이 받아쓰기 전과 같은지도 본다.
    ///
    /// 키보드만 닫혔다가 다시 열린 칸에도 부른다. 앱은 화면을 다시 만들지 않았으므로 글이 달라졌으면 사용자가 보내거나 고친 것이다. 없어진
    /// 글로 보고 다시 넣지 않는다.
    ///
    /// `after`는 커서 뒤의 글이고 [`BEFORE`]까지 읽는다. 읽지 못했으면 `None`이다. 말해서 넣은 글이 거기에 있으면 글이 없어진 것이 아니라
    /// 사용자가 커서를 그 앞으로 옮긴 것이다. 다시 넣으면 같은 글이 두 번 적힌다.
    pub fn rejoin(&mut self, field: Field, reading: Reading, after: Option<&str>, next: i32) -> Option<Vec<Edit>> {
        if std::mem::take(&mut self.strange)
            && !matches!(reading, Reading::Text(before) | Reading::Told(before) if self.is_partly_there(before))
        {
            return None;
        }
        let edits = self.find(field, reading, after, next);
        // 새 칸이 열렸으므로 돌리기 직전과는 한 번만 견준다.
        self.turned = None;
        edits
    }

    fn find(&mut self, field: Field, reading: Reading, after: Option<&str>, next: i32) -> Option<Vec<Edit>> {
        let (Reading::Text(before) | Reading::Told(before)) = reading else { return None };
        if std::mem::take(&mut self.parted) && !self.is_untouched(before) {
            return None;
        }
        // 줄마다 문단으로 나누는 웹의 편집기에서는 마지막 줄에만 밑줄을 둔다. 앱이 밑줄 친 글을 옮기지 않으면 그 앞의 줄들만 남는다.
        let (above, line) = self.composed.split_at(self.composed.rfind('\n').map_or(0, |at| at + 1));
        let there =
            after.is_some_and(|after| !after.is_empty() && (after.starts_with(line) || line.starts_with(after)));
        let gap = ending(before, above).filter(|gap| !there && !gap.is_empty());
        let Some(gap) = gap.map(str::to_owned) else {
            let edits = self.join(field, reading, after, next);
            return edits.or_else(|| self.put_again(field, before, after)).or_else(|| self.go_on_without(before));
        };
        let whole = before.encode_utf16().count() < BEFORE;
        let left = &before[..before.len() - gap.len()];
        // 남은 줄을 빼면 짧아져 글 전체를 읽은 것으로 보인다. 아는 글의 끝부분이면 아는 글로 이어 간다.
        let is_end = |known: &&String| !whole && one_break(known).ends_with(&one_break(left));
        let known = Some(&self.around.before).filter(is_end).cloned();
        let edits = self.join(field, Reading::Text(known.as_deref().unwrap_or(left)), after, next)?;
        Some([Edit::Remove(gap)].into_iter().chain(edits).collect())
    }

    /// 화면을 돌린 직후, 앱이 화면을 다시 만들기 전에 읽은 커서 앞의 글이 `before`다. 새로 만든 칸이 이 칸인지 [`Self::rejoin`]에서 견준다.
    ///
    /// `named`는 칸에 번호와 안내 글이 있는지 여부다. 빈 칸은 글로 가릴 수 없으므로 하나라도 없으면 견주지 않는다. 웹의 칸은 옮겨 간 다른
    /// 칸도 같은 칸으로 알리므로 견주지 않는다.
    ///
    /// 앱이 화면을 바로 닫아 읽지 못했으면 `before`는 `None`이다. 그때까지 알던 글로 대신한다. 커서를 옮기거나 글을 고쳤는데 아직 읽지
    /// 못했으면 부르지 않는다.
    pub fn turn(&mut self, field: Field, before: Option<&str>, named: bool) {
        let known = || (!self.around.unread).then(|| format!("{}{}", self.around.before, self.composed));
        let before = before.map(str::to_owned).or_else(known);
        // 커서가 말한 글의 뒤에 있지 않으면 새 칸의 어디에 이어 넣을지 알 수 없다.
        let shown = format!("{}{}", &*self.typed, self.composed);
        self.turned = before
            .filter(|before| field.waits() && (named || !before.is_empty()) && ending(before, &shown).is_some())
            .map(|before| Turned { before: one_break(&before), composed: self.composed.clone(), put: String::new() });
    }

    /// 화면을 돌린 뒤 열린 칸이 받아쓰던 칸이 아니다. 안내 글이 다르면 번호와 글이 같아도 다른 칸이다.
    ///
    /// 말한 글이 새 칸에 있으면 그 글로 가리지만, 없으면 [`Self::rejoin`]이 이어 가지 않는다.
    pub fn strange(&mut self) {
        (self.turned, self.strange) = (None, true);
    }

    /// 입력란이 커서를 알려 왔다. 화면을 돌린 뒤에 넣은 글이 있으면 옛 입력란이 그대로 있고 글도 거기에 들어간 것이므로, 다시 넣을 것이 없다.
    pub fn stand(&mut self) {
        let went_on = |turned: &Turned| !turned.put.is_empty() || turned.composed != self.composed;
        if self.turned.as_ref().is_some_and(went_on) {
            self.turned = None;
        }
    }

    /// 커서 앞뒤의 글이 화면을 돌리기 직전과 같은지 여부. 커서 앞이 비었으면 뒤도 비어 있어야 한다.
    fn is_as_turned(&self, before: &str, after: Option<&str>) -> bool {
        self.turned.as_ref().is_some_and(|turned| {
            // 아는 글이 읽는 길이보다 길 수 있다.
            let whole = before.encode_utf16().count() < BEFORE;
            let before = one_break(before);
            let same = turned.before == before || !whole && turned.before.ends_with(&before);
            same && (!before.is_empty() || after == Some(""))
        })
    }

    /// 화면을 돌린 뒤에 넣은 글이 옛 입력란으로 가서 모두 없어졌으면 새 칸에 다시 넣는다. 돌리기 직전과 글이 다르면 `None`이다.
    fn put_again(&mut self, field: Field, before: &str, after: Option<&str>) -> Option<Vec<Edit>> {
        self.is_as_turned(before, after).then_some(())?;
        self.adapt(field);
        let Turned { composed, put, .. } = self.turned.take()?;
        let left = &before[..before.len() - ending(before, &composed)?.len()];
        let whole = format!("{left}{put}");
        if let Some(typed) = ending(&whole, &self.typed) {
            // 옛 입력란이 답하지 않아 앞의 글을 짐작했거나, 글을 보낸 것을 모르고 넣었을 수 있다. 그대로 두면 다음에 돌릴 때 다른 칸으로 본다.
            self.origin = Origin::of(&whole[..whole.len() - typed.len()].into());
            self.read_ahead(whole.clone(), before);
        }
        Some(self.retake(composed, put))
    }

    /// 읽지 못한 채 확정한 글만 없고 그 앞의 글은 그대로인 칸이면, 보낸 것으로 보고 다시 넣지 않은 채 이어 간다.
    fn go_on_without(&mut self, before: &str) -> Option<Vec<Edit>> {
        let left =
            self.around.before.strip_suffix(&*self.typed).filter(|_| self.maybe_sent && !self.typed.is_empty())?;
        let whole = before.encode_utf16().count() < BEFORE;
        let (now, was) = (one_break(before), one_break(left));
        (now == was || !whole && was.ends_with(&now)).then(|| {
            self.leave(before);
            Vec::new()
        })
    }

    /// 새로 만든 칸에 맞춘다. 손으로 조합하던 글도 확정한다. 그 글은 [`Self::retake`]에서 함께 넣는다.
    ///
    /// 돌려주는 것은 그때 확정한 글이다. 손으로 친 글을 확정하면 `typed`가 비므로, 그 글은 여기에서만 알 수 있다.
    fn adapt(&mut self, field: Field) -> String {
        (self.phrase, self.lines) = (field.phrase, field.lines && !field.phrase);
        (self.style, self.drops_stop, self.marks) = (field.style, field.drops_stop, field.marks);
        self.loose = false;
        let edits = self.finish_hand();
        edits.iter().filter_map(|edit| if let Edit::Commit(text) = edit { Some(text.as_str()) } else { None }).collect()
    }

    /// 새 칸에 확정하지 않은 `composed`까지만 있다. 그 자리에 그 뒤로 확정한 글 `put`과 지금 보일 글을 넣는다.
    fn retake(&self, composed: String, put: String) -> Vec<Edit> {
        let edits = [Edit::Retake(composed), Edit::Commit(put), Edit::Compose(self.composed.clone())];
        let empty = |edit: &Edit| matches!(edit, Edit::Retake(text) | Edit::Commit(text) | Edit::Compose(text) if text.is_empty());
        edits.into_iter().filter(|edit| !empty(edit)).collect()
    }

    /// [`Self::rejoin`]에서 확정하지 않은 채 남은 줄을 뺀 글로 이어 간다.
    fn join(&mut self, field: Field, reading: Reading, after: Option<&str>, next: i32) -> Option<Vec<Edit>> {
        let (Reading::Text(before) | Reading::Told(before)) = reading else { return None };
        let known = &self.around.before;
        let whole = before.encode_utf16().count() < BEFORE;
        let (now, was) = (one_break(before), one_break(known));
        // 아는 글도 읽는 길이만큼만 안다. 앱이 확정하지 않은 글을 옮기지 않으면 그만큼 앞의 글이 더 읽힌다. 아는 글이 짧으면 우연히 같을 수 있다.
        let units = |text: &str| text.encode_utf16().count();
        let cut = units(known) + units(&self.composed) >= BEFORE && units(known) >= BEFORE / 2;
        let same = now == was || !whole && was.ends_with(&now) || cut && now.ends_with(&was);
        let kept = |text: &str| if text.is_empty() { same } else { is_after(before, text, self.origin) };
        let shown = format!("{}{}", &*self.typed, self.composed);
        if kept(&shown) {
            return Some(self.reopen(field, reading, next));
        }
        if !shown.is_empty() && ending(before, &shown).is_some() {
            // 글은 있지만 그 앞이 다르다. 없어진 글을 찾을 일이 아니다.
            return None;
        }
        // 새 칸의 커서 앞에 `there`까지만 있을 때, 그 뒤에 말한 글이 커서 뒤에 있는지 여부.
        let is_past = |there: &str| {
            let rest = shown.strip_prefix(there).filter(|rest| !rest.is_empty());
            rest.zip(after).is_some_and(|(rest, after)| {
                after.starts_with(rest) || after.encode_utf16().count() >= BEFORE && rest.starts_with(after)
            })
        };
        if !kept(&self.typed) {
            // 앱이 옛 화면의 글을 옮긴 뒤에 온 결과는 옛 화면에 들어갔다. 새 화면의 글을 지금까지 말한 글로 바꾼다.
            let (typed, composed) = self.earlier.iter().find(|(typed, composed)| {
                let text = format!("{typed}{composed}");
                !text.is_empty() && self.typed.starts_with(typed.as_str()) && is_after(before, &text, self.origin)
            })?;
            if is_past(&format!("{typed}{composed}")) {
                self.leave(before);
                return Some(Vec::new());
            }
            let (put, composed) = (self.typed[typed.len()..].to_owned(), composed.clone());
            let put = put + &self.adapt(field);
            return Some(self.retake(composed, put));
        }
        if is_past(&self.typed) {
            self.leave(before);
            return Some(Vec::new());
        }
        // 앱이 화면을 다시 만드는 사이에 보낸 글이 옛 입력란으로 가서 없어졌다. 말한 글이 바뀔 때 다시 넣는다.
        self.composed.clear();
        self.loose = false;
        Some(self.reopen(field, reading, next))
    }

    /// 사용자가 커서를 옮겼다. 보이던 글은 그대로 두고, 아직 글이 없는 구간은 새 자리에 넣는다.
    fn leave(&mut self, before: &str) {
        self.lose();
        self.moved(before);
    }

    /// 다른 일로 듣기 시작했다. 그 구간은 입력란에 넣지 않는다.
    pub fn end(&mut self) {
        self.last = Some(i32::MAX);
        (self.tidies, self.fresh, self.own) = (false, false, false);
    }

    /// [`Self::end`]를 불렀는지 여부. 그 뒤에 버리는 것은 이 글이 아니다.
    pub fn has_ended(&self) -> bool {
        self.last == Some(i32::MAX)
    }

    /// 고친 글 `text`에서 넣지 않을 문장 부호를 뺀 글과, 그 뒤에 넣지 않은 마침표.
    pub fn trimmed(&self, text: &str) -> (String, Option<char>) {
        let (text, held) = self.stopped(text);
        (self.marks.strip(text, &self.spared), held)
    }

    /// 고친 글 `text`에서 끝 마침표만 뺀 글과, 그 뒤에 넣지 않은 마침표.
    fn stopped<'a>(&self, text: &'a str) -> (&'a str, Option<char>) {
        let stop = final_stop(text).filter(|_| self.drops_stop && self.around.after.trim().is_empty());
        match stop {
            Some(stop) => (&text[..text.len() - stop.len_utf8()], (!hangs(text)).then_some(stop)),
            // 끝의 글이 없어졌으면 그 뒤에 넣지 않은 마침표도 없다.
            None => (text, self.left(text)),
        }
    }

    /// 고친 글 `text`를 그대로 넣었을 때, 그 뒤에 넣지 않은 마침표. 언어 모델의 글은 끝 마침표를 이미 가려 넣었다.
    pub fn left(&self, text: &str) -> Option<char> {
        self.held.filter(|_| !text.is_empty() && !text.ends_with(STOPS))
    }

    /// 넣지 않은 끝 마침표.
    pub fn unsaid(&self) -> Option<char> {
        self.held
    }

    /// 모델이 열리기 전에 한 말이 들어갈 자리를, 손으로 친 글의 앞에 잡아 둔다. 그 말의 구간은 모두 번호가 `next`보다 작다. 이미 잡아 두었으면
    /// 그대로 둔다.
    pub fn hold(&mut self, next: i32) {
        if self.holding().is_none() {
            self.holding = Some(next);
            self.waiting.push(Waiting::new(Some(next - 1), "", Stage::Open));
        }
    }

    /// [`Self::hold`]로 잡아 둔 자리에 들어갈 구간은 모두 이보다 번호가 작다. 잡아 둔 자리가 없으면 `None`이다.
    pub fn holding(&self) -> Option<i32> {
        self.holding.filter(|next| self.shows(next - 1))
    }

    /// 이 구간이 잡아 둔 자리에 들어가는지 여부. 그러면 뒤에서 조합하고 있는 글을 끊지 않아도 된다.
    pub fn is_held_for(&self, id: i32) -> bool {
        self.holding().is_some_and(|next| id < next)
    }

    /// 잡아 둔 자리에 더 들어갈 말이 없다. 그 뒤에서 기다리던 글을 넣는다.
    pub fn let_in(&mut self) -> Vec<Edit> {
        self.holding.take().map(|next| self.drop(next - 1)).unwrap_or_default()
    }

    /// 구간 `id`에 소리가 나기 시작했고, 아직 글은 없다. `composing`은 그때 손으로 조합하던 글이다. 그 뒤로 키를 눌렀으면 구간보다 먼저 친
    /// 글자가 아니다.
    pub fn open(&mut self, id: i32, composing: &str) {
        if self.opened.as_ref().is_none_or(|(last, _)| *last < id) {
            self.opened = Some((id, composing.to_owned()));
        }
    }

    /// 구간이 생겼거나 바뀌었다.
    pub fn update(&mut self, segment: &Segment) -> Vec<Edit> {
        if !self.expects(segment.id) {
            return Vec::new();
        }
        let unheard = matches!(segment.state, SegmentState::Empty | SegmentState::Failed);
        let text = if unheard { "" } else { segment.text.trim() };
        // 소리가 나면 글이 없는 구간이 먼저 열리고, 말이 아니면 그대로 없어진다. 그때마다 손으로 조합하던 글을 끊지 않는다.
        let silent = text.is_empty() && segment.state != SegmentState::Queued;
        if silent && !self.shows(segment.id) {
            return Vec::new();
        }
        let known = self.waiting.iter().position(|w| w.covers(segment.id));
        if known.is_some_and(|at| self.waiting[at].is_heard()) {
            // 전사가 끝난 글이다. 단어 타임스탬프와 화자가 붙을 때마다 다시 온다.
            return Vec::new();
        }
        if !segment.pending() {
            self.note_swaps(segment);
        }
        let stage = match segment.pending() {
            true => Stage::Open,
            false if self.keeps_for_tidying(known, text) => Stage::Heard,
            false => Stage::Done,
        };
        let mut waiting = Waiting::new(Some(segment.id), text, stage);
        waiting.listening = segment.state == SegmentState::Listening;
        waiting.language.clone_from(&segment.language);
        match known {
            Some(at) => self.waiting[at] = waiting,
            None => {
                // 말한 순서대로 둔다. 아직 글이 없는 구간은 손으로 조합하는 글을 끊지 않도록 그 앞에 둔다.
                let later = self.waiting.iter().position(|w| w.id.is_some_and(|id| id > segment.id));
                let composing = self.waiting.last().is_some_and(|last| last.id.is_none() && !last.is_done());
                let end = self.waiting.len();
                let at = later.unwrap_or(if composing && text.is_empty() { end - 1 } else { end });
                if at == end {
                    // 조합하던 글을 그대로 두면 뒤에 말한 글이 확정되지 못한다.
                    self.waiting.iter_mut().filter(|w| w.id.is_none()).for_each(|w| w.stage = Stage::Done);
                }
                let opened = self.opened.as_ref().filter(|(id, _)| *id == segment.id);
                let typed_first = |hand: &Waiting| opened.is_none_or(|(_, composing)| *composing == hand.text);
                if let Some(hand) =
                    self.waiting.get_mut(at).filter(|w| at + 1 == end && w.id.is_none() && typed_first(w))
                {
                    // 이 구간이 열리기 전부터 조합하던 글이다. 글자를 더 치면 새로 적으므로 이 표시도 없어진다.
                    hand.leads.get_or_insert(segment.id);
                }
                self.waiting.insert(at, waiting);
            }
        }
        if self.waiting.iter().any(Waiting::is_heard) {
            // 말이 아니었던 구간이 사이에 남으면 앞뒤의 글을 함께 다듬지 못한다.
            self.waiting.retain(|w| !(w.is_done() && w.id.is_some() && w.text.is_empty()));
        }
        let edits = self.flush();
        self.part(edits)
    }

    /// 글이 없던 구간 `id`에 글이 왔을 때, 그 구간이 열리기 전에 다 친 글자를 그 앞으로 옮기고 조합을 끝낸다. 옮겼으면 `true`이고, 자판의
    /// 조합도 끝내야 한다.
    ///
    /// 키를 누르는 소리에도 구간이 열리므로 조합하는 글을 끊지 않고 구간의 자리를 그 앞에 잡아 둔다. 그 뒤로 키를 더 누르지 않았으면 다 친
    /// 글자이므로 말한 글보다 앞에 있어야 한다.
    pub fn put_hand_first(&mut self, id: i32) -> bool {
        let Some(first) = self.waiting.last().and_then(|last| last.leads).filter(|first| *first <= id) else {
            return false;
        };
        let Some(at) = self.waiting.iter().position(|w| w.id.is_some_and(|id| id >= first)) else { return false };
        let Some(mut hand) = self.waiting.pop() else { return false };
        (hand.stage, hand.leads) = (Stage::Done, None);
        self.waiting.insert(at, hand);
        true
    }

    /// 이 구간 전체가 등록한 글을 부르는 말이다. 앞의 글을 모두 확정하고 이 말만 따로 넣는다. [`Self::insertion`]으로 등록한 글로 바꾼 뒤
    /// [`Self::go_on`]을 부른다.
    ///
    /// 앞의 구간을 아직 전사하고 있거나, 이미 받은 구간이거나, 앞에 부른 글을 아직 넣고 있으면 `None`이고, 아무것도 바뀌지 않는다. 그때는 [`Self::update`]를 부른다.
    pub fn call(&mut self, segment: &Segment) -> Option<Vec<Edit>> {
        let text = segment.text.trim();
        let known = self.waiting.iter().position(|w| w.covers(segment.id));
        let at = known
            .or_else(|| self.waiting.iter().position(|w| w.id.is_some_and(|id| id > segment.id)))
            .unwrap_or(self.waiting.len());
        let open = self.waiting[..at].iter().any(|w| w.id.is_some() && w.stage == Stage::Open);
        let taken = known.is_some_and(|at| self.waiting[at].stage != Stage::Open);
        if !self.expects(segment.id) || text.is_empty() || open || taken || self.halted {
            return None;
        }
        let later = self.waiting.split_off(at + usize::from(known.is_some()));
        self.waiting.truncate(at);
        self.waiting.iter_mut().for_each(|w| w.stage = Stage::Done);
        let mut called = Waiting::new(Some(segment.id), text, Stage::Done);
        called.language.clone_from(&segment.language);
        called.calls = true;
        self.waiting.push(called);
        let edits = self.flush();
        let edits = self.part(edits);
        (self.waiting, self.halted) = (later, true);
        Some(edits)
    }

    /// 방금 [`Self::call`]로 넣은 말을 등록한 글 `text`로 바꾸는 방법. 다른 글이 이어졌거나 넣은 말이 없으면 `None`이다.
    ///
    /// 앞뒤의 글과 띄운 것은 그대로 둔다. `breaks`가 `false`면 줄바꿈을 띄어쓰기로 바꾼다.
    pub fn insertion(&self, text: &str, breaks: bool) -> Option<Swap> {
        let spoken = self.typed.trim();
        if spoken.is_empty() || !self.composed.is_empty() {
            return None;
        }
        let lead = &self.typed[..Self::lead(&self.typed)];
        let trail = &self.typed[self.typed.trim_end().len()..];
        let text = without_edge_lines(text);
        let flat = || text.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ");
        let text = if breaks { text.replace("\r\n", "\n") } else { flat() };
        let to = format!("{lead}{text}{trail}");
        (!text.trim().is_empty()).then(|| Swap {
            place: Place::Behind,
            from: self.typed.to_string(),
            to,
            end: None,
            before: None,
        })
    }

    /// 부르는 말을 등록한 글로 바꿨다. `text`는 앞뒤와 띄운 것까지 다시 읽은 글이다.
    ///
    /// 뒤에 말한 글과 함께 정리하지 않고, 목록이어도 뒤에 말한 글을 그 항목으로 보지 않는다. 되돌리면 말한 글이 된다.
    pub fn inserted(&mut self, text: &str) {
        self.retell(text, None);
        self.around.item = None;
        self.sealed = Some(std::mem::take(&mut self.fresh));
        self.whole_from = None;
        self.own = false;
    }

    /// 정리한 글이 들어갔는지 확인할 때까지, 이어 말한 글을 넣지 않고 기다린다. 앱이 입력란을 다시 여는 사이에 넣은 글은 없어진다.
    pub fn hold_on(&mut self) {
        self.halted = true;
    }

    /// 더 기다리지 않는다. 기다리던 글을 [`Self::go_on`]으로 넣기 전에, 그사이에 칸을 비웠거나 커서를 옮겼는지 볼 수 있다.
    pub fn let_go(&mut self) {
        self.halted = false;
    }

    /// 등록한 글로 바꾸었거나 그만두었으므로, 그동안 기다리던 글을 넣는다.
    pub fn go_on(&mut self) -> Vec<Edit> {
        self.halted = false;
        let edits = self.flush();
        self.part(edits)
    }

    /// 확정하지 않은 글이 손으로 조합하는 글자뿐인지 여부. 글이 없는 구간이 함께 기다려도 참이다.
    ///
    /// 그 구간이 글 없이 끝나면 자판이 다음 글자를 입력란에 바로 보내므로, 이 글자에는 밑줄이 있어야 한다.
    pub fn shows_only_hand(&self) -> bool {
        let mut shown = self.waiting.iter().filter(|w| !w.text.is_empty());
        shown.next().is_some_and(|first| first.id.is_none() && !first.is_done()) && shown.next().is_none()
    }

    /// 손으로 친 글이, 등록한 글로 바꾸기를 기다리느라 입력란에서 빠져 있는지 여부.
    pub fn withholds(&self) -> bool {
        self.halted && self.waiting.iter().any(|w| w.id.is_none() && !w.text.is_empty())
    }

    /// 앱이 답하지 않아 등록한 글로 바꾸지 못했을 때, 뒤에 친 글자를 더 빼 두지 말아야 하는지 여부. 빼 둔 채로 보내면 그 글자가 빠진다.
    ///
    /// 글이 바뀔 때마다 입력란을 다시 여는 앱에서는 읽지 못하면 지우지도 못해 친 글자가 그대로 남아 있다. 다시 넣으면 두 번 적힌다.
    pub fn is_kept_out(&self) -> bool {
        self.withholds() && !self.restless
    }

    /// 앱이 답하지 않아, 빼려던 글자 `text`가 확정한 글의 뒤에 그대로 남았다. 이미 보이는 것으로 알아야 [`Self::go_on`]에서 다시 넣지 않는다.
    pub fn stays_shown(&mut self, text: &str) {
        if self.withholds() && self.composed.is_empty() {
            text.clone_into(&mut self.composed);
            self.loose = true;
        }
    }

    /// 여기부터 새 글로 본다. 앞에 넣은 글은 더 되돌리거나 정리하지 않는다.
    fn begin(&mut self) {
        if let Some(fresh) = self.sealed.take() {
            self.fresh = fresh;
        }
        self.typed.clear();
        // 마지막 구간의 글은 이 뒤에 넣는다.
        let last = self.last;
        self.spoken.retain(|spoken| last.is_none_or(|last| spoken.id >= last));
        self.earlier.clear();
        (self.kept, self.maybe_sent) = (None, false);
        self.origin = Origin::of(&self.around);
    }

    /// 이 구간의 전사가 끝나 정리를 기다리는지 여부. 단어 타임스탬프와 화자가 붙을 때마다 알림이 다시 온다.
    pub fn has_heard(&self, id: i32) -> bool {
        self.waiting.iter().any(|w| w.is_heard() && w.covers(id))
    }

    /// 이 구간의 글을 이미 받아 보여 주고 있는지 여부.
    pub fn shows(&self, id: i32) -> bool {
        self.waiting.iter().any(|w| w.covers(id))
    }

    /// 여기에 말한 글을 언어 모델로 다듬을 수 있는지 여부. 커서 뒤에 같은 줄의 글이 있으면 문장의 일부만 말한 것이므로 다듬지 않는다.
    pub fn can_tidy(&self) -> bool {
        self.tidies && !self.phrase && self.ends_line()
    }

    /// 커서 뒤의 같은 줄에 글이 없는지 여부.
    fn ends_line(&self) -> bool {
        self.around.after.split('\n').next().unwrap_or_default().trim().is_empty()
    }

    /// 방금 전사한 글 `text`를 확정하지 않고 다듬기를 기다릴지 여부. `known`은 이 구간의 자리다.
    ///
    /// 뒤에 손으로 친 글이 있으면 사용자가 이미 이어 적은 것이다.
    fn keeps_for_tidying(&self, known: Option<usize>, text: &str) -> bool {
        let typed_after = known.is_some_and(|at| self.waiting[at..].iter().any(|w| w.id.is_none()));
        self.can_tidy() && !text.is_empty() && !typed_after
    }

    /// 다듬기를 기다리는, 맨 앞부터 이어진 구간의 수.
    fn heard(&self) -> usize {
        self.waiting.iter().take_while(|w| w.is_heard()).count()
    }

    /// 한 번에 다듬을 글. 다듬기를 기다리는 구간을 끝 마침표까지 붙여 이은 것이다. 없으면 `None`이다.
    pub fn bundle(&self) -> Option<Bundle> {
        self.bundle_of(self.heard())
    }

    /// `last`번 구간까지의 묶음. 그 구간이 다듬기를 기다리지 않으면 `None`이다.
    pub fn bundle_until(&self, last: i32) -> Option<Bundle> {
        self.waiting[..self.heard()].iter().rposition(|w| w.id == Some(last)).and_then(|at| self.bundle_of(at + 1))
    }

    fn bundle_of(&self, count: usize) -> Option<Bundle> {
        let last = self.waiting[..count].last()?;
        Some(Bundle { text: self.joined(0..count, false), last: last.id?, language: last.language.clone() })
    }

    /// 묶음에서 값만 다시 말해 고친 곳을 규칙으로 고친 글. 고칠 것이 없으면 `None`이다.
    ///
    /// 끊긴 말의 뒤에는 마침표를 넣지 않는데, 마침표가 없으면 끊어 말한 것인지 규칙이 알 수 없다. 그 자리에 넣어 보고, 거기에서 고친 것이
    /// 아니면 도로 뺀다.
    pub fn mended(&self) -> Option<String> {
        let pieces: Vec<String> = (0..self.heard()).map(|at| self.joined(at..at + 1, false)).collect();
        let bare = self.bundle()?.text;
        let mut mended = polish::mend(&pieces.join(" "))?;
        for pair in pieces.windows(2) {
            let next = pair[1].split_whitespace().next().unwrap_or_default();
            let open = format!("{} {next}", pair[0].trim_end_matches(['.', '。']));
            if bare.contains(&open) {
                mended = mended.replacen(&format!("{} {next}", pair[0]), &open, 1);
            }
        }
        (mended != bare).then_some(mended)
    }

    /// 앞에 있는 목록의 다음 항목을 적고 있는지 여부.
    pub fn continues_list(&self) -> bool {
        self.lines && self.around.last_item().is_some() && self.bundle().is_none_or(|bundle| is_item(&bundle.text))
    }

    /// 기다리는 글의 이 범위를 끝 마침표까지 붙여 이은 것.
    fn joined(&self, range: Range<usize>, plain: bool) -> String {
        let texts = self.fitted(plain);
        let held = if range.start == 0 { self.end_of(plain).1 } else { texts[range.start - 1].held };
        let stop = texts[range.end - 1].stop;
        let text: String = texts[range].iter().map(|fitted| fitted.marked.as_str()).collect();
        // 앞의 글에서 넣지 않은 마침표와, 앞의 글과 띄운 것은 이 글이 아니다.
        let text = held.and_then(|held| text.strip_prefix(held)).unwrap_or(&text).trim();
        format!("{text}{}", stop.map(String::from).unwrap_or_default())
    }

    /// 다듬기를 기다리는 글을 `last`번 구간까지 다듬은 글 `text`로 바꾼다. 아직 확정하지 않는다.
    pub fn replace(&mut self, last: i32, text: &str) -> Vec<Edit> {
        let at = self.waiting[..self.heard()].iter().rposition(|w| w.id == Some(last));
        let Some(at) = at.filter(|_| !text.trim().is_empty()) else { return Vec::new() };
        // 앞의 구간이 그대로면 합치지 않는다. 그래야 그 구간부터 확정할 수 있다.
        let (mut from, mut rest) = (0, text.trim());
        while from < at
            && let Some(next) = rest.strip_prefix(self.waiting[from].text.as_str())
            && next.starts_with(char::is_whitespace)
        {
            (from, rest) = (from + 1, next.trim_start());
        }
        let plain = self.joined(from..at + 1, true);
        let mut whole = Waiting::new(Some(last), rest, Stage::Heard);
        for w in self.waiting.drain(from..=at) {
            whole.merged.extend(w.merged);
            whole.merged.extend(w.id.filter(|id| *id != last));
            whole.language = w.language;
        }
        whole.plain = Some(plain).filter(|plain| *plain != whole.text);
        self.waiting.insert(from, whole);
        self.flush()
    }

    /// 다듬기를 기다리는 글을 보이는 대로 확정한다.
    pub fn confirm(&mut self) -> Vec<Edit> {
        self.confirm_first(self.waiting.len())
    }

    /// [`Pen::let_be`](pen::Pen::let_be)로 확정한 뒤의 모습과 할 일. 밑줄만 없애면 되는 때가 아니면 `None`이다.
    fn let_be(&self) -> Option<(Self, Vec<Edit>)> {
        if self.is_doubled() {
            // 앞의 것을 지울 때까지 두 번 적힌 글을 기억해야 한다.
            return None;
        }
        let mut settled = self.clone();
        let edits = settled.confirm();
        settled.maybe_sent = true;
        (edits == [Edit::Settle] && settled.composed.is_empty()).then_some((settled, edits))
    }

    fn confirm_first(&mut self, count: usize) -> Vec<Edit> {
        let heard = self.waiting.iter_mut().take(count).filter(|w| w.is_heard());
        if heard.map(|w| w.stage = Stage::Done).count() == 0 {
            return Vec::new();
        }
        let shown = self.composed.clone();
        let edits = self.flush();
        let edits = self.part(edits);
        let texts: Option<String> =
            edits.iter().map(|edit| if let Edit::Commit(text) = edit { Some(text.as_str()) } else { None }).collect();
        // 글이 그대로면 밑줄만 없앤다. 글을 다시 넣으면, 앱이 보내고 비운 칸에 보낸 글이 다시 나타날 수 있다.
        if !edits.is_empty() && texts.is_some_and(|texts| texts == shown) { vec![Edit::Settle] } else { edits }
    }

    /// 다듬기를 기다리는 글이 `longest`자를 넘으면 마지막 구간만 남기고 확정한다. 그 구간만으로 넘으면 마지막 문장만 남긴다.
    pub fn shorten(&mut self, longest: usize) -> Vec<Edit> {
        let is_long = |text: &str| text.chars().count() > longest;
        let Some(bundle) = self.bundle().filter(|bundle| is_long(&bundle.text)) else { return Vec::new() };
        let count = self.heard();
        if is_long(&self.waiting[count - 1].text) {
            self.keep_last_sentence(bundle.last)
        } else {
            self.confirm_first(count - 1)
        }
    }

    /// `last`번 구간까지의 묶음에서 마지막 문장만 남기고 확정한다. 이어서 고쳐 말하면 바뀌는 것은 거의 그 문장이다.
    pub fn keep_last_sentence(&mut self, last: i32) -> Vec<Edit> {
        let at = self.waiting[..self.heard()].iter().rposition(|w| w.id == Some(last));
        let Some(at) = at else { return Vec::new() };
        let Some((front, back)) = halves(&self.waiting[at]) else { return self.confirm_first(at) };
        let shown = |typing: &Self| typing.fitted(false).into_iter().map(|fitted| fitted.text).collect::<String>();
        let before = shown(self);
        let whole = std::mem::replace(&mut self.waiting[at], back);
        self.waiting.insert(at, front);
        if shown(self) == before {
            return self.confirm_first(at + 1);
        }
        // 나누면 줄바꿈이나 띄어쓰기가 달라진다.
        self.waiting.remove(at);
        self.waiting[at] = whole;
        self.confirm_first(at)
    }

    /// 글이 보이지만 전사가 끝나지 않은 구간이 있는지 여부.
    pub fn is_hearing(&self) -> bool {
        self.waiting.iter().any(|w| w.id.is_some() && w.stage == Stage::Open && !w.text.is_empty())
    }

    /// 전사를 기다리지만 아직 글이 없는 구간이 있는지 여부.
    pub fn is_unheard(&self) -> bool {
        self.waiting.iter().any(|w| w.id.is_some() && w.stage == Stage::Open && w.text.is_empty())
    }

    /// 말이 끝난 구간의 번호.
    fn closed(&self) -> impl Iterator<Item = i32> {
        self.waiting.iter().filter(|w| !w.listening).filter_map(|w| w.id)
    }

    /// 앱이 글은 두고 밑줄만 없앴다. 밑줄 친 글을 바꾸는 대신, 그 글을 지우고 넣는다.
    ///
    /// 앞서 확정한 글의 알림이 늦게 온 것일 수 있으므로 알림을 받을 때가 아니라 글을 쓰기 직전에 부른다.
    pub fn loosen(&mut self) {
        self.loose |= !self.composed.is_empty();
    }

    /// 밑줄 친 글이었던 `text`를 지우지 못한 채 그 뒤에 새 글을 넣었다. `committed`는 그중 확정한 글이다. 말해서 넣은 글로 알아야
    /// 같은 칸인지 알아보고, 지울 때 함께 지운다.
    pub fn left_behind(&mut self, text: &str, committed: &str) {
        self.behind = true;
        // 새 글은 이 글이 없는 것으로 보고 띄어 썼으므로 `around`에는 더하지 않는다.
        // 손으로 친 글이 사이에 들어갔으면 `text`는 말해서 넣은 글에 이어져 있지 않다.
        if self.typed.ends_with(committed) {
            self.typed.insert(text, committed);
            if self.restless {
                self.leave_doubled();
            }
        }
    }

    /// 앱이 답하지 않아, 말한 글의 앞에 있는 글을 짐작하고 있는지 여부.
    ///
    /// 두 번 적힌 글이 있으면 앞의 것이 곧 지워지므로, 그 뒤에 바로잡는다.
    pub fn is_guessing(&self) -> bool {
        self.around.unread
            && !self.around.settled
            && !self.is_doubled()
            && !(self.typed.is_empty() && self.composed.is_empty())
    }

    /// 짐작했던 앞의 글을 바로잡는다. `before`는 말한 글보다 [`BEFORE`]만큼 길게 읽은, 커서 앞의 글이다.
    ///
    /// 짐작이 틀린 채로 화면을 돌리면 다른 칸으로 보고 말한 글을 버린다. 말한 글이 커서 앞에 그대로 있지 않으면 알 수 없으므로 그만둔다.
    pub fn learn(&mut self, before: &str) {
        let shown = format!("{}{}", &*self.typed, self.composed);
        let Some(there) = ending(before, &shown) else { return self.guess() };
        let rest = &before[..before.len() - there.len()];
        self.origin = Origin::of(&rest.into());
        let guessed = self.around.clone();
        self.read_ahead(format!("{rest}{}", &*self.typed), before);
        // 이미 넣은 글의 띄어쓰기가 달라지면 입력란의 글과 어긋난다. 그대로 다시 열리면 찾지 못해 버리므로 바로 앞의 글자만 바로잡는다.
        if self.fitted(false).iter().map(|fitted| fitted.text.as_str()).collect::<String>() != self.composed {
            self.around = guessed;
            self.guess();
        }
    }

    /// 짐작하던 앞의 글을 `ahead`로 바로잡는다. `before`는 그것을 알려고 읽은, 말한 글까지 든 글이다.
    fn read_ahead(&mut self, ahead: String, before: &str) {
        self.given = before.encode_utf16().count();
        self.around.learn(ahead);
    }

    /// 화면을 돌리기 전에 같은 입력란에서 읽은 커서 앞의 글 `before`로, 일부만 아는 앞의 글을 채운다.
    ///
    /// 말한 글에 글자를 이어 치면 말해서 넣은 글이 남지 않아 앞의 글로 같은 칸인지 본다. 일부만 알면 다른 칸으로 보고 듣기를 멈춘다. 앞의
    /// 글자 하나만 알면 우연히 같을 수 있어 채우지 않는다.
    pub fn recall(&mut self, before: &str) {
        let known = &self.around.before;
        let alone = self.typed.is_empty() && self.composed.is_empty();
        if alone && self.around.unread && known.chars().nth(1).is_some() && ending(before, known).is_some() {
            self.read_ahead(before.to_owned(), before);
        }
    }

    /// 짐작한 대로 둔다.
    pub fn guess(&mut self) {
        self.around.settled = true;
    }

    /// 지우지 못해 두 번 적힌 글이 있는지 여부.
    pub fn is_doubled(&self) -> bool {
        self.typed.is_doubled()
    }

    /// 두 번 적힌 글에서 앞의 것을 지우는 방법. `before`는 말한 글보다 길게 읽은, 커서 앞의 글이다. 말한 글이 커서 앞에 정확히 그대로 있지 않으면 `None`이고, 그대로
    /// 둔다.
    ///
    /// 아직 확정하지 않은 글도 함께 본다. 있으면 밑줄을 풀고 [`Self::loosen`]을 부른 다음 지운다.
    pub fn undoubling(&mut self, before: &str) -> Option<Swap> {
        if !self.is_doubled() {
            return None;
        }
        let Some(there) = ending(before, &format!("{}{}", &*self.typed, self.composed)) else {
            // 지웠지만 앱이 답하지 않아 확인하지 못했을 수 있다. 그 앞의 글자까지 같아야 지운 것이다.
            if is_after(before, &format!("{}{}", self.typed.single(), self.composed), self.origin) {
                self.undoubled();
            } else {
                self.leave_doubled();
            }
            return None;
        };
        // 답하지 않는 동안에는 바로 앞의 글자를 짐작했다. 틀린 채로 두면 지운 뒤 다시 열린 입력란을 다른 칸으로 본다.
        self.origin = Origin::of(&before[..before.len() - there.len()].into());
        // 앞에 있는 글은 건드리지 않는다. 줄바꿈의 수가 아는 것과 다를 수 있어, 읽은 글에서 도려낸다.
        let (tail, drops) = self.typed.doubled_tail();
        let from = ending(before, &format!("{tail}{}", self.composed))?;
        let to = said::cut(from, &format!("{tail}{}", self.composed), &drops);
        Some(Swap { place: Place::Behind, from: from.to_owned(), to, end: None, before: None })
    }

    /// 앞의 것을 지웠다. `around`에는 처음부터 넣지 않았다.
    pub fn undoubled(&mut self) {
        self.typed.mend();
    }

    /// 화면을 돌리지 않았는데 앱이 받아쓰던 칸을 다시 열었다. 글이 바뀔 때마다 다시 여는 앱이면 앞의 글을 지울 때 또 다시 열리고, 그사이에 오는
    /// 말을 잃을 수 있다. 그래서 두 번 적힌 채로 둔다.
    pub fn restless(&mut self) {
        self.restless = true;
        self.leave_doubled();
    }

    /// 커서 앞의 글을 `asked`까지 읽은 `before`의 끝에 보이는 글이 있고, 그 앞도 말하기 시작한 자리의 글인지 여부.
    ///
    /// 밑줄이 풀리면 글만 보고 자리를 정하므로, 커서를 같은 낱말의 뒤로 옮긴 것과 구별하려면 그 앞도 봐야 한다. 앞의 글을 모르면 보이는 글만
    /// 본다.
    pub fn is_here(&self, before: &str, asked: usize) -> bool {
        let Some(there) = ending(before, &self.composed) else { return false };
        if !self.loose || self.around.unread || self.behind {
            return true;
        }
        // 앱이 띄어쓰기나 부호, 대소문자를 바꿔 보여 줄 수 있으므로 글자만 견준다.
        let letters = |text: &str| -> String {
            text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
        };
        let near = &before[..before.len() - there.len()];
        let (rest, ahead) = (letters(near), letters(&self.around.before));
        if rest.len() >= ahead.len() {
            // 말하기 시작할 때 앞의 글을 모두 읽었으면 그보다 많을 수 없다. 전에는 짧게 주던 앱이 더 길게 준 것일 수 있지만, 아는 글로 시작하기도 하면
            // 커서를 뒤에 있는 같은 글로 옮긴 것이다.
            let longer = ahead.chars().nth(1).is_some() && !rest.starts_with(&ahead);
            let known = rest.len() == ahead.len() || self.given >= BEFORE || longer;
            return rest.ends_with(&ahead) && known;
        }
        // 앱이 글을 짧게 주면 그 끝만 견준다. 앞의 글이 하나도 없으면 커서가 맨 앞으로 간 것과 구별해야 하므로 전에 준 길이와 견준다.
        let cut = before.encode_utf16().count() >= asked.min(self.given);
        // 짧게 준 글이 부호뿐이면 그 부호까지 그대로인지 본다.
        let joins = !rest.is_empty() || !near.is_empty() && self.around.before.ends_with(near);
        ahead.ends_with(&rest) && (cut || joins)
    }

    /// 글이 바뀔 때마다 입력란을 다시 여는 앱인지 여부.
    pub fn is_restless(&self) -> bool {
        self.restless
    }

    /// 두 번 적힌 채로 둔다.
    pub fn leave_doubled(&mut self) {
        self.typed.leave_doubled();
    }

    /// 언어 모델이 바꾼 글을 다듬기 전의 글로 되돌리는 방법. 바꾼 것이 없으면 `None`이다.
    ///
    /// 입력란의 글을 바꾼 뒤에는 `rewrite(&swap.to, self.left(&swap.to))`를 부른다.
    pub fn untidy(&self) -> Option<Swap> {
        let to = self.as_heard();
        let changed = to != *self.typed && self.waiting.is_empty();
        changed.then(|| Swap { place: Place::Behind, from: self.typed.to_string(), to, end: None, before: None })
    }

    /// 글이 보이고 있는 마지막 구간.
    fn last_shown(&self) -> Option<i32> {
        self.waiting.iter().filter(|w| !w.text.is_empty()).filter_map(|w| w.id).max()
    }

    /// 번호가 `next`보다 작은 구간 가운데 전사가 끝나지 않은 것이 있는지 여부. 언어 모델이 다듬는 중인 글은 세지 않는다.
    pub fn is_open_before(&self, next: i32) -> bool {
        self.waiting.iter().any(|w| w.stage == Stage::Open && w.id.is_some_and(|id| id < next))
    }

    /// 이 구간의 글을 아직 다 넣지 않았는지 여부. 확정한 뒤에도 단어 타임스탬프와 화자가 붙을 때마다 알림이 온다.
    pub fn expects(&self, id: i32) -> bool {
        self.last.is_none_or(|last| id > last)
    }

    /// 다시 열린 칸을 받아쓰던 칸으로 보지 않아, 번호가 `next`보다 작은 구간을 더 넣지 않기로 했는지 여부. `was`는 다시 열리기 전의 것이다.
    pub fn gave_up(&self, was: &Self, next: i32) -> bool {
        was.expects(next - 1) && !self.expects(next - 1)
    }

    /// 말소리가 아니어서 구간이 없어졌다.
    pub fn drop(&mut self, id: i32) -> Vec<Edit> {
        self.waiting.retain(|w| w.id != Some(id) || !w.merged.is_empty());
        let edits = self.flush();
        self.part(edits)
    }

    /// 손으로 친 이 글을 [`Self::hand`]로 넣어야 하는지 여부. 아니면 입력란에 바로 넣고 [`Self::moved`]를 부른다.
    pub fn takes(&self, text: &str) -> bool {
        // 말한 글이 아직 없으면 부호는 손으로 적던 글의 것이다. 뒤의 글과 띄우지 않는다.
        self.speaks() || is_mark(text) && !self.typed.is_empty()
    }

    /// 손으로 글을 쳤다. `done`이 아니면 조합 중인 글이고, 다음에 친 글로 바뀐다.
    pub fn hand(&mut self, text: &str, done: bool) -> Vec<Edit> {
        // 손을 댔으므로 앞의 글은 더 다듬지 않는다.
        (self.fresh, self.own, self.halted, self.whole_from) = (false, false, false, None);
        // 아직 넣은 글이 없으면 말하기 시작한 뒤에 커서를 옮겼을 수 있다. 앞의 글을 안다고 볼 수 없다.
        self.behind |= self.typed.is_empty() && self.composed.is_empty();
        let mut edits = self.confirm();
        // 등록한 글의 끝은 모델이 적은 것이 아니므로 고치지 않는다.
        let sealed = self.sealed.as_mut().map(|fresh| *fresh = false).is_some();
        let first = self.waiting.iter().all(|w| w.text.is_empty());
        let mut left_out = String::new();
        // 말한 글은 앞뒤의 공백 없이 오므로 끝의 공백은 뒤의 글과 띄운 것이다. 문장 부호를 넣은 뒤에 다시 띄운다.
        if first && !sealed && is_mark(text) && self.typed.ends_with(' ') && self.around.before.ends_with(' ') {
            self.typed.pop();
            left_out.extend(self.around.before.pop());
        }
        let stop = self.typed.chars().last().filter(|last| matches!(last, '.' | '。'));
        if let Some(stop) = stop.filter(|_| first && !sealed && is_mark(text) && text != ".")
            && self.around.before.ends_with(stop)
        {
            self.typed.pop();
            self.around.before.pop();
            left_out.insert(0, stop);
        }
        if !left_out.is_empty() {
            edits.push(Edit::Remove(left_out));
        }
        self.waiting.pop_if(|last| last.id.is_none() && !last.is_done());
        if !text.is_empty() {
            self.waiting.push(Waiting::hand(text, done));
        }
        edits.extend(self.flush());
        self.part(edits)
    }

    /// 기다리는 글이 없고 말한 글이 커서 뒤의 글과 붙어 있으면 띄운다.
    ///
    /// 뒤에 기다리는 글이 있을 때 넣은 글은 뒤를 띄우지 않는데, 그 글이 간투어여서 없어질 수 있다.
    fn part(&mut self, mut edits: Vec<Edit>) -> Vec<Edit> {
        let Around { before, after, .. } = &self.around;
        if self.waiting.is_empty() && !self.typed.is_empty() && spacing::gap(before, after, self.style) {
            self.around.push(" ");
            self.typed.push(" ");
            edits.push(Edit::Commit(" ".to_owned()));
        }
        edits
    }

    /// 손으로 조합하고 있는 글을 맡는다. 이 글은 이미 입력란에 밑줄 친 글로 있고, `around`는 그 글을 뺀 앞뒤의 글이다.
    pub fn adopt(&mut self, text: &str, around: impl Into<Around>) {
        self.moved(around);
        self.waiting.push(Waiting::hand(text, false));
        text.clone_into(&mut self.composed);
    }

    /// 손으로 조합하던 글을 확정한다.
    pub fn finish_hand(&mut self) -> Vec<Edit> {
        self.waiting.iter_mut().filter(|w| w.id.is_none()).for_each(|w| w.stage = Stage::Done);
        self.flush()
    }

    /// 말한 글의 뒤에 손으로 친 글을 끝에서부터 UTF-16 단위로 `length`만큼 지운다. 길이가 글자의 중간이면 그 글자까지 지운다.
    ///
    /// 손으로 친 글이 더 짧으면 그것만 지운다. 자판의 로직은 아직 확정되지 않은 말한 글을 모르므로, 남은 길이는 다른 글의 길이다.
    /// 마지막 글이 손으로 친 것이 아니면 `None`이고, 아무것도 바뀌지 않는다.
    pub fn erase(&mut self, length: usize) -> Option<Vec<Edit>> {
        self.waiting.last().filter(|last| last.id.is_none())?;
        let mut erased = 0;
        while erased < length
            && let Some(last) = self.waiting.last_mut().filter(|last| last.id.is_none())
        {
            erased += last.text.pop().map_or(0, char::len_utf16);
            if last.text.is_empty() {
                self.waiting.pop();
            }
        }
        Some(self.flush())
    }

    /// 기다리는 글을 지금 보이는 대로 확정한다. 그 구간의 최종 결과가 나중에 와도 넣지 않는다. 아직 글이 없던 구간의 결과는 넣는다.
    pub fn settle(&mut self) -> Vec<Edit> {
        self.last = self.last.max(self.last_shown());
        let tidied = self.kept.is_some() || self.waiting.iter().any(|w| w.plain.is_some());
        // 입력란에 넣은 글과, 거기에서 뺀 문장 부호까지 있는 글.
        let whole = |fitted: Vec<Fitted>| {
            fitted.into_iter().fold([String::new(), String::new()], |[text, marked], fitted| {
                [text + &fitted.text, marked + &fitted.marked]
            })
        };
        let marked = whole(self.fitted(false));
        let plain = tidied.then(|| whole(self.fitted(true)));
        self.waiting.clear();
        (self.held, self.fresh, self.own, self.halted, self.whole_from) = (None, false, false, false, None);
        let text = std::mem::take(&mut self.composed);
        let loose = std::mem::take(&mut self.loose);
        if text.is_empty() {
            return Vec::new();
        }
        if self.sealed.is_some() {
            self.begin();
            self.fresh = false;
        }
        self.put.clone_from(&text);
        self.around.push(&text);
        // 앱이 돌려준 글로 바뀌어 있으면 뺀 부호의 자리를 알 수 없다.
        let marked = if marked[0] == text { &marked[1] } else { &text };
        let [plain, marked_plain] = plain.as_ref().map_or([&text, marked], |[plain, marked]| [plain, marked]);
        self.typed.push_marked([&text, marked], [plain, marked_plain]);
        self.kept.iter_mut().for_each(|kept| kept.held = None);
        // 밑줄이 없어진 것으로 잘못 알았을 수 있다. 남아 있으면 다음에 넣는 글이 이 글을 덮는다.
        if loose { vec![Edit::Settle] } else { vec![Edit::Commit(text)] }
    }

    /// [`Edit::Retake`]가 지울 글을 찾지 못했다. 앱이 그 글을 바꿨으므로, 보이고 있던 구간의 결과는 더 넣지 않는다.
    ///
    /// 다음에 말한 글은 커서의 앞뒤를 [`Self::follow`]로 다시 읽고 넣는다.
    pub fn lose(&mut self) {
        let shown = self.last_shown();
        self.last = self.last.max(shown);
        self.moved("");
    }

    /// 말해서 넣은 글 전체를 `text`로 바꿨다. 다음에 말한 글은 그 뒤에 이어진다. `held`는 그 뒤에 넣지 않은 마침표다.
    pub fn rewrite(&mut self, text: &str, held: Option<char>) {
        // 길게 말했으면 앞의 글은 그 끝부분만 남아 있다.
        let rest = self.around.before.strip_suffix(&*self.typed).unwrap_or_default().len();
        self.around.before.truncate(rest);
        self.around.push(text);
        self.typed.set(text);
        self.forget_swaps();
        self.earlier.clear();
        (self.held, self.kept, self.fresh, self.sealed) = (held, None, false, None);
        (self.own, self.whole_from) = (false, None);
    }

    /// 커서 앞의 말한 글이 이번에 말한 구간만으로 되어 있어, 그 구간들을 다시 받아써 바꿀 수 있으면 첫 구간의 번호. 손으로 고쳤으면 `None`이다.
    ///
    /// 아직 넣지 않은 구간이 있어도 번호를 돌려준다.
    pub fn whole_from(&self) -> Option<i32> {
        self.whole_from.filter(|_| self.sealed.is_none() && !self.has_ended() && !self.is_doubled())
    }

    /// 말한 글 전체를, 같은 말을 다시 받아쓴 구간 `segments`의 글로 바꾸는 방법과 그 뒤에 넣지 않을 마침표. 바꾼 뒤에는 [`Self::rewrite`]와
    /// [`Self::stays_whole`]을 부른다.
    ///
    /// 바꿀 수 없거나 다시 받아쓴 글이 비었으면 `None`이다.
    pub fn again(&self, segments: &[Segment]) -> Option<(Swap, Option<char>)> {
        let first = self.whole_from()?;
        if !self.waiting.is_empty() || self.typed.is_empty() {
            return None;
        }
        // 앞의 글과 띄우고 부호를 빼는 것까지, 처음부터 그렇게 말한 것과 같게 한다.
        let before = self.around.before.strip_suffix(&*self.typed).unwrap_or_default();
        let around = Around { before: before.to_owned(), after: self.around.after.clone(), ..Around::default() };
        let mut again = Self {
            around,
            phrase: self.phrase,
            lines: self.lines,
            style: self.style,
            drops_stop: self.drops_stop,
            marks: self.marks,
            spared: self.spared.clone(),
            last: Some(first - 1),
            ..Self::default()
        };
        for segment in segments {
            again.update(segment);
        }
        let text = again.typed.trim_start();
        if text.is_empty() || !again.waiting.is_empty() {
            return None;
        }
        let to = self.led("", &self.typed, text);
        Some((Swap { place: Place::Behind, from: self.typed.to_string(), to, end: None, before: None }, again.held))
    }

    /// 방금 [`Self::rewrite`]로 넣은 글이 손으로 고친 것이 아니라, `from`부터의 구간을 다시 받아쓴 글이거나 그것을 되돌린 글이다. 언어를 또 바꾸면
    /// 다시 받아쓸 수 있다.
    pub fn stays_whole(&mut self, from: i32) {
        self.whole_from = Some(from);
    }

    /// 다 말한 글을 사용자의 말투로 바꾸는 방법과 그 뒤에 넣지 않을 마침표. 바꿀 것이 없거나 사용자가 손을 댔거나 되돌렸으면 `None`이다.
    /// 바꾼 뒤에는 [`Self::retell`]을 부른다.
    pub fn wear(&self, manner: &Manner) -> Option<(Swap, Option<char>)> {
        // 뒤에 글이 있으면 말한 것이 문장의 끝이 아닐 수 있다.
        let ends = self.around.after.trim().is_empty();
        if !ends || self.whole_from().is_none() || !self.waiting.is_empty() || self.typed.is_empty() {
            return None;
        }
        let said = self.typed.marked();
        let worn = manner.endings(said);
        let (mut swap, mut held) = self.reshape(&worn);
        let bare = final_stop(&swap.to).map_or(&*swap.to, |stop| &swap.to[..swap.to.len() - stop.len_utf8()]);
        let mark = manner.mark(bare, self.marks.any());
        // 말투가 바꾼 것이 없으면 글을 다시 넣지 않는다.
        if worn == said && mark.is_none() {
            return None;
        }
        if let Some(mark) = mark {
            (swap.to, held) = (format!("{bare}{mark}"), None);
        }
        (swap.to != swap.from).then_some((swap, held))
    }

    /// 말한 글을 정리한 글 `text`로 바꿨다. [`Self::reshape`]의 `to`이고, `held`는 그 뒤에 넣지 않은 마침표다. 되돌릴 글은 그대로다.
    pub fn retell(&mut self, text: &str, held: Option<char>) {
        let kept = Kept { held: self.held, item: self.around.item };
        let rest = self.around.before.strip_suffix(&*self.typed).unwrap_or_default().len();
        self.around.before.truncate(rest);
        self.around.push(text);
        let shaped = self.shaped.take().filter(|(to, _)| one_break(to) == one_break(text));
        self.typed.retell(text, shaped.as_ref().map_or(text, |(_, marked)| marked));
        self.earlier.clear();
        // 두 번째로 정리했으면 처음에 바꾸기 전의 끝을 그대로 둔다.
        (self.kept, self.held) = (self.kept.or(Some(kept)), held);
    }

    /// 입력란의 글을 [`Self::untidy`]로 바꿨다. 넣지 않은 마침표도 그때의 것으로 돌아간다.
    pub fn revert(&mut self) {
        let (plain, mut typed) = (self.as_heard(), self.typed.clone());
        let marked = self.put_back(typed.marked_plain());
        let held = self.kept.take().map_or_else(|| self.left(&plain), |kept| kept.held);
        self.rewrite(&plain, held);
        typed.revert(&plain, &marked);
        self.typed = typed;
        self.forget_swaps();
    }

    /// 앱이 바꾸거나 다듬기 전에 들은 그대로의 글.
    fn as_heard(&self) -> String {
        self.put_back(self.typed.plain())
    }

    /// 다듬기 전의 글 `plain`에서 앱이 바꾼 낱말을 들은 말로 되돌린 글.
    ///
    /// 구간의 글은 부호와 띄어쓰기만 달라진 채로 차례대로 들어 있으므로, 글자를 맞춰 바꾼 자리를 찾는다. 앞에는 잊은 글이 있을 수 있어 뒤에서부터
    /// 맞춘다.
    fn put_back(&self, plain: &str) -> String {
        let mut heard = plain.to_owned();
        if self.swaps().next().is_none() {
            return heard;
        }
        let there = letters(plain);
        let mut end = there.len();
        for Spoken { text, swaps, .. } in self.spoken.iter().rev() {
            let said = letters(text);
            // 목록에 이어 말한 항목의 번호는 목록에 맞춰 바뀐다.
            let number = said.iter().take_while(|(_, c)| c.is_ascii_digit()).count();
            let find = |skip: usize| {
                let said = said.get(skip..).filter(|said| !said.is_empty())?;
                let same = |at: &usize| there[*at..].iter().zip(said).all(|((_, a), (_, b))| a == b);
                (0..=end.checked_sub(said.len())?).rev().find(same).map(|at| (at, skip))
            };
            let Some((at, skip)) = find(0).or_else(|| find(number)) else { continue };
            end = at;
            for Swapped { range, said: word, .. } in swaps.iter().rev() {
                let inside = |(place, _): &(usize, char)| range.contains(place);
                let first = said.iter().position(inside).and_then(|first| (at + first).checked_sub(skip));
                let last = said.iter().rposition(inside).and_then(|last| (at + last).checked_sub(skip));
                if let (Some(first), Some(last)) = (first, last) {
                    let (start, (stop, c)) = (there[first].0, there[last]);
                    heard.replace_range(start..stop + c.len_utf8(), word);
                }
            }
        }
        heard
    }

    /// 되돌리면 들은 말로 돌아가는 낱말의 들은 말과 바꾼 말.
    pub fn swaps(&self) -> impl Iterator<Item = &(String, String)> {
        self.spoken.iter().flat_map(|spoken| &spoken.swaps).map(|swap| &swap.pair)
    }

    /// 전사가 끝난 구간의 글과 앱이 바꾼 낱말을 적는다.
    fn note_swaps(&mut self, segment: &Segment) {
        self.spoken.retain(|spoken| spoken.id != segment.id);
        let swaps = fix::guesses(segment).into_iter().filter_map(|guess| {
            // 낱말의 앞뒤에 있는 부호는 입력란에 넣지 않을 수 있다.
            let now = &segment.text[guess.range.clone()];
            let inner = now.trim_matches(|c: char| !c.is_alphanumeric());
            let start = guess.range.start + (inner.as_ptr() as usize - now.as_ptr() as usize);
            let said = guess.said.trim_matches(|c: char| !c.is_alphanumeric());
            let pair = guess.pair.unwrap_or_else(|| (said.to_owned(), inner.to_owned()));
            (!inner.is_empty()).then(|| Swapped { range: start..start + inner.len(), said: said.to_owned(), pair })
        });
        let (text, offers) = (segment.text.clone(), segment.offers.clone());
        let spoken = Spoken { id: segment.id, swaps: swaps.collect(), text, offers };
        let at = self.spoken.partition_point(|other| other.id < segment.id);
        self.spoken.insert(at, spoken);
    }

    /// 입력란에 있는 말 가운데 눌러서 사전의 단어로 바꿀 수 있는 첫째 것.
    pub fn offer(&self) -> Option<&Offer> {
        let still = self.waiting.is_empty() && self.sealed.is_none() && !self.is_doubled();
        let offers = self.spoken.iter().filter(|_| still).flat_map(|spoken| &spoken.offers);
        offers.into_iter().find(|offer| !offer.places(&self.typed).is_empty())
    }

    /// `offer`의 말을 사전의 단어로 바꾸는 방법. 그 말이 없어졌으면 `None`이다. 바꾼 뒤에는 [`Self::take`]를 부른다.
    pub fn offering(&self, offer: &Offer) -> Option<Swap> {
        let places = offer.places(&self.typed);
        let to = dictionary::put(&self.typed, &[], &places).0;
        let swap = Swap { place: Place::Behind, from: self.typed.to_string(), to, end: None, before: None };
        (!places.is_empty() && self.waiting.is_empty()).then_some(swap)
    }

    /// 입력란의 글을 [`Self::offering`]으로 바꿨다. `text`는 바꾼 글이다.
    ///
    /// 앱이 바꾼 낱말과 같게 다룬다. 되돌리면 들은 말이 나오고, 뒤에 글 전체를 정리할 때는 바꾼 말에서 시작한다. 그 말을 한 구간의 번호를 돌려준다.
    pub fn take(&mut self, offer: &Offer, text: &str) -> Vec<i32> {
        let rest = self.around.before.strip_suffix(&*self.typed).unwrap_or_default().len();
        self.around.before.truncate(rest);
        self.around.push(text);
        self.typed.change(text, &|said| dictionary::put(said, &[], &offer.places(said)).0);
        self.earlier.clear();
        let holds = |spoken: &&mut Spoken| !offer.places(&spoken.text).is_empty();
        let taken = self.spoken.iter_mut().filter(holds).map(|spoken| {
            spoken.take(offer);
            spoken.id
        });
        taken.collect()
    }

    /// 누르지 않고 지나친 제안을 더 보이지 않는다.
    pub fn forget_offers(&mut self) {
        self.spoken.iter_mut().for_each(|spoken| spoken.offers.clear());
    }

    /// 이미 넣은 구간에서 바꾼 낱말을 잊는다. 그 글을 더는 되돌리지 않는다.
    fn forget_swaps(&mut self) {
        let last = self.last;
        self.spoken.retain(|spoken| last.is_none_or(|last| spoken.id > last));
    }

    /// 말해서 넣은 글에서 앞의 글과 띄운 것과, 그 앞에 넣은 앞 문장의 마침표의 길이.
    fn lead(text: &str) -> usize {
        text.len() - text.trim_start().trim_start_matches(['.', '。']).trim_start().len()
    }

    /// 이번에 말해서 확정한 글. 앞의 글과 띄운 것을 빼고, 넣지 않은 문장 부호를 붙였다.
    pub fn said(&self) -> String {
        let stop = self.held.map(String::from).unwrap_or_default();
        let said = self.typed.marked();
        format!("{}{stop}", &said[Self::lead(said)..])
    }

    /// 이번에 말해서 확정한 글을 언어 모델이 바꾸기 전의 모습으로 적은 것. 나머지는 [`Self::said`]와 같다.
    pub fn told(&self) -> String {
        self.ended(self.typed.marked_plain())
    }

    /// 마이크를 켠 채 쉴 때 정리할, 말한 그대로의 글 전체. 손을 댔거나 이미 줄을 나눠 말한 글이면 `None`이다.
    ///
    /// `settled`이면 기다리는 글이 없어야 한다.
    pub fn told_whole(&self, settled: bool) -> Option<String> {
        let ready = self.fresh && self.ends_line() && !self.typed.is_empty() && (self.waiting.is_empty() || !settled);
        let told = ready.then(|| self.told())?;
        let listed = told.contains('\n') || self.typed.plain().starts_with('\n') && is_item(&told);
        (!listed).then_some(told)
    }

    /// 확정한 말한 글을 언어 모델이 바꾸기 전의 모습으로 적은 것. 앞의 글과 띄운 것과 빼고 넣은 문장 부호까지 있고, [`Self::unsaid`]는 없다.
    pub fn plain(&self) -> &str {
        self.typed.marked_plain()
    }

    /// 말한 글의 뒷부분 `rest`에서 앞의 글과 띄운 것을 빼고, 넣지 않은 끝 마침표를 붙인 것.
    pub fn ended(&self, rest: &str) -> String {
        let stop = self.kept.map_or(self.held, |kept| kept.held).map(String::from).unwrap_or_default();
        format!("{}{stop}", &rest[Self::lead(rest)..])
    }

    /// 말한 글을 정리한 글로 바꾼 채인지 여부.
    pub fn is_retold(&self) -> bool {
        self.kept.is_some()
    }

    /// 말한 글을 정리한 글로 바꾼 채이고, 등록한 글이 아닌지 여부.
    pub fn is_arranged(&self) -> bool {
        self.is_retold() && self.sealed.is_none()
    }

    /// 마지막으로 확정한 구간의 언어.
    pub fn language(&self) -> Option<String> {
        self.language.clone()
    }

    /// 아직 손대지 않아 정리해도 되는지 여부.
    pub fn is_fresh(&self) -> bool {
        self.fresh
    }

    /// 정리를 마친 뒤에도, 말한 글의 낱말을 저절로 바꿔도 되는지 여부. 모두 확정했고 사용자가 손대거나 되돌리지 않았을 때다.
    pub fn is_own(&self) -> bool {
        self.own && self.waiting.is_empty() && !self.typed.is_empty() && self.ends_line()
    }

    /// 말이 끝나 정리를 마쳤다. 이번에 말한 글은 더 정리하지 않는다.
    pub fn close(&mut self) {
        self.fresh = false;
    }

    /// 기다리는 글이 모두 전사한 말인지 여부. 기다리는 글이 없어도 참이다.
    pub fn is_all_heard(&self) -> bool {
        self.waiting.iter().all(Waiting::is_heard)
    }

    /// 말한 글의 앞에 다른 글이 있는지 여부. `settled`이면 확정한 글 전체의 앞이고, 아니면 다듬기를 기다리는 글의 앞이다.
    pub fn has_text_before(&self, settled: bool) -> bool {
        let before = &self.around.before;
        if !settled {
            return !before.trim().is_empty();
        }
        // 말한 글이 길면 그 앞은 적어 두지 않아 바로 앞의 글자만 안다.
        let known = before.strip_suffix(&*self.typed).map(|before| !before.trim().is_empty());
        known.unwrap_or(matches!(self.origin, Origin::After(_)))
    }

    /// `from`을 `to`로 바꿔 넣었지만 아직 읽지 못했을 때, 들어간 것으로 본 받아쓰기. 그 사이에 글이 달라졌으면 `None`이다.
    ///
    /// 뺀 말은 확인하기 전에 알린다. 들어가지 않은 것을 잠깐 알리는 것이 빠진 것을 알리지 않는 것보다 낫다.
    pub fn putting(&self, from: &str, to: &str, held: Option<char>) -> Option<Self> {
        (self.typed() == from).then(|| {
            let mut typing = self.clone();
            typing.retell(to, held);
            typing
        })
    }

    /// 이번에 말한 글 전체를 [`Self::take_whole`]로 한 번 더 꺼내게 한다. 그 사이에 손을 대면 꺼내지 않는다.
    fn whole_again(&mut self) {
        self.fresh = true;
    }

    /// 말이 끝났을 때 정리할 글을 꺼낸다. 한 번의 받아쓰기에서 한 번만 꺼낼 수 있고, 사용자가 손을 댔으면 꺼낼 수 없다.
    pub fn take_whole(&mut self) -> Option<Whole> {
        if self.sealed.is_some() && !self.waiting.is_empty() && self.waiting.iter().all(Waiting::is_heard) {
            self.begin();
        }
        let empty = self.typed.is_empty() && self.waiting.is_empty();
        if !self.fresh || empty || self.waiting.iter().any(|w| !w.is_heard()) {
            return None;
        }
        self.fresh = false;
        if !self.ends_line() {
            return None;
        }
        let single = self.typed.is_empty();
        let text = match self.bundle() {
            Some(bundle) if single => bundle.text,
            Some(_) => {
                let rest = self.fitted(false);
                let stop = rest.last().and_then(|fitted| fitted.stop).map(String::from).unwrap_or_default();
                let rest: String = rest.into_iter().map(|fitted| fitted.marked).collect();
                let said = self.typed.marked();
                format!("{}{rest}{stop}", &said[Self::lead(said)..])
            }
            None => self.said(),
        };
        let language = self.waiting.last().map_or_else(|| self.language.clone(), |w| w.language.clone());
        // 말이 끝난 것을 알기 전에 확정했으면 목록의 뒤라는 것은 앞에 넣은 줄바꿈으로 안다.
        let after = if single { self.lines && self.around.last_item().is_some() } else { self.typed.starts_with('\n') };
        let listed = text.contains('\n') || after && is_item(&text);
        Some(Whole { text, language, single, listed })
    }

    /// 확정한 말한 글을 정리한 글 `text`로 바꾸는 방법과, 그 뒤에 넣지 않을 마침표. 바꾼 뒤에는 [`Self::retell`]을 부른다.
    ///
    /// 줄을 나눈 글은 앞의 글과 줄을 나눈다. 목록으로 끝나면 이어서 말할 때 마지막 항목에 마침표를 찍지 않는다.
    pub fn reshape(&self, text: &str) -> (Swap, Option<char>) {
        self.reshape_after(0, text)
    }

    /// [`Self::reshape`]와 같고, 확정한 말한 글의 처음 `front`바이트는 그대로 둔다.
    pub fn reshape_after(&self, front: usize, text: &str) -> (Swap, Option<char>) {
        let text = text.trim();
        let (front, rest) = self.typed.split_at(front);
        let (text, held) = self.unended(text);
        let text = self.marks.strip(text, &self.spared);
        let to = self.led(front, rest, &text);
        (Swap { place: Place::Behind, from: self.typed.to_string(), to, end: None, before: None }, held)
    }

    /// [`Self::reshape_after`]와 같고, 바꾼 뒤에도 뺀 문장 부호를 알 수 있게 적어 둔다. `front`는 [`Self::typed`]와 [`Self::marked`]에서 그대로 둘
    /// 앞부분의 길이다.
    pub fn shape(&mut self, front: [usize; 2], text: &str) -> (Swap, Option<char>) {
        let (swap, held) = self.reshape_after(front[0], text);
        // 그 사이에 부호의 자리를 잊었으면 나눌 수 없다. 그러면 넣은 글을 그대로 읽는다.
        let marked = self.typed.marked().split_at_checked(front[1]).filter(|_| self.marks.any());
        self.shaped = marked.map(|(front, rest)| (swap.to.clone(), self.led(front, rest, self.unended(text.trim()).0)));
        (swap, held)
    }

    /// [`Self::stopped`]와 같고, 목록으로 끝나면 그대로 둔다. 이어서 말할 때 마지막 항목에 마침표를 찍지 않는다.
    fn unended<'a>(&self, text: &'a str) -> (&'a str, Option<char>) {
        let last = text.lines().last().unwrap_or_default();
        let listed = text.contains('\n') && (last.starts_with("- ") || refine::item_number(last).is_some());
        if listed { (text, None) } else { self.stopped(text) }
    }

    /// 말한 글의 앞부분 `front`는 두고 나머지 `rest`를 `text`로 바꾼 글. 앞의 글과 띄운 것은 그대로 두고, 줄을 나눈 글은 앞과 줄을 나눈다.
    fn led(&self, front: &str, rest: &str, text: &str) -> String {
        let lead = &rest[..Self::lead(rest)];
        let behind = !front.is_empty() || matches!(self.origin, Origin::After(before) if before != '\n');
        let lead = if text.contains('\n') && behind { format!("{}\n", lead.trim()) } else { lead.to_owned() };
        format!("{front}{lead}{text}")
    }

    /// 말해서 넣은 글을 입력란에서 모두 없앤다.
    ///
    /// 받아쓴 것은 모두 잊고, 입력란을 다시 여는 앱인지와 밑줄이 풀렸는지만 기억한다. 그런 앱에서는 나눠 지우면 뒤의 것이 버려진다.
    ///
    /// 말한 뒤에 손으로 친 글은 그 자리에 다시 넣는다. 말에 바로 이어 친 문장 부호는 말한 글과 함께 없앤다.
    pub fn retract(&mut self) -> Vec<Edit> {
        if !self.shows_speech() {
            // 보인 글이 없는데 빈 글을 넣으면 사용자가 골라 둔 글이 지워진다. 기다리던 구간만 잊는다. 그 때문에 확정하지 못한 친 글은 확정한다.
            // 밑줄 친 채로 두면 다음에 친 글자가 그 글을 모두 덮는다.
            self.waiting.retain(|w| w.id.is_none());
            return self.flush();
        }
        let hands = if self.keeps_hand() { self.fitted(false) } else { Vec::new() };
        let last = std::mem::take(self);
        (self.restless, self.loose, self.marks) = (last.restless, last.loose, last.marks);
        self.spared.clone_from(&last.spared);
        let shown = !last.composed.is_empty();
        // 밑줄이 남아 있어도 그런 앱에서는 확정한 글과 함께 고르게 한다.
        let composed = match last.loose || last.restless {
            true => Edit::Retake(last.composed),
            false => Edit::Compose(String::new()),
        };
        // 밑줄 친 글만 있어도 확정한 글을 지우는 일을 함께 낸다. 그래야 앱이 답하지 않을 때 밑줄 친 글을 비운다.
        let removed = Edit::Remove(last.typed.to_string());
        let mut edits: Vec<Edit> = shown.then_some(composed).into_iter().chain([removed]).collect();
        let mut put = String::new();
        let typed = last.waiting.into_iter().zip(hands).filter(|(w, _)| w.id.is_none());
        for (w, Fitted { text, .. }) in typed.skip_while(|(w, _)| !w.is_letter()) {
            if w.is_done() {
                put += &text;
            } else {
                // 자판이 아직 조합하고 있는 글자다.
                self.composed = text;
                self.waiting = vec![w];
            }
        }
        edits.extend((!put.is_empty()).then_some(Edit::Commit(put)));
        edits.extend((!self.composed.is_empty()).then(|| Edit::Compose(self.composed.clone())));
        edits
    }

    /// 말한 글이 입력란에 보이는지 여부.
    fn shows_speech(&self) -> bool {
        let shown = !self.composed.is_empty() && self.waiting.iter().any(|w| w.id.is_some() && !w.text.is_empty());
        !self.typed.is_empty() || shown
    }

    /// 말한 글의 뒤에 손으로 친 글자가 확정되지 않은 채 보이는지 여부.
    fn keeps_hand(&self) -> bool {
        !self.composed.is_empty() && self.waiting.iter().any(Waiting::is_letter)
    }

    /// 버릴 때 읽어 확인해야 하는 글. 손으로 친 글이 섞여 있으면, 말한 글이 그 앞에 그대로 있는 것을 확인하지 않고는 지우지 않는다.
    pub fn mixed(&self) -> Option<String> {
        (self.shows_speech() && self.keeps_hand()).then(|| format!("{}{}", &*self.typed, self.composed))
    }

    /// 입력란에 밑줄을 그어 보여 주는 글.
    pub fn composed(&self) -> &str {
        &self.composed
    }

    /// 확정되기를 기다리는 말한 글이 있는지 여부.
    pub fn speaks(&self) -> bool {
        self.waiting.iter().any(|w| w.id.is_some())
    }

    /// 커서의 앞뒤를 다시 읽었다. 기다리는 글은 그 사이에 넣는다.
    pub fn follow(&mut self, around: impl Into<Around>) {
        // 이번에 말한 글의 일부를 잊는다.
        self.fresh &= self.typed.is_empty();
        self.whole_from.take_if(|_| !self.typed.is_empty());
        self.own &= self.typed.is_empty();
        self.around = around.into();
        self.origin = Origin::of(&self.around);
        (self.given, self.behind) = (self.around.before.encode_utf16().count(), false);
        self.typed.clear();
        self.forget_swaps();
        self.earlier.clear();
        (self.held, self.kept, self.sealed, self.halted, self.maybe_sent) = (None, None, None, false, false);
    }

    /// 앞뒤를 읽어 보니 칸이 비어 있고 말한 글도 없으면, 다음 말을 처음 하는 말로 본다. 그랬으면 `true`다.
    ///
    /// 말하는 도중에 보내면 글이 없어져 손을 댄 것으로 알지만, 빈 칸에는 손을 댄 글이 남아 있지 않다. 글자가 하나라도 있으면 사용자가 고친
    /// 것과 구별할 수 없으므로 그대로 둔다. [`Self::follow`]에 방금 읽은 앞뒤의 글을 넘긴 바로 뒤에 부른다.
    pub fn starts_over(&mut self) -> bool {
        let around = &self.around;
        let bare = !around.unread && around.before.is_empty() && around.after.is_empty();
        let empty = bare && self.typed.is_empty() && self.waiting.iter().all(|w| w.text.is_empty());
        let again = empty && self.tidies && !self.phrase;
        (self.fresh, self.own) = (self.fresh || again, self.own || again);
        if empty {
            // 앞의 구간은 이미 보낸 말이다.
            self.whole_from = self.last.map(|last| last.saturating_add(1));
        }
        empty
    }

    /// 다른 곳에서 커서를 옮기거나 글을 고쳤다. 그 앞에 넣은 글은 더 지우거나 고치지 않는다.
    pub fn moved(&mut self, around: impl Into<Around>) {
        (self.fresh, self.own, self.whole_from) = (false, false, None);
        self.around = around.into();
        self.origin = Origin::of(&self.around);
        (self.given, self.behind) = (self.around.before.encode_utf16().count(), false);
        self.waiting.clear();
        self.typed.clear();
        self.forget_swaps();
        self.composed.clear();
        self.earlier.clear();
        (self.loose, self.held, self.kept, self.sealed, self.halted) = (false, None, None, None, false);
        self.maybe_sent = false;
    }

    /// 앱이 글을 비우는 사이에 확정한 글이 비운 칸에 늦게 들어갔으면, 앞 문장에 이어 붙인 마침표와 띄어쓰기를 뗀다. `before`는 커서 앞의 글이다.
    ///
    /// 앞의 글은 없고 마지막으로 넣은 글만 그대로 있을 때만 그렇게 본다. 아니면 `None`이고, 아무것도 바뀌지 않는다.
    pub fn trim_late(&mut self, before: &str) -> Option<Vec<Edit>> {
        let rest = before.trim_start_matches(|c: char| STOPS.contains(&c) || c.is_whitespace());
        let late = before == self.put && self.composed.is_empty() && self.typed.len() > before.len();
        if !late || !self.typed.ends_with(before) || rest.is_empty() || rest.len() == before.len() {
            return None;
        }
        let held = self.held;
        self.last = self.last.max(self.last_shown());
        self.moved("");
        self.around.push(rest);
        self.typed.push(rest);
        (self.held, self.put) = (held, rest.to_owned());
        Some(vec![Edit::Remove(before.to_owned()), Edit::Commit(rest.to_owned())])
    }

    /// 커서 앞의 글이 `before`일 때, 커서가 말해서 넣은 글의 바로 뒤에 있는지 여부. 말한 글이 없으면 `false`다.
    pub fn is_at(&self, before: &str) -> bool {
        if self.typed.is_empty() {
            // 마이크를 다시 누르며 확정한 글의 알림은 늦게 온다. 그 글의 뒤에 있으면 앞에서 넣지 않은 마침표를 잊지 않는다.
            return self.held(before).is_some();
        }
        is_after(before, &self.typed, self.origin)
    }

    /// 커서 앞을 [`BEFORE`]까지 읽은 `before`가 말하기 시작할 때 읽은 글과 같은지 여부.
    fn is_where_it_began(&self, before: &str) -> bool {
        let (now, was) = (one_break(before), one_break(&self.around.before));
        now == was || before.encode_utf16().count() >= BEFORE && (was.ends_with(&*now) || now.ends_with(&*was))
    }

    /// 새로 말한 글을 넣기 전에 커서 앞을 읽어, 앞서 넣은 글이 거기에 있는지 봐야 하는지 여부.
    ///
    /// 글을 보내 비워졌거나 커서를 옮긴 것을 시스템이 늦게 알릴 수 있다. 앱이 답하지 않아 넣은 글을 짐작하고 있으면 견줄 수 없다. 아직 넣은
    /// 글이 없으면 말하기 시작한 자리에 그대로 있는지 본다.
    pub fn needs_look(&self) -> bool {
        let first = self.typed.is_empty() && !self.around.unread;
        let known = first || !self.typed.is_empty() && !self.is_guessing() && !self.is_doubled();
        self.composed.is_empty() && !self.halted && (self.holds() || known)
    }

    /// [`Self::needs_look`]일 때 읽은 커서 앞의 글이 `before`이면, 앞서 넣은 글의 뒤를 떠났는지 여부. 읽지 못했으면 `None`이다.
    ///
    /// 첫 글을 읽지 못한 채 넣으면 아는 앞의 글이 옛 자리의 것일 수 있다. 그것으로 커서를 옮겼는지 정하지 않게 적어 둔다.
    pub fn has_left(&mut self, before: Option<&str>) -> bool {
        self.behind |= before.is_none() && self.typed.is_empty();
        match before {
            // 상관없는 글에 마침표가 찍히지 않게 한다.
            _ if self.holds() => before.and_then(|before| self.held(before)).is_none(),
            Some(before) if self.typed.is_empty() => !self.is_where_it_began(before),
            Some(before) => !self.is_at(before),
            None => false,
        }
    }

    /// 커서 앞의 글이 `before`일 때, 보이던 글까지 모두 그대로 있고 커서가 그 뒤에 있는지 여부. 아직 넣은 글이 없으면 커서 앞이 받아쓰기
    /// 전과 같은지 본다.
    fn is_untouched(&self, before: &str) -> bool {
        let shown = format!("{}{}", &*self.typed, self.composed);
        if !shown.is_empty() {
            return is_after(before, &shown, self.origin);
        }
        let known = &self.around.before;
        before == known || before.encode_utf16().count() >= BEFORE && known.ends_with(before)
    }

    /// 커서의 바로 앞에 이어져 있는, 이번에 말해서 넣은 확정된 글. 손으로 글을 치면 그 뒤에 말한 것만 남는다.
    pub fn typed(&self) -> &str {
        &self.typed
    }

    /// 확정한 글의 앞뒤와, 그 뒤에 넣지 않은 마침표. `plain`이면 정리한 글로 바꾸지 않았을 때의 것이다.
    fn end_of(&self, plain: bool) -> (Around, Option<char>) {
        let mut around = self.around.clone();
        // 등록한 글의 뒤에 말한 것은 따로 넣는 글이다.
        let kept = self.kept.filter(|_| plain && self.sealed.is_none());
        let Some(Kept { held, item }) = kept else { return (around, self.held) };
        // 길게 말했으면 말한 글의 끝부분만 남아 있다.
        let before = around.before.strip_suffix(&*self.typed).unwrap_or_default();
        around.before = format!("{before}{}", self.typed.plain());
        around.item = item;
        (around, held)
    }

    /// 커서 앞의 글 `around`에, 말한 글에서 넣지 않은 문장 부호까지 있는 것. 뒤의 글을 맞출 때는 이것을 본다.
    fn marked_before(&self, around: &Around, plain: bool) -> String {
        let (typed, marked) = match plain && self.kept.is_some() && self.sealed.is_none() {
            true => (self.typed.plain(), self.typed.marked_plain()),
            false => (&*self.typed, self.typed.marked()),
        };
        around.before.strip_suffix(typed).map_or_else(|| around.before.clone(), |before| format!("{before}{marked}"))
    }

    /// [`Self::typed`]에, 거기에서 뺀 문장 부호까지 있는 것.
    pub fn marked(&self) -> &str {
        self.typed.marked()
    }

    /// 기다리는 글을 차례로 앞뒤의 글에 맞춘 것. `plain`이면 언어 모델이 다듬기 전의 글이다.
    fn fitted(&self, plain: bool) -> Vec<Fitted> {
        let (mut around, mut held) = self.end_of(plain);
        let mut before = self.marked_before(&around, plain);
        let end = self.waiting.len();
        let mut texts = Vec::new();
        for (i, w) in self.waiting.iter().enumerate() {
            let mut fitted = match w.id {
                None => {
                    // 손으로 이어 쳤으면 거기에서 문장이 끝난 것이 아니다.
                    held = held.filter(|_| w.text.is_empty());
                    Fitted { text: w.text.clone(), marked: w.text.clone(), ..Fitted::default() }
                }
                Some(_) => {
                    let marked = self.waiting.get(i + 1).is_some_and(|next| next.id.is_none() && is_mark(&next.text));
                    let text = if marked { w.shown(plain).trim_end_matches(STOPS) } else { w.shown(plain) };
                    let last = w.stage != Stage::Open && i + 1 == end;
                    let mut lead = held.map(String::from).unwrap_or_default();
                    // 목록이 끝난 뒤의 글과 다음 항목은 새 줄에서 시작한다. 부르는 말은 항목이 아니다.
                    let after = |last| if w.calls { text.to_owned() } else { refine::after_item(last, text) };
                    let listed = around.last_item().filter(|_| self.lines).map(after);
                    if listed.is_some() && !around.before.ends_with('\n') {
                        lead.push('\n');
                    }
                    // 부호를 빼지 않으면 두 글은 같고, `around`는 길면 앞을 버린다.
                    let before = if self.marks.any() { &before } else { &around.before };
                    let fitted = self.fit(listed.as_deref().unwrap_or(text), before, &around.after, &lead, last);
                    // 넣은 글이 없으면 앞의 마침표를 그대로 기억한다.
                    held = if fitted.text.is_empty() { held } else { fitted.held };
                    fitted
                }
            };
            if w.id.is_some() {
                around.push(&fitted.text)
            } else {
                around.push_typed(&fitted.text)
            }
            before += &fitted.marked;
            fitted.held = held;
            texts.push(fitted);
        }
        texts
    }

    /// 앞에서부터 확정된 글을 넣고, 나머지는 아직 바뀔 수 있는 글로 둔다.
    fn flush(&mut self) -> Vec<Edit> {
        if self.halted {
            return Vec::new();
        }
        let shown = self.composed.clone();
        let earlier = (self.typed.to_string(), shown.clone());
        if self.earlier.front() != Some(&earlier) {
            self.earlier.truncate(EARLIER - 1);
            self.earlier.push_front(earlier);
        }
        let mut edits = Vec::new();
        let done = self.waiting.iter().take_while(|w| w.is_done()).count();
        // 다듬기 전의 글은 다듬은 글이 있을 때만 다르다.
        let tidied = self.kept.is_some() || self.waiting[..done].iter().any(|w| w.plain.is_some());
        let plains = if tidied { self.fitted(true) } else { Vec::new() };
        let mut around = self.end_of(true).0;
        let mut texts = self.fitted(false);
        let rest: String = texts.split_off(done).into_iter().map(|fitted| fitted.text).collect();
        let ready: Vec<Waiting> = self.waiting.drain(..done).collect();
        for (i, (w, Fitted { text, marked, held, .. })) in ready.into_iter().zip(texts).enumerate() {
            if w.id.is_some() {
                self.language.clone_from(&w.language);
            }
            self.last = w.id.or(self.last);
            self.held = held;
            if let Some(last) = text.chars().last() {
                if w.calls || w.id.is_none() {
                    self.whole_from = None;
                }
                if w.calls || w.id.is_some() && self.sealed.is_some() {
                    self.begin();
                }
                if w.id.is_some() {
                    self.around.push(&text)
                } else {
                    self.around.push_typed(&text)
                }
                self.composed.clear();
                if w.id.is_some() || is_mark(&text) {
                    let plain = plains.get(i).map_or([&text, &marked], |plain| [&plain.text, &plain.marked]);
                    self.typed.push_marked([&text, &marked], plain.map(String::as_str));
                    if let (Some(kept), Some(plain)) = (&mut self.kept, plains.get(i)) {
                        around.push(&plain.text);
                        *kept = Kept { held: plain.held, item: around.item };
                    }
                } else {
                    self.typed.clear();
                    self.forget_swaps();
                    (self.sealed, self.kept) = (None, None);
                    self.origin = Origin::After(last);
                }
                self.turned.iter_mut().for_each(|turned| turned.put.push_str(&text));
                edits.push(Edit::Commit(text));
            }
        }
        let put: String =
            edits.iter().map(|edit| if let Edit::Commit(text) = edit { text.as_str() } else { "" }).collect();
        if !put.is_empty() {
            self.put = put;
        }
        if rest != self.composed {
            self.composed.clone_from(&rest);
            edits.push(Edit::Compose(rest));
        }
        if self.loose && !edits.is_empty() {
            let whole =
                edits.iter().map(|edit| if let Edit::Commit(text) | Edit::Compose(text) = edit { text } else { "" });
            // 글이 그대로면 입력란을 건드리지 않는다.
            if whole.collect::<String>() == shown {
                // 밑줄이 없어진 것으로 잘못 알았을 수 있다. 확정한 글에 남아 있으면 다음에 넣는 글이 그 글을 덮는다.
                let commits = edits.iter().any(|edit| matches!(edit, Edit::Commit(_)));
                edits = if commits { vec![Edit::Settle] } else { Vec::new() };
                self.loose = !self.composed.is_empty();
            } else {
                edits.insert(0, Edit::Retake(shown));
                self.loose = false;
            }
        }
        edits
    }

    /// 앞뒤의 글에 맞춘 글. `lead`는 이 글의 앞에 함께 넣을, 앞의 글에서 넣지 않은 마침표와 줄바꿈이다.
    ///
    /// `last`는 뒤에 이어지는 글이 커서 뒤의 글뿐이고 더 바뀌지 않는지 여부다.
    fn fit(&self, text: &str, before: &str, after: &str, lead: &str, last: bool) -> Fitted {
        let text = if self.phrase { text.trim_end_matches(['.', '。']) } else { text };
        let fitted = spacing::fit(text, &format!("{before}{lead}"), after, self.style, last);
        if fitted.is_empty() {
            return Fitted::default();
        }
        let mut text = format!("{lead}{fitted}");
        // 뒤에 글이 있으면 글의 마지막 마침표가 아니다.
        let stop = if self.drops_stop && after.trim().is_empty() { final_stop(&text) } else { None };
        text.truncate(text.len() - stop.map_or(0, char::len_utf8));
        let held = stop.filter(|_| !hangs(&text));
        let bare = self.marks.strip(&text, &self.spared);
        if bare.trim().is_empty() {
            // 부호뿐인 글이다.
            return if self.marks.any() { Fitted::default() } else { Fitted { text: bare, marked: text, stop, held } };
        }
        Fitted { text: bare, marked: text, stop, held }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{record::Source, settings::Settings};

    fn segment(id: i32, state: SegmentState, text: &str) -> Segment {
        Segment { id, state, text: text.to_owned(), ..Segment::default() }
    }

    fn compose(text: &str) -> Edit {
        Edit::Compose(text.to_owned())
    }

    fn commit(text: &str) -> Edit {
        Edit::Commit(text.to_owned())
    }

    use SegmentState::{Done, Empty, Listening, Queued};

    const SENTENCE: Field = Field {
        secret: false,
        password: false,
        phrase: false,
        lines: true,
        web: false,
        style: Style::Prose,
        drops_stop: false,
        marks: Marks { stop: false, exclamation: false, ellipsis: false },
    };

    #[test]
    fn a_word_is_taken_from_a_text_in_the_manner_of_the_user() {
        let mut manner = Manner::default();
        (0..30).for_each(|_| ["다 왔오...", "내일 봐용~"].iter().for_each(|text| manner.count(text)));
        let [heard, text, wrong, right] = ["김민수가", "김민서가", "김민수", "김민서"].map(str::to_owned);
        let offer = Offer { heard, text, wrong, right };
        let bare = Field { marks: Marks::ENDS, drops_stop: true, ..SENTENCE };
        for (field, said) in [(bare, "김민수가 벌써 먹었어"), (SENTENCE, "김민수가 벌써 먹었어.")] {
            let mut typing = Typing::new("", field, 0);
            let text = "김민수가 벌써 먹었어.".to_owned();
            typing.update(&Segment { state: Done, text, offers: vec![offer.clone()], ..Segment::default() });
            let (swap, held) = typing.wear(&manner).unwrap();
            typing.retell(&swap.to, held);
            let swap = typing.offering(&offer).unwrap();
            assert_eq!(swap.to, "김민서가 벌써 먹었오...");
            typing.take(&offer, &swap.to);
            // 말투를 또 바꾸지 않고, 한 번에 들은 그대로 돌아간다.
            assert_eq!(typing.wear(&manner), None);
            assert_eq!(typing.untidy().unwrap().to, said);
            typing.revert();
            assert_eq!((typing.typed(), typing.wear(&manner)), (said, None));
        }
    }

    #[test]
    fn finished_speech_is_written_in_the_manner_of_the_user_and_goes_back() {
        let mut manner = Manner::default();
        (0..30).for_each(|_| ["다 왔오...", "내일 봐용~"].iter().for_each(|text| manner.count(text)));
        let bare = Field { marks: Marks::ENDS, drops_stop: true, ..SENTENCE };
        for (field, said, heard, worn) in [
            (bare, &["벌써 먹었어."][..], "벌써 먹었어", "벌써 먹었오..."),
            (SENTENCE, &["벌써 먹었어."], "벌써 먹었어.", "벌써 먹었오..."),
            (bare, &["이제 나왔어.", "내일 봐요."], "이제 나왔어 내일 봐요", "이제 나왔오 내일 봐용~"),
            (SENTENCE, &["이제 나왔어.", "내일 봐요."], "이제 나왔어. 내일 봐요.", "이제 나왔오. 내일 봐용~"),
        ] {
            let mut typing = Typing::new("", field, 0);
            for (id, text) in (0..).zip(said) {
                typing.update(&segment(id, Done, text));
            }
            let (swap, held) = typing.wear(&manner).unwrap();
            assert_eq!((&*swap.from, &*swap.to), (heard, worn));
            typing.retell(&swap.to, held);
            assert_eq!(typing.wear(&manner), None);
            // 되돌리면 들은 그대로이고, 다시 바꾸지 않는다.
            assert_eq!(typing.untidy().unwrap().to, heard);
            typing.revert();
            assert_eq!((typing.typed(), typing.wear(&manner)), (heard, None));
        }
        // 손을 댔거나 아직 받아쓰는 글은 그대로 둔다.
        let mut typing = Typing::new("", bare, 0);
        typing.update(&segment(0, Done, "벌써 먹었어."));
        let mut waits = typing.clone();
        waits.update(&segment(1, Queued, ""));
        typing.hand("가", true);
        assert_eq!((typing.wear(&manner), waits.wear(&manner)), (None, None));
    }

    /// 배운 것이 없거나 뒤에 글이 있으면 글을 다시 넣지 않는다. 다시 넣으면 뒤와 띄운 것이 없어진다.
    #[test]
    fn a_text_the_manner_does_not_change_is_left_alone() {
        let mut learned = Manner::default();
        (0..30).for_each(|_| ["다 왔오...", "내일 봐용~"].iter().for_each(|text| learned.count(text)));
        let bare = Field { marks: Marks::ENDS, drops_stop: true, ..SENTENCE };
        let fields = [SENTENCE, bare, Field { lines: false, ..SENTENCE }, Field { lines: false, ..bare }];
        let says: [&[&str]; 5] = [
            &["벌써 먹었어."],
            &["이제 나왔어.", "내일 봐요."],
            &["할 일은 세 가지야.\n1. 청소\n2. 빨래\n3. 장보기"],
            &["할 일은 세 가지야.\n1. 청소\n2. 빨래\n3. 장보기", "그리고 내일 봐요."],
            &["내일 봐!", "언제 와?"],
        ];
        for (field, says) in fields.into_iter().flat_map(|field| says.map(|says| (field, says))) {
            for before in ["", "앞말", "앞말 ", "앞말.", "앞말\n", "1. 우유\n2. 빵"] {
                for after in ["", "뒷말", " 뒷말", "\n뒷말", ".", " "] {
                    let around = Around::new(before.to_owned(), after.to_owned());
                    let mut typing = Typing::new(around, field, 0);
                    for (id, text) in (0..).zip(says) {
                        typing.update(&segment(id, Done, text));
                    }
                    assert_eq!(typing.wear(&Manner::default()), None, "{before:?} {says:?} {after:?}");
                    if !after.trim().is_empty() {
                        assert_eq!(typing.wear(&learned), None, "{before:?} {says:?} {after:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_very_word_that_was_swapped_goes_back() {
        let made = |id: i32, said: &str, swaps: &[(usize, &'static str)]| {
            let mut segment = Segment { id, state: Done, text: said.to_owned(), ..Segment::default() };
            if !swaps.is_empty() {
                fix::swap(&mut segment, said, swaps.iter().map(|&(at, now)| (at..at + 1, now)), fix::By::Listed);
            }
            segment
        };
        /// 구간의 글과 바꾼 낱말의 차례, 바꾼 말.
        type Said = (&'static str, Vec<(usize, &'static str)>);
        let cases: [(&str, Vec<Said>); 8] = [
            ("뒤에 같은 말", vec![("커스터머 얘기를 봐요.", vec![(0, "customer")]), ("customer 말고요.", vec![])]),
            ("앞 구간에 같은 말", vec![("customer 말고요.", vec![]), ("커스터머 얘기를 봐요.", vec![(0, "customer")])]),
            ("같은 구간의 앞에 같은 말", vec![("customer 말고 커스터머 얘기를 봐요.", vec![(2, "customer")])]),
            ("더 긴 낱말의 일부", vec![("apple 말고 앱 얘기를 봐요.", vec![(2, "app")])]),
            ("더 긴 낱말의 일부, 앞 구간", vec![("applet 봐요.", vec![]), ("앱 얘기를 봐요.", vec![(0, "app")])]),
            ("같은 짝이 두 번", vec![("앱 하고 앱 얘기를 봐요.", vec![(0, "app"), (2, "app")])]),
            ("조사가 붙음", vec![("커스터머가 왔어요.", vec![(0, "customer가")])]),
            ("한글로 바꿈", vec![("회이를 해요. 회의를 해요.", vec![(0, "회의를")])]),
        ];
        for (name, segments) in cases {
            for tidies in [false, true] {
                let mut typing = Typing::new("", SENTENCE, 0).tidy(tidies);
                let mut heard = Vec::new();
                for (id, (said, swaps)) in (0..).zip(&segments) {
                    typing.update(&made(id, said, swaps));
                    typing.confirm();
                    heard.push(*said);
                }
                let (wanted, got) = (heard.join(" "), typing.untidy().map(|swap| swap.to));
                assert_eq!(got.as_deref(), Some(&*wanted), "{name} tidies={tidies} {}", typing.typed());
            }
        }
    }

    #[test]
    fn a_swapped_word_goes_back_in_the_sentence_it_was_said_in() {
        let swapped = |id: i32, said: &str, at: usize, now: &str| {
            let mut segment = Segment { id, state: Done, text: said.to_owned(), ..Segment::default() };
            fix::swap(&mut segment, said, [(at..at + 1, now)], fix::By::Listed);
            segment
        };
        // 같은 문장을 한 번은 영어로, 한 번은 한글로 적었다. 부호를 빼고 넣고, 가운데를 정리했다.
        let field = Field { marks: Marks::ENDS, drops_stop: true, ..SENTENCE };
        for field in [SENTENCE, field] {
            let mut typing = Typing::new("앱 메모: ", field, 0).tidy(true);
            let plain = |id: i32, text: &str| Segment { id, state: Done, text: text.to_owned(), ..Segment::default() };
            typing.update(&plain(0, "app 얘기를 봐요."));
            typing.update(&swapped(1, "음 \"앱,\" 얘기를 봐요.", 1, "\"app,\""));
            typing.replace(1, "app 얘기를 봐요. app 얘기를 봐요.");
            typing.confirm();
            typing.update(&plain(2, "app 얘기를 봐요."));
            typing.confirm();
            let heard: String = letters(&typing.untidy().unwrap().to).into_iter().map(|(_, c)| c).collect();
            assert_eq!(heard, "app얘기를봐요음앱얘기를봐요app얘기를봐요");
        }
    }

    /// 같은 말이 여러 번 나오는 글에서, 확정하고 다듬고 나누는 차례를 바꿔 가며 되돌린다.
    #[test]
    fn swapped_words_go_back_in_any_order() {
        const WORDS: [&str; 6] = ["app", "앱", "applet", "음", "봐요", "app,"];
        let mut seed = 1_u32;
        let mut pick = |most: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % most
        };
        let fields = [SENTENCE, Field { marks: Marks::ENDS, drops_stop: true, ..SENTENCE }];
        for round in 0..3_000 {
            let mut typing = Typing::new("", fields[round % 2], 0).tidy(pick(4) > 0);
            let (mut heard, mut steps) = (String::new(), Vec::new());
            for id in 0..1 + pick(5) as i32 {
                let words: Vec<&str> = (0..1 + pick(5)).map(|_| WORDS[pick(6) as usize]).collect();
                let said = words.join(" ") + ".";
                let (mut swaps, mut offers) = (Vec::new(), false);
                for (at, word) in words.iter().enumerate() {
                    if *word == "앱" && pick(3) > 0 {
                        swaps.push((at..at + 1, if at + 1 == words.len() { "app." } else { "app" }));
                    }
                    offers |= *word == "음";
                }
                let mut segment = Segment { id, state: Done, text: said.clone(), ..Segment::default() };
                fix::swap(&mut segment, &said, swaps, fix::By::Listed);
                let [heard_as, now] = ["음", "Hmm"].map(str::to_owned);
                let offer = Offer { heard: heard_as.clone(), text: now.clone(), wrong: heard_as, right: now };
                segment.offers.extend(offers.then_some(offer));
                steps.push(format!("{said} > {}", segment.text));
                heard += &said;
                typing.update(&segment);
                match pick(5) {
                    0 | 1 => drop(typing.confirm()),
                    2 => drop(typing.keep_last_sentence(id)),
                    3 => {
                        if let Some(bundle) = typing.bundle() {
                            typing.replace(bundle.last, &bundle.text.replace("음 ", ""));
                        }
                    }
                    _ => {}
                }
                // 제안은 글이 모두 들어간 뒤에만 있다.
                if pick(2) == 0
                    && let Some(offer) = typing.offer().cloned()
                {
                    let to = typing.offering(&offer).unwrap().to;
                    typing.take(&offer, &to);
                    steps.push(format!("taken > {to}"));
                }
            }
            typing.confirm();
            let swapped = typing.swaps().next().is_some();
            let back = typing.untidy().map_or_else(|| typing.typed().to_owned(), |swap| swap.to);
            let bare = |text: &str| letters(text).into_iter().map(|(_, c)| c).collect::<String>();
            assert_eq!(bare(&back), bare(&heard), "{round} {swapped} {steps:?}");
        }
    }

    #[test]
    fn a_word_the_app_swapped_goes_back_with_the_undo() {
        let swapped = |id: i32, said: &str, heard: &str, now: &str| {
            let mut segment = Segment { id, state: Done, text: said.to_owned(), ..Segment::default() };
            let at = said.split_whitespace().position(|word| word == heard).unwrap();
            fix::swap(&mut segment, said, [(at..at + 1, now)], fix::By::Listed);
            segment
        };
        let mut typing = Typing::new("", SENTENCE, 0).tidy(true);
        typing.update(&swapped(0, "음 커스터머 피드백을 봐요.", "커스터머", "customer"));
        assert_eq!(typing.confirm().len(), 1);
        typing.update(&swapped(1, "customer 말고 유저 얘기도 봐요.", "유저", "user"));
        typing.confirm();
        // 정리하지 않아도 되돌릴 수 있다. 사용자가 영어로 말한 것은 그대로 둔다.
        let heard = "음 커스터머 피드백을 봐요. customer 말고 유저 얘기도 봐요.";
        assert_eq!(typing.untidy().unwrap().to, heard);
        // 정리한 뒤에도 들은 그대로 돌아간다. 정리는 바꾼 글에서 다시 한다.
        assert!(typing.told().starts_with("음 customer"));
        typing.retell("customer 피드백과 user 얘기를 봐요.", None);
        assert_eq!(typing.untidy().unwrap().to, heard);
        let pairs = [("커스터머", "customer"), ("유저", "user")];
        assert!(typing.swaps().map(|(wrong, right)| (&**wrong, &**right)).eq(pairs));
        typing.revert();
        assert_eq!((typing.typed(), typing.untidy()), (heard, None));
        assert_eq!(typing.swaps().count(), 0);
        // 앞의 글을 잊으면 그 낱말도 잊는다.
        typing.follow("");
        typing.update(&swapped(2, "커스터머 얘기예요.", "커스터머", "customer"));
        typing.confirm();
        typing.moved("");
        assert_eq!((typing.untidy(), typing.swaps().count()), (None, 0));
    }

    #[test]
    fn a_word_swapped_for_a_listed_one_goes_back_with_the_undo() {
        let text = "음 꽈리고추 볶음이 맛있어요.";
        let [wrong, right] = ["과리고추", "꽈리고추"].map(str::to_owned);
        let offer = Offer { heard: wrong.clone(), text: right.clone(), wrong, right };
        let heard = "음 과리고추 볶음이 맛있어요.";
        let offers = vec![offer.clone()];
        let mut segment = Segment { state: Done, text: heard.to_owned(), offers, ..Segment::default() };
        assert_eq!(fix::take(&mut segment, &offer), 1);
        let mut typing = Typing::new("", SENTENCE, 0).tidy(true);
        typing.update(&segment);
        typing.confirm();
        // 입력란에는 바꾼 글이 들어가고, 정리하지 않았어도 들은 말로 돌아간다.
        assert_eq!(typing.typed(), text);
        assert_eq!(typing.untidy().unwrap().to, heard);
        typing.retell("꽈리고추 볶음이 맛있어요.", None);
        assert_eq!(typing.untidy().unwrap().to, heard);
        typing.revert();
        assert_eq!((typing.typed(), typing.untidy()), (heard, None));
    }

    #[test]
    fn a_word_taken_from_an_offer_goes_back_with_the_undo() {
        let offer = |heard: &str, text: &str, wrong: &str, right: &str| {
            let [heard, text, wrong, right] = [heard, text, wrong, right].map(str::to_owned);
            Offer { heard, text, wrong, right }
        };
        let said = |id: i32, text: &str, offers: Vec<Offer>| Segment {
            id,
            state: Done,
            text: text.to_owned(),
            offers,
            ..Segment::default()
        };
        let mut typing = Typing::new("", SENTENCE, 0).tidy(true);
        let (word, name) =
            (offer("헥사곤이", "Hexagon이", "헥사곤", "Hexagon"), offer("김민수가", "김민서가", "김민수", "김민서"));
        typing.update(&said(0, "헥사곤이 빨라요.", vec![word.clone()]));
        assert_eq!(typing.offer(), None, "the text is not confirmed yet");
        typing.update(&said(1, "음 김민수가 헥사곤을 써요.", vec![name.clone(), word.clone()]));
        typing.confirm();
        assert_eq!(typing.offer(), Some(&word));
        // 앞뒤의 구간에 있는 같은 말을 모두 바꾼다.
        let swap = typing.offering(&word).unwrap();
        assert_eq!(swap.to, "Hexagon이 빨라요. 음 김민수가 Hexagon을 써요.");
        typing.take(&word, &swap.to);
        assert_eq!((typing.typed(), typing.offer()), (&*swap.to, Some(&name)));
        assert!(typing.told().starts_with("Hexagon이"));
        // 다듬으면서 조사가 바뀌어도 찾는다.
        typing.retell("Hexagon이 빨라요. 김민수는 Hexagon을 써요.", None);
        let swap = typing.offering(&name).unwrap();
        assert_eq!(swap.to, "Hexagon이 빨라요. 김민서는 Hexagon을 써요.");
        typing.take(&name, &swap.to);
        // 되돌리면 잊을 짝은 고른 짝 그대로다.
        let pairs = [("헥사곤", "Hexagon"), ("김민수", "김민서"), ("헥사곤", "Hexagon")];
        let noted = typing.swaps().map(|(wrong, right)| (&**wrong, &**right));
        assert!(noted.eq(pairs), "{:?}", typing.swaps().collect::<Vec<_>>());
        assert_eq!(typing.untidy().unwrap().to, "헥사곤이 빨라요. 음 김민수가 헥사곤을 써요.");
        typing.revert();
        assert_eq!((typing.typed(), typing.offer()), ("헥사곤이 빨라요. 음 김민수가 헥사곤을 써요.", None));
    }

    #[test]
    fn an_offer_goes_away_when_the_text_does() {
        let offer = Offer {
            heard: "김민수가".to_owned(),
            text: "김민서가".to_owned(),
            wrong: "김민수".to_owned(),
            right: "김민서".to_owned(),
        };
        let typing = || {
            let mut typing = Typing::new("", SENTENCE, 0);
            let text = "김민수가 왔어요.".to_owned();
            typing.update(&Segment { state: Done, text, offers: vec![offer.clone()], ..Segment::default() });
            assert_eq!(typing.offer(), Some(&offer));
            typing
        };
        let ways: [fn(&mut Typing); 4] = [
            |typing| typing.moved("다른 글"),
            |typing| typing.follow(""),
            |typing| typing.rewrite("손으로 고친 글", None),
            Typing::forget_offers,
        ];
        for way in ways {
            let mut typing = typing();
            way(&mut typing);
            assert_eq!(typing.offer(), None);
        }
    }

    #[test]
    fn a_segment_is_composed_until_it_is_final() {
        let mut typing = Typing::new("", SENTENCE, 0);
        assert_eq!(typing.update(&segment(3, Listening, "")), []);
        assert_eq!(typing.update(&segment(3, Listening, "내일 세")), [compose("내일 세")]);
        // 같은 글이 다시 오면 입력란을 건드리지 않는다.
        assert_eq!(typing.update(&segment(3, Queued, "내일 세")), []);
        assert_eq!(typing.update(&segment(3, Done, "내일 세 시에 봐요.")), [commit("내일 세 시에 봐요.")]);
        // 확정된 뒤에 단어 타임스탬프와 화자가 붙어도 글은 그대로다.
        assert_eq!(typing.update(&segment(3, Done, "내일 세 시에 봐요.")), []);
        assert_eq!(typing.typed(), "내일 세 시에 봐요.");
    }

    #[test]
    fn segments_are_typed_in_the_order_they_were_spoken() {
        let mut typing = Typing::new(Some('요'), SENTENCE, 0);
        typing.update(&segment(0, Queued, "하나"));
        assert_eq!(typing.update(&segment(1, Listening, "둘")), [compose(" 하나 둘")]);
        assert_eq!(typing.update(&segment(1, Done, "둘.")), [compose(" 하나 둘.")]);
        assert_eq!(typing.update(&segment(0, Done, "하나.")), [commit(" 하나."), commit(" 둘.")]);
    }

    #[test]
    fn unheard_segments_leave_nothing() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Listening, "음"));
        assert_eq!(typing.update(&segment(0, Empty, "")), [compose("")]);
        typing.update(&segment(1, Listening, "아"));
        assert_eq!(typing.drop(1), [compose("")]);
        assert_eq!(typing.update(&segment(2, Done, "네.")), [commit("네.")]);
    }

    #[test]
    fn a_tidied_text_stays_when_one_of_its_segments_is_dropped() {
        let start = || {
            let mut typing = Typing::new("", SENTENCE, 0).tidy(true);
            typing.update(&segment(0, Done, "내일 봐요. 우산도"));
            typing.update(&segment(1, Done, "챙겨요, 꼭."));
            assert_eq!(typing.replace(1, "내일 봐요. 우산 챙겨요."), [compose("내일 봐요. 우산 챙겨요.")]);
            typing
        };
        for id in [0, 1] {
            let mut typing = start();
            assert_eq!(typing.drop(id), []);
            assert_eq!(typing.confirm(), [Edit::Settle]);
            assert_eq!(typing.typed(), "내일 봐요. 우산 챙겨요.");
            // 앞의 문장을 확정하고 남은 문장도 두 구간의 글이다.
            let mut typing = start();
            assert_eq!(typing.keep_last_sentence(1), [commit("내일 봐요."), compose(" 우산 챙겨요.")]);
            assert_eq!(typing.drop(id), []);
            assert_eq!(typing.composed(), " 우산 챙겨요.");
        }
    }

    #[test]
    fn a_sentence_lost_while_the_screen_turned_is_typed_again() {
        // 화면을 돌리자 앱이 확정한 글만 새 칸으로 옮겼다.
        for last in ["둘", "둘 셋"] {
            let mut typing = Typing::new("", SENTENCE, 0);
            typing.update(&segment(0, Done, "하나."));
            typing.update(&segment(1, Queued, "둘"));
            assert_eq!(typing.rejoin(SENTENCE, Reading::Text("하나."), None, 2), Some(vec![compose(" 둘")]));
            assert_eq!(typing.update(&segment(1, Done, last)), [commit(&format!(" {last}"))]);
            assert_eq!(typing.typed(), format!("하나. {last}"));
        }
    }

    #[test]
    fn a_broken_off_text_is_continued_without_a_stop() {
        let say = |texts: &[&str]| {
            let mut typing = Typing::new("", Field { drops_stop: true, ..SENTENCE }, 0);
            for (id, text) in (0..).zip(texts) {
                typing.update(&segment(id, Done, text));
            }
            typing.typed().to_owned()
        };
        assert_eq!(say(&["저는 다음 주부터.", "재택근무라서 못 가요."]), "저는 다음 주부터 재택근무라서 못 가요");
        assert_eq!(say(&["내일 봐요.", "네."]), "내일 봐요. 네");
        // 말로 고친 글도 같다.
        let typing = Typing::new("", Field { drops_stop: true, ..SENTENCE }, 0);
        assert_eq!(typing.trimmed("저는 다음 주부터."), ("저는 다음 주부터".to_owned(), None));
        assert_eq!(typing.trimmed("내일 봐요."), ("내일 봐요".to_owned(), Some('.')));
    }

    #[test]
    fn text_is_spaced_like_the_text_before_it() {
        let typed = |before: char, text: &str| Typing::new(Some(before), SENTENCE, 0).update(&segment(0, Done, text));
        assert_eq!(typed('.', "네."), [commit(" 네.")]);
        assert_eq!(typed(' ', "네."), [commit("네.")]);
        assert_eq!(typed('\n', "네."), [commit("네.")]);
        assert_eq!(typed('(', "네."), [commit("네.")]);
        assert_eq!(['#', '@', '/'].map(|before| typed(before, "여행")), std::array::from_fn(|_| [commit("여행")]));
        assert_eq!(typed('。', "はい。"), [commit("はい。")]);
    }

    #[test]
    fn speech_inside_a_sentence_is_joined_when_it_is_final() {
        let around = |before: &str, after: &str| Around::new(before.to_owned(), after.to_owned());
        let mut typing = Typing::new(around("오늘 ", "회의해요"), SENTENCE, 0);
        assert_eq!(typing.update(&segment(0, Queued, "오후에.")), [compose("오후에")]);
        assert_eq!(typing.update(&segment(1, Listening, "두 시")), [compose("오후에 두 시")]);
        // 뒤에 말한 글이 더 있으면 뒤를 띄우지 않는다.
        assert_eq!(typing.update(&segment(0, Done, "오후에.")), [commit("오후에"), compose(" 두 시")]);
        assert_eq!(typing.update(&segment(1, Done, "두 시에.")), [commit(" 두 시에 ")]);
        assert_eq!(typing.update(&segment(2, Done, "모여서.")), [commit("모여서 ")]);
        // 지우면 붙인 공백도 함께 없어진다.
        assert_eq!(typing.retract(), [Edit::Remove("오후에 두 시에 모여서 ".to_owned())]);
    }

    #[test]
    fn speech_after_a_list_starts_a_new_line() {
        const LIST: &str = "할 일은 세 가지야.\n1. 청소\n2. 빨래\n3. 장보기";
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, LIST));
        assert_eq!(typing.update(&segment(1, Listening, "그리고 내일")), [compose("\n그리고 내일")]);
        assert_eq!(typing.update(&segment(1, Done, "그리고 내일 봐요.")), [commit("\n그리고 내일 봐요.")]);
        assert_eq!(typing.update(&segment(2, Done, "네.")), [commit(" 네.")]);
        // 나열이 다음 구간까지 이어진다.
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, LIST));
        assert_eq!(typing.update(&segment(1, Done, "넷째, 운동.")), [commit("\n4. 운동")]);
        assert_eq!(typing.update(&segment(2, Done, "끝.")), [commit("\n끝.")]);
        // 손으로 줄을 바꿨거나 한 줄만 적는 곳이면 더 바꾸지 않는다.
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, LIST));
        typing.moved("\n");
        assert_eq!(typing.update(&segment(1, Done, "네.")), [commit("네.")]);
        let mut typing = Typing::new("", Field { lines: false, ..SENTENCE }, 0);
        typing.update(&segment(0, Done, LIST));
        assert_eq!(typing.update(&segment(1, Done, "네.")), [commit(" 네.")]);
    }

    #[test]
    fn speech_goes_on_from_a_list_written_before_listening() {
        const ITEMS: &str = "장보기\n1. 우유\n2. 빵\n3. 달걀";
        let say = |before: &str, after: &str, said: &[&str]| {
            let mut typing = Typing::new(Around::new(before.to_owned(), after.to_owned()), SENTENCE, 0);
            let edits = (0..).zip(said).flat_map(|(id, text)| typing.update(&segment(id, Done, text)));
            let texts = edits.map(|edit| if let Edit::Commit(text) = edit { text } else { panic!("{edit:?}") });
            texts.collect::<String>()
        };
        assert_eq!(say(ITEMS, "", &["그리고 약국도 들러야 해."]), "\n그리고 약국도 들러야 해.");
        assert_eq!(say(ITEMS, "", &["넷째, 운동.", "다섯째, 청소.", "끝."]), "\n4. 운동\n5. 청소\n끝.");
        // 아래에 다른 글이 있어도 항목의 끝이다.
        assert_eq!(say(ITEMS, "", &["넷째 운동.", "넷째 딸."]), "\n4. 운동\n넷째 딸.");
        assert_eq!(say(ITEMS, "\n메모 끝", &["넷째, 운동."]), "\n4. 운동");
        // 이미 줄을 바꿨으면 더 바꾸지 않고, 빈 줄을 두었으면 목록과 상관없는 글이다.
        assert_eq!(say(&format!("{ITEMS}\n"), "", &["넷째, 운동.", "끝."]), "4. 운동\n끝.");
        assert_eq!(say(&format!("{ITEMS}\n\n"), "", &["넷째, 운동."]), "넷째, 운동.");
        // 항목의 가운데이거나, 항목에 이어 적으려고 띄우거나 쉼표를 찍은 자리에는 그대로 넣는다.
        assert_eq!(say("1. 우유\n2. 빵 ", "세 개", &["식빵."]), "식빵 ");
        assert_eq!(say(&format!("{ITEMS} "), "", &["열 개."]), "열 개.");
        assert_eq!(say(&format!("{ITEMS},"), "", &["열 개."]), " 열 개.");
        assert_eq!(say("1. 우유\n2. 빵\n3. ", "", &["달걀."]), "달걀.");
        // 목록이 아니다.
        assert_eq!(say("2026. 12월", "", &["네."]), " 네.");
        assert_eq!(say("1. 우유\n3. 빵", "", &["네."]), " 네.");
        // 항목이 길어도 앞 항목의 번호까지 본다.
        let long = format!("1. {}\n2. {}", "가".repeat(80), "나".repeat(80));
        assert_eq!(say(&long, "", &["셋째, 달걀."]), "\n3. 달걀");
        // 한 줄만 적는 곳이면 그대로 잇는다.
        let mut typing = Typing::new(ITEMS, Field { lines: false, ..SENTENCE }, 0);
        assert_eq!(typing.update(&segment(0, Done, "네.")), [commit(" 네.")]);
    }

    #[test]
    fn speech_after_a_dashed_list_put_by_the_app_starts_a_new_line() {
        const ITEMS: &str = "장보기\n- 우유\n- 빵";
        // 말한 글을 정리해 목록으로 바꿨다. 이어 말한 글을 항목으로 바꾸지는 않는다.
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, "우유랑 빵 사기."));
        typing.rewrite(ITEMS, None);
        assert_eq!(typing.update(&segment(1, Listening, "그리고")), [compose("\n그리고")]);
        assert_eq!(typing.update(&segment(1, Done, "그리고 약국도.")), [commit("\n그리고 약국도.")]);
        assert_eq!(typing.update(&segment(2, Done, "네.")), [commit(" 네.")]);
        // 한 줄만 적는 곳이면 그대로 잇는다.
        let mut typing = Typing::new("", Field { lines: false, ..SENTENCE }, 0);
        typing.update(&segment(0, Done, "우유랑 빵 사기."));
        typing.rewrite(ITEMS, None);
        assert_eq!(typing.update(&segment(1, Done, "네.")), [commit(" 네.")]);
        // 손으로 적은 목록에서는 마지막 항목에 잇는다. 듣는 동안 적은 것도 같다.
        for before in [ITEMS, "- 우유", "1. 청소\n   - 거실"] {
            let mut typing = Typing::new(before, SENTENCE, 0);
            assert_eq!(typing.update(&segment(0, Done, "네.")), [commit(" 네.")], "{before}");
        }
        let mut typing = Typing::new("장보기\n", SENTENCE, 0);
        typing.update(&segment(0, Listening, ""));
        typing.hand("- 빵", true);
        typing.update(&segment(0, Empty, ""));
        assert_eq!(typing.update(&segment(1, Done, "두 봉지.")), [commit(" 두 봉지.")]);
    }

    #[test]
    fn speech_is_kept_apart_from_the_text_after_it() {
        let middle = |before: &str| Typing::new(Around::new(before.to_owned(), "회의해요".to_owned()), SENTENCE, 0);
        // 뒤에 한 간투어나 소음이 없어지면 앞의 글이 끝이 된다.
        for noise in [true, false] {
            let mut typing = middle("오늘 ");
            typing.update(&segment(0, Queued, "오후에"));
            typing.update(&segment(1, Queued, "음"));
            assert_eq!(typing.update(&segment(0, Done, "오후에.")), [commit("오후에"), compose(" 음")]);
            let edits = if noise { typing.drop(1) } else { typing.update(&segment(1, Empty, "")) };
            assert_eq!(edits, [compose(""), commit(" ")]);
            assert_eq!(typing.typed(), "오후에 ");
            assert_eq!(typing.update(&segment(2, Done, "모두.")), [commit("모두 ")]);
        }
        // 손으로 친 문장 부호는 앞의 글에 붙고, 띄운 것은 그 뒤로 간다.
        let mut typing = middle("오늘 ");
        assert_eq!(typing.update(&segment(0, Done, "오후에.")), [commit("오후에 ")]);
        assert_eq!(typing.hand(",", true), [Edit::Remove(" ".to_owned()), commit(","), commit(" ")]);
        assert_eq!(typing.update(&segment(1, Done, "모두.")), [commit("모두 ")]);
        assert_eq!(typing.retract(), [Edit::Remove("오후에, 모두 ".to_owned())]);
        let mut typing = middle("");
        assert_eq!(typing.update(&segment(0, Done, "네.")), [commit("네. ")]);
        // 글이 아직 없는 구간이 기다리고 있어도 같다.
        typing.update(&segment(1, Queued, ""));
        assert_eq!(typing.hand("?", true), [Edit::Remove(". ".to_owned()), compose("?")]);
        assert_eq!(typing.update(&segment(1, Empty, "")), [commit("?"), commit(" ")]);
        // 손으로 다른 글을 이어 쳤으면 사이를 띄우지 않는다.
        let mut typing = middle("오늘 ");
        typing.update(&segment(0, Queued, "오후에"));
        typing.hand("도", true);
        assert_eq!(typing.update(&segment(0, Done, "오후에.")), [commit("오후에"), commit("도")]);
    }

    #[test]
    fn a_text_the_app_changed_is_not_typed_twice() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Queued, "천"));
        typing.reopen(SENTENCE, Reading::Text("천"), 1);
        assert_eq!(typing.update(&segment(0, Queued, "천 원")), [Edit::Retake("천".to_owned()), compose("천 원")]);
        // 앱이 "천"을 "1,000"으로 바꿔 두어 지우지 못했다.
        typing.lose();
        assert_eq!(typing.update(&segment(0, Done, "천 원.")), []);
        typing.follow("1,000");
        assert_eq!(typing.update(&segment(1, Done, "네.")), [commit(" 네.")]);
    }

    #[test]
    fn speech_goes_on_after_a_rewritten_text() {
        let mut typing = Typing::new("네.", SENTENCE, 0);
        typing.update(&segment(0, Done, "목요일에 봐요."));
        typing.rewrite(" 금요일에 봐요.", None);
        assert_eq!(typing.typed(), " 금요일에 봐요.");
        assert!(typing.is_at("네. 금요일에 봐요."));
        assert_eq!(typing.update(&segment(1, Done, "좋아요.")), [commit(" 좋아요.")]);
        assert_eq!(typing.retract(), [Edit::Remove(" 금요일에 봐요. 좋아요.".to_owned())]);
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, &"가".repeat(100)));
        typing.rewrite("나", None);
        assert_eq!(typing.update(&segment(1, Done, "네.")), [commit(" 네.")]);
        // 지시로 한 말은 넣지 않는다.
        typing.end();
        assert_eq!(typing.update(&segment(2, Done, "네를 아니요로 바꿔.")), []);
        // 넣지 않은 마침표는 고친 글의 뒤에도 이어진다. 글을 모두 뺐으면 없어진다.
        for (text, next) in [("금요일에 봐요", ". 좋아요"), ("", "좋아요")] {
            let mut typing = Typing::new("", BARE, 0);
            typing.update(&segment(0, Done, "목요일에 봐요."));
            let (text, held) = typing.trimmed(text);
            typing.rewrite(&text, held);
            assert_eq!(typing.update(&segment(1, Done, "좋아요.")), [commit(next)]);
        }
    }

    #[test]
    fn a_fixed_text_ends_without_a_full_stop() {
        let mut typing = Typing::new("", BARE, 0);
        typing.update(&segment(0, Done, "오늘 못 가요."));
        typing.update(&segment(1, Done, "내일 봐요."));
        let (typed, before) = (typing.typed().to_owned(), typing.unsaid());
        assert_eq!((typed.as_str(), before), ("오늘 못 가요. 내일 봐요", Some('.')));
        // "내일 봐요 빼"
        assert_eq!(typing.trimmed("오늘 못 가요."), ("오늘 못 가요".to_owned(), Some('.')));
        typing.rewrite("오늘 못 가요", Some('.'));
        typing.rewrite(&typed, before);
        assert!(!typing.has_ended());
        assert_eq!(typing.update(&segment(2, Done, "좋아요.")), [commit(". 좋아요")]);
        typing.end();
        assert!(typing.has_ended());
        assert_eq!((typing.left("네"), typing.left("네."), typing.left("")), (Some('.'), None, None));
        // 설정을 껐으면 그대로 둔다.
        assert_eq!(Typing::new("", SENTENCE, 0).trimmed("네."), ("네.".to_owned(), None));
    }

    #[test]
    fn a_cleared_field_is_noticed() {
        let mut typing = Typing::new("안녕 ", SENTENCE, 0);
        typing.update(&segment(0, Done, "네."));
        assert!(typing.is_at("안녕 네."));
        for before in ["", "안녕 네", "안녕 네. ", "네.", "동네."] {
            assert!(!typing.is_at(before), "{before}");
        }
        // 말한 글이 없으면 앞을 다시 읽어야 한다.
        assert!(!Typing::new("", SENTENCE, 0).is_at(""));
        // 읽는 길이보다 길게 말했다.
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, &"가".repeat(100)));
        assert!(typing.is_at(&"가".repeat(BEFORE)) && !typing.is_at("가"));
    }

    #[test]
    fn a_silent_mark_leaves_nothing_and_a_full_width_stop_is_replaced() {
        let mut typing = Typing::new("", SENTENCE, 0);
        assert_eq!(typing.update(&segment(0, Done, ".")), []);
        assert!(!typing.expects(0));
        typing.update(&segment(1, Done, "はい。"));
        assert_eq!(typing.hand("?", true), [Edit::Remove("。".to_owned()), commit("?")]);
        assert_eq!(typing.typed(), "はい?");
    }

    #[test]
    fn text_typed_by_hand_waits_behind_the_speech() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Queued, "내일 봐요"));
        assert_eq!(typing.hand("?", true), [compose("내일 봐요?")]);
        assert_eq!(typing.hand("ㅎ", false), [compose("내일 봐요?ㅎ")]);
        assert_eq!(typing.hand("하", false), [compose("내일 봐요?하")]);
        // 모델이 적은 마침표 대신 손으로 친 물음표가 남는다.
        let edits = typing.update(&segment(0, Done, "내일 봐요."));
        assert_eq!(edits, [commit("내일 봐요"), commit("?"), compose("하")]);
        assert_eq!(typing.hand("하", true), [commit("하")]);
        assert_eq!((typing.typed(), typing.speaks()), ("", false));
    }

    #[test]
    fn a_mark_typed_by_hand_replaces_the_full_stop_of_the_model() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, "갈까요."));
        assert_eq!(typing.hand("?", true), [Edit::Remove(".".to_owned()), commit("?")]);
        assert_eq!(typing.hand("!", true), [commit("!")]);
        assert_eq!(typing.typed(), "갈까요?!");
        // 그 사이에 커서를 옮겼으면 앞의 글을 고치지 않는다.
        typing.update(&segment(1, Done, "네."));
        typing.moved(Some('.'));
        assert_eq!(typing.hand("?", true), [commit("?")]);
    }

    #[test]
    fn unfinished_hand_typing_does_not_hold_the_speech() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Queued, "네"));
        typing.hand("ㅠ", false);
        assert_eq!(typing.update(&segment(1, Listening, "가요")), [compose("네ㅠ 가요")]);
        assert_eq!(typing.update(&segment(0, Done, "네.")), [commit("네."), commit("ㅠ"), compose(" 가요")]);
        assert_eq!(typing.update(&segment(1, Done, "가요.")), [commit(" 가요.")]);
        assert_eq!(typing.composed(), "");
    }

    #[test]
    fn erasing_counts_utf16_and_stops_at_the_speech() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Queued, "내일 봐요"));
        for text in ["가", "👍", "👨\u{200d}👩\u{200d}👧"] {
            typing.hand(text, true);
        }
        assert_eq!(typing.erase(8), Some(vec![compose("내일 봐요가👍")]));
        assert_eq!(typing.erase(2), Some(vec![compose("내일 봐요가")]));
        // 낱말을 통째로 지우는 길이에는 말한 글을 모르는 자판이 센 다른 글이 들어 있다.
        typing.hand("나", true);
        assert_eq!(typing.erase(4), Some(vec![compose("내일 봐요")]));
        assert_eq!(typing.erase(1), None);
    }

    #[test]
    fn a_letter_being_composed_is_kept_when_the_field_is_reopened() {
        let reopened = |reading, loose: bool| {
            let mut typing = Typing::new(Some(' '), SENTENCE, 0);
            typing.update(&segment(0, Queued, "네"));
            typing.hand("하", false);
            let edits = typing.reopen(SENTENCE, reading, 1);
            let retake = loose.then(|| Edit::Retake("네하".to_owned()));
            assert_eq!(typing.hand("ㄴ", false), Vec::from_iter(retake.into_iter().chain([compose("네하ㄴ")])));
            edits
        };
        assert_eq!(reopened(Reading::Text("앞의 글 네하"), true), [Edit::Settle]);
        assert_eq!(reopened(Reading::Told("앞의 글 네하"), false), []);
        assert_eq!(reopened(Reading::Untouched, false), []);
    }

    #[test]
    fn speech_does_not_follow_the_user_to_another_field() {
        let id = Site { package: "browser".to_owned(), field_id: 7, input_type: 0x1, secret: false };
        assert!(id.stays(&id.clone(), true) && !id.stays(&id.clone(), false));
        // 웹페이지에서는 다른 칸도 같은 칸을 다시 연 것으로 알린다.
        for next in [
            Site { package: "mail".to_owned(), ..id.clone() },
            Site { field_id: 8, ..id.clone() },
            Site { input_type: 0xe1, ..id.clone() },
            // 입력란은 그대로이고 앱이 기록하지 말라고만 바꿨다.
            Site { secret: true, ..id.clone() },
        ] {
            assert!(!id.stays(&next, true), "{next:?}");
        }
        // 새 칸에서 다시 듣기 시작해도 앞의 칸에 말하던 구간은 들어가지 않는다.
        let mut typing = Typing::new("", SENTENCE, 3);
        for id in [0, 2] {
            assert!(!typing.expects(id));
            assert_eq!(typing.update(&segment(id, Done, "내 비밀번호")), []);
        }
        assert_eq!(typing.update(&segment(3, Done, "네.")), [commit("네.")]);
    }

    /// 화면을 돌리는 동안 앱과 시스템이 하는 일.
    #[derive(Clone, Copy, Debug)]
    enum Step {
        /// 키보드의 화면을 새로 만들어 같은 입력란을 연다.
        Turn,
        Close,
        /// 이 글이 커서 앞에 있는 칸을 연다.
        Open(&'static str),
        /// 비밀번호 칸을 연다.
        Secret,
        Wait(u64),
    }

    /// 순서대로 한 뒤에도 받아쓰기가 이어지면, 구간 0이 "네."로 확정될 때 입력란에 하는 일.
    fn turned(mut typing: Typing, steps: &[Step]) -> Option<Vec<Edit>> {
        let site = Site { package: "contacts".to_owned(), field_id: 7, input_type: 0x1, secret: false };
        let (mut turn, mut now) = (Turn::default(), 1000);
        for &step in steps {
            match step {
                Step::Turn => {
                    turn.begin(now);
                    turn.open(now);
                    typing.reopen(SENTENCE, Reading::Untouched, 1);
                }
                Step::Close if turn.close(now) => {}
                Step::Close => return None,
                Step::Open(before) => {
                    if !site.stays(&site, turn.open(now)) {
                        return None;
                    }
                    typing.rejoin(SENTENCE, Reading::Text(before), None, 1)?;
                }
                Step::Secret => {
                    let next = Site { secret: true, ..site.clone() };
                    assert!(!site.stays(&next, turn.open(now)));
                    return None;
                }
                Step::Wait(ms) => {
                    now += ms;
                    if turn.lapsed(now) {
                        return None;
                    }
                }
            }
        }
        Some(typing.update(&segment(0, Done, "네.")))
    }

    #[test]
    fn speech_goes_on_when_the_app_is_rebuilt_after_a_turn() {
        use Step::{Close, Open, Secret, Turn, Wait};
        let speaking = |before: &str, text: &str| {
            let mut typing = Typing::new(before, SENTENCE, 0);
            typing.update(&segment(0, Listening, text));
            typing
        };
        let retake = |old: &str, new: &str| Some(vec![Edit::Retake(old.to_owned()), commit(new)]);
        // 앱이 화면을 다시 만들지 않는다.
        assert_eq!(turned(speaking("", "네"), &[Turn]), Some(vec![commit("네.")]));
        // 글이 그대로 옮겨졌다. 새 입력란에서는 밑줄이 풀려 있다.
        assert_eq!(turned(speaking("", "네"), &[Turn, Wait(2400), Close, Open("네")]), retake("네", "네."));
        assert_eq!(turned(speaking("앞", "네"), &[Turn, Close, Wait(900), Open("앞 네")]), retake(" 네", " 네."));
        // 두 번 열거나, 돌렸다가 바로 되돌린다.
        assert_eq!(turned(speaking("", "네"), &[Turn, Close, Open("네"), Close, Open("네")]), retake("네", "네."));
        assert_eq!(turned(speaking("", "네"), &[Turn, Close, Turn, Close, Open("네")]), retake("네", "네."));
        // 보여 주던 글이 옛 입력란으로 가서 없어졌거나, 아직 넣은 글이 없다.
        for text in ["네", ""] {
            assert_eq!(turned(speaking("앞", text), &[Turn, Close, Open("앞")]), Some(vec![commit(" 네.")]));
            assert_eq!(turned(speaking("", text), &[Turn, Close, Open("")]), Some(vec![commit("네.")]));
        }
        // 다른 칸이거나, 비밀번호 칸이거나, 돌리지 않았거나, 너무 늦었다.
        for steps in [
            &[Turn, Close, Open("다른 칸")][..],
            &[Turn, Close, Open("다른 칸의 네")],
            &[Turn, Close, Secret],
            &[Turn, Close, Open("네"), Close, Secret],
            &[Close, Open("네")],
            &[Open("네")],
            &[Turn, Wait(TURN), Close, Open("네")],
            &[Turn, Close, Wait(HELD), Open("네")],
        ] {
            assert_eq!(turned(speaking("", "네"), steps), None, "{steps:?}");
        }
        assert_eq!(turned(speaking("", ""), &[Turn, Close, Open("다른 칸")]), None);
        assert_eq!(turned(speaking("앞", ""), &[Turn, Close, Open("")]), None);
        // 읽지 못하면 다른 칸일 수 있다.
        assert_eq!(speaking("", "네").rejoin(SENTENCE, Reading::Failed, None, 1), None);
    }

    #[test]
    fn speech_that_went_to_the_old_screen_is_typed_again() {
        let mut typing = Typing::new("앞", SENTENCE, 0);
        typing.update(&segment(0, Listening, "에어로스"));
        // 앱이 여기까지의 글을 새 화면으로 옮겼고, 그 뒤의 결과는 옛 화면에 들어갔다.
        typing.update(&segment(0, Listening, "에어로 스미스는"));
        typing.update(&segment(0, Done, "에어로 스미스는 갔다."));
        typing.update(&segment(1, Listening, "네"));
        let retake = Edit::Retake(" 에어로스".to_owned());
        let edits = typing.rejoin(SENTENCE, Reading::Text("앞 에어로스"), None, 2);
        assert_eq!(edits, Some(vec![retake, commit(" 에어로 스미스는 갔다."), compose(" 네")]));
        // 이어서 말하면 새 화면의 밑줄 친 글이 바뀐다.
        assert_eq!(typing.update(&segment(1, Done, "네.")), [commit(" 네.")]);
        assert_eq!(typing.typed(), " 에어로 스미스는 갔다. 네.");
        // 확정된 글이 있던 화면이면 그 뒤만 넣는다.
        let edits = typing.rejoin(SENTENCE, Reading::Text("앞 에어로 스미스는 갔다. 네"), None, 2);
        assert_eq!(edits, Some(vec![Edit::Retake(" 네".to_owned()), commit(" 네.")]));
        // 커서를 옮긴 뒤에는 그 앞에 보여 준 글로 찾지 않는다.
        typing.moved("앞 ");
        assert_eq!(typing.rejoin(SENTENCE, Reading::Text("앞 에어로스"), None, 2), None);
        // 다른 칸이다.
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Listening, "네"));
        typing.update(&segment(0, Done, "네, 가요."));
        assert_eq!(typing.rejoin(SENTENCE, Reading::Text("다른 칸의 네"), None, 1), None);
    }

    #[test]
    fn the_keyboard_is_asked_back_only_when_the_system_hid_it() {
        let turned = || {
            let mut turn = Turn::default();
            turn.begin(1000);
            turn
        };
        // 닫힌 뒤에 새 칸이 열렸다. 한 번만 부탁한다. 일찍 부탁했으면 처음 닫힌 때부터 센다.
        let mut turn = turned();
        assert!(!turn.misses_keyboard());
        assert!(turn.close(1200) && turn.misses_keyboard());
        turn.ask(&mut Watch::default(), 1600);
        assert!(!turn.misses_keyboard() && !turn.lapsed(1200 + HELD - 1) && turn.lapsed(1200 + HELD));
        assert!(!turn.open(1200 + HELD));
        // 새 칸에 보이자마자 닫혔으면 시스템이 닫은 것이다.
        let shown = |hidden: u64| {
            let mut turn = turned();
            turn.close(1200);
            assert!(turn.open(1500) && turn.is_first());
            turn.show(1600);
            assert!(!turn.misses_keyboard() && turn.close(1600 + hidden));
            turn
        };
        let mut turn = shown(45);
        assert!(turn.misses_keyboard());
        // 부탁해서 다시 나온 것은 바로 닫혀도 그대로 둔다.
        turn.ask(&mut Watch::default(), 1700);
        assert!(!turn.misses_keyboard() && turn.open(1800) && turn.is_first());
        turn.show(1800);
        assert!(turn.close(1801) && !turn.misses_keyboard());
        // 돌렸다가 바로 세웠다. 키보드가 두 번 바뀐 뒤에 앱이 입력란을 두 번 새로 만들어도 그때마다 부탁할 수 있다.
        for early in [false, true] {
            let mut turn = turned();
            turn.begin(1100);
            for at in [1500, 2500] {
                turn.close(at);
                assert!(turn.misses_keyboard() && turn.open(at + 10) && turn.is_first());
                turn.show(at + 10);
                assert!(turn.close(at + 20) && turn.misses_keyboard(), "{at}");
                if early || at == 2500 {
                    turn.ask(&mut Watch::default(), at + 120);
                }
            }
            assert_eq!(turn.misses_keyboard(), !early);
        }
        // 보고 나서 닫은 것은 사용자가 닫은 것이다.
        assert!(!shown(HIDDEN).misses_keyboard());
        // 시스템이 다시 보여 주었거나, 돌리지 않았다.
        let mut turn = turned();
        turn.close(1200);
        turn.open(1300);
        assert!(!turn.misses_keyboard());
        let mut turn = Turn::default();
        assert!(!turn.close(1200) && !turn.misses_keyboard());
        // 다시 돌리면 다시 부탁할 수 있다.
        let mut turn = turned();
        turn.close(1200);
        turn.ask(&mut Watch::default(), 1300);
        turn.begin(1400);
        assert!(turn.close(1500) && turn.misses_keyboard());
    }

    /// 앱이 화면을 늦게 다시 만들어 부탁도 늦었다. 부탁한 대로 다시 보일 때까지 듣고, 끝내 보이지 않으면 멈춘다.
    #[test]
    fn listening_goes_on_while_the_keyboard_asked_back_is_coming() {
        let asked = |now| {
            let (mut turn, mut watch) = (Turn::default(), Watch::default());
            turn.begin(0);
            assert!(turn.close(0) && !watch.check(false, 0) && !watch.check(false, now));
            assert!(turn.misses_keyboard());
            turn.ask(&mut watch, now);
            (turn, watch)
        };
        let (mut turn, mut watch) = asked(1900);
        assert!(!watch.check(false, HELD) && !turn.lapsed(HELD));
        assert!(!watch.check(true, 2300) && turn.open(2300));
        // 다시 보인 뒤에는 처음부터 센다.
        assert!(!watch.check(false, 2400) && !watch.check(false, 2400 + HELD - 1) && watch.check(false, 2400 + HELD));
        // 처음 닫힌 때부터 센 것과 부탁한 때부터 센 것 가운데 늦은 쪽이다.
        for (now, end) in [(300, HELD), (HELD - ASKED, HELD), (1900, 1900 + ASKED)] {
            let (turn, mut watch) = asked(now);
            assert!(!watch.check(false, end - 1) && !turn.lapsed(end - 1), "{now}");
            assert!(watch.check(false, end) && turn.lapsed(end), "{now}");
        }
        // 그사이 다시 돌려 또 부탁해도 더 늘어나지 않는다.
        let (mut turn, mut watch) = asked(1900);
        turn.begin(2500);
        assert!(turn.misses_keyboard());
        turn.ask(&mut watch, 2500);
        assert!(!watch.check(false, 1900 + ASKED - 1) && watch.check(false, 1900 + ASKED));
    }

    #[test]
    fn the_microphone_is_off_soon_after_the_keyboard_disappears() {
        /// 듣는 동안 입력의 크기가 오는 간격(ms).
        const LEVEL: u64 = 128;
        let mut seed = 11_u32;
        let mut pick = |count: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % count
        };
        for round in 0..2000 {
            let (mut turn, mut watch) = (Turn::default(), Watch::default());
            let (mut now, mut listens, mut seen, mut unseen, mut most) = (1000, true, true, 0, HELD);
            let mut done = Vec::new();
            for _ in 0..12 {
                let step = pick(7);
                done.push(step);
                match step {
                    // 돌린 뒤 다시 보이거나, 시스템이 아무 알림 없이 숨긴다.
                    0 | 1 => {
                        turn.begin(now);
                        seen = step == 0 && seen;
                    }
                    // 시스템이 닫혔다고 알린다.
                    2 => {
                        listens &= turn.close(now);
                        seen = false;
                    }
                    // 앱이 받아쓰던 칸을 열어, 키보드를 다시 보여 달라고 한다.
                    4 if turn.misses_keyboard() => {
                        turn.ask(&mut watch, now);
                        most = HELD + ASKED;
                    }
                    // 받아쓰던 칸이 다시 열린다. 돌린 것이 아니면 멈춘다.
                    3 => {
                        listens &= turn.open(now);
                        seen = true;
                    }
                    _ => {}
                }
                for _ in 0..pick(40) {
                    now += LEVEL;
                    (unseen, most) = if seen { (0, HELD) } else { (unseen + LEVEL, most) };
                    listens &= !turn.lapsed(now) && !(listens && watch.check(seen, now));
                    assert!(!listens || unseen <= most + 2 * LEVEL, "round {round}: {done:?}");
                }
            }
        }
        // 화면을 돌리는 동안 잠깐 보이지 않는 것으로는 멈추지 않는다.
        let mut watch = Watch::default();
        assert!(!watch.check(false, 0) && !watch.check(false, HELD - 1));
        assert!(!watch.check(true, HELD) && !watch.check(false, HELD + 1) && !watch.check(false, 2 * HELD));
        assert!(watch.check(false, 2 * HELD + 1));
    }

    #[test]
    fn a_long_text_is_found_again_after_a_turn() {
        let long = "가".repeat(100);
        let mut typing = Typing::new(long.as_str(), SENTENCE, 0);
        let read = "가".repeat(BEFORE);
        assert_eq!(typing.rejoin(SENTENCE, Reading::Text(&read), None, 1), Some(Vec::new()));
        typing.update(&segment(0, Done, &long));
        assert_eq!(typing.rejoin(SENTENCE, Reading::Text(&read), None, 1), Some(Vec::new()));
        assert_eq!(typing.update(&segment(1, Done, "네.")), [commit(" 네.")]);
    }

    #[test]
    fn a_field_without_our_text_gets_only_what_is_said_next() {
        // 0번은 확정됐거나 보여 주고 있고, 1번은 열렸지만 글이 없다.
        for state in [Done, Queued] {
            for (reading, next) in
                [(Reading::Text(""), "셋."), (Reading::Text("다른 칸"), " 셋."), (Reading::Text("동하나."), " 셋.")]
            {
                let mut typing = Typing::new("", SENTENCE, 0);
                typing.update(&segment(0, state, "하나."));
                typing.update(&segment(1, Listening, ""));
                // 글을 넣지 않고 밑줄만 푼다.
                assert_eq!(typing.reopen(SENTENCE, reading, 2), [Edit::Settle], "{reading:?}");
                assert_eq!(typing.composed(), "");
                assert_eq!(typing.update(&segment(0, Done, "하나.")), []);
                assert_eq!(typing.update(&segment(1, Done, "둘.")), []);
                assert_eq!(typing.update(&segment(2, Done, "셋.")), [commit(next)], "{reading:?}");
            }
        }
    }

    #[test]
    fn what_was_not_shown_when_the_text_was_sent_goes_into_the_emptied_field() {
        for state in [Done, Queued] {
            let mut typing = Typing::new("", SENTENCE, 0);
            typing.update(&segment(0, state, "하나."));
            typing.update(&segment(1, Listening, ""));
            assert_eq!(typing.reopen(SENTENCE, Reading::Emptied, 2), [Edit::Settle]);
            // 보이던 말은 보낸 글에 있으므로 다시 넣지 않는다. 앞 문장의 마침표도 붙이지 않는다.
            assert_eq!(typing.update(&segment(0, Done, "하나.")), []);
            assert_eq!(typing.update(&segment(1, Done, "둘.")), [commit("둘.")]);
        }
        // 일부라도 보이던 말은 그만큼 보내졌다.
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, "하나."));
        typing.update(&segment(1, Listening, "둘"));
        typing.reopen(SENTENCE, Reading::Emptied, 2);
        assert_eq!(typing.update(&segment(1, Done, "둘이요.")), []);
        // 보인 말이 없으면 빈 칸을 읽은 것과 같다.
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Listening, ""));
        assert_eq!(typing.reopen(SENTENCE, Reading::Emptied, 1), []);
        assert_eq!(typing.update(&segment(0, Done, "네.")), [commit("네.")]);
    }

    /// 앱이 글을 비우는 사이에 확정한 글은 비운 칸에 늦게 들어간다. 앞 문장에 이어 붙인 마침표와 띄어쓰기는 뗀다.
    #[test]
    fn a_text_put_while_the_field_is_emptied_loses_the_stop_before_it() {
        for (drops_stop, late, left) in [(true, ". 둘", "둘"), (false, " 둘.", "둘.")] {
            for reopens in [false, true] {
                let field = Field { drops_stop, ..SENTENCE };
                let mut typing = Typing::new("", field, 0);
                typing.update(&segment(0, Done, "하나."));
                assert_eq!(typing.update(&segment(1, Done, "둘.")), [commit(late)]);
                typing.update(&segment(2, Listening, ""));
                let edits = match reopens {
                    true => typing.reopen(field, Reading::Text(late), 3),
                    false => typing.trim_late(late).expect("it came late"),
                };
                assert_eq!(edits, [Edit::Remove(late.to_owned()), commit(left)]);
                // 아직 보이지 않던 말은 그 뒤에 이어진다.
                let next = if drops_stop { ". 셋" } else { " 셋." };
                assert_eq!(typing.update(&segment(2, Done, "셋.")), [commit(next)], "{drops_stop} {reopens}");
            }
        }
        // 보낸 글에 앞의 글까지 있으면 그대로 둔다.
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, "하나."));
        assert_eq!(typing.trim_late("하나."), None);
        typing.update(&segment(1, Done, "둘."));
        assert_eq!(typing.trim_late("하나. 둘."), None);
        assert_eq!(typing.trim_late(""), None);
    }

    #[test]
    fn a_partial_put_while_the_field_is_emptied_loses_the_stop_before_it() {
        let field = Field { drops_stop: true, ..SENTENCE };
        let mut typing = Typing::new("", field, 0);
        typing.update(&segment(0, Done, "하나."));
        assert_eq!(typing.update(&segment(1, Listening, "둘")), [compose(". 둘")]);
        assert_eq!(typing.reopen(field, Reading::Text(". 둘"), 2), [Edit::Settle]);
        assert_eq!(typing.update(&segment(1, Done, "둘이요.")), [Edit::Retake(". 둘".to_owned()), commit("둘이요")]);
    }

    #[test]
    fn speech_goes_on_when_its_text_is_still_there() {
        let mut typing = Typing::new(Some('요'), SENTENCE, 0);
        typing.update(&segment(0, Done, "하나."));
        assert_eq!(typing.reopen(SENTENCE, Reading::Text("봐요 하나."), 1), []);
        assert_eq!(typing.typed(), " 하나.");
        assert_eq!(typing.update(&segment(1, Done, "둘.")), [commit(" 둘.")]);
        // 읽는 길이보다 길게 말했다.
        let long = "가".repeat(100);
        typing.update(&segment(2, Done, &long));
        assert_eq!(typing.reopen(SENTENCE, Reading::Text(&"가".repeat(BEFORE)), 3), []);
        assert!(typing.typed().ends_with(&long));
        // 넣은 글이 없으면 말하던 글을 이어 넣고, 빈 칸의 맨 앞은 띄우지 않는다.
        let mut typing = Typing::new(Some('요'), SENTENCE, 0);
        typing.update(&segment(0, Listening, ""));
        assert_eq!(typing.reopen(SENTENCE, Reading::Text(""), 1), []);
        assert_eq!(typing.update(&segment(0, Done, "네.")), [commit("네.")]);
    }

    #[test]
    fn speech_keeps_its_order_around_a_letter_being_composed() {
        // 자판이 입력란에서 바로 조합하던 글을 맡는다.
        let mut typing = Typing::new("", SENTENCE, 5);
        typing.adopt("ㅎ", Some(' '));
        assert_eq!(typing.update(&segment(5, Queued, "")), []);
        assert_eq!(typing.hand("하", false), [compose("하")]);
        assert_eq!(typing.update(&segment(5, Done, "하나.")), [commit("하나."), compose("하")]);
        // 뒤의 구간이 먼저 보여도 말한 순서대로 넣는다.
        let mut typing = Typing::new("", SENTENCE, 5);
        assert_eq!(typing.update(&segment(6, Listening, "둘")), [compose("둘")]);
        assert_eq!(typing.update(&segment(5, Done, "하나.")), [commit("하나."), compose(" 둘")]);
        assert_eq!(typing.update(&segment(6, Done, "둘.")), [commit(" 둘.")]);
    }

    /// 글이 바뀔 때마다 스스로 글을 다시 넣어 입력란을 다시 여는 앱.
    #[derive(Default)]
    struct Restless {
        text: String,
        /// 밑줄 친 글의 길이.
        underlined: usize,
        reopened: usize,
    }

    impl Restless {
        fn apply(&mut self, edits: Vec<Edit>) -> bool {
            let before = self.text.clone();
            for edit in edits {
                let (text, underlined) = match edit {
                    Edit::Commit(text) => (text, false),
                    Edit::Compose(text) => (text, true),
                    Edit::Settle => {
                        self.underlined = 0;
                        continue;
                    }
                    Edit::Remove(text) | Edit::Retake(text) => {
                        assert_eq!(self.underlined, 0);
                        self.text.truncate(self.text.strip_suffix(&text).expect("the text is there").len());
                        continue;
                    }
                };
                self.text.truncate(self.text.len() - self.underlined);
                self.text += &text;
                self.underlined = if underlined { text.len() } else { 0 };
            }
            self.text != before
        }

        fn write(&mut self, typing: &mut Typing, edits: Vec<Edit>) {
            let mut changed = self.apply(edits);
            while changed {
                self.reopened += 1;
                assert!(self.reopened < 20, "the field is reopened forever");
                self.underlined = 0;
                let text = self.text.clone();
                let edits = typing.reopen(SENTENCE, Reading::Text(&text), 9);
                changed = self.apply(edits);
            }
        }
    }

    #[test]
    fn a_field_that_reopens_on_every_change_is_changed_once_for_each_result() {
        let (mut app, mut typing) = (Restless::default(), Typing::new("", SENTENCE, 0));
        for (i, (state, text)) in
            [(Listening, "내일"), (Listening, "내일 봐"), (Queued, "내일 봐"), (Done, "내일 봐요.")]
                .into_iter()
                .enumerate()
        {
            let edits = typing.update(&segment(0, state, text));
            app.write(&mut typing, edits);
            assert_eq!((app.text.as_str(), app.reopened), (text, [1, 2, 2, 3][i]));
        }
        // 최종 결과가 보여 준 글과 같으면 다시 넣지 않는다.
        for (state, reopened) in [(Queued, 4), (Done, 4)] {
            let edits = typing.update(&segment(1, state, "네."));
            app.write(&mut typing, edits);
            assert_eq!((app.text.as_str(), app.reopened), ("내일 봐요. 네.", reopened));
        }
        assert_eq!((typing.typed(), typing.composed()), ("내일 봐요. 네.", ""));
        // 말한 글의 뒤에 친 글도 한 번만 고치고, 지우면 말한 글이 모두 없어진다.
        let edits = typing.update(&segment(2, Queued, "가요"));
        app.write(&mut typing, edits);
        let edits = typing.hand("?", true);
        app.write(&mut typing, edits);
        assert_eq!((app.text.as_str(), app.reopened), ("내일 봐요. 네. 가요?", 6));
        app.apply(typing.retract());
        assert_eq!(app.text, "");
    }

    #[test]
    fn underlined_text_lost_by_the_app_is_typed_with_the_next_result() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, "하나."));
        typing.update(&segment(1, Queued, "둘"));
        assert_eq!(typing.reopen(SENTENCE, Reading::Text("하나."), 2), []);
        assert_eq!(typing.update(&segment(1, Done, "둘.")), [commit(" 둘.")]);
    }

    #[test]
    fn a_sentence_not_shown_yet_survives_erasing() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Queued, ""));
        assert_eq!((typing.erase(1), typing.settle()), (None, Vec::new()));
        assert_eq!(typing.update(&segment(0, Done, "좋아요.")), [commit("좋아요.")]);
    }

    #[test]
    fn noise_does_not_touch_what_is_being_composed() {
        let mut typing = Typing::new("", SENTENCE, 0);
        assert_eq!(typing.update(&segment(0, Listening, "")), []);
        assert!(!typing.speaks());
        assert_eq!(typing.drop(0), []);
        assert_eq!(typing.update(&segment(1, Empty, "")), []);
        // 말이 끝난 구간은 글이 없어도 자리를 지켜, 그 뒤에 친 글이 앞서지 않는다.
        typing.update(&segment(2, Queued, ""));
        typing.hand("ㅎ", true);
        assert_eq!(typing.update(&segment(2, Done, "네.")), [commit("네."), commit("ㅎ")]);
        // 조합하던 자모를 다 지우면 빈 글을 남기지 않는다.
        typing.update(&segment(3, Queued, "가요"));
        typing.hand("ㅋ", false);
        assert_eq!(typing.hand("", false), [compose(" 가요")]);
        assert_eq!(typing.erase(1), None);
    }

    #[test]
    fn taking_back_leaves_what_was_typed_by_hand() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Done, "네."));
        assert!(typing.takes("?") && !typing.takes("h"));
        assert_eq!(typing.typed(), "네.");
        typing.update(&segment(1, Queued, "가요"));
        assert!(typing.takes("h"));
        typing.hand("hi", true);
        typing.update(&segment(1, Done, "가요."));
        assert_eq!(typing.typed(), "");
        typing.update(&segment(2, Done, "그래요."));
        assert_eq!(typing.typed(), " 그래요.");
    }

    #[test]
    fn erasing_speech_keeps_what_is_shown() {
        let mut typing = Typing::new("", SENTENCE, 0);
        typing.update(&segment(0, Queued, "내일 봐"));
        typing.hand("ㅋㅋ", true);
        assert_eq!(typing.erase(1), Some(vec![compose("내일 봐ㅋ")]));
        assert_eq!(typing.erase(1), Some(vec![compose("내일 봐")]));
        assert_eq!(typing.erase(1), None);
        assert_eq!(typing.settle(), [commit("내일 봐")]);
        assert_eq!(typing.update(&segment(0, Done, "내일 봐요.")), []);
        assert_eq!(typing.update(&segment(1, Done, "네.")), [commit(" 네.")]);
    }

    /// 입력란의 글과 밑줄 친 글의 시작에 `edits`를 적용한다.
    fn apply(field: &mut (String, Option<usize>), edits: Vec<Edit>) {
        for edit in edits {
            let (text, composing) = field;
            match edit {
                Edit::Commit(new) | Edit::Compose(new) if new.is_empty() && composing.is_none() => {}
                Edit::Commit(new) => {
                    text.truncate(composing.take().unwrap_or(text.len()));
                    *text += &new;
                }
                Edit::Compose(new) => {
                    let start = composing.unwrap_or(text.len());
                    text.truncate(start);
                    *text += &new;
                    *composing = (!new.is_empty()).then_some(start);
                }
                Edit::Settle => *composing = None,
                Edit::Remove(old) | Edit::Retake(old) => {
                    let left = text.strip_suffix(&old).expect("the text is there").len();
                    text.truncate(left);
                }
            }
        }
    }

    const BARE: Field = Field { drops_stop: true, ..SENTENCE };

    /// `|`가 커서인 글에, 끝 마침표를 빼면서 차례로 말한 결과. 중간 결과도 거친다.
    fn bare(field: &str, said: &[&str]) -> String {
        let (before, after) = field.split_once('|').unwrap();
        let around = Around::new(before.to_owned(), after.to_owned());
        let mut typing = Typing::new(around, BARE, 0);
        let mut field = (before.to_owned(), None);
        for (id, text) in said.iter().enumerate() {
            let id = id as i32;
            apply(&mut field, typing.update(&segment(id, Listening, text.trim_end_matches('.'))));
            apply(&mut field, typing.update(&segment(id, Done, text)));
        }
        field.0 + after
    }

    #[test]
    fn a_text_does_not_end_with_a_full_stop() {
        assert_eq!(bare("|", &["오늘 못 가요."]), "오늘 못 가요");
        assert_eq!(bare("|", &["오늘 못 가요.", "내일 봐요."]), "오늘 못 가요. 내일 봐요");
        assert_eq!(bare("|", &["하나.", "둘.", "셋."]), "하나. 둘. 셋");
        assert_eq!(bare("|", &["오늘 가요. 내일도 가요."]), "오늘 가요. 내일도 가요");
        assert_eq!(bare("네.|", &["좋아요."]), "네. 좋아요");
        assert_eq!(bare("|", &["行きます。", "明日。"]), "行きます。明日");
        // 마침표가 아닌 것과, 말의 일부인 마침표는 그대로 둔다.
        for text in ["갈까요?", "좋아요!", "음...", "At 5 p.m."] {
            assert_eq!(bare("|", &[text]), text);
        }
        assert_eq!(bare("|", &["갈까요?", "네."]), "갈까요? 네");
        // 뒤에 글이 있으면 글의 마지막이 아니다.
        assert_eq!(bare("|내일 봐요", &["오늘 못 가요."]), "오늘 못 가요. 내일 봐요");
        assert_eq!(bare("|\n", &["오늘 못 가요."]), "오늘 못 가요\n");
        // 목록 뒤에 이어 말한 글은 마침표를 빼도 새 줄에서 시작한다.
        assert_eq!(
            bare("|", &["할 일은 둘이야.\n1. 청소\n2. 빨래", "내일 봐요."]),
            "할 일은 둘이야.\n1. 청소\n2. 빨래\n내일 봐요"
        );
        // 설정을 껐으면 마침표를 넣는다.
        let mut typing = Typing::new(None, SENTENCE, 0);
        assert_eq!(typing.update(&segment(0, Done, "오늘 못 가요.")), [commit("오늘 못 가요.")]);
        assert!(!typing.holds());
    }

    #[test]
    fn a_held_full_stop_goes_only_where_it_was_left_out() {
        let said = |id, text: &str| segment(id, Done, text);
        let start = || {
            let mut typing = Typing::new(None, BARE, 0);
            typing.update(&said(0, "오늘 못 가요."));
            typing
        };
        // 말한 것이 간투어뿐이면 마침표도 넣지 않는다.
        let mut typing = start();
        assert_eq!(typing.update(&segment(1, Queued, "음")), [compose(". 음")]);
        assert_eq!(typing.update(&segment(1, Empty, "")), [compose("")]);
        assert_eq!(typing.update(&said(2, "내일 봐요.")), [commit(". 내일 봐요")]);
        // 손으로 문장 부호나 글을 이어 치면 그것이 마침표를 대신한다.
        for (mark, next) in [("?", " 네"), (".", " 네"), ("ㅋㅋ", " 네"), (" ", "네")] {
            let mut typing = start();
            assert_eq!(typing.hand(mark, true), [commit(mark)]);
            assert_eq!(typing.update(&said(1, "네.")), [commit(next)], "{mark}");
        }
        let mut typing = Typing::new(None, BARE, 0);
        typing.update(&segment(0, Queued, "오늘 못 가요"));
        typing.hand("ㅋㅋ", true);
        assert_eq!(typing.update(&said(0, "오늘 못 가요.")), [commit("오늘 못 가요"), commit("ㅋㅋ")]);
        assert_eq!(typing.update(&said(1, "네.")), [commit(" 네")]);
        // 커서를 옮겼거나, 글을 보내 비워졌거나, 다른 글이 있다.
        for before in ["", "오늘", "오늘 못 가요 ", "안녕하세요", "다른 글"] {
            assert_eq!(start().held(before), None, "{before}");
        }
        assert_eq!(start().held("오늘 못 가요"), Some('.'));
        let mut typing = start();
        typing.follow("");
        assert_eq!(typing.update(&said(1, "네.")), [commit("네")]);
        for reading in [Reading::Text(""), Reading::Text("다른 글"), Reading::Failed] {
            let mut typing = start();
            typing.reopen(BARE, reading, 1);
            assert!(!typing.holds(), "{reading:?}");
        }
        let mut typing = start();
        typing.reopen(BARE, Reading::Text("오늘 못 가요"), 1);
        assert_eq!(typing.update(&said(1, "네.")), [commit(". 네")]);
        // 마이크를 다시 눌러 이어 말해도 마침표를 넣고, 지우면 다시 말한 것만 없어진다.
        let before = "오늘 못 가요";
        let mut again = Typing::new(before, BARE, 5).resume(start().held(before));
        assert_eq!(again.update(&said(5, "내일 봐요.")), [commit(". 내일 봐요")]);
        assert_eq!(again.retract(), [Edit::Remove(". 내일 봐요".to_owned())]);
    }

    #[test]
    fn a_search_word_has_no_full_stop() {
        let mut typing = Typing::new("", Field { phrase: true, ..SENTENCE }, 0);
        assert_eq!(typing.update(&segment(0, Done, "강남역 맛집.")), [commit("강남역 맛집")]);
        assert_eq!(typing.update(&segment(1, Done, "주차 되나요?")), [commit(" 주차 되나요?")]);
    }

    #[test]
    fn what_is_written_in_our_own_fields_is_not_kept() {
        let field = |ime_options| Field::from_editor(0x1, ime_options);
        assert!(field(0).keeps(false) && !field(0).keeps(true));
        assert!(!field(0x0100_0000).keeps(false) && !Field::from_editor(0x81, 0).keeps(false));
        // 옮겨 온 칸이 이 앱의 것이라고 앞에서 말한 글을 버리지는 않는다.
        assert!(!field(0).secret);
    }

    #[test]
    fn a_field_tells_what_may_be_kept() {
        let field = |input_type, ime_options| {
            let Field { secret, phrase, .. } = Field::from_editor(input_type, ime_options);
            (secret, phrase)
        };
        // 여러 줄로 적는 메신저의 입력란.
        assert_eq!(field(0x2_4001, 0x4000_0004), (false, false));
        assert!(Field::from_editor(0x2_4001, 0x4000_0004).lines && !Field::from_editor(0x1, 0x6).lines);
        assert_eq!(field(0x1, 0x3), (false, true));
        assert_eq!(field(0x11, 0x2), (false, true));
        assert_eq!(field(0x81, 0x6), (true, true));
        assert_eq!(field(0x12, 0x6), (true, true));
        assert_eq!(field(0x1, 0x0100_0006), (true, false));
        // 기록하지 말라는 칸은 비밀번호를 적는 칸이 아니므로 말로 고칠 수 있다.
        let password = |input_type, ime_options| Field::from_editor(input_type, ime_options).password;
        assert!([0x81, 0x91, 0xe1, 0x12].into_iter().all(|input_type| password(input_type, 0x6)));
        assert!(!password(0x1, 0x0100_0006) && !password(0x11, 0x0100_0002) && !password(0x2, 0x6));
    }

    #[test]
    fn a_late_text_is_not_put_where_the_page_may_have_moved() {
        // 앱의 글 칸. 한 줄이거나 여러 줄이다.
        assert!([0x1, 0x2_4001, 0x2_4041].into_iter().all(|input_type| Field::from_editor(input_type, 0x6).waits()));
        // 웹의 글 칸, 이메일, 비밀번호와, 주소, 숫자, 전화번호 칸.
        for input_type in [0xa1, 0x2_c0a1, 0xd1, 0xe1, 0x11, 0x2, 0x3] {
            assert!(!Field::from_editor(input_type, 0x6).waits(), "{input_type:x}");
        }
    }

    #[test]
    fn late_words_are_waited_for_from_the_moment_the_model_opens() {
        let mut parting = Parting::new(1000);
        assert_eq!(parting.until(), 1000 + LINGER);
        parting.put_off(7000);
        assert_eq!(parting.until(), 7000 + LINGER);
        parting.put_off(6000);
        assert_eq!(parting.until(), 7000 + LINGER);
    }

    #[test]
    fn the_keyboard_says_why_it_cannot_listen() {
        let mut state = State::new(Settings::default());
        let reason = |state: &State, allowed| match Face::of(state, allowed) {
            Face::Blocked { reason, fix } => (reason, fix),
            face => panic!("{face:?}"),
        };
        assert_eq!(reason(&state, true), ("음성 모델이 필요합니다", true));
        assert_eq!(reason(&state, false), ("마이크 권한이 필요합니다", true));
        state.engine = Engine::Loading { model: crate::catalog::DEFAULT, checking: false };
        assert_eq!(Face::of(&state, true), Face::Ready);
        state.recording = true;
        assert_eq!(reason(&state, true), ("앱에서 받아쓰기 중입니다", false));
        state.by = Source::Keyboard;
        assert_eq!(Face::of(&state, true), Face::Listening { since: 0, unheard: None });
        state.unheard = Some(Unheard::Taken);
        assert_eq!(Face::of(&state, true), Face::Listening { since: 0, unheard: Some(Unheard::Taken) });
        (state.recording, state.pending_finals) = (false, 1);
        assert_eq!(Face::of(&state, true), Face::Transcribing);
        // 모델이 열리기 전에 말을 마쳤다.
        (state.held, state.pending_finals) = (true, 0);
        assert_eq!(Face::of(&state, true), Face::Transcribing);
        // 앱에서 한 말이 모델을 기다리는 동안에는 새로 듣지 못한다.
        state.by = Source::App;
        assert_eq!(reason(&state, true), ("앱에서 말한 내용을 받아쓰는 중입니다", false));
        // 모델이 열려 있으면 말끝을 듣는 중이어도 바로 이어서 듣는다.
        state.engine = Engine::Failed(String::new());
        assert_eq!(reason(&state, true), ("모델을 불러오지 못했습니다", true));
        state.held = false;
        state.engine = Engine::Loading { model: crate::catalog::DEFAULT, checking: false };
        assert_eq!(Face::of(&state, true), Face::Ready);
    }

    #[test]
    fn a_sentence_after_the_moved_cursor_is_not_typed_again() {
        // 다음 말을 기다리는 동안 커서를 앞으로 옮기고 화면을 돌렸다.
        let turn = |last: SegmentState, text: &str, before: &str, after: &str| {
            let mut typing = Typing::new("", SENTENCE, 0);
            typing.update(&segment(0, Done, "가나."));
            typing.update(&segment(1, Done, "다라."));
            typing.update(&segment(2, last, text));
            let edits = typing.rejoin(SENTENCE, Reading::Text(before), Some(after), 3);
            (edits, typing)
        };
        let (edits, mut typing) = turn(Queued, "", "가나.", " 다라.");
        assert_eq!(edits, Some(Vec::new()));
        // 기다리던 말은 옮긴 자리에 넣는다.
        assert_eq!(typing.update(&segment(2, Done, "마바.")), [commit(" 마바.")]);
        // 밑줄 친 글의 앞으로 옮겼을 때도 같다.
        assert_eq!(turn(Listening, "마바", "가나. 다라.", " 마바").0, Some(Vec::new()));
        // 뒤에 다른 글이 있으면 앱이 글을 잃은 것이다.
        assert_eq!(turn(Queued, "", "가나.", " 다른 글").0, Some(vec![commit(" 다라.")]));
        assert_eq!(turn(Queued, "", "가나.", "").0, Some(vec![commit(" 다라.")]));
    }

    #[test]
    fn a_stop_left_out_before_sending_is_not_put_after_the_next_speech() {
        for follows in [false, true] {
            for (called, said, left) in [("우리 집 주소.", "언제 와?", None), ("우리 집 주소", "언제 와.", Some('.'))]
            {
                let field = Field { drops_stop: true, ..SENTENCE };
                let mut typing = Typing::new("", field, 0).tidy(true);
                typing.call(&segment(0, SegmentState::Done, called)).expect("it is called");
                typing.inserted("서울시 가나구");
                typing.go_on();
                // 보냈다.
                if follows {
                    typing.follow("")
                } else {
                    typing.moved("")
                }
                typing.update(&segment(1, SegmentState::Done, &format!("음 {said}")));
                let bundle = typing.bundle().expect("it waits");
                typing.replace(bundle.last, said);
                typing.confirm();
                typing.revert();
                assert_eq!(typing.unsaid(), left, "{follows} {called}");
            }
        }
    }

    #[test]
    fn a_mark_typed_right_after_the_speech_is_taken_back_with_it() {
        for (typed, left) in [(vec!["?"], ""), (vec!["세", "?"], "세?"), (vec!["?", "세"], "세")] {
            let (mut app, mut typing) = (Restless::default(), Typing::new("", SENTENCE, 0));
            let edits = typing.update(&segment(0, Queued, "가요"));
            app.write(&mut typing, edits);
            for text in &typed {
                let edits = typing.hand(text, true);
                app.write(&mut typing, edits);
            }
            app.apply(typing.retract());
            assert_eq!(app.text.trim(), left, "{typed:?}");
        }
    }

    /// 정리한 글로 바꾼 뒤에 이어 말해도, 되돌릴 글은 한 번도 정리하지 않고 말한 글과 같다.
    #[test]
    fn what_was_said_is_kept_apart_from_what_was_arranged() {
        const SAID: [&str; 4] = ["우유 사고.", "세탁소에 들러.", "택배 부쳐 줘.", "약국에도 가야 돼."];
        const ARRANGED: [&str; 3] =
            ["우유와 세탁소.", "할 일:\n- 우유 사기\n- 세탁소 들르기", "1. 우유 사기\n2. 세탁소 들르기"];
        for (before, field) in [("", BARE), ("", SENTENCE), ("메모", BARE), ("메모\n", BARE), ("- 빨래\n- 청소", BARE)]
        {
            // 몇 번째 말 뒤에 무엇으로 바꾸는지. 끝의 것은 바꾸지 않는 것이다.
            let ways = (ARRANGED.len() + 1).pow(3);
            for way in 0..ways {
                let swaps = [way % 4, way / 4 % 4, way / 16];
                let [mut changed, mut left] = [(); 2].map(|()| Typing::new(before, field, 0).tidy(true));
                for (id, said) in (0..).zip(SAID) {
                    for typing in [&mut changed, &mut left] {
                        typing.update(&segment(id, Done, said));
                        typing.confirm();
                    }
                    if let Some(text) = swaps.get(id as usize).and_then(|at| ARRANGED.get(*at)) {
                        let (swap, held) = changed.reshape(text);
                        changed.retell(&swap.to, held);
                    }
                    let why = format!("{before:?} {swaps:?} {id}: {:?}", changed.typed());
                    assert_eq!(changed.typed.plain(), left.typed(), "{why}");
                    assert_eq!(changed.told(), left.said(), "{why}");
                    let mut back = changed.clone();
                    back.revert();
                    assert_eq!((back.typed(), back.unsaid()), (left.typed(), left.unsaid()), "{why}");
                    assert!(back.take_whole().is_none(), "{why}");
                }
            }
        }
    }
}
