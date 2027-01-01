//! 말하는 도중에 칸을 떠나 입력란에 넣지 못한 말. 앱의 기록에는 있으므로, 키보드가 다음에 열렸을 때 한 번 알린다.

use std::ops::Range;

use super::Typing;
use crate::state::Segment;

/// 떠난 뒤 이 시간(ms)이 지나면 알리지 않는다. 한참 뒤에는 무슨 말인지 알 수 없다.
const LATEST: u64 = 10 * 60 * 1000;

#[derive(Clone, Debug, Default)]
pub struct LeftOut {
    /// 넣지 못했을 수 있는 구간의 번호와 떠난 때.
    ids: Option<(Range<i32>, u64)>,
}

impl LeftOut {
    /// `typing`이 칸을 떠나, 번호가 `until`보다 작은 구간을 더 넣지 않는다. `segments`는 이번에 말한 구간이고, `hearing`은 듣고 있거나 말끝이
    /// 아직 구간이 되지 않았는지 여부다.
    pub fn leave(&mut self, typing: &Typing, until: i32, segments: &[Segment], hearing: bool, now: u64) {
        let owed = |segment: &Segment| segment.pending() || !segment.text.trim().is_empty();
        let mut left = segments.iter().filter(|segment| segment.id < until && typing.expects(segment.id));
        let ids = typing.last.map_or(0, |last| last.saturating_add(1))..until;
        // 넣지 않는 구간이 없으면, 앞서 떠난 칸의 말을 아직 알리지 않았을 수 있으므로 그대로 둔다.
        if !typing.has_ended() && !ids.is_empty() && (hearing || left.any(owed)) {
            self.ids = Some((ids, now));
        }
    }

    /// 다시 말하기 시작했다. 앞의 구간은 이제 볼 수 없다.
    pub fn forget(&mut self) {
        self.ids = None;
    }

    /// 알릴 것이 있을 수 있는지 여부. 너무 오래됐으면 잊는다.
    pub fn is_open(&mut self, now: u64) -> bool {
        self.ids.take_if(|(_, left)| now.saturating_sub(*left) > LATEST);
        self.ids.is_some()
    }

    /// 넣지 못한 말의 전사가 끝났고 글이 있으면 한 번만 `true`다.
    pub fn is_ready(&mut self, segments: &[Segment], hearing: bool) -> bool {
        let Some((ids, _)) = &self.ids else { return false };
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
    use crate::{
        keyboard::{Field, Reading},
        state::SegmentState,
    };

    fn segment(id: i32, state: SegmentState, text: &str) -> Segment {
        Segment { id, state, text: text.to_owned(), ..Segment::default() }
    }

    #[test]
    fn words_that_did_not_reach_the_field_are_told_once() {
        let mut typing = Typing::new("", Field::default(), 3);
        typing.update(&segment(3, SegmentState::Done, "넣은 말."));
        let mut left = LeftOut::default();
        let mut said = vec![segment(3, SegmentState::Done, "넣은 말."), segment(4, SegmentState::Queued, "")];
        left.leave(&typing, i32::MAX, &said, false, 0);
        assert!(!left.is_ready(&said, false), "it is still being transcribed");
        said[1] = segment(4, SegmentState::Done, "빠진 말.");
        assert!(left.is_ready(&said, false) && !left.is_ready(&said, false));
        // 다시 말하기 시작했다.
        left.leave(&typing, i32::MAX, &said, false, 0);
        left.forget();
        assert!(!left.is_ready(&said, false));
    }

    #[test]
    fn nothing_is_told_when_every_word_was_put_or_nothing_was_said() {
        let mut typing = Typing::new("", Field::default(), 0);
        typing.update(&segment(0, SegmentState::Done, "넣은 말."));
        let mut left = LeftOut::default();
        let put = [segment(0, SegmentState::Done, "넣은 말.")];
        left.leave(&typing, i32::MAX, &put, false, 0);
        assert!(!left.is_ready(&put, false));
        // 듣는 도중에 떠났지만 말이 없었거나, 사용자가 버렸다.
        for after in [vec![put[0].clone(), segment(1, SegmentState::Empty, "")], Vec::new()] {
            left.leave(&typing, i32::MAX, &put, true, 0);
            assert!(!left.is_ready(&put, true) && !left.is_ready(&after, false));
        }
        // 지우거나 고쳐서 더 넣지 않기로 한 글이다.
        typing.end();
        left.leave(&typing, i32::MAX, &[segment(1, SegmentState::Queued, "")], true, 0);
        assert!(!left.is_ready(&[segment(1, SegmentState::Done, "말")], false));
    }

    #[test]
    fn only_what_was_said_before_moving_is_left_out() {
        let typing = Typing::new("", Field::default(), 0);
        let mut left = LeftOut::default();
        let said = |before| [segment(0, before, "앞의 칸에서 한 말"), segment(1, SegmentState::Listening, "")];
        left.leave(&typing, 1, &said(SegmentState::Queued), true, 0);
        assert!(!left.is_ready(&said(SegmentState::Queued), true));
        assert!(left.is_ready(&said(SegmentState::Done), true), "it does not wait for what is being said now");
    }

    /// 같은 칸이 다시 열렸지만 앞서 넣은 글이 없으면, 다른 칸일 수 있어 말하던 구간을 넣지 않는다. 그 말은 알리고, 이미 일부라도 보이던 말은 알리지 않는다.
    #[test]
    fn words_given_up_when_the_field_is_reopened_are_told() {
        let (part, whole) = (Some((SegmentState::Listening, "뒤의")), Some((SegmentState::Done, "뒤의 말.")));
        for (before, shown, told) in
            [("다른 글", None, true), ("다른 글", part, false), ("다른 글", whole, false), ("앞의 말.", None, false)]
        {
            let mut typing = Typing::new("", Field::default(), 0);
            typing.update(&segment(0, SegmentState::Done, "앞의 말."));
            typing.settle();
            if let Some((state, text)) = shown {
                typing.update(&segment(1, state, text));
            }
            let mut was = typing.clone();
            typing.reopen(Field::default(), Reading::Text(before), 2);
            let mut left = LeftOut::default();
            if typing.gave_up(&was, 2) {
                was.settle();
                left.leave(&was, 2, &[segment(1, SegmentState::Queued, "")], false, 0);
            }
            let said = [segment(0, SegmentState::Done, "앞의 말."), segment(1, SegmentState::Done, "뒤의 말.")];
            assert_eq!(left.is_ready(&said, false), told, "{before} {shown:?}");
        }
    }

    /// 앞의 칸에 두고 온 말을 아직 받아쓰는데, 새 칸에서도 떠난다. 새 칸에서 넣지 않은 말이 없으면 앞의 것을 잊지 않는다.
    #[test]
    fn leaving_nothing_keeps_what_was_left_before() {
        let mut left = LeftOut::default();
        let said = |state| [segment(0, state, "앞의 말."), segment(1, SegmentState::Listening, "새 칸")];
        left.leave(&Typing::new("", Field::default(), 0), 1, &said(SegmentState::Queued), true, 0);
        let mut next = Typing::new("", Field::default(), 1);
        next.update(&segment(1, SegmentState::Done, "새 칸"));
        next.settle();
        left.leave(&next, 2, &said(SegmentState::Queued), true, 0);
        assert!(!left.is_ready(&said(SegmentState::Queued), true));
        assert!(left.is_ready(&said(SegmentState::Done), true));
    }

    #[test]
    fn words_left_long_ago_are_not_told() {
        let typing = Typing::new("", Field::default(), 0);
        let mut left = LeftOut::default();
        assert!(!left.is_open(0));
        let said = [segment(0, SegmentState::Done, "빠진 말.")];
        left.leave(&typing, i32::MAX, &said, false, 1000);
        assert!(left.is_open(1000 + LATEST));
        assert!(!left.is_open(1001 + LATEST) && !left.is_ready(&said, false));
    }
}
