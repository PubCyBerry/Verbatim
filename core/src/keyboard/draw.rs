//! 음성 키보드의 화면을 그린다.
//!
//! 색과 간격은 `docs/standards/design.md`를 따른다. 움직이는 것은 자리와 크기와 투명도만 바꾼다.

use super::{
    Face,
    card::{Ink, window},
    fan::{PIECES, bulb},
    paint::{Align, Canvas, Color, Faded, Icon, Rect, Type},
    scene::{BOARD, Caption, ERASE, Enter, FIX, Inside, SPACE, SPEECH, SPEECH_END, Scene, Target, UNDO},
};
use crate::{
    catalog::LANGUAGES,
    keys::{self, Code, Key, Kind, Language, Layer, Shift, emoji},
    spring::{PRESSED, PRESSED_WIDE},
};

/// 파형의 막대 사이의 거리와 막대의 폭(dp).
const BAR_STEP: f32 = 6.0;
const BAR_WIDTH: f32 = 3.0;

/// 확정한 글을 언어 모델이 정리하는 동안 적는 글.
const ARRANGING: &str = "정리하는 중";

/// 띄운 것의 그림자. 조금씩 넓혀(dp) 겹쳐 그린다.
pub(super) const SHADOW: [(f32, f32); 5] = [(9.0, 0.012), (7.0, 0.016), (5.0, 0.022), (3.0, 0.03), (1.0, 0.05)];

/// 할 수 없는 일을 시킨 버튼의 그림에 남기는 진하기.
const DIM: f32 = 0.3;

/// 띄어쓰기를 미는 동안 두 언어의 이름이 떨어져 있는 거리(dp).
const APART: f32 = 72.0;

/// `from`에서 `to`까지를 0~1로 편 값.
pub(super) fn part(value: f32, from: f32, to: f32) -> f32 {
    ((value - from) / (to - from)).clamp(0.0, 1.0)
}

pub(super) fn mix(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

/// 글을 낱말 사이에서 나눈 두 줄. 첫 줄은 `room`에 들어가는 만큼 길다. 낱말 하나가 `room`보다 길면 나누지 않는다.
fn split_line<'a>(text: &'a str, room: f32, width: &mut dyn FnMut(&str) -> f32) -> (&'a str, &'a str) {
    let spaces = text.match_indices(' ').map(|(at, _)| at);
    let at = spaces.take_while(|&at| width(&text[..at]) <= room).last().unwrap_or(text.len());
    (&text[..at], text[at..].trim_start())
}

/// 두 줄에 다 들어가는 가장 큰 글자의 크기(sp)와 그 두 줄. 가장 작은 크기로도 길면 끝이 잘린다.
pub(super) fn two_lines<'a>(
    text: &'a str,
    room: f32,
    width: &mut dyn FnMut(&str, f32) -> f32,
) -> (f32, &'a str, &'a str) {
    // 10보다 작은 것은 좁은 화면에서 글자를 키웠을 때만 쓴다. 그때도 키우지 않은 11보다 크다.
    const SIZES: [f32; 5] = [12.0, 11.0, 10.0, 9.0, 8.5];
    let mut lines = (0.0, text, "");
    for size in SIZES {
        let (first, rest) = split_line(text, room, &mut |text| width(text, size));
        lines = (size, first, rest);
        if width(rest, size) <= room {
            break;
        }
    }
    lines
}

/// 자판과 음성 판이 서로 바뀔 때 이어서 보이는 키인지 여부.
fn stays(code: Code) -> bool {
    matches!(code, Code::Space | Code::Enter | Code::Layer(Layer::Symbols))
}

impl Scene {
    pub fn draw(&self, canvas: &mut dyn Canvas, now: u64) {
        self.sway(now);
        self.begin_arriving(now);
        let seen = self.seen(now);
        if seen >= 1.0 || self.lifted(now) <= 0.0 {
            return self.draw_all(canvas, now);
        }
        // 떠 있는 것은 한 덩어리로 점에서 커지고 점으로 줄어든다. 옆면에 붙어 있으면 옆면의 점이다.
        let center = self.fan().area().center();
        let (fade, scale) = (part(seen, 0.0, 0.4), mix(0.06, 1.0, seen));
        self.draw_all(&mut Faded { canvas, fade, scale, center }, now);
    }

    fn draw_all(&self, canvas: &mut dyn Canvas, now: u64) {
        let whole = Rect::new(0.0, 0.0, self.shape.width, self.height());
        // 고리를 띄우면 바탕이 없어 뒤의 앱이 보인다.
        let clear = self.lifted(now);
        canvas.round_rect(whole, 0.0, self.theme.canvas.fade(1.0 - clear));
        self.draw_strip(canvas, now);
        self.draw_board(canvas, now);
        self.draw_emojis(canvas, now);
        self.draw_card(canvas, now);
        self.draw_fix(canvas, now);
        self.draw_fan(canvas, now);
        self.draw_status(canvas, now);
        self.draw_bar(canvas, now);
        self.draw_languages(canvas, now);
        self.draw_previews(canvas, now);
        self.draw_popup(canvas, now);
        self.clip.see();
    }

    pub(super) fn label(&self) -> Type {
        Type { size: self.sp(14.0), medium: true }
    }

    fn caption(&self) -> Type {
        Type { size: self.sp(12.0), medium: true }
    }

    fn small(&self) -> Type {
        Type { medium: false, ..self.caption() }
    }

    // 위의 줄 ------------------------------------------------------------------

    fn draw_strip(&self, canvas: &mut dyn Canvas, now: u64) {
        if self.voice() {
            return self.draw_strip_leaving(canvas, now);
        }
        // 막대가 위의 줄에 올라와 있으면 나머지는 비켜 준다.
        let taken = self.inside(Inside::Wave, now).max(self.inside(Inside::Busy, now));
        let room = if self.docked() { 1.0 - part(taken, 0.0, 0.35) } else { 1.0 };
        if self.emojis_open() {
            self.draw_groups(canvas, room, now);
            return self.draw_emojis_button(canvas, room, now);
        }
        if self.mic_above() {
            let room = if self.docked() { room } else { room * (1.0 - self.shown.at(now)) };
            let room = room.max(self.offers.at(now).clamp(0.0, 1.0));
            for button in self.mic_twin().into_iter().chain([self.mic_drawn(now)]) {
                self.draw_mic(canvas, button, room, now);
            }
        }
        if let Some(caption) = self.fixing.as_ref().filter(|_| !self.docked()) {
            let x = self.mic_twin().map_or(self.strip().x, |twin| twin.x + twin.w);
            let strip = Rect { x, w: self.tail() - x, ..self.strip() }.inset(self.dp(2.0));
            return self.draw_caption(canvas, caption, strip, [self.theme.ink, self.theme.ink_2], now);
        }
        // 판이 바뀌면 새 판의 버튼이 뒤따라 나타난다.
        let room = if self.voices() { room * part(self.turn.at(now), 0.3, 1.0) } else { room };
        if self.opens_voice() {
            if !self.voices() {
                // 음성 판에서 누른 자국이 새 자리에 남지 않게 한다.
                self.draw_touch(canvas, self.first(), Target::Board, now);
            }
            // 옆으로 납작한 그림이라 다른 버튼보다 조금 크게 그려야 같은 크기로 보인다.
            let ink = self.theme.ink_2.fade(room * self.first_seen());
            canvas.icon(Icon::Voice, self.first().center(), self.dp(27.0), ink);
        }
        self.draw_emojis_button(canvas, room, now);
        if let Some(text) = self.notice_shown() {
            let left = self.lead() + self.dp(4.0);
            // 마이크 버튼에는 여백이 이미 있다.
            let side = if self.mic_above() { 0.0 } else { self.dp(8.0) };
            let room_for = Rect { x: left, w: self.tail() - side - left, ..self.strip() };
            let ink = if self.is_asking() { self.theme.ink } else { self.theme.ink_2 };
            if let Some(area) = self.ask_area() {
                self.draw_touch(canvas, area, Target::Ask, now);
            }
            return self.draw_lines(canvas, text, room_for, ink.fade(room));
        }
        self.draw_clip(canvas, [self.theme.fill, self.theme.press], (room, 0.0), now);
        if self.previewed().is_none() && (self.paste_shown() || self.refuses(Target::Paste)) {
            let (dim, aside) = self.refusal(Target::Paste, now);
            let seen = if self.paste_shown() { self.clip.button(now) } else { 1.0 };
            let seen = seen * self.slot_seen() * self.clip.vacated(now);
            let (room, button) = (room * mix(1.0, DIM, dim) * seen, self.paste_button());
            let button = Rect { x: button.x + aside, ..button };
            self.draw_touch(canvas, button, Target::Paste, now);
            let named = button.w > self.dp(44.0);
            let (x, y) = if named { (button.x + self.dp(20.0), button.center().1) } else { button.center() };
            let at = if self.pictured {
                // 세로로 긴 화면처럼 보이게 하고, 밝은 화면도 바탕과 구별되게 테두리를 두른다.
                let (w, h) = (self.dp(22.0), self.dp(32.0));
                let shot = Rect::new(x - w / 2.0, y - h / 2.0, w, h);
                canvas.round_rect(shot.inset(-self.dp(1.0)), self.dp(6.0), self.theme.ink_3.fade(room));
                canvas.picture(shot, self.dp(5.0));
                (x + self.dp(16.0), y)
            } else {
                canvas.icon(Icon::Paste, (x, y), self.dp(20.0), self.theme.ink_2.fade(room));
                (x + self.dp(16.0), y)
            };
            if named {
                canvas.text("붙여넣기", at, Align::Start, self.label(), self.theme.ink_2.fade(room));
            }
        }
        self.draw_suggestions(canvas, room, now);
        self.draw_arranging(canvas, room, now);
        if self.undo_shown() {
            let button = self.undo_button();
            self.draw_touch(canvas, button, Target::Undo, now);
            if button.w <= self.dp(44.0) {
                let ink = self.theme.ink_2.fade(room * self.slot_seen());
                return canvas.icon(Icon::Undo, button.center(), self.dp(22.0), ink);
            }
            let (x, y) = (button.x + self.dp(20.0), button.center().1);
            canvas.icon(Icon::Undo, (x, y), self.dp(20.0), self.theme.ink_2);
            let name = if self.reverts() { "되돌리기" } else { "지우기" };
            canvas.text(name, (x + self.dp(16.0), y), Align::Start, self.label(), self.theme.ink_2);
        }
    }

    /// 자판의 위의 줄에 있는 마이크 버튼.
    fn draw_mic(&self, canvas: &mut dyn Canvas, button: Rect, room: f32, now: u64) {
        let pressed = self.touched(Target::Mic, now);
        let (off, aside) = (self.muted.at(now).clamp(0.0, 1.0), self.refusal(Target::Mic, now).1);
        let pill = button.inset(self.dp(4.0)).scaled(mix(1.0, PRESSED_WIDE, pressed));
        let pill = Rect { x: pill.x + aside, ..pill };
        // 쓸 수 없으면 눌리는 버튼의 색을 잃고 사선이 그어진다.
        let back = self.theme.ink.mix(self.theme.fill, off);
        let ink = self.theme.on_ink.mix(self.theme.ink_3, off);
        canvas.round_rect(pill, pill.h / 2.0, back.fade(room));
        canvas.icon(Icon::Mic, pill.center(), self.dp(22.0), ink.fade(room));
        if off > 0.01 {
            let ((x, y), size) = (pill.center(), self.dp(22.0) * off);
            // 사선의 옆을 바탕색으로 비워 그림과 붙어 보이지 않게 한다.
            canvas.icon(Icon::Slash, (x + self.dp(1.7), y - self.dp(1.5)), size, back.fade(room));
            canvas.icon(Icon::Slash, (x, y), size, ink.fade(room));
        }
    }

    /// 음성 판을 여는 동안 흐려지는 위의 줄의 버튼과, 언어 목록이 열려 있을 때 위의 줄에 있는 언어의 이름.
    fn draw_strip_leaving(&self, canvas: &mut dyn Canvas, now: u64) {
        let gone = if self.voices() { 1.0 - part(self.turn.at(now), 0.0, 0.35) } else { 0.0 };
        if gone > 0.0 {
            let strip = self.strip();
            let ink = self.theme.ink_2.fade(gone);
            let seat = self.dp(22.0);
            canvas.icon(Icon::Voice, (strip.x + seat, strip.center().1), self.dp(27.0), ink);
        }
        let open = part(self.list.at(now), 0.3, 1.0);
        if open > 0.0 && self.picking() {
            self.draw_speech(canvas, open, now);
        }
    }

    /// 자판에서 정리가 늦어질 때 보이는 글. 되돌리기 버튼이 나올 자리에 둔다.
    fn draw_arranging(&self, canvas: &mut dyn Canvas, room: f32, now: u64) {
        let arranged = self.arranged.at(now).clamp(0.0, 1.0);
        if arranged <= 0.0 || self.undo_placed() || !self.suggested.is_empty() {
            return;
        }
        let (button, wide) = (self.undo_button(), canvas.width(ARRANGING, self.small()));
        if self.mic_centered() {
            let end = button.x + button.w - self.dp(12.0);
            if end - wide >= self.mic_button().x + self.mic_button().w {
                let ink = self.theme.ink_2.fade(arranged * room);
                canvas.text(ARRANGING, (end, button.center().1), Align::End, self.small(), ink);
            }
            return;
        }
        let x = button.x + self.dp(10.0);
        if x + wide <= self.tail() {
            let ink = self.theme.ink_2.fade(arranged * room);
            canvas.text(ARRANGING, (x, button.center().1), Align::Start, self.small(), ink);
        }
    }

    fn draw_emojis_button(&self, canvas: &mut dyn Canvas, room: f32, now: u64) {
        if !self.emojis_shown() {
            return;
        }
        let button = self.emojis_button();
        let icon = if self.emojis_open() { Icon::Keyboard } else { Icon::Smile };
        self.draw_touch(canvas, button, Target::Emojis, now);
        canvas.icon(icon, button.center(), self.dp(22.0), self.theme.ink_2.fade(room * self.first_seen()));
    }

    /// 글을 고치는 동안의 위의 줄. 고칠 글의 끝부분을 보여 주다가, 말하면 들은 지시를 보여 준다. 언어 모델에 맡기면 지난
    /// 시간을 함께 보여 준다.
    fn draw_caption(
        &self,
        canvas: &mut dyn Canvas,
        caption: &Caption,
        strip: Rect,
        [strong, faint]: [Color; 2],
        now: u64,
    ) {
        let mut room = Rect { x: strip.x + self.dp(10.0), w: strip.w - self.dp(20.0), ..strip };
        let (text, note, ink) = match caption {
            Caption::Said(text) => (text.clone(), None, strong),
            Caption::Target(text) => (text.split_whitespace().collect::<Vec<_>>().join(" "), None, faint),
            Caption::Thinking { said, since, opening } => {
                let passed = now.saturating_sub(*since) / 1000;
                let doing = if *opening { "모델 여는 중" } else { "생각하는 중" };
                (said.clone(), Some(format!("{doing} {passed}초")), faint)
            }
        };
        if let Some(note) = note {
            let at = (room.x + room.w, room.center().1);
            canvas.text(&note, at, Align::End, self.caption(), self.theme.ink_3);
            room.w -= canvas.width(&note, self.caption()) + self.dp(12.0);
        }
        let wide = canvas.width(&text, self.label()) > room.w;
        // 고칠 글과 지시는 끝부분이 중요하다.
        let (x, align) = if wide { (room.x + room.w, Align::End) } else { (room.x, Align::Start) };
        canvas.clipped(room, &mut |canvas| canvas.text(&text, (x, room.center().1), align, self.label(), ink));
    }

    /// 왼쪽에 맞춘 글. 한 줄에 다 들어가지 않으면 작은 글자로 두 줄에 나눠 적는다.
    fn draw_lines(&self, canvas: &mut dyn Canvas, text: &str, room: Rect, ink: Color) {
        let y = room.center().1;
        if canvas.width(text, self.label()) <= room.w {
            return canvas.text(text, (room.x, y), Align::Start, self.label(), ink);
        }
        let mut width = |text: &str, size: f32| canvas.width(text, Type { size: self.sp(size), ..self.caption() });
        let (size, first, rest) = two_lines(text, room.w, &mut width);
        let kind = Type { size: self.sp(size), ..self.caption() };
        let step = kind.size * 0.65;
        canvas.clipped(room, &mut |canvas| {
            canvas.text(first, (room.x, y - step), Align::Start, kind, ink);
            canvas.text(rest, (room.x, y + step), Align::Start, kind, ink);
        });
    }

    /// 언어 모델이 고친 글. 새로 넣은 말은 바탕을 칠하고, 뺀 말은 줄을 긋는다. 길면 바뀐 곳의 둘레만 보여 준다.
    fn draw_card(&self, canvas: &mut dyn Canvas, now: u64) {
        let Some(card) = self.card_shown() else { return };
        let theme = &self.theme;
        let fade = 1.0 - part(self.list.at(now), 0.0, 0.5);
        let area = self.card_area();
        let kind = Type { size: self.sp(15.0), medium: false };
        let (side, step) = (self.dp(14.0), kind.size * 1.45);
        // 무엇이 바뀌었는지는 까닭의 끝에 있으므로 잘리지 않게 두 줄까지 적는다.
        let wide = area.w - 2.0 * side;
        let note = card.note.as_deref().map(|note| {
            if canvas.width(note, self.caption()) <= wide {
                return (self.caption(), note, "");
            }
            let mut width = |text: &str, size: f32| canvas.width(text, Type { size: self.sp(size), ..self.caption() });
            let (size, first, rest) = two_lines(note, wide, &mut width);
            (Type { size: self.sp(size), ..self.caption() }, first, rest)
        });
        let foot = match note {
            None => 0.0,
            Some((.., "")) => self.dp(24.0),
            Some((kind, ..)) => self.dp(24.0) + kind.size * 1.3,
        };
        let room = Rect { x: area.x + side, w: area.w - 2.0 * side, h: area.h - foot, ..area };
        let lines = card.lines(room.w, &mut |text| canvas.width(text, kind));
        let lifted = self.lifted(now);
        let (area, room) = if lifted > 0.0 {
            self.fit_card(step * lines.len() as f32 + self.dp(20.0) + foot);
            let area = self.card_area();
            (area, Rect { y: area.y, h: area.h - foot, ..room })
        } else {
            (area, room)
        };
        let round = mix(self.radius(), self.dp(20.0), lifted);
        for (grow, alpha) in SHADOW.into_iter().filter(|_| lifted > 0.0) {
            let grow = self.dp(grow);
            canvas.round_rect(area.inset(-grow), round + grow, Color(0xff00_0000).fade(alpha * lifted * fade));
        }
        canvas.round_rect(area, round, theme.key.fade(fade));
        let count = (((room.h - self.dp(8.0)) / step) as usize).max(1);
        let shown = window(&lines, count);
        let top = room.center().1 - step * (shown.len() as f32 - 1.0) / 2.0;
        let row = |i: usize| top + step * i as f32;
        for (i, line) in lines[shown.clone()].iter().enumerate() {
            for piece in line {
                let x = room.x + piece.x;
                let wide = canvas.width(piece.text.trim_end(), kind);
                let ink = match piece.ink {
                    Ink::Gone => theme.ink_3,
                    _ => theme.ink,
                };
                if piece.ink == Ink::New {
                    let back = Rect::new(x - self.dp(1.5), row(i) - step * 0.44, wide + self.dp(3.0), step * 0.88);
                    canvas.round_rect(back, self.dp(4.0), theme.accent.fade(0.22 * fade));
                }
                canvas.text(&piece.text, (x, row(i)), Align::Start, kind, ink.fade(fade));
                if piece.ink == Ink::Gone {
                    let line = Rect::new(x, row(i), wide, self.dp(1.0));
                    canvas.round_rect(line, 0.0, theme.ink_3.fade(fade));
                }
            }
        }
        if let Some((kind, first, rest)) = note {
            let y = area.y + area.h - foot / 2.0 - self.dp(2.0);
            let gap = if rest.is_empty() { 0.0 } else { kind.size * 0.65 };
            let clip = Rect { x: room.x, w: room.w, ..area };
            canvas.clipped(clip, &mut |canvas| {
                for (text, y) in [(first, y - gap), (rest, y + gap)] {
                    canvas.text(text, (room.x, y), Align::Start, kind, theme.accent.fade(fade));
                }
            });
        }
        // 앞이나 뒤에 글이 더 있다.
        let more = [
            (shown.start > 0, 0, area.x + side / 2.0),
            (shown.end < lines.len(), shown.len() - 1, area.x + area.w - side / 2.0),
        ];
        for (_, i, x) in more.into_iter().filter(|(more, ..)| *more) {
            canvas.text("…", (x, row(i)), Align::Center, kind, theme.ink_3.fade(fade));
        }
    }

    /// 마이크 버튼을 둘러싼 버튼들. 자판에서 넘어올 때는 마이크 버튼에서 차례로 펼쳐진다.
    fn draw_fan(&self, canvas: &mut dyn Canvas, now: u64) {
        let leaving = !self.voice();
        if leaving && !self.voices() {
            return;
        }
        let (fan, theme) = (self.fan(), &self.theme);
        let turn = self.turn.at(now);
        let covered = 1.0 - part(self.list.at(now), 0.0, 0.5);
        let folded = self.folded.at(now).clamp(0.0, 1.0);
        // `late`만큼 늦게 나타난다.
        let come = |late: f32| {
            let come = match (leaving, self.voices()) {
                (true, _) => 1.0 - part(turn, 0.0, 0.35),
                (_, true) => part(turn, 0.05 + late, 0.6 + late),
                _ => 1.0,
            };
            come * covered
        };
        let shown = come(0.0);
        let (band, round, lifted) = (fan.band(folded, mix(0.88, 1.0, shown)), fan.round(), self.lifted(now));
        if lifted > 0.0 {
            // 뒤의 앱과 색이 비슷해도 떠 있는 것이 보이게 한다.
            for (grow, alpha) in SHADOW {
                for line in &band {
                    canvas.shape(line, round + self.dp(grow), Color(0xff00_0000).fade(alpha * lifted * shown));
                }
            }
        }
        // 뒤의 앱과 구별되게 떠 있는 동안에는 키의 색을 쓴다.
        let back = theme.fill.mix(theme.key, lifted);
        for line in &band {
            canvas.shape(line, round, back.fade(shown));
        }
        if self.voice() {
            let (fade, lifted) = (come(0.35) * (1.0 - folded), self.lifted(now));
            self.draw_clip(canvas, [theme.fill.mix(theme.key, lifted), theme.press], (fade, lifted), now);
            if self.refuses(Target::Paste) {
                self.draw_moon(canvas, fade, now);
            } else if self.clip.button(now) > 0.0 {
                self.draw_moon(canvas, fade * self.clip.button(now), now);
            }
        }
        let key = |code: Code| {
            let mut keys = self.keys.board().keys().iter().zip(&self.pressed).filter(|_| self.voice());
            keys.find(|(key, _)| key.code == code).map_or(0.0, |(_, value)| value.at(now))
        };
        for i in 0..PIECES {
            let hides = matches!(i, FIX | SPEECH | ERASE | SPACE) || i == UNDO && !self.undo_shown();
            let fade =
                come(0.08 + 0.05 * i as f32) * if hides { 1.0 - part(folded, 0.0, 0.45) } else { 1.0 } * fan.seen(i);
            if fade <= 0.0 {
                continue;
            }
            let pressed = match i {
                BOARD => self.touched(Target::Board, now),
                FIX => self.touched(Target::Fix, now),
                SPEECH => self.touched(Target::Speech, now),
                UNDO => self.touched(Target::Undo, now),
                ERASE => key(Code::Delete),
                SPACE => key(Code::Space),
                _ => key(Code::Enter).max(self.touched(Target::Discard, now)).max(self.touched(Target::Cease, now)),
            };
            if pressed > 0.0 {
                canvas.shape(&fan.part(i), round, theme.press.fade(pressed * fade));
            }
            let ((x, y), ink) = (fan.spot(i).center(), theme.ink);
            let (icon, target) = match i {
                BOARD => (Icon::Keyboard, None),
                FIX => (Icon::Fix, Some(Target::Fix)),
                SPEECH => {
                    let mark = self.speech_mark();
                    let kind = Type { size: self.sp(if mark.chars().count() > 1 { 13.0 } else { 17.0 }), medium: true };
                    canvas.text(&mark, (x, y), Align::Center, kind, ink.fade(fade));
                    continue;
                }
                UNDO => (Icon::Undo, Some(Target::Undo)),
                ERASE => (Icon::Delete, None),
                SPACE => (Icon::Space, None),
                _ => {
                    canvas.icon(self.enter_icon(), (x, y), self.dp(22.0), ink.fade(fade * (1.0 - folded)));
                    canvas.icon(Icon::Close, (x, y), self.dp(22.0), ink.fade(fade * folded));
                    continue;
                }
            };
            let (dim, aside) = target.map_or((0.0, 0.0), |target| self.refusal(target, now));
            let idle = match i {
                FIX => !self.fix_shown() && self.face == Face::Ready && self.fixing.is_none(),
                UNDO => !self.undo_shown(),
                _ => false,
            };
            let ink = ink.fade(fade * if idle { DIM } else { mix(1.0, DIM, dim) });
            let size = self.dp(if i == BOARD { 25.0 } else { 22.0 });
            // 띄어쓰기의 그림은 아래쪽에 있어 다른 그림과 가운데가 맞게 올린다.
            let y = if i == SPACE { y - self.dp(4.0) } else { y };
            canvas.icon(icon, (x + aside, y), size, ink);
        }
    }

    fn enter_icon(&self) -> Icon {
        match self.enter {
            Enter::Line => Icon::Enter,
            Enter::Go | Enter::Send => Icon::Go,
            Enter::Search => Icon::Search,
            Enter::Next => Icon::Next,
            Enter::Done => Icon::Check,
        }
    }

    /// 음성 판의 붙여넣기 버튼. 고리의 바깥에 있다.
    fn draw_moon(&self, canvas: &mut dyn Canvas, fade: f32, now: u64) {
        let theme = &self.theme;
        let pressed = self.touched(Target::Paste, now);
        let (dim, aside) = self.refusal(Target::Paste, now);
        let lifted = self.lifted(now);
        let grown = if self.refuses(Target::Paste) { 1.0 } else { mix(0.6, 1.0, self.clip.button(now)) };
        let rect = self.moon().scaled(grown * mix(1.0, PRESSED, pressed)).shifted(aside, 0.0);
        for (grow, alpha) in SHADOW.iter().filter(|_| lifted > 0.0) {
            let shadow = rect.inset(-self.dp(*grow));
            canvas.round_rect(shadow, shadow.h / 2.0, Color(0xff00_0000).fade(alpha * lifted * fade));
        }
        canvas.round_rect(rect, rect.h / 2.0, theme.fill.mix(theme.key, lifted).mix(theme.press, pressed).fade(fade));
        let (x, y) = rect.center();
        if self.pictured {
            let (w, h) = (self.dp(15.0), self.dp(22.0));
            let shot = Rect::new(x - w / 2.0, y - h / 2.0, w, h);
            canvas.round_rect(shot.inset(-self.dp(1.0)), self.dp(4.0), theme.ink_3.fade(fade));
            return canvas.picture(shot, self.dp(3.0));
        }
        canvas.icon(Icon::Paste, (x, y), self.dp(19.0), theme.ink.fade(fade * mix(1.0, DIM, dim)));
    }

    /// 고리에 적는, 말하는 언어의 짧은 이름.
    fn speech_mark(&self) -> String {
        let code = LANGUAGES.iter().find(|language| language.label == self.speech).and_then(|language| language.code);
        match code {
            None => "자동".to_owned(),
            Some("ko") => "한".to_owned(),
            Some("ja") => "日".to_owned(),
            Some("zh") => "中".to_owned(),
            Some(code) => code.to_uppercase(),
        }
    }

    /// 음성 판에서 알릴 글. 맨 아래의 줄에 적고, 고리를 띄웠으면 뒤의 앱과 겹쳐도 읽히게 알약에 담는다.
    fn draw_status(&self, canvas: &mut dyn Canvas, now: u64) {
        let come = if self.voices() { part(self.turn.at(now), 0.4, 1.0) } else { 1.0 };
        let fade = come * (1.0 - part(self.list.at(now), 0.0, 0.5));
        if !self.voice() || fade <= 0.0 {
            return;
        }
        let (theme, room, lifted) = (&self.theme, self.status_room(), self.lifted(now) > 0.5);
        let (strong, faint) = if lifted { (theme.on_pill, theme.on_pill_2) } else { (theme.ink, theme.ink_2) };
        let side = self.dp(14.0);
        let (text, ink) = if let Face::Listening { unheard: Some(why), .. } = self.face
            && !why.text().is_empty()
        {
            (why.text(), strong)
        } else if let Some(caption) = &self.fixing {
            if lifted {
                canvas.round_rect(room, room.h / 2.0, theme.pill.fade(fade));
            }
            return self.draw_caption(canvas, caption, room, [strong, faint], now);
        } else if let Some(notice) = self.notice_shown() {
            (notice, if self.is_asking() { strong } else { faint })
        } else if let Face::Blocked { reason, .. } = self.face {
            (reason, faint)
        } else if let Some(fixed) = self.fixed().filter(|_| self.card_shown().is_none()) {
            (fixed, strong)
        } else {
            let arranged = self.arranged.at(now).clamp(0.0, 1.0);
            if arranged <= 0.0 {
                return;
            }
            (ARRANGING, faint.fade(arranged))
        };
        let wide = canvas.width(text, self.label());
        let fits = wide <= room.w - 2.0 * side;
        // 알약은 글만큼만 넓고, 고리의 쪽에 붙는다.
        let pill = match lifted && fits {
            true => {
                let w = wide + 2.0 * side;
                let x = match self.leaning() {
                    lean if lean < -0.5 => room.x,
                    lean if lean > 0.5 => room.x + room.w - w,
                    _ => room.center().0 - w / 2.0,
                };
                Rect { x, w, ..room }
            }
            false => room,
        };
        let asked = self.touched(Target::Ask, now);
        if lifted {
            let back = theme.pill.mix(theme.pill_fill, asked);
            canvas.round_rect(pill, pill.h / 2.0, back.fade(fade * (ink.0 >> 24) as f32 / 255.0));
        } else if asked > 0.0 {
            canvas.round_rect(pill, pill.h / 2.0, theme.press.fade(asked));
        }
        if fits {
            canvas.text(text, pill.center(), Align::Center, self.label(), ink.fade(fade));
        } else {
            let inner = Rect { x: pill.x + side, w: pill.w - 2.0 * side, ..pill };
            self.draw_lines(canvas, text, inner, ink.fade(fade));
        }
    }

    /// 자판과 음성 판이 서로 바뀌는 중인지 여부. 글자 판끼리 바뀔 때는 위의 줄이 그대로다.
    fn voices(&self) -> bool {
        self.was.as_ref().is_some_and(|was| (was.layer == Layer::Voice) != self.voice())
    }

    /// 자판의 위의 줄에 있는 고치기 버튼.
    fn draw_fix(&self, canvas: &mut dyn Canvas, now: u64) {
        if self.voice() || !self.fix_shown() {
            return;
        }
        let (button, (dim, aside)) = (self.fix_button(), self.refusal(Target::Fix, now));
        self.draw_touch(canvas, button, Target::Fix, now);
        let (x, y) = button.center();
        let come = if self.voices() { part(self.turn.at(now), 0.3, 1.0) } else { 1.0 };
        let ink = self.theme.ink_2.fade(come * mix(1.0, DIM, dim) * self.slot_seen() * self.clip.vacated(now));
        canvas.icon(Icon::Fix, (x + aside, y), self.dp(22.0), ink);
    }

    /// 누른 자리를 나타내는 면.
    fn draw_touch(&self, canvas: &mut dyn Canvas, rect: Rect, target: Target, now: u64) {
        let pressed = self.touched(target, now);
        if pressed > 0.0 {
            let rect = rect.inset(self.dp(4.0));
            canvas.round_rect(rect, rect.h / 2.0, self.theme.press.fade(pressed));
        }
    }

    fn draw_speech(&self, canvas: &mut dyn Canvas, room: f32, now: u64) {
        let button = self.speech_button();
        self.draw_touch(canvas, button, Target::Speech, now);
        let (y, size) = (button.center().1, self.dp(18.0));
        let end = button.x + button.w;
        canvas.icon(Icon::Down, (end - self.dp(20.0), y), size, self.theme.ink_2.fade(room));
        let at = (end - self.dp(SPEECH_END), y);
        canvas.text(self.speech, at, Align::End, self.label(), self.theme.ink.fade(room));
    }

    fn draw_suggestions(&self, canvas: &mut dyn Canvas, room: f32, now: u64) {
        if !self.suggestions_shown() {
            return;
        }
        for (i, word) in self.suggested.iter().enumerate() {
            let rect = self.suggestion(i);
            self.draw_touch(canvas, rect, Target::Suggestion(i), now);
            if i > 0 {
                let line = Rect::new(rect.x, rect.y + rect.h * 0.32, self.dp(1.0), rect.h * 0.36);
                canvas.round_rect(line, 0.0, self.theme.ink_3.fade(0.35 * room));
            }
            let kind = Type { size: self.sp(16.0), medium: i == 0 };
            let ink = if i == 0 { self.theme.ink } else { self.theme.ink_2 };
            let wide = canvas.width(word, kind);
            // 긴 낱말은 줄이지 않고 끝을 자른다. 앞부분으로 알아볼 수 있다.
            let inner = rect.inset(self.dp(6.0));
            let (align, x) = if wide > inner.w { (Align::Start, inner.x) } else { (Align::Center, rect.center().0) };
            canvas.clipped(inner, &mut |canvas| {
                canvas.text(word, (x, rect.center().1), align, kind, ink.fade(room));
            });
        }
    }

    fn draw_groups(&self, canvas: &mut dyn Canvas, room: f32, now: u64) {
        let current = self.current_group(now);
        for i in 0..=emoji::GROUPS.len() {
            let rect = self.group(i);
            self.draw_touch(canvas, rect, Target::Group(i), now);
            let shown = if i == current { 1.0 } else { 0.55 } * room;
            if i == 0 {
                canvas.icon(Icon::Recent, rect.center(), self.dp(20.0), self.theme.ink.fade(shown));
            } else if let Some(first) = emoji::GROUPS[i - 1].list.first() {
                let kind = Type { size: self.dp(18.0), medium: false };
                canvas.text(first, rect.center(), Align::Center, kind, self.theme.ink.fade(shown));
            }
            if i == current {
                let (x, w) = (rect.center().0, self.dp(16.0));
                let line = Rect::new(x - w / 2.0, rect.y + rect.h - self.dp(4.0), w, self.dp(2.0));
                canvas.round_rect(line, self.dp(1.0), self.theme.ink.fade(room));
            }
        }
    }

    // 판 ----------------------------------------------------------------------

    fn draw_board(&self, canvas: &mut dyn Canvas, now: u64) {
        // 언어 목록이 덮으면 판은 보이지 않는다.
        let shown = 1.0 - part(self.list.at(now), 0.0, 0.5);
        if shown <= 0.0 {
            return;
        }
        let steer = 1.0 - 0.75 * self.steer.at(now);
        let turn = self.turn.at(now).clamp(0.0, 1.0);
        let was = self.was.as_ref().filter(|_| turn < 1.0);
        if let Some(was) = was.filter(|_| !self.voices()) {
            return self.draw_letters_turning(canvas, was, turn, shown, now);
        }
        if let Some(was) = was {
            // 없어지는 키가 먼저 비켜 준다.
            let gone = 1.0 - part(turn, 0.0, 0.4);
            for key in was.keys().iter().filter(|_| was.layer != Layer::Voice) {
                let cap = self.sunk(self.cap_of(was, key.rect), was.layer, gone);
                self.draw_key(canvas, key, cap, 0.0, [shown * gone; 2], now);
            }
        }
        if self.voice() {
            return;
        }
        for (key, pressed) in self.keys.board().keys().iter().zip(&self.pressed) {
            let mut cap = self.cap(key.rect);
            let mut shown = shown;
            if let Some(was) = was {
                match was.find(key.code).filter(|_| stays(key.code) && was.layer != Layer::Voice) {
                    // 두 판에 모두 있는 키는 제자리에서 폭만 바뀐다.
                    Some(old) => {
                        let old = self.cap_of(was, old.rect);
                        let (left, right) = (mix(old.x, cap.x, turn), mix(old.x + old.w, cap.x + cap.w, turn));
                        cap = Rect { x: left, w: right - left, ..cap };
                    }
                    None => {
                        // 아래의 줄부터 차례로 나온다.
                        let start = 0.15 + 0.3 * (1.0 - key.rect.y);
                        let come = part(turn, start, start + 0.5);
                        cap = self.sunk(cap, self.keys.board().layer, come);
                        shown *= come;
                    }
                }
            }
            self.draw_key(canvas, key, cap, pressed.at(now), [shown; 2], now);
            if steer < 1.0 && key.code != Code::Space {
                canvas.round_rect(cap, self.radius(), self.theme.canvas.fade(1.0 - steer));
            }
        }
    }

    /// 글자 판과 기호 판, 한글과 영문이 바뀌는 동안의 판. 키의 바탕이 옅어지면 깜박이는 것으로 보이므로, 바탕은 그대로 두고 자리만 이어 옮기며
    /// 글자만 바꾼다.
    fn draw_letters_turning(&self, canvas: &mut dyn Canvas, was: &keys::Board, turn: f32, shown: f32, now: u64) {
        let same = |a: &Key, b: &Key| a.code == b.code && a.rect == b.rect;
        let keys = self.keys.board().keys();
        // 같은 줄에서 차례가 같던 키의 자리에서 온다. 줄의 키가 줄면 여럿이 하나로 이어져, 바뀌는 동안에도 빈 곳이 없다.
        let row = |board: &keys::Board, y: f32| {
            let keys = board.keys().iter().filter(|key| (key.rect.y - y).abs() < 0.01);
            let mut row: Vec<Rect> = keys.map(|key| self.cap_of(board, key.rect)).collect();
            row.sort_by(|a, b| a.x.total_cmp(&b.x));
            row
        };
        let origin = |key: &Key, cap: Rect| {
            let (new, old) = (row(self.keys.board(), key.rect.y), row(was, key.rect.y));
            let at = new.iter().position(|other| *other == cap)?;
            let first = at * old.len() / new.len();
            let last = ((at + 1) * old.len() / new.len()).max(first + 1) - 1;
            let (left, right) = (old.get(first)?, old.get(last)?);
            Some(Rect { w: right.x + right.w - left.x, ..*left })
        };
        let come = part(turn, 0.3, 1.0);
        let mut faces = Vec::with_capacity(keys.len());
        for (key, pressed) in keys.iter().zip(&self.pressed) {
            let cap = self.cap(key.rect);
            let from = origin(key, cap).unwrap_or(cap);
            let now_at = |a: f32, b: f32| mix(a, b, turn);
            let cap = Rect {
                x: now_at(from.x, cap.x),
                y: now_at(from.y, cap.y),
                w: now_at(from.w, cap.w),
                h: now_at(from.h, cap.h),
            };
            let stays = was.keys().iter().any(|old| same(old, key));
            self.draw_key(canvas, key, cap, pressed.at(now), [shown, if stays { shown } else { 0.0 }], now);
            faces.extend((!stays).then_some((key, cap)));
        }
        let gone = 1.0 - part(turn, 0.0, 0.5);
        for old in was.keys().iter().filter(|old| gone > 0.0 && !keys.iter().any(|key| same(old, key))) {
            self.draw_key(canvas, old, self.cap_of(was, old.rect), 0.0, [0.0, shown * gone], now);
        }
        for (key, cap) in faces {
            self.draw_key(canvas, key, cap, 0.0, [0.0, shown * come], now);
        }
    }

    /// 나타나거나 사라지는 자판의 키는 조금 아래에 있다. 음성 판의 키는 제자리에 있다.
    fn sunk(&self, cap: Rect, layer: Layer, shown: f32) -> Rect {
        let down = if layer == Layer::Voice { 0.0 } else { self.dp(12.0) * (1.0 - shown) };
        Rect { y: cap.y + down, ..cap }
    }

    fn radius(&self) -> f32 {
        self.dp(12.0)
    }

    /// 키 하나. `whole`은 바탕의, `fade`는 글자의 진하기다.
    fn draw_key(&self, canvas: &mut dyn Canvas, key: &Key, cap: Rect, pressed: f32, [whole, fade]: [f32; 2], now: u64) {
        let theme = &self.theme;
        let wide = cap.w > self.dp(120.0);
        let room = cap.w - self.dp(4.0);
        let cap = cap.scaled(mix(1.0, if wide { PRESSED_WIDE } else { PRESSED }, pressed));
        let (shift, layer) = (self.keys.shift(), self.keys.board().layer);
        let (back, ink) = match key.code {
            Code::Enter if self.enter != Enter::Line => (theme.ink, theme.on_ink),
            Code::Char(_) | Code::Stroke(_) | Code::Space | Code::Domain => (theme.key, theme.ink),
            Code::Shift if shift != Shift::Off => (theme.key, theme.ink),
            _ => (theme.fill, theme.ink),
        };
        let press = if back == theme.ink { theme.ink_2 } else { theme.press };
        canvas.round_rect(cap, self.radius(), back.mix(press, pressed).fade(whole));

        let (center, ink) = (cap.center(), ink.fade(fade));
        let mut icon = |icon: Icon| canvas.icon(icon, center, self.dp(24.0), ink);
        match key.code {
            Code::Delete => return icon(Icon::Delete),
            Code::Voice => return icon(Icon::Mic),
            Code::Shift if shift == Shift::Locked => return icon(Icon::ShiftLock),
            Code::Shift => return icon(Icon::Shift),
            Code::Enter => return icon(self.enter_icon()),
            Code::Left => return icon(Icon::Left),
            Code::Right => return icon(Icon::Right),
            Code::Space => return self.draw_languages_of_space(canvas, cap, fade, now),
            _ => {}
        }
        let mut letter = [0; 4];
        let group: keys::Text;
        let (text, size): (&str, f32) = match key.code {
            Code::Char(c) => (self.keys.face(key).unwrap_or(c).encode_utf8(&mut letter), 21.0),
            Code::Stroke(c) => {
                group = keys::group(c).iter().copied().take(2).collect();
                (&*group, 21.0)
            }
            // 보내기 키의 화살표와 헷갈리지 않게 글로 적는다.
            Code::Skip => ("다음", 13.0),
            Code::Layer(Layer::Symbols) if layer == Layer::More => ("2/2", 15.0),
            Code::Layer(Layer::Symbols) => ("!#1", 15.0),
            Code::Layer(Layer::More) => ("1/2", 15.0),
            Code::Domain => (".com", 14.0),
            Code::Layer(Layer::Pad) => ("123", 15.0),
            Code::Letters if self.keys.language() == Language::Latin => ("ABC", 15.0),
            Code::Letters => ("가", 17.0),
            Code::Language => ("한/영", 11.0),
            _ => return,
        };
        let mut kind = Type { size: self.sp(size), medium: size < 20.0 };
        if text.chars().nth(1).is_some() {
            // 좁은 화면에서 글자를 키우면 여러 글자를 적는 키는 폭이 모자란다.
            kind.size *= (room / canvas.width(text, kind)).min(1.0);
        }
        // 음성 판의 키는 넓어서 길게 누를 수 있다는 표시가 글자와 떨어져 보인다.
        let hint = key
            .hold
            .first()
            .filter(|_| matches!(key.code, Code::Char(_) | Code::Stroke(_)) && !self.flat() && layer != Layer::Voice);
        let drop = if hint.is_some() { self.dp(3.0) } else { 0.0 };
        canvas.text(text, (center.0, center.1 + drop), Align::Center, kind, ink);
        if let Some(hint) = hint {
            let at = (cap.x + cap.w - self.dp(4.0), cap.y + self.dp(8.0));
            let kind = Type { size: self.dp(9.0), medium: false };
            canvas.text(hint, at, Align::End, kind, theme.ink_3.fade(fade));
        }
    }

    /// 띄어쓰기에 적는 언어의 이름. 옆으로 미는 동안에는 손가락을 따라가고, 반대쪽에서 다음 언어의 이름이 들어온다.
    fn draw_languages_of_space(&self, canvas: &mut dyn Canvas, cap: Rect, fade: f32, now: u64) {
        let (center, kind) = (cap.center(), Type { size: self.sp(13.0), medium: true });
        let language = self.keys.language();
        let other = if language == Language::Hangul { Language::Latin } else { Language::Hangul };
        let name = |canvas: &mut dyn Canvas, language, away: f32| {
            // 가운데에서 벗어난 이름은 진하게 보여 움직이는 것을 알아보게 한다.
            let ink = self.theme.ink_3.mix(self.theme.ink, part(away.abs(), 0.0, 0.4)).fade(fade * (1.0 - away.abs()));
            let at = (center.0 + away * self.dp(APART), center.1);
            canvas.text(language_name(language), at, Align::Center, kind, ink);
        };
        let away = self.swipe.at(now).clamp(-1.0, 1.0);
        if self.still || away == 0.0 {
            return name(canvas, if self.switches { other } else { language }, 0.0);
        }
        canvas.clipped(cap, &mut |canvas| {
            name(canvas, language, away);
            name(canvas, other, away - away.signum());
        });
    }

    fn draw_emojis(&self, canvas: &mut dyn Canvas, now: u64) {
        if !self.emojis_open() {
            return;
        }
        canvas.clipped(self.emoji_area(), &mut |canvas| {
            for (i, rect) in self.emojis(now) {
                let pressed = self.touched(Target::Emoji(i), now);
                if pressed > 0.0 {
                    let rect = rect.inset(self.dp(2.0));
                    canvas.round_rect(rect, self.radius(), self.theme.press.fade(pressed));
                }
                let kind = Type { size: self.dp(26.0), medium: false };
                canvas.text(self.emoji(i), rect.center(), Align::Center, kind, self.theme.ink);
            }
        });
    }

    // 막대 --------------------------------------------------------------------

    fn draw_bar(&self, canvas: &mut dyn Canvas, now: u64) {
        let shown = self.shown.at(now) * (1.0 - part(self.list.at(now), 0.0, 0.5));
        if shown <= 0.01 {
            return;
        }
        let theme = &self.theme;
        let pressed = [Target::Mic, Target::Done, Target::Cease].map(|target| self.touched(target, now));
        let pressed = if self.voice() { pressed.into_iter().fold(0.0, f32::max) } else { pressed[0].max(pressed[2]) };
        let grown = 1.0 + 0.06 * self.pulse.at(now);
        let bar = self.bar(now).scaled(grown * mix(1.0, PRESSED, pressed));
        let (ready, live) = (self.ready.at(now).clamp(0.0, 1.0), self.live.at(now).clamp(0.0, 1.0));
        let back = theme.fill.mix(theme.ink, ready + live);
        // 음성 판에서 옆면에 닿으면 닿은 만큼만 눌린다.
        let side = self.fan().pressed() * self.roomy.at(now).clamp(0.0, 1.0);
        let lifted = self.lifted(now);
        if side.abs() < 0.001 {
            let round = bar.h.min(bar.w) / 2.0;
            for (grow, alpha) in SHADOW.into_iter().filter(|_| lifted > 0.0) {
                let grow = self.dp(grow);
                canvas.round_rect(bar.inset(-grow), round + grow, Color(0xff00_0000).fade(alpha * lifted * shown));
            }
            canvas.round_rect(bar, round, back.fade(shown));
        } else {
            let outline = bulb(bar, side, self.dp(10.0));
            for (grow, alpha) in SHADOW.into_iter().filter(|_| lifted > 0.0) {
                canvas.shape(&outline, self.dp(grow), Color(0xff00_0000).fade(alpha * lifted * shown));
            }
            canvas.shape(&outline, 0.0, back.fade(shown));
        }

        let (x, y) = bar.center();
        // 막대가 작으면 안의 것도 함께 작아진다.
        let scale = (bar.h / self.dp(100.0)).min(1.0);
        let mic = self.inside(Inside::Mic, now) * shown;
        let off = self.muted.at(now).clamp(0.0, 1.0);
        let ink = theme.on_ink.mix(theme.ink_3, off).fade(mic);
        let aside = self.refusal(Target::Mic, now).1;
        let size = self.dp(38.0) * mix(0.7, 1.0, mic) * scale.max(22.0 / 38.0);
        canvas.icon(Icon::Mic, (x + aside, y), size, ink);
        if off > 0.01 && mic > 0.01 {
            canvas.icon(Icon::Slash, (x + aside, y), size * off, ink);
        }

        let busy = self.inside(Inside::Busy, now) * shown;
        if busy > 0.0 {
            self.draw_busy(canvas, (x, y), busy);
            if self.thinks() && !self.voice() {
                // 자판에서는 듣는 동안의 버리기와 같은 자리에서 멈춘다.
                let stop = self.first();
                self.draw_touch(canvas, stop, Target::Cease, now);
                canvas.icon(Icon::Close, stop.center(), self.dp(22.0), theme.ink_2.fade(busy));
            }
        }
        let wave = part(self.inside(Inside::Wave, now), 0.35, 1.0) * shown;
        if wave > 0.0 {
            if self.voice() {
                canvas.icon(Icon::Check, (x, y), size.max(self.dp(36.0) * scale), theme.on_ink.fade(wave));
                self.draw_side_wave(canvas, bar, wave, now);
            } else {
                self.draw_strip_wave(canvas, bar, wave, now);
            }
        }
    }

    /// 음성 판에서 듣는 동안의 파형. 마이크 버튼의 옆으로 흘러가며 옅어진다. 떠 있으면 알약에 담는다.
    fn draw_side_wave(&self, canvas: &mut dyn Canvas, bar: Rect, fade: f32, now: u64) {
        let (theme, board) = (&self.theme, self.board());
        let lifted = self.lifted(now);
        let y = bar.center().1;
        let (step, width, gap) = (self.dp(BAR_STEP), self.dp(BAR_WIDTH), self.dp(16.0));
        let end = self.dp(10.0);
        // 빈 쪽으로만 흐른다. 가운데에 있으면 오른쪽이다.
        let (side, mut from, mut to) = match self.leaning() > 0.5 {
            true => (-1.0, bar.x - gap, board.x + end),
            false => (1.0, bar.x + bar.w + gap, board.x + board.w - end),
        };
        let mut tall = (bar.h * 0.44).min(self.dp(46.0));
        if lifted > 0.0 {
            let pill = self.wave_pill();
            canvas.round_rect(pill, pill.h / 2.0, theme.pill.fade(fade * lifted));
            tall = tall.min(pill.h * 0.6);
            let ends = (pill.x + self.dp(18.0), pill.x + pill.w - self.dp(18.0));
            (from, to) = if side < 0.0 { (ends.1, ends.0) } else { ends };
        }
        let room = (to - from) * side;
        if room < 4.0 * step {
            return;
        }
        for (behind, height, voice) in self.wave.bars() {
            let away = behind.max(0.0) * step;
            if away > room {
                break;
            }
            let h = (tall * height).max(width);
            let ink = if voice { theme.on_pill } else { theme.on_pill_2 };
            let ink = if lifted > 0.0 {
                ink
            } else if voice {
                theme.ink
            } else {
                theme.ink_3
            };
            let faint = 1.0 - part(away, room * 0.3, room);
            let bar = Rect::new(from + side * away - width / 2.0, y - h / 2.0, width, h);
            canvas.round_rect(bar, width, ink.fade(fade * faint));
        }
    }

    /// 전사를 기다리는 점 세 개.
    fn draw_busy(&self, canvas: &mut dyn Canvas, (x, y): (f32, f32), fade: f32) {
        const STEPS: u32 = 8;
        for i in 0..3 {
            let phase = ((self.busy + STEPS - 2 * i) % STEPS) as f32 / STEPS as f32;
            let lit = 1.0 - (phase * 2.0 - 1.0).abs();
            let size = self.dp(mix(6.0, 8.0, lit));
            let x = x + (i as f32 - 1.0) * self.dp(14.0);
            let dot = Rect::new(x - size / 2.0, y - size / 2.0, size, size);
            canvas.round_rect(dot, size, self.theme.ink.fade(fade * mix(0.3, 1.0, lit)));
        }
    }

    /// 자판에서 듣는 동안의 막대. 마이크 버튼이 옆으로 늘어난 것이고, 버리기와 완료는 위의 줄의 다른 버튼과 자리와 모양이 같다. 말로 고치는
    /// 중이면 들은 지시를 보여 준다.
    fn draw_strip_wave(&self, canvas: &mut dyn Canvas, bar: Rect, fade: f32, now: u64) {
        let theme = &self.theme;
        let [discard, done] = self.end_zones();
        let ends = self.mic_twin().into_iter().chain([done]).map(|rect| (rect, Icon::Check, Target::Done, theme.ink));
        for (rect, icon, target, ink) in ends.chain([(discard, Icon::Close, Target::Discard, theme.ink_2)]) {
            self.draw_touch(canvas, rect, target, now);
            canvas.icon(icon, rect.center(), self.dp(22.0), ink.fade(fade));
        }
        let room = Rect { x: bar.x + self.dp(18.0), w: bar.w - self.dp(36.0), ..bar };
        let (y, ink) = (bar.center().1, theme.on_ink.fade(fade));
        let words = match (&self.face, &self.fixing) {
            (Face::Listening { unheard: Some(why), .. }, _) if !why.text().is_empty() => Some((why.text(), false)),
            (_, Some(Caption::Said(said))) if !said.is_empty() => Some((said.as_str(), true)),
            _ => None,
        };
        if let Some((words, latest)) = words {
            // 지시는 방금 들은 끝부분이 중요하다.
            if latest && canvas.width(words, self.label()) > room.w {
                let at = (room.x + room.w, y);
                return canvas.clipped(room, &mut |canvas| canvas.text(words, at, Align::End, self.label(), ink));
            }
            if latest {
                return canvas.text(words, bar.center(), Align::Center, self.label(), ink);
            }
            return self.draw_lines(canvas, words, room, ink);
        }
        let (step, width, tall) = (self.dp(BAR_STEP), self.dp(BAR_WIDTH), bar.h * 0.5);
        for (behind, height, voice) in self.wave.bars() {
            let x = room.x + room.w - width - behind.max(0.0) * step;
            if x < room.x {
                break;
            }
            let edge = part(x - room.x, 0.0, room.w * 0.25);
            let h = (tall * height).max(width);
            let ink = theme.on_ink.fade(fade * edge * if voice { 1.0 } else { 0.4 });
            canvas.round_rect(Rect::new(x, y - h / 2.0, width, h), width, ink);
        }
    }

    // 판 위에 뜨는 것 -----------------------------------------------------------

    fn draw_languages(&self, canvas: &mut dyn Canvas, now: u64) {
        let open = self.list.at(now);
        if open <= 0.01 {
            return;
        }
        let fade = part(open, 0.3, 1.0);
        for (i, language) in LANGUAGES.iter().enumerate() {
            let cell = self.language(i).inset(self.dp(2.5));
            let pressed = self.touched(Target::Language(i), now);
            let chosen = language.label == self.speech;
            let (back, ink) =
                if chosen { (self.theme.ink, self.theme.on_ink) } else { (self.theme.key, self.theme.ink) };
            let cell = cell.scaled(mix(0.96, 1.0, fade) * mix(1.0, PRESSED, pressed));
            canvas.round_rect(cell, self.radius(), back.mix(self.theme.press, pressed).fade(fade));
            canvas.text(language.label, cell.center(), Align::Center, self.label(), ink.fade(fade));
        }
    }

    /// 손가락에 가려진 글자를 키의 위에 크게 보여 준다. 비밀번호는 보여 주지 않는다.
    fn draw_previews(&self, canvas: &mut dyn Canvas, now: u64) {
        if self.voice() || matches!(self.kind, Kind::Password | Kind::Pin) || self.keys.popup().is_some() {
            return;
        }
        for (key, value) in self.keys.board().keys().iter().zip(&self.pressed) {
            let Code::Char(c) = key.code else { continue };
            let pressed = value.at(now);
            if value.target() == 0.0 && pressed < 0.05 {
                continue;
            }
            let shown = part(pressed, 0.0, 0.7);
            let cap = self.cap(key.rect);
            let (w, h) = (cap.w.max(self.dp(44.0)), self.dp(if self.low() { 40.0 } else { 50.0 }));
            let x = (cap.center().0 - w / 2.0).clamp(self.dp(2.0), self.shape.width - self.dp(2.0) - w);
            let bubble = Rect::new(x, (cap.y - h - self.dp(4.0)).max(0.0), w, h).scaled(mix(0.9, 1.0, shown));
            self.float(canvas, bubble, shown);
            let mut letter = [0; 4];
            let text = self.keys.face(key).unwrap_or(c).encode_utf8(&mut letter);
            let kind = Type { size: self.sp(28.0), medium: false };
            canvas.text(text, bubble.center(), Align::Center, kind, self.theme.ink.fade(shown));
        }
    }

    /// 판 위에 떠 있는 면. 그림자는 조금씩 큰 면을 겹쳐 그린다.
    fn float(&self, canvas: &mut dyn Canvas, rect: Rect, fade: f32) {
        let radius = self.dp(14.0);
        for (grow, alpha) in [(3.0, 0.04), (2.0, 0.05), (1.0, 0.07)] {
            let shadow = rect.inset(-self.dp(grow)).shifted(0.0, self.dp(1.5));
            canvas.round_rect(shadow, radius + self.dp(grow), Color(0xff00_0000).fade(alpha * fade));
        }
        canvas.round_rect(rect, radius, self.theme.key.fade(fade));
    }

    /// 길게 눌러 고르는 글.
    fn draw_popup(&self, canvas: &mut dyn Canvas, now: u64) {
        let Some(popup) = self.keys.popup() else { return };
        let grown = self.popup.at(now);
        let fade = part(grown, 0.0, 0.8);
        let count = popup.texts.len() as f32;
        let first = self.place(popup.first);
        let step = popup.step * self.board().w;
        let left = first.x + (step * (count - 1.0)).min(0.0);
        let row = Rect::new(left, first.y.max(self.dp(2.0)), first.w + step.abs() * (count - 1.0), first.h);
        let row = row.scaled(mix(0.92, 1.0, grown));
        self.float(canvas, row.inset(-self.dp(2.0)), fade);
        for (i, text) in popup.texts.iter().enumerate() {
            let cell = Rect { x: first.x + step * i as f32, y: row.y, ..first };
            let chosen = i == popup.chosen;
            if chosen {
                canvas.round_rect(cell.inset(self.dp(2.0)), self.radius(), self.theme.ink.fade(fade));
            }
            let ink = if chosen { self.theme.on_ink } else { self.theme.ink };
            let mut letters = text.chars();
            let mut buffer = [0; 4];
            let text = match (letters.next(), letters.next()) {
                // shift가 켜져 있으면 대문자나 쌍자음이 적힌다.
                (Some(c), None) => {
                    let key = Key { code: Code::Char(c), ..popup.key };
                    &*self.keys.face(&key).unwrap_or(c).encode_utf8(&mut buffer)
                }
                _ => text,
            };
            // 주소의 끝처럼 여러 글자인 것은 작게 적는다.
            let long = text.chars().count() > 2;
            let kind = Type { size: self.sp(if long { 13.0 } else { 20.0 }), medium: long };
            canvas.text(text, cell.center(), Align::Center, kind, ink.fade(fade));
        }
    }
}

fn language_name(language: Language) -> &'static str {
    match language {
        Language::Hangul => "한국어",
        Language::Latin => "English",
    }
}
