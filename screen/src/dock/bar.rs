//! 아래 막대의 모습. 탭 사이의 마이크 버튼이 막대 전체로 늘어나고 줄어드는 것까지 한 상태로 그린다.

use std::{
    collections::VecDeque,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use verbatim_core::tokens::{ICON_L, S1, S2, S3, S6, S8, TALL_BUTTON, TIGHT};

use verbatim_core::{
    flow::{Track, Way},
    ipc::Level,
    paint::{Color, Colors, Icon, Painter, Pose, Rect},
    spring::{FADE_IN, FADE_OUT, GLIDE, MORPH, PRESSED, SNAP, TOUCH},
};

use crate::{
    item::Live,
    stage::{Next, Time},
    widgets::{Side, Words},
};

/// 막대의 높이와, 마이크 버튼이 다 늘어났을 때 위아래로 더 나오는 높이(dp).
pub const TALL: f32 = 64.0;
pub const OVER: f32 = S1;

/// 버리기와 완료 버튼의 지름과, 막대의 끝에서 버튼까지의 폭(dp).
pub const ROUND: f32 = TALL_BUTTON;
pub const EDGE: f32 = S3;

const ICON: f32 = ICON_L;
const RING: f32 = 18.0;
const SPIN: Duration = Duration::from_millis(900);

/// 버튼과 글이 막대가 바뀌기 시작한 뒤에 나타나기까지의 시간.
const AFTER: Duration = Duration::from_millis(40);

/// 파형에 남기는 막대의 수, 막대 하나가 차지하는 폭과 막대의 폭과 가장 큰 높이(dp).
const BARS: usize = 40;
const STEP: f32 = 6.0;
const THICK: f32 = 3.0;
const HIGH: f32 = S8;
const WAVE: f32 = 36.0;

/// 왼쪽 끝으로 나가는 막대를 흐리는 폭(dp).
const VANISH: f32 = S6;

/// 막대의 높이가 0이 되는 입력의 크기(dB)와 1이 되는 크기.
const QUIET_DB: f32 = -56.0;
const LOUD_DB: f32 = -14.0;

/// 입력의 크기가 온 뒤 파형을 그리는 횟수와 그 간격. 화면의 주사율대로 그리면 받아쓰는 내내 전사에 쓸 전력을 나눠 쓰게 된다.
/// 간격은 글의 끝에 있는 점과 같아야 한 프레임에 함께 그린다.
const FRAMES: u32 = 3;
const BEAT: Duration = Duration::from_millis(42);

/// 마이크 버튼의 모습.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// 탭 사이의 마이크 버튼.
    Mic,
    /// 다른 페이지를 보는 동안 듣고 있음.
    Away,
    /// 듣는 동안의 막대.
    Live,
    Transcribing,
    Resume,
}

/// 최근 입력의 크기.
#[derive(Clone, Debug, Default)]
pub struct Sound {
    /// 높이(0~1)와 말소리인지 여부. 끝이 가장 새것이다.
    bars: VecDeque<(f32, bool)>,
    /// 마지막 것이 온 때.
    at: Time,
}

impl Sound {
    pub fn push(&mut self, level: Level, now: Time) {
        if self.bars.len() == BARS {
            self.bars.pop_front();
        }
        let height = ((level.db - QUIET_DB) / (LOUD_DB - QUIET_DB)).clamp(0.0, 1.0);
        self.bars.push_back((height, level.voice));
        self.at = now;
    }

    /// 마지막 막대가 들어온 단계. 1부터 [`FRAMES`]까지.
    fn frame(&self, now: Time) -> u32 {
        let passed = now.saturating_sub(self.at).as_micros() / BEAT.as_micros();
        (passed as u32).saturating_add(1).min(FRAMES)
    }

    fn next(&self, now: Time) -> Next {
        let frame = self.frame(now);
        if frame < FRAMES && !self.bars.is_empty() { Next::At(self.at + BEAT * frame) } else { Next::Rest }
    }
}

/// 막대에 적는 글.
#[derive(Clone, Debug, PartialEq)]
pub struct Texts {
    pub tabs: [Words; 4],
    pub transcribing: Words,
    pub resume: Words,
    pub elapsed: Words,
    /// 듣고 있지만 들리지 않는 까닭. 파형의 자리에 적는다.
    pub unheard: Option<Words>,
}

/// 막대가 보여 줄 것.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub face: Face,
    /// 받아쓰는 페이지라 마이크 버튼이 막대 전체로 늘어나 있는지 여부.
    pub wide: bool,
    /// 고른 탭. 왼쪽부터 센다.
    pub tab: usize,
    /// 마이크 버튼을 누르고 있는지 여부.
    pub pressed: bool,
}

/// 막대의 부분마다 놓이는 자리(px). 화면의 왼쪽 위에서 잰다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spots {
    /// 탭이 놓이는 면.
    pub ground: Rect,
    /// 면이 화면의 옆에 붙어 있는지 여부. 떠 있지 않으므로 그림자가 없고, 받아쓰는 동안에도 그대로 있다.
    pub beside: bool,
    pub tabs: [Rect; 4],
    /// 고른 탭에 까는 면의 모서리.
    pub round: f32,
    /// 마이크 버튼과, 그것이 다 늘어난 막대.
    pub mic: Rect,
    pub pill: Rect,
}

/// 막대가 놓이는 자리와 색.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub spots: Spots,
    pub density: f32,
    pub colors: Colors,
    pub still: bool,
}

/// 막대의 지금 모습.
#[derive(Clone)]
pub struct Bar {
    aim: Aim,
    frame: Frame,
    pub sound: Sound,
    texts: Texts,
    /// 마이크 버튼이 늘어난 정도(0~1).
    spread: Track,
    /// 탭의 불투명도와 크기.
    tabs: Track,
    size: Track,
    /// 고른 탭의 바탕이 놓인 자리(px).
    here: [Track; 2],
    tints: [Track; 4],
    /// 마이크 버튼이 듣는 막대의 색으로 바뀐 정도.
    back: Track,
    faces: [Track; 5],
    /// 마이크 아이콘의 불투명도와, 가운데에서 "이어서 말하기"의 왼쪽으로 옮긴 정도.
    mic: Track,
    lean: Track,
    squeeze: Track,
    version: u64,
    /// 입력의 크기가 올 때마다 마이크 버튼만 다시 그리도록 따로 센다.
    heard: u64,
}

const FACES: [Face; 5] = [Face::Mic, Face::Away, Face::Live, Face::Transcribing, Face::Resume];

fn fresh() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// 마이크 아이콘이 있는 모습인지 여부.
fn has_mic(face: Face) -> bool {
    matches!(face, Face::Mic | Face::Resume)
}

fn part(on: bool) -> f32 {
    if on { 1.0 } else { 0.0 }
}

fn mix(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

impl Frame {
    /// 마이크 버튼이 늘어나 있는 동안 탭을 보이는지 여부.
    fn keeps_tabs(&self, wide: bool) -> bool {
        self.spots.beside || !wide
    }

    /// 듣는 막대에서 시간에 주는 폭.
    fn clock(&self, elapsed: &Words) -> f32 {
        (40.0 * self.density).max(elapsed.width() + 8.0 * self.density)
    }

    /// 다 늘어난 막대에서 버리기와 시간 사이의 폭.
    pub fn middle(&self, elapsed: &Words) -> f32 {
        self.spots.pill.w - 2.0 * (2.0 * EDGE + ROUND) * self.density - self.clock(elapsed)
    }
}

impl Bar {
    pub fn new(aim: Aim, frame: Frame, texts: Texts) -> Self {
        let rest = |on| Track::rest(part(on));
        Self {
            aim,
            frame,
            sound: Sound::default(),
            texts,
            spread: rest(aim.wide),
            tabs: rest(frame.keeps_tabs(aim.wide)),
            size: Track::rest(if frame.keeps_tabs(aim.wide) { 1.0 } else { SHRUNK }),
            here: corner(frame.spots.tabs[aim.tab]).map(Track::rest),
            tints: std::array::from_fn(|i| rest(i == aim.tab)),
            back: rest(aim.face == Face::Live),
            faces: FACES.map(|face| rest(face == aim.face)),
            mic: rest(has_mic(aim.face)),
            lean: rest(aim.face == Face::Resume),
            squeeze: Track::rest(1.0),
            version: fresh(),
            heard: fresh(),
        }
    }

    /// `aim`의 모습으로 옮겨 간다. 이미 그쪽으로 가고 있으면 그대로 둔다.
    pub fn go(&mut self, aim: Aim, frame: Frame, texts: Texts, now: Time) {
        if self.frame != frame {
            // 화면을 돌리거나 색이 바뀌면 움직이지 않고 새 자리에 놓는다.
            *self = Self { sound: std::mem::take(&mut self.sound), ..Self::new(aim, frame, texts) };
            return;
        }
        if self.aim == aim && self.texts == texts {
            return;
        }
        let send = |track: &mut Track, to: f32, way: Way, start: Time| {
            if frame.still {
                *track = Track::rest(to);
            } else {
                track.go(to, way, start, now);
            }
        };
        let fade = |on| Way::Ease(if on { FADE_IN } else { FADE_OUT });
        send(&mut self.spread, part(aim.wide), Way::Spring(MORPH), now);
        // 탭은 마이크 버튼이 줄어들기 시작한 뒤에 나타난다.
        let keeps = frame.keeps_tabs(aim.wide);
        send(&mut self.tabs, part(keeps), fade(keeps), if aim.wide { now } else { now + AFTER });
        send(&mut self.size, if keeps { 1.0 } else { SHRUNK }, Way::Spring(GLIDE), now);
        for (track, to) in self.here.iter_mut().zip(corner(frame.spots.tabs[aim.tab])) {
            send(track, to, Way::Spring(GLIDE), now);
        }
        for (i, tint) in self.tints.iter_mut().enumerate() {
            send(tint, part(i == aim.tab), Way::Ease(FADE_IN), now);
        }
        send(&mut self.back, part(aim.face == Face::Live), Way::Ease(FADE_IN), now);
        for (face, track) in FACES.into_iter().zip(&mut self.faces) {
            let on = face == aim.face;
            send(track, part(on), fade(on), if on { now + AFTER } else { now });
        }
        let (mic, lean) = (has_mic(aim.face), part(aim.face == Face::Resume));
        if mic && self.mic.at(now).at <= 0.0 {
            // 보이지 않던 아이콘은 제자리에서 나타난다.
            self.lean = Track::rest(lean);
        } else if mic {
            send(&mut self.lean, lean, Way::Spring(MORPH), now);
        }
        send(&mut self.mic, part(mic), fade(mic), if mic { now + AFTER } else { now });
        let (squeeze, spring) = if aim.pressed && !aim.wide { (PRESSED, TOUCH) } else { (1.0, SNAP) };
        send(&mut self.squeeze, squeeze, Way::Spring(spring), now);
        (self.aim, self.texts, self.version, self.heard) = (aim, texts, fresh(), fresh());
    }

    /// 새로 받아쓴다. 앞의 파형을 지운다.
    pub fn restart(&mut self) {
        (self.sound, self.heard) = (Sound::default(), fresh());
    }

    pub fn hear(&mut self, level: Level, now: Time) {
        self.sound.push(level, now);
        self.heard = fresh();
    }

    fn dp(&self, dp: f32) -> f32 {
        dp * self.frame.density
    }

    fn face(&self, face: Face, now: Time) -> f32 {
        self.faces[face as usize].at(now).at
    }

    fn moves(&self, now: Time) -> bool {
        let one = [&self.spread, &self.tabs, &self.size, &self.back, &self.squeeze, &self.mic, &self.lean];
        one.into_iter().chain(&self.here).chain(&self.tints).chain(&self.faces).any(|track| now < track.end())
    }

    /// 탭을 흐리고 줄이는 것. `at`은 그리는 것의 왼쪽 위다.
    fn behind(&self, now: Time, at: Rect) -> Pose {
        let (x, y) = self.frame.spots.ground.shifted(-at.x, -at.y).center();
        Pose { scale: self.size.at(now).at, pivot: (x, y), alpha: self.tabs.at(now).at, ..Pose::default() }
    }

    fn draw_tabs(&self, now: Time, painter: &mut dyn Painter) {
        let (Spots { ground, beside, tabs, round, .. }, colors) = (self.frame.spots, &self.frame.colors);
        let pose = self.behind(now, ground);
        if pose.alpha <= 0.0 {
            return;
        }
        painter.posed(pose, None, &mut |painter| {
            let whole = Rect::new(0.0, 0.0, ground.w, ground.h);
            if beside {
                painter.fill(whole, 0.0, colors.surface);
            } else {
                painter.raised(whole, ground.h / 2.0, colors.raised, colors.shadow);
            }
            let [x, y] = [0, 1].map(|i| self.here[i].at(now).at);
            let face = Rect { x, y, ..tabs[0] }.shifted(-ground.x, -ground.y).inset_by(0.0, self.dp(S3) / 2.0);
            painter.fill(face, round, colors.fill.fade(0.6));
        });
    }

    fn draw_tab(&self, index: usize, icon: Icon, now: Time, painter: &mut dyn Painter) {
        let (tab, colors) = (self.frame.spots.tabs[index], &self.frame.colors);
        let (width, pose) = (tab.w, self.behind(now, tab));
        if pose.alpha <= 0.0 {
            return;
        }
        let color = colors.ink_3.mix(colors.ink, self.tints[index].at(now).at);
        let (size, words) = (self.dp(ICON), &self.texts.tabs[index]);
        let fit = self.names_fit();
        let top = (tab.h - size - self.dp(TIGHT) - words.height() * fit) / 2.0;
        painter.posed(pose, None, &mut |painter| {
            painter.icon(icon, (width / 2.0, top + size / 2.0), size, 0.0, color);
            let below = top + size + self.dp(TIGHT);
            let pivot = (width / 2.0, below);
            painter.posed(Pose { scale: fit, pivot, ..Pose::default() }, None, &mut |painter| {
                words.draw(painter, (0.0, below), width, Side::Center, color);
            });
        });
    }

    /// 탭의 이름을 줄이는 비율. 옆의 이름과 닿지 않게 가장 긴 이름을 탭의 폭에 맞추고, 넷의 크기를 같게 한다.
    fn names_fit(&self) -> f32 {
        let widest = self.texts.tabs.iter().map(Words::width).fold(0.0, f32::max);
        ((self.frame.spots.tabs[0].w - self.dp(S1)) / widest.max(1.0)).min(1.0)
    }

    /// 다 늘어난 막대의 왼쪽 위에서 잰 자리.
    fn inside(&self, rect: Rect) -> Rect {
        rect.shifted(-self.frame.spots.pill.x, -self.frame.spots.pill.y)
    }

    /// 마이크 버튼의 면과 그 안에 있는 것. 버리기와 완료는 [`Self::draw_round`]가 그린다.
    fn draw_pill(&self, now: Time, painter: &mut dyn Painter) {
        let (spread, colors) = (self.spread.at(now).at, &self.frame.colors);
        let [from, to] = [self.frame.spots.mic, self.frame.spots.pill].map(|rect| self.inside(rect));
        let pill = Rect::new(0.0, 0.0, mix(from.w, to.w, spread), mix(from.h, to.h, spread));
        let center = (mix(from.center().0, to.center().0, spread), mix(from.center().1, to.center().1, spread));
        let pill = pill.shifted(center.0 - pill.w / 2.0, center.1 - pill.h / 2.0);
        let back = self.back.at(now).at;
        let (ground, ink) = (colors.ink.mix(colors.pill, back), colors.on_ink.mix(colors.on_pill, back));
        let pose = Pose { scale: self.squeeze.at(now).at, pivot: center, ..Pose::default() };
        painter.posed(pose, None, &mut |painter| {
            painter.fill(pill, pill.h / 2.0, ground);
            // 글이 면보다 넓은 동안에는 면의 끝에서 자른다.
            painter
                .posed(Pose::default(), Some(pill), &mut |painter| self.draw_inside(pill, ground, ink, now, painter));
        });
    }

    /// 마이크 버튼의 면 위에 있는 것. 면이 늘어나는 만큼 함께 벌어진다.
    fn draw_inside(&self, pill: Rect, ground: Color, ink: Color, now: Time, painter: &mut dyn Painter) {
        let (cx, cy) = pill.center();
        let wave = self.frame.spots.mic.w - self.dp(S8);
        let away = Rect::new(cx - wave / 2.0, pill.y, wave, pill.h);
        self.draw_wave(away, self.face(Face::Away, now), ground, ink, now, painter);

        // 글자를 키우거나 오래 들으면 시간이 넓어지고, 그만큼 파형이 좁아진다.
        let room = self.frame.clock(&self.texts.elapsed);
        let (side, live) = (self.dp(2.0 * EDGE + ROUND), self.face(Face::Live, now));
        let (left, right) = (pill.x + side, pill.x + pill.w - side - room);
        match &self.texts.unheard {
            Some(why) => {
                why.draw(painter, (left, cy - why.height() / 2.0), right - left, Side::Start, ink.fade(live));
            }
            None => self.draw_wave(Rect::new(left, pill.y, right - left, pill.h), live, ground, ink, now, painter),
        }
        if right >= left {
            let words = &self.texts.elapsed;
            let color = self.frame.colors.on_pill_2.fade(live);
            words.draw(painter, (right, cy - words.height() / 2.0), room, Side::End, color);
        }

        let turn = if self.frame.still { 0.0 } else { (now.as_secs_f64() / SPIN.as_secs_f64()).fract() as f32 };
        let (words, ring) = (&self.texts.transcribing, self.dp(RING));
        let transcribing = ink.fade(self.face(Face::Transcribing, now));
        let at = self.draw_line((cx, cy), RING, words, 1.0, transcribing, painter);
        if transcribing.0 >> 24 != 0 {
            painter.icon(Icon::Ring, (at, cy), ring, 360.0 * turn, transcribing);
        }
        // 글은 마이크와 한 덩어리로 움직여 서로 지나가지 않는다.
        let lean = self.lean.at(now).at;
        let resume = ink.fade(self.face(Face::Resume, now));
        let at = self.draw_line((cx, cy), ICON, &self.texts.resume, lean, resume, painter);
        let mic = ink.fade(self.mic.at(now).at);
        if mic.0 >> 24 != 0 {
            painter.icon(Icon::Mic, (at, cy), self.dp(ICON), 0.0, mic);
        }
    }

    /// 크기가 `size`(dp)인 아이콘과 그 오른쪽의 글. `lean`이 1이면 둘을 함께 `middle`에, 0이면 아이콘만 맞춘다. 아이콘이 놓일
    /// 가운데의 자리를 돌려준다.
    fn draw_line(
        &self,
        middle: (f32, f32),
        size: f32,
        words: &Words,
        lean: f32,
        color: Color,
        painter: &mut dyn Painter,
    ) -> f32 {
        let (size, gap, cy) = (self.dp(size), self.dp(S2), middle.1);
        let left = middle.0 - (size + (gap + words.width()) * lean) / 2.0;
        if color.0 >> 24 != 0 {
            let at = (left + size + gap, cy - words.height() / 2.0);
            words.draw(painter, at, words.width(), Side::Start, color);
        }
        left + size / 2.0
    }

    fn draw_wave(&self, room: Rect, alpha: f32, ground: Color, ink: Color, now: Time, painter: &mut dyn Painter) {
        if alpha <= 0.0 || self.sound.bars.is_empty() || room.w <= 0.0 {
            return;
        }
        let (height, cy) = (self.dp(WAVE), room.y + room.h / 2.0);
        let clip = Rect::new(room.x, cy - height / 2.0, room.w, height);
        let late = STEP * (FRAMES - self.sound.frame(now)) as f32 / FRAMES as f32;
        painter.posed(Pose { alpha, ..Pose::default() }, Some(clip), &mut |painter| {
            for (i, &(loud, voice)) in self.sound.bars.iter().rev().enumerate() {
                let x = room.x + room.w + self.dp(late - THICK - STEP * i as f32);
                if x + self.dp(THICK) < room.x {
                    break;
                }
                let tall = self.dp(loud * HIGH + THICK);
                let rect = Rect::new(x, cy - tall / 2.0, self.dp(THICK), tall);
                painter.fill(rect, self.dp(THICK) / 2.0, ink.fade(if voice { 1.0 } else { 0.45 }));
            }
            painter.shade(Rect { w: self.dp(VANISH).min(room.w), ..clip }, true, ground, ground.fade(0.0));
        });
    }

    /// 버리기와 완료. 마이크가 있던 가운데에서 함께 나오고 들어간다.
    fn draw_round(&self, done: bool, now: Time, painter: &mut dyn Painter) {
        let (alpha, colors) = (self.face(Face::Live, now), &self.frame.colors);
        if alpha <= 0.0 {
            return;
        }
        let (icon, ground, ink) = match done {
            true => (Icon::Check, colors.on_pill, colors.pill),
            false => (Icon::Close, colors.pill_fill, colors.on_pill),
        };
        let size = self.dp(ROUND);
        let pose = Pose {
            scale: mix(2.0 / 3.0, 1.0, self.spread.at(now).at),
            pivot: (size / 2.0, size / 2.0),
            alpha,
            ..Pose::default()
        };
        painter.posed(pose, None, &mut |painter| {
            painter.fill(Rect::new(0.0, 0.0, size, size), size / 2.0, ground);
            painter.icon(icon, (size / 2.0, size / 2.0), self.dp(ICON), 0.0, ink);
        });
    }

    /// 버리기나 완료가 다 늘어난 자리에서 떨어져 있는 거리.
    fn round_shift(&self, done: bool, now: Time) -> (f32, f32) {
        let Spots { mic, pill, .. } = self.frame.spots;
        let reach = (pill.w / 2.0 - self.dp(EDGE + ROUND / 2.0 + S2)).max(0.0);
        let (from, to) = (mic.center(), pill.center());
        let left = 1.0 - self.spread.at(now).at;
        ((from.0 - to.0 + if done { -reach } else { reach }) * left, (from.1 - to.1) * left)
    }
}

fn corner(rect: Rect) -> [f32; 2] {
    [rect.x, rect.y]
}

/// 마이크 버튼에 자리를 내준 탭의 크기.
const SHRUNK: f32 = 0.94;

/// 막대에서 따로 그리는 부분.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Tabs,
    Tab(usize, Icon),
    Pill,
    Discard,
    Done,
}

/// 막대의 한 부분을 그리는 것.
pub struct Piece {
    pub bar: Rc<Bar>,
    pub part: Part,
}

impl Live for Piece {
    fn version(&self) -> u64 {
        let part = match self.part {
            Part::Tabs => 0,
            Part::Tab(index, _) => 1 + index as u64,
            Part::Pill => return self.bar.heard << 3 | 5,
            Part::Discard => 6,
            Part::Done => 7,
        };
        self.bar.version << 3 | part
    }

    fn next(&self, now: Time) -> Next {
        if self.bar.moves(now) {
            return Next::Vsync;
        }
        let face = self.bar.aim.face;
        match self.part {
            Part::Pill if face == Face::Transcribing && !self.bar.frame.still => Next::Vsync,
            Part::Pill if matches!(face, Face::Away | Face::Live) => self.bar.sound.next(now),
            _ => Next::Rest,
        }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        match self.part {
            Part::Tabs => self.bar.draw_tabs(now, painter),
            Part::Tab(index, icon) => self.bar.draw_tab(index, icon, now, painter),
            Part::Pill => self.bar.draw_pill(now, painter),
            Part::Discard => self.bar.draw_round(false, now, painter),
            Part::Done => self.bar.draw_round(true, now, painter),
        }
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        let shift = match self.part {
            Part::Discard => self.bar.round_shift(false, now),
            Part::Done => self.bar.round_shift(true, now),
            _ => return ((0.0, 0.0), Time::ZERO),
        };
        (shift, self.bar.spread.end())
    }
}
