//! 기록의 목록과 찾기.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    time::Duration,
};
use verbatim_core::tokens::{HAIR, ICON_L, REACH, S1, S2, S3, S4, S8};

use verbatim_core::{
    fmt,
    haptic::Haptic,
    ipc::{Command, Event},
    paint::{Color, Face, Icon, Letters, Metrics, Painter, Rect, Style},
    record::{Source, Summary},
    say::{self, terms},
    wrap::wrap,
};

use crate::{
    data::Data,
    item::{Act, Enter, Field, Id, Item, Keys, Look, Order, Press, Role},
    page::{Page, PageName, Plan, Room, Window},
    stage::Time,
    widgets::{BODY, Side, Stack, Words, icon_button, text},
};

const CAPTION: Face = Face { even_digits: true, ..Face::new(Style::Caption) };

/// 줄의 위아래, 미리 보기와 측정값 사이, 측정값 사이의 폭(dp).
const PAD: f32 = S4;
const APART: f32 = S1;
const BETWEEN: f32 = S2;

/// 날짜의 위와 아래에 비워 두는 높이(dp).
const ABOVE_DAY: f32 = S8;
const BELOW_DAY: f32 = S2;

/// 줄의 눌린 면이 글의 양옆으로 나가는 폭(dp).
const OUT: f32 = S3;

/// 미리 보기의 가장 많은 줄 수.
const MOST: usize = 2;

/// 찾기를 누르고 바탕이 글을 적는 자리까지 펼쳐지는 시간.
const SPREADS: Duration = Duration::from_millis(170);

/// 목록의 한 줄.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    /// 날짜. 그날의 번호와 그날의 첫 기록의 시각.
    Day(i64, u64),
    /// 기록의 차례와, 아래에 선을 긋는지 여부.
    Record(usize, bool),
}

/// 배치한 목록. 기록이 수천 개여도 보이는 줄만 항목으로 만든다.
#[derive(Default)]
struct List {
    /// 줄과 그 위, 높이. 자리는 목록의 맨 위에서 잰다.
    lines: Vec<(Line, f32, f32)>,
    height: f32,
    /// 배치할 때의 폭과 글꼴.
    laid: Option<(f32, Metrics)>,
    /// 재어 본 미리 보기와 그 줄 수. 이어서 말하면 같은 기록의 미리 보기가 바뀐다.
    counts: HashMap<u64, (String, usize)>,
}

#[derive(Default)]
pub struct History {
    list: List,
    stale: bool,
    search: Search,
}

/// 찾기.
#[derive(Default)]
struct Search {
    open: bool,
    query: String,
    /// 찾은 기록의 번호. 찾는 말이 없으면 `None`.
    found: Option<Vec<u64>>,
}

impl Page for History {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let mut stack = Stack::new(room);
        self.head(&mut stack, room);
        if std::mem::take(&mut self.stale) || self.list.changed(stack.width, room) {
            self.list.lay(data, self.search.found.as_deref(), stack.width, room);
        }
        if self.list.lines.is_empty() {
            let text = if self.search.found.is_some() {
                say::records::none_found()
            } else if data.state.reading_records {
                say::records::reading()
            } else {
                say::records::none_yet()
            };
            stack.empty(text, room);
        } else {
            stack.space(ABOVE_DAY, room);
            self.list.place(data, &mut stack, room);
            stack.y += self.list.height;
        }
        Plan { name: terms::records().to_owned(), ..stack.finish(room) }
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        match name {
            "search" => {
                self.stale = self.search.found.is_some();
                self.search = Search { open: !self.search.open, ..Search::default() };
                Vec::new()
            }
            "record" => open_record(number, data),
            "held" => hold_record(number, data),
            _ => Vec::new(),
        }
    }

    fn back(&mut self) -> bool {
        let open = std::mem::take(&mut self.search).open;
        self.stale |= open;
        open
    }

    fn returned(&mut self) -> Vec<Act> {
        self.stale = true;
        // 가려진 동안 온 답은 받지 못했고, 찾는 말이 있는 기록이 새로 생겼을 수도 있다.
        self.ask()
    }

    fn changed(&mut self, event: &Event, _: &Data, _: Time) -> Vec<Act> {
        match event {
            Event::Records(_) => self.stale = true,
            // 지운 말로 찾은 것이 뒤늦게 올 수 있다.
            Event::Found(found) if !self.search.query.trim().is_empty() => {
                (self.search.found, self.stale) = (Some(found.clone()), true);
            }
            _ => {}
        }
        Vec::new()
    }

    fn typed(&mut self, _: Id, text: &str, _: &Data) -> Vec<Act> {
        text.clone_into(&mut self.search.query);
        if text.trim().is_empty() {
            self.stale |= self.search.found.take().is_some();
            return Vec::new();
        }
        self.ask()
    }
}

impl History {
    /// 찾는 말이 있으면 찾아 달라고 한다.
    fn ask(&self) -> Vec<Act> {
        let query = &self.search.query;
        let asks = self.search.open && !query.trim().is_empty();
        asks.then(|| Act::Do(Order::Ask(Command::Search(query.clone())))).into_iter().collect()
    }

    /// 제목과 찾기 버튼. 버튼을 누르면 입력란이 제목 위로 펼쳐진다.
    fn head(&mut self, stack: &mut Stack, room: &mut Room) {
        let search = &self.search;
        let (left, width, top) = (stack.left, stack.width, stack.y);
        let button = room.dp(REACH);
        stack.title(terms::records(), room);
        let height = stack.y - top;
        if search.open {
            // 입력란이 제목을 덮는다.
            stack.items.pop();
        } else if let Some(title) = stack.items.last_mut() {
            title.enter = Enter::Fade;
        }
        let (wide, start) = (width - room.dp(REACH + S2), room.dp(S4 + ICON_L + S2));
        if search.open {
            let rect = Rect::new(left + start, top, wide - start - room.dp(S4), height);
            let mut field = Item::new(Id::one("query"), rect, Look::none());
            field.enter = Enter::Fade;
            field.field = Some(Field {
                rect,
                text: search.query.clone(),
                name: say::records::search_records().to_owned(),
                face: BODY,
                keys: Keys::Search,
                private: false,
                above: 0.0,
                opens: true,
                waits: if room.reduced { Duration::ZERO } else { SPREADS },
            });
            stack.items.push(field.node(Role::Field, say::records::search_records()));
        }
        let (icon, name) = if search.open {
            (Icon::Close, say::records::close_search())
        } else {
            (Icon::Search, say::records::search())
        };
        let at = (left + width - button, top + ((height - button) / 2.0).round());
        stack.items.push(icon_button(Id::one("search"), icon, name, at, true, Act::Own("search", 0), room));
        if search.open {
            // 오른쪽의 버튼에서 왼쪽으로 펼쳐진다. 버튼의 뒤에 적어야 접히는 동안에도 제목을 가린다.
            let rect = Rect::new(left, top, wide, height);
            let (pad, icon, ink, faint) = (room.dp(S4), room.dp(ICON_L), room.colors.ink, room.colors.ink_3);
            let hint = search.query.is_empty().then(|| Words::single(say::records::search_records(), BODY, room));
            let look = Look::paint(|painter| {
                painter.icon(Icon::Search, (pad + icon / 2.0, height / 2.0), icon, 0.0, ink);
                if let Some(hint) = &hint {
                    hint.draw(painter, (start, (height - hint.height()) / 2.0), hint.width(), Side::Start, faint);
                }
            });
            let mut capsule = Item::new(Id::one("capsule"), rect, look);
            capsule.back = Some((height / 2.0, room.colors.surface));
            capsule.enter = Enter::Spread(Rect::new(wide - height, 0.0, height, height));
            stack.items.push(capsule);
        }
    }
}

/// 이 기록을 누르면 하는 일. 방금 받아쓴 기록은 이어서 말할 수 있는 화면으로 연다.
pub fn open_record(id: u64, data: &Data) -> Vec<Act> {
    let row = Id("record", id);
    if data.state.session.as_ref().is_some_and(|session| session.record == id) {
        return vec![Act::Unfold { page: PageName::Dictation, row }];
    }
    vec![Act::Do(Order::Ask(Command::OpenRecord(id))), Act::Unfold { page: PageName::Record(id), row }]
}

impl List {
    fn changed(&self, width: f32, room: &mut Room) -> bool {
        self.laid != Some((width, room.metrics(BODY)))
    }

    fn lay(&mut self, data: &Data, found: Option<&[u64]>, width: f32, room: &mut Room) {
        let metrics = room.metrics(BODY);
        if self.laid.replace((width, metrics)) != Some((width, metrics)) {
            self.counts.clear();
        }
        let found: Option<HashSet<u64>> = found.map(|found| found.iter().copied().collect());
        let (day_line, thin) = (room.metrics(CAPTION).line, room.dp(HAIR).max(1.0));
        self.lines.clear();
        let mut y = 0.0;
        let mut last = None;
        for (index, summary) in data.records.iter().enumerate() {
            if found.as_ref().is_some_and(|found| !found.contains(&summary.id)) {
                continue;
            }
            let day = data.calendar.local(summary.id).days;
            if last.replace(day) != Some(day) {
                if self.end_day(&mut y, thin) {
                    y += room.dp(ABOVE_DAY);
                }
                self.lines.push((Line::Day(day, summary.id), y, day_line));
                y += day_line + room.dp(BELOW_DAY);
            }
            let count = match self.counts.get(&summary.id) {
                Some((preview, count)) if *preview == summary.preview => *count,
                _ => {
                    let count = count_lines(&summary.preview, width, room);
                    self.counts.insert(summary.id, (summary.preview.clone(), count));
                    count
                }
            };
            let height = row_height(count, room) + thin;
            self.lines.push((Line::Record(index, true), y, height));
            y += height;
        }
        self.end_day(&mut y, thin);
        self.height = y;
    }

    /// 마지막에 넣은 기록의 아래에는 선을 긋지 않는다. 기록이 아니면 `false`.
    fn end_day(&mut self, y: &mut f32, thin: f32) -> bool {
        let Some((Line::Record(_, lined), _, height)) = self.lines.last_mut() else { return false };
        *lined = false;
        *height -= thin;
        *y -= thin;
        true
    }

    /// 보이는 곳과 그 가까이의 줄만 놓는다.
    fn place(&self, data: &Data, stack: &mut Stack, room: &mut Room) {
        let origin = stack.y;
        let first = self
            .lines
            .partition_point(|&(_, top, height)| !room.is_near(origin + top, height) && origin + top < room.top);
        // 옆에 펼친 기록의 줄에는 면을 깔고, 그 위아래에는 선을 긋지 않는다.
        let open = room.beside;
        let chosen = |line: Option<&(Line, f32, f32)>| matches!(line, Some(&(Line::Record(index, _), ..)) if open == Some(PageName::Record(data.records[index].id)));
        let (out, round) = (room.dp(OUT), room.dp(S4));
        for (i, &(line, top, height)) in self.lines.iter().enumerate().skip(first) {
            let top = origin + top;
            if !room.is_near(top, height) {
                break;
            }
            match line {
                Line::Day(day, at) => {
                    let (name, color) = (data.day_name(at), room.colors.ink_2);
                    let item = text(Id("day", day as u64), &name, (stack.left, top), CAPTION, color, room);
                    stack.items.push(item.node(Role::Heading, name));
                }
                Line::Record(index, lined) => {
                    let here = chosen(self.lines.get(i));
                    if here {
                        let rect = Rect::new(stack.left - out, top, stack.width + out * 2.0, height);
                        let mut ground = Item::new(Id::one("chosen"), rect, Look::none());
                        (ground.back, ground.enter) = (Some((round, room.colors.fill)), Enter::Fade);
                        stack.items.insert(0, ground);
                    }
                    let lined = lined && !here && !chosen(self.lines.get(i + 1));
                    let item = record_row(&data.records[index], (stack.left, top, stack.width), lined, data, room);
                    stack.items.push(item);
                }
            }
        }
    }
}

fn row_height(lines: usize, room: &mut Room) -> f32 {
    let (body, caption) = (room.metrics(BODY).line, room.metrics(CAPTION).line);
    room.dp(PAD) * 2.0 + body * lines as f32 + room.dp(APART) + caption
}

/// 기록 하나의 줄. 누르면 페이지가 `Act::Own("record", 번호)`를 받으므로 [`open_record`]로 열고, 길게 누르면 `"held"`를 받으므로 [`hold_record`]를 한다. `lined`면 아래에 선을 긋는다.
pub fn record_row(
    summary: &Summary,
    (left, top, width): (f32, f32, f32),
    lined: bool,
    data: &Data,
    room: &mut Room,
) -> Item {
    let preview = Preview::new(&summary.preview, width, room);
    let mut facts = vec![data.clock(summary.id), fmt::duration(summary.audio_ms)];
    // 음성 파일을 받아쓴 기록은 "파일"이 들을 수 있음을 함께 알린다.
    facts.extend((summary.taped && !summary.file).then(|| say::records::has_recording().to_owned()));
    facts.extend((summary.speakers > 1).then(|| say::records::speakers(summary.speakers)));
    facts.extend((summary.source == Source::Keyboard).then(|| say::records::by_keyboard().to_owned()));
    facts.extend(summary.file.then(|| say::records::from_file().to_owned()));
    facts.extend(summary.again.then(|| say::records::done_again().to_owned()));
    let name = format!("{}, {}", preview.text, facts.join(", "));
    let mut facts: Vec<_> = facts.iter().map(|fact| Words::single(fact, CAPTION, room)).collect();
    // 큰 글자에서는 한 줄에 다 들어가지 않을 수 있다. 뒤의 것부터 빼고, 화면 낭독기는 모두 읽는다.
    let mut end = -room.dp(BETWEEN);
    let fits = |fact: &Words| {
        end += room.dp(BETWEEN) + fact.width();
        end <= width
    };
    let shown = facts.iter().map(fits).take_while(|fits| *fits).count();
    facts.truncate(shown);

    let thin = room.dp(HAIR).max(1.0);
    let height = row_height(preview.lines.len(), room) + if lined { thin } else { 0.0 };
    let (out, pad, apart, between) = (room.dp(OUT), room.dp(PAD), room.dp(APART), room.dp(BETWEEN));
    let (colors, body) = (room.colors, room.metrics(BODY).line);
    let look = Look::paint(|painter| {
        preview.draw(painter, (out, pad), colors.ink);
        let y = pad + body * preview.lines.len() as f32 + apart;
        let mut x = out;
        for fact in &facts {
            fact.draw(painter, (x, y), fact.width(), Side::Start, colors.ink_3);
            x += fact.width() + between;
        }
        if lined {
            painter.fill(Rect::new(out, height - thin, width, thin), 0.0, colors.line);
        }
    });
    let rect = Rect::new(left - out, top, width + out * 2.0, height);
    let mut item = Item::new(Id("record", summary.id), rect, look)
        .act(Act::Own("record", summary.id), Press::Wide)
        .node(Role::Button, name);
    item.hold = Some(Act::Own("held", summary.id));
    item
}

/// 목록에서 기록을 길게 누르면 할 수 있는 일을 보여 준다.
pub fn hold_record(id: u64, data: &Data) -> Vec<Act> {
    let feel = Act::Do(Order::Feel(Haptic::Threshold));
    if data.state.session.as_ref().is_some_and(|session| session.record == id) {
        // 말하는 중인 기록은 지우거나 보낼 수 없다.
        return if data.state.dictating() { Vec::new() } else { vec![feel, Act::Show(Window::Listed(id))] };
    }
    vec![feel, Act::Offer(id)]
}

/// 글이 차지하는 줄의 수. 글자 수만 보아 알 수 있으면 재지 않는다.
fn count_lines(text: &str, width: f32, room: &mut Room) -> usize {
    let em = room.metrics(BODY).em;
    let (mut least, mut most) = (0.0, 0.0);
    for letter in text.chars() {
        // 글꼴이 바뀌어도 벗어나지 않게 넉넉히 잡은 폭의 범위.
        let (low, high) = match letter {
            ' ' | '\n' => (0.15, 0.4),
            '가'..='힣' | '一'..='鿿' | 'ぁ'..='ヿ' => (0.75, 1.05),
            '!'..='~' => (0.15, 1.05),
            _ => (0.0, f32::INFINITY),
        };
        (least, most) = (least + low, most + high);
    }
    if most * em <= width {
        1
    } else if least * em > width {
        MOST
    } else {
        Preview::new(text, width, room).lines.len()
    }
}

/// 두 줄까지만 보이고 넘치면 말줄임표를 붙이는 글.
struct Preview {
    text: String,
    letters: Letters,
    /// 줄마다의 범위와 왼쪽.
    lines: Vec<(Range<usize>, f32)>,
    /// 말줄임표와 그 왼쪽.
    more: Option<(Letters, f32)>,
    metrics: Metrics,
}

impl Preview {
    fn new(text: &str, width: f32, room: &mut Room) -> Self {
        // 줄을 바꿔 적은 글도 이어서 보여 준다.
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let (letters, metrics) = (Letters::from(text.as_str()), room.metrics(BODY));
        let mut widths = Vec::new();
        room.ruler.widths(&letters, BODY, &mut widths);
        let all = wrap(&text, &widths, width);
        // 오른쪽에서 왼쪽으로 쓰는 글은 받아쓴 글처럼 오른쪽에 맞춘다.
        let leftward = letters.leftward();
        let left = |wide: f32| if leftward { width - wide } else { 0.0 };
        let mut lines: Vec<_> = all.iter().take(MOST).map(|line| (line.start..line.end, left(line.width))).collect();
        let mut more = None;
        if all.len() > MOST
            && let Some((last, at)) = lines.last_mut()
        {
            let dots = room.line("…", BODY);
            let mut wide: f32 = widths[last.clone()].iter().sum();
            // 한 덩어리로 그리는 글자의 가운데에서 자르지 않는다.
            while last.end > last.start && (wide + dots.width > width || widths.get(last.end) == Some(&0.0)) {
                last.end -= 1;
                wide -= widths[last.end];
            }
            *at = left(wide);
            more = Some((dots.letters, if leftward { *at - dots.width } else { wide }));
        }
        Self { text, letters, lines, more, metrics }
    }

    fn draw(&self, painter: &mut dyn Painter, at: (f32, f32), color: Color) {
        for (i, (line, left)) in self.lines.iter().enumerate() {
            let baseline = at.1 + self.metrics.line * i as f32 + self.metrics.baseline;
            painter.glyphs(&self.letters, line.clone(), at.0 + left, baseline, BODY, color);
            if let Some((dots, left)) = self.more.as_ref().filter(|_| i + 1 == self.lines.len()) {
                painter.glyphs(dots, 0..dots.units().len(), at.0 + left, baseline, BODY, color);
            }
        }
    }
}

#[cfg(test)]
mod tests;
