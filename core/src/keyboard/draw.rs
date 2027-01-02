//! 음성 키보드의 화면을 그린다.
//!
//! 색과 간격은 `docs/standards/design.md`를 따른다. 움직이는 것은 자리와 크기와 투명도만 바꾼다.

use super::{
    Face,
    fading::{Part, finish, finish_below, finish_buttons, finish_row, show},
    fan::{PIECES, bulb},
    moving::{Moving, Wave},
    paint::{Align, Canvas, Color, Faded, Icon, Rect, Type},
    scene::{BOARD, ERASE, Enter, Inside, Row, SEAT, SPACE, SPEECH, SPEECH_END, Scene, Target, UNDO},
    sliding,
};
use crate::tokens::{
    EMOJI, HAIR, ICON_FLAT, ICON_L, ICON_M, ICON_S, ICON_XL, LARGE_HINTS, LARGE_ICONS, LARGE_LETTERS, LARGE_WORDS,
    LETTER, MIDDLE, REACH, ROUND_S, S1, S2, S3, S4, S5, S8, SMALL_WORD, STEM, Style, TIGHT, Type as Font,
};
use crate::{
    catalog::{self, LANGUAGES},
    keys::{self, Code, Key, Kind, Language, Layer, Shift, emoji},
    say,
    spring::{GLIDE, PRESSED, PRESSED_WIDE},
};

/// 파형의 막대 사이의 거리와 막대의 폭(dp).
const BAR_STEP: f32 = 6.0;
const BAR_WIDTH: f32 = 3.0;

/// 넓은 막대에서 파형이 끝으로 가며 옅어지는 폭(dp).
const EDGE: f32 = 64.0;

/// 띄운 것의 그림자. 조금씩 넓혀(dp) 겹쳐 그린다.
pub(super) const SHADOW: [(f32, f32); 5] = [(9.0, 0.012), (7.0, 0.016), (5.0, 0.022), (3.0, 0.03), (1.0, 0.05)];

/// 누르는 것이 아니라 상태만 알리는 그림의 진하기.
const STATE: f32 = 0.75;

/// 나눈 자판에서 왼쪽 끝에 있는 마이크 버튼의 이름.
pub(super) const TWIN: &str = "왼쪽";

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

/// 길게 누르는 글자를 피해 글자를 내리는 거리(dp).
const DROP: f32 = 3.0;

/// 길게 누르는 글자의 크기(dp).
const HINT: f32 = 9.0;
/// 길게 누르는 글자와 키의 글자 가운데 가장 높이 올라오는 글자.
const TALLEST: &str = "$";

/// 낱말을 적는 키의 글과, 언어의 이름의 크기(sp).
const WORD: f32 = Style::Label.value().size;
const LANGUAGE: f32 = Style::Caption.value().size;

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
        if self.note_passes() {
            self.draw_status(canvas, now);
            self.draw_fan(canvas, now);
        } else {
            self.draw_fan(canvas, now);
            self.draw_status(canvas, now);
        }
        finish_below(&self.fades, canvas, !self.voice(), self.still, now);
        self.draw_bar(canvas, now);
        self.draw_languages(canvas, now);
        self.draw_previews(canvas, now);
        self.draw_popup(canvas, now);
        self.clip.see();
        finish(&self.fades, canvas, self.still, now);
    }

    /// `part`를 그린다. 내용(`key`)이 바뀌면 앞의 것은 옅어지고 새것은 나타난다. 떠 있는 것은 `around`의 가운데에서 살짝 커진다.
    pub(super) fn show(
        &self,
        canvas: &mut dyn Canvas,
        part: (Part, &str),
        around: Option<Rect>,
        now: u64,
        draw: &mut dyn FnMut(&mut dyn Canvas),
    ) {
        show(&self.fades, canvas, part, around, self.still, now, draw);
    }

    /// 쓰임새마다 정해 둔 글의 모양.
    fn style(&self, style: Style) -> Type {
        let Font { size, weight, .. } = style.value();
        Type { size: self.sp(size), medium: weight >= 500 }
    }

    pub(super) fn label(&self) -> Type {
        self.style(Style::Label)
    }

    fn caption(&self) -> Type {
        self.style(Style::Caption)
    }

    /// 그림을 칠해지는 자리의 가운데가 `center`에 오게 그린다. 선은 크기와 상관없이 글자의 획과 같은 굵기다.
    pub(super) fn draw_icon(&self, canvas: &mut dyn Canvas, icon: Icon, center: (f32, f32), size: f32, ink: Color) {
        let (inked, scale) = (icon.ink().center(), size / Icon::BOX);
        // 사선은 다른 그림에 겹쳐 그리므로 그 그림의 자리에 둔다.
        let off = if icon == Icon::Slash { (0.0, 0.0) } else { (inked.0 - Icon::BOX / 2.0, inked.1 - Icon::BOX / 2.0) };
        let line = self.key_type(LETTER, false).size * STEM * (size / self.dp(ICON_L * LARGE_ICONS)).max(1.0);
        canvas.icon(icon, (center.0 - off.0 * scale, center.1 - off.1 * scale), size, line, ink);
    }

    // 위의 줄 ------------------------------------------------------------------

    fn draw_strip(&self, canvas: &mut dyn Canvas, now: u64) {
        if self.voice() {
            self.slid.set(None);
            // 마이크 버튼은 고리의 것이 되어 날아간다.
            self.fades.borrow_mut().hand_over(Part::Mic, self.mic_name());
            return self.draw_strip_leaving(canvas, now);
        }
        let [voice, emojis, twin, voice_right, emojis_right, mic, ..] = self.slide(now);
        let room = self.draw_strip_words(canvas, now);
        finish_row(&self.fades, canvas, self.still, now);
        if let Some(room) = room {
            self.draw_voice_button(canvas, "", voice, room, now);
            self.draw_voice_button(canvas, "right", voice_right, room, now);
            if self.emojis_open() {
                self.draw_emojis_button(canvas, "open", self.emojis_button(), room, now);
            } else {
                self.draw_emojis_button(canvas, "", emojis, room, now);
                self.draw_emojis_button(canvas, "right", emojis_right, room, now);
            }
        }
        finish_buttons(&self.fades, canvas, self.still, now);
        if !self.emojis_open() && self.mic_above() {
            let seen = self.strip_seen(now);
            if self.mics_apart() {
                self.draw_mic(canvas, TWIN, twin, seen, now);
            }
            self.draw_mic(canvas, "", mic, seen, now);
        }
    }

    /// 위의 줄의 버튼이 보이는 정도. 막대가 올라와 있으면 비켜 준다.
    fn strip_seen(&self, now: u64) -> f32 {
        let taken = self.inside(Inside::Wave, now).max(self.inside(Inside::Busy, now));
        1.0 - part(taken, 0.0, 0.35)
    }

    /// 위의 줄에서 버튼이 아닌 것을 그린다. 음성 키보드와 이모지 버튼이 있으면 그것이 보이는 정도를 돌려준다.
    fn draw_strip_words(&self, canvas: &mut dyn Canvas, now: u64) -> Option<f32> {
        let room = self.strip_seen(now);
        let emojis = self.emojis_open().then(|| self.strip_name());
        self.fades.borrow_mut().clear_row(emojis);
        if self.emojis_open() {
            self.draw_groups(canvas, room, now);
            return Some(room);
        }
        // 판이 바뀌면 새 판의 버튼이 뒤따라 나타난다.
        let room = if self.voices() { room * part(self.turn.at(now), 0.3, 1.0) } else { room };
        // 같은 자리에 있던 버리기가 사라진 뒤에 나타난다.
        let room = room * (1.0 - self.fades.borrow().going(Part::Discard, now));
        if let Some(text) = self.notice_shown().filter(|_| !self.docked()) {
            let left = self.lead() + self.dp(S1);
            // 마이크 버튼에는 여백이 이미 있다.
            let side = if self.mic_above() { 0.0 } else { self.dp(S2) };
            let room_for = Rect { x: left, w: self.tail() - side - left, ..self.strip() };
            let ink = if self.is_asking() { self.theme.ink } else { self.theme.ink_2 };
            if let Some(area) = self.ask_area() {
                self.draw_touch(canvas, area, Target::Ask, now);
            }
            self.show(canvas, (Part::Notice, &format!("{left:.0} {text}")), None, now, &mut |canvas| {
                self.draw_lines(canvas, text, room_for, ink.fade(room));
            });
            return Some(room);
        }
        // 알약과 엇갈리는 버튼은 그 밑으로 지나간다.
        let [.., paste, undo, pill] = self.slide(now);
        if self.undo_shown() {
            self.draw_undo(canvas, undo, room, now);
        }
        if self.previewed().is_none() && (self.paste_shown() || self.paste_lingers()) {
            self.draw_paste(canvas, paste, room, now);
        }
        self.draw_clip(canvas, pill, [self.theme.fill, self.theme.press], (room, 0.0), now);
        // 마이크 버튼이 비켜 준 뒤에 보인다. 치는 동안에는 이미 비켜 있어 바로 보인다.
        self.draw_suggestions(canvas, room * (1.0 - part(self.mic_away(now), 0.0, 0.5)), now);
        self.draw_arranging(canvas, room, now);
        Some(room)
    }

    /// 자판의 위의 줄에서 음성 판을 여는 버튼.
    fn draw_voice_button(&self, canvas: &mut dyn Canvas, name: &str, button: Rect, room: f32, now: u64) {
        if !self.opens_voice() || self.emojis_open() {
            return;
        }
        if !self.voices() {
            // 음성 판에서 누른 자국이 새 자리에 남지 않게 한다.
            self.draw_touch(canvas, button, Target::Board, now);
        }
        self.cover(canvas, button, now);
        // 옆으로 납작한 그림이라 다른 버튼보다 조금 크게 그려야 같은 크기로 보인다.
        let ink = self.theme.ink_2.fade(room);
        self.show(canvas, (Part::Voice, name), None, now, &mut |canvas| {
            self.draw_icon(canvas, Icon::Voice, button.center(), self.dp(ICON_FLAT), ink);
        });
    }

    /// 위의 줄의 마이크 버튼. 자리를 옮기는 동안 글의 위를 지나가므로 나중에 그린다.
    fn draw_mic(&self, canvas: &mut dyn Canvas, name: &str, button: Rect, room: f32, now: u64) {
        self.cover(canvas, button, now);
        // 막대가 돌아오는 쪽만 막대에 자리를 내어 준다.
        let lands = (name == TWIN) == self.lands_left();
        let room = if lands { room * (1.0 - self.shown.at(now)) } else { room };
        // 나눈 자판에서는 완료와 자리가 같다. 그것이 사라진 뒤에 나타난다.
        let room = if self.mics_apart() { room * (1.0 - self.fades.borrow().going(Part::Done, now)) } else { room };
        // 다시 받아쓰는 동안에는 나눈 자판의 양쪽 마이크가 그대로 있다.
        let room = room.max(part(self.offers.at(now), 0.4, 1.0));
        let pressed = self.touched(Target::Mic, now);
        let (off, aside) = (self.muted.at(now).clamp(0.0, 1.0), self.refusal(Target::Mic, now).1);
        let pill = self.pill(button).scaled(mix(1.0, PRESSED_WIDE, pressed));
        let pill = Rect { x: pill.x + aside, ..pill };
        // 쓸 수 없으면 눌리는 버튼의 색을 잃고 사선이 그어진다.
        let back = self.theme.ink.mix(self.theme.fill, off);
        let ink = self.theme.on_ink.mix(self.theme.ink_3, off);
        self.show(canvas, (Part::Mic, name), None, now, &mut |canvas| {
            canvas.round_rect(pill, pill.h / 2.0, back.fade(room));
            self.draw_icon(canvas, Icon::Mic, pill.center(), self.dp(ICON_M), ink.fade(room));
            if off <= 0.01 {
                return;
            }
            let ((x, y), size) = (pill.center(), self.dp(ICON_M) * off);
            // 사선의 옆을 바탕색으로 비워 그림과 붙어 보이지 않게 한다.
            self.draw_icon(canvas, Icon::Slash, (x + self.dp(1.7), y - self.dp(1.5)), size, back.fade(room));
            self.draw_icon(canvas, Icon::Slash, (x, y), size, ink.fade(room));
        });
    }

    /// 이름이 들어갈 만큼 넓어진 정도(0~1). 미끄러지는 동안에는 그 사이에 있다.
    fn named_part(&self, button: Rect) -> f32 {
        part(button.w, self.dp(SEAT), self.named())
    }

    /// 그림의 옆에 적는 이름. 버튼의 밖은 잘린다.
    fn draw_name(&self, canvas: &mut dyn Canvas, button: Rect, name: &str, x: f32, ink: Color) {
        canvas.clipped(button, &mut |canvas| {
            canvas.text(name, (x + self.dp(S4), button.center().1), Align::Start, self.label(), ink);
        });
    }

    /// 위의 줄의 붙여넣기 버튼.
    fn draw_paste(&self, canvas: &mut dyn Canvas, button: Rect, room: f32, now: u64) {
        let (dim, aside) = self.refusal(Target::Paste, now);
        let room = room * mix(1.0, DIM, dim) * self.vacated(now);
        // 접히는 알약과 겹치지 않게 다 접힌 뒤에 나타난다.
        let room = room * (1.0 - self.clip.grown(now)) * self.cleared([sliding::PASTE, sliding::UNDO], now);
        let button = Rect { x: button.x + aside, ..button };
        self.draw_touch(canvas, button, Target::Paste, now);
        let named = self.named_part(button);
        let (x, y) = (button.x + mix(self.dp(SEAT / 2.0), self.dp(S5), named), button.center().1);
        let key = if self.pictured { "picture" } else { "" };
        self.show(canvas, (Part::Paste, key), None, now, &mut |canvas| {
            if self.pictured {
                // 세로로 긴 화면처럼 보이게 하고, 밝은 화면도 바탕과 구별되게 테두리를 두른다.
                let (w, h) = (self.dp(22.0), self.dp(32.0));
                let shot = Rect::new(x - w / 2.0, y - h / 2.0, w, h);
                canvas.round_rect(shot.inset(-self.dp(1.0)), self.dp(6.0), self.theme.ink_3.fade(room));
                canvas.picture(shot, self.dp(5.0), room);
            } else {
                self.draw_icon(canvas, Icon::Paste, (x, y), self.dp(ICON_S), self.theme.ink_2.fade(room));
            }
            if named > 0.0 {
                self.draw_name(canvas, button, say::keyboard::paste(), x, self.theme.ink_2.fade(room));
            }
        });
    }

    /// 위의 줄의 되돌리기나 지우기 버튼.
    fn draw_undo(&self, canvas: &mut dyn Canvas, button: Rect, room: f32, now: u64) {
        // 줄어드는 알약이 비켜 준 뒤에 나타난다.
        let end = self.clip.end(now).filter(|_| self.strip_side().is_none() && !self.is_sliding(now));
        let over = end.map_or(0.0, |end| (end - button.x) / self.dp(S5));
        let room = room * (1.0 - over.clamp(0.0, 1.0)) * self.cleared([sliding::UNDO, sliding::PASTE], now);
        self.draw_touch(canvas, button, Target::Undo, now);
        let named = self.named_part(button);
        let name = if self.reverts() { say::terms::undo() } else { say::terms::delete() };
        self.show(canvas, (Part::Undo, name), None, now, &mut |canvas| {
            let (x, ink) = (button.x + mix(self.dp(SEAT / 2.0), self.dp(S5), named), self.theme.ink_2.fade(room));
            let size = self.dp(mix(ICON_M, ICON_S, named));
            self.draw_icon(canvas, Icon::Undo, (x, button.center().1), size, ink);
            if named > 0.0 {
                self.draw_name(canvas, button, name, x, ink);
            }
        });
    }

    /// 음성 판에서 언어 목록이 열려 있을 때 위의 줄에 있는 언어의 이름.
    fn draw_strip_leaving(&self, canvas: &mut dyn Canvas, now: u64) {
        let open = part(self.list.at(now), 0.3, 1.0);
        if open > 0.0 && self.picking() {
            self.show(canvas, (Part::Language, self.speech), None, now, &mut |canvas| {
                self.draw_speech(canvas, open, now)
            });
        }
    }

    fn arranging_text(&self) -> &'static str {
        if self.rehears { say::keyboard::rehearing() } else { say::keyboard::arranging() }
    }

    /// 자판에서 정리가 늦어질 때 보이는 글. 되돌리기 버튼이 나올 자리에 둔다.
    fn draw_arranging(&self, canvas: &mut dyn Canvas, room: f32, now: u64) {
        // 바꿀 말을 보이는 알약과 자리가 겹친다. 알약이 접힌 뒤에 나타난다.
        let arranged = self.arranged.at(now).clamp(0.0, 1.0) * (1.0 - part(self.hint_grown(now), 0.0, 0.3));
        let taken = matches!(self.strip_row(), Row::Offers | Row::Hint | Row::Clip);
        if arranged <= 0.0 || taken || self.undo_placed() || !self.suggested.is_empty() {
            return;
        }
        let text = self.arranging_text();
        let (button, wide) = (self.undo_button(), canvas.width(text, self.caption()));
        if self.mic_centered() {
            // 같은 자리에 다른 버튼이 있으면 그 앞에 적는다. 그 자리도 모자라면 적지 않는다.
            let taken = self.paste_shown() || self.paste_lingers();
            let end = if taken { button.x } else { button.x + button.w - self.dp(S3) };
            let mic = self.mic_button();
            let from = if self.lead() > mic.x { self.lead().max(mic.x + mic.w) } else { mic.x + mic.w };
            let ink = self.theme.ink_2.fade(arranged * room);
            if end - wide >= from {
                let at = (end, button.center().1);
                self.show(canvas, (Part::Arranging, &format!("{end:.0} {text}")), None, now, &mut |canvas| {
                    canvas.text(text, at, Align::End, self.caption(), ink);
                });
            } else if !taken {
                self.draw_arranging_small(canvas, button, arranged * room, now);
            }
            return;
        }
        let x = button.x + self.dp(S2);
        if x + wide <= self.tail() {
            let ink = self.theme.ink_2.fade(arranged * room);
            self.show(canvas, (Part::Arranging, &format!("{x:.0} {text}")), None, now, &mut |canvas| {
                canvas.text(text, (x, button.center().1), Align::Start, self.caption(), ink);
            });
        } else if button.x + self.dp(REACH) <= self.tail() {
            self.draw_arranging_small(canvas, Rect { w: self.dp(REACH), ..button }, arranged * room, now);
        }
    }

    /// 글이 들어가지 않을 때 버튼 하나의 자리에 보이는 그림. 아무것도 없으면 멈춘 것으로 보인다.
    fn draw_arranging_small(&self, canvas: &mut dyn Canvas, button: Rect, seen: f32, now: u64) {
        // 누를 수 있는 것으로 보이지 않게 옆의 버튼보다 작고 옅다.
        let ink = self.theme.ink_3.fade(STATE * seen);
        self.show(canvas, (Part::Arranging, &format!("{:.0}", button.x)), None, now, &mut |canvas| {
            self.draw_icon(canvas, Icon::Tidy, button.center(), self.dp(ICON_S), ink);
        });
    }

    fn draw_emojis_button(&self, canvas: &mut dyn Canvas, name: &str, button: Rect, room: f32, now: u64) {
        if !self.emojis_shown() {
            return;
        }
        let icon = if self.emojis_open() { Icon::Keyboard } else { Icon::Smile };
        self.cover(canvas, button, now);
        self.draw_touch(canvas, button, Target::Emojis, now);
        let ink = self.theme.ink_2;
        self.show(canvas, (Part::Emojis, name), None, now, &mut |canvas| {
            self.draw_icon(canvas, icon, button.center(), self.dp(ICON_M), ink.fade(room));
        });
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
                    canvas.shape(line, round + self.dp(grow), theme.shadow.fade(alpha * lifted * shown));
                }
            }
        }
        // 뒤의 앱과 구별되게 떠 있는 동안에는 키의 색을 쓴다.
        let back = theme.fill.mix(theme.key, lifted);
        let (fade, passes) = (come(0.35) * (1.0 - folded), self.note_passes());
        let clip = |canvas: &mut dyn Canvas| {
            self.draw_clip(canvas, Rect::default(), [back, theme.press], (fade, lifted), now);
        };
        if self.voice() && passes {
            clip(canvas);
        }
        for line in &band {
            canvas.shape(line, round, back.fade(shown));
        }
        if self.voice() {
            if !passes {
                clip(canvas);
            }
            if self.refuses(Target::Paste) || self.paste_shown() && self.previewed().is_none() {
                self.draw_moon(canvas, fade, now);
            }
        }
        let key = |code: Code| {
            let mut keys = self.keys.board().keys().iter().zip(&self.pressed).filter(|_| self.voice());
            keys.find(|(key, _)| key.code == code).map_or(0.0, |(_, value)| value.at(now))
        };
        let rolls = self.rolls(now);
        for i in 0..PIECES {
            // 되돌리기는 접힌 고리에도 쓸 수 있으면 있다.
            let hides = match i {
                SPEECH | ERASE | SPACE => 1.0,
                UNDO => self.ease_idle(!self.undo_shown(), now),
                _ => 0.0,
            };
            let fade = come(0.08 + 0.05 * i as f32) * (1.0 - hides * part(folded, 0.0, 0.45)) * fan.seen(i);
            if fade <= 0.0 {
                continue;
            }
            let pressed = match i {
                BOARD => self.touched(Target::Board, now),
                SPEECH => self.touched(Target::Speech, now),
                UNDO => self.touched(Target::Undo, now),
                ERASE => key(Code::Delete),
                SPACE => key(Code::Space),
                _ => key(Code::Enter).max(self.touched(Target::Discard, now)),
            };
            if pressed > 0.0 {
                canvas.shape(&fan.part(i), round, theme.press.fade(pressed * fade));
            }
            let ((x, y), ink) = (fan.spot(i).center(), theme.ink);
            let (icon, target) = match i {
                BOARD => (Icon::Keyboard, None),
                SPEECH => {
                    let mark = self.speech_mark();
                    let kind = self.style(if mark.chars().count() > 1 { Style::Label } else { Style::Head });
                    if rolls {
                        // 고리가 움직이는 동안에는 앞의 글이 있던 자리에 남지 않는다.
                        self.fades.borrow_mut().leave_behind(Part::Speech);
                    }
                    self.show(canvas, (Part::Speech, &mark), None, now, &mut |canvas| {
                        canvas.text(&mark, (x, y), Align::Center, kind, ink.fade(fade));
                    });
                    continue;
                }
                UNDO => (Icon::Undo, Some(Target::Undo)),
                ERASE => (Icon::Delete, None),
                SPACE => (Icon::Space, None),
                _ => {
                    self.draw_icon(canvas, self.enter_icon(), (x, y), self.dp(ICON_M), ink.fade(fade * (1.0 - folded)));
                    self.draw_icon(canvas, Icon::Close, (x, y), self.dp(ICON_M), ink.fade(fade * folded));
                    continue;
                }
            };
            let (dim, aside) = target.map_or((0.0, 0.0), |target| self.refusal(target, now));
            // 쓸 수 없게 되면 서서히 어두워진다. 고리가 움직여도 그림이 함께 간다.
            let idle = if i == UNDO { self.ease_idle(!self.undo_shown(), now) } else { 0.0 };
            let ink = ink.fade(fade * mix(1.0, DIM, dim.max(idle)));
            let size = self.dp(if i == BOARD { ICON_FLAT } else { ICON_M });
            self.draw_icon(canvas, icon, (x + aside, y), size, ink);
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
        let rect = self.moon().scaled(mix(1.0, PRESSED, pressed)).shifted(aside, 0.0);
        let name = if self.pictured { "고리의 그림" } else { "고리의 글" };
        self.show(canvas, (Part::Paste, name), Some(rect), now, &mut |canvas| {
            for (grow, alpha) in SHADOW.iter().filter(|_| lifted > 0.0) {
                let shadow = rect.inset(-self.dp(*grow));
                canvas.round_rect(shadow, shadow.h / 2.0, theme.shadow.fade(alpha * lifted * fade));
            }
            let back = theme.fill.mix(theme.key, lifted).mix(theme.press, pressed);
            canvas.round_rect(rect, rect.h / 2.0, back.fade(fade));
            let (x, y) = rect.center();
            if self.pictured {
                let (w, h) = (self.dp(15.0), self.dp(22.0));
                let shot = Rect::new(x - w / 2.0, y - h / 2.0, w, h);
                canvas.round_rect(shot.inset(-self.dp(1.0)), self.dp(4.0), theme.ink_3.fade(fade));
                return canvas.picture(shot, self.dp(3.0), fade);
            }
            self.draw_icon(canvas, Icon::Paste, (x, y), self.dp(ICON_S), theme.ink.fade(fade * mix(1.0, DIM, dim)));
        });
    }

    /// 말하는 언어.
    fn spoken(&self) -> &'static catalog::Language {
        LANGUAGES.iter().find(|language| language.label() == self.speech).unwrap_or(&LANGUAGES[1])
    }

    /// 고리에 적는, 말하는 언어의 짧은 이름.
    fn speech_mark(&self) -> String {
        let language = self.spoken();
        match language.code {
            None => language.short().to_owned(),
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
        let (theme, room, lifted) = (&self.theme, self.status_room(), self.lifts());
        let (strong, faint) = if lifted { (theme.on_pill, theme.on_pill_2) } else { (theme.ink, theme.ink_2) };
        let side = self.dp(S4);
        let (text, ink) = if let Face::Listening { unheard: Some(why), .. } = self.face
            && !why.text().is_empty()
        {
            (why.text(), strong)
        } else if let Some(notice) = self.notice_shown() {
            (notice, if self.is_asking() { strong } else { faint })
        } else if let Face::Blocked { reason, .. } = self.face {
            (reason, faint)
        } else if let Some(fixed) = self.fixed() {
            (fixed, strong)
        } else {
            if self.arranged.target() <= 0.0 {
                return;
            }
            (self.arranging_text(), faint)
        };
        let wide = canvas.width(text, self.label());
        let fits = wide <= room.w - 2.0 * side;
        // 알약은 글만큼만 넓고, 고리의 쪽에 붙는다.
        let pill = match lifted && fits {
            true => {
                let w = wide + 2.0 * side;
                let x = match self.note_side() {
                    side if side < 0.0 => room.x,
                    side if side > 0.0 => room.x + room.w - w,
                    _ => room.center().0 - w / 2.0,
                };
                Rect { x, w, ..room }
            }
            false => room,
        };
        let settled = pill;
        let pill = match lifted {
            true => self.draw_pill(canvas, pill, room, fade, now),
            false => {
                let asked = self.touched(Target::Ask, now);
                if asked > 0.0 {
                    canvas.round_rect(pill, pill.h / 2.0, theme.press.fade(asked));
                }
                pill
            }
        };
        let key = format!("{} {text}", self.status_place());
        self.show(canvas, (Part::Words, &key), None, now, &mut |canvas| {
            if fits {
                return canvas.clipped(pill, &mut |canvas| {
                    canvas.text(text, pill.center(), Align::Center, self.label(), ink.fade(fade));
                });
            }
            // 알약의 폭이 바뀌는 동안에도 줄이 다시 나뉘지 않게 다 움직인 자리로 셈한다.
            let inner = Rect { x: settled.x + side, w: settled.w - 2.0 * side, ..settled };
            canvas.clipped(pill, &mut |canvas| self.draw_lines(canvas, text, inner, ink.fade(fade)));
        });
    }

    /// 알리는 글을 담는 알약. 글이 바뀌면 다시 나타나지 않고 폭과 자리만 옮긴다. 지금 그린 자리를 돌려준다.
    fn draw_pill(&self, canvas: &mut dyn Canvas, pill: Rect, room: Rect, fade: f32, now: u64) -> Rect {
        let to = [pill.x - room.x, pill.w];
        let place = self.status_place();
        let last = self.pilled.get().filter(|(last, _)| *last == place && self.fades.borrow().has(Part::Pill));
        let mut at = last.map_or(to.map(Moving::rest), |(_, at)| at);
        for (value, to) in at.iter_mut().zip(to) {
            if self.still { value.jump(to) } else { value.go(to, GLIDE, now) }
        }
        self.pilled.set(Some((place, at)));
        let pill = Rect { x: room.x + at[0].at(now), w: at[1].at(now), ..pill };
        let back = self.theme.pill.mix(self.theme.pill_fill, self.touched(Target::Ask, now)).fade(fade);
        self.show(canvas, (Part::Pill, place), Some(pill), now, &mut |canvas| {
            canvas.round_rect(pill, pill.h / 2.0, back)
        });
        pill
    }

    /// 자판과 음성 판이 서로 바뀌는 중인지 여부. 글자 판끼리 바뀔 때는 위의 줄이 그대로다.
    pub(super) fn voices(&self) -> bool {
        self.was.as_ref().is_some_and(|was| (was.layer == Layer::Voice) != self.voice())
    }

    /// 누른 자리를 나타내는 면.
    fn draw_touch(&self, canvas: &mut dyn Canvas, rect: Rect, target: Target, now: u64) {
        let pressed = self.touched(target, now);
        if pressed > 0.0 {
            let rect = rect.inset(self.dp(S1));
            canvas.round_rect(rect, rect.h / 2.0, self.theme.press.fade(pressed));
        }
    }

    fn draw_speech(&self, canvas: &mut dyn Canvas, room: f32, now: u64) {
        let button = self.speech_button();
        self.draw_touch(canvas, button, Target::Speech, now);
        let (y, size) = (button.center().1, self.dp(ICON_S));
        let end = button.x + button.w;
        self.draw_icon(canvas, Icon::Down, (end - self.dp(S5), y), size, self.theme.ink_2.fade(room));
        let at = (end - self.dp(SPEECH_END), y);
        canvas.text(self.spoken().short(), at, Align::End, self.label(), self.theme.ink.fade(room));
    }

    fn draw_suggestions(&self, canvas: &mut dyn Canvas, room: f32, now: u64) {
        if self.suggestions_shown() {
            self.show(canvas, (Part::Suggestions, self.strip_name()), None, now, &mut |canvas| {
                self.draw_suggestions_at(canvas, room, now);
            });
        } else {
            // 치는 동안에는 낱말이 바로 나오고 바로 없어져야 한다.
            self.fades.borrow_mut().hand_over(Part::Suggestions, self.strip_name());
        }
    }

    fn draw_suggestions_at(&self, canvas: &mut dyn Canvas, room: f32, now: u64) {
        for (i, one) in self.suggested.iter().enumerate() {
            let (word, rect) = (&*one.text, self.suggestion(i));
            self.draw_touch(canvas, rect, Target::Suggestion(i), now);
            if i > 0 {
                let line = Rect::new(rect.x, rect.y + rect.h * 0.32, self.dp(HAIR), rect.h * 0.36);
                canvas.round_rect(line, 0.0, self.theme.ink_3.fade(0.35 * room));
            }
            let kind = match one.what {
                keys::What::Emoji => Type { size: self.dp(ICON_S), medium: false },
                _ => Type { medium: i == 0, ..self.style(Style::Body) },
            };
            let ink = if i == 0 { self.theme.ink } else { self.theme.ink_2 };
            let wide = canvas.width(word, kind);
            // 긴 낱말은 줄이지 않고 끝을 자른다. 앞부분으로 알아볼 수 있다.
            let inner = rect.inset(self.dp(S1));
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
                self.draw_icon(canvas, Icon::Recent, rect.center(), self.dp(ICON_S), self.theme.ink.fade(shown));
            } else if let Some(first) = emoji::GROUPS[i - 1].list.first() {
                let kind = Type { size: self.dp(ICON_S), medium: false };
                canvas.text(first, rect.center(), Align::Center, kind, self.theme.ink.fade(shown));
            }
            if i == current {
                let (x, w) = (rect.center().0, self.dp(S4));
                let line = Rect::new(x - w / 2.0, rect.y + rect.h - self.dp(S1), w, self.dp(TIGHT));
                canvas.round_rect(line, self.dp(HAIR), self.theme.ink.fade(room));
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
        let down = if layer == Layer::Voice { 0.0 } else { self.dp(S3) * (1.0 - shown) };
        Rect { y: cap.y + down, ..cap }
    }

    fn radius(&self) -> f32 {
        self.dp(ROUND_S)
    }

    /// 키 하나. `whole`은 바탕의, `fade`는 글자의 진하기다.
    fn draw_key(&self, canvas: &mut dyn Canvas, key: &Key, cap: Rect, pressed: f32, [whole, fade]: [f32; 2], now: u64) {
        let theme = &self.theme;
        let wide = cap.w > self.dp(120.0);
        let room = cap.w - self.dp(S1 + TIGHT);
        let cap = cap.scaled(mix(1.0, if wide { PRESSED_WIDE } else { PRESSED }, pressed));
        let (shift, layer) = (self.keys.shift(), self.keys.board().layer);
        // 음성 판에서는 사라지는 앞의 판만 그린다.
        let layer = self.was.as_ref().filter(|_| self.voice()).map_or(layer, |was| was.layer);
        let (back, ink) = match key.code {
            Code::Enter if self.enter != Enter::Line => (theme.ink, theme.on_ink),
            Code::Char(_) if layer == Layer::Control => (theme.key, theme.ink_3),
            Code::Char(_) | Code::Stroke(_) | Code::Space | Code::Domain => (theme.key, theme.ink),
            Code::Shift if shift != Shift::Off => (theme.key, theme.ink),
            // Ctrl과 함께 쓸 수 있는 키만 뚜렷하다.
            Code::Shortcut(_) | Code::Letters if layer == Layer::Control => (theme.accent, theme.on_ink),
            _ => (theme.fill, theme.ink),
        };
        let press = if [theme.ink, theme.accent].contains(&back) { theme.ink_2 } else { theme.press };
        canvas.round_rect(cap, self.radius(), back.mix(press, pressed).fade(whole));

        let (center, ink) = (cap.center(), ink.fade(fade));
        let mut icon = |icon: Icon| self.draw_key_icon(canvas, icon, cap, ink);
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
        // 글자를 적는 키와 낱말을 적는 키.
        let (text, size): (&str, f32) = match key.code {
            Code::Char(c) => (self.keys.face(key).unwrap_or(c).encode_utf8(&mut letter), LETTER),
            Code::Stroke(c) => {
                group = keys::group(c).iter().copied().take(2).collect();
                (&*group, LETTER)
            }
            Code::Shortcut(shortcut) => (shortcut.letter().encode_utf8(&mut letter), LETTER),
            // 보내기 키의 화살표와 헷갈리지 않게 글로 적는다.
            Code::Skip => (say::keyboard::next_letter(), WORD),
            Code::Layer(Layer::Symbols) if layer == Layer::More => ("2/2", WORD),
            Code::Layer(Layer::Symbols) => ("!#1", WORD),
            Code::Layer(Layer::More) => ("1/2", WORD),
            Code::DeleteNext => ("Del", WORD),
            Code::Layer(Layer::Control) => ("Ctrl", WORD),
            Code::Letters if layer == Layer::Control => ("Ctrl", WORD),
            Code::Domain => (".com", WORD),
            Code::Layer(Layer::Pad) => ("123", WORD),
            Code::Letters if self.keys.language() == Language::Latin => ("ABC", WORD),
            Code::Letters => ("가", WORD),
            Code::Language => ("한/영", LANGUAGE),
            _ => return,
        };
        let several = text.chars().nth(1).is_some();
        // 천지인의 키는 글자를 둘씩 적어도 낱말이 아니다.
        let mut kind = self.key_type(size, size < LETTER);
        if several {
            // 좁은 화면에서 글자를 키우면 여러 글자를 적는 키는 폭이 모자란다.
            kind.size *= (room / canvas.width(text, kind)).min(1.0);
        }
        let hint = self.hint(key);
        let drop = if self.drops(key) { self.dp(DROP) } else { 0.0 };
        let hint = hint.map(|hint| (hint, Type { size: self.dp(HINT) * self.grown(LARGE_HINTS), medium: false }));
        // 글자마다 둘레의 빈 곳이 달라, 칠해지는 자리의 가운데를 키의 가운데에 둔다. 높이는 줄마다 밑선이 같아야 하므로 글자에 맡기지 않는다.
        let inked = canvas.ink(text, kind);
        canvas.text(text, (center.0 - inked.center().0, center.1 + drop), Align::Start, kind, ink);
        if let Some((hint, kind)) = hint {
            // 오른쪽은 칠해지는 끝을, 위는 가장 높이 올라오는 글자를 같은 만큼 띄운다. 나머지 글자의 밑선은 그 글자와 같다.
            let gap = self.hint_gap(canvas, cap, kind);
            let (inked, tallest) = (canvas.ink(hint, kind), canvas.ink(TALLEST, kind));
            let at = (cap.x + cap.w - gap - inked.x - inked.w, cap.y + gap - tallest.y);
            canvas.text(hint, at, Align::Start, kind, theme.ink_3.fade(fade));
        }
    }

    /// 길게 누르는 글자와 키의 오른쪽 끝, 위 끝의 사이. 모서리가 둥글어 넉넉히 띄우되, 낮거나 좁은 키에서는 글자에 닿지 않는 만큼만 띄운다. 키마다
    /// 다르지 않게 가장 높은 글자와 가장 넓은 모음으로 정한다.
    fn hint_gap(&self, canvas: &mut dyn Canvas, cap: Rect, hint: Type) -> f32 {
        let letter = self.key_type(LETTER, false);
        let (tall, above) = (canvas.ink(TALLEST, letter), canvas.ink(TALLEST, hint));
        let (wide, beside) = (canvas.ink("ㅔ", letter), canvas.ink("ㅖ", hint));
        // 가장 높은 글자의 위 끝에서 밑선까지의 높이.
        let rise = MIDDLE * hint.size - above.y;
        let height = cap.h / 2.0 + self.dp(DROP) + tall.y - rise - self.dp(TIGHT);
        let width = (cap.w - wide.w) / 2.0 - beside.w - self.dp(TIGHT);
        height.min(width).clamp(self.dp(S1), self.dp(S2))
    }

    /// 키의 가운데에 그리는 그림.
    fn draw_key_icon(&self, canvas: &mut dyn Canvas, icon: Icon, cap: Rect, ink: Color) {
        let usual = self.dp(ICON_L);
        let size = (usual * self.grown(LARGE_ICONS)).min((cap.w - self.dp(S1)).max(usual));
        self.draw_icon(canvas, icon, cap.center(), size, ink);
    }

    /// 키에 적는 글자나 낱말의 모양. `size`는 휴대폰에서의 크기(sp)다.
    pub(super) fn key_type(&self, size: f32, word: bool) -> Type {
        // 넓은 자판의 글자는 키에 맞춘 크기라, 시스템의 글자를 줄여도 따라 줄이지 않는다.
        let font = self.shape.font.clamp(if self.large() { 1.0 } else { 0.85 }, 1.3);
        // 아래로 내려오는 글자도 낮은 키를 넘지 않는다. 0.61은 그 글자가 세로의 가운데에서 내려오는 거리다.
        let drop = if self.flat() { 0.0 } else { DROP };
        let most = (self.row() / 2.0 - self.dp(S1 + drop)) / (0.61 * self.dp(LETTER));
        // 아주 좁은 화면에서는 폭이 가장 넓은 `ㅛ`도 키를 넘지 않는다. 한 줄에는 열 글자까지 있다.
        let column = (self.board().w / 10.0 - self.dp(S2)) / (0.83 * self.dp(LETTER));
        let letters = (self.grown(LARGE_LETTERS) * font).min(most).min(column);
        // 낱말은 키의 폭을 거의 다 쓰므로 두 번 키우지 않는다. 그러지 않으면 긴 낱말만 줄어든다.
        let size = size * if word { self.grown(LARGE_WORDS).max(font) } else { letters };
        Type { size: self.dp(size), medium: size < SMALL_WORD * LETTER * letters }
    }

    /// 길게 누르면 들어가는 글자. 키의 오른쪽 위에 작게 적는다.
    fn hint<'a>(&self, key: &'a Key) -> Option<&'a str> {
        let shows = matches!(key.code, Code::Char(_) | Code::Stroke(_)) && !self.flat();
        key.hold.first().filter(|_| shows).map(|hint| &**hint)
    }

    /// 작게 적은 글자를 피해 글자를 내려 적는지 여부. 한 줄에서 키마다 다르면 글자의 높이가 어긋나 보이므로, 줄의 반이 넘는 키에
    /// 작은 글자가 있을 때만 줄을 모두 내린다. 나눈 천지인 판은 한쪽이 숫자라 한쪽씩 본다.
    fn drops(&self, key: &Key) -> bool {
        let letter = |key: &Key| matches!(key.code, Code::Char(_) | Code::Stroke(_));
        let boards = [Some(self.keys.board()), self.was.as_ref()];
        let board = boards.into_iter().flatten().find(|board| board.keys().contains(key));
        let Some(board) = board.filter(|_| letter(key)) else { return false };
        let right = |key: &Key| board.split && board.narrow && key.rect.center().0 > 0.5;
        let row = board
            .keys()
            .iter()
            .filter(|other| letter(other) && (other.rect.y - key.rect.y).abs() < 0.01 && right(other) == right(key));
        let (all, hinted) =
            row.fold((0, 0), |(all, hinted), other| (all + 1, hinted + u32::from(self.hint(other).is_some())));
        // 기호는 폭도 넓어, 하나만 있어도 내려야 작은 글자에 닿지 않는다. 맨 아랫줄에는 낱말이 많아 그대로 둔다.
        let symbols = matches!(board.layer, Layer::Symbols | Layer::More);
        hinted * 2 > all || symbols && hinted > 0 && all > 3
    }

    /// 띄어쓰기에 적는 언어의 이름. 옆으로 미는 동안에는 손가락을 따라가고, 반대쪽에서 다음 언어의 이름이 들어온다.
    fn draw_languages_of_space(&self, canvas: &mut dyn Canvas, cap: Rect, fade: f32, now: u64) {
        let (center, kind) = (cap.center(), self.key_type(LANGUAGE, true));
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
                    let rect = rect.inset(self.dp(TIGHT));
                    canvas.round_rect(rect, self.radius(), self.theme.press.fade(pressed));
                }
                let kind = Type { size: self.dp(EMOJI), medium: false };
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
        let pressed = [Target::Mic, Target::Done].map(|target| self.touched(target, now));
        let pressed = if self.voice() { pressed.into_iter().fold(0.0, f32::max) } else { pressed[0] };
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
                canvas.round_rect(bar.inset(-grow), round + grow, theme.shadow.fade(alpha * lifted * shown));
            }
            canvas.round_rect(bar, round, back.fade(shown));
        } else {
            let outline = bulb(bar, side, self.dp(10.0));
            for (grow, alpha) in SHADOW.into_iter().filter(|_| lifted > 0.0) {
                canvas.shape(&outline, self.dp(grow), theme.shadow.fade(alpha * lifted * shown));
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
        let size = self.dp(ICON_XL) * mix(0.7, 1.0, mic) * scale.max(ICON_M / ICON_XL);
        self.draw_icon(canvas, Icon::Mic, (x + aside, y), size, ink);
        if off > 0.01 && mic > 0.01 {
            self.draw_icon(canvas, Icon::Slash, (x + aside, y), size * off, ink);
        }

        let busy = self.inside(Inside::Busy, now) * shown;
        if busy > 0.0 {
            self.draw_busy(canvas, (x, y), busy);
        }
        let wave = part(self.inside(Inside::Wave, now), 0.35, 1.0) * shown;
        if wave > 0.0 {
            if self.voice() {
                self.show(canvas, (Part::Done, "고리"), None, now, &mut |canvas| {
                    self.draw_icon(
                        canvas,
                        Icon::Check,
                        (x, y),
                        size.max(self.dp(ICON_XL) * scale),
                        theme.on_ink.fade(wave),
                    );
                });
                let side = if self.leaning() > 0.5 { "왼쪽" } else { "오른쪽" };
                self.show(canvas, (Part::Wave, side), None, now, &mut |canvas| {
                    self.draw_side_wave(canvas, bar, wave, now);
                });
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
        let (step, width, gap) = (self.dp(BAR_STEP), self.dp(BAR_WIDTH), self.dp(S4));
        let end = self.dp(S2);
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
            let ends = (pill.x + self.dp(S4), pill.x + pill.w - self.dp(S4));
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

    /// 자판에서 듣는 동안의 막대. 마이크 버튼이 옆으로 늘어난 것이고, 버리기와 완료는 위의 줄의 다른 버튼과 자리와 모양이 같다.
    fn draw_strip_wave(&self, canvas: &mut dyn Canvas, bar: Rect, fade: f32, now: u64) {
        let theme = &self.theme;
        let [discard, done] = self.end_zones();
        // 듣기가 끝나면 버리기와 완료의 자리가 없어진다. 마지막으로 그린 자리에서 옅어진다.
        let docked = self.docked();
        let twin = self.done_twin().map(|[zone, _]| (zone, Icon::Check, Target::Done, theme.ink, TWIN));
        let ends = [
            (discard, Icon::Close, Target::Discard, theme.ink_2.fade(self.arrived()), self.strip_name()),
            (done, Icon::Check, Target::Done, theme.ink.fade(self.arrived()), self.strip_name()),
        ];
        for (rect, icon, target, ink, name) in twin.into_iter().chain(ends).filter(|_| docked) {
            self.draw_touch(canvas, rect, target, now);
            let part = if icon == Icon::Check { Part::Done } else { Part::Discard };
            self.show(canvas, (part, name), None, now, &mut |canvas| {
                let at = match (target, self.done_twin()) {
                    (Target::Done, Some([_, mark])) if name == TWIN => mark,
                    (Target::Done, _) => self.done_mark(),
                    _ => rect,
                };
                self.draw_icon(canvas, icon, at.center(), self.dp(ICON_M), ink);
            });
        }
        let room = Rect { x: bar.x + self.dp(S4), w: bar.w - self.dp(S8), ..bar };
        let (y, ink) = (bar.center().1, theme.on_ink.fade(fade));
        if let Face::Listening { unheard: Some(why), .. } = self.face
            && !why.text().is_empty()
        {
            // 막대가 늘어나는 동안에도 줄이 다시 나뉘지 않게 다 움직인 자리로 셈한다.
            let home = self.wave_of(self.strip_side());
            let settled = Rect { x: home.x + self.dp(S4), w: home.w - self.dp(S8), ..home };
            let key = format!("{} {}", why.text(), self.strip_name());
            return self.show(canvas, (Part::Words, &key), None, now, &mut |canvas| {
                canvas.clipped(room, &mut |canvas| self.draw_lines(canvas, why.text(), settled, ink));
            });
        }
        let (step, width, tall) = (self.dp(BAR_STEP), self.dp(BAR_WIDTH), bar.h * 0.5);
        // 넓은 막대는 다 차는 데 오래 걸린다. 아직 듣지 않은 칸은 조용할 때의 점으로 채워 끝까지 이어지게 한다.
        let (bars, edge) = (self.wave.bars(), room.w * 0.25);
        let (rest, edge) = if self.large() { (Wave::BARS, edge.min(self.dp(EDGE))) } else { (0, edge) };
        for (behind, height, voice) in bars.chain(self.wave.unheard(rest)) {
            let x = room.x + room.w - width - behind.max(0.0) * step;
            if x < room.x {
                break;
            }
            let near = part(x - room.x, 0.0, edge);
            let h = (tall * height).max(width);
            let ink = theme.on_ink.fade(fade * near * if voice { 1.0 } else { 0.4 });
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
            let cell = cell.scaled(mix(0.96, 1.0, fade) * mix(1.0, PRESSED, pressed));
            let draw = |canvas: &mut dyn Canvas, back: Color, ink: Color| {
                canvas.round_rect(cell, self.radius(), back.mix(self.theme.press, pressed).fade(fade));
                canvas.text(language.short(), cell.center(), Align::Center, self.label(), ink.fade(fade));
            };
            draw(canvas, self.theme.key, self.theme.ink);
            if language.label() == self.speech {
                self.show(canvas, (Part::Chosen, self.speech), None, now, &mut |canvas| {
                    draw(canvas, self.theme.ink, self.theme.on_ink);
                });
            }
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
            let (w, h) = (cap.w.max(self.dp(REACH)), self.dp(if self.low() { 40.0 } else { 50.0 }));
            let x = (cap.center().0 - w / 2.0).clamp(self.dp(TIGHT), self.shape.width - self.dp(TIGHT) - w);
            let bubble = Rect::new(x, (cap.y - h - self.dp(S1)).max(0.0), w, h).scaled(mix(0.9, 1.0, shown));
            self.float(canvas, bubble, shown);
            let mut letter = [0; 4];
            let text = self.keys.face(key).unwrap_or(c).encode_utf8(&mut letter);
            let kind = Type { medium: false, ..self.style(Style::Title) };
            canvas.text(text, bubble.center(), Align::Center, kind, self.theme.ink.fade(shown));
        }
    }

    /// 판 위에 떠 있는 면. 그림자는 조금씩 큰 면을 겹쳐 그린다.
    fn float(&self, canvas: &mut dyn Canvas, rect: Rect, fade: f32) {
        let radius = self.dp(ROUND_S);
        for (grow, alpha) in [(3.0, 0.04), (2.0, 0.05), (1.0, 0.07)] {
            let shadow = rect.inset(-self.dp(grow)).shifted(0.0, self.dp(1.5));
            canvas.round_rect(shadow, radius + self.dp(grow), self.theme.shadow.fade(alpha * fade));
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
        let row = Rect::new(left, first.y.max(self.dp(TIGHT)), first.w + step.abs() * (count - 1.0), first.h);
        let row = row.scaled(mix(0.92, 1.0, grown));
        self.float(canvas, row.inset(-self.dp(TIGHT)), fade);
        for (i, text) in popup.texts.iter().enumerate() {
            let cell = Rect { x: first.x + step * i as f32, y: row.y, ..first };
            let chosen = i == popup.chosen;
            if chosen {
                canvas.round_rect(cell.inset(self.dp(TIGHT)), self.radius(), self.theme.ink.fade(fade));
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
            let kind = if long { self.label() } else { self.key_type(LETTER, false) };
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
