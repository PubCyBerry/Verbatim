//! 구간 하나의 측정값과 단어 타임스탬프, 다듬기 전에 말한 그대로의 글.

use std::{iter, ops::Range};
use verbatim_core::tokens::{S3, S4};

use verbatim_core::{
    fix::{self, Guess},
    fmt,
    ipc::Command,
    mishear::Offer,
    paint::{Face, Icon, Letters, Metrics, Rect, Spot, Tint},
    play::{Play, Playing},
    prose,
    say::{self, terms},
    shown::is_removed,
    speaker::Cast,
    state::{Said, Segment},
    wrap::wrap,
};

use super::{
    Body, Spoken,
    speaker::{Line, Mark},
};
use crate::{
    avatar::{Avatar, Folk, Size},
    data::Data,
    item::{Act, Id, Item, Look, Order, Role, Selection, TextBlock},
    page::{Room, Window},
    reading::word_at,
    stage::Time,
    widgets::{BODY, Button, CAPTION, Fact, LABEL, Living, REACH, Row, Side, Stack, Words},
};

const SAID: Id = Id::one("said");

pub struct Detail {
    record: u64,
    id: i32,
    /// 마지막으로 본 구간. 구간이 없어져도 닫힐 때까지 보여 준다.
    last: Option<Segment>,
    /// 말한 그대로의 글에서 마지막으로 누른 자리와, 그 자리의 낱말부터 고르기 시작하는지 여부.
    touched: (f32, f32),
    picking: bool,
    selection: Option<Selection>,
    /// 이 구간이 들리기 시작하거나 끝나는 때.
    turns_at: Option<Time>,
    living: Living,
}

impl Detail {
    pub fn new(record: u64, id: i32) -> Self {
        let (living, touched) = (Living::default(), (0.0, 0.0));
        Self { record, id, last: None, touched, picking: false, selection: None, turns_at: None, living }
    }

    fn segment<'a>(&'a self, data: &'a Data) -> Option<&'a Segment> {
        data.source(self.record).0.iter().find(|segment| segment.id == self.id).or(self.last.as_ref())
    }
}

impl Body for Detail {
    fn title(&self, data: &Data) -> String {
        let Some(segment) = self.segment(data) else { return String::new() };
        // 음성 파일을 언제 말했는지는 알 수 없다.
        let read = data.known(self.record).is_some_and(|record| record.file.is_some());
        match segment.at_ms.filter(|_| read) {
            Some(at) => fmt::clock(at),
            None => data.clock(segment.started_at),
        }
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        self.last = self.segment(data).cloned();
        let Some(segment) = &self.last else { return (Vec::new(), 0.0) };
        let mut stack = Stack::within(width);
        stack.space(8.0, room);
        self.turns_at = place_play(self.record, segment, data, &mut stack, room);
        place_speakers(self.record, segment, data, &mut stack, room);
        stack.space(8.0, room);
        let guesses = fix::guesses(segment);
        if !guesses.is_empty() {
            let row = |(at, guess): (usize, &Guess)| {
                let row = Row::new(at as u64, &segment.text[guess.range.clone()]);
                row.detail(say::sheets::heard(&guess.said)).button(terms::undo(), Act::Own("reject", at as u64))
            };
            let rows = guesses.iter().enumerate().map(row).collect();
            stack.group(say::sheets::corrected(), rows, &mut self.living, room);
        }
        let similar = offered(segment);
        let grouped = !guesses.is_empty() || !similar.is_empty();
        if !similar.is_empty() {
            let row = |(at, offer): (usize, &Offer)| {
                let row = Row::new(1_000 + at as u64, &offer.right);
                row.detail(say::sheets::written(&offer.wrong))
                    .button(say::sheets::change(), Act::Own("take", at as u64))
            };
            let rows = similar.into_iter().enumerate().map(row).collect();
            stack.group(say::sheets::similar_in_dictionary(), rows, &mut self.living, room);
        }
        if grouped {
            stack.space(16.0, room);
        }
        if let Some(said) = &segment.said {
            let text = SaidText::new(said, width, room);
            if std::mem::take(&mut self.picking) {
                self.selection = text.select(self.touched, stack.y, room);
            }
            let item = text.item(said, stack.y, room);
            stack.y += text.height();
            stack.items.push(item);
            stack.space(16.0, room);
            let name = if said.kept { say::sheets::use_tidied() } else { say::sheets::use_as_spoken() };
            let button = Button::new(Id::one("switch"), name, Act::Own("switch", 0)).small();
            let height = button.size(room).1;
            stack.items.push(button.place((0.0, stack.y), None, room));
            stack.y += height;
            stack.space(16.0, room);
        }
        let facts = vec![
            Fact::new(say::sheets::audio(), fmt::seconds(segment.audio_ms)),
            Fact::new(terms::transcription(), say::sheets::spent(fmt::secs(segment.wall_ms))),
            Fact::new("RTFx", fmt::speed(segment.audio_ms, segment.wall_ms)),
        ];
        stack.facts(0, facts, room);
        stack.space(16.0, room);
        if !segment.words.is_empty() {
            stack.space(8.0, room);
            place_words(segment, &mut stack, room);
            stack.space(8.0, room);
        }
        (stack.items, stack.y)
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        if name == "speaker" {
            let place = Spoken { segment: self.id, run: number as usize, inside: true };
            return vec![Act::Back, Act::Show(Window::Speaker { record: self.record, place })];
        }
        if name == "play" {
            let Some(at_ms) = self.segment(data).and_then(|segment| segment.at_ms) else { return Vec::new() };
            // 듣는 동안 다른 구간에서 누르면 그 자리로 옮겨 이어서 듣는다. 이어서 다른 말을 들어 볼 수 있게 창은 닫지 않는다.
            let play = if number == 1 { Play::Pause } else { Play::From { record: self.record, at_ms } };
            return vec![Act::Do(Order::Ask(Command::Play(play)))];
        }
        if name == "reject" {
            let Some(segment) = self.segment(data) else { return Vec::new() };
            let Some(guess) = fix::guesses(segment).into_iter().nth(number as usize) else { return Vec::new() };
            let (start, end, old) = (guess.range.start, guess.range.end, segment.text[guess.range].to_owned());
            let command = Command::RejectGuess { record: self.record, segment: self.id, start, end, old };
            return vec![Act::Do(Order::Ask(command)), Act::Back];
        }
        if name == "take" {
            let Some(segment) = self.segment(data) else { return Vec::new() };
            let Some(offer) = offered(segment).into_iter().nth(number as usize).cloned() else { return Vec::new() };
            let command = Command::TakeOffer { record: self.record, offer };
            return vec![Act::Do(Order::Ask(command)), Act::Back];
        }
        if name == "select" {
            // 자리를 아는 배치할 때 고른다.
            self.picking = true;
            return Vec::new();
        }
        let Some(said) = self.segment(data).and_then(|segment| segment.said.as_ref()) else { return Vec::new() };
        let command = Command::UseSaid { record: self.record, segment: self.id, said: !said.kept };
        // 바뀌는 글이 보이도록 패널을 닫는다.
        vec![Act::Do(Order::Ask(command)), Act::Back]
    }

    fn touched(&mut self, id: Id, at: Option<(f32, f32)>) {
        if id == SAID {
            self.touched = at.unwrap_or_default();
        }
    }

    fn wakes(&self) -> Option<Time> {
        self.turns_at
    }

    fn selection(&mut self) -> Option<Selection> {
        self.selection.take()
    }

    fn whole_text(&self, data: &Data) -> Option<String> {
        self.segment(data).map(|segment| segment.said.as_ref().map_or(&segment.text, |said| &said.text).clone())
    }
}

/// 사전의 단어로 바꿀 수 있는 말. 같은 말이 여러 번 나와도 한 번만 적고, 바꿀 때는 모두 바꾼다.
fn offered(segment: &Segment) -> Vec<&Offer> {
    let mut found: Vec<&Offer> = Vec::new();
    for (_, offer) in fix::offers(segment) {
        if !found.iter().any(|other| other.is_same(offer)) {
            found.push(offer);
        }
    }
    found
}

/// 이 구간부터 듣거나, 들리는 동안 멈추는 줄. 소리에 이 구간이 없으면 두지 않는다. 듣고 멈추는 것이 바뀌는 때를 돌려준다.
fn place_play(record: u64, segment: &Segment, data: &Data, stack: &mut Stack, room: &mut Room) -> Option<Time> {
    let start = segment.at_ms.filter(|&at| at < data.tape_ms(record))?;
    let end = start + segment.audio_ms;
    let running = |playing: &Playing| playing.record == record && playing.since.is_some();
    let at = data.state.playing.filter(running).map(|playing| playing.at(data.calendar.now()));
    let heard = at.is_some_and(|at| (start..end).contains(&at));
    let line = Line {
        id: Id::one("play"),
        mark: Mark::Icon(if heard { Icon::Pause } else { Icon::Play }),
        name: if heard { say::sheets::pause_here() } else { say::sheets::play_from_here() }.to_owned(),
        value: fmt::clock(start),
        lined: true,
        act: Act::Own("play", u64::from(heard)),
    };
    line.push(stack, room);
    let next = [start, end].into_iter().find(|&turn| at.is_some_and(|at| at < turn))?;
    Some(room.now + Time::from_millis(next - at?))
}

/// 누구의 말인지와, 누르면 바꾸는 줄. 구간의 도중에 화자가 바뀌면 줄이 여럿이다.
///
/// 같은 사람이 이어 말한 문단과 화자가 한 명인 기록에는 이름이 보이지 않아, 여기에서만 바꿀 수 있다.
fn place_speakers(record: u64, segment: &Segment, data: &Data, stack: &mut Stack, room: &mut Room) {
    let (segments, names) = data.source(record);
    // 화자를 구하지 않은 기록에는 바꿀 화자가 없다.
    if segment.pending() || segments.iter().all(|segment| segment.turns.is_empty()) {
        return;
    }
    let cast = Cast::of(segments);
    let speakers: Vec<i32> = cast.shares().iter().map(|(speaker, _)| *speaker).collect();
    let folk = Folk { names, speakers: &speakers, me: data.me(record) };
    let paragraphs = prose::paragraphs(segments, &cast);
    let part =
        |(speaker, part): (Option<i32>, &prose::Part)| (part.segment == segment.id).then_some((part.run, speaker));
    let parts = paragraphs.iter().flat_map(|paragraph| iter::repeat(paragraph.speaker).zip(&paragraph.parts));
    let runs: Vec<_> = parts.filter_map(part).collect();
    for (i, &(run, speaker)) in runs.iter().enumerate() {
        let line = Line {
            id: Id("speaker", run as u64),
            mark: speaker.map_or(Mark::None, |speaker| Mark::Person(Avatar::new(speaker, folk, Size::S, room))),
            name: speaker.map_or_else(|| terms::speaker().to_owned(), |speaker| folk.name(speaker)),
            value: say::sheets::change().to_owned(),
            lined: i + 1 < runs.len(),
            act: Act::Own("speaker", run as u64),
        };
        line.push(stack, room);
    }
}

/// 단어와 그 단어를 말한 시각. 폭이 모자라면 다음 줄에 놓는다.
fn place_words(segment: &Segment, stack: &mut Stack, room: &mut Room) {
    let (across, down) = (room.dp(S4), room.dp(S3));
    let (ink, faint) = (room.colors.ink, room.colors.ink_3);
    // 단어도 글을 쓰는 방향대로 놓는다.
    let leftward = Letters::from(segment.text.as_str()).leftward();
    let side = if leftward { Side::End } else { Side::Start };
    let (mut x, mut tall) = (0.0, 0.0);
    for (i, word) in segment.words.iter().enumerate() {
        let seconds = format!("{:.2}", word.start_ms as f64 / 1e3);
        let text = Words::new(&word.text, LABEL, stack.width, room);
        let time = Words::single(&seconds, Face { even_digits: true, ..CAPTION }, room);
        let (width, height) = (text.width().max(time.width()), text.height() + time.height());
        if x > 0.0 && x + width > stack.width {
            (x, stack.y, tall) = (0.0, stack.y + tall + down, 0.0);
        }
        let look = Look::paint(|painter| {
            text.draw(painter, (0.0, 0.0), width, side, ink);
            time.draw(painter, (0.0, text.height()), width, side, faint);
        });
        let left = if leftward { stack.width - x - width } else { x };
        let item = Item::new(Id("word", i as u64), Rect::new(left, stack.y, width, height), look);
        stack.items.push(item.node(Role::Text, say::sheets::word_at(&word.text, &seconds.to_string())));
        (x, tall) = (x + width + across, f32::max(tall, height));
    }
    stack.y += tall;
}

/// 한 줄에서 줄을 그었는지가 같은 글.
struct Piece {
    range: Range<usize>,
    left: f32,
    /// 끝의 공백을 뺀 폭. 줄을 다음 낱말까지 긋지 않는다.
    width: f32,
    struck: bool,
}

/// 말한 그대로의 글의 문단 하나.
struct Paragraph {
    letters: Letters,
    widths: Vec<f32>,
    /// 줄마다의 범위와, 줄을 그었는지에 따라 나눈 글. 시스템이 줄을 나누는 글에는 없다.
    lines: Vec<(Range<usize>, Vec<Piece>)>,
    /// 시스템이 줄을 나누는 글에서, 줄을 그었는지에 따라 나눈 범위.
    parts: Vec<(Range<usize>, bool)>,
    height: f32,
}

/// 말한 그대로의 글. 자동 포맷이 뺀 말은 흐리게 적고 줄을 긋는다.
struct SaidText {
    paragraphs: Vec<Paragraph>,
    width: f32,
    metrics: Metrics,
}

impl SaidText {
    fn new(said: &Said, width: f32, room: &mut Room) -> Self {
        let edits = fix::merge(&said.edits, &said.fixes);
        let removed = edits.iter().filter(|edit| is_removed(edit.kind));
        let removed: Vec<_> = removed.map(|edit| edit.start..edit.end).collect();
        let metrics = room.metrics(BODY);
        let mut paragraphs = Vec::new();
        let mut start = 0;
        for text in said.text.split('\n') {
            let letters = Letters::from(text);
            let struck = |(at, letter): (usize, char)| {
                let within = removed.iter().any(|range| range.contains(&(start + at)));
                iter::repeat_n(within, letter.len_utf16())
            };
            let struck: Vec<bool> = text.char_indices().flat_map(struck).collect();
            start += text.len() + 1;
            let mut widths = Vec::new();
            if letters.by_system() {
                let mut end = 0;
                let part = |part: &[bool]| {
                    end += part.len();
                    (end - part.len()..end, part[0])
                };
                let parts = struck.chunk_by(|a, b| a == b).map(part).collect();
                let height = room.ruler.block(&letters, width, BODY).height;
                paragraphs.push(Paragraph { letters, widths, lines: Vec::new(), parts, height });
                continue;
            }
            room.ruler.widths(&letters, BODY, &mut widths);
            let mut lines: Vec<_> = wrap(text, &widths, width + 0.5)
                .into_iter()
                .map(|line| (line.start..line.end, pieces(line.start..line.end, &struck, &letters, &widths)))
                .collect();
            if lines.is_empty() {
                // 빈 줄도 한 줄의 높이를 차지한다.
                lines.push((0..0, Vec::new()));
            }
            let height = metrics.line * lines.len() as f32;
            paragraphs.push(Paragraph { letters, widths, lines, parts: Vec::new(), height });
        }
        Self { paragraphs, width, metrics }
    }

    fn height(&self) -> f32 {
        self.paragraphs.iter().map(|paragraph| paragraph.height).sum()
    }

    /// 글이 한 줄이어도 누르기 쉽게 위아래로 넓히는 폭.
    fn out(&self, room: &Room) -> f32 {
        ((room.dp(REACH) - self.height()) / 2.0).max(0.0).ceil()
    }

    fn item(&self, said: &Said, top: f32, room: &Room) -> Item {
        let (metrics, colors) = (self.metrics, room.colors);
        let (over, thick) = (metrics.em * 0.12, metrics.em * 0.075);
        let out = self.out(room);
        let mut y = out;
        let look = Look::paint(|painter| {
            for paragraph in &self.paragraphs {
                if !paragraph.parts.is_empty() {
                    let tint = |(range, strike): &(Range<usize>, bool)| Tint {
                        range: range.clone(),
                        color: if *strike { colors.ink_3 } else { colors.ink },
                        strike: *strike,
                    };
                    let tints: Vec<_> = paragraph.parts.iter().map(tint).collect();
                    painter.block(&paragraph.letters, self.width, (0.0, y), BODY, &tints);
                    y += paragraph.height;
                    continue;
                }
                for (_, pieces) in &paragraph.lines {
                    for Piece { range, left, width, struck } in pieces {
                        let color = if *struck { colors.ink_3 } else { colors.ink };
                        painter.glyphs(&paragraph.letters, range.clone(), *left, y + metrics.baseline, BODY, color);
                        if *struck {
                            let rect = Rect::new(left - over, y + metrics.line * 0.53, width + 2.0 * over, thick);
                            painter.fill(rect, thick / 2.0, color);
                        }
                    }
                    y += metrics.line;
                }
            }
        });
        let rect = Rect::new(0.0, top - out, self.width, self.height() + out * 2.0);
        let mut item = Item::new(SAID, rect, look).node(Role::Text, said.text.replace('\n', " "));
        item.hold = Some(Act::Own("select", 0));
        item
    }

    /// `at`에 있는 낱말부터 고른다. `at`은 항목의 왼쪽 위에서, 돌려주는 자리는 내용의 왼쪽 위에서 잰다.
    fn select(&self, (x, y): (f32, f32), top: f32, room: &mut Room) -> Option<Selection> {
        let high = self.metrics.line;
        // 글의 위아래에 넓힌 곳을 누르면 가까운 줄을 누른 것이다.
        let at = (x, (y - self.out(room)).clamp(0.0, self.height() - 1.0));
        let (mut blocks, mut first, mut y) = (Vec::new(), None, 0.0);
        for Paragraph { letters, widths, lines, height, .. } in &self.paragraphs {
            let mut spots = Vec::new();
            if letters.by_system() {
                if (y..y + height).contains(&at.1) {
                    let hit = room.ruler.block_letter(letters, self.width, BODY, (at.0, at.1 - y)).start;
                    first = Some((blocks.len(), word_at(letters.units(), hit)));
                }
                room.ruler.block_spots(letters, self.width, BODY, 0..letters.units().len(), &mut spots);
                spots.iter_mut().for_each(|spot| spot.rect = spot.rect.shifted(0.0, top + y));
                y += height;
            }
            for (line, (range, _)) in lines.iter().enumerate() {
                if (y..y + high).contains(&at.1) {
                    let mut right = 0.0;
                    let past = |&index: &usize| {
                        right += widths[index];
                        right > at.0
                    };
                    let hit = range.clone().find(past).unwrap_or(range.end);
                    first = Some((blocks.len(), word_at(letters.units(), hit)));
                }
                let width = widths[range.clone()].iter().sum();
                spots.push(Spot { range: range.clone(), line, rect: Rect::new(0.0, top + y, width, high) });
                y += high;
            }
            blocks.push(TextBlock { letters: letters.clone(), face: BODY, spots });
        }
        let (block, word) = first.filter(|(_, word)| !word.is_empty())?;
        // 보이는 곳은 창이 안다.
        let (from, to) = ((block, word.start), (block, word.end));
        Some(Selection { blocks, from, to, seen: (0.0, room.height), veil: None })
    }
}

fn pieces(line: Range<usize>, struck: &[bool], letters: &Letters, widths: &[f32]) -> Vec<Piece> {
    let (mut start, mut left) = (line.start, 0.0);
    let mut pieces = Vec::new();
    for part in struck[line].chunk_by(|a, b| a == b) {
        let range = start..start + part.len();
        start = range.end;
        let whole: f32 = widths[range.clone()].iter().sum();
        let spaces = range.clone().rev().take_while(|&at| letters.units()[at] == u16::from(b' '));
        let width = whole - spaces.map(|at| widths[at]).sum::<f32>();
        pieces.push(Piece { range, left, width, struck: part[0] });
        left += whole;
    }
    pieces
}
