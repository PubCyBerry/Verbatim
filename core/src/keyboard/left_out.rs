//! 말하는 도중에 칸을 떠나 입력란에 넣지 못한 말. 앱의 기록에는 있으므로, 키보드가 다음에 열렸을 때 한 번 알린다.

use std::ops::Range;

use super::Typing;
use crate::state::Segment;

/// 알리는 글.
pub const LEFT_OUT: &str = "넣지 못한 말이 있습니다. 앱의 기록에서 볼 수 있습니다";

#[derive(Clone, Debug, Default)]
pub struct LeftOut {
    /// 넣지 못했을 수 있는 구간의 번호.
    ids: Option<Range<i32>>,
}

impl LeftOut {
    /// `typing`이 칸을 떠나, 번호가 `until`보다 작은 구간을 더 넣지 않는다. `segments`는 이번에 말한 구간이고, `hearing`은 듣고 있거나 말끝이
    /// 아직 구간이 되지 않았는지 여부다.
    pub fn leave(&mut self, typing: &Typing, until: i32, segments: &[Segment], hearing: bool) {
        let owed = |segment: &Segment| segment.pending() || !segment.text.trim().is_empty();
        let mut left = segments.iter().filter(|segment| segment.id < until && typing.expects(segment.id));
        if !typing.has_ended() && (hearing || left.any(owed)) {
            self.ids = Some(typing.last.map_or(0, |last| last + 1)..until);
        }
    }

    /// 다시 말하기 시작했다. 앞의 구간은 이제 볼 수 없다.
    pub fn forget(&mut self) {
        self.ids = None;
    }

    /// 넣지 못한 말의 전사가 끝났고 글이 있으면 한 번만 `true`다.
    pub fn is_ready(&mut self, segments: &[Segment], hearing: bool) -> bool {
        let Some(ids) = &self.ids else { return false };
        let mine = || segments.iter().filter(|segment| ids.contains(&segment.id));
        if hearing && ids.end == i32::MAX || mine().any(Segment::pending) {
            return false;
        }
        let said = mine().any(|segment| !segment.text.trim().is_empty());
        self.ids = None;
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{keyboard::Field, state::SegmentState};

    fn segment(id: i32, state: SegmentState, text: &str) -> Segment {
        Segment { id, state, text: text.to_owned(), ..Segment::default() }
    }

    #[test]
    fn words_that_did_not_reach_the_field_are_told_once() {
        let mut typing = Typing::new("", Field::default(), 3);
        typing.update(&segment(3, SegmentState::Done, "넣은 말."));
        let mut left = LeftOut::default();
        let mut said = vec![segment(3, SegmentState::Done, "넣은 말."), segment(4, SegmentState::Queued, "")];
        left.leave(&typing, i32::MAX, &said, false);
        assert!(!left.is_ready(&said, false), "it is still being transcribed");
        said[1] = segment(4, SegmentState::Done, "빠진 말.");
        assert!(left.is_ready(&said, false) && !left.is_ready(&said, false));
        // 다시 말하기 시작했다.
        left.leave(&typing, i32::MAX, &said, false);
        left.forget();
        assert!(!left.is_ready(&said, false));
    }

    #[test]
    fn nothing_is_told_when_every_word_was_put_or_nothing_was_said() {
        let mut typing = Typing::new("", Field::default(), 0);
        typing.update(&segment(0, SegmentState::Done, "넣은 말."));
        let mut left = LeftOut::default();
        let put = [segment(0, SegmentState::Done, "넣은 말.")];
        left.leave(&typing, i32::MAX, &put, false);
        assert!(!left.is_ready(&put, false));
        // 듣는 도중에 떠났지만 말이 없었거나, 사용자가 버렸다.
        for after in [vec![put[0].clone(), segment(1, SegmentState::Empty, "")], Vec::new()] {
            left.leave(&typing, i32::MAX, &put, true);
            assert!(!left.is_ready(&put, true) && !left.is_ready(&after, false));
        }
        // 지우거나 고쳐서 더 넣지 않기로 한 글이다.
        typing.end();
        left.leave(&typing, i32::MAX, &[segment(1, SegmentState::Queued, "")], true);
        assert!(!left.is_ready(&[segment(1, SegmentState::Done, "말")], false));
    }

    #[test]
    fn only_what_was_said_before_moving_is_left_out() {
        let typing = Typing::new("", Field::default(), 0);
        let mut left = LeftOut::default();
        let said = |before| [segment(0, before, "앞의 칸에서 한 말"), segment(1, SegmentState::Listening, "")];
        left.leave(&typing, 1, &said(SegmentState::Queued), true);
        assert!(!left.is_ready(&said(SegmentState::Queued), true));
        assert!(left.is_ready(&said(SegmentState::Done), true), "it does not wait for what is being said now");
    }
}
