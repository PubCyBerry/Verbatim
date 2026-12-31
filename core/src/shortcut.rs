//! PC에서 받아쓰기를 시작하고 끝내는 단축키. 누른 키를 차례로 받아 할 일을 정한다.
//!
//! 오른쪽 Alt처럼 다른 키와 함께 쓰는 키도 고를 수 있으므로, 누를 때가 아니라 다른 키 없이 떼었을 때 단축키로 본다. 그래서
//! Alt+Tab 같은 원래의 쓰임새는 그대로 남는다.
//!
//! 모든 앱에서 누른 키가 여기를 거치므로, 단축키에 쓰지 않는 키는 [`Key::Other`]로만 받는다. 무엇을 눌렀는지는 알 수 없다.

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
    /// 단축키와 함께 누르면 마지막 글을 다시 넣는 키(V).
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

/// 단축키를 누르고 있는 동안의 상태.
#[derive(Clone, Copy, Debug)]
struct Held {
    since: u64,
    /// 다른 키도 눌렀는지 여부.
    mixed: bool,
    /// 쓰던 앱도 이 키가 눌린 것을 아는지 여부. 누르고 있는 동안 듣는 방법에서는 넘기지 않는다. 넘기면 그동안 적는 글을 앱이 Alt와
    /// 함께 누른 글쇠로 받는다.
    given: bool,
}

#[derive(Debug, Default)]
pub struct Shortcut {
    way: Way,
    held: Option<Held>,
    /// 누른 것을 넘기지 않은 키. 뗀 것도 넘기지 않아야 쓰던 앱이 떼기만 한 키를 받지 않는다.
    swallowed: Vec<Key>,
}

impl Shortcut {
    pub fn new(way: Way) -> Self {
        Self { way, ..Self::default() }
    }

    /// 단축키를 누르고 있는지 여부.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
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
        if let Some(held) = self.held {
            return Answer { swallow: !held.given, ..Answer::default() };
        }
        let given = self.way == Way::Press;
        self.held = Some(Held { since: at, mixed: false, given });
        Answer { act: (!given).then_some(Act::Start), swallow: !given, ..Answer::default() }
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
            (Key::Again, Some(_)) if !listening || self.way == Way::Hold => Act::Again,
            // 누르고 있는 동안 듣는 방법에서 다른 키를 함께 누르면 단축키로 누른 것이 아니다.
            (_, Some(true)) if self.way == Way::Hold => {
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
        let mut shortcut = Shortcut::new(way);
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

    #[test]
    fn a_long_press_does_nothing() {
        let mut shortcut = Shortcut::new(Way::Press);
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
        // 누르고 있는 동안 듣는 방법에서는 이미 듣기 시작했다.
        assert_eq!(acts(&play(Way::Hold, false, &keys)), [Act::Start, Act::Again]);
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
        let mut shortcut = Shortcut::new(Way::Press);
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
