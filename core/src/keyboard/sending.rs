//! 말하는 중에 누른 보내기를 그 말이 들어갈 때까지 미룬다.
//!
//! 누르는 순간 보이는 글만 보내면 말하던 것이 빠진다. 엔터로 글을 보내는 웹페이지에서는 확정하지 않은 글의 뒤에 줄바꿈을 붙여 넣으면
//! 엔터로 알지 못하므로, 글을 확정한 다음에 따로 넣는다.

use super::{Field, Typing};
use crate::keys::Action;

/// 가장 오래 미루는 시간(ms). 짧은 말은 말끝을 알고 전사하는 데까지 1초쯤 걸린다. 넘으면 보이는 글만 보낸다.
pub const MOST: u64 = 1500;

/// 미룬 보내기를 한 뒤 이 시간(ms) 안에 또 누른 것은 하지 않는다. 바로 보내지지 않아 한 번 더 누른 것이다. 하면 빈 글을 보낸다.
pub const AGAIN: u64 = 700;

/// 엔터인지 여부. 줄바꿈을 넣는 칸에서도 웹페이지는 글을 보내는 데 쓴다.
pub fn is_enter(action: &Action) -> bool {
    match action {
        Action::Submit => true,
        Action::Commit(text) => &**text == "\n",
        _ => false,
    }
}

/// 미룬 보내기.
#[derive(Clone, Debug)]
pub struct Sending {
    pub action: Action,
    /// 누를 때까지 시작한 구간은 모두 이보다 번호가 작다.
    next: i32,
    until: u64,
}

impl Sending {
    /// `action`을 미뤄야 하면 미룬 것을 돌려준다. `unheard`는 소리가 났지만 아직 글이 없는 구간이다.
    ///
    /// 앱의 칸에 넣는 줄바꿈은 말한 글의 뒤에서 함께 기다리므로 미루지 않는다.
    pub fn new(action: &Action, field: Field, typing: &Typing, unheard: &[i32], next: i32, now: u64) -> Option<Self> {
        let sends = is_enter(action) && (*action == Action::Submit || field.web);
        let sending = Self { action: *action, next, until: now + MOST };
        (sends && !sending.is_due(typing, unheard, now)).then_some(sending)
    }

    /// 누른 뒤 지난 시간(ms).
    pub fn waited(&self, now: u64) -> u64 {
        now + MOST - self.until
    }

    /// 보내도 되는지 여부. 누른 뒤에 시작한 말은 기다리지 않는다.
    pub fn is_due(&self, typing: &Typing, unheard: &[i32], now: u64) -> bool {
        now >= self.until || !unheard.iter().any(|id| *id < self.next) && !typing.is_open_before(self.next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        keyboard::{Edit, Reading, Site, marks::Marks},
        state::{Segment, SegmentState},
    };

    const CHAT: Field = Field {
        secret: false,
        password: false,
        phrase: false,
        lines: true,
        web: true,
        style: crate::keyboard::spacing::Style::Prose,
        drops_stop: true,
        marks: Marks { stop: false, exclamation: false, ellipsis: false },
    };

    fn segment(id: i32, state: SegmentState, text: &str) -> Segment {
        Segment { id, state, text: text.to_owned(), ..Segment::default() }
    }

    fn enter() -> Action {
        Action::Commit('\n'.into())
    }

    /// 첫 문장은 넣었고 둘째 말은 시작했다. `shown`이 비어 있으면 아직 보이지 않는다.
    fn speaking(shown: &str) -> (Typing, Vec<i32>) {
        let mut typing = Typing::new("", CHAT, 0);
        typing.update(&segment(0, SegmentState::Done, "내일 봐요."));
        typing.update(&segment(1, SegmentState::Listening, shown));
        (typing, if shown.is_empty() { vec![1] } else { Vec::new() })
    }

    #[test]
    fn it_waits_until_what_was_being_said_is_put() {
        for action in [Action::Submit, enter()] {
            for shown in ["", "네"] {
                let (mut typing, unheard) = speaking(shown);
                let sending = Sending::new(&action, CHAT, &typing, &unheard, 2, 100).unwrap();
                assert!(!sending.is_due(&typing, &unheard, 100 + MOST - 1));
                // 끝내 확정되지 않으면 보이는 글만 보낸다.
                assert!(sending.is_due(&typing, &unheard, 100 + MOST));
                assert_eq!(typing.update(&segment(1, SegmentState::Done, "네.")), [Edit::Commit(". 네".to_owned())]);
                // 누른 뒤에 시작한 말은 기다리지 않는다.
                typing.update(&segment(2, SegmentState::Listening, "그리고"));
                assert!(sending.is_due(&typing, &[2], 200));
            }
        }
    }

    #[test]
    fn it_does_not_wait_when_nothing_is_being_said() {
        let mut typing = Typing::new("", CHAT, 0);
        assert!(Sending::new(&Action::Submit, CHAT, &typing, &[], 0, 0).is_none());
        typing.update(&segment(0, SegmentState::Done, "내일 봐요."));
        assert!(Sending::new(&enter(), CHAT, &typing, &[], 1, 0).is_none());
        // 앱의 칸에 넣는 줄바꿈과 다른 글자는 말한 글의 뒤에서 기다린다.
        let (typing, unheard) = speaking("네");
        let app = Field { web: false, ..CHAT };
        assert!(Sending::new(&enter(), app, &typing, &unheard, 2, 0).is_none());
        assert!(Sending::new(&Action::Commit('ㅎ'.into()), CHAT, &typing, &unheard, 2, 0).is_none());
        assert!(Sending::new(&Action::Submit, app, &typing, &unheard, 2, 0).is_some());
    }

    /// 보내기를 미루는 동안이나 앱의 버튼으로 보낸 뒤에 비밀번호 칸으로 옮겼다.
    #[test]
    fn what_was_being_said_does_not_follow_to_a_password() {
        // InputType의 여러 줄 웹 칸과 웹의 비밀번호 칸. 웹에서는 같은 칸을 다시 연 것으로 알린다.
        let (chat, password) = (0x2_00a1, 0xe1);
        let site = |input_type: i32| Site {
            package: "browser".to_owned(),
            field_id: 1,
            input_type,
            secret: Field::from_editor(input_type, 0).secret,
        };
        assert!(site(password).secret && !site(chat).stays(&site(password), true));
        // 종류를 알 수 없는 다른 빈 칸이면, 그때까지 시작한 말은 넣지 않는다.
        for shown in ["", "네"] {
            let (mut typing, _) = speaking(shown);
            typing.reopen(CHAT, Reading::Text(""), 2);
            assert_eq!(typing.update(&segment(1, SegmentState::Done, "네.")), []);
        }
    }
}
