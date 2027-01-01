//! 복사한 것을 붙여넣기 전에 보여 주는 알약의 자리와 모양.
//!
//! 자판에서는 위의 줄에서 왼쪽의 버튼과 마이크 버튼의 사이를 모두 쓴다. 그동안 마이크 버튼은 글을 칠 때처럼 오른쪽 끝에 작게 있다. 음성
//! 판에서는 고리의 위에 있고, 고리가 옆면에 붙으면 빈 쪽으로 간다. 왼손으로 치면 위의 줄의 좌우를 바꿔 마이크 버튼을 왼쪽에 둔다.

use std::cell::{Cell, RefCell};

use super::{
    draw::{mix, part},
    fading::Part,
    moving::Moving,
    paint::{Align, Canvas, Color, Icon, Rect},
    scene::{SHADE, Scene, Target},
};
use crate::tokens::{ICON_S, S1, S2, S4, S5, S10};
use crate::{
    clip::Preview,
    keys::Side,
    say,
    spring::{GLIDE, LEAVE, MORPH, PRESSED_WIDE, Spring, TOUCH},
};

/// 알약의 가장 넓은 폭(dp). 넓은 화면에서는 줄의 가운데에 둔다. 음성 판에서는 뒤의 앱을 가리므로 더 좁다.
const WIDEST: f32 = 420.0;
const WIDEST_AFLOAT: f32 = 240.0;

/// 가운데에 맞추느라 줄여도 되는 폭(dp).
const AMPLE: f32 = 300.0;

/// 띄운 알약의 높이와, 고리나 화면의 끝에서 떨어진 거리(dp).
const TALL: f32 = S10;
const APART: f32 = S2;

/// 그림의 가운데와 글이 시작하는 곳, 글의 뒤에 남기는 폭(dp).
const ICON: f32 = S5;
const TEXT: f32 = 36.0;
const END: f32 = S4;

/// 민감한 것을 가린 글.
const HIDDEN: &str = "•••••";

/// 알약이 나타나고 사라지는 것과, 그때 위의 줄의 버튼이 비켜 주는 것.
#[derive(Debug)]
pub(super) struct Clip {
    /// 닫혀 있던 키보드가 열린 뒤로 아직 그리지 않았는지 여부. 키보드와 함께 나타나는 것은 따로 움직이지 않는다.
    unseen: Cell<bool>,
    /// 마지막으로 보았을 때 마이크 버튼이 위의 줄에 있었는지 여부.
    row: Cell<bool>,
    /// 알약이 펼쳐진 정도.
    shown: Cell<Moving>,
    /// 마이크 버튼이 가운데의 자리에서 줄의 끝으로 비킨 정도.
    aside: Cell<Moving>,
    /// 위의 줄의 좌우를 바꾼 정도와, 지금 그리거나 누르는 자리를 셈할 때 쓰는 값.
    flip: Cell<Moving>,
    flipping: Cell<f32>,
    /// 마이크 버튼이 비켜 가는 끝이 왼쪽인지 여부.
    left: Cell<bool>,
    /// 마이크 버튼이 끝에 있는 채로 반대쪽 끝으로 간 횟수. 줄을 가로지르지 않고 옅어졌다가 나타난다.
    turns: Cell<u32>,
    /// 마지막으로 그린 알약. 사라지는 동안에도 그린다. 음성 판에서 그렸는지를 함께 적는다.
    last: RefCell<Option<(Preview, Rect, bool)>>,
    /// 보여 준 내용의 번호. 내용이 바뀌었는지 가리는 열쇠에 복사한 글 대신 쓴다.
    count: Cell<u32>,
    /// 위의 줄에서 알약의 왼쪽과 폭. 옆에 버튼이 생기거나 없어지면 이어서 바뀐다.
    room: Cell<Option<[Moving; 2]>>,
}

impl Default for Clip {
    fn default() -> Self {
        let none = Moving::rest(0.0);
        Self {
            unseen: Cell::new(true),
            row: Cell::new(false),
            shown: Cell::new(none),
            aside: Cell::new(none),
            flip: Cell::new(none),
            flipping: Cell::new(0.0),
            left: Cell::new(false),
            turns: Cell::new(0),
            last: RefCell::new(None),
            count: Cell::new(0),
            room: Cell::new(None),
        }
    }
}

impl Clip {
    pub fn begin(&self) {
        self.unseen.set(true);
    }

    /// 한 번 그렸다.
    pub fn see(&self) {
        self.unseen.set(false);
    }

    pub fn moves(&self, now: u64) -> bool {
        let room = self.room.get().into_iter().flatten().any(|value| value.moves(now));
        room || [&self.shown, &self.aside, &self.flip].iter().any(|value| value.get().moves(now))
    }

    /// 자리를 다 움직인 뒤의 것으로 셈하게 한다.
    pub fn arrive(&self) {
        self.flipping.set(self.flip.get().target());
    }

    /// 위의 줄에 있는 알약의 오른쪽 끝.
    pub fn end(&self, now: u64) -> Option<f32> {
        self.room.get().filter(|_| self.shown.get().target() > 0.0).map(|[x, w]| x.at(now) + w.at(now))
    }

    /// 알약이 펼쳐진 정도.
    pub fn grown(&self, now: u64) -> f32 {
        self.shown.get().at(now).clamp(0.0, 1.0)
    }

    /// 마이크 버튼이 지금의 끝에 있는 동안의 이름.
    pub fn turned(&self) -> String {
        self.turns.get().to_string()
    }

    /// 마이크 버튼이 줄의 끝에서 떨어져 있는 정도.
    pub fn away(&self, now: u64) -> f32 {
        (1.0 - self.aside.get().at(now)).clamp(0.0, 1.0)
    }

    /// 마이크 버튼이 가운데로 돌아가며 비워 준 줄 끝의 버튼이 보이는 정도. 마이크 버튼과 겹쳐 보이지 않게 한다.
    pub fn vacated(&self, now: u64) -> f32 {
        let aside = self.aside.get();
        if aside.target() > 0.5 { 1.0 } else { part(1.0 - aside.at(now), 0.35, 0.9) }
    }

    /// 위의 줄의 좌우를 바꾸는지 여부.
    pub fn flips(&self) -> bool {
        self.flip.get().target() > 0.5
    }

    /// 왼쪽 끝의 버튼을 지금 오른쪽 끝에 그리거나 누르는지 여부와, 그 버튼이 보이는 정도.
    pub fn first(&self) -> (bool, f32) {
        let flipping = self.flipping.get().clamp(0.0, 1.0);
        (flipping > 0.5, (1.0 - 2.0 * flipping).abs())
    }
}

/// `text`를 `room`에 들어가는 만큼만 남기고 말줄임표를 붙인다.
fn shorten(text: &str, room: f32, width: &mut dyn FnMut(&str) -> f32) -> String {
    if width(text) <= room {
        return text.to_owned();
    }
    let ends: Vec<_> = text.char_indices().map(|(at, _)| at).collect();
    let cut = |at: usize| {
        // 이모지를 잇는 글자에서 끊으면 앞의 이모지가 달라 보인다.
        let kept = text[..at].trim_end_matches(['\u{200d}', '\u{fe0f}', ' ']);
        format!("{kept}…")
    };
    let fits = ends.partition_point(|&at| width(&cut(at)) <= room);
    fits.checked_sub(1).map(|last| cut(ends[last])).filter(|text| text != "…").unwrap_or_default()
}

/// 고리의 바깥에 띄우는 자리. `moon`은 붙여넣기 버튼만 있을 때의 자리, `aside`는 고리가 옆면에 붙은 정도(왼쪽이면 음수)다. `top`보다 위에는
/// 그릴 수 없으므로 고리가 높이 있으면 아래에 둔다.
fn afloat(ring: Rect, moon: Rect, stage: Rect, aside: f32, top: f32, dp: f32) -> Rect {
    let (edge, h) = (APART * dp, TALL * dp);
    let (from, to) = (stage.x + edge, stage.x + stage.w - edge);
    let most = (WIDEST_AFLOAT * dp).min(to - from);
    let above = ring.y - edge - h;
    let y = if above >= top { above } else { ring.y + ring.h + edge };
    let x = (ring.center().0 - most / 2.0).clamp(from, (to - most).max(from));
    let over = Rect::new(x, y, most, h);
    // 빈 쪽으로 늘린다.
    // 둥근 끝과 고리의 사이를 띄운다.
    let (round, down) = (h / 2.0, ring.center().1 - (moon.y + h / 2.0));
    let near = ((ring.w / 2.0 + edge + round).powi(2) - down.powi(2)).max(0.0).sqrt() - round;
    let beside = if aside < 0.0 {
        let start = ring.center().0 + near;
        Rect::new(start, moon.y, most.min(to - start), h)
    } else {
        let end = ring.center().0 - near;
        let w = most.min(end - from);
        Rect::new(end - w, moon.y, w, h)
    };
    let part = aside.abs().min(1.0);
    let [x, y, w] = [(over.x, beside.x), (over.y, beside.y), (over.w, beside.w)].map(|(a, b)| mix(a, b, part));
    // 옮겨 가는 도중에도 고리의 둘레를 돌아간다.
    let (cx, cy) = ring.center();
    let across = cx.clamp(x + round, (x + w - round).max(x + round)) - cx;
    let away = ((ring.w / 2.0 + edge + round).powi(2) - across.powi(2)).max(0.0).sqrt();
    let y = if above >= top { y.min(cy - away - round) } else { y.max(cy + away - round) };
    Rect::new(x, y, w, h)
}

impl Scene {
    /// 알약과 위의 줄의 버튼을 지금 상태에 맞는 자리로 보낸다.
    pub(super) fn sway_clip(&self, now: u64) {
        let (clip, row) = (&self.clip, !self.voice() && self.mic_above() && !self.docked() && !self.emojis_open());
        // 막대가 위의 줄에 있다가 마이크 버튼으로 돌아오는 것은 이어서 움직인다.
        let there = row || !self.voice() && self.docked();
        let shown = self.previewed().is_some() && self.paste_shown();
        let flips = match () {
            // 나눈 판에는 마이크 버튼이 양쪽에 있다.
            () if !row || self.paired() => false,
            () if shown || self.offered() => self.toward() == Some(Side::Left),
            () if self.mic_centered() => false,
            // 글을 치기 시작해도 버튼이 손가락 밑에서 자리를 바꾸지 않는다.
            () => clip.flips(),
        };
        // 음성 판이나 이모지 판에서 돌아오면 그 자리에 있던 것으로 본다.
        let still = self.is_still() || clip.unseen.get() || row && !clip.row.get();
        // 이모지 판의 위의 줄에는 마이크 버튼이 없다. 돌아가기를 기다리면 묶음의 줄이 나온 뒤에 옮겨 간다.
        let still = still || self.emojis_open();
        clip.row.set(there);
        let go = |cell: &Cell<Moving>, on: bool, spring: Spring| {
            let (mut value, to) = (cell.get(), f32::from(on));
            if still {
                value.jump(to)
            } else {
                value.go(to, spring, now)
            }
            cell.set(value);
        };
        // 가는 길과 돌아오는 길에는 끝을 바꾸지 않는다. 그래야 줄을 가로지르지 않는다.
        let (aside, stays) = (clip.aside.get(), row && !self.mic_centered());
        let settled = still || aside.at(now) < 0.01 || stays && !aside.moves(now);
        if settled && clip.left.replace(flips) != flips && aside.at(now) > 0.01 {
            clip.turns.set(clip.turns.get().wrapping_add(1));
        }
        go(&clip.shown, shown, if shown { MORPH } else { LEAVE });
        go(&clip.aside, stays, MORPH);
        go(&clip.flip, flips, MORPH);
        clip.flipping.set(clip.flip.get().at(now));
    }

    /// [`Clip::vacated`]와 같다. 나눈 판의 마이크 버튼은 옮겨 가지 않는다.
    pub(super) fn vacated(&self, now: u64) -> f32 {
        if self.paired() { 1.0 } else { self.clip.vacated(now) }
    }

    /// 위의 줄에 그리는 마이크 버튼. 가운데의 자리와 줄의 끝 사이를 옮겨 간다.
    pub(super) fn mic_drawn(&self, now: u64) -> Rect {
        if self.paired() {
            return self.mic_button();
        }
        let (home, aside) = (self.mic_home(), self.clip.aside.get().at(now));
        let (strip, w) = (self.strip(), self.mic_narrow());
        let x = if self.clip.left.get() { strip.x } else { strip.x + strip.w - w };
        Rect { x: mix(home.x, x, aside), w: mix(home.w, w, aside), ..strip }
    }

    /// 자판의 위의 줄에서 알약의 자리. `end`는 오른쪽 끝이다.
    pub(super) fn clip_in_row(&self, end: f32) -> Rect {
        let (gap, strip) = (self.dp(S1), self.strip());
        let from = self.lead() + gap;
        let (end, middle) = ((end - gap).max(from), strip.center().0);
        // 자리가 넉넉하면 줄의 가운데에 둔다. 나눈 판에서는 두 마이크 버튼의 가운데이기도 하다.
        let even = 2.0 * (middle - from).min(end - middle);
        let room = if even >= self.dp(AMPLE) { even } else { end - from };
        let w = room.min(self.dp(WIDEST));
        let x = (middle - w / 2.0).clamp(from, end - w);
        Rect { x, w, ..strip }
    }

    /// 음성 판에서 알약의 자리.
    pub(super) fn clip_afloat(&self, ring: Rect, moon: Rect, aside: f32) -> Rect {
        // 그림자가 들어갈 만큼은 남긴다.
        let top = self.dp(SHADE) - self.headroom();
        afloat(ring, moon, self.stage(), aside, top, self.shape.dp)
    }

    /// 화면 낭독기에 알리는 붙여넣기 버튼의 이름.
    pub(super) fn clip_name(&self) -> String {
        match self.previewed() {
            Some(Preview::Line(line)) => say::keyboard::paste_line(line),
            Some(Preview::Hidden) => say::keyboard::paste_hidden().to_owned(),
            None => say::keyboard::paste().to_owned(),
        }
    }

    /// 알약을 그린다. `backs`는 바탕과 눌린 바탕, `shade`는 그림자의 진하기다.
    pub(super) fn draw_clip(&self, canvas: &mut dyn Canvas, backs: [Color; 2], (fade, shade): (f32, f32), now: u64) {
        let (mut last, voice) = (self.clip.last.borrow_mut(), self.voice());
        if let Some(preview) = self.previewed().filter(|_| self.paste_shown()) {
            if last.as_ref().is_none_or(|(known, ..)| known != preview) {
                self.clip.count.set(self.clip.count.get().wrapping_add(1));
            }
            *last = Some((preview.clone(), self.paste_button(), voice));
        }
        let grown = self.clip.shown.get().at(now).clamp(0.0, 1.0);
        if grown <= 0.0 {
            // 다 사라졌으면 글을 지운다.
            *last = None;
            self.clip.room.set(None);
        }
        let Some((preview, whole, _)) = last.as_ref().filter(|(_, _, drawn)| *drawn == voice) else { return };
        let fade = fade * part(grown, 0.0, 0.5);
        let pressed = self.touched(Target::Paste, now);
        // 고리가 움직이면 접히는 동안에도 함께 간다.
        let whole = if voice { self.clip_of_ring() } else { whole.inset_by(0.0, self.dp(S1)) };
        // 글은 다 움직인 뒤의 폭에 맞춰 한 번만 줄인다. 움직이는 동안에는 드러난 만큼만 보인다.
        let settled = if voice { self.clip_settled() } else { whole.w };
        let whole = if voice { whole } else { self.clip_moved(whole, now) };
        // 고리나 버튼이 있는 쪽에서 펼쳐진다. 고리의 위에 있으면 양옆으로 펼쳐진다.
        let from = match () {
            () if voice => (self.leans() + 1.0) / 2.0,
            () => f32::from(self.clip.left.get()),
        };
        let w = mix(whole.h.min(whole.w), whole.w, grown);
        let mut rect = Rect { x: whole.x + (whole.w - w) * from, w, ..whole };
        if !voice && self.mic_above() {
            // 마이크 버튼이 비킨 만큼만 펼친다.
            let (mic, gap) = (self.mic_drawn(now), self.dp(S1));
            let (start, end) = match self.clip.left.get() {
                true => (rect.x.max(mic.x + mic.w - gap), rect.x + rect.w),
                false => (rect.x, (rect.x + rect.w).min(mic.x + gap)),
            };
            if end - start < rect.h {
                return;
            }
            rect = Rect { x: start, w: end - start, ..rect };
        }
        let rect = rect.scaled(mix(1.0, PRESSED_WIDE, pressed)).shifted(self.refusal(Target::Paste, now).1, 0.0);
        let place = if voice { "고리" } else { "위의 줄" };
        self.show(canvas, (Part::Clip, place), None, now, &mut |canvas| {
            for (grow, alpha) in super::draw::SHADOW.into_iter().filter(|_| shade > 0.0) {
                let shadow = rect.inset(-self.dp(grow));
                canvas.round_rect(shadow, shadow.h / 2.0, self.theme.shadow.fade(alpha * shade * fade));
            }
            canvas.round_rect(rect, rect.h / 2.0, backs[0].mix(backs[1], pressed).fade(fade));
        });
        if !voice && !self.suggested.is_empty() {
            // 치기 시작해 낱말의 제안이 나왔다. 글이 겹치지 않게 바탕만 접는다.
            return;
        }
        let y = rect.center().1;
        let narrow = settled < self.dp(TEXT + END) + self.sp(28.0);
        let x = if narrow { rect.center().0 } else { rect.x + self.dp(ICON) };
        let line = match preview {
            Preview::Line(line) => line,
            Preview::Hidden => HIDDEN,
        };
        let kind = self.label();
        let text = shorten(line, settled - self.dp(TEXT + END), &mut |text| canvas.width(text, kind));
        // 펼치는 동안에는 드러난 만큼만 보인다.
        let ink = self.theme.ink.fade(fade * part(grown, 0.3, 0.9));
        let room = Rect { x: rect.x + self.dp(TEXT), w: (rect.w - self.dp(TEXT + END / 2.0)).max(0.0), ..rect };
        let key = format!("{place} {} {} {} {narrow}", self.clip.count.get(), text.chars().count(), self.pictured);
        self.show(canvas, (Part::Clipped, &key), None, now, &mut |canvas| {
            if self.pictured {
                let (w, h) = (self.dp(18.0), self.dp(26.0));
                let shot = Rect::new(x - w / 2.0, y - h / 2.0, w, h);
                canvas.round_rect(shot.inset(-self.dp(1.0)), self.dp(5.0), self.theme.ink_3.fade(fade));
                canvas.picture(shot, self.dp(4.0), fade);
            } else {
                canvas.icon(Icon::Paste, (x, y), self.dp(ICON_S), self.theme.ink_2.fade(fade));
            }
            if !narrow {
                canvas.clipped(room, &mut |canvas| canvas.text(&text, (room.x, y), Align::Start, kind, ink));
            }
        });
    }

    /// 위의 줄에서 알약을 지금 그리는 자리.
    fn clip_moved(&self, to: Rect, now: u64) -> Rect {
        let mut at = self.clip.room.get().unwrap_or([to.x, to.w].map(Moving::rest));
        let narrows = to.w < at[1].at(now) - 1.0;
        for (value, to) in at.iter_mut().zip([to.x, to.w]) {
            // 줄어들 때는 그 자리에 나오는 버튼과 겹치지 않게 빨리 비켜 준다.
            if self.is_still() { value.jump(to) } else { value.go(to, if narrows { TOUCH } else { GLIDE }, now) }
        }
        self.clip.room.set(Some(at));
        Rect { x: at[0].at(now), w: at[1].at(now), ..to }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_ends_with_an_ellipsis_that_fits() {
        let mut width = |text: &str| text.chars().count() as f32;
        assert_eq!(shorten("짧은 글", 4.0, &mut width), "짧은 글");
        assert_eq!(shorten("내일 열 시에", 5.0, &mut width), "내일 열…");
        assert_eq!(shorten("내일 열 시에", 4.0, &mut width), "내일…");
        // 이어진 이모지의 도중에서 끊지 않는다.
        assert_eq!(shorten("👨\u{200d}👩\u{200d}👧 가족", 3.0, &mut width), "👨…");
        assert_eq!(shorten("가나다", 0.5, &mut width), "");
    }

    #[test]
    fn it_floats_beside_the_ring_and_inside_the_stage() {
        let stage = Rect::new(3.0, 0.0, 354.0, 281.0);
        for (center, aside) in [(180.0, 0.0), (357.0, 1.0), (3.0, -1.0), (270.0, 0.5), (90.0, -0.5)] {
            let ring = Rect::new(center - 109.0, -45.0, 218.0, 218.0);
            let moon = Rect::new(if aside > 0.0 { center - 126.0 } else { center + 88.0 }, -40.0, 38.0, 38.0);
            let pill = afloat(ring, moon, stage, aside, -110.0, 1.0);
            assert!(pill.x >= stage.x && pill.x + pill.w <= stage.x + stage.w && pill.w >= 180.0, "{aside}: {pill:?}");
            // 어디에서도 고리에 닿지 않는다.
            let ((cx, cy), round) = (ring.center(), pill.h / 2.0);
            let near = cx.clamp(pill.x + round, pill.x + pill.w - round);
            let apart = (near - cx).hypot(pill.center().1 - cy) - round - 109.0;
            assert!(apart >= 7.9, "{aside}: {apart}");
        }
        // 위에 자리가 없으면 아래에 둔다.
        let (ring, moon) = (Rect::new(71.0, -45.0, 218.0, 218.0), Rect::new(263.0, -40.0, 38.0, 38.0));
        assert_eq!(afloat(ring, moon, stage, 0.0, -110.0, 1.0).y, -93.0);
        assert_eq!(afloat(ring, moon, stage, 0.0, -50.0, 1.0).y, 181.0);
    }
}
