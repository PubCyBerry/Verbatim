//! 글 위의 소리 줄. 녹음하는 중임을 적고, 저장한 소리를 듣거나 멈춘다.
//!
//! 글과 함께 스크롤된다. 위에 고정하면 가로로 든 화면에서 글이 보이는 높이가 그만큼 준다. 누르면 페이지가 `Act::Own("play", 0)`을
//! 받는다.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use verbatim_core::{
    fmt,
    ipc::Command,
    paint::{Colors, Icon, Letters, Metrics, Painter, Rect},
    play::{Play, Playing},
};

use crate::{
    data::Data,
    item::{Act, Enter, Id, Item, Live, Look, Node, Order, Press, Role},
    page::{Line, Room},
    stage::{Next, Time},
    widgets::{CAPTION, LABEL, NUMBER, REACH, Side, Words},
};

/// 버튼의 보이는 높이(dp). 눌리는 높이는 [`REACH`]다.
const HEIGHT: f32 = 36.0;

/// 소리 줄에 보일 것.
#[derive(Clone, Debug, PartialEq)]
pub enum Sound {
    /// 말하고 있지만 소리를 적지 않는다. 자리만 비워 둔다.
    Silent,
    /// 말하는 소리를 저장하고 있다.
    Taping,
    /// 함께 저장한 소리.
    Saved {
        length_ms: u64,
        /// 듣고 있거나 듣다가 멈춘 자리.
        heard: Option<Heard>,
    },
}

/// 소리를 들은 자리.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub at_ms: u64,
    /// `at_ms`를 듣고 있던 때. 멈췄으면 `None`.
    pub since: Option<Time>,
}

impl Heard {
    fn at(self, now: Time, length: u64) -> u64 {
        let passed = self.since.map_or(0, |since| now.saturating_sub(since).as_millis() as u64);
        (self.at_ms + passed).min(length)
    }
}

/// 듣는 자리를 화면의 시계로 옮긴 것. 같은 것을 들을 때는 처음 옮긴 값을 계속 쓴다. 배치할 때마다 옮기면 그때마다 다시 그린다.
#[derive(Default)]
pub struct Ear(Option<(Playing, Heard)>);

impl Ear {
    fn hear(&mut self, playing: Playing, data: &Data, now: Time) -> Heard {
        let known = self.0.filter(|(known, _)| *known == playing);
        let heard = || Heard { at_ms: playing.at(data.calendar.now()), since: playing.since.map(|_| now) };
        self.0.insert(known.unwrap_or_else(|| (playing, heard()))).1
    }

    /// 기록 `id`의 위에 보일 것. 소리가 없거나 기록을 아직 받지 못했으면 `None`이다.
    pub fn sound(&mut self, id: u64, tape_ms: u64, data: &Data, now: Time) -> Option<Sound> {
        let playing = data.state.playing.filter(|playing| playing.record == id);
        let heard = playing.map(|playing| self.hear(playing, data, now));
        (tape_ms > 0).then_some(Sound::Saved { length_ms: tape_ms, heard })
    }
}

/// 소리 줄을 눌렀을 때 하는 일. 소리 줄의 것이 아니면 `None`.
pub fn act(name: &str, record: u64, data: &Data) -> Option<Vec<Act>> {
    let play = match data.state.playing.filter(|playing| playing.record == record) {
        Some(Playing { since: Some(_), .. }) => Play::Pause,
        Some(_) => Play::Resume,
        None => Play::From { record, at_ms: 0 },
    };
    (name == "play").then(|| vec![Act::Do(Order::Ask(Command::Play(play)))])
}

/// 줄을 놓고 그 높이를 돌려준다. `top`은 내용의 맨 위에서 잰다.
///
/// 말하는 동안과 마친 뒤의 높이가 같다. 다르면 마칠 때 읽던 글이 움직인다.
pub fn place(sound: &Sound, top: f32, room: &mut Room, items: &mut Vec<Item>) -> f32 {
    let (left, width) = room.column();
    match sound {
        Sound::Silent => room.dp(REACH).max(shown(room)),
        Sound::Taping => {
            let words = Words::new("녹음 저장 중", CAPTION, width, room);
            let height = room.dp(REACH).max(shown(room)).max(words.height());
            let at = (left, top + (height - words.height()) / 2.0);
            items.push(note(Id::one("taping"), "녹음 저장 중", words, at, room));
            height
        }
        Sound::Saved { length_ms, heard } => {
            let button = play(*length_ms, *heard, (left, top, width), room);
            let height = button.rect.h;
            items.push(button);
            height
        }
    }
}

/// 버튼의 보이는 높이. 글자가 커지면 늘어난다.
fn shown(room: &mut Room) -> f32 {
    room.dp(HEIGHT).max(room.metrics(NUMBER).line + room.dp(8.0))
}

/// 누를 수 없는 작은 글.
fn note(id: Id, text: &str, words: Words, at: (f32, f32), room: &Room) -> Item {
    let (width, color) = (words.width(), room.colors.ink_2);
    let rect = Rect::new(at.0, at.1, width, words.height());
    let look = Look::paint(|painter| words.draw(painter, (0.0, 0.0), width, Side::Start, color));
    Item { enter: Enter::Fade, ..Item::new(id, rect, look).node(Role::Text, text) }
}

/// 누르면 듣고, 듣는 중에 누르면 멈추는 버튼. 듣는 동안에도 폭이 같다.
fn play(length: u64, heard: Option<Heard>, (left, top, width): (f32, f32, f32), room: &mut Room) -> Item {
    let (start, end, gap, icon) = (room.dp(12.0), room.dp(16.0), room.dp(8.0), room.dp(18.0));
    let whole = fmt::clock(length);
    let (total, slash) = (room.line(&whole, NUMBER), room.line("/", NUMBER));
    let line = room.line("녹음 듣기", LABEL);
    let inner = (line.width + gap + total.width).max(total.width * 2.0 + slash.width + gap);
    let wide = (start + icon + gap + inner + end).min(width).ceil();
    let (text, numbers) = (room.metrics(LABEL), room.metrics(NUMBER));
    let shown = shown(room);
    let tall = room.dp(REACH).max(shown);
    // 숫자의 폭이 모두 같아 흐르는 시각의 폭은 자릿수로 정해진다.
    let widths = [0, 600_000, 3_600_000].map(|ms| room.line(&fmt::clock(ms), NUMBER).width);
    let playing = heard.is_some_and(|heard| heard.since.is_some());
    // 화면 낭독기는 무엇을 하는 버튼인지와 길이를 이름으로 읽는다.
    let spoken =
        if playing { "듣기 멈추기".to_owned() } else { format!("녹음 듣기, {}", fmt::duration(length)) };
    let value = heard.map(|heard| format!("{} / {whole}", fmt::clock(heard.at(room.now, length))));
    let look = Pill {
        line,
        total,
        slash,
        widths,
        heard,
        length,
        size: (wide, tall, shown),
        pads: (start, gap, icon),
        metrics: (text, numbers),
        colors: room.colors,
    };
    let rect = Rect::new(left, top, wide, tall);
    let item = Item::new(Id::one("play"), rect, Look::Live(Rc::new(look))).act(Act::Own("play", 0), Press::Small);
    let node = Node { value, ..Node::new(Role::Button, spoken) };
    Item { node: Some(node), glides: false, enter: Enter::Fade, ..item }
}

/// 듣는 버튼의 모습. 듣는 동안에는 1초에 한 번 다시 그린다.
struct Pill {
    line: Line,
    total: Line,
    slash: Line,
    /// "0:00", "00:00", "0:00:00"의 폭.
    widths: [f32; 3],
    heard: Option<Heard>,
    length: u64,
    /// 폭, 눌리는 높이, 보이는 높이.
    size: (f32, f32, f32),
    /// 왼쪽의 빈 곳, 사이, 아이콘의 크기.
    pads: (f32, f32, f32),
    /// 글과 수.
    metrics: (Metrics, Metrics),
    colors: Colors,
}

impl Live for Pill {
    fn version(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self.line.letters.id(), self.length, self.heard.map(|heard| (heard.at_ms, heard.since))).hash(&mut hasher);
        let (wide, tall, shown) = self.size;
        [wide, tall, shown, self.pads.2, self.metrics.0.em].map(f32::to_bits).hash(&mut hasher);
        (self.metrics.0.fonts, self.colors.surface.0, self.colors.ink.0).hash(&mut hasher);
        hasher.finish()
    }

    fn next(&self, now: Time) -> Next {
        let Some((heard, since)) = self.heard.and_then(|heard| Some((heard, heard.since?))) else { return Next::Rest };
        let at = heard.at(now, self.length);
        // 끝까지 들으면 앱이 멈춘 것을 알린다.
        if at >= self.length {
            return Next::Rest;
        }
        Next::At(since + Time::from_millis((at / 1000 + 1) * 1000 - heard.at_ms))
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let ((wide, tall, shown), (start, gap, icon), colors) = (self.size, self.pads, self.colors);
        painter.fill(Rect::new(0.0, (tall - shown) / 2.0, wide, shown), shown / 2.0, colors.surface);
        let playing = self.heard.is_some_and(|heard| heard.since.is_some());
        let glyph = if playing { Icon::Pause } else { Icon::Play };
        painter.icon(glyph, (start + icon / 2.0, tall / 2.0), icon, 0.0, colors.ink);
        let baseline = |metrics: Metrics| (tall - metrics.line) / 2.0 + metrics.baseline;
        let (text, numbers) = (baseline(self.metrics.0), baseline(self.metrics.1));
        let mut write = |letters: &Letters, x, y, face, color| {
            painter.glyphs(letters, 0..letters.units().len(), x, y, face, color);
        };
        let x = start + icon + gap;
        let Some(heard) = self.heard else {
            write(&self.line.letters, x, text, LABEL, colors.ink);
            return write(&self.total.letters, x + self.line.width + gap, numbers, NUMBER, colors.ink_3);
        };
        let at = heard.at(now, self.length);
        write(&Letters::from(fmt::clock(at).as_str()), x, numbers, NUMBER, colors.ink);
        let slash = x + self.widths[usize::from(at >= 600_000) + usize::from(at >= 3_600_000)] + gap / 2.0;
        write(&self.slash.letters, slash, numbers, NUMBER, colors.ink_3);
        write(&self.total.letters, slash + self.slash.width + gap / 2.0, numbers, NUMBER, colors.ink_3);
    }
}

#[cfg(test)]
mod tests;
