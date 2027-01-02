//! 글 위의 소리 줄. 녹음하는 중임을 적고, 저장한 소리를 듣거나 멈추고, 받아쓰는 음성 파일의 진행을 보인다.
//!
//! 글과 함께 스크롤된다. 위에 고정하면 가로로 든 화면에서 글이 보이는 높이가 그만큼 준다. 누르면 페이지가 `Act::Own("play", 0)`이나
//! `Act::Own("stop-import", 0)`을 받는다.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};
use verbatim_core::tokens::{ICON_S, S1, S2, S3, S4};

use verbatim_core::{
    catalog, fmt,
    import::{Importing, Origin, Step},
    ipc::Command,
    paint::{Colors, Icon, Letters, Metrics, Painter, Rect},
    play::{Play, Playing},
    record::{Record, Source},
    say::{self, terms},
};

use crate::{
    data::Data,
    item::{Act, Enter, Id, Item, Live, Look, Node, Order, Press, Role},
    page::{Line, Room},
    pages::home::open_file,
    sheet::again,
    stage::{Next, Time},
    widgets::{Button, CAPTION, LABEL, NUMBER, REACH, Side, Words, link, shortened},
};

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
        /// 이 녹음을 먼저 받아쓴 기록이 남아 있는지 여부.
        before: bool,
    },
    /// 받아쓴 음성 파일의 소리를 남기지 않았다. 무엇을 받아썼는지만 적는다.
    Read { name: String, until_ms: Option<u64> },
    /// 들을 소리가 없다. 까닭을 알면 까닭을 적는다.
    Missing(&'static str),
    /// 음성 파일을 받아쓰고 있다.
    Importing {
        file: Importing,
        /// 다 받아쓴 뒤에 화자를 나눌지 여부.
        speakers: bool,
    },
}

/// 다시 받아쓰는 버튼을 둘 자리.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    No,
    /// 듣는 버튼의 옆에 들어갈 때만 둔다.
    Beside,
    /// 옆에 들어가지 않으면 다음 줄에 둔다.
    Always,
}

/// 소리를 들은 자리.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub at_ms: u64,
    /// `at_ms`를 듣고 있던 때. 멈췄으면 `None`.
    pub since: Option<Time>,
}

impl Heard {
    pub fn at(self, now: Time, length: u64) -> u64 {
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

    /// 기록 `id`의 위에 보일 것. 기록을 아직 받지 못했으면 `origin`과 `tape_ms`가 비어 있다.
    pub fn sound(&mut self, id: u64, origin: Option<&Origin>, tape_ms: u64, data: &Data, now: Time) -> Option<Sound> {
        let state = &data.state;
        if let Some(file) = state.importing.as_ref().filter(|file| file.record == id) {
            let speakers = state.settings.diarize && state.model(catalog::DIARIZER).file.installed;
            let name = match origin {
                _ if file.dividing => say::records::dividing_again().to_owned(),
                Some(origin) if origin.again.is_some() => say::records::transcribing_again().to_owned(),
                // 이름이 없으면 음성 파일인지 녹음인지 기록을 받아야 안다. 그동안 자리만 비워 둔다.
                None if file.name.is_empty() && data.known(id).is_none() => {
                    return Some(Sound::Silent);
                }
                _ => file.name.clone(),
            };
            return Some(Sound::Importing { file: Importing { name, ..file.clone() }, speakers });
        }
        let name = origin.filter(|file| file.again.is_none()).map(|file| title(&file.name).to_owned());
        let before = before(id, origin, data).is_some();
        // 글이 하나도 없으면 어디까지 받아썼는지 적을 것이 없다.
        let until_ms = origin.filter(|file| !file.done && file.done_ms > 0).map(|file| file.done_ms);
        if tape_ms == 0 {
            return name.map(|name| Sound::Read { name, until_ms });
        }
        let heard = state.playing.filter(|playing| playing.record == id).map(|playing| self.hear(playing, data, now));
        Some(Sound::Saved { name, length_ms: tape_ms, heard, until_ms, before })
    }
}

/// 녹음이 없는 기록에서 듣는 버튼의 자리에 적는 글.
pub fn missing(record: &Record) -> Sound {
    Sound::Missing(if record.source == Source::Keyboard {
        say::records::keyboard_keeps_none()
    } else if record.segments.iter().any(|segment| segment.at_ms.is_some()) {
        // 구간에 녹음에서의 자리가 남아 있으면 녹음이 있던 기록이다.
        say::records::recording_gone()
    } else if record.untaped {
        say::records::recording_was_off()
    } else {
        say::records::no_recording()
    })
}

/// 이 녹음을 먼저 받아쓴 기록. 지웠으면 `None`.
fn before(itself: u64, origin: Option<&Origin>, data: &Data) -> Option<u64> {
    origin?.again.filter(|id| *id != itself && data.records.iter().any(|record| record.id == *id))
}

/// 파일의 이름. 다른 앱이 이름을 알려 주지 않으면 비어 있다.
fn title(name: &str) -> &str {
    if name.trim().is_empty() { say::records::audio_file() } else { name }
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
        "again" => return Some(again::ask(record, data)),
        "before" => {
            let origin = data.known(record)?.file.as_ref();
            return before(record, origin, data).map(open_file);
        }
        _ => return None,
    };
    Some(vec![Act::Do(Order::Ask(command))])
}

/// 진행을 짧게 적은 것. 화자를 나누는 동안에는 비어 있다. 도중에 멈춘 파일도 받아쓴 데까지 화자를 나누므로 100%라고 적을 수 없다.
fn progress(file: &Importing) -> String {
    match file.step {
        Step::Copying => say::home::copying().to_owned(),
        Step::Opening => say::records::opening_model().to_owned(),
        Step::Writing => format!("{}%", file.percent()),
        Step::Resting => say::records::resting().to_owned(),
        Step::Splitting => String::new(),
    }
}

/// 줄을 놓고 그 높이를 돌려준다. `top`은 내용의 맨 위에서 잰다.
///
/// 말하는 동안과 마친 뒤의 높이가 같다. 다르면 마칠 때 읽던 글이 움직인다.
pub fn place(sound: &Sound, again: Again, top: f32, room: &mut Room, items: &mut Vec<Item>) -> f32 {
    let (left, width) = room.column();
    match sound {
        Sound::Silent => tall(room),
        Sound::Taping => {
            let words = Words::new(say::records::saving_recording(), CAPTION, width, room);
            let height = tall(room).max(words.height());
            let at = (left, top + (height - words.height()) / 2.0);
            items.push(note(Id::one("taping"), say::records::saving_recording(), words, at, room));
            height
        }
        Sound::Saved { name, length_ms, heard, until_ms, before } => {
            let (gap, high) = (room.dp(S2), tall(room));
            let (listen, tool) = (Listen::new(*length_ms, *heard, room), room.line(terms::transcribe_again(), LABEL));
            // 둘 다 반쪽에 들어가야 나란히 둔다.
            let half = (width - gap) / 2.0;
            let fits = listen.inner.max(room.dp(ICON_S) + gap + tool.width) + room.dp(S2) * 2.0 <= half;
            let tool = (again == Again::Always || again == Again::Beside && fits).then_some(tool);
            let wide = if tool.is_some() && fits { half } else { width };
            items.push(listen.place(name.as_deref(), Rect::new(left, top, wide, high), room));
            let mut above = high;
            if let Some(line) = tool {
                let at = if fits { (left + width - half, top) } else { (left, top + high + gap) };
                items.push(from_start(line, Rect::new(at.0, at.1, wide, high), room));
                above = at.1 - top + high;
            }
            if name.is_none() && until_ms.is_none() && !before {
                return above;
            }
            // 버튼의 아래에 무엇을 어디까지 받아썼는지 적는다. 앞의 기록으로 가는 글이 있으면 눌리는 높이만큼 비운다.
            let (earlier, caption) = (room.line(say::records::earlier(), LABEL).width, room.metrics(CAPTION));
            let space = if *before { width - earlier - room.dp(S3) } else { width };
            let height = if *before { room.dp(REACH).max(room.metrics(LABEL).line) } else { caption.line };
            // 층의 사이를 똑같이 비운다. 눌리는 높이에는 위아래의 빈 곳이 이미 있다.
            above += if *before { 0.0 } else { room.dp(S4) };
            // 이름이 없으면 어디까지 받아썼는지가 맨 앞에 온다.
            let mut wide = -room.dp(S3);
            if let Some(name) = name {
                let line = shortened(name, CAPTION, space, room);
                let (all, color) = (0..line.letters.units().len(), room.colors.ink_2);
                let look = Look::paint(|painter| {
                    painter.glyphs(&line.letters, all, 0.0, caption.baseline, CAPTION, color);
                });
                let rect = Rect::new(left, top + above + (height - caption.line) / 2.0, line.width, caption.line);
                let item = Item::new(Id::one("file"), rect, look).node(Role::Text, name.as_str());
                items.push(Item { enter: Enter::Fade, ..item });
                wide = line.width;
            }
            let (top, size) = (top + above, (wide, height));
            let height = above + until(*until_ms, (left, top, width), size, room, items);
            if !before {
                return height;
            }
            let height = height - above;
            // 보고 뒤로 가면 이 기록으로 돌아온다.
            let place = |at, room: &mut Room| {
                link(Id::one("before"), say::records::earlier(), at, LABEL, Act::Own("before", 0), room)
            };
            let (wide, tall) = (room.line(say::records::earlier(), LABEL).width, room.metrics(LABEL).line);
            if until_ms.is_none() && size.0 + room.dp(S3) + wide <= width {
                items.push(place((left + width - wide, top + (height - tall) / 2.0), room));
                return above + height;
            }
            // 옆에 들어가지 않으면 다음 줄에 놓는다. 눌리는 곳이 버튼과 겹치지 않아야 한다.
            let row = room.dp(REACH).max(tall);
            items.push(place((left, top + height + (row - tall) / 2.0), room));
            above + height + row
        }
        Sound::Missing(why) => {
            let words = Words::new(why, CAPTION, width, room);
            let height = tall(room).max(words.height());
            let at = (left, top + (height - words.height()) / 2.0);
            items.push(note(Id::one("missing"), why, words, at, room));
            height
        }
        Sound::Read { name, until_ms } => {
            let line = shortened(name, LABEL, width, room);
            let metrics = room.metrics(LABEL);
            let height = tall(room).max(metrics.line);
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
                _ if file.dividing => say::records::hears_again(),
                Step::Splitting => say::records::dividing_now(),
                _ => say::records::divides_last(),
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
    let text = say::records::written_until(&fmt::clock(until));
    let words = Words::new(&text, CAPTION, width, room);
    let (x, tall) = (beside + room.dp(S3), words.height());
    let fits = x + words.width() <= width;
    let at = if fits { (left + x, top + (height - tall) / 2.0) } else { (left, top + height + room.dp(S1)) };
    items.push(note(Id::one("until"), &text, words, at, room));
    if fits { height } else { height + room.dp(S1) + tall }
}

/// 버튼의 높이. 글자가 커지면 늘어난다.
fn tall(room: &mut Room) -> f32 {
    room.dp(REACH).max(room.metrics(LABEL).line + room.dp(S4))
}

/// 누를 수 없는 작은 글.
fn note(id: Id, text: &str, words: Words, at: (f32, f32), room: &Room) -> Item {
    let (width, color) = (words.width(), room.colors.ink_2);
    let rect = Rect::new(at.0, at.1, width, words.height());
    let look = Look::paint(|painter| words.draw(painter, (0.0, 0.0), width, Side::Start, color));
    Item { enter: Enter::Fade, ..Item::new(id, rect, look).node(Role::Text, text) }
}

/// 처음부터 다시 받아쓰는 버튼. 듣는 버튼과 모양이 같다.
fn from_start(line: Line, rect: Rect, room: &mut Room) -> Item {
    let (icon, gap, metrics, colors) = (room.dp(ICON_S), room.dp(S2), room.metrics(LABEL), room.colors);
    let start = (rect.w - icon - gap - line.width) / 2.0;
    let look = Look::paint(|painter| {
        painter.fill(Rect::new(0.0, 0.0, rect.w, rect.h), rect.h / 2.0, colors.surface);
        painter.icon(Icon::Again, (start + icon / 2.0, rect.h / 2.0), icon, 0.0, colors.ink);
        let baseline = (rect.h - metrics.line) / 2.0 + metrics.baseline;
        painter.glyphs(&line.letters, 0..line.letters.units().len(), start + icon + gap, baseline, LABEL, colors.ink);
    });
    let item = Item::new(Id::one("again"), rect, look).act(Act::Own("again", 0), Press::Small);
    Item { glides: false, enter: Enter::Follow, ..item.node(Role::Button, terms::transcribe_again()) }
}

/// 누르면 듣고, 듣는 중에 누르면 멈추는 버튼에 적는 것.
struct Listen {
    line: Line,
    total: Line,
    slash: Line,
    /// "0:00", "00:00", "0:00:00"의 폭. 숫자의 폭이 모두 같아 흐르는 시각의 폭은 자릿수로 정해진다.
    widths: [f32; 3],
    /// 그림과 글을 더한 폭. 들을 때와 듣지 않을 때 가운데 넓은 쪽이라, 듣기 시작해도 그림이 움직이지 않는다.
    inner: f32,
    heard: Option<Heard>,
    length: u64,
}

impl Listen {
    fn new(length: u64, heard: Option<Heard>, room: &mut Room) -> Self {
        let (line, gap) = (room.line(terms::listen(), LABEL), room.dp(S2));
        let (total, slash) = (room.line(&fmt::clock(length), NUMBER), room.line("/", NUMBER));
        let widths = [0, 600_000, 3_600_000].map(|ms| room.line(&fmt::clock(ms), NUMBER).width);
        let text = (line.width + gap + total.width).max(total.width * 2.0 + slash.width + gap);
        let inner = room.dp(ICON_S) + gap + text;
        Self { line, total, slash, widths, inner, heard, length }
    }

    /// `name`은 받아쓴 음성 파일의 이름이다.
    fn place(self, name: Option<&str>, rect: Rect, room: &mut Room) -> Item {
        let Self { heard, length, .. } = self;
        let playing = heard.is_some_and(|heard| heard.since.is_some());
        // 화면 낭독기는 무엇을 하는 버튼인지와 길이를 이름으로 읽는다.
        let named = name.map_or_else(|| terms::listen().to_owned(), say::records::play);
        let spoken = if playing {
            say::records::stop_playing().to_owned()
        } else {
            format!("{named}, {}", fmt::duration(length))
        };
        let value = heard.map(|heard| format!("{} / {}", fmt::clock(heard.at(room.now, length)), fmt::clock(length)));
        let look = Pill {
            size: (rect.w, rect.h),
            pads: ((rect.w - self.inner) / 2.0, room.dp(S2), room.dp(ICON_S)),
            metrics: (room.metrics(LABEL), room.metrics(NUMBER)),
            colors: room.colors,
            listen: self,
        };
        let item = Item::new(Id::one("play"), rect, Look::Live(Rc::new(look))).act(Act::Own("play", 0), Press::Small);
        let node = Node { value, ..Node::new(Role::Button, spoken) };
        // 말을 마치면 "녹음 저장 중"이 있던 자리에 나타난다. 그것이 사라진 뒤라야 겹쳐 보이지 않는다.
        Item { node: Some(node), glides: false, enter: Enter::Follow, ..item }
    }
}

/// 듣는 버튼의 모습. 듣는 동안에는 1초에 한 번 다시 그린다.
struct Pill {
    listen: Listen,
    /// 폭과 높이.
    size: (f32, f32),
    /// 왼쪽의 빈 곳, 사이, 아이콘의 크기.
    pads: (f32, f32, f32),
    /// 이름과 수.
    metrics: (Metrics, Metrics),
    colors: Colors,
}

impl Live for Pill {
    fn version(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        let Listen { line, heard, length, .. } = &self.listen;
        (line.letters.id(), length, heard.map(|heard| (heard.at_ms, heard.since))).hash(&mut hasher);
        [self.size.0, self.size.1, self.pads.0, self.pads.2, self.metrics.0.em].map(f32::to_bits).hash(&mut hasher);
        (self.metrics.0.fonts, self.colors.surface.0, self.colors.ink.0).hash(&mut hasher);
        hasher.finish()
    }

    fn next(&self, now: Time) -> Next {
        let Some((heard, since)) = self.listen.heard.and_then(|heard| Some((heard, heard.since?))) else {
            return Next::Rest;
        };
        let at = heard.at(now, self.listen.length);
        // 끝까지 들으면 앱이 멈춘 것을 알린다.
        if at >= self.listen.length {
            return Next::Rest;
        }
        Next::At(since + Time::from_millis((at / 1000 + 1) * 1000 - heard.at_ms))
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let ((wide, tall), (start, gap, icon), colors) = (self.size, self.pads, self.colors);
        let Listen { line, total, slash, widths, heard, length, .. } = &self.listen;
        painter.fill(Rect::new(0.0, 0.0, wide, tall), tall / 2.0, colors.surface);
        let playing = heard.is_some_and(|heard| heard.since.is_some());
        let glyph = if playing { Icon::Pause } else { Icon::Play };
        painter.icon(glyph, (start + icon / 2.0, tall / 2.0), icon, 0.0, colors.ink);
        let baseline = |metrics: Metrics| (tall - metrics.line) / 2.0 + metrics.baseline;
        let (text, numbers) = (baseline(self.metrics.0), baseline(self.metrics.1));
        let mut write = |letters: &Letters, x, y, face, color| {
            painter.glyphs(letters, 0..letters.units().len(), x, y, face, color);
        };
        let x = start + icon + gap;
        let Some(heard) = heard else {
            write(&line.letters, x, text, LABEL, colors.ink);
            return write(&total.letters, x + line.width + gap, numbers, NUMBER, colors.ink_3);
        };
        let at = heard.at(now, *length);
        write(&Letters::from(fmt::clock(at).as_str()), x, numbers, NUMBER, colors.ink);
        let after = x + widths[usize::from(at >= 600_000) + usize::from(at >= 3_600_000)] + gap / 2.0;
        write(&slash.letters, after, numbers, NUMBER, colors.ink_3);
        write(&total.letters, after + slash.width + gap / 2.0, numbers, NUMBER, colors.ink_3);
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
    let (name, gap, colors) = (title(&file.name), room.dp(S3), room.colors);
    let stop = Button::new(Id::one("stop-import"), terms::stop(), Act::Own("stop-import", 0)).small();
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
    let above = if two { metrics.line + room.dp(S1) } else { 0.0 };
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
