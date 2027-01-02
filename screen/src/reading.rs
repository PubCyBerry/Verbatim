//! 받아쓴 글. 받아쓰는 화면과 기록이 함께 쓴다.
//!
//! 글의 배치와 움직임은 [`verbatim_core::flow`]가 정하고, 여기에서는 문단마다 항목 하나를 놓는다. 글이 바뀌는 동안 움직이는 문단만
//! 다시 그리고, 밀려나기만 하는 문단은 자리만 옮긴다.

use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    mem,
    ops::Range,
    rc::Rc,
};
use verbatim_core::tokens::{HAIR, REACH, ROUND_M, S1, S2, S3, S4, S5, S6, S8, TIGHT};

use verbatim_core::{
    flow::{Align, Block, Caret, Key, Part, Piece, Story, Text, Track, View, Way},
    fmt,
    ipc::{Event, Level},
    keyboard::moving::Wave,
    paint::{
        Bounds, Color, Colors, Face, Han, Letter, Letters, Metrics, Painter, Pose, Rect, Ruler, Spot, Style, Tint,
    },
    prose::full_text,
    record::speaker_name,
    say,
    shown::{Outline, as_said, first_offers, outline, part_place, part_text, removed_words},
    speaker::Cast,
    spring::{GLIDE, Place},
    state::{Segment, SegmentState, Unheard},
    words::tokens,
};

use crate::{
    avatar::{Avatar, Folk, Size},
    cover::At,
    item::{Act, Drag, Enter, Grab, Id, Item, Live, Look, Node, Order, Press, Role, Selection, TextBlock},
    page::{Chosen, Line, Measured, Room, Window},
    pages::sound::Heard,
    sheet::Spoken,
    stage::{Next, Time},
    veil::veil,
    widgets::{Side, Words, shortened},
};

/// 글자의 모양.
const PROSE: Face = Face::new(Style::Prose);
const LABEL: Face = Face::new(Style::Label);
const CAPTION: Face = Face { even_digits: true, ..Face::new(Style::Caption) };
/// 사람을 늘어놓은 줄의 이름.
const NAMED: Face = Face { strong: true, ..LABEL };

/// 글의 위와 아래에 두는 빈 곳(dp).
const ABOVE: f32 = S4;
const BELOW: f32 = S8;

/// 글과, 뒤가 빠졌을 수 있다고 알리는 글의 사이(dp).
const CUT: f32 = S1;

/// 여러 명이 말한 기록은 문단마다 말풍선에 담는다. 글자의 모양과, 안쪽의 여백, 모서리의 반지름, 화자의 이름에 붙는 모서리의 반지름(dp).
const TALK: Face = Face::new(Style::Body);
const PAD: (f32, f32) = (S3, S2);
const ROUND: f32 = ROUND_M;
const NOTCH: f32 = S1;

/// 화자의 그림 옆의 빈 곳, 화자가 바뀔 때와 이어 말할 때의 말풍선 사이, 이름의 아래, 이름과 시각의 사이(dp).
const BESIDE: f32 = S2;
const TURN: f32 = S5;
const NEXT: f32 = S1;
const BELOW_NAME: f32 = S1;
const TO_TIME: f32 = S2;

/// 듣고 있는 말풍선의 테두리와, 그 사이의 빈 곳의 두께(dp).
const RING: f32 = TIGHT;

/// 문단 사이와 화자의 이름이 차지하는 높이(dp).
const GAP: f32 = S5;
const NAME: f32 = S6;

/// 위아래 끝에서 글이 흐려지는 높이(dp).
const EDGE: f32 = S5;

/// 사람을 늘어놓는 줄에서 원과 원의 사이와, 이름이 원보다 양쪽으로 더 쓰는 폭(dp). 더 긴 이름은 줄인다.
const APART: f32 = S8;
const SPILL: f32 = S3;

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
    /// 사용자라고 표시한 화자.
    pub me: Option<i32>,
    /// 듣고 있는지 여부. 새로 생긴 글이 움직이며 나타나고, 글의 끝에 점을 둔다.
    pub live: bool,
    /// 듣고 있지만 들리지 않는 까닭.
    pub unheard: Option<Unheard>,
    /// 이 기록의 소리를 듣고 있거나 멈춰 두었으면 그 자리.
    pub heard: Option<Heard>,
}

/// 글을 놓는 자리와 모양.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    face: Face,
    /// 말풍선에 담는지 여부.
    talk: bool,
    /// 줄이 시작하는 왼쪽과 줄을 나누는 폭.
    left: f32,
    width: f32,
    /// 오른쪽에 붙인 글이 끝나는 자리. `left`에서 잰다.
    end: f32,
}

/// 배치할 글과, 그 둘레에 놓을 것.
struct Plotted {
    blocks: Vec<Block>,
    outline: Vec<Outline>,
    turns: Vec<Turn>,
    cut_short: Option<Rc<Words>>,
}

/// 글이나 그림이 놓인 자리와 크기. 위아래는 [`Reading::origin`]에서 잰다.
#[derive(Clone, Copy)]
struct Seat {
    at: (f32, f32),
    size: f32,
}

/// 글이 말풍선으로 바뀌거나 말풍선이 글로 돌아가는 움직임. 1에서 0으로 간다.
struct Slide {
    track: Track,
    /// 새 자리에서 옛 자리까지의 거리와, 새 크기에 대한 옛 크기의 비율.
    from: HashMap<Id, ((f32, f32), f32)>,
    /// 글이 바뀌며 한 번에 스크롤한 거리. 글의 위에 있는 것은 이만큼만 옮겨 온다.
    scrolled: f32,
}

/// 말풍선 하나.
struct Turn {
    /// 화자가 바뀐 첫 말풍선이면 그 화자.
    speaker: Option<i32>,
    mine: bool,
    /// 처음부터 이 말까지의 시간. 화자가 바뀐 첫 말풍선에만 적는다.
    time: Rc<Words>,
    /// 기록의 소리에서 이 말이 있는 자리(ms). 소리에 없으면 `None`.
    sound: Option<Range<u64>>,
}

impl Source<'_> {
    /// `speakers`는 이 글에 나오는 화자다.
    fn folk<'a>(&'a self, speakers: &'a [i32]) -> Folk<'a> {
        Folk { names: self.names, speakers, me: self.me }
    }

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
    waiting: Option<Plotted>,
    /// 화면에 있는 글이 말풍선에 담겨 있는지 여부. [`Self::talk`]는 담으려는지 여부라, 재기를 기다리는 동안에는 다르다.
    bubbled: bool,
    /// 글이 말풍선으로 바뀔 때, 있던 자리에서 옮겨 오는 것.
    slide: Option<Slide>,
    /// 마지막으로 배치한 문단, 화자의 그림, 이름이 놓인 자리.
    spots: HashMap<Id, Seat>,
    cast: Cast,
    /// 말풍선에 담아 보여 주는지 여부.
    talk: bool,
    outline: Vec<Outline>,
    /// 말풍선에 담는 기록이면 문단마다의 말풍선.
    turns: Vec<Turn>,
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
    /// 고를 수 있는 글로 넘긴 문단. [`Selection::blocks`]의 차례다.
    selectable: Vec<usize>,
    /// 사람을 늘어놓은 줄을 옆으로 민 거리와, 끌기 시작할 때의 거리.
    people: (f32, f32),
    /// 마지막으로 보인 화자의 이름과, 이름이 마지막으로 바뀐 때.
    named: HashMap<i32, String>,
    renamed: Option<Time>,
    /// 마지막으로 보인 화자와, 새 화자가 마지막으로 온 때.
    known: Vec<i32>,
    came: Option<Time>,
    /// 글의 위에서 함께 스크롤되는 줄이 차지하는 높이.
    pub above: f32,
    /// 마지막으로 배치한 [`Self::above`].
    was_above: f32,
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
            bubbled: false,
            slide: None,
            spots: HashMap::new(),
            cast: Cast::default(),
            talk: false,
            outline: Vec::new(),
            turns: Vec::new(),
            cut_short: None,
            origin: 0.0,
            lift: Track::rest(0.0),
            lines: Vec::new(),
            touched: None,
            selecting: None,
            selected: false,
            selectable: Vec::new(),
            people: (0.0, 0.0),
            named: HashMap::new(),
            renamed: None,
            known: Vec::new(),
            came: None,
            above: 0.0,
            was_above: 0.0,
        }
    }

    /// 받아쓰는 화면인지 여부.
    pub fn follows_end(&self) -> bool {
        self.follow_end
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

    /// 페이지의 [`crate::Page::dragged`]에서 부른다. 사람을 늘어놓은 줄이 화면보다 길면 옆으로 민다.
    pub fn dragged(&mut self, id: Id, drag: Drag) {
        if id == Id::one("people") {
            self.people.0 = self.people.1 - drag.by.0;
            if drag.ended {
                self.people.1 = self.people.0;
            }
        }
    }

    /// 고른 글이 있는 구간과 그 자리. 고칠 수 없으면 까닭을 돌려준다. 페이지의 [`crate::Page::chosen`]에서 부른다.
    pub fn chosen(&self, source: Source, from: At, to: At) -> Result<Chosen, &'static str> {
        let (apart, nothing) = (say::records::one_speaker_only(), say::records::select_again());
        let segment = |id| source.segments.iter().find(|segment| segment.id == id);
        let story = self.story.borrow();
        let units = |index: usize| story.letters(index);
        let blocks = from.0..=to.0;
        let mut found: Option<(Key, Range<usize>, String)> = None;
        for block in blocks {
            let index = *self.selectable.get(block).ok_or(nothing)?;
            let units = units(index).ok_or(nothing)?.units();
            let start = if block == from.0 { from.1 } else { 0 };
            let end = if block == to.0 { to.1.min(units.len()) } else { units.len() };
            for (key, range) in story.parts(index) {
                let (start, end) = (start.max(range.start), end.min(range.end));
                let blank = |unit: &u16| char::from_u32(u32::from(*unit)).is_some_and(char::is_whitespace);
                if start >= end || units[start..end].iter().all(blank) {
                    continue;
                }
                if found.is_some() {
                    return Err(apart);
                }
                // 조각 안에서의 자리를 바이트로 바꾼다.
                let bytes = |to: usize| String::from_utf16_lossy(&units[range.start..to]).len();
                let seen = String::from_utf16_lossy(&units[range.clone()]);
                found = Some((key, bytes(start)..bytes(end), seen));
            }
        }
        let ((id, run), range, seen) = found.ok_or(nothing)?;
        let segment = segment(id).filter(|segment| segment.state == SegmentState::Done).ok_or(nothing)?;
        if self.as_it_was && segment.said().trim() != segment.text.trim() {
            return Err(say::records::fix_in_tidied());
        }
        let place = part_place(segment, &self.cast, run).ok_or(nothing)?;
        // 고르는 동안 화면은 멈춰 있지만 글은 바뀔 수 있다. 보고 고른 글이 아니면 고치지 않는다.
        if segment.text[place.clone()] != seen {
            return Err(nothing);
        }
        let old = segment.text.get(place.start + range.start..place.start + range.end).ok_or(nothing)?;
        let start = place.start + range.start + (old.len() - old.trim_start().len());
        let old = old.trim().to_owned();
        Ok(Chosen { record: source.record, segment: id, range: start..start + old.len(), old })
    }

    /// 글 고르기가 끝났다. 그동안 온 글을 보여 준다.
    pub fn deselected(&mut self) {
        self.selected = false;
    }

    /// 누가 말했는지 센다. 한 번 배치할 때 가장 먼저 부른다.
    pub fn meet(&mut self, source: Source, now: Time) {
        self.cast = Cast::of(source.segments);
        self.note_names(source, now);
        // 말풍선에 담을지는 여기에서만 정한다. 혼자 말한 글은 큰 상자 하나가 되므로 글만 둔다. 받아쓰는 동안에도 글로 두었다가, 마치면
        // 말풍선으로 바꾼다. 말하는 도중에 화자가 늘 때마다 글의 크기가 달라지면 읽기 어렵다.
        self.talk = !self.cast.is_empty() && !source.live;
    }

    /// 이름을 보여 주는 화자의 수. 혼자 말했으면 0이다.
    pub fn crowd(&self) -> usize {
        self.cast.shares().len()
    }

    /// 화자의 이름이 바뀌었거나 새 화자가 왔으면 그때를 적는다. 기록을 열 때 있던 화자는 새로 온 것이 아니다.
    fn note_names(&mut self, source: Source, now: Time) {
        let speakers = self.speakers();
        if !self.outline.is_empty() && speakers.iter().any(|speaker| !self.known.contains(speaker)) {
            self.came = Some(now);
        }
        self.known.clone_from(&speakers);
        for speaker in speakers {
            let name = speaker_name(source.names, speaker);
            let before = self.named.insert(speaker, name.clone());
            if before.is_some_and(|before| before != name) {
                self.renamed = Some(now);
            }
        }
    }

    /// 화자의 이름이 바뀌어, 새 이름이 나타나고 옆의 것이 비켜 가는 중인지 여부.
    fn is_renamed(&self, now: Time) -> bool {
        self.renamed.is_some_and(|at| now < at + GLIDE.duration())
    }

    /// 이름을 보여 주는 화자.
    fn speakers(&self) -> Vec<i32> {
        self.cast.shares().iter().map(|(speaker, _)| *speaker).collect()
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
        let grown = self.above - std::mem::replace(&mut self.was_above, self.above);
        // 가운데를 읽고 있으면 글과 함께 스크롤되는 것의 높이가 달라진 만큼 스크롤해, 읽던 글을 그 자리에 둔다.
        let kept = if self.opened && room.top > 0.0 { grown } else { 0.0 };
        let moved = moved - kept;
        if moved != 0.0 {
            // 화자의 목록이 생겨 글이 내려가면 있던 자리에서 이어서 옮긴다. 화면을 돌려 달라진 것은 바로 옮긴다.
            let Place { at, velocity } = self.lift.at(room.now);
            let from = Place { at: at - moved, velocity };
            let still = !self.opened || room.reduced || turned;
            self.lift = if still { Track::rest(0.0) } else { Track::launch(from, 0.0, Way::Spring(GLIDE), room.now) };
        }
        self.origin = origin;
        let was = self.bubbled;
        let shown = self.show(source, area, kept, room);
        // 화면을 돌려 달라진 것은 바로 옮긴다.
        let changed = (was != self.bubbled && self.opened && !turned && !room.reduced).then_some(shown);
        let scrolled = kept + shown;
        if let Some(at) = self.selecting.take() {
            self.select(at, scrolled, (area.top, room.height - area.bottom), room);
        }
        self.place(source, scrolled, changed, room, items);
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
        let pad = if self.turns.is_empty() { 0.0 } else { room.dp(PAD.1) };
        pad + self.outline.len().checked_sub(1).map_or(0.0, |last| self.cut_height(last, room))
    }

    fn width(room: &mut Room) -> f32 {
        room.column().1
    }

    fn left(room: &mut Room) -> f32 {
        room.column().0
    }

    fn shape(&self, room: &mut Room) -> Shape {
        let (left, width) = room.column();
        if !self.talk {
            return Shape { face: PROSE, talk: false, left, width, end: width };
        }
        let beside = Size::M.of(room) + room.dp(BESIDE);
        let start = beside + room.dp(PAD.0);
        // 다른 쪽에도 그림의 자리만큼 비워, 누구의 말인지 말풍선의 자리로도 보이게 한다.
        let most = width - beside * 2.0;
        let inner = (most - room.dp(PAD.0) * 2.0).max(room.metrics(TALK).em * 4.0).floor();
        Shape { face: TALK, talk: true, left: left + start, width: inner, end: width - start - room.dp(PAD.0) }
    }

    /// 말풍선에 담아 보여 주는지 여부. [`Self::meet`]를 부른 뒤에 안다.
    pub fn talks(&self) -> bool {
        self.talk
    }

    /// 화자의 이름이 차지하는 높이. 아래의 말풍선과의 사이까지다.
    fn title_height(room: &mut Room) -> f32 {
        room.metrics(LABEL).line + room.dp(BELOW_NAME)
    }

    /// 바뀐 글을 넣고, 보던 글을 붙잡으려고 스크롤할 거리를 돌려준다.
    ///
    /// `kept`는 글의 위가 높아져 이미 스크롤하기로 한 거리다.
    fn show(&mut self, source: Source, area: Area, kept: f32, room: &mut Room) -> f32 {
        let shape = self.shape(room);
        let Shape { width, face, .. } = shape;
        let metrics = room.metrics(face);
        let resized = self.laid != Some((width, metrics));
        if self.selected && resized {
            // 줄이 달라지면 고른 자리가 맞지 않는다.
            self.selected = false;
            room.order(Order::Select(None));
        }
        if self.selected {
            return 0.0;
        }
        let top = room.top + kept + area.top - self.origin;
        let view = View {
            top,
            height: room.height - area.top - area.bottom,
            above: self.origin - area.top,
            below: self.tail(room) + room.dp(BELOW),
            at_end: self.follow_end && room.at_end,
        };
        if !(self.stale || resized || self.waiting.is_some()) {
            // 글이 그대로여도 화면이 낮아지면 끝을 보던 사람은 끝에 머문다. 아니면 그 뒤로 나오는 글이 화면의 밖에 있다.
            return if view.at_end { view.within(top, self.story.borrow().height()) - top } else { 0.0 };
        }
        let plotted = match self.waiting.take() {
            Some(plotted) if !self.stale => plotted,
            _ => self.plot(source, shape, room),
        };
        let blocks = &plotted.blocks;
        let mut story = self.story.borrow_mut();
        story.reduced = room.reduced;
        let missing: Vec<_> = {
            let letters = |block: &Block| (block.text.letters().clone(), Face { han: block.han, ..face });
            let faces: HashMap<u64, Face> = blocks.iter().map(letters).map(|(l, face)| (l.id(), face)).collect();
            let missing = story.unmeasured(blocks, room.ruler, face, width).cloned();
            missing.map(|letters| (letters.clone(), faces[&letters.id()])).collect()
        };
        let unknown = missing.iter().filter(|text| !room.measured.contains_key(text));
        self.stale = false;
        if unknown.map(|(letters, _)| letters.units().len()).sum::<usize>() > LONG {
            // 이미 폭을 받은 글도 함께 맡긴다. 새로 받으면 앞서 받은 것은 없어지므로, 빼고 맡기면 그 글을 다시 재야 한다.
            room.order(Order::Measure(missing));
            self.waiting = Some(plotted);
            // 잴 때까지 있던 글을 그대로 둔다.
            self.talk = self.bubbled;
            return 0.0;
        }
        let Plotted { blocks, outline, turns, cut_short } = plotted;
        (self.outline, self.turns, self.cut_short, self.bubbled) = (outline, turns, cut_short, shape.talk);
        let now = room.now;
        let scrolled = story.show(blocks, &mut Known(room.ruler, room.measured), face, width, view, now);
        self.laid = Some((width, metrics));
        self.opened = true;
        scrolled
    }

    /// 배치할 글을 만든다. 잴 때까지 기다릴 수 있으므로 화면에 있는 글의 것은 바꾸지 않는다.
    fn plot(&mut self, source: Source, shape: Shape, room: &mut Room) -> Plotted {
        let (outline, turns, cut_short) =
            (mem::take(&mut self.outline), mem::take(&mut self.turns), self.cut_short.take());
        let blocks = self.blocks(source, shape, room);
        Plotted {
            blocks,
            outline: mem::replace(&mut self.outline, outline),
            turns: mem::replace(&mut self.turns, turns),
            cut_short: mem::replace(&mut self.cut_short, cut_short),
        }
    }

    fn blocks(&mut self, source: Source, shape: Shape, room: &mut Room) -> Vec<Block> {
        let name_height = Self::name_height(room);
        let title = Self::title_height(room);
        self.cast = Cast::of(source.segments);
        self.outline = outline(&source.segments.iter().collect::<Vec<_>>(), &self.cast, self.as_it_was);
        let cut = self.outline.iter().any(|outline| outline.cut_short);
        // 말풍선의 아래에서는 말풍선의 끝에 맞추므로 안쪽의 여백까지 쓴다.
        let width = shape.width + if shape.talk { room.dp(PAD.0) * 2.0 } else { 0.0 };
        self.cut_short = cut.then(|| Rc::new(Words::new(say::models::cut_short(), CAPTION, width, room)));
        let known: HashMap<i32, &Segment> = source.segments.iter().map(|segment| (segment.id, segment)).collect();
        self.turns = if shape.talk { self.turns(source, &known, room) } else { Vec::new() };
        let offers = first_offers(source.segments);
        let block = |(i, Outline { speaker, close, parts, .. }): (usize, &Outline)| {
            let part = |&(id, run): &Key| {
                let segment = known[&id];
                Part {
                    key: (id, run),
                    tokens: part_text(
                        segment,
                        &self.cast,
                        run,
                        self.as_it_was,
                        offers.get(&id).map_or(&[], Vec::as_slice),
                    ),
                    removed: removed_words(segment),
                    pending: segment.pending(),
                    // 화자를 알게 되어 구간을 나눠 생긴 조각은 이미 읽은 글이다.
                    fresh: run == 0 && self.opened && source.live,
                }
            };
            let text = Text::new(parts.iter().map(part).collect());
            let above = i.checked_sub(1).map_or(0.0, |above| self.cut_height(above, room));
            let han = han(known[&parts[0].0]);
            if let Some(turn) = self.turns.get(i) {
                let apart = match turn.speaker {
                    _ if i == 0 => 0.0,
                    Some(_) => room.dp(PAD.1 + TURN),
                    None => room.dp(PAD.1 + NEXT),
                };
                let name = if turn.speaker.is_some() { title } else { 0.0 };
                let side = match turn.mine {
                    true => Align::End(shape.end),
                    false => Align::Start(0.0),
                };
                return Block { text, gap: above + apart + name + room.dp(PAD.1), han, side };
            }
            // 줄만 나눈 글이라도 이름이 있으면 띄운다. 이름을 누르는 곳이 앞의 글을 덮지 않아야 한다.
            let gap = if i == 0 || *close && speaker.is_none() { 0.0 } else { room.dp(GAP) };
            let name = if speaker.is_some() { name_height } else { 0.0 };
            Block { text, gap: gap + above + name, han, side: Align::Start(0.0) }
        };
        self.outline.iter().enumerate().map(block).collect()
    }

    fn turns(&self, source: Source, known: &HashMap<i32, &Segment>, room: &mut Room) -> Vec<Turn> {
        let start = source.segments.first().map_or(0, |segment| segment.started_at);
        // 구간의 가운데에서 화자가 바뀌었으면 그 사람이 말하기 시작한 때부터 센다.
        let inside = |segment: &Segment, run: usize| {
            let turn = segment.turns.get(run).filter(|_| run > 0);
            turn.map_or(0, |turn| turn.start_ms.max(0) as u64)
        };
        let first = |outline: &Outline| {
            let (id, run) = outline.parts[0];
            (known[&id], inside(known[&id], run))
        };
        let sound = |outline: &Outline| {
            let (segment, inside) = first(outline);
            Some(segment.at_ms? + inside)
        };
        let mut current = None;
        let turn = |(i, outline): (usize, &Outline)| {
            current = outline.speaker.or(current);
            let (segment, inside) = first(outline);
            let time = sound(outline).unwrap_or(segment.started_at.saturating_sub(start) + inside);
            let time = Rc::new(Words::single(&fmt::clock(time), CAPTION, room));
            let end = || self.outline[i + 1..].iter().find_map(sound).unwrap_or(u64::MAX);
            Turn {
                speaker: outline.speaker,
                mine: current.is_some() && current == source.me,
                time,
                sound: sound(outline).map(|start| start..end().max(start)),
            }
        };
        self.outline.iter().enumerate().map(turn).collect()
    }

    /// 보이는 문단과 그 가까이에 있는 문단을 놓는다. 글이 말풍선으로 바뀌었으면 `changed`는 글이 바뀌며 스크롤한 거리다.
    fn place(&mut self, source: Source, scrolled: f32, changed: Option<f32>, room: &mut Room, items: &mut Vec<Item>) {
        let shape = self.shape(room);
        let Shape { left, width, .. } = shape;
        let (origin, now) = (self.origin, room.now);
        let metrics = room.metrics(shape.face);
        let shared = self.story.clone();
        let story = shared.borrow();
        self.lines.clear();
        let near = |top: f32, height: f32| room.is_near(origin + top - scrolled, height);
        let frames: Vec<_> = story
            .paragraphs(now)
            .filter(|frame| near(frame.rest, frame.height) || near(frame.y, frame.height))
            .map(|frame| {
                (frame.index, frame.key, Rect::new(frame.rest_x, frame.rest, frame.width, frame.height), frame.version)
            })
            .collect();
        let lift = self.lift;
        let ride = |index: usize| Ride { story: shared.clone(), index: Some(index), lift };
        let (first, mut spots) = (items.len(), HashMap::new());
        for &(index, key, rest, version) in &frames {
            let number = number(key);
            let (top, height) = (origin + rest.y, rest.h);
            let speaker = self.outline.get(index).and_then(|outline| outline.speaker);
            let turn = self.turns.get(index);
            let mine = turn.is_some_and(|turn| turn.mine);
            if let Some(turn) = turn {
                let text = rest.shifted(left, origin);
                self.bubble(source, turn, number, text, || ride(index), (&mut spots, items), room);
            } else if let Some(speaker) = speaker {
                items.extend(self.name(source, speaker, (number, top), || ride(index), &mut spots, room));
            }
            let look = Paragraph { ride: ride(index), version, colors: room.colors, mine, metrics, width };
            let rect = Rect::new(left + rest.x, top, width, height);
            let mut item = Item::new(Id("para", number), rect, Look::Live(Rc::new(look)));
            (item.glides, item.enter, item.bleed) = (false, Enter::None, metrics.line);
            spots.insert(item.id, Seat { at: (rect.x, rect.y), size: metrics.em });
            items.push(item);
            if let Some(words) = self.cut_short.clone().filter(|_| self.outline.get(index).is_some_and(|o| o.cut_short))
            {
                let below = if turn.is_some() { room.dp(PAD.1) } else { 0.0 } + room.dp(CUT);
                // 말풍선의 끝에 맞춘다. 사용자의 말풍선은 오른쪽 끝이다.
                let (wide, pad) = (words.width(), if turn.is_some() { room.dp(PAD.0) } else { 0.0 });
                let (x, side) = match mine {
                    true => (left + shape.end + pad - wide, Side::End),
                    false => (left - pad, Side::Start),
                };
                let rect = Rect::new(x, top + height + below, wide, words.height());
                let look = CutShort { ride: ride(index), words, width: wide, side, ink: room.colors.ink_2 };
                let mut item = Item::new(Id("cut-short", number), rect, Look::Live(Rc::new(look)));
                (item.glides, item.enter) = (false, Enter::Fade);
                items.push(item.node(Role::Text, say::models::cut_short()));
            }
            self.touches(&story, index, (left, origin, scrolled), source, room, items);
        }
        spots.values_mut().for_each(|seat| seat.at.1 -= origin);
        self.slide(changed, &spots, now);
        if let Some(slide) = &self.slide {
            for item in &mut items[first..] {
                slide.carry(item, &spots, origin);
            }
        }
        self.spots = spots;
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
            let text = source.unheard.map_or_else(say::records::still_listening, Unheard::text);
            self.listen((left, width), metrics, text, room, items);
        }
    }

    /// 문단의 뒤에 놓는 말풍선. 화자가 바뀐 첫 말풍선이면 그 위에 화자의 그림과 이름과 시각도 놓는다. `text`는 글이 놓인 자리다.
    #[allow(clippy::too_many_arguments)]
    fn bubble(
        &self,
        source: Source,
        turn: &Turn,
        number: u64,
        text: Rect,
        ride: impl Fn() -> Ride,
        (spots, items): (&mut HashMap<Id, Seat>, &mut Vec<Item>),
        room: &mut Room,
    ) {
        let (pad, colors) = ((room.dp(PAD.0), room.dp(PAD.1)), room.colors);
        // 글이 바로 나오므로 말풍선도 바로 보인다. 글로 돌아가면 있던 자리에서 흐려진다.
        let id = Id("bubble", number);
        let enter = if self.spots.contains_key(&id) { Enter::Fade } else { Enter::None };
        spots.insert(id, Seat { at: (text.x, text.y), size: 1.0 });
        let playing = || Some(Sounding { heard: source.heard?, within: turn.sound.clone()? });
        let rect = Rect::new(text.x - pad.0, text.y - pad.1, text.w + pad.0 * 2.0, text.h + pad.1 * 2.0);
        let look = Bubble {
            ride: ride(),
            size: (rect.w, rect.h),
            round: room.dp(ROUND),
            notch: turn.speaker.map(|_| (room.dp(NOTCH), turn.mine)),
            color: bubble_color(turn.mine, &colors),
            ring: (room.dp(RING), colors.canvas, colors.accent),
            playing: playing(),
        };
        let mut item = Item::new(id, rect, Look::Live(Rc::new(look)));
        (item.glides, item.enter, item.bleed) = (false, enter, room.dp(RING) * 2.0);
        items.push(item);

        let Some(speaker) = turn.speaker else { return };
        let (title, label) = (Self::title_height(room), room.metrics(LABEL));
        let (top, near) = (rect.y - title, room.dp(TIGHT));
        // 이름이 있으면 이름의 옆에, 사용자의 말풍선이면 그 끝에 맞춰 적는다. 밑선은 이름과 같다.
        let words = turn.time.clone();
        let mut mark = |x: f32, room: &mut Room| {
            let down = label.baseline - room.metrics(CAPTION).baseline;
            let at = Rect::new(x, top + down, words.width(), words.height());
            let inks = (colors.ink_3, colors.accent);
            let look = TimeMark { ride: ride(), words: words.clone(), inks, playing: playing() };
            let item = Item::new(Id("time", number), at, Look::Live(Rc::new(look)));
            items.push(Item { glides: false, enter, ..item });
        };
        if turn.mine {
            return mark(rect.x + rect.w - near - turn.time.width(), room);
        }
        let (size, left, apart) = (Size::M.of(room), rect.x + near, room.dp(TO_TIME));
        let speakers = self.speakers();
        let name = source.folk(&speakers).name(speaker);
        let space = Self::left(room) + Self::width(room) - left - apart - turn.time.width();
        let words = shortened(&name, LABEL, space, room);
        mark(left + words.width + apart, room);

        let at = (rect.x - room.dp(BESIDE) - size, top);
        items.push(self.portrait(source, (speaker, number), (at, Size::M), ride(), spots, room));
        // 그림과 이름을 함께 누른다. 눌리는 곳은 앞의 말풍선과의 사이까지 넓힌다.
        let (inside, above) = (left - at.0, room.dp(TURN - S1));
        let rect = Rect::new(at.0, top - above, inside + words.width, above + title + pad.1);
        let look = Title { ride: ride(), words, at: (inside, above + label.baseline), ink: colors.ink_2 };
        let item = Item::new(named("name", number, &name), rect, Look::Live(Rc::new(look)));
        let item = Item { glides: false, enter: self.naming(room.now), ..item };
        let seat = Seat { at: (left, top + label.baseline), size: label.em };
        spots.extend([(item.id, seat), (Id("time", number), seat)]);
        items.push(item.act(Act::Own("speaker", speaker as u64), Press::Small).node(Role::Button, name));
    }

    /// 글이 말풍선으로 바뀌었으면(`changed`) 있던 자리에서 새 자리(`spots`)로 옮겨 가기 시작한다.
    fn slide(&mut self, changed: Option<f32>, spots: &HashMap<Id, Seat>, now: Time) {
        self.slide = self.slide.take().filter(|slide| now < slide.track.end());
        let Some(scrolled) = changed else { return };
        let from = |(id, new): (&Id, &Seat)| {
            let old = self.spots.get(id)?;
            Some((*id, ((old.at.0 - new.at.0, old.at.1 - new.at.1 + scrolled), old.size / new.size)))
        };
        let from = spots.iter().filter_map(from).collect();
        self.slide = Some(Slide { track: Track::new(1.0, 0.0, Way::Spring(GLIDE), now), from, scrolled });
    }

    /// 글의 위에 있어 함께 스크롤되는 것이, 글이 바뀌며 스크롤한 만큼 튀지 않고 옮겨 가게 한다.
    pub fn steady(&self, items: &mut [Item]) {
        if let Some(slide) = self.slide.as_ref().filter(|slide| slide.scrolled != 0.0) {
            items.iter_mut().for_each(|item| slide.wrap(item, (0.0, slide.scrolled), 1.0, ((0.0, 0.0), false)));
        }
    }

    /// 이름과 그림이 나타나는 모습.
    fn naming(&self, now: Time) -> Enter {
        if self.is_renamed(now) { Enter::Follow } else { Enter::Fade }
    }

    /// 이름의 옆에 놓는 화자의 그림.
    fn portrait(
        &self,
        source: Source,
        (speaker, number): (i32, u64),
        (at, size): ((f32, f32), Size),
        ride: Ride,
        spots: &mut HashMap<Id, Seat>,
        room: &mut Room,
    ) -> Item {
        let speakers = self.speakers();
        let folk = source.folk(&speakers);
        let (name, avatar, wide) = (folk.name(speaker), Avatar::new(speaker, folk, size, room), size.of(room));
        let mut hash = DefaultHasher::new();
        (&name, avatar.tone.back.0, avatar.tone.ink.0).hash(&mut hash);
        let look = Portrait { ride, avatar, version: hash.finish() };
        let rect = Rect::new(at.0, at.1, wide, wide);
        let item = Item::new(named("avatar", number, &name), rect, Look::Live(Rc::new(look)));
        spots.insert(item.id, Seat { at, size: wide });
        Item { glides: false, enter: self.naming(room.now), ..item }
    }

    /// 문단의 구간마다 누르고 읽는 자리를 놓는다. 끝나지 않는 문단에는 구간이 수천 개일 수 있으므로, 문단처럼 보이는 곳과 그 가까이만 놓는다.
    fn touches(
        &mut self,
        story: &Story,
        index: usize,
        (left, origin, scrolled): (f32, f32, f32),
        source: Source,
        room: &mut Room,
        items: &mut Vec<Item>,
    ) {
        let units = story.paragraph(index, room.now).map(|frame| frame.letters.clone());
        let Some(units) = units else { return };
        for (key, range) in story.parts(index) {
            let spots = story.spots(index, range.clone(), room.ruler);
            let Some(first) = spots.first().map(|spot| spot.rect) else { continue };
            let whole = spots.iter().map(|spot| spot.rect).fold(first, union);
            if !room.is_near(origin + whole.y - scrolled, whole.h) {
                continue;
            }
            let pending = source.segments.iter().any(|segment| segment.id == key.0 && segment.pending());
            let act = (!pending).then_some(Act::Own("segment", key.0 as u64));
            let place = |rect: Rect| rect.shifted(left, origin);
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
    fn name(
        &self,
        source: Source,
        speaker: i32,
        (number, top): (u64, f32),
        ride: impl Fn() -> Ride,
        spots: &mut HashMap<Id, Seat>,
        room: &mut Room,
    ) -> [Item; 2] {
        let (size, gap, height) = (Size::S.of(room), room.dp(S2), Self::name_height(room));
        let (left, metrics, speakers) = (Self::left(room), room.metrics(LABEL), self.speakers());
        let name = source.folk(&speakers).name(speaker);
        let words = shortened(&name, LABEL, Self::width(room) - size - gap, room);
        // 눌리는 곳은 앞 문단과의 사이까지 넓힌다. 아래로 넓히면 글의 첫 줄을 가린다.
        let above = (room.dp(REACH) - height).max(0.0);
        let at = (left, top - height + (height - size) / 2.0);
        let face = self.portrait(source, (speaker, number), (at, Size::S), ride(), spots, room);
        let width = (size + gap + words.width).max(room.dp(REACH));
        let rect = Rect::new(left, top - height - above, width, above + height);
        let baseline = above + (height - metrics.line) / 2.0 + metrics.baseline;
        let look = Title { ride: ride(), words, at: (size + gap, baseline), ink: room.colors.ink_2 };
        let item = Item::new(named("name", number, &name), rect, Look::Live(Rc::new(look)));
        let item = Item { glides: false, enter: self.naming(room.now), ..item };
        // 말풍선으로 바뀌면 시각은 이름의 옆에서 이름과 함께 옮겨 간다.
        let seat = Seat { at: (left + size + gap, rect.y + baseline), size: metrics.em };
        spots.extend([(item.id, seat), (Id("time", number), seat)]);
        [face, item.act(Act::Own("move", number), Press::Small).node(Role::Button, name)]
    }

    /// 듣는 동안 글의 끝에 두는 점. 글이 없으면 그 자리에 `text`를 적는다.
    fn listen(&self, (left, width): (f32, f32), metrics: Metrics, text: &str, room: &mut Room, items: &mut Vec<Item>) {
        let mut silent = None;
        if self.outline.is_empty() && self.waiting.is_none() {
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
        let size = room.dp(S2);
        let dot = |left| Dot {
            left,
            ride: Ride { story: self.story.clone(), index: None, lift: self.lift },
            voice: self.voice.clone(),
            silent,
            size,
            // 글의 끝에서 공백 하나와 조금 더 떨어진다.
            offset: (room.dp(S3), (metrics.line - size) / 2.0 - room.dp(HAIR)),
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

    /// 사람마다 원과 이름과 말한 비율을 늘어놓은 줄. 줄의 높이를 돌려주고, 혼자 말했으면 놓지 않는다.
    ///
    /// 글과 함께 스크롤된다. 말풍선마다 이름이 있으므로 읽는 동안 위에 붙여 둘 까닭이 없다.
    pub fn people(&mut self, source: Source, top: f32, room: &mut Room, items: &mut Vec<Item>) -> f32 {
        if self.cast.is_empty() {
            return 0.0;
        }
        let (left, width, colors) = (Self::left(room), Self::width(room), room.colors);
        let (size, apart, near) = (Size::L.of(room), room.dp(APART), room.dp(S2));
        let (label, wide) = (room.metrics(NAMED), size + apart);
        let height = size + near + label.line + room.metrics(CAPTION).line;
        let (shares, speakers) = (self.cast.shares(), self.speakers());
        let folk = source.folk(&speakers);
        self.people.0 = self.people.0.clamp(0.0, (wide * shares.len() as f32 - apart - width).max(0.0));

        let mut row = Item::new(Id::one("people"), Rect::new(left, top, width, height), Look::none());
        row.grab = Grab::Across;
        items.push(row);
        // 이름은 원의 가운데에 맞춘다. 원의 왼쪽 끝이 글과 버튼의 끝과 나란하다.
        let mut x = left - apart / 2.0 - self.people.0;
        // 새로 온 사람은 화면의 옆에서 밀려 들어오고, 있던 사람은 자리가 바뀌면 미끄러진다.
        let came = self.came.is_some_and(|at| room.now < at + GLIDE.duration());
        let enter = if came { Enter::Slide(room.width - left, 0.0) } else { self.naming(room.now) };
        // 나란한 화면에서는 왼쪽에 목록이 있다. 밀려 나간 만큼은 놓지 않는다.
        let edge = room.insets[3];
        // 이름을 붙이지 않은 화자의 이름을 줄이면 몇 번인지 알 수 없다. 하나라도 들어가지 않으면 모두 번호만 적는다.
        let most = size + room.dp(SPILL) * 2.0;
        let mut numbered = speakers.iter().filter(|&&speaker| folk.number(speaker).is_some());
        let whole = numbered.all(|&speaker| room.line(&folk.name(speaker), NAMED).width <= most);
        for (speaker, share) in shares {
            let out = (edge - x).max(0.0);
            if out >= wide {
                x += wide;
                continue;
            }
            let (name, avatar) = (folk.name(speaker), Avatar::new(speaker, folk, Size::L, room));
            let words = match folk.number(speaker) {
                Some(number) if !whole => room.line(&number, NAMED),
                _ => shortened(&name, NAMED, most, room),
            };
            let percent = Words::single(&format!("{share}%"), CAPTION, room);
            let mut draw = |painter: &mut dyn Painter| {
                avatar.draw(painter, (apart / 2.0, 0.0));
                let (all, at) = (0..words.letters.units().len(), (wide - words.width) / 2.0);
                painter.glyphs(&words.letters, all, at, size + near + label.baseline, NAMED, colors.ink);
                percent.draw(painter, (0.0, size + near + label.line), wide, Side::Center, colors.ink_3);
            };
            let look = Look::paint(|painter| {
                if out == 0.0 {
                    return draw(painter);
                }
                let seen = Rect::new(out, 0.0, wide - out, height);
                painter.posed(Pose { x: -out, ..Pose::default() }, Some(seen), &mut draw);
            });
            let own = source.me == Some(speaker) && name != say::records::me();
            let value = if own { format!("{}, {share}%", say::records::me()) } else { format!("{share}%") };
            let item =
                Item::new(named("person", speaker as u64, &name), Rect::new(x + out, top, wide - out, height), look);
            let item = item.act(Act::Own("speaker", speaker as u64), Press::Small);
            let node = Some(Node { value: Some(value), ..Node::new(Role::Button, name) });
            items.push(Item { enter, node, ..item });
            x += wide;
        }
        height
    }

    /// 위아래에서 글을 가리는 면. 글보다 뒤에, 머리의 버튼보다 앞에 적는다.
    pub fn edges(area: Area, room: &Room, items: &mut Vec<Item>) {
        let (canvas, edge, left) = (room.colors.canvas, room.dp(EDGE), room.insets[3]);
        let width = room.width - left;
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
            let item = Item::new(Id::one(id), Rect::new(left, top, width, height), look).pinned();
            items.push(Item { solid: true, bleed: edge, glides: false, enter: Enter::None, ..item });
        };
        push("head", 0.0, area.top, head);
        push("foot", room.height - area.bottom, area.bottom, foot);
    }

    /// 글의 `(x, y)`에 있는 낱말부터 고르게 한다.
    fn select(&mut self, (x, y): (f32, f32), scrolled: f32, seen: (f32, f32), room: &mut Room) {
        let story = self.story.borrow();
        let Some(hit) = story.at(x, y, room.ruler) else { return };
        let (left, top) = (self.shape(room).left, self.origin - room.top - scrolled);
        let (from, to) = (-SELECTABLE * room.height, (1.0 + SELECTABLE) * room.height);
        let mut first = None;
        let (mut blocks, mut selectable) = (Vec::new(), Vec::new());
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
            selectable.push(frame.index);
        }
        let Some((block, word)) = first.filter(|(_, range)| !range.is_empty()) else { return };
        drop(story);
        (self.selected, self.selectable) = (true, selectable);
        let (from, to) = ((block, word.start), (block, word.end));
        let veil = self.turns.get(hit.index).map(|turn| chosen_veil(turn.mine, &room.colors));
        room.order(Order::Select(Some(Selection { blocks, from, to, seen, veil })));
    }
}

fn number((segment, run): Key) -> u64 {
    (segment as u64) << 12 | run as u64
}

/// [`number`]를 되돌린 것.
/// 이름이 바뀌면 다른 것이 되어, 앞의 이름이 사라지고 새 이름이 나타난다.
fn named(kind: &'static str, number: u64, name: &str) -> Id {
    let mut hash = DefaultHasher::new();
    (number, name).hash(&mut hash);
    Id(kind, hash.finish())
}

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

/// 구간의 언어에 맞는 한자의 모양. 언어를 모르면 가나가 든 글만 일본어로 본다.
fn han(segment: &Segment) -> Han {
    match segment.language.as_deref() {
        Some("ja") => Han::Japanese,
        Some("zh") => Han::Chinese,
        Some("ko") => Han::Korean,
        None if segment.text.contains(|c| matches!(c, 'ぁ'..='ヿ')) => Han::Japanese,
        _ => Han::System,
    }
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

impl Slide {
    /// 있던 자리에서 옮겨 오게 한다. 말풍선과 알리는 글은 문단을, 시각은 이름이 있으면 이름을 따라간다.
    fn carry(&self, item: &mut Item, spots: &HashMap<Id, Seat>, origin: f32) {
        let leader = match item.id.0 {
            "bubble" | "cut-short" => Id("para", item.id.1),
            "time" if !self.from.contains_key(&item.id) => Id("para", item.id.1),
            _ => item.id,
        };
        let (Some(&(by, scale)), Some(seat)) = (self.from.get(&leader), spots.get(&leader)) else { return };
        let scale = if matches!(item.id.0, "time" | "cut-short") { 1.0 } else { scale };
        let pivot = (seat.at.0 - item.rect.x, seat.at.1 + origin - item.rect.y);
        // 글과 이름은 처음부터 보이고, 말풍선의 면과 시각은 그 뒤와 옆에서 드러난다.
        let hidden = item.id.0 == "bubble" && !self.from.contains_key(&item.id) || item.id.0 == "time";
        self.wrap(item, by, scale, (pivot, hidden));
    }

    fn wrap(&self, item: &mut Item, by: (f32, f32), scale: f32, (pivot, hidden): ((f32, f32), bool)) {
        // 커진 만큼 항목의 밖으로 나간다.
        item.bleed += (scale - 1.0).max(0.0) * item.rect.w.max(item.rect.h);
        let look = mem::replace(&mut item.look, Look::none());
        item.look = Look::Live(Rc::new(Carried { look, by, scale, pivot, hidden, track: self.track }));
    }
}

/// 있던 자리와 크기에서 옮겨 오는 것.
struct Carried {
    look: Look,
    by: (f32, f32),
    /// 처음의 크기와, 커지거나 줄어도 움직이지 않는 자리.
    scale: f32,
    pivot: (f32, f32),
    /// 처음에는 보이지 않는지 여부.
    hidden: bool,
    track: Track,
}

impl Live for Carried {
    fn version(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        self.track.end().hash(&mut hash);
        if let Look::Live(look) = &self.look {
            look.version().hash(&mut hash);
        }
        hash.finish()
    }

    fn next(&self, now: Time) -> Next {
        match &self.look {
            _ if (self.hidden || self.scale != 1.0) && now < self.track.end() => Next::Vsync,
            Look::Live(look) => look.next(now),
            Look::Marks(_) => Next::Rest,
        }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let part = self.track.at(now).at;
        let scale = 1.0 + (self.scale - 1.0) * part;
        let alpha = if self.hidden { (1.0 - part).clamp(0.0, 1.0) } else { 1.0 };
        if (scale, alpha) == (1.0, 1.0) {
            return self.look.draw(now, painter);
        }
        let pose = Pose { scale, alpha, pivot: self.pivot, ..Pose::default() };
        painter.posed(pose, None, &mut |painter| self.look.draw(now, painter));
    }

    fn pressed(&self, on: bool, now: Time) {
        if let Look::Live(look) = &self.look {
            look.pressed(on, now);
        }
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        let ((x, y), until) = match &self.look {
            Look::Live(look) => look.shift(now),
            Look::Marks(_) => ((0.0, 0.0), Time::ZERO),
        };
        let part = self.track.at(now).at;
        ((x + self.by.0 * part, y + self.by.1 * part), until.max(self.track.end()))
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
        let frame = self.index.and_then(|index| story.paragraph(index, now));
        let (x, y, until) = frame.map_or((0.0, 0.0, Time::ZERO), |f| (f.x - f.rest_x, f.y - f.rest, f.glides_until));
        ((x, y + lift), until.max(self.lift.end()))
    }
}

/// 글자의 아래에 긋는 점선. 바꾸지 않은 글이므로 글자의 색은 그대로 두고 밑에만 긋는다. `at`은 글자가 놓인 선의 왼쪽 끝이다.
pub fn dot_under(at: (f32, f32), width: f32, em: f32, color: Color, painter: &mut dyn Painter) {
    let (size, step) = (em * 0.1, em * 0.24);
    // 끝이 글자의 끝과 맞게 사이를 고르게 나눈다.
    let count = ((width - size) / step).round().max(1.0);
    let step = (width - size) / count;
    for i in 0..=count as usize {
        let rect = Rect::new(at.0 + i as f32 * step, at.1 + em * 0.2, size, size);
        painter.fill(rect, size / 2.0, color);
    }
}

fn draw(piece: &Piece, metrics: Metrics, colors: &Colors, painter: &mut dyn Painter) {
    let Piece { letters, face, range, x, y, width, scale, shown, alpha, ink, strike, dotted, .. } = piece;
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
        if *dotted {
            dot_under((*x, y + metrics.baseline), *width, metrics.em, colors.ink_3.fade(*alpha), painter);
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

/// 말풍선. 모서리 하나는 화자의 그림이나 화면의 끝을 향해 덜 둥글다.
struct Bubble {
    ride: Ride,
    size: (f32, f32),
    round: f32,
    /// 덜 둥근 모서리의 반지름과, 그것이 오른쪽 위인지 여부. 아니면 왼쪽 위다.
    notch: Option<(f32, bool)>,
    color: Color,
    /// 듣는 동안 두르는 테두리의 두께와, 말풍선과의 사이의 색, 테두리의 색.
    ring: (f32, Color, Color),
    playing: Option<Sounding>,
}

/// 기록의 소리를 듣는 동안, 지금 들리는 말인지를 화면의 시계로 아는 것.
#[derive(Clone, PartialEq)]
struct Sounding {
    heard: Heard,
    within: Range<u64>,
}

impl Sounding {
    fn is_on(&self, now: Time) -> bool {
        self.within.contains(&self.heard.at(now, u64::MAX))
    }

    /// 들리기 시작하거나 끝나는 다음 때.
    fn next(&self, now: Time) -> Next {
        let at = self.heard.at(now, u64::MAX);
        let edges = [self.within.start, self.within.end];
        let next = edges.into_iter().find(|&edge| edge > at && edge < u64::MAX).filter(|_| self.heard.since.is_some());
        next.map_or(Next::Rest, |edge| Next::At(now + Time::from_millis(edge - at)))
    }

    fn hash(&self, hasher: &mut DefaultHasher) {
        (self.heard.at_ms, self.heard.since, &self.within).hash(hasher);
    }
}

impl Bubble {
    fn fill(&self, grow: f32, color: Color, painter: &mut dyn Painter) {
        let (width, height) = (self.size.0 + grow * 2.0, self.size.1 + grow * 2.0);
        let round = (self.round + grow).min(width / 2.0).min(height / 2.0);
        painter.fill(Rect::new(-grow, -grow, width, height), round, color);
        if let Some((notch, right)) = self.notch {
            // 덜 둥근 면을 모서리에 겹친다. 나머지 세 모서리는 큰 면의 안쪽에 있다.
            let side = round * 2.0;
            let left = if right { self.size.0 + grow - side } else { -grow };
            painter.fill(Rect::new(left, -grow, side, side), notch + grow, color);
        }
    }
}

/// 말풍선 위의 시각. 듣고 있는 말이면 색이 다르다.
struct TimeMark {
    ride: Ride,
    words: Rc<Words>,
    inks: (Color, Color),
    playing: Option<Sounding>,
}

impl Live for TimeMark {
    fn version(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        (self.inks.0.0, self.inks.1.0, self.words.width().to_bits()).hash(&mut hash);
        self.playing.iter().for_each(|playing| playing.hash(&mut hash));
        hash.finish()
    }

    fn next(&self, now: Time) -> Next {
        self.playing.as_ref().map_or(Next::Rest, |playing| playing.next(now))
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let on = self.playing.as_ref().is_some_and(|playing| playing.is_on(now));
        let ink = if on { self.inks.1 } else { self.inks.0 };
        self.words.draw(painter, (0.0, 0.0), self.words.width(), Side::Start, ink);
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        self.ride.shift(now)
    }
}

impl Live for Bubble {
    fn version(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        let (width, height) = self.size;
        (width.to_bits(), height.to_bits(), self.color.0, self.notch.map(|(_, right)| right)).hash(&mut hash);
        self.playing.iter().for_each(|playing| playing.hash(&mut hash));
        hash.finish()
    }

    fn next(&self, now: Time) -> Next {
        self.playing.as_ref().map_or(Next::Rest, |playing| playing.next(now))
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        if self.playing.as_ref().is_some_and(|playing| playing.is_on(now)) {
            let (thick, apart, color) = self.ring;
            self.fill(thick * 2.0, color, painter);
            self.fill(thick, apart, painter);
        }
        self.fill(0.0, self.color, painter);
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        self.ride.shift(now)
    }
}

/// 이름의 옆에 있는 화자의 그림.
struct Portrait {
    ride: Ride,
    avatar: Avatar,
    version: u64,
}

impl Live for Portrait {
    fn version(&self) -> u64 {
        self.version
    }

    fn next(&self, _: Time) -> Next {
        Next::Rest
    }

    fn draw(&self, _: Time, painter: &mut dyn Painter) {
        self.avatar.draw(painter, (0.0, 0.0));
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        self.ride.shift(now)
    }
}

/// 글의 위에 적는 화자의 이름.
struct Title {
    ride: Ride,
    words: Line,
    /// 눌리는 곳에서 글의 왼쪽 끝과 밑선.
    at: (f32, f32),
    ink: Color,
}

impl Live for Title {
    fn version(&self) -> u64 {
        self.words.letters.id() << 32 | u64::from(self.ink.0)
    }

    fn next(&self, _: Time) -> Next {
        Next::Rest
    }

    fn draw(&self, _: Time, painter: &mut dyn Painter) {
        let all = 0..self.words.letters.units().len();
        painter.glyphs(&self.words.letters, all, self.at.0, self.at.1, LABEL, self.ink);
    }

    fn shift(&self, now: Time) -> ((f32, f32), Time) {
        self.ride.shift(now)
    }
}

pub(crate) fn bubble_color(mine: bool, colors: &Colors) -> Color {
    if mine { colors.accent_soft } else { colors.bubble }
}

/// 말풍선의 글을 고를 때 덮는 색. 글자도 함께 덮으므로 조금만 바꾼다.
pub(crate) fn chosen_veil(mine: bool, colors: &Colors) -> Color {
    let base = bubble_color(mine, colors);
    veil(base, base.mix(colors.accent, 0.24))
}

struct Paragraph {
    ride: Ride,
    version: u64,
    colors: Colors,
    /// "나"의 말풍선에 있는지 여부.
    mine: bool,
    metrics: Metrics,
    width: f32,
}

impl Live for Paragraph {
    fn version(&self) -> u64 {
        // 색이 바뀌어도 다시 그린다.
        self.version << 9 | u64::from(self.mine) << 8 | u64::from(self.colors.tone())
    }

    fn next(&self, now: Time) -> Next {
        let story = self.ride.story.borrow();
        let frame = self.ride.index.and_then(|index| story.paragraph(index, now));
        if frame.is_some_and(|frame| now < frame.until) { Next::Vsync } else { Next::Rest }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let (story, Some(index)) = (self.ride.story.borrow(), self.ride.index) else { return };
        let Some(frame) = story.paragraph(index, now) else { return };
        let mut colors = self.colors;
        if self.mine {
            // 바탕에 색이 있어 `ink_3`로는 명암비가 모자란다.
            colors.ink_3 = colors.ink_2;
        }
        if frame.by_system {
            let tint = |tone: verbatim_core::flow::Tone| Tint {
                range: tone.range,
                color: colors.ink_3.mix(colors.ink, tone.ink),
                strike: tone.strike,
            };
            let tints: Vec<_> = story.tones(index).into_iter().map(tint).collect();
            return painter.block(frame.letters, self.width, (0.0, 0.0), frame.face, &tints);
        }
        story.draw_paragraph(index, now, |piece| draw(&piece, self.metrics, &colors, painter));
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

/// 뒤가 빠졌을 수 있는 구간의 아래에 알리는 글.
struct CutShort {
    ride: Ride,
    words: Rc<Words>,
    width: f32,
    side: Side,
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
        self.words.draw(painter, (0.0, 0.0), self.width, self.side, self.ink);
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
