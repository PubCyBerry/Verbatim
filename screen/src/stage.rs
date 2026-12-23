//! 그린 것을 갖고 있는 쪽과의 약속.

use std::time::Duration;

use verbatim_core::paint::{LayerId, Painter, Pose, Ruler};

/// 부팅 뒤의 시각(CLOCK_MONOTONIC). 프레임을 그릴 때는 그 프레임이 화면에 나올 시각이다.
pub type Time = Duration;

/// 화면 전체. 다른 층은 모두 이 안에 놓인다.
pub const ROOT: LayerId = LayerId(0);

/// 층을 갖고 있는 쪽. 화면은 바뀐 것만 부른다. Android에서는 층 하나가 RenderNode 하나다.
///
/// [`Ruler`]를 포함하는 까닭은 재는 것과 그리는 것이 Android의 같은 객체를 빌려 쓰기 때문이다.
pub trait Stage: Ruler {
    /// 층의 내용을 새로 그린다. `draw`는 `size`의 왼쪽 위를 (0, 0)으로 보고 그리고, `size`의 밖으로 `bleed`만큼 나가도 잘리지
    /// 않는다. 없던 층이면 만든다. 자리는 그대로 둔다.
    fn draw(&mut self, id: LayerId, size: (f32, f32), bleed: f32, draw: &mut dyn FnMut(&mut dyn Painter));

    /// 자리, 크기, 투명도만 바꾼다. 내용은 다시 그리지 않는다. 자리는 이 층을 놓은 층의 왼쪽 위에서 잰다.
    fn place(&mut self, id: LayerId, pose: Pose);

    /// 움직이는 동안 텍스처 하나로 합쳐 둔다. 글이 든 층의 크기를 바꿀 때 켜고, 끝나면 끈다.
    fn flatten(&mut self, id: LayerId, on: bool);

    /// 내용이 남아 있는지 여부. 시스템은 어디에도 놓이지 않은 층의 내용을 지운다.
    fn holds(&mut self, id: LayerId) -> bool;

    fn remove(&mut self, id: LayerId);
}

/// 다음에 그릴 때.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// 화면이 바뀌는 다음 때.
    Vsync,
    At(Time),
    /// 무엇이 바뀔 때까지 그리지 않는다.
    Rest,
}

impl Next {
    /// 둘 가운데 먼저 오는 것.
    pub fn sooner(self, other: Self) -> Self {
        match (self, other) {
            (Self::Vsync, _) | (_, Self::Vsync) => Self::Vsync,
            (Self::At(a), Self::At(b)) => Self::At(a.min(b)),
            (Self::Rest, next) | (next, Self::Rest) => next,
        }
    }
}
