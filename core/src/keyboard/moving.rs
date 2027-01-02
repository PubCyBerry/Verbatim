//! 시각에 따라 움직이는 값.

use std::{collections::VecDeque, time::Duration};

use crate::{
    ipc::Level,
    spring::{GLIDE, Place, Spring, stretch, throw},
};

/// 스프링을 따라 목표로 가는 값. 시각의 단위는 ms다.
#[derive(Clone, Copy, Debug)]
pub struct Moving {
    from: Place,
    to: f32,
    spring: Spring,
    since: u64,
    until: u64,
}

impl Moving {
    pub const fn rest(at: f32) -> Self {
        Self { from: Place::rest(at), to: at, spring: GLIDE, since: 0, until: 0 }
    }

    /// 지금 자리와 속도를 이어받아 `to`로 간다. 이미 그쪽으로 가고 있으면 그대로 둔다.
    pub fn go(&mut self, to: f32, spring: Spring, now: u64) {
        if self.to != to {
            self.start(self.place(now), to, spring, now);
        }
    }

    /// 제자리에서 `velocity`로 튕긴다.
    pub fn kick(&mut self, velocity: f32, spring: Spring, now: u64) {
        let at = self.place(now).at;
        self.start(Place { at, velocity }, self.to, spring, now);
    }

    /// 손을 뗀 자리와 빠르기를 이어받아 `to`로 간다.
    pub fn fling(&mut self, from: Place, to: f32, spring: Spring, now: u64) {
        self.start(from, to, spring, now);
    }

    fn start(&mut self, from: Place, to: f32, spring: Spring, now: u64) {
        // 남은 거리가 눈에 보이지 않을 만큼 작으면 멈춘다. 값의 범위는 0~1이거나 화면의 px이다.
        let tolerance = ((from.at - to).abs() * 0.004).max(0.002);
        let until = now + spring.settle(from, to, tolerance).as_millis() as u64;
        *self = Self { from, to, spring, since: now, until };
    }

    /// 움직이지 않고 바로 `to`가 된다.
    pub fn jump(&mut self, to: f32) {
        *self = Self::rest(to);
    }

    pub fn place(&self, now: u64) -> Place {
        if now >= self.until {
            return Place::rest(self.to);
        }
        self.spring.at(self.from, self.to, Duration::from_millis(now.saturating_sub(self.since)))
    }

    pub fn at(&self, now: u64) -> f32 {
        self.place(now).at
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// 멈추는 때.
    pub fn until(&self) -> u64 {
        self.until
    }

    pub fn moves(&self, now: u64) -> bool {
        now < self.until
    }
}

/// 막대의 높이가 0이 되는 입력의 크기(dB)와 1이 되는 크기.
const QUIET_DB: f32 = -56.0;
const LOUD_DB: f32 = -14.0;

/// 입력의 크기가 오는 간격과, 그 사이에 그리는 횟수. 화면의 주사율대로 그리면 받아쓰는 내내 전력을 쓴다.
const LEVEL_MS: u64 = 128;
const FRAMES: u32 = 3;

/// 듣는 동안의 파형.
#[derive(Debug, Default)]
pub struct Wave {
    /// 최근 입력의 크기(0~1)와 말소리인지 여부. 끝이 가장 새것이다.
    bars: VecDeque<(f32, bool)>,
    /// 마지막 막대가 들어온 정도. [`FRAMES`]면 다 들어왔다.
    frame: u32,
    next: Option<u64>,
    /// 말소리의 크기를 부드럽게 따라가는 값.
    pub loudness: f32,
}

impl Wave {
    /// 파형에 남기는 막대의 수. 가장 넓은 화면의 막대도 채운다.
    pub const BARS: usize = 256;

    /// 방금 말했는지 볼 때 세는 막대의 수. 8초쯤이다. 그리려고 모아 두는 수와 상관없다.
    const RECENT: usize = 64;

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn push(&mut self, level: Level, now: u64) {
        let height = ((level.db - QUIET_DB) / (LOUD_DB - QUIET_DB)).clamp(0.0, 1.0);
        if self.bars.len() == Self::BARS {
            self.bars.pop_front();
        }
        self.bars.push_back((height, level.voice));
        self.frame = 0;
        self.advance(now);
    }

    fn advance(&mut self, now: u64) {
        let height = self.bars.back().map_or(0.0, |&(height, voice)| if voice { height } else { 0.0 });
        self.loudness += (height - self.loudness) * 0.5;
        self.frame += 1;
        self.next = (self.frame < FRAMES).then_some(now + LEVEL_MS / u64::from(FRAMES));
    }

    pub fn wake(&self) -> Option<u64> {
        self.next
    }

    /// 다시 그려야 하면 true.
    pub fn tick(&mut self, now: u64) -> bool {
        let due = self.next.is_some_and(|next| next <= now);
        if due {
            self.advance(now);
        }
        due
    }

    /// 새것부터 차례로, 오른쪽 끝에서 떨어진 칸의 수와 높이와 말소리인지 여부.
    pub fn bars(&self) -> impl Iterator<Item = (f32, f32, bool)> {
        let entered = self.frame.min(FRAMES) as f32 / FRAMES as f32;
        self.bars.iter().rev().enumerate().map(move |(i, &(height, voice))| {
            let height = if i == 0 { height * entered } else { height };
            (i as f32 - 1.0 + entered, height, voice)
        })
    }

    /// 최근 8초 안에 말소리가 있었는지 여부.
    pub fn speaks(&self) -> bool {
        self.bars.iter().rev().take(Self::RECENT).any(|&(_, voice)| voice)
    }

    /// 아직 듣지 않은 칸. `all`째 칸까지 [`Self::bars`]의 뒤에 이어진다.
    pub fn unheard(&self, all: usize) -> impl Iterator<Item = (f32, f32, bool)> {
        let entered = self.frame.min(FRAMES) as f32 / FRAMES as f32;
        (self.bars.len()..all).map(move |i| (i as f32 - 1.0 + entered, 0.0, false))
    }
}

/// 손가락으로 미는 목록.
#[derive(Debug)]
pub struct Scroll {
    at: Moving,
    /// 끝까지 밀었을 때의 자리(px).
    end: f32,
    held: Option<Held>,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    /// 손가락이 닿은 곳과 그때 목록의 자리.
    y: f32,
    from: f32,
    last: (f32, u64),
    velocity: f32,
}

impl Default for Scroll {
    fn default() -> Self {
        Self { at: Moving::rest(0.0), end: 0.0, held: None }
    }
}

impl Scroll {
    pub fn set_end(&mut self, end: f32) {
        self.end = end.max(0.0);
        if self.at.target() > self.end {
            self.at.jump(self.end);
        }
    }

    pub fn at(&self, now: u64) -> f32 {
        self.at.at(now)
    }

    pub fn moves(&self, now: u64) -> bool {
        self.at.moves(now)
    }

    pub fn go(&mut self, to: f32, now: u64) {
        self.at.go(to.clamp(0.0, self.end), GLIDE, now);
    }

    pub fn jump(&mut self, to: f32) {
        self.at.jump(to.clamp(0.0, self.end));
    }

    pub fn hold(&mut self, y: f32, now: u64) {
        let from = self.at(now);
        self.at.jump(from);
        self.held = Some(Held { y, from, last: (y, now), velocity: 0.0 });
    }

    /// 끝을 넘기면 덜 따라온다. `limit`은 끝을 넘겨 따라오는 거리의 한계.
    pub fn drag(&mut self, y: f32, limit: f32, now: u64) {
        let Some(held) = &mut self.held else { return };
        let (last, at) = held.last;
        if now > at {
            let velocity = (last - y) * 1000.0 / (now - at) as f32;
            held.velocity += (velocity - held.velocity) * 0.6;
            held.last = (y, now);
        }
        let to = held.from + held.y - y;
        let inside = to.clamp(0.0, self.end);
        let over = stretch((to - inside).abs(), limit);
        self.at.jump(inside + over.copysign(to - inside));
    }

    /// 손을 뗀 속도로 미끄러져 멈춘다.
    pub fn release(&mut self, now: u64) {
        /// 목록은 화면보다 길어서, 튕기면 화면을 넘길 때보다 멀리 간다.
        const FAR: f32 = 2.5;
        const SLIDE: Spring = Spring::new(700, 1.0);
        let Some(held) = self.held.take() else { return };
        let still = now.saturating_sub(held.last.1) > 60;
        let from = Place { at: self.at(now), velocity: if still { 0.0 } else { held.velocity } };
        let to = throw(Place { velocity: from.velocity * FAR, ..from }).clamp(0.0, self.end);
        self.at.start(from, to, if (to - from.at).abs() > 1.0 { SLIDE } else { GLIDE }, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spring::SNAP;

    #[test]
    fn a_new_target_keeps_the_place_and_the_speed() {
        let mut moving = Moving::rest(0.0);
        moving.go(100.0, SNAP, 1000);
        let before = moving.place(1060);
        moving.go(0.0, SNAP, 1060);
        let after = moving.place(1060);
        assert!((before.at - after.at).abs() < 0.01 && (before.velocity - after.velocity).abs() < 1.0);
        assert!(moving.moves(1100) && !moving.moves(3000));
        assert_eq!(moving.at(3000), 0.0);
    }

    #[test]
    fn the_wave_is_drawn_a_few_times_for_each_level() {
        let mut wave = Wave::default();
        wave.push(Level { db: -14.0, voice: true }, 0);
        let mut drawn = 1;
        for now in 0..LEVEL_MS {
            drawn += u32::from(wave.tick(now));
        }
        assert_eq!((drawn, wave.wake()), (FRAMES, None));
        assert_eq!(wave.bars().next(), Some((0.0, 1.0, true)));
    }

    #[test]
    fn a_word_counts_for_about_eight_seconds() {
        let mut wave = Wave::default();
        wave.push(Level { db: -14.0, voice: true }, 0);
        let quiet = (1..).find(|i| {
            wave.push(Level { db: -50.0, voice: false }, i * LEVEL_MS);
            !wave.speaks()
        });
        let seconds = (quiet.unwrap() * LEVEL_MS) as f32 / 1000.0;
        assert!((8.0..8.5).contains(&seconds), "{seconds}");
    }

    #[test]
    fn a_list_slides_and_stops_inside() {
        let mut list = Scroll::default();
        list.set_end(500.0);
        list.hold(300.0, 0);
        for i in 1..=5 {
            list.drag(300.0 - 20.0 * i as f32, 30.0, i * 16);
        }
        assert_eq!(list.at(80), 100.0);
        list.release(88);
        assert!(list.at(5000) > 200.0 && list.at(5000) <= 500.0);
        // 끝을 넘겨 끌면 조금만 따라오고, 놓으면 돌아온다.
        list.jump(0.0);
        list.hold(0.0, 6000);
        list.drag(200.0, 30.0, 6200);
        assert!((-30.0..0.0).contains(&list.at(6200)));
        list.release(6300);
        assert_eq!(list.at(9000), 0.0);
    }
}
