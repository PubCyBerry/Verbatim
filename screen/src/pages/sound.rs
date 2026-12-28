//! 글 위의 소리 줄. 녹음하는 중임을 적고, 저장한 소리를 듣거나 멈추고, 받아쓰는 음성 파일의 진행을 보인다.
//!
//! 글과 함께 스크롤된다. 위에 고정하면 가로로 든 화면에서 글이 보이는 높이가 그만큼 준다. 누르면 페이지가 `Act::Own("play", 0)`이나
//! `Act::Own("stop-import", 0)`을 받는다.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use verbatim_core::{
    catalog, fmt,
    import::{Importing, Origin, Step},
    ipc::Command,
    paint::{Colors, Icon, Letters, Metrics, Painter, Rect},
    play::{Play, Playing},
};

use crate::{
    data::Data,
    item::{Act, Enter, Id, Item, Live, Look, Node, Order, Press, Role},
    page::{Line, Room},
    stage::{Next, Time},
    widgets::{Button, CAPTION, LABEL, NUMBER, REACH, Side, Words, shortened},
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
    /// 함께 저장한 소리. `name`은 받아쓴 음성 파일의 이름이다.
    Saved {
        name: Option<String>,
        length_ms: u64,
        /// 듣고 있거나 듣다가 멈춘 자리.
        heard: Option<Heard>,
        /// 파일을 여기까지만 받아썼으면 그 자리.
        until_ms: Option<u64>,
    },
    /// 받아쓴 음성 파일의 소리를 남기지 않았다. 무엇을 받아썼는지만 적는다.
    Read { name: String, until_ms: Option<u64> },
    /// 음성 파일을 받아쓰고 있다.
    Importing {
        file: Importing,
        /// 다 받아쓴 뒤에 화자를 나눌지 여부.
        speakers: bool,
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

    /// 기록 `id`의 위에 보일 것. 기록을 아직 받지 못했으면 `file`과 `tape_ms`가 비어 있다.
    pub fn sound(&mut self, id: u64, file: Option<&Origin>, tape_ms: u64, data: &Data, now: Time) -> Option<Sound> {
        let state = &data.state;
        if let Some(file) = state.importing.as_ref().filter(|file| file.record == id) {
            let speakers = state.settings.diarize && state.model(catalog::DIARIZER).file.installed;
            return Some(Sound::Importing { file: file.clone(), speakers });
        }
        let name = file.map(|file| title(&file.name).to_owned());
        let until_ms = file.filter(|file| !file.done).map(|file| file.done_ms);
        if tape_ms == 0 {
            return name.map(|name| Sound::Read { name, until_ms });
        }
        let heard = state.playing.filter(|playing| playing.record == id).map(|playing| self.hear(playing, data, now));
        Some(Sound::Saved { name, length_ms: tape_ms, heard, until_ms })
    }
}

/// 파일의 이름. 다른 앱이 이름을 알려 주지 않으면 비어 있다.
fn title(name: &str) -> &str {
    if name.trim().is_empty() { "음성 파일" } else { name }
}

/// 소리 줄을 눌렀을 때 하는 일. 소리 줄의 것이 아니면 `None`.
pub fn act(name: &str, record: u64, data: &Data) -> Option<Vec<Act>> {
    let command = match name {
        "play" => Command::Play(match data.state.playing.filter(|playing| playing.record == record) {
            Some(Playing { since: Some(_), .. }) => Play::Pause,
            Some(_) => Play::Resume,
            None => Play::From { record, at_ms: 0 },
        }),
        "stop-import" => Command::StopImport,
        _ => return None,
    };
    Some(vec![Act::Do(Order::Ask(command))])
}

/// 진행을 짧게 적은 것. 화자를 나누는 동안에는 비어 있다. 도중에 멈춘 파일도 받아쓴 데까지 화자를 나누므로 100%라고 적을 수 없다.
fn progress(file: &Importing) -> String {
    match file.step {
        Step::Copying => "가져오는 중".to_owned(),
        Step::Writing => format!("{}%", file.percent()),
        Step::Resting => "잠시 멈춤".to_owned(),
        Step::Splitting => String::new(),
    }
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
        Sound::Saved { name, length_ms, heard, until_ms } => {
            let button = play(name.as_deref(), *length_ms, *heard, (left, top, width), room);
            let size = (button.rect.w, button.rect.h);
            items.push(button);
            until(*until_ms, (left, top, width), size, room, items)
        }
        Sound::Read { name, until_ms } => {
            let line = shortened(name, LABEL, width, room);
            let metrics = room.metrics(LABEL);
            let height = room.dp(REACH).max(shown(room)).max(metrics.line);
            let (all, color) = (0..line.letters.units().len(), room.colors.ink_2);
            let look = Look::paint(|painter| painter.glyphs(&line.letters, all, 0.0, metrics.baseline, LABEL, color));
            let rect = Rect::new(left, top + (height - metrics.line) / 2.0, line.width, metrics.line);
            let item = Item::new(Id::one("file"), rect, look).node(Role::Text, name.as_str());
            items.push(Item { enter: Enter::Fade, ..item });
            until(*until_ms, (left, top, width), (line.width, height), room, items)
        }
        Sound::Importing { file, speakers } => {
            // 화자가 나뉘면 문단도 다시 나뉘므로 미리 알린다.
            let note = match file.step {
                Step::Splitting => "화자를 나누는 중입니다",
                _ => "화자는 끝난 뒤에 나눕니다",
            };
            importing(file, speakers.then_some(note), (left, top, width), room, items)
        }
    }
}

/// 파일을 어디까지 받아썼는지. `size`인 것의 옆에 들어가지 않으면 다음 줄에 놓는다. 줄 전체의 높이를 돌려준다.
fn until(
    until: Option<u64>,
    (left, top, width): (f32, f32, f32),
    (beside, height): (f32, f32),
    room: &mut Room,
    items: &mut Vec<Item>,
) -> f32 {
    let Some(until) = until else { return height };
    let text = format!("{}까지 받아씀", fmt::clock(until));
    let words = Words::new(&text, CAPTION, width, room);
    let (x, tall) = (beside + room.dp(12.0), words.height());
    let fits = x + words.width() <= width;
    let at = if fits { (left + x, top + (height - tall) / 2.0) } else { (left, top + height + room.dp(4.0)) };
    items.push(note(Id::one("until"), &text, words, at, room));
    if fits { height } else { height + room.dp(4.0) + tall }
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
fn play(
    name: Option<&str>,
    length: u64,
    heard: Option<Heard>,
    (left, top, width): (f32, f32, f32),
    room: &mut Room,
) -> Item {
    let (start, end, gap, icon) = (room.dp(12.0), room.dp(16.0), room.dp(8.0), room.dp(18.0));
    let (label, whole) = (name.unwrap_or("녹음 듣기"), fmt::clock(length));
    let (total, slash) = (room.line(&whole, NUMBER), room.line("/", NUMBER));
    let line = shortened(label, LABEL, width - start - icon - gap * 2.0 - total.width - end, room);
    let inner = (line.width + gap + total.width).max(total.width * 2.0 + slash.width + gap);
    let wide = (start + icon + gap + inner + end).min(width).ceil();
    let (text, numbers) = (room.metrics(LABEL), room.metrics(NUMBER));
    let shown = shown(room);
    let tall = room.dp(REACH).max(shown);
    // 숫자의 폭이 모두 같아 흐르는 시각의 폭은 자릿수로 정해진다.
    let widths = [0, 600_000, 3_600_000].map(|ms| room.line(&fmt::clock(ms), NUMBER).width);
    let playing = heard.is_some_and(|heard| heard.since.is_some());
    // 화면 낭독기는 무엇을 하는 버튼인지와 길이를 이름으로 읽는다.
    let named = name.map_or_else(|| label.to_owned(), |name| format!("{name} 듣기"));
    let spoken = if playing { "듣기 멈추기".to_owned() } else { format!("{named}, {}", fmt::duration(length)) };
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
    /// 이름과 수.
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

/// 파일 이름, 진행률, 멈추는 버튼. 이름이 들어갈 폭이 모자라면 이름을 위의 줄에, 알리는 글을 아래의 줄에 놓는다.
fn importing(
    file: &Importing,
    note: Option<&str>,
    (left, top, width): (f32, f32, f32),
    room: &mut Room,
    items: &mut Vec<Item>,
) -> f32 {
    let (name, gap, colors) = (title(&file.name), room.dp(12.0), room.colors);
    let stop = Button::new(Id::one("stop-import"), "멈추기", Act::Own("stop-import", 0)).small();
    let (button, tall) = stop.size(room);
    let text = progress(file);
    let state = Words::single(&text, NUMBER, room);
    let beside = width - button - state.width() - gap * 2.0;
    let two = room.line(name, LABEL).width > beside && beside < width * 0.4;
    let line = shortened(name, LABEL, if two { width } else { beside }, room);
    let metrics = room.metrics(LABEL);
    let words = note.map(|note| Words::new(note, CAPTION, if two { width } else { beside }, room));
    let below = words.as_ref().map_or(0.0, Words::height);
    let mut row = room.dp(REACH).max(tall);
    if !two {
        row = row.max(metrics.line + below);
    }
    let above = if two { metrics.line + room.dp(4.0) } else { 0.0 };
    let height = above + row + if two { below } else { 0.0 };
    let look = Look::paint(|painter| {
        let center = |tall: f32| above + (row - tall) / 2.0;
        let y = if two { 0.0 } else { center(metrics.line + below) };
        painter.glyphs(&line.letters, 0..line.letters.units().len(), 0.0, y + metrics.baseline, LABEL, colors.ink);
        if let Some(words) = &words {
            let y = if two { above + row } else { y + metrics.line };
            words.draw(painter, (0.0, y), words.width(), Side::Start, colors.ink_2);
        }
        let x = if two { 0.0 } else { width - button - gap - state.width() };
        state.draw(painter, (x, center(state.height())), state.width(), Side::Start, colors.ink_2);
    });
    let rect = Rect::new(left, top, if two { width } else { width - button - gap }, height);
    let value = [text.as_str(), note.unwrap_or_default()].into_iter().filter(|text| !text.is_empty());
    let value = value.collect::<Vec<_>>().join(", ");
    let node = Node { value: Some(value), ..Node::new(Role::Progress, name) };
    items.push(Item { enter: Enter::Fade, node: Some(node), ..Item::new(Id::one("importing"), rect, look) });
    items.push(stop.place((left + width - button, top + above + (row - tall) / 2.0), None, room));
    height
}

#[cfg(test)]
mod tests;
