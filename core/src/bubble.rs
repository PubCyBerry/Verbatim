//! PC에서 말하는 동안 화면 아래에 뜨는 작은 창의 배치와 움직임. 휴대폰 앱에서 듣는 동안의 막대와 같은 모양이다.
//!
//! 창을 띄우고 옮기는 일은 운영체제마다 따로 한다. 길이의 단위는 dp이고, 그릴 때 화면의 배율을 곱한다.

use std::time::Duration;

use crate::{
    flow::{Track, Way},
    ipc::Level,
    keyboard::moving::Wave,
    paint::{Color, Colors, Face, Icon, Letters, Painter, Pose, Rect, Ruler, Style},
    say::{desk, keyboard, sheets, terms},
    spring::{COME, FADE_IN, FADE_OUT, LEAVE, MORPH, SNAP, TOUCH},
    wrap::{Line, wrap},
};

/// 막대의 높이와 폭, 글이 있을 때의 폭.
const LOW: f32 = 52.0;
const NARROW: f32 = 212.0;
const WIDE: f32 = 328.0;
/// 굳지 않은 글이 차지하는 높이.
const TAIL: f32 = 36.0;
const PAD: f32 = 20.0;
const ROUND: f32 = 36.0;
const BUTTON: f32 = 40.0;
const RADIUS: f32 = 26.0;
/// 파형 막대의 굵기, 간격, 가장 높은 것, 수.
const THICK: f32 = 3.0;
const STEP: f32 = 6.0;
const HIGH: f32 = 23.0;
const BARS: usize = 18;
/// 그림자가 그려지도록 둘레에 비워 두는 폭과, 아래에 비워 두는 높이.
pub const AROUND: f32 = 24.0;
pub const BELOW: f32 = 32.0;
/// 스프링이 목표를 지나칠 때까지 담으려고 창을 더 크게 잡는 비율.
const OVER: f32 = 1.04;
/// 나타나기 시작할 때의 크기.
const DOT: f32 = 0.2;
/// 남은 글을 보이는 가장 많은 줄.
const LINES: usize = 4;

/// 보일 것.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Show {
    Nothing,
    /// 듣는 중. 굳지 않은 글이 있으면 파형 위에 보인다.
    Listening(String),
    Busy,
    /// 칸에 적지 못하고 남은 글과 그 까닭.
    ///
    /// `puts`면 지금 칸에 적는 버튼도 둔다. 말한 글이 이미 칸에 있으면 두 번 적히므로 두지 않는다.
    Left {
        why: String,
        text: String,
        puts: bool,
    },
    /// 정리한 글로 바꾼 뒤 잠깐 보이는, 되돌리는 버튼.
    Undo,
    /// 할 일이 없는 알림.
    Told(String),
}

/// 누른 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Discard,
    Finish,
    /// 남은 글을 지금 칸에 적는다.
    Put,
    /// 정리하기 전의 글로 바꾼다.
    Undo,
    Copy,
    Close,
}

/// 줄을 나눈 글.
struct Words {
    letters: Letters,
    lines: Vec<Line>,
    face: Face,
    /// 줄의 높이와, 줄의 위에서 글자의 밑선까지(px).
    line: f32,
    baseline: f32,
}

impl Words {
    fn new(text: &str, face: Face, width: f32, most: usize, ruler: &mut dyn Ruler) -> Self {
        let measure = |text: &str, ruler: &mut dyn Ruler| {
            let letters = Letters::from(&*text.replace('\n', " "));
            let mut widths = Vec::new();
            ruler.widths(&letters, face, &mut widths);
            // 줄바꿈의 자리에는 빈칸을 두었다. 그 앞뒤를 따로 나눈다.
            let mut lines = Vec::new();
            let mut start = 0;
            for part in text.split('\n') {
                let end = start + part.encode_utf16().count();
                let wrapped = wrap(part, &widths[start..end], width + 0.5).into_iter();
                lines.extend(wrapped.map(|line| Line { start: line.start + start, end: line.end + start, ..line }));
                start = end + 1;
            }
            (letters, lines)
        };
        let (mut letters, mut lines) = measure(text, ruler);
        if lines.len() > most {
            // 넘치는 글은 말줄임표가 들어갈 때까지 뒤에서 한 글자씩 뺀다.
            let units: Vec<u16> = text.encode_utf16().take(lines[most - 1].end).collect();
            let mut kept = String::from_utf16_lossy(&units);
            while lines.len() > most && kept.pop().is_some() {
                (letters, lines) = measure(&format!("{}…", kept.trim_end()), ruler);
            }
        }
        let metrics = ruler.metrics(face);
        Self { letters, lines, face, line: metrics.line, baseline: metrics.baseline }
    }

    fn width(&self) -> f32 {
        self.lines.iter().map(|line| line.width).fold(0.0, f32::max)
    }

    fn height(&self) -> f32 {
        self.line * self.lines.len() as f32
    }

    fn draw(&self, painter: &mut dyn Painter, (left, top): (f32, f32), color: Color) {
        for (i, line) in self.lines.iter().enumerate() {
            let y = top + self.line * i as f32 + self.baseline;
            painter.glyphs(&self.letters, line.start..line.end, left, y, self.face, color);
        }
    }

    fn draw_middle(&self, painter: &mut dyn Painter, (middle, top): (f32, f32), color: Color) {
        self.draw(painter, (middle - self.width() / 2.0, top), color);
    }
}

/// `length`보다 짧지 않은 가장 가까운 짝수.
fn even(length: f32) -> f32 {
    (length / 2.0).ceil() * 2.0
}

/// 버튼 하나. 자리는 창의 아래 가운데에서 잰 px이다.
struct Button {
    press: Press,
    words: Option<Words>,
    rect: Rect,
}

/// 한 번에 보이는 내용. 바뀌면 앞의 것이 흐려지는 동안 함께 그린다.
struct Page {
    show: Show,
    /// 폭과 높이(px).
    size: (f32, f32),
    above: Option<Words>,
    text: Option<Words>,
    buttons: Vec<Button>,
    alpha: Track,
}

pub struct Bubble {
    colors: Colors,
    density: f32,
    page: Page,
    last: Option<Page>,
    width: Track,
    height: Track,
    /// 나타난 정도.
    scale: Track,
    alpha: Track,
    wave: Wave,
    /// 누르고 있는 버튼과 눌린 정도.
    held: Option<Press>,
    pressed: Track,
    /// 움직임을 줄이도록 설정했는지 여부.
    still: bool,
}

impl Bubble {
    pub fn new(colors: Colors, density: f32, still: bool) -> Self {
        let rest = Track::rest;
        let page = Page {
            show: Show::Nothing,
            size: (LOW * density, LOW * density),
            above: None,
            text: None,
            buttons: Vec::new(),
            alpha: rest(0.0),
        };
        Self {
            colors,
            density,
            page,
            last: None,
            width: rest(LOW * density),
            height: rest(LOW * density),
            scale: rest(DOT),
            alpha: rest(0.0),
            wave: Wave::default(),
            held: None,
            pressed: rest(1.0),
            still,
        }
    }

    pub fn shows(&self) -> &Show {
        &self.page.show
    }

    /// 입력의 크기가 왔다.
    pub fn hear(&mut self, level: Level, now: Duration) {
        self.wave.push(level, now.as_millis() as u64);
    }

    /// 보일 것을 바꾼다.
    pub fn show(&mut self, show: Show, now: Duration, ruler: &mut dyn Ruler) {
        self.turn(show, now, ruler);
        if self.still {
            let tracks = [&mut self.width, &mut self.height, &mut self.scale, &mut self.alpha, &mut self.page.alpha];
            tracks.into_iter().for_each(|track| *track = Track::rest(track.target()));
            self.last = None;
        }
    }

    fn turn(&mut self, show: Show, now: Duration, ruler: &mut dyn Ruler) {
        if show == self.page.show {
            return;
        }
        let spring = Way::Spring;
        let was = &self.page.show;
        if show == Show::Nothing {
            // 내용은 창과 함께 사라진다.
            self.page.show = show;
            self.scale.go(DOT, spring(LEAVE), now, now);
            self.alpha.go(0.0, Way::Ease(FADE_OUT.mul_f32(1.6)), now, now);
            return;
        }
        let appears = *was == Show::Nothing;
        // 굳지 않은 글만 달라지면 파형과 버튼은 그대로 두고 글만 바꾼다.
        let same = matches!((was, &show), (Show::Listening(_), Show::Listening(_)));
        let mut page = self.lay(show, ruler);
        if appears {
            self.wave.clear();
            (self.width, self.height) = (Track::rest(LOW * self.density), Track::rest(LOW * self.density));
            self.last = None;
            page.alpha = Track::rest(1.0);
        } else if same {
            page.alpha = self.page.alpha;
        } else {
            let mut last = std::mem::replace(&mut self.page.alpha, Track::rest(0.0));
            last.go(0.0, Way::Ease(FADE_OUT), now, now);
            page.alpha = Track::new(0.0, 1.0, Way::Ease(FADE_IN), now + FADE_OUT / 2);
            self.page.alpha = last;
        }
        self.width.go(page.size.0, spring(MORPH), now, now);
        self.height.go(page.size.1, spring(MORPH), now, now);
        self.scale.go(1.0, spring(COME), now, now);
        self.alpha.go(1.0, Way::Ease(FADE_IN), now, now);
        let last = std::mem::replace(&mut self.page, page);
        if !appears && !same {
            self.last = Some(last);
        }
        self.held = None;
    }

    fn lay(&self, show: Show, ruler: &mut dyn Ruler) -> Page {
        let dp = |length: f32| length * self.density;
        let label = Face { strong: true, ..Face::new(Style::Label) };
        let room = dp(WIDE - 2.0 * PAD);
        let (mut above, mut text, mut buttons) = (None, None, Vec::new());
        let round = |press, side: f32, size: (f32, f32)| {
            let x = side * (size.0 / 2.0 - dp(8.0 + ROUND / 2.0)) - dp(ROUND / 2.0);
            Button { press, words: None, rect: Rect::new(x, -dp(8.0 + ROUND), dp(ROUND), dp(ROUND)) }
        };
        let size = match &show {
            Show::Nothing => (dp(LOW), dp(LOW)),
            Show::Listening(tail) if tail.is_empty() => (dp(NARROW), dp(LOW)),
            Show::Listening(tail) => {
                // 방금 한 말이 중요하므로, 길면 앞을 뺀다.
                let tail = tail.replace('\n', " ");
                let mut tail = tail.as_str();
                let mut words = Words::new(tail, Face::new(Style::Body), f32::INFINITY, 1, ruler);
                while words.width() > room
                    && let Some((_, rest)) = tail.split_once(' ')
                {
                    tail = rest;
                    words = Words::new(tail, Face::new(Style::Body), f32::INFINITY, 1, ruler);
                }
                let width = (words.width() + dp(2.0 * PAD)).clamp(dp(NARROW), dp(WIDE));
                text = Some(words);
                (width, dp(LOW + TAIL))
            }
            Show::Busy => {
                text = Some(Words::new(keyboard::arranging(), Face::new(Style::Label), room, 1, ruler));
                (dp(NARROW), dp(LOW))
            }
            Show::Told(why) => {
                let words = Words::new(why, Face::new(Style::Label), room, LINES, ruler);
                let size = (words.width() + dp(2.0 * PAD), words.height() + dp(LOW) - words.line);
                text = Some(words);
                (size.0.max(dp(LOW)), size.1)
            }
            Show::Undo => {
                let words = Words::new(terms::undo(), label, f32::INFINITY, 1, ruler);
                let (width, edge) = (even(words.width() + dp(36.0)), dp((LOW - ROUND) / 2.0));
                let rect = Rect::new(-width / 2.0, -dp(LOW) + edge, width, dp(ROUND));
                buttons.push(Button { press: Press::Undo, words: Some(words), rect });
                (width + 2.0 * edge, dp(LOW))
            }
            Show::Left { why, text: left, puts } => {
                let why = Words::new(why, Face::new(Style::Label), room, 2, ruler);
                let left = Words::new(left, Face::new(Style::Body), room, LINES, ruler);
                let mut x = dp(PAD - WIDE / 2.0);
                let puts = puts.then(|| (Press::Put, desk::type_here()));
                for (press, name) in
                    puts.into_iter().chain([(Press::Copy, desk::copy()), (Press::Close, sheets::close())])
                {
                    let words = Words::new(name, label, f32::INFINITY, 1, ruler);
                    let width = words.width() + dp(36.0);
                    let rect = Rect::new(x, -dp(14.0 + BUTTON), width, dp(BUTTON));
                    buttons.push(Button { press, words: Some(words), rect });
                    x += width + dp(8.0);
                }
                let height = dp(14.0 + 6.0 + 12.0 + BUTTON + 14.0) + why.height() + left.height();
                (above, text) = (Some(why), Some(left));
                (dp(WIDE), height)
            }
        };
        // 가운데에서 재므로 폭이 짝수여야 양 끝이 화면의 점에 맞는다. 아니면 끝이 흐려 보인다.
        let size = (even(size.0), size.1.round());
        if matches!(show, Show::Listening(_)) {
            buttons = vec![round(Press::Discard, -1.0, size), round(Press::Finish, 1.0, size)];
        }
        Page { show, size, above, text, buttons, alpha: Track::rest(1.0) }
    }

    /// 창의 크기(px). 움직이는 동안에는 앞뒤의 크기가 모두 들어간다. 창의 아래 가운데를 화면의 정한 자리에 맞춘다.
    pub fn bounds(&self, now: Duration) -> (u32, u32) {
        let most = |track: &Track| {
            if now < track.end() { track.at(now).at.max(track.target()) * OVER } else { track.target() }
        };
        let around = self.density * AROUND;
        // 듣는 동안에는 굳지 않은 글이 수시로 나타나고 없어진다. 그때마다 창의 크기를 바꾸면 한 프레임씩 어긋나 보이므로, 글이 있을 때의
        // 크기를 미리 잡아 둔다.
        let hears = matches!(self.page.show, Show::Listening(_));
        let least = if hears { (WIDE, LOW + TAIL) } else { (0.0, 0.0) };
        let least = (least.0 * self.density * OVER, least.1 * self.density * OVER);
        let height = most(&self.height).max(least.1) + around + self.density * BELOW;
        (even(most(&self.width).max(least.0) + 2.0 * around) as u32, height.ceil() as u32)
    }

    /// 창이 다 사라졌는지 여부.
    pub fn is_gone(&self, now: Duration) -> bool {
        self.page.show == Show::Nothing && now >= self.alpha.end()
    }

    /// 움직이고 있어 다음 프레임을 바로 그려야 하는지 여부.
    pub fn moves(&self, now: Duration) -> bool {
        let tracks = [&self.width, &self.height, &self.scale, &self.alpha, &self.page.alpha, &self.pressed];
        tracks.into_iter().any(|track| now < track.end())
            || self.last.as_ref().is_some_and(|last| now < last.alpha.end())
    }

    /// 움직이지 않아도 다시 그려야 하는 시각. 파형은 소리가 올 때마다 몇 번만 그린다.
    pub fn wake(&self) -> Option<Duration> {
        let hears = matches!(self.page.show, Show::Listening(_));
        self.wave.wake().filter(|_| hears).map(Duration::from_millis)
    }

    /// 창의 왼쪽 위에서 잰 자리에 있는 버튼.
    pub fn hit(&self, x: f32, y: f32, (width, height): (u32, u32)) -> Option<Press> {
        let (x, y) = (x - width as f32 / 2.0, y - (height as f32 - self.density * BELOW));
        let grow = self.density * 4.0;
        self.page.buttons.iter().find(|button| button.rect.inset(-grow).contains(x, y)).map(|button| button.press)
    }

    /// 버튼을 누르기 시작했거나 놓았다.
    pub fn press(&mut self, press: Option<Press>, now: Duration) {
        if press.is_some() {
            self.held = press;
        }
        self.pressed.go(
            if press.is_some() { 0.92 } else { 1.0 },
            Way::Spring(if press.is_some() { TOUCH } else { SNAP }),
            now,
            now,
        );
    }

    pub fn draw(&mut self, now: Duration, (width, height): (u32, u32), painter: &mut dyn Painter) {
        self.wave.tick(now.as_millis() as u64);
        let (middle, bottom) = (width as f32 / 2.0, height as f32 - self.density * BELOW);
        let (w, h) = (self.width.at(now).at, self.height.at(now).at);
        let pill = Rect::new(middle - w / 2.0, bottom - h, w, h);
        let alpha = self.alpha.at(now).at;
        let pose = Pose { scale: self.scale.at(now).at, pivot: (middle, bottom), alpha, ..Pose::default() };
        let this = &*self;
        painter.posed(pose, None, &mut |painter| {
            let radius = (RADIUS * this.density).min(h / 2.0);
            painter.raised(pill, radius, this.colors.pill, this.colors.shadow_only());
            painter.posed(Pose::default(), Some(pill), &mut |painter| {
                for page in this.last.iter().chain([&this.page]) {
                    this.draw_page(page, now, (middle, bottom), painter);
                }
            });
        });
        if self.last.as_ref().is_some_and(|last| now >= last.alpha.end()) {
            self.last = None;
        }
    }

    fn draw_page(&self, page: &Page, now: Duration, (middle, bottom): (f32, f32), painter: &mut dyn Painter) {
        // 면이 내용보다 좁거나 낮은 동안에는 가장자리에서 잘려 보이므로, 거의 다 커졌을 때 나타난다.
        let grown = |track: &Track, size: f32| ((track.at(now).at / size - 0.82) / 0.14).clamp(0.0, 1.0);
        let (wide, tall) = (grown(&self.width, page.size.0), grown(&self.height, page.size.1));
        // 듣는 동안의 파형과 버튼은 아래에 있어 높이가 달라져도 잘리지 않는다. 글만 높이를 따른다.
        let hears = page.buttons.iter().any(|button| button.press == Press::Finish);
        let alpha = page.alpha.at(now).at * if hears { wide } else { wide.min(tall) };
        if alpha <= 0.0 {
            return;
        }
        let (dp, colors) = (|length: f32| length * self.density, &self.colors);
        painter.posed(Pose { alpha, ..Pose::default() }, None, &mut |painter| {
            // 사라지는 동안의 내용은 `show`가 비어 있어도 버튼과 글로 안다.
            if hears {
                self.draw_wave((middle, bottom - dp(LOW / 2.0)), painter);
                if let Some(text) = &page.text {
                    text.draw_middle(painter, (middle, bottom - page.size.1 + dp(12.0)), colors.on_pill_2.fade(tall));
                }
            } else if let Some(why) = &page.above {
                let (left, top) = (middle - page.size.0 / 2.0 + dp(PAD), bottom - page.size.1 + dp(14.0));
                why.draw(painter, (left, top), colors.on_pill_2);
                if let Some(text) = &page.text {
                    text.draw(painter, (left, top + why.height() + dp(6.0)), colors.on_pill);
                }
            } else if let Some(text) = &page.text {
                let top = bottom - page.size.1 / 2.0 - text.height() / 2.0;
                text.draw_middle(painter, (middle, top), colors.on_pill_2);
            }
            for button in &page.buttons {
                self.draw_button(button, now, (middle, bottom), painter);
            }
        });
    }

    fn draw_button(&self, button: &Button, now: Duration, at: (f32, f32), painter: &mut dyn Painter) {
        let rect = button.rect.shifted(at.0, at.1);
        let alone = matches!(self.page.show, Show::Left { puts: false, .. }) && button.press == Press::Copy;
        let main = alone || matches!(button.press, Press::Finish | Press::Put);
        let (ground, ink) = match main {
            true => (self.colors.on_pill, self.colors.pill),
            false => (self.colors.pill_fill, self.colors.on_pill),
        };
        let scale = if self.held == Some(button.press) { self.pressed.at(now).at } else { 1.0 };
        painter.posed(Pose { scale, pivot: rect.center(), ..Pose::default() }, None, &mut |painter| {
            painter.fill(rect, rect.h / 2.0, ground);
            match &button.words {
                Some(words) => {
                    let (x, y) = rect.center();
                    words.draw_middle(painter, (x, y - words.height() / 2.0), ink);
                }
                None => {
                    let icon = if main { Icon::Check } else { Icon::Close };
                    painter.icon(icon, rect.center(), 20.0 * self.density, 0.0, ink);
                }
            }
        });
    }

    fn draw_wave(&self, (middle, cy): (f32, f32), painter: &mut dyn Painter) {
        let dp = |length: f32| length * self.density;
        // 마지막 막대의 뒤에는 사이를 두지 않아야 두 버튼의 가운데에 온다.
        let (room, tall) = (dp(STEP * BARS as f32 - (STEP - THICK)), dp(HIGH + THICK));
        // 폭이 홀수라 정확히 가운데에 두면 막대가 화면의 점 사이에 걸려 번진다. 반 점까지 비켜 놓는다.
        let clip = Rect::new((middle - room / 2.0).round(), cy - tall / 2.0, room, tall);
        painter.posed(Pose::default(), Some(clip), &mut |painter| {
            // 소리가 오기 전의 자리는 조용한 것과 같은 점으로 채운다.
            let heard: Vec<_> = self.wave.bars().take(BARS + 2).collect();
            let next = heard.last().map_or(0.0, |(slot, ..)| slot + 1.0);
            let quiet = (0..BARS + 2 - heard.len()).map(|i| (next + i as f32, 0.0, false));
            for (slot, height, voice) in heard.into_iter().chain(quiet) {
                let x = clip.x + clip.w - dp(THICK) - dp(STEP) * slot;
                let tall = dp(if voice { height * HIGH + THICK } else { THICK });
                let ink = self.colors.on_pill.fade(if voice { 1.0 } else { 0.45 });
                painter.fill(Rect::new(x, cy - tall / 2.0, dp(THICK), tall), dp(THICK) / 2.0, ink);
            }
            let end = Rect { w: dp(18.0), ..clip };
            painter.shade(end, true, self.colors.pill, self.colors.pill.fade(0.0));
        });
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::*;
    use crate::paint::{Bounds, LayerId, Letter, Metrics, Shadow, Spot, Tint};

    /// 글자마다 폭이 10이고 줄의 높이가 20인 글꼴.
    struct Even;

    impl Ruler for Even {
        fn metrics(&mut self, _: Face) -> Metrics {
            Metrics { em: 10.0, line: 20.0, baseline: 15.0, fonts: 0 }
        }

        fn widths(&mut self, text: &Letters, _: Face, out: &mut Vec<f32>) {
            out.extend(text.units().iter().map(|_| 10.0));
        }

        fn block(&mut self, _: &Letters, _: f32, _: Face) -> Bounds {
            Bounds { height: 20.0, end: (0.0, 0.0) }
        }

        fn block_letter(&mut self, _: &Letters, _: f32, _: Face, _: (f32, f32)) -> Letter {
            Letter { start: 0, near: 0, hit: false }
        }

        fn block_spots(&mut self, _: &Letters, _: f32, _: Face, _: Range<usize>, _: &mut Vec<Spot>) {}
    }

    /// 그린 아이콘의 불투명도만 모은다.
    #[derive(Default)]
    struct Icons {
        alpha: Vec<f32>,
        icons: Vec<f32>,
    }

    impl Painter for Icons {
        fn fill(&mut self, _: Rect, _: f32, _: Color) {}
        fn raised(&mut self, _: Rect, _: f32, _: Color, _: Shadow) {}
        fn shade(&mut self, _: Rect, _: bool, _: Color, _: Color) {}
        fn icon(&mut self, _: Icon, _: (f32, f32), _: f32, _: f32, _: Color) {
            self.icons.push(self.alpha.iter().product());
        }
        fn glyphs(&mut self, _: &Letters, _: Range<usize>, _: f32, _: f32, _: Face, _: Color) {}
        fn block(&mut self, _: &Letters, _: f32, _: (f32, f32), _: Face, _: &[Tint]) {}
        fn posed(&mut self, pose: Pose, _: Option<Rect>, draw: &mut dyn FnMut(&mut dyn Painter)) {
            self.alpha.push(pose.alpha);
            draw(self);
            self.alpha.pop();
        }
        fn layer(&mut self, _: LayerId) {}
    }

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn left() -> Show {
        Show::Left {
            why: "커서가 옮겨졌습니다".into(), text: "가나다 라마바 사아자 ".repeat(30), puts: true
        }
    }

    fn settled(show: Show) -> (Bubble, Duration, (u32, u32)) {
        let mut bubble = Bubble::new(Colors::LIGHT, 1.0, false);
        bubble.show(show, ms(0), &mut Even);
        let now = ms(3000);
        assert!(!bubble.moves(now));
        let bounds = bubble.bounds(now);
        (bubble, now, bounds)
    }

    #[test]
    fn it_comes_from_a_dot_and_leaves() {
        let mut bubble = Bubble::new(Colors::LIGHT, 1.0, false);
        assert!(bubble.is_gone(ms(0)));
        bubble.show(Show::Listening(String::new()), ms(0), &mut Even);
        assert!(bubble.moves(ms(1)) && bubble.scale.at(ms(0)).at < 0.3 && !bubble.is_gone(ms(1)));
        bubble.show(Show::Nothing, ms(2000), &mut Even);
        assert!(!bubble.is_gone(ms(2010)));
        assert!(bubble.is_gone(ms(3000)) && !bubble.moves(ms(3000)));
    }

    #[test]
    fn it_does_not_move_when_the_user_wants_it_still() {
        let mut bubble = Bubble::new(Colors::LIGHT, 1.0, true);
        for show in [Show::Listening(String::new()), left(), Show::Busy] {
            bubble.show(show, ms(10), &mut Even);
            assert!(!bubble.moves(ms(10)) && !bubble.is_gone(ms(10)));
            assert_eq!((bubble.scale.at(ms(10)).at, bubble.page.alpha.at(ms(10)).at), (1.0, 1.0));
        }
        bubble.show(Show::Nothing, ms(10), &mut Even);
        assert!(bubble.is_gone(ms(10)));
    }

    #[test]
    fn the_window_holds_the_pill_while_it_changes() {
        let mut bubble = Bubble::new(Colors::LIGHT, 1.5, false);
        let shows = [Show::Listening(String::new()), Show::Listening("회의실이고".into()), left(), Show::Busy];
        for (i, show) in shows.into_iter().enumerate() {
            let start = ms(i as u64 * 200);
            bubble.show(show, start, &mut Even);
            for later in 0..200 {
                let now = start + ms(later);
                let (width, height) = bubble.bounds(now);
                assert!(bubble.width.at(now).at <= width as f32 && bubble.height.at(now).at <= height as f32);
            }
        }
    }

    #[test]
    fn the_window_keeps_its_size_while_listening() {
        let mut bubble = Bubble::new(Colors::LIGHT, 1.0, false);
        bubble.show(Show::Listening(String::new()), ms(0), &mut Even);
        let size = bubble.bounds(ms(1000));
        for (i, tail) in ["회의실이고", "", "가나다라마바사아자차카타파하 가나다라", ""].into_iter().enumerate()
        {
            let start = ms(1000 + i as u64 * 300);
            bubble.show(Show::Listening(tail.into()), start, &mut Even);
            assert!((0..300).all(|later| bubble.bounds(start + ms(later)) == size), "{tail}");
        }
    }

    #[test]
    fn every_button_is_where_it_is_drawn() {
        let (bubble, _, bounds) = settled(Show::Listening(String::new()));
        let y = bounds.1 as f32 - BELOW - LOW / 2.0;
        let middle = bounds.0 as f32 / 2.0;
        let (first, last) = (middle - NARROW / 2.0 + 26.0, middle + NARROW / 2.0 - 26.0);
        assert_eq!(bubble.hit(first, y, bounds), Some(Press::Discard));
        assert_eq!(bubble.hit(last, y, bounds), Some(Press::Finish));
        assert_eq!(bubble.hit(bounds.0 as f32 / 2.0, y, bounds), None);

        let (bubble, _, bounds) = settled(left());
        let mut found: Vec<_> =
            (0..bounds.0).filter_map(|x| bubble.hit(x as f32, bounds.1 as f32 - BELOW - 30.0, bounds)).collect();
        found.dedup();
        assert_eq!(found, [Press::Put, Press::Copy, Press::Close]);
        assert!(bubble.page.buttons.iter().all(|button| button.rect.x + button.rect.w <= (WIDE / 2.0) - 8.0));

        // 말한 글이 이미 칸에 있으면 또 적게 하지 않는다.
        let (bubble, ..) = settled(Show::Left { why: "까닭".into(), text: "글".into(), puts: false });
        let presses: Vec<_> = bubble.page.buttons.iter().map(|button| button.press).collect();
        assert_eq!(presses, [Press::Copy, Press::Close]);
        let (bubble, _, bounds) = settled(Show::Undo);
        let y = bounds.1 as f32 - BELOW - LOW / 2.0;
        assert_eq!(bubble.hit(bounds.0 as f32 / 2.0, y, bounds), Some(Press::Undo));
        assert!(bounds.0 as f32 <= NARROW);
    }

    #[test]
    fn the_buttons_stay_while_the_text_comes() {
        let mut bubble = Bubble::new(Colors::LIGHT, 1.0, false);
        bubble.show(Show::Listening(String::new()), ms(0), &mut Even);
        bubble.show(Show::Listening("회의실이고".into()), ms(2000), &mut Even);
        for later in 0..300 {
            let mut seen = Icons::default();
            let now = ms(2000 + later);
            bubble.draw(now, bubble.bounds(now), &mut seen);
            assert_eq!(seen.icons, [1.0, 1.0], "at {later} ms");
        }
    }

    #[test]
    fn long_text_is_cut() {
        let (bubble, ..) = settled(left());
        let text = bubble.page.text.as_ref().unwrap();
        assert_eq!(text.lines.len(), LINES);
        assert_eq!(text.letters.units().last(), Some(&(u32::from('…') as u16)));
        // 굳지 않은 글은 방금 한 말이 남는다.
        let (bubble, ..) = settled(Show::Listening(format!("{}끝", "가나다라 ".repeat(20))));
        let text = bubble.page.text.as_ref().unwrap();
        assert!(text.width() <= WIDE - 2.0 * PAD);
        assert_eq!(text.letters.units().last(), Some(&(u32::from('끝') as u16)));
    }

    /// 그린 면만 모은다.
    #[derive(Default)]
    struct Faces(Vec<Rect>);

    impl Painter for Faces {
        fn fill(&mut self, rect: Rect, _: f32, _: Color) {
            self.0.push(rect);
        }
        fn raised(&mut self, rect: Rect, _: f32, _: Color, _: Shadow) {
            self.0.push(rect);
        }
        fn shade(&mut self, _: Rect, _: bool, _: Color, _: Color) {}
        fn icon(&mut self, _: Icon, _: (f32, f32), _: f32, _: f32, _: Color) {}
        fn glyphs(&mut self, _: &Letters, _: Range<usize>, _: f32, _: f32, _: Face, _: Color) {}
        fn block(&mut self, _: &Letters, _: f32, _: (f32, f32), _: Face, _: &[Tint]) {}
        fn posed(&mut self, _: Pose, _: Option<Rect>, draw: &mut dyn FnMut(&mut dyn Painter)) {
            draw(self);
        }
        fn layer(&mut self, _: LayerId) {}
    }

    /// 배율이 어떻든 면의 끝은 화면의 점에 맞고, 파형은 반 점 안에서 두 버튼의 가운데에 있다.
    #[test]
    fn the_edges_are_sharp_and_the_wave_is_in_the_middle() {
        let told = Show::Told("비밀번호 칸에는 적지 않습니다".into());
        let shows = [
            Show::Listening(String::new()),
            Show::Listening("가나다 라마바사 아자차".into()),
            Show::Busy,
            left(),
            told,
        ];
        for density in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for show in &shows {
                let mut bubble = Bubble::new(Colors::LIGHT, density, false);
                bubble.show(show.clone(), ms(0), &mut Even);
                let (now, mut faces) = (ms(3000), Faces::default());
                let bounds = bubble.bounds(now);
                bubble.draw(now, bounds, &mut faces);
                let (pill, rest) = faces.0.split_first().expect("the pill is drawn");
                for edge in [pill.x, pill.x + pill.w] {
                    assert!((edge - edge.round()).abs() < 0.01, "{show:?} at {density}: {pill:?}");
                }
                if !matches!(show, Show::Listening(_)) {
                    continue;
                }
                // 보이지 않는 곳에 있는 막대는 뺀다.
                let least = pill.center().0 - STEP * BARS as f32 * density / 2.0;
                let (bars, buttons): (Vec<Rect>, Vec<Rect>) =
                    rest.iter().copied().partition(|rect| rect.w < ROUND * density / 2.0);
                let first = bars.iter().map(|bar| bar.x).filter(|&x| x > least).fold(f32::MAX, f32::min);
                let last = bars.iter().map(|bar| bar.x + bar.w).fold(0.0, f32::max);
                let [discard, finish] = buttons[..] else { panic!("{buttons:?}") };
                let gaps = (first - discard.x - discard.w, finish.x - last);
                assert!((gaps.0 - gaps.1).abs() < 1.1, "{show:?} at {density}: {gaps:?}");
                // 막대의 폭이 정수인 배율에서는 막대도 번지지 않는다.
                if density.fract() == 0.0 {
                    assert!(
                        bars.iter().all(|bar| (bar.x - bar.x.round()).abs() < 0.01),
                        "{show:?} at {density}: {bars:?}"
                    );
                }
            }
        }
    }

    /// 정리하며 나눈 줄이 한 줄로 이어지면 무엇을 복사하는지 알 수 없다.
    #[test]
    fn lines_of_the_text_that_is_left_stay_apart() {
        let height = |text: &str| settled(Show::Left { why: "까닭".into(), text: text.into(), puts: false }).2.1;
        let line = height("가 나") - height("가");
        assert_eq!(line, 0);
        assert!(height("가\n나") > height("가"));
        assert_eq!(height("가\n나\n다") - height("가\n나"), height("가\n나") - height("가"));
    }
}
