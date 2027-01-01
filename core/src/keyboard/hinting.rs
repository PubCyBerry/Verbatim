//! 받아쓴 말이 사전의 단어로도 들릴 때, 누르면 그 단어로 바꾸는 알약.
//!
//! 복사한 것을 보여 주는 알약과 자리와 모양이 같고 그것보다 먼저다. 누르지 않으면 글은 그대로 있다.

use super::{
    Face, Typing,
    scene::{Row, Scene},
};
use crate::{clip::Preview, mishear::Offer};

/// 이만큼(ms) 보인 뒤에 누르지 않고 지나갔으면 보고도 누르지 않은 것으로 본다.
const SEEN: u64 = 1_000;

/// 보이고 있는 제안.
#[derive(Debug, Default)]
pub struct Hinting {
    shown: Option<Offer>,
    /// 알약이 화면에 나온 시각. 다른 것이 그 자리를 쓰고 있으면 `None`이다.
    since: Option<u64>,
}

impl Hinting {
    /// 상태가 바뀔 때마다 불러 알약을 맞춘다. `ready`는 정리가 끝나 글이 더 바뀌지 않는지 여부다. 보고도 누르지 않은 제안이 있으면 돌려준다.
    pub fn follow(
        &mut self,
        scene: &mut Scene,
        mut typing: Option<&mut Typing>,
        ready: bool,
        now: u64,
    ) -> Option<Offer> {
        let listens = matches!(scene.face(), Face::Listening { .. } | Face::Transcribing);
        let there = |typing: &Option<&mut Typing>| typing.as_ref().and_then(|typing| typing.offer()).cloned();
        let gone = self.shown.as_ref().is_some_and(|shown| listens || there(&typing).as_ref() != Some(shown));
        let passed = if gone { self.end(now) } else { None };
        if gone && let Some(typing) = &mut typing {
            typing.forget_offers();
        }
        if ready && self.shown.is_none() {
            self.shown = there(&typing);
        }
        let hint = self.shown.as_ref().filter(|_| ready);
        scene.set_hint(hint.map(|offer| (offer.wrong.clone(), offer.right.clone())));
        if scene.hinted().is_some() {
            self.since.get_or_insert(now);
        }
        passed
    }

    /// 누르지 않고 입력란을 떠난다.
    pub fn end(&mut self, now: u64) -> Option<Offer> {
        let seen = self.since.take().is_some_and(|since| now.saturating_sub(since) >= SEEN);
        self.shown.take().filter(|_| seen)
    }

    /// 알약을 눌렀다. 바꿀 제안을 돌려준다.
    pub fn take(&mut self) -> Option<Offer> {
        self.since = None;
        self.shown.take()
    }
}

impl Scene {
    /// 누르면 바꿀 말과 바뀔 말.
    pub fn set_hint(&mut self, hint: Option<(String, String)>) {
        let hint = hint.map(|(from, to)| Preview::Swap { from, to });
        if self.hint != hint {
            self.hint = hint;
            self.renew();
        }
    }

    /// 지금 알약에 보여 줄 제안.
    pub(super) fn hinted(&self) -> Option<&Preview> {
        self.hint.as_ref().filter(|_| self.strip_row() == Row::Hint)
    }
}
