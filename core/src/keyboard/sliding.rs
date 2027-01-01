//! 자판의 위의 줄에서 버튼을 모은 쪽이 바뀔 때, 버튼이 앞의 자리에서 새 자리까지 미끄러져 가는 것.
//!
//! 누르는 자리는 바로 바뀌고 그림만 뒤따라간다. 그래서 그림과 누르는 자리의 차이만 적어 두고 0으로 줄인다.

use super::{
    paint::{Canvas, Rect},
    scene::Scene,
};

/// 미끄러지는 시간(ms). 천천히 출발해 천천히 멈춘다.
const SLIDES: u64 = 320;

/// 마지막으로 그린 것. 음성 키보드, 마이크, 이모지 버튼의 차례다.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sliding {
    side: &'static str,
    width: f32,
    drawn: [Rect; 3],
    /// 출발할 때 그림이 누르는 자리에서 떨어진 거리와 더 넓은 폭.
    off: [[f32; 2]; 3],
    until: u64,
}

impl Sliding {
    pub(super) fn moves(&self, now: u64) -> bool {
        now < self.until
    }
}

impl Scene {
    /// 세 버튼을 그릴 자리.
    pub(super) fn slide(&self, now: u64) -> [Rect; 3] {
        let seats = [self.first(), self.mic_drawn(now), self.emojis_button()];
        let (side, width) = (self.strip_name(), self.shape.width);
        // 줄이 그대로 이어질 때만 미끄러진다.
        let last = self.slid.get().filter(|last| last.width == width && !self.is_still() && !self.emojis_open());
        let (off, until) = match last {
            Some(last) if last.side != side => {
                let off = [0, 1, 2].map(|i| [last.drawn[i].x - seats[i].x, last.drawn[i].w - seats[i].w]);
                (off, now + SLIDES)
            }
            Some(last) => (last.off, last.until),
            None => ([[0.0; 2]; 3], 0),
        };
        let left = until.saturating_sub(now) as f32 / SLIDES as f32;
        let left = left * left * (3.0 - 2.0 * left);
        let drawn = [0, 1, 2].map(|i| {
            let (seat, [x, w]) = (seats[i], off[i]);
            Rect { x: seat.x + x * left, w: seat.w + w * left, ..seat }
        });
        self.slid.set(Some(Sliding { side, width, drawn, off, until }));
        drawn
    }

    /// 미끄러지는 버튼의 뒤를 바탕으로 덮는다. 지나가는 자리의 글이나 다른 버튼과 겹쳐 보이지 않는다.
    pub(super) fn cover(&self, canvas: &mut dyn Canvas, button: Rect, now: u64) {
        if self.slid.get().is_some_and(|sliding| sliding.moves(now)) {
            canvas.round_rect(button, 0.0, self.theme.canvas);
        }
    }
}
