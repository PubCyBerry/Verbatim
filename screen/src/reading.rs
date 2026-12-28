//! 받아쓴 글. 받아쓰는 화면과 기록이 함께 쓴다.
//!
//! 글의 배치와 움직임은 [`verbatim_core::flow`]가 정하고, 여기에서는 문단마다 항목 하나를 놓는다. 글이 바뀌는 동안 움직이는 문단만
//! 다시 그리고, 밀려나기만 하는 문단은 자리만 옮긴다.

use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    rc::Rc,
};

use verbatim_core::{
    flow::{Block, Caret, Key, Part, Piece, Story, Text, Track, View, Way},
    ipc::{Event, Level},
    keyboard::moving::Wave,
    moves::HAND,
    paint::{
        Bounds, Color, Colors, Face, Han, Letter, Letters, Metrics, Painter, Pose, Rect, Ruler, Spot, Style, Tint,
    },
    prose::full_text,
    record::speaker_name,
    shown::{Outline, as_said, outline, part_text, removed_words},
    speaker::Cast,
    spring::{GLIDE, Place},
    state::{CUT_SHORT, Segment, Unheard},
    words::tokens,
};

use crate::{
    item::{Act, Drag, Enter, Grab, Id, Item, Live, Look, Node, Order, Press, Role, Selection, TextBlock},
    page::{Measured, Room, Window},
    sheet::Spoken,
    stage::{Next, Time},
    widgets::{REACH, Side, Words, shortened},
};

/// 글자의 모양.
const PROSE: Face = Face::new(Style::Prose);
const LABEL: Face = Face::new(Style::Label);
const CAPTION: Face = Face { even_digits: true, ..Face::new(Style::Caption) };

/// 글의 위와 아래에 두는 빈 곳(dp).
const ABOVE: f32 = 16.0;
const BELOW: f32 = 32.0;

/// 글과, 뒤가 빠졌을 수 있다고 알리는 글의 사이(dp).
const CUT: f32 = 4.0;

/// 문단 사이와 화자의 이름이 차지하는 높이(dp).
const GAP: f32 = 20.0;
const NAME: f32 = 24.0;

/// 위아래 끝에서 글이 흐려지는 높이(dp).
const EDGE: f32 = 20.0;

/// 화자의 목록이 차지하는 높이와, 그 가운데 버튼이 눌리는 높이(dp).
const PEOPLE: f32 = 56.0;
const ROW: f32 = 44.0;

/// 한 번에 잴 글자가 이보다 많으면 다른 스레드에 맡긴다.
const LONG: usize = 4_000;

/// 고를 수 있게 넘기는 글의 범위. 보이는 곳의 위아래로 화면 높이의 몇 배인지. 시스템이 이만큼의 글을 다시 배치한다.
const SELECTABLE: f32 = 10.0;

/// 보여 줄 글.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    /// 이 글이 있는 기록의 번호.
    pub record: u64,
    pub segments: &'a [Segment],
    /// 화자 번호와 사용자가 붙인 이름.
    pub names: &'a [(i32, String)],
    /// 듣고 있는지 여부. 새로 생긴 글이 움직이며 나타나고, 글의 끝에 점을 둔다.
    pub live: bool,
    /// 듣고 있지만 들리지 않는 까닭.
    pub unheard: Option<Unheard>,
}

impl Source<'_> {
    /// 전체를 복사할 때의 글. `as_it_was`면 다듬은 글 대신 말한 그대로의 글이고, 줄을 그어 보여 주는 말도 들어간다.
    pub fn whole_text(&self, as_it_was: bool) -> String {
        let cast = Cast::of(self.segments);
        let name = |speaker| speaker_name(self.names, speaker);
        if as_it_was {
            let said: Vec<_> = self.segments.iter().map(|segment| as_said(segment).into_owned()).collect();
            return full_text(&said, &cast, name);
        }
        full_text(self.segments, &cast, name)
    }
}

/// 화면에서 글이 보이는 곳의 위와 아래에 비워 두는 높이.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub top: f32,
    pub bottom: f32,
}

/// 듣는 점이 따라가는 말소리.
#[derive(Default)]
struct Voice {
    wave: Wave,
    /// 새 값이 올 때마다 다른 수.
    count: u64,
}

pub struct Reading {
    story: Rc<RefCell<Story>>,
    voice: Rc<RefCell<Voice>>,
    /// 새 글이 이어지는 맨 끝을 보여 줄지 여부. 아니면 처음부터 보여 준다.
    follow_end: bool,
    /// 다듬은 글 대신 말한 그대로의 글을 보여 줄지 여부. [`Self::show_as_it_was`]로 바꾼다.
    as_it_was: bool,
    /// 보여 줄 글이 바뀌었는지 여부.
    stale: bool,
    /// 한 번이라도 보여 주었는지 여부. 처음부터 있던 글은 움직이지 않는다.
    opened: bool,
    /// 마지막으로 배치한 화면의 폭과 상태 표시줄의 높이.
    frame: (f32, f32),
    /// 마지막으로 배치한 폭과 글꼴.
    laid: Option<(f32, Metrics)>,
    /// 다른 스레드가 재기를 기다리는 글.
    waiting: Option<Vec<Block>>,
    cast: Cast,
    outline: Vec<Outline>,
    /// 뒤가 빠졌을 수 있는 구간의 아래에 적는 글. 그런 구간이 없으면 `None`.
    cut_short: Option<Rc<Words>>,
    /// 내용에서 글이 시작하는 자리와, 그 자리가 바뀔 때 이어서 옮겨 가는 거리.
    origin: f32,
    lift: Track,
    /// 손가락으로 누를 수 있는 줄과 그 문단.
    lines: Vec<(Id, usize, Rect)>,
    touched: Option<(f32, f32)>,
    /// 길게 누른 자리. 다음에 배치할 때 그 낱말을 고른다.
    selecting: Option<(f32, f32)>,
    /// 글을 고르는 중인지 여부. 그동안 온 글은 모아 둔다.
    selected: bool,
    /// 화자마다 말한 비율의 처음과 폭. 0~1이다.
    shares: Rc<RefCell<Shares>>,
    /// 화자의 목록을 옆으로 민 거리와, 끌기 시작할 때의 거리.
    people: (f32, f32),
    /// 글의 위에서 함께 스크롤되는 줄이 차지하는 높이.
    pub above: f32,
}

impl Reading {
    pub fn new(follow_end: bool) -> Self {
        Self {
            story: Rc::default(),
            voice: Rc::default(),
            follow_end,
            as_it_was: false,
            stale: true,
            opened: false,
            frame: (0.0, 0.0),
            laid: None,
            waiting: None,
            cast: Cast::default(),
            outline: Vec::new(),
            cut_short: None,
            origin: 0.0,
            lift: Track::rest(0.0),
            lines: Vec::new(),
            touched: None,
            selecting: None,
            selected: false,
            shares: Rc::default(),
            people: (0.0, 0.0),
            above: 0.0,
        }
    }

    pub fn as_it_was(&self) -> bool {
        self.as_it_was
    }

    pub fn show_as_it_was(&mut self, on: bool) {
        self.stale |= self.as_it_was != on;
        self.as_it_was = on;
    }

    /// 페이지의 [`crate::Page::returned`]에서 부른다.
    pub fn returned(&mut self) {
        self.stale = true;
    }

    /// 페이지의 [`crate::Page::changed`]에서 부른다.
    pub fn changed(&mut self, event: &Event, now: Time) {
        match event {
            Event::Level(level) => self.hear(*level, now),
            Event::State(_)
            | Event::Segments(_)
            | Event::Segment(_)
            | Event::Dropped(_)
            | Event::Record(_)
            | Event::Written { .. } => {
                self.stale = true;
            }
            _ => {}
        }
    }

    fn hear(&mut self, level: Level, now: Time) {
        let mut voice = self.voice.borrow_mut();
        voice.wave.push(level, now.as_millis() as u64);
        voice.count += 1;
    }

    /// 페이지의 [`crate::Page::touched`]에서 부른다.
    pub fn touched(&mut self, id: Id, at: Option<(f32, f32)>) {
        let line = self.lines.iter().find(|(line, ..)| *line == id);
        self.touched = line.zip(at).map(|((_, _, rect), at)| (rect.x + at.0, rect.y + at.1));
    }

    /// 페이지의 [`crate::Page::act`]에서 부른다. 글의 일이 아니면 `None`.
    pub fn act(&mut self, name: &str, number: u64, record: u64) -> Option<Vec<Act>> {
        match name {
            "segment" => Some(vec![Act::Show(Window::Segment { record, segment: number as i32 })]),
            "speaker" => Some(vec![Act::Show(Window::SpeakerName { record, speaker: number as i32 })]),
            "move" => {
                let (segment, run) = key(number);
                Some(vec![Act::Show(Window::Speaker { record, place: Spoken { segment, run, inside: false } })])
            }
            "select" => {
                self.selecting = self.touched;
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// 페이지의 [`crate::Page::dragged`]에서 부른다. 화자의 목록이 화면보다 길면 옆으로 민다.
    pub fn dragged(&mut self, id: Id, drag: Drag) {
        if id == Id::one("people") {
            self.people.0 = self.people.1 - drag.by.0;
            if drag.ended {
                self.people.1 = self.people.0;
            }
        }
    }

    /// 글 고르기가 끝났다. 그동안 온 글을 보여 준다.
    pub fn deselected(&mut self) {
        self.selected = false;
    }

    /// 화자의 목록이 차지하는 높이. 화자가 한 명이면 0이다.
    pub fn people_height(&mut self, source: Source, room: &mut Room) -> f32 {
        self.cast = Cast::of(source.segments);
        if self.cast.is_empty() { 0.0 } else { Self::people_row(room) + room.dp(PEOPLE - ROW) }
    }

    /// 이름을 보여 주는 화자.
    fn speakers(&self) -> Vec<i32> {
        self.cast.shares().iter().map(|(speaker, _)| *speaker).collect()
    }

    /// 화자의 버튼이 눌리는 높이. 글자가 커지면 늘어난다.
    fn people_row(room: &mut Room) -> f32 {
        room.dp(ROW).max(room.metrics(LABEL).line)
    }

    /// 문단 위의 화자 이름이 차지하는 높이.
    fn name_height(room: &mut Room) -> f32 {
        room.dp(NAME).max(room.metrics(LABEL).line)
    }

    /// 글을 배치해 `items`에 더하고, 내용의 높이와 바로 스크롤할 거리를 돌려준다.
    pub fn lay(&mut self, source: Source, area: Area, room: &mut Room, items: &mut Vec<Item>) -> (f32, f32) {
        let origin = area.top + room.dp(ABOVE) + self.above;
        let moved = origin - self.origin;
        let frame = (room.width, room.insets[0]);
        let turned = std::mem::replace(&mut self.frame, frame) != frame;
        if moved != 0.0 {
            // 화자의 목록이 생겨 글이 내려가면 있던 자리에서 이어서 옮긴다. 화면을 돌려 달라진 것은 바로 옮긴다.
            let Place { at, velocity } = self.lift.at(room.now);
            let from = Place { at: at - moved, velocity };
            let still = !self.opened || room.reduced || turned;
            self.lift = if still { Track::rest(0.0) } else { Track::launch(from, 0.0, Way::Spring(GLIDE), room.now) };
            self.origin = origin;
        }
        let scrolled = self.show(source, area, room);
        if let Some(at) = self.selecting.take() {
            self.select(at, scrolled, (area.top, room.height - area.bottom), room);
        }
        self.place(source, scrolled, room, items);
        let end = self.story.borrow().height() + self.tail(room);
        (origin + end + room.dp(BELOW) + area.bottom, scrolled)
    }

    /// 뒤가 빠졌을 수 있다고 알리는 글이 `index`번째 문단의 아래에서 차지하는 높이.
    fn cut_height(&self, index: usize, room: &Room) -> f32 {
        let cut = self.outline.get(index).is_some_and(|outline| outline.cut_short);
        self.cut_short.as_ref().filter(|_| cut).map_or(0.0, |words| room.dp(CUT) + words.height())
    }

    /// 맨 끝의 문단 아래에 알리는 글의 높이.
    fn tail(&self, room: &Room) -> f32 {
        self.outline.len().checked_sub(1).map_or(0.0, |last| self.cut_height(last, room))
    }

    fn width(room: &mut Room) -> f32 {
        room.column().1
    }

    fn left(room: &mut Room) -> f32 {
        room.column().0
    }

    /// 바뀐 글을 넣고, 보던 글을 붙잡으려고 스크롤할 거리를 돌려준다.
    fn show(&mut self, source: Source, area: Area, room: &mut Room) -> f32 {
        let (width, metrics) = (Self::width(room), room.metrics(PROSE));
        let resized = self.laid != Some((width, metrics));
        if self.selected && resized {
            // 줄이 달라지면 고른 자리가 맞지 않는다.
            self.selected = false;
            room.order(Order::Select(None));
        }
        if self.selected || !(self.stale || resized || self.waiting.is_some()) {
            return 0.0;
        }
        let blocks = match self.waiting.take() {
            Some(blocks) if !self.stale => blocks,
            _ => self.blocks(source, room),
        };
        let mut story = self.story.borrow_mut();
        story.reduced = room.reduced;
        let missing: Vec<_> = {
            let letters = |block: &Block| (block.text.letters().clone(), Face { han: block.han, ..PROSE });
            let faces: HashMap<u64, Face> = blocks.iter().map(letters).map(|(l, face)| (l.id(), face)).collect();
            let missing = story.unmeasured(&blocks, room.ruler, PROSE, width).cloned();
            missing.map(|letters| (letters.clone(), faces[&letters.id()])).collect()
        };
        let unknown = missing.iter().filter(|text| !room.measured.contains_key(text));
        self.stale = false;
        if unknown.map(|(letters, _)| letters.units().len()).sum::<usize>() > LONG {
            // 이미 폭을 받은 글도 함께 맡긴다. 새로 받으면 앞서 받은 것은 없어지므로, 빼고 맡기면 그 글을 다시 재야 한다.
            room.order(Order::Measure(missing));
            self.waiting = Some(blocks);
            return 0.0;
        }
        let top = room.top + area.top - self.origin;
        let view = View {
            top,
            height: room.height - area.top - area.bottom,
            above: self.origin - area.top,
            below: self.tail(room) + room.dp(BELOW),
            at_end: self.follow_end && room.at_end,
        };
        let now = room.now;
        let scrolled = story.show(blocks, &mut Known(room.ruler, room.measured), PROSE, width, view, now);
        self.laid = Some((width, metrics));
        self.opened = true;
        scrolled
    }

    fn blocks(&mut self, source: Source, room: &mut Room) -> Vec<Block> {
        let name_height = Self::name_height(room);
        self.cast = Cast::of(source.segments);
        self.outline = outline(&source.segments.iter().collect::<Vec<_>>(), &self.cast, self.as_it_was);
        let cut = self.outline.iter().any(|outline| outline.cut_short);
        let width = Self::width(room);
        self.cut_short = cut.then(|| Rc::new(Words::new(CUT_SHORT, CAPTION, width, room)));
        let known: HashMap<i32, &Segment> = source.segments.iter().map(|segment| (segment.id, segment)).collect();
        let block = |(i, Outline { speaker, close, parts, .. }): (usize, &Outline)| {
            let part = |&(id, run): &Key| {
                let segment = known[&id];
                Part {
                    key: (id, run),
                    tokens: part_text(segment, &self.cast, run, self.as_it_was),
                    removed: removed_words(segment),
                    pending: segment.pending(),
                    // 화자를 알게 되어 구간을 나눠 생긴 조각은 이미 읽은 글이다.
                    fresh: run == 0 && self.opened && source.live,
                }
            };
            // 줄만 나눈 글이라도 이름이 있으면 띄운다. 이름을 누르는 곳이 앞의 글을 덮지 않아야 한다.
            let gap = if i == 0 || *close && speaker.is_none() { 0.0 } else { room.dp(GAP) };
            let above = i.checked_sub(1).map_or(0.0, |above| self.cut_height(above, room));
            let name = if speaker.is_some() { name_height } else { 0.0 };
            let text = Text::new(parts.iter().map(part).collect());
            Block { text, gap: gap + above + name, han: han(known[&parts[0].0]) }
        };
        self.outline.iter().enumerate().map(block).collect()
    }

    /// 보이는 문단과 그 가까이에 있는 문단을 놓는다.
    fn place(&mut self, source: Source, scrolled: f32, room: &mut Room, items: &mut Vec<Item>) {
        let (left, width, origin, now) = (Self::left(room), Self::width(room), self.origin, room.now);
        let metrics = room.metrics(PROSE);
        let shared = self.story.clone();
        let story = shared.borrow();
        self.lines.clear();
        let near = |top: f32, height: f32| room.is_near(origin + top - scrolled, height);
        let frames: Vec<_> = story
            .paragraphs(now)
            .filter(|frame| near(frame.rest, frame.height) || near(frame.y, frame.height))
            .map(|frame| (frame.index, frame.key, frame.rest, frame.height, frame.version))
            .collect();
        let lift = self.lift;
        let ride = |index: usize| Ride { story: shared.clone(), index: Some(index), lift };
        for &(index, key, rest, height, version) in &frames {
            let number = number(key);
            let top = origin + rest;
            let speaker = self.outline.get(index).and_then(|outline| outline.speaker);
            if let Some(speaker) = speaker {
                items.push(self.name(source, speaker, number, top, ride(index), room));
            }
            let look = Paragraph { ride: ride(index), version, colors: room.colors, metrics, width };
            let mut item =
                Item::new(Id("para", number), Rect::new(left, top, width, height), Look::Live(Rc::new(look)));
            (item.glides, item.enter, item.bleed) = (false, Enter::None, metrics.line);
            items.push(item);
            if let Some(words) = self.cut_short.clone().filter(|_| self.outline.get(index).is_some_and(|o| o.cut_short))
            {
                let rect = Rect::new(left, top + height + room.dp(CUT), width, words.height());
                let look = CutShort { ride: ride(index), words, width, ink: room.colors.ink_2 };
                let mut item = Item::new(Id("cut-short", number), rect, Look::Live(Rc::new(look)));
                (item.glides, item.enter) = (false, Enter::Fade);
                items.push(item.node(Role::Text, CUT_SHORT));
            }
            self.touches(&story, index, (left, origin), source, room, items);
        }
        let until = story.orphans_until();
        if now < until {
            let look = Orphans {
                ride: Ride { story: self.story.clone(), index: None, lift: self.lift },
                until,
                colors: room.colors,
                metrics,
            };
            let height = story.height().max(metrics.line);
            let mut item =
                Item::new(Id::one("orphans"), Rect::new(left, origin, width, height), Look::Live(Rc::new(look)));
            (item.glides, item.enter, item.bleed) = (false, Enter::None, metrics.line * 2.0);
            items.push(item);
        }
        if source.live {
            let text = source.unheard.map_or("듣고 있습니다", Unheard::text);
            self.listen((left, width), metrics, text, room, items);
        }
    }

    /// 문단의 구간마다 누르고 읽는 자리를 놓는다.
    fn touches(
        &mut self,
        story: &Story,
        index: usize,
        (left, origin): (f32, f32),
        source: Source,
        room: &mut Room,
        items: &mut Vec<Item>,
    ) {
        let units = story.paragraphs(room.now).nth(index).map(|frame| frame.letters.clone());
        let Some(units) = units else { return };
        for (key, range) in story.parts(index) {
            let spots = story.spots(index, range.clone(), room.ruler);
            let Some(first) = spots.first().map(|spot| spot.rect) else { continue };
            let pending = source.segments.iter().any(|segment| segment.id == key.0 && segment.pending());
            let act = (!pending).then_some(Act::Own("segment", key.0 as u64));
            let place = |rect: Rect| rect.shifted(left, origin);
            let whole = spots.iter().map(|spot| spot.rect).fold(first, union);
            let text = String::from_utf16_lossy(&units.units()[range]);
            let mut read = Item::new(Id("read", number(key)), place(whole), Look::none());
            read.node = Some(Node { live: source.live && !pending, ..Node::new(Role::Text, text) });
            (read.glides, read.enter, read.act, read.for_reader) = (false, Enter::None, act.clone(), true);
            items.push(read);
            for (i, spot) in spots.into_iter().enumerate() {
                let id = Id("line", number(key) << 16 | i as u64);
                self.lines.push((id, index, spot.rect));
                let mut line = Item::new(id, place(spot.rect), Look::none());
                (line.glides, line.enter, line.act) = (false, Enter::None, act.clone());
                line.hold = Some(Act::Own("select", index as u64));
                items.push(line);
            }
        }
    }

    /// 문단 위의 화자 이름. 누르면 누구의 말인지 바꾼다.
    fn name(&self, source: Source, speaker: i32, number: u64, top: f32, ride: Ride, room: &mut Room) -> Item {
        let (dot, gap, height) = (room.dp(8.0), room.dp(8.0), Self::name_height(room));
        let name = speaker_name(source.names, speaker);
        let line = shortened(&name, LABEL, Self::width(room) - dot - gap, room);
        let metrics = room.metrics(LABEL);
        // 눌리는 곳은 앞 문단과의 사이까지 넓힌다. 아래로 넓히면 글의 첫 줄을 가린다.
        let above = (room.dp(REACH) - height).max(0.0);
        let colors = room.colors;
        let look = Name {
            ride,
            letters: line.letters,
            dot,
            gap,
            height,
            metrics,
            ink: colors.ink_2,
            color: tint(speaker, &self.speakers(), &colors),
            above,
        };
        let width = (dot + gap + line.width).max(room.dp(REACH));
        let rect = Rect::new(Self::left(room), top - height - above, width, above + height);
        let mut item = Item::new(Id("name", number), rect, Look::Live(Rc::new(look)));
        item.glides = false;
        item.act(Act::Own("move", number), Press::Small).node(Role::Button, name)
    }

    /// 듣는 동안 글의 끝에 두는 점. 글이 없으면 그 자리에 `text`를 적는다.
    fn listen(&self, (left, width): (f32, f32), metrics: Metrics, text: &str, room: &mut Room, items: &mut Vec<Item>) {
        let mut silent = None;
        if self.outline.is_empty() {
            let line = room.line(text, PROSE);
            let (all, color) = (0..line.letters.units().len(), room.colors.ink_3);
            let look = Look::paint(|painter| painter.glyphs(&line.letters, all, 0.0, metrics.baseline, PROSE, color));
            let rect = Rect::new(left, self.origin, line.width, metrics.line);
            let mut item = Item::new(Id::one("silent"), rect, look);
            item.enter = Enter::Fade;
            // 마이크를 여는 동안에는 적는 글이 없다. 이름이 빈 것을 화면 낭독기에 내놓지 않는다.
            if !text.is_empty() {
                item = item.node(Role::Text, text);
            }
            items.push(item);
            silent = Some(line.width);
        }
        let size = room.dp(9.0);
        let dot = |left| Dot {
            left,
            ride: Ride { story: self.story.clone(), index: None, lift: self.lift },
            voice: self.voice.clone(),
            silent,
            size,
            // 글의 끝에서 공백 하나와 5만큼 떨어진다.
            offset: (room.dp(10.5), (metrics.line - size) / 2.0 - room.dp(1.0)),
            width,
            color: room.colors.accent,
        };
        let mut item =
            Item::new(Id::one("caret"), Rect::new(left, self.origin, size, size), Look::Live(Rc::new(dot(false))));
        (item.glides, item.bleed) = (false, size);
        let look = Look::Live(Rc::new(dot(true)));
        items.push(Item { id: Id::one("caret-left"), look, enter: Enter::None, ..item.clone() });
        items.push(item);
    }

    /// 화자의 이름과 각자 말한 비율. `top`은 화면에서의 자리다.
    pub fn people(&mut self, source: Source, top: f32, room: &mut Room, items: &mut Vec<Item>) {
        if self.cast.is_empty() {
            return;
        }
        let (left, width, colors) = (Self::left(room), Self::width(room), room.colors);
        let (shares, speakers) = (self.cast.shares(), self.speakers());
        let (dot, gap, apart) = (room.dp(8.0), room.dp(8.0), room.dp(16.0));
        let texts: Vec<_> = shares
            .iter()
            .map(|&(speaker, share)| {
                let name = speaker_name(source.names, speaker);
                (speaker, share, room.line(&name, LABEL), room.line(&format!("{share}%"), CAPTION), name)
            })
            .collect();
        let all: f32 =
            texts.iter().map(|(_, _, name, share, _)| dot + 2.0 * gap + name.width + share.width + apart).sum();
        self.people.0 = self.people.0.clamp(0.0, (all - apart - width).max(0.0));

        // 버튼은 보이는 높이 32의 위아래로 6씩 더 눌린다.
        let (y, height) = (top + room.dp(6.0), Self::people_row(room));
        let mut row = Item::new(Id::one("people"), Rect::new(0.0, y, room.width, height), Look::none()).pinned();
        row.grab = Grab::Across;
        items.push(row);
        let (label, caption) = (room.metrics(LABEL), room.metrics(CAPTION));
        let mut x = left - self.people.0;
        for (speaker, share, name, percent, text) in texts {
            let wide = dot + 2.0 * gap + name.width + percent.width;
            let color = tint(speaker, &speakers, &colors);
            let look = Look::paint(|painter| {
                painter.fill(Rect::new(0.0, (height - dot) / 2.0, dot, dot), dot / 2.0, color);
                let (at, all) = ((height - label.line) / 2.0 + label.baseline, 0..name.letters.units().len());
                painter.glyphs(&name.letters, all, dot + gap, at, LABEL, colors.ink_2);
                let (at, all) = ((height - caption.line) / 2.0 + caption.baseline, 0..percent.letters.units().len());
                painter.glyphs(&percent.letters, all, dot + 2.0 * gap + name.width, at, CAPTION, colors.ink_3);
            });
            let button = Item::new(Id("person", speaker as u64), Rect::new(x, y, wide, height), look).pinned();
            let button = button.act(Act::Own("speaker", speaker as u64), Press::Small);
            items.push(Item {
                glides: false,
                node: Some(Node { value: Some(format!("{share}%")), ..Node::new(Role::Button, text) }),
                ..button
            });
            x += wide + apart;
        }
        let thick = room.dp(4.0);
        let changed = {
            let bars = &self.shares.borrow().bars;
            let now = bars.iter().map(|(speaker, _, wide)| (*speaker, (wide.target() * 100.0).round() as u32));
            !now.eq(shares.iter().copied())
        };
        if changed {
            self.shares.borrow_mut().set(&shares, room.reduced, room.now);
        }
        let look = Look::Live(Rc::new(Bars { shares: self.shares.clone(), size: (width, thick), colors }));
        items.push(
            Item::new(Id::one("shares"), Rect::new(left, y + height - room.dp(2.0), width, thick), look).pinned(),
        );
    }

    /// 위아래에서 글을 가리는 면. 글보다 뒤에, 머리의 버튼보다 앞에 적는다.
    pub fn edges(area: Area, room: &Room, items: &mut Vec<Item>) {
        let (canvas, edge, width) = (room.colors.canvas, room.dp(EDGE), room.width);
        let clear = canvas.fade(0.0);
        let head = Look::paint(|painter| {
            painter.fill(Rect::new(0.0, 0.0, width, area.top), 0.0, canvas);
            painter.shade(Rect::new(0.0, area.top, width, edge), false, canvas, clear);
        });
        let foot = Look::paint(|painter| {
            painter.shade(Rect::new(0.0, -edge, width, edge), false, clear, canvas);
            painter.fill(Rect::new(0.0, 0.0, width, area.bottom), 0.0, canvas);
        });
        let mut push = |id: &'static str, top: f32, height: f32, look: Look| {
            let item = Item::new(Id::one(id), Rect::new(0.0, top, width, height), look).pinned();
            items.push(Item { solid: true, bleed: edge, glides: false, enter: Enter::None, ..item });
        };
        push("head", 0.0, area.top, head);
        push("foot", room.height - area.bottom, area.bottom, foot);
    }

    /// 글의 `(x, y)`에 있는 낱말부터 고르게 한다.
    fn select(&mut self, (x, y): (f32, f32), scrolled: f32, seen: (f32, f32), room: &mut Room) {
        let story = self.story.borrow();
        let Some(hit) = story.at(x, y, room.ruler) else { return };
        let (left, top) = (Self::left(room), self.origin - room.top - scrolled);
        let (from, to) = (-SELECTABLE * room.height, (1.0 + SELECTABLE) * room.height);
        let mut first = None;
        let mut blocks = Vec::new();
        for frame in story.paragraphs(room.now) {
            if top + frame.rest + frame.height < from || top + frame.rest > to {
                continue;
            }
            let length = frame.letters.units().len();
            if frame.index == hit.index {
                first = Some((blocks.len(), word_at(frame.letters.units(), hit.at)));
            }
            let mut spots = story.spots(frame.index, 0..length, room.ruler);
            spots.iter_mut().for_each(|spot| spot.rect = spot.rect.shifted(left, top));
            blocks.push(TextBlock { letters: frame.letters.clone(), face: frame.face, spots });
        }
        let Some((block, word)) = first.filter(|(_, range)| !range.is_empty()) else { return };
        drop(story);
        self.selected = true;
        let (from, to) = ((block, word.start), (block, word.end));
        room.order(Order::Select(Some(Selection { blocks, from, to, seen, panel: None })));
    }
}

fn number((segment, run): Key) -> u64 {
    (segment as u64) << 12 | run as u64
}

/// [`number`]를 되돌린 것.
fn key(number: u64) -> Key {
    ((number >> 12) as i32, (number & 0xfff) as usize)
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y)
}

/// `at`에 있는 낱말. 낱말의 끝이면 그 낱말이다.
pub(crate) fn word_at(units: &[u16], at: usize) -> Range<usize> {
    let mut start = 0;
    let mut last = 0..0;
    for token in tokens(&String::from_utf16_lossy(units), &[]) {
        let word = start..start + token.word().encode_utf16().count();
        if at < word.start {
            break;
        }
        start += token.text.encode_utf16().count();
        last = word.clone();
        if at < word.end {
            break;
        }
    }
    last
}

/// 구간의 언어에 맞는 한자의 모양. 자동 감지라 언어를 모르면 가나가 든 글만 일본어로 본다.
fn han(segment: &Segment) -> Han {
    match segment.language.as_deref() {
        Some("ja") => Han::Japanese,
        Some("zh") => Han::Chinese,
        Some("ko") => Han::Korean,
        None if segment.text.contains(|c| matches!(c, 'ぁ'..='ヿ')) => Han::Japanese,
        _ => Han::System,
    }
}

/// `speakers`가 함께 나오는 기록에서 `speaker`의 색. 모델이 구분하는 화자보다 색이 적으면 되풀이한다.
///
/// 사용자가 만든 화자는 아무도 쓰지 않는 첫 색을 쓴다. 번호로 정하면 다른 화자와 같은 색이 된다.
pub(crate) fn tint(speaker: i32, speakers: &[i32], colors: &Colors) -> Color {
    let count = colors.speakers.len();
    let own = |speaker: i32| (speaker - 1).rem_euclid(count as i32) as usize;
    if speaker <= HAND {
        return colors.speakers[own(speaker)];
    }
    let mut used: Vec<usize> = speakers.iter().filter(|&&known| known <= HAND).map(|&known| own(known)).collect();
    let made = speakers.iter().copied().filter(|&known| known > HAND && known < speaker);
    let free = |used: &[usize], speaker: i32| (0..count).find(|hue| !used.contains(hue)).unwrap_or(own(speaker));
    for known in made {
        used.push(free(&used, known));
    }
    colors.speakers[free(&used, speaker)]
}

/// 다른 스레드에서 잰 폭이 있으면 그것을 쓰는 [`Ruler`].
struct Known<'a>(&'a mut dyn Ruler, &'a Measured);

impl Ruler for Known<'_> {
    fn metrics(&mut self, face: Face) -> Metrics {
        self.0.metrics(face)
    }

    fn widths(&mut self, text: &Letters, face: Face, out: &mut Vec<f32>) {
        match self.1.get(&(text.clone(), face)) {
            Some(widths) => out.extend(widths),
            None => self.0.widths(text, face, out),
        }
    }

    fn block(&mut self, text: &Letters, width: f32, face: Face) -> Bounds {
        self.0.block(text, width, face)
    }

    fn block_letter(&mut self, text: &Letters, width: f32, face: Face, at: (f32, f32)) -> Letter {
        self.0.block_letter(text, width, face, at)
    }

    fn block_spots(&mut self, text: &Letters, width: f32, face: Face, range: Range<usize>, out: &mut Vec<Spot>) {
        self.0.block_spots(text, width, face, range, out);
    }
}

/// 화자의 막대가 움직이는 값.
#[derive(Default)]
struct Shares {
    bars: Vec<(i32, Track, Track)>,
    count: u64,
}

impl Shares {
    fn set(&mut self, shares: &[(i32, u32)], still: bool, now: Time) {
        let mut from = 0.0;
        let old = std::mem::take(&mut self.bars);
        for &(speaker, share) in shares {
            let share = share as f32 / 100.0;
            let known = old.iter().find(|(known, ..)| *known == speaker).filter(|_| !still);
            let (mut left, mut wide) =
                known.map_or((Track::rest(from), Track::rest(share)), |&(_, left, wide)| (left, wide));
            left.go(from, Way::Spring(GLIDE), now, now);
            wide.go(share, Way::Spring(GLIDE), now, now);
            self.bars.push((speaker, left, wide));
            from += share;
        }
        self.count += 1;
    }

    fn end(&self) -> Time {
        self.bars.iter().map(|(_, left, wide)| left.end().max(wide.end())).max().unwrap_or_default()
    }
}

/// 화자마다 말한 비율을 나타내는 막대.
struct Bars {
    shares: Rc<RefCell<Shares>>,
    size: (f32, f32),
    colors: Colors,
}

impl Live for Bars {
    fn version(&self) -> u64 {
        self.shares.borrow().count << 1 | u64::from(self.colors == Colors::DARK)
    }

    fn next(&self, now: Time) -> Next {
        if now < self.shares.borrow().end() { Next::Vsync } else { Next::Rest }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let (width, thick) = self.size;
        let shares = self.shares.borrow();
        let speakers: Vec<i32> = shares.bars.iter().map(|(speaker, ..)| *speaker).collect();
        for (i, (speaker, left, wide)) in shares.bars.iter().enumerate() {
            // 막대 사이를 조금 비운다.
            let part = (wide.at(now).at - 0.006).max(0.004) * width;
            let color = tint(*speaker, &speakers, &self.colors);
            let rect = Rect::new(left.at(now).at * width, 0.0, part, thick);
            // 전체의 양 끝만 둥글다.
            let (first, last) = (i == 0, i + 1 == shares.bars.len());
            let round = (thick / 2.0).min(part / 2.0);
            let straight = Rect {
                x: rect.x + if first { round } else { 0.0 },
                w: part - if first { round } else { 0.0 } - if last { round } else { 0.0 },
                ..rect
            };
            if first || last {
                painter.fill(rect, round, color);
            }
            // 둥근 면의 안쪽 끝까지 곧게 채운다.
            painter.fill(straight, 0.0, color);
        }
    }
}

/// 문단과 함께 옮겨 가는 것. 문단의 번호가 없으면 글 전체와 함께 간다.
struct Ride {
    story: Rc<RefCell<Story>>,
    index: Option<usize>,
    lift: Track,
}

impl Ride {
    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        let lift = self.lift.at(now).at;
        let story = self.story.borrow();
        let frame = self.index.and_then(|index| story.paragraphs(now).nth(index));
        let (x, y, until) = frame.map_or((0.0, 0.0, Time::ZERO), |f| (f.x, f.y - f.rest, f.glides_until));
        ((x, y + lift), until.max(self.lift.end()))
    }
}

fn draw(piece: &Piece, metrics: Metrics, colors: &Colors, painter: &mut dyn Painter) {
    let Piece { letters, face, range, x, y, width, scale, shown, alpha, ink, strike, .. } = piece;
    if *alpha <= 0.0 || *shown <= 0.0 {
        return;
    }
    let color = colors.ink_3.mix(colors.ink, *ink).fade(*alpha);
    // 줄은 글자의 양옆으로 조금 더 나가 이웃한 낱말의 줄과 이어진다.
    let (over, thick) = (metrics.em * 0.12, metrics.em * 0.075);
    let mut mark = |painter: &mut dyn Painter| {
        painter.glyphs(letters, range.clone(), *x, y + metrics.baseline, *face, color);
        if *strike > 0.0 {
            let rect = Rect::new(x - over, y + metrics.line * 0.53, (width + 2.0 * over) * strike, thick);
            painter.fill(rect, thick / 2.0, color);
        }
    };
    if (*scale, *shown) == (1.0, 1.0) {
        return mark(painter);
    }
    let pose = Pose { scale: *scale, pivot: (*x, y + metrics.line), ..Pose::default() };
    let whole = width + 2.0 * over;
    let clip = (*shown < 1.0).then(|| Rect::new(x - over, *y, whole * shown, metrics.line));
    painter.posed(pose, clip, &mut mark);
}

struct Paragraph {
    ride: Ride,
    version: u64,
    colors: Colors,
    metrics: Metrics,
    width: f32,
}

impl Live for Paragraph {
    fn version(&self) -> u64 {
        // 색이 바뀌어도 다시 그린다.
        self.version << 1 | u64::from(self.colors == Colors::DARK)
    }

    fn next(&self, now: Time) -> Next {
        let story = self.ride.story.borrow();
        let frame = self.ride.index.and_then(|index| story.paragraphs(now).nth(index));
        if frame.is_some_and(|frame| now < frame.until) { Next::Vsync } else { Next::Rest }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let (story, Some(index)) = (self.ride.story.borrow(), self.ride.index) else { return };
        let Some(frame) = story.paragraphs(now).nth(index) else { return };
        if frame.by_system {
            let tint = |tone: verbatim_core::flow::Tone| Tint {
                range: tone.range,
                color: self.colors.ink_3.mix(self.colors.ink, tone.ink),
                strike: tone.strike,
            };
            let tints: Vec<_> = story.tones(index).into_iter().map(tint).collect();
            return painter.block(frame.letters, self.width, (0.0, 0.0), frame.face, &tints);
        }
        story.draw_paragraph(index, now, |piece| draw(&piece, self.metrics, &self.colors, painter));
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        self.ride.shift(now)
    }
}

/// 없어진 문단에서 사라지고 있는 낱말.
struct Orphans {
    ride: Ride,
    until: Time,
    colors: Colors,
    metrics: Metrics,
}

impl Live for Orphans {
    fn version(&self) -> u64 {
        self.until.as_micros() as u64
    }

    fn next(&self, now: Time) -> Next {
        if now < self.until { Next::Vsync } else { Next::Rest }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        self.ride.story.borrow().draw_orphans(now, |piece| draw(&piece, self.metrics, &self.colors, painter));
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        self.ride.shift(now)
    }
}

struct Name {
    ride: Ride,
    letters: Letters,
    dot: f32,
    gap: f32,
    height: f32,
    metrics: Metrics,
    ink: Color,
    color: Color,
    /// 이름의 위로 더 눌리는 높이.
    above: f32,
}

impl Live for Name {
    fn version(&self) -> u64 {
        self.letters.id() << 32 | u64::from(self.color.0)
    }

    fn next(&self, _: Time) -> Next {
        Next::Rest
    }

    fn draw(&self, _: Time, painter: &mut dyn Painter) {
        let Self { dot, gap, height, metrics, above, .. } = *self;
        painter.fill(Rect::new(0.0, above + (height - dot) / 2.0, dot, dot), dot / 2.0, self.color);
        let baseline = above + (height - metrics.line) / 2.0 + metrics.baseline;
        painter.glyphs(&self.letters, 0..self.letters.units().len(), dot + gap, baseline, LABEL, self.ink);
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        self.ride.shift(now)
    }
}

/// 뒤가 빠졌을 수 있는 구간의 아래에 알리는 글.
struct CutShort {
    ride: Ride,
    words: Rc<Words>,
    width: f32,
    ink: Color,
}

impl Live for CutShort {
    fn version(&self) -> u64 {
        u64::from(self.ink.0)
    }

    fn next(&self, _: Time) -> Next {
        Next::Rest
    }

    fn draw(&self, _: Time, painter: &mut dyn Painter) {
        self.words.draw(painter, (0.0, 0.0), self.width, Side::Start, self.ink);
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        self.ride.shift(now)
    }
}

/// 듣는 점. 말소리가 클수록 둘레의 원이 커진다.
struct Dot {
    /// 다른 줄로 옮긴 뒤 있던 자리에서 흐려지는 점인지 여부.
    left: bool,
    ride: Ride,
    voice: Rc<RefCell<Voice>>,
    /// 글이 없을 때 보여 주는 글의 폭.
    silent: Option<f32>,
    size: f32,
    offset: (f32, f32),
    width: f32,
    color: Color,
}

impl Dot {
    fn caret(&self, now: Time) -> Option<Caret> {
        let story = self.ride.story.borrow();
        if self.left { story.left_caret(now) } else { story.caret(now) }
    }
}

impl Live for Dot {
    fn version(&self) -> u64 {
        // 글이 바뀌면 점이 새 자리에서 나타나기도 한다.
        let text = self.ride.story.borrow().paragraphs(Time::ZERO).last().map_or(0, |frame| frame.version);
        let mut hash = DefaultHasher::new();
        // 흐려지는 점은 말소리를 따라가지 않는다.
        let voice = if self.left { 0 } else { self.voice.borrow().count };
        (voice, text, self.color.0).hash(&mut hash);
        hash.finish()
    }

    fn next(&self, now: Time) -> Next {
        if self.left && self.caret(now).is_none() {
            return Next::Rest;
        }
        let wake = self.voice.borrow().wave.wake().map_or(Next::Rest, |at| Next::At(Time::from_millis(at)));
        if self.ride.story.borrow().moves(now) { Next::Vsync } else { wake }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let loud = {
            let mut voice = self.voice.borrow_mut();
            voice.wave.tick(now.as_millis() as u64);
            voice.wave.loudness
        };
        let caret = self.caret(now).filter(|_| self.silent.is_none());
        if self.left && caret.is_none() {
            return;
        }
        let (scale, alpha) = caret.map_or((1.0, 1.0), |caret| (caret.scale, caret.alpha));
        let mut circle = |scale: f32, alpha: f32| {
            let size = self.size * scale;
            let at = (self.size - size) / 2.0;
            painter.fill(Rect::new(at, at, size, size), size / 2.0, self.color.fade(alpha));
        };
        circle(scale * (1.0 + 1.5 * loud), alpha * (0.25 + 0.3 * loud));
        circle(scale, alpha);
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        let ((_, lift), _) = self.ride.shift(now);
        let story = self.ride.story.borrow();
        let (x, y) = match self.silent {
            Some(width) => (width, 0.0),
            None => self.caret(now).map_or((0.0, 0.0), |caret| (caret.x, caret.y)),
        };
        // 줄의 끝에 자리가 없으면 화면 옆의 여백에 둔다. 다음 줄로 넘기면 말이 이어질 때마다 줄 사이를 뛰어다닌다.
        // 빈 줄에는 떨어질 글이 없으므로 줄의 처음에 둔다.
        let x = (x + self.offset.0.min(x)).min(self.width + self.size / 3.0);
        let until = if story.moves(now) || now < self.ride.lift.end() { Time::MAX } else { Time::ZERO };
        ((x, y + self.offset.1 + lift), until)
    }
}

#[cfg(test)]
mod tests;
