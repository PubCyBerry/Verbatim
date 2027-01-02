//! 손으로 치는 키보드의 로직. 화면은 [`Keys`]에 손가락의 움직임을 넘기고, 돌려받은 [`Action`]을 입력란에 한다.
//!
//! 화면이 지킬 것:
//!
//! 1. 입력란이 열리면 [`Keys::open`]을 부르고 [`Keys::board`]를 그린다.
//! 2. 손가락의 움직임은 [`Keys::down`], [`Keys::drag`], [`Keys::up`]에 넘긴다. 좌표는 판의 너비와 높이를 각각 1로 본다.
//! 3. 무엇을 부르든 그 뒤에 [`Keys::wake`]의 시각을 다시 읽어 그때 [`Keys::tick`]을 부른다.
//! 4. `onUpdateSelection`마다 [`Keys::selected`]를 부르고, `true`면 커서 앞의 글을 읽어 [`Keys::sync`]를 부른다.
//!
//! 시각은 모두 같은 시계(`SystemClock.uptimeMillis`)의 ms다.

mod action;
mod aim;
mod cheonjiin;
mod editor;
pub mod emoji;
mod first;
mod gesture;
pub(crate) mod hangul;
mod layout;
pub mod lexicon;
mod matching;
mod memory;
pub(crate) mod sheet;
pub(crate) mod words;

pub use action::{Action, Text};
pub use cheonjiin::group;
pub use editor::{Caps, Editor, Kind};
pub use gesture::{Gestures, Pace, Switch};
#[cfg(test)]
pub(crate) use hangul::strokes;
pub use layout::{Board, Code, Hangul, Key, Language, Layer, Rect, Shortcut, Side, Wide, shifted};
pub use memory::{Memory, Shared};
pub use sheet::{Carried, Standing};
pub use words::{Own, Suggestion, What};

use crate::{
    dictionary::Entry,
    habits::{Habits, Permit, TalkPermit, is_plain, leading},
};
use aim::Sample;
use sheet::Sheet;

/// 띄어쓰기와 한/영 키는 길게 누르는 시간을 짧게 골라도 이만큼(ms) 기다린다. 천천히 친 것이 다른 일을 하면 글이 틀린다.
const SURE: u64 = 300;
/// 길게 눌러 목록이 열린 뒤 이 시간(ms) 안에 다른 키를 누르면 이어 치던 것으로 보고 키의 글자를 적는다.
const ROLL: u64 = 300;
/// 마이크 키를 이보다 오래 누르고 있으면 누르는 동안만 받아쓰는 것으로 본다.
const TALK: u64 = 400;

/// 커서를 옮기는 키를 누르고 있을 때 되풀이하는 간격(ms).
const MOVE: u64 = 50;
/// 지우기를 되풀이할 때 한 번마다 줄이는 간격(ms). 나머지는 [`Pace::repeat`]에 있다.
const REPEAT_FASTER: u64 = 3;
/// 글자를 이만큼 지운 뒤에는 낱말 단위로 지운다.
const LETTERS: u32 = 20;

/// shift를 이 시간 안에 두 번 누르면 고정한다.
const DOUBLE_SHIFT: u64 = 300;
/// 띄어쓰기를 이 시간 안에 두 번 누르면 마침표를 적는다.
const DOUBLE_SPACE: u64 = 600;

/// 손가락이 이보다 멀리 움직이면 민 것으로 본다(dp).
const SLOP: f32 = 10.0;
/// 누르던 키를 이만큼 벗어나면 옆의 키로 옮겨 간다(dp).
const LEAVE: f32 = 5.0;
/// 띄어쓰기 키를 이만큼 밀면 커서를 옮기기 시작하고, 그 뒤로 `STEP`마다 글자 하나를 옮긴다(dp).
const STEER: f32 = 16.0;
/// 글자 키는 이만큼 밀어야 한다. 빠르게 치면 손가락이 조금씩 밀린다(dp).
const STEER_LETTER: f32 = 24.0;
const STEP: f32 = 9.0;

/// 띄어쓰기를 이만큼(dp) 밀고 떼면 언어를 바꾼다.
const SWIPE: f32 = 20.0;
/// 누른 지 [`QUICK`]ms가 되기 전에는 이만큼(dp) 밀어야 한다. 빠르게 칠 때 엄지가 더 많이 밀린다.
const SWIPE_QUICK: f32 = 26.0;
const QUICK: u64 = 160;
/// 바꿀 만큼 민 뒤에는 이만큼(dp) 되돌아와야 바꾸지 않는다. 경계에서 손가락이 떨려도 오락가락하지 않는다.
const SWIPE_BACK: f32 = 6.0;

/// 목록의 칸은 키가 넓어도 이보다 넓지 않다(판의 너비에 대한 비율).
const CHOICE: f32 = 0.1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shift {
    #[default]
    Off,
    /// 문장의 첫 글자여서 저절로 켜졌다. 한 글자를 적으면 꺼진다.
    Auto,
    /// 한 글자를 적으면 꺼진다.
    Once,
    /// 다시 누를 때까지 켜져 있다.
    Locked,
}

/// 입력란의 커서. 위치는 UTF-16 단위이고, 알 수 없으면 음수다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub start: i32,
    pub end: i32,
    /// 조합 중인 글의 끝(`candidatesEnd`). 없으면 음수.
    pub composed: i32,
}

/// 키를 길게 눌러 연 목록.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Popup {
    pub key: Key,
    /// shift를 적용하지 않은 글. 화면은 한 글자면 [`shifted`]를 적용해 보여 준다.
    pub texts: &'static [&'static str],
    pub chosen: usize,
    /// 첫 번째 칸의 자리. 누른 키의 바로 위이므로 판의 위로 벗어날 수 있다.
    pub first: Rect,
    /// 다음 칸까지의 거리. 음수면 왼쪽으로 늘어선다.
    pub step: f32,
}

impl Popup {
    fn new(key: Key, chosen: usize) -> Self {
        let Rect { y, w, h, .. } = key.rect;
        let w = w.min(CHOICE);
        let x = key.rect.center().0 - w / 2.0;
        let fits = x + w * key.hold.len() as f32 <= 1.001;
        Self { key, texts: key.hold, chosen, first: Rect { x, y: y - h, w, h }, step: if fits { w } else { -w } }
    }

    fn at(&self, x: f32) -> usize {
        let steps = (x - self.first.center().0) / self.step;
        (steps.round().max(0.0) as usize).min(self.texts.len() - 1)
    }
}

/// 지우기를 누르고 있어 되풀이해 지우는 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erasing {
    Letter,
    Word,
}

#[derive(Clone, Copy, Debug)]
struct Touch {
    finger: i32,
    key: Key,
    sample: Option<Sample>,
    x: f32,
    y: f32,
    /// 누른 시각.
    since: u64,
    state: Press,
}

/// 띄어쓰기를 옆으로 밀고 있는 것.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swipe {
    /// 누른 자리에서 옆으로 민 거리(dp).
    pub dx: f32,
    dy: f32,
    /// 지금 떼면 언어가 바뀌는지 여부.
    pub ready: bool,
}

/// 띄어쓰기를 옆으로 밀고 끝낸 것. 미는 거리의 기준이 맞는지 볼 때 쓴다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swiped {
    /// 누른 자리에서 끝난 자리까지의 거리(dp).
    pub dx: f32,
    pub dy: f32,
    /// 누르고 있던 시간(ms).
    pub ms: u64,
    /// 언어가 바뀌었는지 여부. 아니면 띄어쓰기를 적었다.
    pub switched: bool,
    /// 떼기 전에 다음 키를 눌렀는지 여부.
    pub rolled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    /// 떼면 키가 하는 일을 한다. `hold`는 길게 누른 것으로 보는 시각.
    Tap {
        hold: Option<u64>,
    },
    /// `since`는 길게 누른 것으로 보는 시각. 목록은 그보다 늦게 열릴 수 있다.
    Popup {
        chosen: usize,
        since: u64,
    },
    /// shift나 판을 바꾸는 키를 누르고 있다. `back`은 돌아갈 판이고 shift면 `None`이다.
    ///
    /// 누른 채로 다른 글자를 적었거나(`used`) 글자까지 밀었으면(`slid`) 뗄 때 되돌린다.
    Held {
        back: Option<Layer>,
        used: bool,
        slid: bool,
    },
    /// 커서를 옮기는 키를 누르고 있다. `next`에 한 번 더 옮긴다.
    Move {
        next: u64,
    },
    Erase {
        count: u32,
        next: u64,
    },
    /// `from`은 마지막으로 커서를 옮긴 자리(dp). 띄어쓰기를 길게 눌렀고 아직 밀지 않았으면 `waits`다. 그대로 떼면 띄어 쓴다.
    Steer {
        from: f32,
        waits: bool,
    },
    Swipe(Swipe),
    Talk {
        since: u64,
    },
    /// 할 일을 이미 했다.
    Done,
}

/// 바로 앞에 한 일. 다음 키를 누르면 지워진다.
#[derive(Clone, Copy, Debug, Default)]
struct Just {
    /// 띄어쓰기를 누른 시각.
    spaced: Option<u64>,
    /// 띄어쓰기 두 번을 마침표로 바꿨는지 여부.
    stopped: bool,
    /// 제안을 넣고 저절로 띄었는지 여부.
    gap: bool,
}

/// 커서 앞에서 띄어쓰기로 나눈 조각을 적은 방법.
#[derive(Clone, Copy, Debug, Default)]
enum Piece {
    /// 앱에 있던 글이나 받아쓴 글이 섞였거나, 아직 적지 않았다. 세지 않는다.
    #[default]
    Foreign,
    /// 처음부터 이 키보드로 적었다.
    Typed,
    /// 제안을 골랐다. 뒤에 조사를 이어 적었어도 고른 낱말만 센다.
    Picked(Text),
}

pub struct Keys {
    board: Board,
    editor: Editor,
    number_row: bool,
    /// 한글을 천지인으로 적는지 여부.
    cheonjiin: bool,
    /// 넓은 화면에 놓는 방법. 휴대폰이면 `None`이다.
    wide: Option<Wide>,
    gestures: Gestures,
    /// 영문의 문장 첫 글자에서 shift를 저절로 켤지 여부.
    capitals: bool,
    /// 띄어쓰기를 두 번 누르면 마침표를 적을지 여부.
    double_space: bool,
    /// 판의 크기(dp).
    size: (f32, f32),
    language: Language,
    shift: Shift,
    /// shift를 마지막으로 누른 시각.
    tapped: Option<u64>,
    /// 누른 순서대로.
    touches: Vec<Touch>,
    /// 마지막으로 누른 시각.
    now: u64,
    sheet: Sheet,
    memory: Shared,
    /// 최근에 쓴 이모지의 사본.
    recent: Vec<String>,
    own: Own,
    /// 기기가 잠긴 동안 쓰는 빈 통계와 빈 사전.
    blank: (Habits, Own),
    /// 입력란을 열거나 새로 복사한 뒤에 글자를 치거나 제안을 골랐는지 여부. 그 전에는 적는 중인 낱말만 제안해 붙여넣기 버튼의 자리를 둔다.
    used: bool,
    /// 마지막으로 복사한 것의 시각.
    clip: Option<u64>,
    suggestions: Vec<Suggestion>,
    /// 적던 낱말을 바꿀 것과 다음에 쓸 낱말. 글쇠마다 할당하지 않게 다시 쓴다.
    found: [Vec<Text>; 2],
    /// 마지막에 누른 글쇠. 다음 글자를 적으면 배우고, 지우면 버린다.
    sample: Option<Sample>,
    just: Just,
    /// 다음에 여는 입력란이 적던 낱말을 이어 가는 같은 입력란이면, 그 낱말의 상태.
    kept: Option<Standing>,
    /// 다음에 열리는 것이 같은 입력란이라 누르고 있는 글쇠를 그대로 두는지 여부.
    holds: bool,
    swiped: Option<Swiped>,
    /// 커서 앞의 낱말을 처음부터 이 키보드로 적었는지 여부.
    fresh: bool,
    piece: Piece,
    /// 커서 앞의 낱말을 제안에서 골랐는지 여부. 다음 낱말을 적을 때까지는 이어 적을 것을 제안하지 않는다.
    picked: bool,
    /// 마지막으로 한 일이 지우기인지 여부. 사용자가 지워서 빈 칸은 보낸 것이 아니다.
    erased: bool,
    typed: String,
}

impl Keys {
    pub fn new(memory: impl Into<Shared>) -> Self {
        let mut keys = Self {
            board: Board::new(Layer::Letters(Language::Hangul), Kind::Text, false),
            editor: Editor::default(),
            number_row: false,
            cheonjiin: false,
            wide: None,
            gestures: Gestures::default(),
            capitals: false,
            double_space: false,
            size: (360.0, 216.0),
            language: Language::Hangul,
            shift: Shift::Off,
            tapped: None,
            touches: Vec::with_capacity(16),
            now: 0,
            sheet: Sheet::new(),
            memory: memory.into(),
            recent: Vec::new(),
            own: Own::default(),
            blank: Default::default(),
            used: false,
            clip: None,
            suggestions: Vec::with_capacity(words::SHOWN),
            found: std::array::from_fn(|_| Vec::with_capacity(words::SHOWN)),
            sample: None,
            just: Just::default(),
            kept: None,
            holds: false,
            swiped: None,
            fresh: false,
            piece: Piece::Foreign,
            picked: false,
            erased: false,
            typed: String::with_capacity(1024),
        };
        keys.open(Editor::default(), "", Cursor { start: -1, end: -1, composed: -1 });
        keys
    }

    /// 판의 크기(dp). 화면의 크기가 바뀔 때마다 부른다.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.size = (width, height);
    }

    /// 글자 판의 맨 위에 숫자 줄을 둘지 여부. 비밀번호를 적을 때는 이 값과 상관없이 둔다.
    pub fn set_number_row(&mut self, shown: bool) {
        if self.number_row != shown {
            self.number_row = shown;
            self.set_layer(self.board.layer);
        }
    }

    /// 넓은 화면의 판을 놓는 방법을 정한다. 화면의 크기가 바뀔 때마다 부른다.
    pub fn set_wide(&mut self, wide: Option<Wide>) {
        if self.wide != wide {
            self.wide = wide;
            self.set_layer(self.board.layer);
        }
    }

    /// 한글을 천지인으로 적을지 여부. 아니면 두벌식이다.
    pub fn set_cheonjiin(&mut self, on: bool) {
        if self.cheonjiin != on {
            self.cheonjiin = on;
            self.set_layer(self.board.layer);
        }
    }

    /// 문장의 첫 글자를 저절로 대문자로 적을지와, 띄어쓰기 두 번으로 마침표를 적을지 여부.
    pub fn set_helps(&mut self, capitals: bool, double_space: bool) {
        self.double_space = double_space;
        if self.capitals != capitals {
            self.capitals = capitals;
            self.settle();
        }
    }

    /// 이미 누르고 있는 키는 바꾸기 전의 값으로 끝난다.
    pub fn set_gestures(&mut self, gestures: Gestures) {
        let had = std::mem::replace(&mut self.gestures, gestures.fitted());
        if had.switch.has_key() != self.gestures.switch.has_key() {
            self.set_layer(self.board.layer);
        }
    }

    pub fn gestures(&self) -> Gestures {
        self.gestures
    }

    /// 제안할 사용자의 사전.
    pub fn set_dictionary(&mut self, entries: &[Entry]) {
        self.own = Own::new(entries);
        self.suggest();
    }

    /// 입력란이 열렸다. `before`는 커서 앞의 글(64자면 충분하다), `cursor`는 `EditorInfo`의 `initialSelStart`와
    /// `initialSelEnd`다. 조합 중인 글은 시스템이 이미 확정했다.
    pub fn open(&mut self, editor: Editor, before: &str, cursor: Cursor) {
        self.notice_sent(before, cursor);
        let kept = self.kept.take().filter(|_| !editor.raw && cursor.start == cursor.end);
        // 배우지 않는 칸에서 적던 조각은 배우는 칸으로 바뀌어도 세지 않는다. 비밀번호의 앞부분일 수 있다.
        let learned = std::mem::replace(&mut self.editor, editor).learns;
        if !self.holds {
            self.touches.clear();
            self.sheet.join(false);
        }
        self.used &= self.holds || kept.is_some();
        self.sheet.out.clear();
        match kept {
            Some(standing) => self.sheet.reopen(before, cursor, standing),
            None => self.sheet.open(before, cursor, editor.raw),
        }
        let inner = self.memory.lock();
        let latin = editor.latin || inner.memory().latin;
        self.recent.clone_from(&inner.memory().emoji);
        drop(inner);
        let language = if latin { Language::Latin } else { Language::Hangul };
        if !self.holds || self.language != language {
            // 앞의 글쇠 때문에 같은 입력란이 늦게 다시 열리면, 그사이에 누른 shift는 남겨 둔다.
            (self.shift, self.tapped) = (Shift::Off, None);
        }
        (self.language, self.sample) = (language, None);
        if kept.is_none() {
            (self.just, self.fresh, self.picked) = (Just::default(), false, false);
        }
        if kept.is_none() || !learned {
            self.piece = Piece::Foreign;
        }
        self.set_layer(if editor.kind.numeric() { Layer::Pad } else { Layer::Letters(self.language) });
        self.settle();
    }

    /// 다시 열린 같은 입력란의 커서 앞의 글이 `before`일 때, 적던 낱말을 이어서 적을 수 있는지 여부.
    pub fn standing(&self, before: &str) -> Standing {
        self.sheet.standing(before)
    }

    /// [`Standing::Behind`]일 때, 입력란의 끝에 있는 바꾸기 전의 글.
    pub fn behind(&self, before: &str) -> Option<Text> {
        self.sheet.behind(before)
    }

    /// 다시 열린 입력란을 읽지 못했다. 글쇠를 누르기 전에 또 열리면 [`Self::take_up`]으로 이어 간다.
    pub fn put_aside(&mut self) {
        self.sheet.put_aside();
    }

    /// [`Self::put_aside`]로 놓아 둔 조합이 있으면 다시 든다.
    pub fn take_up(&mut self) {
        self.sheet.take_up();
    }

    /// 입력란이 닫히거나 키보드의 화면을 새로 만들어 조합을 잃기 전에 떼어 둔다. 같은 입력란이 곧 다시 열리면 [`Self::take_over`]로 이어 간다.
    pub fn carry(&self) -> Option<Carried> {
        self.sheet.carry()
    }

    /// 떼어 둔 조합을 놓아 둔다. [`Resuming::resume`](crate::keyboard::resuming::Resuming::resume)이 입력란의 글을 확인하고 이어 간다.
    pub fn take_over(&mut self, carried: Carried) {
        self.sheet.take_over(carried);
    }

    /// 키보드가 닫힌 지 오래됐다. 띄어쓰기와 낱말의 제안에 쓰려고 기억한 입력란의 글을 버린다. 배운 낱말은 그대로다.
    pub fn forget_text(&mut self) {
        self.sheet.forget();
        self.suggestions.clear();
        self.typed.clear();
        self.kept = None;
        self.piece = Piece::Foreign;
    }

    /// 다른 입력란이 열렸다. 놓아 둔 조합을 버린다.
    pub fn leave_aside(&mut self) {
        self.sheet.leave_aside();
    }

    /// 다음에 열리는 것은 같은 입력란이다. 누르고 있는 글쇠를 잊지 않는다. 잊으면 누르고 있는 사이에 다시 열린 글쇠가 적히지 않는다.
    pub fn hold_on(&mut self) {
        self.holds = true;
    }

    /// 조합하는 중에 입력란이 다시 열렸다. 이 입력란에서는 글쇠 하나로 글을 한 번만 바꾼다.
    pub fn join(&mut self) {
        self.sheet.join(true);
    }

    /// 누르고 있는 글쇠를 그대로 두는지 여부.
    pub fn holds(&self) -> bool {
        self.holds
    }

    /// 입력란을 다 열었다.
    pub fn opened(&mut self) {
        self.holds = false;
    }

    /// 다음 [`Self::open`]은 적던 낱말을 그대로 두고 이어 간다. 조합하던 글이 있으면 입력란에서 밑줄을 다시 친 뒤에 부른다.
    pub fn keep(&mut self, standing: Standing) {
        self.kept = Some(standing).filter(|standing| *standing != Standing::Changed);
    }

    /// 입력란에서 밑줄이 있는, 조합 중인 글.
    pub fn composed(&self) -> Text {
        self.sheet.underlined()
    }

    pub fn down(&mut self, finger: i32, x: f32, y: f32, now: u64) -> &[Action] {
        self.sheet.out.clear();
        self.sheet.leave_aside();
        self.touches.retain(|touch| touch.finger != finger);
        self.now = now;
        self.flush();
        let composed = self.sheet.composed();
        let mut last = self.sheet.before().chars().chain(composed.chars()).rev();
        let before = [last.next(), last.next()];
        let typed = words::Strokes::join(sheet::split_word(self.sheet.before()).1, &composed);
        let typed = typed.as_ref().map_or(&[][..], words::Strokes::get);
        let picked = self.memory.lock().memory().aim.pick(&self.board, (x, y), before, typed, self.editor.suggest);
        let Some((key, sample)) = picked else { return &self.sheet.out };
        let state = match key.code {
            Code::Shift => {
                self.press_shift(now);
                Press::Held { back: None, used: false, slid: false }
            }
            Code::Layer(layer) => self.hold_layer(layer),
            // 켜진 Ctrl을 다시 누르고 있는 동안에도 Ctrl이다. 떼면 꺼진다.
            Code::Letters if self.board.layer == Layer::Control => {
                Press::Held { back: Some(Layer::Letters(self.language)), used: true, slid: false }
            }
            Code::Letters => self.hold_layer(Layer::Letters(self.language)),
            Code::Delete => {
                self.end_control();
                self.erase(false);
                Press::Erase { count: 1, next: now + self.gestures.erase.repeat().after }
            }
            Code::Left | Code::Right | Code::DeleteNext => {
                self.end_control();
                self.step(key.code);
                Press::Move { next: now + self.gestures.erase.repeat().after }
            }
            Code::Voice => {
                self.end_word();
                self.sheet.out.push(Action::Voice);
                self.settle();
                Press::Talk { since: now }
            }
            Code::Char(_)
            | Code::Stroke(_)
            | Code::Skip
            | Code::Space
            | Code::Enter
            | Code::Language
            | Code::Domain
            | Code::Shortcut(_) => Press::Tap { hold: self.hold(&key, now) },
        };
        let (width, height) = self.size;
        self.touches.push(Touch { finger, key, sample, x: x * width, y: y * height, since: now, state });
        &self.sheet.out
    }

    /// 아직 떼지 않은 키를 적는다. 앞의 손가락을 떼기 전에 다음 것을 눌러도 누른 순서대로 적히게 한다.
    fn flush(&mut self) {
        for i in 0..self.touches.len() {
            match self.touches[i].state {
                Press::Popup { chosen: 0, since } if self.now.saturating_sub(since) < ROLL => {
                    self.touches[i].state = Press::Tap { hold: None };
                }
                // 띄어쓰기를 떼기 전에 다음 키를 눌렀으면 빠르게 치다가 밀린 것이다.
                Press::Tap { .. } | Press::Popup { .. } | Press::Steer { waits: true, .. } | Press::Swipe(_) => {}
                _ => continue,
            }
            self.end_swipe(i, true, self.now);
            self.fire(i, self.now);
        }
    }

    pub fn drag(&mut self, finger: i32, x: f32, y: f32, now: u64) -> &[Action] {
        self.sheet.out.clear();
        self.slide(finger, x, y, now);
        &self.sheet.out
    }

    fn slide(&mut self, finger: i32, x: f32, y: f32, now: u64) {
        let Some(i) = self.touches.iter().position(|touch| touch.finger == finger) else { return };
        let (width, height) = self.size;
        let touch = self.touches[i];
        let (dx, dy) = (x * width - touch.x, y * height - touch.y);
        let far = dx * dx + dy * dy > SLOP * SLOP;
        let level = dx.abs() > dy.abs();
        let types = matches!(touch.key.code, Code::Char(_) | Code::Stroke(_) | Code::Skip | Code::Domain);
        match touch.state {
            Press::Tap { .. } | Press::Swipe(_) if touch.key.code == Code::Space && self.swipes() => {
                let was = matches!(touch.state, Press::Swipe(Swipe { ready: true, .. }));
                if !matches!(touch.state, Press::Swipe(_)) && !(far && level) {
                    return;
                }
                let quick = now.saturating_sub(touch.since) < QUICK;
                let enough = if quick { SWIPE_QUICK } else { SWIPE } - if was { SWIPE_BACK } else { 0.0 };
                // 비스듬히 스친 것은 민 것이 아니다.
                let ready = dx.abs() >= enough && dx.abs() >= 2.0 * dy.abs();
                self.touches[i].state = Press::Swipe(Swipe { dx, dy, ready });
            }
            Press::Tap { .. } if touch.key.code == Code::Space && self.board.layer == Layer::Voice => {}
            Press::Tap { .. } if self.gestures.slide && level && (types || touch.key.code == Code::Space) => {
                if dx.abs() > if types { STEER_LETTER } else { STEER } {
                    self.start_steering();
                    self.touches[i].state = Press::Steer { from: x * width, waits: false };
                } else if far {
                    // 밀기 시작했다. 느리게 밀어도 목록이 열리지 않게 한다.
                    self.touches[i].state = Press::Tap { hold: None };
                }
            }
            Press::Tap { .. } if touch.key.code == Code::Space => {}
            Press::Tap { .. } if far => {
                let Some(next) = self.slid_to(&touch.key, x, y) else { return };
                let hold = self.hold(&next, now);
                let touch = &mut self.touches[i];
                match (touch.key.code, next.code) {
                    (Code::Char(_) | Code::Stroke(_), Code::Char(_) | Code::Stroke(_)) => {
                        (touch.key, touch.sample, touch.state) = (next, None, Press::Tap { hold });
                    }
                    (Code::Char(_) | Code::Stroke(_), _) => {}
                    // 엔터와 한/영은 밖으로 밀면 누르지 않은 것으로 본다.
                    _ => touch.state = Press::Done,
                }
            }
            Press::Popup { since, .. } if far => {
                self.touches[i].state = Press::Popup { chosen: Popup::new(touch.key, 0).at(x), since };
            }
            Press::Held { back, used, .. } if far => {
                let Some(next) = self.slid_to(&touch.key, x, y) else { return };
                if matches!(next.code, Code::Char(_)) {
                    self.touches[i].key = next;
                    self.touches[i].state = Press::Held { back, used, slid: true };
                }
            }
            Press::Steer { mut from, mut waits } => {
                while (x * width - from).abs() >= STEP {
                    if std::mem::take(&mut waits) {
                        self.start_steering();
                    }
                    let right = x * width > from;
                    from += if right { STEP } else { -STEP };
                    self.sheet.out.push(Action::Cursor(if right { 1 } else { -1 }));
                    self.sheet.lose();
                    (self.fresh, self.piece) = (false, Piece::Foreign);
                }
                self.touches[i].state = Press::Steer { from, waits };
            }
            _ => {}
        }
    }

    /// 커서를 옮기기 전에 적던 낱말을 끝낸다.
    fn start_steering(&mut self) {
        self.end_word();
        self.just = Just::default();
        self.sample = None;
    }

    /// 누르던 키를 벗어나 옮겨 간 키.
    fn slid_to(&self, key: &Key, x: f32, y: f32) -> Option<Key> {
        let (width, height) = self.size;
        let Rect { x: left, y: top, w, h } = key.rect;
        let gap = |at: f32, start: f32, size: f32| (start - at).max(at - start - size);
        let left = gap(x, left, w) * width > LEAVE || gap(y, top, h) * height > LEAVE;
        self.board.at(x, y).filter(|next| left && next.code != key.code).copied()
    }

    pub fn up(&mut self, finger: i32, x: f32, y: f32, now: u64) -> &[Action] {
        self.sheet.out.clear();
        self.slide(finger, x, y, now);
        let Some(i) = self.touches.iter().position(|touch| touch.finger == finger) else { return &self.sheet.out };
        // 앱이 바쁘면 손을 뗀 것을 늦게 안다. 그 전에 목록이 열렸어도 뗀 시각이 일렀으면 길게 누른 것이 아니다.
        if let Press::Popup { since, .. } = self.touches[i].state
            && now < since
        {
            self.touches[i].state = Press::Tap { hold: None };
        }
        self.end_swipe(i, false, now);
        match self.touches[i].state {
            Press::Swipe(Swipe { ready: true, .. }) => {
                self.touches[i].state = Press::Done;
                self.type_key(Code::Language, None, now);
            }
            Press::Tap { .. } | Press::Popup { .. } | Press::Steer { waits: true, .. } | Press::Swipe(_) => {
                self.fire(i, now)
            }
            Press::Held { back, used, slid } => {
                let Touch { key, since, .. } = self.touches[i];
                if slid {
                    self.type_key(key.code, None, now);
                }
                self.touches[i].state = Press::Done;
                // Ctrl은 톡 눌렀을 때만 다음 키까지 남는다. 누르고 있다가 그만둔 사람은 꺼진 것으로 안다.
                let quit = key.code == Code::Layer(Layer::Control) && now.saturating_sub(since) >= SURE;
                if used || slid || quit {
                    self.release(back);
                }
            }
            Press::Talk { since } if now.saturating_sub(since) >= TALK => self.sheet.out.push(Action::VoiceEnd),
            _ => {}
        }
        self.touches.remove(i);
        &self.sheet.out
    }

    /// 시스템이 누르던 것을 모두 취소했다(`ACTION_CANCEL`).
    pub fn cancel(&mut self, now: u64) -> &[Action] {
        self.sheet.out.clear();
        while let Some(touch) = self.touches.pop() {
            self.give_up(touch, now);
        }
        &self.sheet.out
    }

    /// 시스템이 이 손가락만 취소했다. 손바닥이 닿은 것으로 본 것이다(`FLAG_CANCELED`).
    pub fn cancel_finger(&mut self, finger: i32, now: u64) -> &[Action] {
        self.sheet.out.clear();
        if let Some(i) = self.touches.iter().position(|touch| touch.finger == finger) {
            let touch = self.touches.remove(i);
            self.give_up(touch, now);
        }
        &self.sheet.out
    }

    fn give_up(&mut self, touch: Touch, now: u64) {
        match touch.state {
            Press::Held { back, used, slid } if used || slid => self.release(back),
            Press::Talk { since } if now.saturating_sub(since) >= TALK => self.sheet.out.push(Action::VoiceEnd),
            _ => {}
        }
    }

    /// 다음에 [`Self::tick`]을 부를 시각. 기다리는 일이 없으면 `None`.
    pub fn wake(&self) -> Option<u64> {
        let due = |touch: &Touch| match touch.state {
            Press::Tap { hold } => hold,
            Press::Erase { next, .. } | Press::Move { next, .. } => Some(next),
            _ => None,
        };
        self.touches.iter().filter_map(due).min()
    }

    /// 지우는 키를 누르고 있으면 다음에 지울 것과 그 시각. 더 지울 글이 없으면 `None`. 커서의 뒤에 글이 있는지는 모른다.
    fn next_erase(&self) -> Option<(Erasing, u64)> {
        let next = |touch: &Touch| match touch.state {
            Press::Move { next } if touch.key.code == Code::DeleteNext => Some((Erasing::Letter, next)),
            Press::Erase { .. } if self.sheet.is_empty() => None,
            Press::Erase { count, next } => {
                Some((if count >= LETTERS { Erasing::Word } else { Erasing::Letter }, next))
            }
            _ => None,
        };
        self.touches.iter().find_map(next)
    }

    /// `now`에 [`Self::tick`]을 부르면 지울 것. 아직 지울 차례가 아니면 `None`.
    pub fn erases(&self, now: u64) -> Option<Erasing> {
        self.next_erase().filter(|(_, next)| *next <= now).map(|(erasing, _)| erasing)
    }

    /// 지우기를 누르고 있으면 다음에 지울 것.
    pub fn erasing(&self) -> Option<Erasing> {
        self.next_erase().map(|(erasing, _)| erasing)
    }

    /// 길게 누른 키와 되풀이하는 지우기를 처리한다. 시각이 되기 전에 부르면 아무 일도 하지 않는다.
    pub fn tick(&mut self, now: u64) -> &[Action] {
        self.sheet.out.clear();
        for i in 0..self.touches.len() {
            let touch = self.touches[i];
            self.touches[i].state = match touch.state {
                Press::Tap { hold: Some(at) } if at <= now => match touch.key.code {
                    Code::Language => {
                        self.sheet.out.push(Action::Keyboards);
                        Press::Done
                    }
                    Code::Space => Press::Steer { from: touch.x, waits: true },
                    _ => Press::Popup { chosen: 0, since: at },
                },
                Press::Erase { count, next } if next <= now => {
                    let words = count >= LETTERS;
                    self.erase(words);
                    let repeat = self.gestures.erase.repeat();
                    let faster = repeat.first.saturating_sub(u64::from(count) * REPEAT_FASTER).max(repeat.last);
                    // 늦게 불렸어도 밀린 만큼 한꺼번에 지우지 않는다.
                    Press::Erase { count: count + 1, next: now + if words { repeat.word } else { faster } }
                }
                Press::Move { next } if next <= now => {
                    self.step(touch.key.code);
                    Press::Move { next: now + MOVE }
                }
                state => state,
            };
        }
        &self.sheet.out
    }

    /// 커서를 글자 하나만큼 옮기거나, 커서 뒤의 글자를 지운다.
    fn step(&mut self, code: Code) {
        self.start_steering();
        self.sheet.out.push(match code {
            Code::DeleteNext => Action::EraseNext,
            Code::Left => Action::Cursor(-1),
            _ => Action::Cursor(1),
        });
        self.sheet.lose();
        (self.fresh, self.piece) = (false, Piece::Foreign);
    }

    /// 커서가 옮겨졌다. 이 키보드가 옮긴 것이 아니면 `true`이고, 화면은 이어서 [`Self::sync`]를 부른다.
    pub fn selected(&mut self, cursor: Cursor) -> bool {
        self.sheet.moved(cursor)
    }

    /// [`Self::sync`]에 넘길, 커서 앞의 글을 읽는 길이(UTF-16).
    pub fn reading(&self) -> usize {
        self.sheet.reading()
    }

    /// 지금 복사해 둔 것이 `at`에 복사한 것이다. 앞서 알린 것과 다르면 새로 복사했다.
    pub fn set_clip(&mut self, at: Option<u64>) {
        if at.is_some() && self.clip != at {
            (self.clip, self.used) = (at, false);
            self.suggest();
        }
    }

    /// 커서 바로 뒤의 글자. [`Self::open`]과 [`Self::sync`] 뒤에 부른다. 글의 끝이거나 읽지 못했으면 `None`이다.
    pub fn set_after(&mut self, after: Option<char>) {
        self.sheet.set_after(after);
        self.suggest();
    }

    /// 커서 앞의 글을 [`Self::reading`]만큼 다시 읽었다.
    pub fn sync(&mut self, before: &str) -> &[Action] {
        self.sheet.out.clear();
        self.notice_sent(before, self.sheet.seen());
        if !self.sheet.sync(before) {
            (self.just, self.fresh, self.sample) = (Just::default(), false, None);
            (self.piece, self.picked) = (Piece::Foreign, false);
        }
        self.settle();
        &self.sheet.out
    }

    /// 앱이 글을 비웠으면, 보내기 버튼으로 보낸 것으로 보고 마지막 조각까지 배운다. 메신저에서는 마지막 낱말의 뒤에 띄어쓰기도 엔터도 치지
    /// 않는다. 커서만 맨 앞으로 옮긴 것과 가리지 못하지만, 그때도 조각은 다 적은 것이다.
    fn notice_sent(&mut self, before: &str, cursor: Cursor) {
        let emptied = before.is_empty() && cursor.start == 0 && cursor.end == 0;
        if !emptied || self.erased || self.sheet.before().is_empty() && self.sheet.glyph().is_none() {
            return;
        }
        self.end_piece();
        self.sheet.out.clear();
        if let Some(permit) = TalkPermit::of(&self.editor).filter(|_| self.sheet.is_typed()) {
            self.memory.habits.type_text(&permit, self.sheet.before());
        }
        self.memory.habits.send();
    }

    /// 화면이 커서 바로 앞의 글 `from`을 `to`로 바꿨다. 시스템이 알리기 전에 친 글자도 이어서 조합하게 한다.
    pub fn rewritten(&mut self, from: &str, to: &str) {
        self.sheet.rewritten(from, to);
    }

    /// 조합 중인 글을 확정한다. 받아쓰기의 글을 넣거나 키보드를 닫기 전에 부른다.
    pub fn finish(&mut self) -> &[Action] {
        self.sheet.leave_aside();
        self.sheet.out.clear();
        self.end_piece();
        self.settle();
        &self.sheet.out
    }

    /// 입력란을 떠났다. 키보드가 닫힐 때 [`Self::finish`] 뒤에 부른다.
    pub fn leave(&mut self) {
        self.memory.habits.leave();
    }

    /// 판을 바꾼다. 판 밖에 있는 버튼으로 이모지 판을 열 때 쓴다.
    pub fn show(&mut self, layer: Layer) {
        if !self.holds {
            self.touches.clear();
        }
        self.set_layer(layer);
        self.settle();
    }

    /// 이모지를 넣는다.
    pub fn emoji(&mut self, emoji: &str) -> &[Action] {
        self.sheet.leave_aside();
        self.sheet.out.clear();
        self.flush();
        self.just = Just::default();
        self.put_emoji(emoji);
        self.settle();
        &self.sheet.out
    }

    fn put_emoji(&mut self, emoji: &str) {
        self.end_piece();
        self.picked = false;
        self.sheet.put(emoji);
        if !self.editor.field.secret && !self.editor.locked {
            let mut inner = self.memory.lock();
            inner.use_emoji(emoji);
            self.recent.clone_from(&inner.memory().emoji);
        }
    }

    /// 복사한 글을 붙여넣는다. 무엇이 들어갔는지는 시스템이 커서를 알려 준 뒤에 입력란을 다시 읽어 안다.
    pub fn paste(&mut self) -> &[Action] {
        self.sheet.leave_aside();
        self.sheet.out.clear();
        self.flush();
        self.order(Action::Paste);
        self.settle();
        &self.sheet.out
    }

    /// 입력란의 글이나 고른 곳을 앱이 바꾸게 한다.
    fn order(&mut self, action: Action) {
        self.end_word();
        (self.just, self.sample, self.piece) = (Just::default(), None, Piece::Foreign);
        self.picked = false;
        self.sheet.out.push(action);
        // 복사는 글도 고른 곳도 바꾸지 않아 앱이 알리지 않는다.
        if action != Action::Shortcut(Shortcut::Copy) {
            self.sheet.unknow();
        }
    }

    /// 이 키보드로 낱말을 적는 중인지 여부.
    pub fn in_word(&self) -> bool {
        self.fresh || self.sheet.glyph().is_some()
    }

    /// 최근에 쓴 이모지. 마지막에 쓴 것이 처음이다.
    pub fn recent(&self) -> &[String] {
        &self.recent
    }

    /// 지금 제안하는 것. 적던 낱말을 바꿀 것, 다음에 쓸 낱말, 이모지의 차례다.
    pub fn suggestions(&self) -> &[Suggestion] {
        &self.suggestions
    }

    /// 제안을 넣고 뒤를 한 칸 띄운다. 지우기 한 번이면 그 칸만 없어져 조사를 이어 적을 수 있다.
    ///
    /// 뒤에 이미 글이 있으면 띄우지 않는다. 그것이 칸이면 이어서 다음 낱말을 고를 때 그 앞에 한 칸을 넣는다.
    pub fn pick(&mut self, index: usize) -> &[Action] {
        self.sheet.leave_aside();
        self.sheet.out.clear();
        let Some(&Suggestion { text, what }) = self.suggestions.get(index) else { return &self.sheet.out };
        self.flush();
        self.used = true;
        if what == What::Emoji {
            if self.just.gap && self.sheet.before().ends_with(' ') {
                self.sheet.cut(1);
            }
            self.put_emoji(&text);
        } else {
            self.put_word(text, what);
        }
        let gap = self.sheet.after().is_none_or(|c| c == '\n');
        if gap {
            self.sheet.put(" ");
        }
        (self.just, self.sample) = (Just { gap, ..Just::default() }, None);
        self.settle();
        &self.sheet.out
    }

    fn put_word(&mut self, word: Text, what: What) {
        if what == What::Next
            && !(self.sheet.composed().is_empty() && self.sheet.before().ends_with(char::is_whitespace))
        {
            self.end_piece();
            self.sheet.put(" ");
        }
        self.start_piece();
        // 조각이 이메일이나 링크가 될 수 있으므로 끝난 뒤에 센다.
        self.piece = if matches!(self.piece, Piece::Foreign) { Piece::Foreign } else { Piece::Picked(word) };
        let typed = sheet::split_word(self.sheet.before()).1;
        let length = typed.len();
        match word.strip_prefix(typed) {
            Some(rest) => self.sheet.swap(rest),
            None => {
                self.sheet.swap("");
                self.sheet.cut(length);
                self.sheet.put(&word);
            }
        }
        (self.fresh, self.picked) = (false, true);
        self.spend_shift();
    }

    /// 제안한 낱말을 잊게 해도 되는지 여부. 기기가 잠긴 동안에는 다른 사람이 누를 수 있다.
    pub fn may_forget(&self) -> bool {
        !self.editor.locked
    }

    /// 배운 낱말을 잊는다. 사용자가 제안을 길게 눌러 지울 때 쓴다.
    pub fn forget(&mut self, word: &str) {
        self.memory.habits.forget(word);
        self.suggest();
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    pub fn shift(&self) -> Shift {
        self.shift
    }

    /// 지금 이 키를 누르면 적는 글자. shift를 적용한다. 글자를 적는 키가 아니면 `None`.
    pub fn face(&self, key: &Key) -> Option<char> {
        let Code::Char(c) = key.code else { return None };
        Some(if self.shifts() { shifted(c) } else { c })
    }

    /// 손가락이 누르고 있는 키인지 여부.
    pub fn pressed(&self, key: &Key) -> bool {
        self.touches.iter().any(|touch| touch.state != Press::Done && touch.key.rect == key.rect)
    }

    pub fn popup(&self) -> Option<Popup> {
        self.touches.iter().find_map(|touch| match touch.state {
            Press::Popup { chosen, .. } => Some(Popup::new(touch.key, chosen)),
            _ => None,
        })
    }

    /// 키를 밀어 커서를 옮기고 있거나, 띄어쓰기를 길게 눌러 옮길 수 있는지 여부.
    pub fn steering(&self) -> bool {
        self.touches.iter().any(|touch| matches!(touch.state, Press::Steer { .. }))
    }

    /// 띄어쓰기를 옆으로 밀면 언어가 바뀌는지 여부. 숫자판과 음성 판처럼 글자가 없는 판에서는 바뀌지 않는다.
    pub fn swipes(&self) -> bool {
        self.gestures.switch.swipes() && matches!(self.board.layer, Layer::Letters(_) | Layer::Symbols | Layer::More)
    }

    /// 띄어쓰기를 옆으로 밀던 손가락이면 어떻게 끝났는지 적어 둔다. `rolled`면 떼기 전에 다음 키를 눌렀다.
    fn end_swipe(&mut self, i: usize, rolled: bool, now: u64) {
        let touch = self.touches[i];
        if let Press::Swipe(Swipe { dx, dy, ready }) = touch.state {
            let ms = now.saturating_sub(touch.since);
            self.swiped = Some(Swiped { dx, dy, ms, switched: ready && !rolled, rolled });
        }
    }

    /// 마지막으로 물은 뒤에 띄어쓰기를 옆으로 밀고 끝낸 것.
    pub fn take_swiped(&mut self) -> Option<Swiped> {
        self.swiped.take()
    }

    /// 띄어쓰기를 옆으로 밀고 있으면 민 거리와, 떼면 바뀌는지 여부.
    pub fn swiping(&self) -> Option<Swipe> {
        self.touches.iter().find_map(|touch| if let Press::Swipe(swipe) = touch.state { Some(swipe) } else { None })
    }

    /// 한글과 영문을 바꾼다. 밀 수 없는 화면 낭독기가 쓴다.
    pub fn switch_language(&mut self, now: u64) -> &[Action] {
        self.sheet.out.clear();
        self.flush();
        self.type_key(Code::Language, None, now);
        &self.sheet.out
    }

    /// 글자 판의 언어. 글자 판이 아니면 돌아갈 판의 언어다.
    pub fn language(&self) -> Language {
        self.language
    }

    /// 길게 누를 수 있는 키면 길게 누른 것으로 보는 시각.
    fn hold(&self, key: &Key, now: u64) -> Option<u64> {
        let hold = u64::from(self.gestures.hold_ms);
        match key.code {
            // 음성 판에서는 고리의 버튼이라 끌면 고리가 움직인다.
            Code::Space if self.board.layer == Layer::Voice => None,
            Code::Space => self.gestures.space.then_some(now + hold.max(SURE)),
            Code::Language => Some(now + hold.max(SURE)),
            _ => (!key.hold.is_empty()).then_some(now + hold),
        }
    }

    fn set_layer(&mut self, layer: Layer) {
        if let Layer::Letters(language) = layer {
            self.language = language;
        } else {
            self.shift = Shift::Off;
        }
        let numbers = self.number_row || self.editor.kind == Kind::Password;
        let kind = self.editor.kind;
        // 나누지 않은 천지인과 거기에서 연 판은 좁으므로 휴대폰의 판을 쓴다.
        let narrow = self.cheonjiin && self.language == Language::Hangul;
        let wide = self.wide.filter(|wide| wide.split || !narrow);
        self.board = if narrow && matches!(layer, Layer::Letters(_)) {
            wide.map_or_else(|| Board::cheonjiin(kind), |wide| Board::split_cheonjiin(kind, wide))
        } else {
            let board = match wide {
                Some(wide) => Board::wide(layer, kind, numbers, wide),
                None => Board::new(layer, kind, numbers),
            };
            let symbols = matches!(layer, Layer::Symbols | Layer::More);
            if symbols && self.language == Language::Latin { board.with_dollar() } else { board }
        };
        self.board.narrow = narrow;
        if !self.gestures.switch.has_key() {
            self.board = self.board.clone().without_language();
        }
    }

    fn hold_layer(&mut self, layer: Layer) -> Press {
        let back = Some(self.board.layer);
        self.set_layer(layer);
        self.settle();
        Press::Held { back, used: false, slid: false }
    }

    fn release(&mut self, back: Option<Layer>) {
        match back {
            Some(layer) => self.set_layer(layer),
            None => self.shift = Shift::Off,
        }
        self.settle();
    }

    fn press_shift(&mut self, now: u64) {
        let double = self.tapped.take().is_some_and(|at| now.saturating_sub(at) <= DOUBLE_SHIFT);
        self.shift = match self.shift {
            Shift::Locked => Shift::Off,
            _ if double => Shift::Locked,
            Shift::Off => Shift::Once,
            Shift::Auto | Shift::Once => Shift::Off,
        };
        self.tapped = (!double).then_some(now);
    }

    /// shift 키를 누르고 있는지 여부.
    fn holds_shift(&self) -> bool {
        self.touches.iter().any(|touch| matches!(touch.state, Press::Held { back: None, .. }))
    }

    fn shifts(&self) -> bool {
        self.shift != Shift::Off || self.holds_shift()
    }

    /// 한 글자를 적었으므로 고정하지 않은 shift를 끈다.
    fn spend_shift(&mut self) {
        if self.shift != Shift::Locked && !self.holds_shift() {
            self.shift = Shift::Off;
        }
        self.tapped = None;
    }

    /// 누르던 키가 하는 일을 한다.
    fn fire(&mut self, i: usize, now: u64) {
        let touch = self.touches[i];
        self.touches[i].state = Press::Done;
        let chosen = match touch.state {
            Press::Popup { chosen, .. } => touch.key.hold.get(chosen).copied(),
            _ => None,
        };
        self.type_key(touch.key.code, chosen, now);
        if chosen.is_none() && self.editor.learns {
            self.sample = touch.sample;
        }
    }

    /// `chosen`은 길게 눌러 고른 글.
    fn type_key(&mut self, code: Code, chosen: Option<&str>, now: u64) {
        self.used = true;
        if let Some(sample) = self.sample.take() {
            self.memory.lock().learn_touch(sample);
        }
        for touch in &mut self.touches {
            if let Press::Held { used, .. } = &mut touch.state {
                *used = true;
            }
        }
        let just = std::mem::take(&mut self.just);
        let control = self.board.layer == Layer::Control;
        self.end_control();
        match (code, chosen) {
            (Code::Shortcut(shortcut), _) => {
                self.order(match shortcut {
                    Shortcut::Paste => Action::Paste,
                    Shortcut::Undo if self.shifts() => Action::Shortcut(Shortcut::Redo),
                    _ => Action::Shortcut(shortcut),
                });
                self.spend_shift();
            }
            (Code::Char(_), _) if control => {}
            (Code::Char(_) | Code::Stroke(_), Some(text)) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => self.letter(c, just),
                    _ => {
                        self.end_word();
                        self.start_piece();
                        self.sheet.put(text);
                    }
                }
                self.spend_shift();
            }
            (Code::Char(c), None) => {
                self.letter(c, just);
                self.spend_shift();
            }
            (Code::Stroke(key), None) => {
                self.start_word();
                self.sheet.stroke(key, now);
            }
            (Code::Skip, _) => {
                if self.sheet.glyph().is_some() {
                    // 낱말은 끝나지 않았다.
                    self.sheet.finish();
                } else {
                    self.end_word();
                    self.piece = Piece::Foreign;
                    self.sheet.out.push(Action::Cursor(1));
                    self.sheet.lose();
                }
            }
            (Code::Domain, _) => {
                self.end_word();
                self.start_piece();
                self.sheet.put(".com");
            }
            (Code::Space, _) => self.space(just, now),
            (Code::Enter, _) => {
                if self.editor.submits && just.gap && self.sheet.before().ends_with(' ') {
                    self.sheet.cut(1);
                }
                self.end_piece();
                if self.editor.submits { self.sheet.out.push(Action::Submit) } else { self.sheet.put("\n") }
            }
            (Code::Language, _) => {
                self.end_word();
                let latin = self.language == Language::Hangul;
                // 앱이 바란 영문 자판을 바꾼 것은 다른 입력란에 이어지지 않는다.
                if !self.editor.latin {
                    self.memory.lock().set_latin(latin);
                }
                self.shift = Shift::Off;
                // 판을 바꾸는 키를 누른 채 언어를 바꿨으면, 그 키를 뗄 때 앞의 언어로 돌아가지 않는다.
                for touch in &mut self.touches {
                    if matches!(touch.state, Press::Held { back: Some(_), .. }) {
                        touch.state = Press::Done;
                    }
                }
                // 기호 판에서 눌러도 삼성 키보드처럼 바꾼 언어의 글자 판을 연다.
                self.set_layer(Layer::Letters(if latin { Language::Latin } else { Language::Hangul }));
            }
            _ => {}
        }
        self.settle();
    }

    /// 키 하나를 눌렀다. Ctrl은 누르고 있는 동안이나 다음 키 하나까지만 켜져 있다.
    fn end_control(&mut self) {
        if self.board.layer != Layer::Control {
            return;
        }
        let mut held = false;
        for touch in &mut self.touches {
            if let Press::Held { back: Some(_), used, .. } = &mut touch.state {
                (*used, held) = (true, true);
            }
        }
        if !held {
            self.set_layer(Layer::Letters(self.language));
        }
    }

    fn letter(&mut self, c: char, just: Just) {
        let c = if self.shifts() { shifted(c) } else { c };
        if hangul::is_jamo(c) || sheet::is_word(c) {
            self.start_word();
        } else {
            self.end_word();
            if just.gap && matches!(c, '.' | ',' | '?' | '!' | ':' | ';' | ')') && self.sheet.before().ends_with(' ') {
                self.sheet.cut(1);
            }
            self.start_piece();
        }
        if hangul::is_jamo(c) {
            self.sheet.jamo(c);
        } else {
            self.sheet.put(&Text::from(c));
        }
    }

    /// 낱말의 첫 글자를 적기 전에 부른다.
    fn start_word(&mut self) {
        self.start_piece();
        if self.sheet.glyph().is_none() && sheet::split_word(self.sheet.before()).1.is_empty() {
            (self.fresh, self.picked) = (true, false);
        }
    }

    fn space(&mut self, just: Just, now: u64) {
        self.just.spaced = Some(now);
        // 저절로 띄운 뒤에 습관대로 누른 띄어쓰기는 이미 한 것이다.
        if just.gap && self.sheet.before().ends_with(' ') {
            return;
        }
        let Editor { field, kind, raw, .. } = self.editor;
        let sentence = kind == Kind::Text && !field.phrase && !raw;
        let double = self.double_space && just.spaced.is_some_and(|at| now.saturating_sub(at) <= DOUBLE_SPACE);
        let after_word = |before: &str| {
            let word = before.strip_suffix(' ').and_then(|word| word.chars().next_back());
            word.is_some_and(|c| c.is_alphanumeric() || matches!(c, ')' | ']' | '"' | '\'' | '”' | '’'))
        };
        if sentence && double && after_word(self.sheet.before()) {
            self.sheet.cut(1);
            self.sheet.put(". ");
            self.just = Just { stopped: true, ..Just::default() };
        } else {
            self.end_piece();
            self.sheet.put(" ");
        }
    }

    /// 조각의 첫 글자를 적기 전에 부른다. 띄어쓰기의 바로 뒤가 아니면 앞의 글이 이 키보드로 적은 것인지 모른다.
    fn start_piece(&mut self) {
        self.erased = false;
        if matches!(self.piece, Piece::Picked(_)) && self.sheet.before().ends_with(' ') {
            self.end_piece();
        }
        let before = self.sheet.before();
        let known = !before.is_empty() || self.sheet.whole();
        if self.sheet.glyph().is_none() && known && before.chars().next_back().is_none_or(char::is_whitespace) {
            self.piece = Piece::Typed;
        }
    }

    fn erase(&mut self, word: bool) {
        self.erased = true;
        self.sample = None;
        let just = std::mem::take(&mut self.just);
        if word {
            self.sheet.delete_word();
        } else if just.stopped && self.sheet.before().ends_with(". ") {
            // 마침표를 바라지 않았으면 지우기 한 번으로 띄어쓰기 두 번을 되돌린다.
            self.sheet.cut(2);
            self.sheet.put("  ");
        } else {
            self.sheet.delete();
        }
        // 낱말을 다 지웠다. 더 지우면 앞의 낱말이고, 그 낱말은 이 키보드로 적은 것이 아닐 수 있다.
        let in_word = self.sheet.glyph().is_some() || !sheet::split_word(self.sheet.before()).1.is_empty();
        // 저절로 띄운 칸만 지웠으면 고른 낱말은 그대로다.
        let gap = just.gap && !word;
        (self.fresh, self.picked) = (self.fresh && in_word, self.picked && in_word && gap);
        // 조각을 다 지웠거나, 고른 제안을 지웠다. 지운 제안은 바라던 낱말이 아니다.
        let left = self.sheet.before().chars().next_back().is_some_and(|c| !c.is_whitespace());
        if matches!(self.piece, Piece::Picked(_)) && !gap || self.sheet.glyph().is_none() && !left {
            self.piece = Piece::Foreign;
        }
        self.settle();
    }

    /// 조합 중인 글을 확정한다.
    fn end_word(&mut self) {
        self.sheet.finish();
        self.fresh = false;
    }

    /// 조합 중인 글을 확정하고, 띄어쓰기로 나눈 조각을 다 적었으면 그 낱말을 배운다.
    ///
    /// 낱말마다 배우면 "hong@example.com"에서 "@"를 적기 전에 "hong"을 배운다.
    fn end_piece(&mut self) {
        self.end_word();
        let piece = std::mem::take(&mut self.piece);
        let Some(permit) = Permit::of(&self.editor) else { return };
        // 고른 제안의 뒤에는 저절로 띄운 칸이 있다.
        let before = self.sheet.before();
        let before = if matches!(piece, Piece::Picked(_)) { before.trim_end_matches(' ') } else { before };
        let start = before
            .rfind(char::is_whitespace)
            .map_or(0, |at| at + before[at..].chars().next().map_or(0, char::len_utf8));
        let text = &before[start..];
        // 조각의 앞이 잘렸으면 무엇인지 알 수 없다.
        if start == 0 && !self.sheet.whole() || !is_plain(text) {
            return;
        }
        match piece {
            Piece::Foreign => {}
            Piece::Picked(word) => {
                // 사전의 "생일 선물"처럼 칸이 든 말은 조각 하나에 없다. 세는 것은 낱말 하나이므로 넘어간다.
                if let Some(at) = text.find(&*word) {
                    let head = &before[..start + at];
                    let previous = leading(head, words::last_words(&before[..start + at + word.len()]).0);
                    self.memory.type_word(&permit, &word, previous, false);
                }
            }
            Piece::Typed => {
                let mut end = start;
                for part in text.split_inclusive(|c| !sheet::is_word(c)) {
                    end += part.len();
                    let word = part.trim_end_matches(|c| !sheet::is_word(c));
                    self.learn_word(&permit, &before[..end - part.len() + word.len()]);
                }
            }
        }
    }

    /// `before`의 마지막 낱말을 배운다.
    fn learn_word(&self, permit: &Permit, before: &str) {
        let (previous, word) = words::last_words(before);
        // 모음이 되지 못한 획이 남아 있으면 잘못 친 것이다.
        if word.contains(cheonjiin::DOT) {
            return;
        }
        let head = &before[..before.len() - word.len()];
        let previous = leading(head, previous);
        // 문장의 첫 글자여서 대문자로 적은 낱말은 소문자로 배운다.
        let first = self.editor.caps != Caps::Never && sheet::capital(head, Caps::Sentences, true);
        let plain = word.chars().skip(1).all(|c| !c.is_uppercase());
        if first && plain && word.starts_with(char::is_uppercase) {
            self.memory.type_word(permit, &word.to_lowercase(), previous, false);
        } else {
            self.memory.type_word(permit, word, previous, true);
        }
    }

    /// 글이 바뀐 뒤에 대문자와 제안을 맞춘다.
    fn settle(&mut self) {
        if matches!(self.shift, Shift::Off | Shift::Auto) && !self.holds_shift() {
            let latin = self.board.layer == Layer::Letters(Language::Latin);
            let capital = self.capitals && latin && self.sheet.starts_capital(self.editor.caps);
            self.shift = if capital { Shift::Auto } else { Shift::Off };
        }
        self.suggest();
    }

    fn suggest(&mut self) {
        self.suggestions.clear();
        if !self.editor.suggest {
            return;
        }
        let before = self.sheet.before();
        let (previous, word) = words::last_words(before);
        self.typed.clear();
        self.typed.push_str(word);
        self.typed.push_str(&self.sheet.composed());
        let (habits, own) =
            if self.editor.locked { (&self.blank.0, &self.blank.1) } else { (&self.memory.habits, &self.own) };
        let [words, next] = &mut self.found;
        words.clear();
        if !self.typed.is_empty() && !self.picked {
            habits.suggest(own, &self.typed, previous, words);
        }
        let (last, least) = match self.typed.as_str() {
            "" => (previous, 0.0),
            typed => (typed, words::LIKELY),
        };
        next.clear();
        // "제미나|로"처럼 바로 뒤에 글자나 부호가 있으면, 다음에 쓸 것을 넣을 때 그것이 떨어진다.
        let ends = self.used && self.sheet.after().is_none_or(char::is_whitespace);
        if ends && (!last.is_empty() || words::is_over(before)) {
            // 빈 칸에는 붙여넣기 버튼을 두고, 한 글자라도 적은 뒤에 제안한다.
            habits.next_words(own, leading(before, leading(&self.typed, last)), least, next);
        }
        next.retain(|word| !words.contains(word) && **word != *last);
        // 검색어에는 이모지를 쓰지 않는다.
        let fits = ends && !self.editor.field.phrase;
        let emoji = fits.then(|| matching::matching(before, last)).flatten().and_then(Text::new);
        // 종류마다 한 자리를 먼저 주고, 남은 자리는 적는 낱말에 준다.
        let room = words::SHOWN - usize::from(emoji.is_some());
        words.truncate(room - next.len().min(1));
        next.truncate(room - words.len());
        let of = |what| move |&text: &Text| Suggestion { text, what };
        self.suggestions.extend(words.iter().map(of(What::Whole)));
        self.suggestions.extend(next.iter().map(of(What::Next)));
        self.suggestions.extend(emoji.iter().map(of(What::Emoji)));
    }
}

#[cfg(test)]
mod tests;
