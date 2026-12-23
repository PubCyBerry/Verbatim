//! 입력의 크기에 맞춰 움직이는 파형과 점.
//!
//! CSS 애니메이션은 화면의 주사율대로 그린다. 받아쓰는 내내 그렇게 그리면 전사에 쓸 CPU와 전력을 나눠 쓰게 되므로, 입력의 크기가
//! 올 때마다 정해진 횟수로 나눠 옮긴다.

use std::{collections::VecDeque, time::Duration};

use leptos::prelude::*;
use verbatim_core::ipc::Level;

use crate::store::store;

/// 파형에 남기는 막대의 수.
const BARS: usize = 40;

/// 막대 하나가 차지하는 폭(CSS px).
const BAR_WIDTH: u32 = 6;

/// 막대의 높이가 0이 되는 입력의 크기(dB)와 1이 되는 크기.
const QUIET_DB: f32 = -56.0;
const LOUD_DB: f32 = -14.0;

/// 입력의 크기가 오는 간격과, 그 사이에 그리는 횟수.
const LEVEL: Duration = Duration::from_millis(128);
const FRAMES: u32 = 3;

#[derive(Clone, Copy)]
pub struct Meter {
    /// 최근 입력의 크기. 끝이 가장 새것이다.
    bars: RwSignal<VecDeque<Bar>>,
    /// 마지막 막대가 들어온 정도. 1부터 [`FRAMES`]까지.
    frame: RwSignal<u32>,
    /// 말소리의 크기를 부드럽게 따라가는 값. 0~1.
    loudness: RwSignal<f32>,
    next: StoredValue<Option<TimeoutHandle>>,
}

/// 파형의 막대 하나.
#[derive(Clone, Copy)]
struct Bar {
    id: u32,
    /// 0~1.
    height: f32,
    voice: bool,
}

impl Meter {
    pub fn new() -> Self {
        Self {
            bars: RwSignal::default(),
            frame: RwSignal::new(FRAMES),
            loudness: RwSignal::default(),
            next: StoredValue::default(),
        }
    }

    pub fn push(self, level: Level) {
        let height = ((level.db - QUIET_DB) / (LOUD_DB - QUIET_DB)).clamp(0.0, 1.0);
        self.bars.update(|bars| {
            let id = bars.back().map_or(0, |bar| bar.id.wrapping_add(1));
            bars.push_back(Bar { id, height, voice: level.voice });
            bars.drain(..bars.len().saturating_sub(BARS));
        });
        self.draw(1, if level.voice { height } else { 0.0 });
    }

    /// 막대를 한 단계 옮기고 다음 단계를 예약한다.
    fn draw(self, frame: u32, loudness: f32) {
        self.stop();
        self.frame.set(frame);
        self.loudness.update(|now| *now += (loudness - *now) * 0.5);
        if frame < FRAMES {
            let next = set_timeout_with_handle(move || self.draw(frame + 1, loudness), LEVEL / FRAMES);
            self.next.set_value(next.ok());
        }
    }

    fn stop(self) {
        if let Some(next) = self.next.try_update_value(Option::take).flatten() {
            next.clear();
        }
    }

    pub fn clear(self) {
        if self.bars.with_untracked(|bars| !bars.is_empty()) {
            self.stop();
            self.bars.update(VecDeque::clear);
            self.loudness.set(0.0);
        }
    }
}

/// 최근 입력의 크기. 새 막대가 오른쪽 끝에서 들어오고 나머지는 왼쪽으로 흐른다.
#[component]
pub fn Wave() -> impl IntoView {
    let Meter { bars, frame, .. } = store().meter;
    let place = move || format!("transform:translateX({}px)", BAR_WIDTH * (FRAMES - frame.get()) / FRAMES);
    let bar = |bar: Bar| view! { <i class:voice=bar.voice style=format!("--h:{:.2}", bar.height) /> };
    view! {
        <div class="wave" role="img" aria-label="입력의 크기">
            <div class="strip" style=place><For each=move || bars.get() key=|bar| bar.id children=bar /></div>
        </div>
    }
}

/// 받아쓰는 글의 끝에서 듣고 있음을 나타내는 점. 말소리가 클수록 둘레가 넓어진다.
#[component]
pub fn Caret() -> impl IntoView {
    let loudness = store().meter.loudness;
    view! { <i class="caret" style=move || format!("--loud:{:.2}", loudness.get()) /> }
}
