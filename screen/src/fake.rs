//! 시험에서 쓰는 가짜 [`Stage`]와 달력. 앱에서는 쓰지 않으므로 빌드할 때 빠진다.

use std::{collections::BTreeMap, ops::Range};

use verbatim_core::{
    latin,
    paint::{Bounds, Face, LayerId, Letter, Letters, Metrics, Painter, Pose, Rect, Ruler, Spot},
};

use crate::{
    data::{Calendar, Local},
    mark::{Mark, record},
    stage::{ROOT, Stage},
};

/// 층 하나에 그려 둔 것.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub size: (f32, f32),
    pub bleed: f32,
    pub marks: Vec<Mark>,
    pub pose: Pose,
    pub flat: bool,
}

/// 그린 것을 적어 두는 곳. 글자의 폭은 한글과 한자가 글자 크기, 공백이 4분의 1, 나머지가 절반이다.
#[derive(Default)]
pub struct FakeStage {
    pub layers: BTreeMap<u32, Kept>,
    /// 층의 내용을 그린 횟수.
    pub drawn: usize,
    /// 글자의 크기에 곱하는 수.
    pub scale: f32,
    /// 로마자를 어림하지 않고 [`latin`]의 폭으로 잴지 여부. 글이 들어가는지 볼 때 켠다.
    pub exact: bool,
    /// 글꼴의 번호. 기기에서처럼 글자의 크기를 바꿀 때 함께 바꾼다.
    pub fonts: u32,
}

impl FakeStage {
    pub fn new() -> Self {
        Self { scale: 1.0, ..Self::default() }
    }

    /// 화면에 보이는 것을 뒤에 있는 것부터. 층의 번호는 넣지 않으므로 그린 차례가 달라도 보이는 것이 같으면 같다.
    pub fn picture(&self) -> Vec<(Pose, Vec<Mark>)> {
        let mut all = Vec::new();
        self.collect(ROOT, &mut all);
        all
    }

    /// [`Self::picture`]에서 자리와 투명도를 화면에서 보이는 값으로 바꾼 것. 크기는 그 층의 것만 본다.
    pub fn placed(&self) -> Vec<(Pose, Vec<Mark>)> {
        let mut all = Vec::new();
        self.place_in(ROOT, Pose::default(), &mut all);
        all
    }

    fn place_in(&self, id: LayerId, over: Pose, all: &mut Vec<(Pose, Vec<Mark>)>) {
        let Some(kept) = self.layers.get(&id.0) else { return };
        let own = kept.pose;
        let pose = Pose { x: over.x + own.x, y: over.y + own.y, alpha: over.alpha * own.alpha, ..own };
        all.push((pose, kept.marks.clone()));
        inner(&kept.marks).into_iter().for_each(|id| self.place_in(id, pose, all));
    }

    fn collect(&self, id: LayerId, all: &mut Vec<(Pose, Vec<Mark>)>) {
        let Some(kept) = self.layers.get(&id.0) else { panic!("{id:?} is placed but has no content") };
        let own = kept.marks.iter().filter(|mark| !matches!(mark, Mark::Layer(_))).cloned().collect();
        all.push((kept.pose, own));
        inner(&kept.marks).into_iter().for_each(|id| self.collect(id, all));
    }
}

/// `marks`에 놓인 층.
fn inner(marks: &[Mark]) -> Vec<LayerId> {
    marks
        .iter()
        .flat_map(|mark| match mark {
            Mark::Layer(id) => vec![*id],
            Mark::Posed { marks, .. } => inner(marks),
            _ => Vec::new(),
        })
        .collect()
}

impl Ruler for FakeStage {
    fn metrics(&mut self, face: Face) -> Metrics {
        let kind = face.style.value();
        let (em, line) = (kind.size * self.scale, kind.line * self.scale);
        Metrics { em, line, baseline: (line + em * 0.7) / 2.0, fonts: self.fonts }
    }

    fn widths(&mut self, text: &Letters, face: Face, out: &mut Vec<f32>) {
        let (em, exact) = (self.metrics(face).em, self.exact);
        let known = |unit: u16| char::from_u32(unit.into()).and_then(|letter| latin::advance(letter, face.weight()));
        out.extend(text.units().iter().map(|&unit| match unit {
            _ if exact && known(unit).is_some() => known(unit).unwrap_or_default() * em,
            0x20 | 0x0a => em / 4.0,
            0..0x80 => em / 2.0,
            // 두 부호로 된 글자의 뒤쪽.
            0xdc00..0xe000 => 0.0,
            _ => em,
        }));
    }

    fn block(&mut self, _: &Letters, _: f32, face: Face) -> Bounds {
        Bounds { height: self.metrics(face).line, end: (0.0, 0.0) }
    }

    fn block_letter(&mut self, _: &Letters, _: f32, _: Face, _: (f32, f32)) -> Letter {
        Letter { start: 0, near: 0, hit: true }
    }

    fn block_spots(&mut self, _: &Letters, width: f32, face: Face, range: Range<usize>, out: &mut Vec<Spot>) {
        out.push(Spot { range, line: 0, rect: Rect::new(0.0, 0.0, width, self.metrics(face).line) });
    }
}

impl Stage for FakeStage {
    fn draw(&mut self, id: LayerId, size: (f32, f32), bleed: f32, draw: &mut dyn FnMut(&mut dyn Painter)) {
        self.drawn += 1;
        let kept = self.layers.entry(id.0).or_default();
        (kept.size, kept.bleed) = (size, bleed);
        kept.marks = record(|painter| draw(painter));
    }

    fn place(&mut self, id: LayerId, pose: Pose) {
        self.layers.entry(id.0).or_default().pose = pose;
    }

    fn flatten(&mut self, id: LayerId, on: bool) {
        self.layers.entry(id.0).or_default().flat = on;
    }

    fn holds(&mut self, id: LayerId) -> bool {
        self.layers.contains_key(&id.0)
    }

    fn remove(&mut self, id: LayerId) {
        self.layers.remove(&id.0);
    }
}

/// 언제나 같은 때인 달력. 시간대는 UTC이고 2026-12-23 09:00이다.
pub struct FakeCalendar;

impl Calendar for FakeCalendar {
    fn now(&self) -> u64 {
        1_798_016_400_000
    }

    fn local(&self, epoch_ms: u64) -> Local {
        let minutes = epoch_ms / 60_000;
        let days = (minutes / 1_440) as i64;
        // 1970년부터의 날을 3월에서 시작하는 해로 바꾼다. 2월의 마지막 날이 해의 끝에 온다.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted = (5 * day_of_year + 2) / 153;
        let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
        Local {
            year: (year_of_era + era * 400 + i64::from(month <= 2)) as i32,
            month: month as u32,
            day: (day_of_year - (153 * shifted + 2) / 5 + 1) as u32,
            hour: (minutes / 60 % 24) as u32,
            minute: (minutes % 60) as u32,
            days,
        }
    }
}
