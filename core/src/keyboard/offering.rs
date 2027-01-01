//! 자동 완성 서비스의 제안(문자로 온 인증번호, 비밀번호 관리자의 계정)을 놓을 자리.
//!
//! 제안은 시스템이 그린 것이라 키보드는 무엇인지 모르고, 자리만 비워 준다. 자리는 복사한 것을 보여 주는 알약과 같고 그것보다 먼저다.

use super::{
    Face,
    paint::{Rect, Theme},
    scene::Scene,
};

/// 제안의 바탕, 글, 옅은 글의 색(ARGB).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OfferColors {
    pub back: u32,
    pub ink: u32,
    pub faint: u32,
}

impl Scene {
    /// 자동 완성 서비스의 제안이 있는지 알린다.
    pub fn set_offers(&mut self, offers: bool) {
        if self.has_offers != offers {
            self.has_offers = offers;
            self.renew();
        }
    }

    /// 제안에 자리를 내주는지 여부. 글을 치기 시작하면 낱말의 제안이 나올 자리이므로 치운다.
    pub(super) fn offered(&self) -> bool {
        self.has_offers
            && !matches!(self.face, Face::Listening { .. } | Face::Transcribing)
            && self.is_plain()
            && (self.voice() || self.is_untouched())
    }

    /// 지금 움직이고 있는 자리. 고리를 끄는 동안 제안이 함께 간다.
    pub fn offer_moving(&self, now: u64) -> Option<Rect> {
        self.sway(now);
        self.offered().then(|| self.offer_rect())
    }

    fn offer_rect(&self) -> Rect {
        match self.voice() {
            true => self.clip_of_ring(),
            false => self.clip_in_row(self.tail() - self.reserved()).inset_by(0.0, self.dp(4.0)),
        }
    }

    /// 제안을 놓을 자리(px). 보이지 않아야 하면 `None`이다. 위쪽의 비워 둔 높이는 세지 않으므로 음성 판에서는 `y`가 음수일 수 있다.
    pub fn offer_area(&self, now: u64) -> Option<Rect> {
        self.offered().then(|| self.settled(now, Self::offer_rect))
    }

    /// 제안에 자리를 내줄 때의 폭(px). 지금 다른 것이 그 자리를 쓰고 있어도 알려 준다.
    pub fn offer_room(&self, now: u64) -> f32 {
        self.settled(now, Self::offer_rect).w
    }

    /// 제안의 사이(px).
    pub fn offer_gap(&self) -> f32 {
        self.dp(6.0)
    }
}

impl OfferColors {
    /// 뒤의 앱 위에 떠도 구별되게 키의 색을 쓴다.
    pub fn new(dark: bool) -> Self {
        let theme = if dark { Theme::DARK } else { Theme::LIGHT };
        Self { back: theme.key.0, ink: theme.ink.0, faint: theme.ink_2.0 }
    }
}
