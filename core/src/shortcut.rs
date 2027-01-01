//! PC에서 받아쓰기를 시작하고 끝내는 단축키. 누른 키를 차례로 받아 할 일을 정한다.
//!
//! 오른쪽 Alt처럼 다른 키와 함께 쓰는 키도 고를 수 있으므로, 누를 때가 아니라 다른 키 없이 떼었을 때 단축키로 본다. 그래서
//! Alt+Tab 같은 원래의 쓰임새는 그대로 남는다.
//!
//! 모든 앱에서 누른 키가 여기를 거치므로, 단축키에 쓰지 않는 키는 [`Key::Other`]로만 받는다. 무엇을 눌렀는지는 알 수 없다.

use serde::{Deserialize, Serialize};

use crate::say::desk;

/// 단축키로 고를 수 있는 키. 글자를 치거나 커서를 옮기거나 한/영을 바꾸는 키는 없다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub enum Keys {
    RightAlt,
    RightCtrl,
    /// Ctrl을 누른 채 Win. 오른쪽 Alt가 한/영 키인 PC에서 쓴다.
    CtrlWin,
    CapsLock,
    ScrollLock,
    Pause,
    /// F1부터 F24까지. F12는 디버거의 키라서 없다.
    Function(u8),
}

// Windows의 가상 키 번호.
const PAUSE: u16 = 0x13;
const CAPS_LOCK: u16 = 0x14;
const LEFT_WIN: u16 = 0x5b;
const F1: u16 = 0x70;
const F12: u16 = 0x7b;
const F24: u16 = 0x87;
const SCROLL_LOCK: u16 = 0x91;
const SHIFTS: [u16; 3] = [0x10, 0xa0, 0xa1];
const LEFT_CTRLS: [u16; 2] = [0x11, 0xa2];
const RIGHT_CTRL: u16 = 0xa3;
const RIGHT_ALT: u16 = 0xa5;

impl Keys {
    /// 고르는 동안 누른 키. `ctrl`은 Ctrl이 눌려 있는지 여부다. 함께 누를 키를 더 기다려야 하면 `None`이고, 쓸 수 없는 키이면
    /// `Some(None)`이다.
    pub fn picked(code: u16, ctrl: bool) -> Option<Option<Self>> {
        Some(Some(match code {
            RIGHT_ALT => Self::RightAlt,
            RIGHT_CTRL => Self::RightCtrl,
            LEFT_WIN if ctrl => Self::CtrlWin,
            CAPS_LOCK => Self::CapsLock,
            SCROLL_LOCK => Self::ScrollLock,
            PAUSE => Self::Pause,
            F1..=F24 if code != F12 => Self::Function((code - F1) as u8 + 1),
            _ if LEFT_CTRLS.contains(&code) || SHIFTS.contains(&code) => return None,
            _ => return Some(None),
        }))
    }

    /// 누른 것을 알아볼 키의 번호. [`Self::CtrlWin`]이면 Win이다.
    pub fn code(self) -> u16 {
        match self {
            Self::RightAlt => RIGHT_ALT,
            Self::RightCtrl => RIGHT_CTRL,
            Self::CtrlWin => LEFT_WIN,
            Self::CapsLock => CAPS_LOCK,
            Self::ScrollLock => SCROLL_LOCK,
            Self::Pause => PAUSE,
            Self::Function(number) => F1 + u16::from(number.clamp(1, 24)) - 1,
        }
    }

    /// 다른 키와 함께 쓰지 않고 혼자 일하는 키인지 여부. 쓰던 앱에 넘기면 F5는 새로 고치고 CapsLock은 대문자로 바꾼다.
    pub fn is_alone(self) -> bool {
        !matches!(self, Self::RightAlt | Self::RightCtrl | Self::CtrlWin)
    }

    /// 누를 때마다 켜짐이 바뀌는 키인지 여부.
    pub fn toggles(self) -> bool {
        matches!(self, Self::CapsLock | Self::ScrollLock)
    }

    /// 운영체제에 단축키로 등록할 수 있는지 여부. 등록하면 쉬는 동안 다른 글쇠를 지켜보지 않아도 된다. Ctrl과 Alt는 등록해도 누른 것을
    /// 알리지 않고, Caps Lock과 Scroll Lock은 등록해도 켜짐이 바뀐다.
    pub fn can_register(self) -> bool {
        matches!(self, Self::Pause | Self::Function(_))
    }

    /// 누르고 있는 동안 듣는 방법과 함께 쓸 수 있는지 여부. 적는 글이 누르고 있는 Ctrl과 함께 누른 글쇠가 되면 안 된다.
    pub fn can_hold(self) -> bool {
        self != Self::CtrlWin
    }

    /// 화면에 적는 이름.
    pub fn name(self) -> String {
        match self {
            Self::RightAlt => desk::right_alt().into(),
            Self::RightCtrl => desk::right_ctrl().into(),
            Self::CtrlWin => "Ctrl+Win".into(),
            Self::CapsLock => "Caps Lock".into(),
            Self::ScrollLock => "Scroll Lock".into(),
            Self::Pause => "Pause".into(),
            Self::Function(number) => format!("F{number}"),
        }
    }

    /// 설정에 저장하는 이름. 바꾸면 저장해 둔 설정을 읽지 못한다.
    pub fn id(self) -> String {
        match self {
            Self::RightAlt => "right-alt".into(),
            Self::RightCtrl => "right-ctrl".into(),
            Self::CtrlWin => "ctrl-win".into(),
            Self::CapsLock => "caps-lock".into(),
            Self::ScrollLock => "scroll-lock".into(),
            Self::Pause => "pause".into(),
            Self::Function(number) => format!("f{number}"),
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        let plain = [Self::RightAlt, Self::RightCtrl, Self::CtrlWin, Self::CapsLock, Self::ScrollLock, Self::Pause];
        let numbers = (1..=24).filter(|&number| number != 12);
        plain.into_iter().chain(numbers.map(Self::Function)).find(|keys| keys.id() == id)
    }
}

impl From<Keys> for String {
    fn from(keys: Keys) -> Self {
        keys.id()
    }
}

impl TryFrom<String> for Keys {
    type Error = String;

    fn try_from(id: String) -> Result<Self, String> {
        Self::from_id(&id).ok_or(id)
    }
}

/// 듣기를 시작하고 끝내는 방법.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// 한 번 눌러 시작하고 다시 눌러 끝낸다.
    #[default]
    Press,
    /// 누르고 있는 동안 듣는다.
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// 고른 단축키.
    Shortcut,
    Escape,
    /// 단축키와 함께 누르면 마지막 글을 다시 넣는 키(V). 누르고 있는 동안 듣는 방법에서는 말하던 것을 버리게 되므로 쓰지 않는다.
    Again,
    Other,
}

/// 키를 누르거나 뗀 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub key: Key,
    pub down: bool,
    /// 처음 정한 때부터 흐른 시간(ms).
    pub at: u64,
    /// 이 앱이 글을 적으려고 넣은 것인지 여부. 다른 프로그램이 넣은 키는 사용자가 누른 것으로 본다.
    pub own: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Start,
    Finish,
    /// 글을 넣지 않고 끝낸다.
    Discard,
    /// 마지막 글을 다시 넣는다.
    Again,
}

/// 키 하나를 받은 뒤 할 일.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub act: Option<Act>,
    /// 쓰던 앱에 이 키를 넘기지 않는다.
    pub swallow: bool,
    /// 이 키를 넘기기 전에 아무 일도 하지 않는 키를 하나 넣는다. Alt나 Win만 눌렀다 떼면 메뉴가 열리는 것을 막는다.
    pub cover: bool,
    /// 이 키를 넘기기 전에, 넘기지 않고 두었던 단축키를 누른 것으로 넣는다.
    pub replay: bool,
}

/// 이보다 오래 누르고 있다가 떼면 단축키로 보지 않는다. 다른 키를 누르려다 그만둔 것이다.
const LONGEST_PRESS: u64 = 800;

/// 누르고 있으면 같은 키가 되풀이해서 온다. 이보다 오래 오지 않다가 다시 눌렸으면 뗀 것을 놓친 것이다. 누른 채 화면이 잠기거나 관리자
/// 권한의 창이 앞에 오면 뗀 것이 오지 않는다. Windows에서 고를 수 있는 가장 긴 되풀이의 시작은 1초다.
const LOST: u64 = 1500;

/// 단축키를 누르고 있는 동안의 상태.
#[derive(Clone, Copy, Debug)]
struct Held {
    since: u64,
    /// 마지막으로 누른 것이 온 때.
    last: u64,
    /// 다른 키도 눌렀는지 여부.
    mixed: bool,
    /// 쓰던 앱도 이 키가 눌린 것을 아는지 여부. 누르고 있는 동안 듣는 방법에서는 넘기지 않는다. 넘기면 그동안 적는 글을 앱이 Alt와
    /// 함께 누른 글쇠로 받는다.
    given: bool,
}

#[derive(Debug, Default)]
pub struct Shortcut {
    way: Way,
    /// [`Keys::is_alone`].
    alone: bool,
    held: Option<Held>,
    /// 누른 것을 넘기지 않은 키. 뗀 것도 넘기지 않아야 쓰던 앱이 떼기만 한 키를 받지 않는다.
    swallowed: Vec<Key>,
}

impl Shortcut {
    pub fn new(keys: Keys, way: Way) -> Self {
        Self { way, alone: keys.is_alone(), ..Self::default() }
    }

    /// 단축키를 누르고 있는지 여부.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// 단축키를 누르고 있거나, 넘기지 않은 키를 아직 떼지 않았는지 여부.
    pub fn is_busy(&self) -> bool {
        self.is_held() || !self.swallowed.is_empty()
    }

    /// `listening`은 지금 듣고 있는지 여부다.
    pub fn stroke(&mut self, stroke: Stroke, listening: bool) -> Answer {
        if stroke.own {
            return Answer::default();
        }
        match (stroke.key == Key::Shortcut, stroke.down) {
            (true, true) => self.pressed(stroke.at),
            (true, false) => self.released(stroke.at, listening),
            (false, true) => self.other(stroke.key, listening),
            (false, false) => {
                let before = self.swallowed.len();
                self.swallowed.retain(|key| *key != stroke.key);
                Answer { swallow: self.swallowed.len() < before, ..Answer::default() }
            }
        }
    }

    fn pressed(&mut self, at: u64) -> Answer {
        // 누르고 있으면 같은 키가 되풀이해서 온다.
        if let Some(held) = self.held.as_mut().filter(|held| at.saturating_sub(held.last) <= LOST) {
            held.last = at;
            return Answer { swallow: !held.given, ..Answer::default() };
        }
        // 뗀 것을 놓쳤으면 넘기지 않은 다른 키의 것도 놓쳤을 수 있다.
        if self.held.is_some() {
            self.swallowed.clear();
        }
        let given = self.way == Way::Press && !self.alone;
        self.held = Some(Held { since: at, last: at, mixed: false, given });
        Answer { act: (self.way == Way::Hold).then_some(Act::Start), swallow: !given, ..Answer::default() }
    }

    fn released(&mut self, at: u64, listening: bool) -> Answer {
        let Some(held) = self.held.take() else { return Answer::default() };
        if held.mixed {
            return Answer { swallow: !held.given, ..Answer::default() };
        }
        let act = match self.way {
            Way::Hold => listening.then_some(Act::Finish),
            Way::Press if at.saturating_sub(held.since) > LONGEST_PRESS => None,
            Way::Press => Some(if listening { Act::Finish } else { Act::Start }),
        };
        Answer { act, swallow: !held.given, cover: held.given, replay: false }
    }

    fn other(&mut self, key: Key, listening: bool) -> Answer {
        // 누르고 있어 되풀이해서 온 것이다.
        if self.swallowed.contains(&key) {
            return Answer { swallow: true, ..Answer::default() };
        }
        let first = self.held.as_mut().map(|held| !std::mem::replace(&mut held.mixed, true));
        let act = match (key, first) {
            (Key::Escape, None) if listening => Act::Discard,
            (Key::Again, Some(_)) if !listening && self.way == Way::Press => Act::Again,
            // 누르고 있는 동안 듣는 방법에서 다른 키를 함께 누르면 단축키로 누른 것이 아니다.
            (_, Some(true)) if self.way == Way::Hold => {
                if self.alone {
                    return Answer { act: Some(Act::Discard), ..Answer::default() };
                }
                let given = self.held.as_mut().is_some_and(|held| std::mem::replace(&mut held.given, true));
                return Answer { act: Some(Act::Discard), replay: !given, ..Answer::default() };
            }
            _ => return Answer::default(),
        };
        self.swallowed.push(key);
        // Alt+V를 넘기지 않으면 쓰던 앱에는 Alt만 눌렀다 뗀 것으로 보인다.
        let given = self.held.is_some_and(|held| held.given);
        Answer { act: Some(act), swallow: true, cover: act == Act::Again && given, replay: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT: Key = Key::Shortcut;
    const TAB: Key = Key::Other;
    const ESCAPE: Key = Key::Escape;
    const V: Key = Key::Again;

    /// 눌렀으면 `true`. 100 ms마다 하나씩 온다.
    fn play(way: Way, listening: bool, strokes: &[(Key, bool)]) -> Vec<Answer> {
        play_with(Keys::RightAlt, way, listening, strokes)
    }

    fn play_with(keys: Keys, way: Way, listening: bool, strokes: &[(Key, bool)]) -> Vec<Answer> {
        let mut shortcut = Shortcut::new(keys, way);
        let mut listening = listening;
        let each = strokes.iter().enumerate().map(|(i, &(key, down))| {
            let answer = shortcut.stroke(Stroke { key, down, at: i as u64 * 100, own: false }, listening);
            match answer.act {
                Some(Act::Start) => listening = true,
                Some(Act::Finish | Act::Discard) => listening = false,
                _ => {}
            }
            answer
        });
        each.collect()
    }

    fn acts(answers: &[Answer]) -> Vec<Act> {
        answers.iter().filter_map(|answer| answer.act).collect()
    }

    #[test]
    fn pressing_twice_starts_and_finishes() {
        let answers = play(Way::Press, false, &[(ALT, true), (ALT, false), (ALT, true), (ALT, false)]);
        assert_eq!(acts(&answers), [Act::Start, Act::Finish]);
        assert!(answers[1].cover && answers[3].cover, "the menu of the app would open");
        assert!(answers.iter().all(|answer| !answer.swallow));
    }

    /// F5를 골랐는데 시작할 때마다 페이지를 새로 고치면 안 된다.
    #[test]
    fn a_key_that_works_alone_is_kept_from_the_app() {
        let f5 = Keys::Function(5);
        for way in [Way::Press, Way::Hold] {
            let answers = play_with(f5, way, false, &[(ALT, true), (ALT, true), (ALT, false)]);
            assert!(answers.iter().all(|answer| answer.swallow && !answer.cover && !answer.replay), "{answers:?}");
            assert_eq!(acts(&answers)[0], Act::Start);
        }
        // 누른 채 V를 누르면 마지막 글이다. V도 넘기지 않는다.
        let answers = play_with(f5, Way::Press, false, &[(ALT, true), (V, true), (V, false), (ALT, false)]);
        assert_eq!(acts(&answers), [Act::Again]);
        assert!(answers.iter().all(|answer| answer.swallow && !answer.cover));
        // 다른 키와 함께 누르면 그만두고, 고른 키는 그래도 넘기지 않는다.
        let answers = play_with(f5, Way::Hold, false, &[(ALT, true), (TAB, true), (TAB, false), (ALT, false)]);
        assert_eq!(acts(&answers), [Act::Start, Act::Discard]);
        assert_eq!(answers.iter().map(|answer| answer.swallow).collect::<Vec<_>>(), [true, false, false, true]);
        assert!(answers.iter().all(|answer| !answer.replay));
    }

    #[test]
    fn only_keys_that_do_not_type_are_picked() {
        let chosen: Vec<u16> = (1..=254).filter(|&code| matches!(Keys::picked(code, false), Some(Some(_)))).collect();
        let mut wanted = vec![PAUSE, CAPS_LOCK];
        wanted.extend((F1..=F24).filter(|&code| code != F12));
        wanted.extend([SCROLL_LOCK, RIGHT_CTRL, RIGHT_ALT]);
        assert_eq!(chosen, wanted);
        for code in chosen {
            assert_eq!(Keys::picked(code, false).unwrap().unwrap().code(), code);
        }
        assert_eq!(Keys::picked(0x41, false), Some(None));
        // Ctrl을 먼저 누르고 Win을 기다린다. Win만 누르면 시작 메뉴다.
        assert_eq!((Keys::picked(0xa2, true), Keys::picked(LEFT_WIN, true)), (None, Some(Some(Keys::CtrlWin))));
        assert_eq!(Keys::picked(LEFT_WIN, false), Some(None));
    }

    #[test]
    fn chosen_keys_are_read_back() {
        let codes = (1..=254).filter_map(|code| Keys::picked(code, true)?);
        for keys in codes {
            assert_eq!(Keys::from_id(&keys.id()), Some(keys));
        }
        assert_eq!((Keys::from_id("f12"), Keys::from_id("f25")), (None, None));
    }

    #[test]
    fn a_repeated_key_is_one_press() {
        let answers = play(Way::Press, false, &[(ALT, true), (ALT, true), (ALT, true), (ALT, false)]);
        assert_eq!(acts(&answers), [Act::Start]);
    }

    #[test]
    fn other_combinations_keep_working() {
        for listening in [false, true] {
            let answers = play(Way::Press, listening, &[(ALT, true), (TAB, true), (TAB, false), (ALT, false)]);
            assert_eq!(answers, [Answer::default(); 4]);
        }
    }

    /// 누른 채 화면이 잠기면 뗀 것이 오지 않는다. 다음에 누른 것까지 무시하면 안 된다.
    #[test]
    fn a_press_after_a_lost_release_is_a_new_one() {
        let mut shortcut = Shortcut::new(Keys::RightAlt, Way::Press);
        let mut stroke = |down, at| shortcut.stroke(Stroke { key: ALT, down, at, own: false }, false).act;
        assert_eq!((stroke(true, 0), stroke(true, 1000)), (None, None));
        assert_eq!((stroke(true, 9000), stroke(false, 9100)), (None, Some(Act::Start)));
        // 천천히 되풀이되는 것은 누르고 있는 것이다.
        let slow: Vec<_> = (0..5).map(|n| stroke(true, 20_000 + n * 1000)).collect();
        assert_eq!((slow, stroke(false, 24_100)), (vec![None; 5], None));
    }

    #[test]
    fn a_long_press_does_nothing() {
        let mut shortcut = Shortcut::new(Keys::RightAlt, Way::Press);
        let mut stroke = |down, at| shortcut.stroke(Stroke { key: ALT, down, at, own: false }, false).act;
        assert_eq!((stroke(true, 0), stroke(false, 5000)), (None, None));
        assert_eq!((stroke(true, 6000), stroke(false, 6100)), (None, Some(Act::Start)));
    }

    #[test]
    fn escape_discards_only_while_listening() {
        let keys = [(ESCAPE, true), (ESCAPE, true), (ESCAPE, false), (ESCAPE, true), (ESCAPE, false)];
        let answers = play(Way::Press, true, &keys);
        assert_eq!(acts(&answers), [Act::Discard]);
        assert_eq!(answers.map_swallow(), [true, true, true, false, false]);
        assert_eq!(play(Way::Press, false, &keys[..1]), [Answer::default()]);
    }

    #[test]
    fn typing_goes_on_while_listening() {
        assert_eq!(play(Way::Press, true, &[(Key::Other, true), (Key::Other, false)]), [Answer::default(); 2]);
    }

    #[test]
    fn v_inserts_the_last_text_again_once() {
        let keys = [(ALT, true), (V, true), (V, true), (V, false), (ALT, false)];
        let answers = play(Way::Press, false, &keys);
        assert_eq!(acts(&answers), [Act::Again]);
        assert_eq!(answers.map_swallow(), [false, true, true, true, false]);
        assert!(answers[1].cover);
        // 누르고 있는 동안 듣는 방법에서는 다른 글쇠와 같다.
        assert_eq!(acts(&play(Way::Hold, false, &keys)), [Act::Start, Act::Discard]);
    }

    #[test]
    fn holding_listens_until_the_key_is_released() {
        let answers = play(Way::Hold, false, &[(ALT, true), (ALT, true), (ALT, false)]);
        assert_eq!(acts(&answers), [Act::Start, Act::Finish]);
        assert_eq!(answers.map_swallow(), [true; 3], "text would be typed together with Alt");
        let answers = play(Way::Hold, false, &[(ALT, true), (TAB, true), (TAB, false), (ALT, false)]);
        assert_eq!(acts(&answers), [Act::Start, Act::Discard]);
        assert!(answers[1].replay, "the app has not seen Alt yet");
        assert_eq!(answers.map_swallow(), [true, false, false, false], "Alt+Tab still switches the window");
    }

    #[test]
    fn keys_of_this_app_are_ignored() {
        let mut shortcut = Shortcut::new(Keys::RightAlt, Way::Press);
        for down in [true, false] {
            assert_eq!(shortcut.stroke(Stroke { key: ALT, down, at: 0, own: true }, false), Answer::default());
        }
    }

    trait Swallow {
        fn map_swallow(&self) -> Vec<bool>;
    }

    impl Swallow for Vec<Answer> {
        fn map_swallow(&self) -> Vec<bool> {
            self.iter().map(|answer| answer.swallow).collect()
        }
    }
}
