//! 스스로 움직이는 부품. 지금 모습을 페이지가 갖고 있어, 배치를 다시 해도 움직임이 이어진다.

use std::{
    cell::Cell,
    collections::HashMap,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use verbatim_core::{
    flow::{Track, Way},
    fmt,
    paint::{Color, Colors, Face, Icon, Painter, Pose, Rect, Shadow},
    spring::{FADE_IN, SNAP, TOUCH},
    state::Transfer,
};

use super::{CAPTION, REACH, Side, Words};
use crate::{
    item::{Drag, Grab, Id, Item, Live, Look, Node, Role},
    mark::Mark,
    page::Room,
    stage::{Next, Time},
};

/// 스위치의 폭과 높이, 손잡이의 지름과 손잡이가 옮겨 가는 거리(dp).
pub(super) const SWITCH: (f32, f32) = (46.0, 28.0);
const SWITCH_KNOB: f32 = 22.0;
const SWITCH_TRAVEL: f32 = 18.0;

/// 줄을 누르는 동안 스위치의 손잡이에 곱하는 크기.
const SWITCH_HELD: f32 = 1.12;

/// 슬라이더의 막대가 놓이는 곳의 높이와 손잡이의 지름(dp), 끄는 동안 손잡이에 곱하는 크기.
pub(super) const RAIL: f32 = 32.0;
const KNOB: f32 = 22.0;
const HELD: f32 = 1.2;

/// 막대의 두께(dp).
const BAR: f32 = 4.0;

/// 받은 크기가 오는 간격(`core/src/download.rs`의 `REPORT_EVERY`). 다음 값이 올 때까지 이어서 늘어난다.
const REPORT: Duration = Duration::from_millis(500);

/// 검증하는 동안 막대가 한 번 지나가는 시간과, 기다리는 표시가 한 바퀴 도는 시간.
const SWEEP: Duration = Duration::from_millis(1_200);
const SPIN: Duration = Duration::from_millis(900);

const WHITE: Color = Color(0xffff_ffff);

/// 모습이 달라질 때마다 새 번호를 준다.
fn fresh() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// `to`로 보낸다. 움직임을 줄이는 설정이면 바로 옮긴다.
fn send(track: &mut Track, to: f32, way: Way, still: bool, now: Time) {
    if still {
        *track = Track::rest(to);
    } else {
        track.go(to, way, now, now);
    }
}

fn until(tracks: [&Track; 2], now: Time) -> Next {
    if tracks.iter().any(|track| now < track.end()) { Next::Vsync } else { Next::Rest }
}

fn knob(painter: &mut dyn Painter, center: (f32, f32), size: f32, color: Color, shadow: Shadow) {
    let rect = Rect::new(center.0 - size / 2.0, center.1 - size / 2.0, size, size);
    painter.raised(rect, size / 2.0, color, shadow);
}

/// 페이지에 놓인 부품의 지금 모습. 번호는 [`super::Row`]의 번호다.
#[derive(Default)]
pub struct Living {
    switches: HashMap<u64, Rc<Switch>>,
    /// 스위치가 있는 줄의 그림과 그 번호.
    rows: HashMap<u64, (Vec<Mark>, u64)>,
    sliders: HashMap<u64, Slide>,
    bars: HashMap<u64, Rc<Bar>>,
}

#[derive(Clone)]
struct Switch {
    on: bool,
    alpha: f32,
    place: Track,
    tint: Track,
    grip: Cell<Track>,
    still: bool,
    colors: Colors,
    density: f32,
    version: Cell<u64>,
}

impl Switch {
    /// 스위치가 있는 줄을 누르기 시작했거나(`on`) 뗐다.
    fn hold(&self, on: bool, now: Time) {
        let (to, spring) = if on { (SWITCH_HELD, TOUCH) } else { (1.0, SNAP) };
        let mut grip = self.grip.get();
        send(&mut grip, to, Way::Spring(spring), self.still, now);
        self.grip.set(grip);
        self.version.set(fresh());
    }
}

/// 스위치가 있는 줄. 줄을 누르면 스위치의 손잡이가 커진다.
struct SwitchRow {
    marks: Vec<Mark>,
    version: u64,
    switch: Rc<Switch>,
}

impl Live for SwitchRow {
    fn version(&self) -> u64 {
        self.version
    }

    fn next(&self, _: Time) -> Next {
        Next::Rest
    }

    fn draw(&self, _: Time, painter: &mut dyn Painter) {
        self.marks.iter().for_each(|mark| mark.draw(painter));
    }

    fn pressed(&self, on: bool, now: Time) {
        self.switch.hold(on, now);
    }
}

impl Live for Switch {
    fn version(&self) -> u64 {
        self.version.get()
    }

    fn next(&self, now: Time) -> Next {
        if now < self.grip.get().end() { Next::Vsync } else { until([&self.place, &self.tint], now) }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let dp = |dp: f32| dp * self.density;
        let (part, tint, colors) = (self.place.at(now).at, self.tint.at(now).at, &self.colors);
        let (width, height) = (dp(SWITCH.0), dp(SWITCH.1));
        painter.fill(
            Rect::new(0.0, 0.0, width, height),
            height / 2.0,
            colors.fill.mix(colors.ink, tint).fade(self.alpha),
        );
        let center = (dp(SWITCH.1 / 2.0 + SWITCH_TRAVEL * part), height / 2.0);
        let shadow = Shadow { drop: 1.0, blur: 3.0, color: Color(0x3d00_0000).fade(self.alpha), edge: Color(0) };
        let size = dp(SWITCH_KNOB) * self.grip.get().at(now).at;
        knob(painter, center, size, WHITE.mix(colors.on_ink, tint).fade(self.alpha), shadow);
    }
}

/// 끌어서 고르는 값.
#[derive(Clone, Copy, Debug)]
pub struct Slider {
    pub value: u32,
    pub min: u32,
    pub max: u32,
    pub step: u32,
    /// 값을 적는 방법.
    pub show: fn(u32) -> String,
}

impl Slider {
    /// 0~1에서 값이 있는 자리.
    fn part(&self, value: u32) -> f32 {
        let span = self.max.saturating_sub(self.min).max(1);
        (value.saturating_sub(self.min) as f32 / span as f32).min(1.0)
    }

    /// 자리에서 가장 가까운 단계의 값.
    fn nearest(&self, part: f32) -> u32 {
        let (span, step) = (self.max.saturating_sub(self.min), self.step.max(1));
        let steps = (part.clamp(0.0, 1.0) * span as f32 / step as f32).round() as u32;
        (self.min + steps * step).min(self.max)
    }
}

/// 슬라이더를 끈 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slid {
    Still,
    /// 다른 단계로 넘어갔고 지금 값은 이것이다. 진동으로 알린다.
    Step(u32),
    /// 손을 떼었고, 고른 값이 앱에 있는 값과 다르다.
    Done(u32),
}

struct Slide {
    /// 앱에 있는 값.
    saved: Slider,
    /// 손가락이 고른 값. 손을 떼기 전에는 앱에 보내지 않는다.
    draft: u32,
    held: bool,
    still: bool,
    rail: Rc<Rail>,
}

#[derive(Clone)]
struct Rail {
    place: Track,
    grip: Track,
    width: f32,
    colors: Colors,
    density: f32,
    version: u64,
}

impl Live for Rail {
    fn version(&self) -> u64 {
        self.version
    }

    fn next(&self, now: Time) -> Next {
        until([&self.place, &self.grip], now)
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let dp = |dp: f32| dp * self.density;
        let (part, colors) = (self.place.at(now).at.clamp(0.0, 1.0), &self.colors);
        let (middle, thick, size) = (dp(REACH / 2.0), dp(BAR), dp(KNOB));
        let center = size / 2.0 + (self.width - size) * part;
        let bar = |width: f32| Rect::new(0.0, middle - thick / 2.0, width, thick);
        painter.fill(bar(self.width), thick / 2.0, colors.fill);
        painter.fill(bar(center), thick / 2.0, colors.ink);
        let shadow = Shadow { drop: 1.0, blur: 4.0, color: Color(0x5200_0000), edge: Color(0) };
        knob(painter, (center, middle), size * self.grip.at(now).at, WHITE, shadow);
    }
}

#[derive(Clone)]
struct Bar {
    from: f32,
    to: f32,
    start: Time,
    /// 검증하는 중이라 끝을 알 수 없는지 여부.
    unknown: bool,
    still: bool,
    width: f32,
    colors: Colors,
    density: f32,
    version: u64,
}

impl Bar {
    fn part(&self, now: Time) -> f32 {
        let time = now.saturating_sub(self.start).as_secs_f32() / REPORT.as_secs_f32();
        self.from + (self.to - self.from) * time.min(1.0)
    }
}

impl Live for Bar {
    fn version(&self) -> u64 {
        self.version
    }

    fn next(&self, now: Time) -> Next {
        let grows = self.from != self.to && now < self.start + REPORT;
        if !self.still && (self.unknown || grows) { Next::Vsync } else { Next::Rest }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let thick = BAR * self.density;
        let (whole, radius, ink) = (Rect::new(0.0, 0.0, self.width, thick), thick / 2.0, self.colors.ink);
        painter.fill(whole, radius, self.colors.fill);
        if !self.unknown {
            let part = if self.still { self.to } else { self.part(now) };
            painter.fill(Rect { w: self.width * part, ..whole }, radius, ink);
            return;
        }
        // 움직임을 줄이는 설정이면 가운데에 멈춰 있다.
        let time = now.saturating_sub(self.start).as_secs_f32() / SWEEP.as_secs_f32();
        let part = if self.still { 0.5 } else { time.fract() };
        let eased = part * part * (3.0 - 2.0 * part);
        let wide = self.width * 0.4;
        painter.posed(Pose::default(), Some(whole), &mut |painter| {
            painter.fill(Rect::new(wide * (3.5 * eased - 1.0), 0.0, wide, thick), radius, ink);
        });
    }
}

impl Living {
    /// 스위치와, 스위치가 있는 줄의 모습. `marks`는 줄의 그림이다.
    pub(super) fn switch(
        &mut self,
        number: u64,
        on: bool,
        alpha: f32,
        marks: Vec<Mark>,
        at: (f32, f32),
        room: &Room,
    ) -> (Item, Look) {
        let (to, colors, density) = (if on { 1.0 } else { 0.0 }, room.colors, room.density);
        let still = room.reduced;
        let switch = self.switches.entry(number).or_insert_with(|| {
            let (place, tint) = (Track::rest(to), Track::rest(to));
            let (grip, version) = (Cell::new(Track::rest(1.0)), Cell::new(fresh()));
            Rc::new(Switch { on, alpha, place, tint, grip, still, colors, density, version })
        });
        if (switch.on, switch.alpha, switch.still, switch.colors, switch.density) != (on, alpha, still, colors, density)
        {
            let next = Rc::make_mut(switch);
            if next.on != on {
                send(&mut next.place, to, Way::Spring(SNAP), still, room.now);
                send(&mut next.tint, to, Way::Ease(FADE_IN), still, room.now);
            }
            (next.on, next.alpha, next.still, next.colors, next.density) = (on, alpha, still, colors, density);
            next.version = Cell::new(fresh());
        }
        let rect = Rect::new(at.0, at.1, room.dp(SWITCH.0), room.dp(SWITCH.1));
        let item = Item { bleed: room.dp(4.0), ..Item::new(Id("switch", number), rect, Look::Live(switch.clone())) };
        let row = self.rows.entry(number).or_default();
        if row.0 != marks {
            *row = (marks, fresh());
        }
        let row = SwitchRow { marks: row.0.clone(), version: row.1, switch: switch.clone() };
        (item, Look::Live(Rc::new(row)))
    }

    /// 지금 적을 값. 손을 뗀 뒤 앱이 답할 때까지는 손가락이 고른 값이다.
    pub(super) fn shown(&self, number: u64, slider: Slider) -> String {
        let slide = self.sliders.get(&number).filter(|slide| slide.held || slide.saved.value == slider.value);
        (slider.show)(slide.map_or(slider.value, |slide| slide.draft))
    }

    /// `rail`은 막대가 놓이는 곳이다. 눌리는 곳은 위아래로 더 넓다.
    pub(super) fn slider(&mut self, number: u64, slider: Slider, name: &str, rail: Rect, room: &Room) -> Item {
        let (width, colors, density, still) = (rail.w, room.colors, room.density, room.reduced);
        let slide = self.sliders.entry(number).or_insert_with(|| {
            let (place, grip) = (Track::rest(slider.part(slider.value)), Track::rest(1.0));
            let rail = Rc::new(Rail { place, grip, width, colors, density, version: fresh() });
            Slide { saved: slider, draft: slider.value, held: false, still, rail }
        });
        if !slide.held && slide.saved.value != slider.value {
            slide.draft = slider.value;
        }
        (slide.saved, slide.still) = (slider, still);
        let to = slider.part(slide.draft);
        let moved = slide.rail.place.target() != to;
        if moved || (slide.rail.width, slide.rail.colors, slide.rail.density) != (width, colors, density) {
            let next = Rc::make_mut(&mut slide.rail);
            if moved {
                send(&mut next.place, to, Way::Spring(TOUCH), still, room.now);
            }
            (next.width, next.colors, next.density, next.version) = (width, colors, density, fresh());
        }
        let tall = room.dp(REACH);
        let rect = Rect { y: rail.y - ((tall - rail.h) / 2.0).round(), h: tall, ..rail };
        let mut item = Item::new(Id("slider", number), rect, Look::Live(slide.rail.clone()));
        (item.grab, item.bleed) = (Grab::Tap, room.dp(8.0));
        let range = (slider.min as f32, slider.max as f32, slide.draft as f32);
        let value = Some((slider.show)(slide.draft));
        item.node = Some(Node { value, range: Some(range), ..Node::new(Role::Slider, name) });
        item
    }

    /// 페이지가 받은 [`crate::Page::dragged`]. 이 페이지의 슬라이더가 아니면 `None`.
    pub fn drag(&mut self, id: Id, drag: Drag, now: Time) -> Option<(u64, Slid)> {
        let Id("slider", number) = id else { return None };
        let slide = self.sliders.get_mut(&number)?;
        let next = Rc::make_mut(&mut slide.rail);
        next.version = fresh();
        let size = KNOB * next.density;
        let value = slide.saved.nearest((drag.at.0 - size / 2.0) / (next.width - size).max(1.0));
        let moved = value != slide.draft;
        (slide.draft, slide.held) = (value, !drag.ended);
        send(&mut next.place, slide.saved.part(value), Way::Spring(TOUCH), slide.still, now);
        let (grip, spring) = if drag.ended { (1.0, SNAP) } else { (HELD, TOUCH) };
        send(&mut next.grip, grip, Way::Spring(spring), slide.still, now);
        let slid = if drag.ended && value != slide.saved.value {
            Slid::Done(value)
        } else if moved {
            Slid::Step(slide.draft)
        } else {
            Slid::Still
        };
        Some((number, slid))
    }

    /// 페이지가 받은 [`crate::Page::adjusted`]. 슬라이더의 번호와 새 값을 돌려준다. 이 페이지의 슬라이더가 아니거나 더 갈 곳이
    /// 없으면 `None`.
    pub fn adjust(&mut self, id: Id, up: bool) -> Option<(u64, u32)> {
        let Id("slider", number) = id else { return None };
        let slide = self.sliders.get_mut(&number)?;
        let Slider { min, max, step, .. } = slide.saved;
        let value = if up { slide.draft.saturating_add(step) } else { slide.draft.saturating_sub(step) };
        let value = value.clamp(min, max);
        if value == slide.draft {
            return None;
        }
        // 이어지는 배치에서 손잡이가 옮겨 간다.
        slide.draft = value;
        Some((number, value))
    }

    /// 진행 막대와 그 아래에 적는 글의 높이.
    pub fn progress_height(transfer: Transfer, width: f32, room: &mut Room) -> f32 {
        room.dp(BAR + 4.0) + notes(transfer, width, room).1
    }

    /// 파일을 받거나 검증하는 진행 상황. 막대와 글을 돌려준다.
    pub fn progress(
        &mut self,
        number: u64,
        transfer: Transfer,
        at: (f32, f32),
        width: f32,
        room: &mut Room,
    ) -> [Item; 2] {
        let Transfer { done_bytes, total_bytes, verifying: unknown, .. } = transfer;
        let to = (done_bytes as f64 / total_bytes.max(1) as f64).min(1.0) as f32;
        let (colors, density, still, now) = (room.colors, room.density, room.reduced, room.now);
        let bar = self.bars.entry(number).or_insert_with(|| {
            Rc::new(Bar { from: to, to, start: now, unknown, still, width, colors, density, version: fresh() })
        });
        let next = Bar { from: bar.from, start: bar.start, version: bar.version, to, unknown, ..**bar };
        let next = Bar { still, width, colors, density, ..next };
        let moved = (bar.to, bar.unknown) != (to, unknown);
        if moved || (bar.still, bar.width, bar.colors, bar.density) != (still, width, colors, density) {
            let (from, start) = if moved { (bar.part(now), now) } else { (bar.from, bar.start) };
            *bar = Rc::new(Bar { from, start, version: fresh(), ..next });
        }
        let rect = Rect::new(at.0, at.1, width, room.dp(BAR));
        let line = Item::new(Id("bar", number), rect, Look::Live(bar.clone()));

        let (notes, height) = notes(transfer, width, room);
        let look = Look::paint(|painter| {
            for (words, at) in &notes {
                words.draw(painter, *at, width, Side::Start, colors.ink_2);
            }
        });
        let rect = Rect::new(at.0, at.1 + room.dp(BAR + 4.0), width, height);
        let name = labels(transfer).join(", ");
        [line, Item::new(Id("bytes", number), rect, look).node(Role::Progress, name)]
    }
}

/// 진행 막대 아래에 적는 글.
fn labels(transfer: Transfer) -> Vec<String> {
    let Transfer { done_bytes, total_bytes, bytes_per_sec, verifying, waiting } = transfer;
    if verifying {
        return vec!["파일 검증 중".to_owned()];
    }
    let mut labels = vec![format!("{} / {}", fmt::bytes(done_bytes), fmt::bytes(total_bytes))];
    if bytes_per_sec > 0 {
        labels.push(fmt::transfer_speed(bytes_per_sec));
    }
    labels.extend(waiting.map(|wait| wait.text().to_owned()));
    labels
}

/// 글과 그 왼쪽 위.
type Placed = (Words, (f32, f32));

/// 진행 막대 아래에 적는 글과 전체의 높이. 한 줄에 들어가지 않으면 다음 줄에 적는다.
fn notes(transfer: Transfer, width: f32, room: &mut Room) -> (Vec<Placed>, f32) {
    let (face, gap) = (Face { even_digits: true, ..CAPTION }, room.dp(8.0));
    let (mut notes, mut x, mut y, mut bottom) = (Vec::new(), 0.0, 0.0, 0.0);
    for label in labels(transfer) {
        let words = Words::new(&label, face, width, room);
        if x > 0.0 && x + words.width() > width {
            (x, y) = (0.0, bottom);
        }
        let (right, below) = (x + words.width() + gap, y + words.height());
        notes.push((words, (x, y)));
        (x, bottom) = (right, below);
    }
    (notes, bottom)
}

struct Spinner {
    size: f32,
    color: Color,
    still: bool,
    version: u64,
}

impl Live for Spinner {
    fn version(&self) -> u64 {
        self.version
    }

    fn next(&self, _: Time) -> Next {
        if self.still { Next::Rest } else { Next::Vsync }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let turn = if self.still { 0.0 } else { (now.as_secs_f64() / SPIN.as_secs_f64()).fract() as f32 * 360.0 };
        painter.icon(Icon::Ring, (self.size / 2.0, self.size / 2.0), self.size, turn, self.color);
    }
}

/// 기다리는 중임을 나타내는 도는 고리. `at`은 왼쪽 위이고 크기는 18 dp다.
pub fn spinner(id: Id, at: (f32, f32), color: Color, room: &Room) -> Item {
    let (size, still) = (room.dp(18.0), room.reduced);
    // 모습이 같으면 번호도 같다. 색의 불투명도가 위쪽에 오므로 `fresh`가 준 번호와 겹치지 않는다.
    let version = u64::from(color.0) << 16 | (size as u64) << 1 | u64::from(still);
    let look = Look::Live(Rc::new(Spinner { size, color, still, version }));
    Item::new(id, Rect::new(at.0, at.1, size, size), look)
}
