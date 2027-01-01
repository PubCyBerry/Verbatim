//! 받아쓰고 있거나 방금 받아쓴 글.

use std::rc::Rc;
use verbatim_core::tokens::{ICON_L, ICON_S, REACH, S1, S2, S3, S4, TALL_BUTTON};

use verbatim_core::{
    catalog::{self, Language},
    flow::{Track, Way},
    fmt,
    haptic::Haptic,
    ipc::Event,
    paint::{Color, Face, Icon, Painter, Pose, Rect, Style},
    record::Keep,
    say::{self, terms},
    shown::{edit_count, totals},
    spring::MORPH,
    state::SegmentState,
};

use super::sound::{self, Again, Ear, Sound};
use crate::{
    cover::At,
    data::Data,
    item::{Act, Drag, Enter, Id, Item, Live, Look, Order, Press, Role},
    page::{Chosen, Page, Plan, Room, Window},
    reading::{Area, Reading, Source},
    sheet::again,
    stage::{Next, Time},
    widgets::{Side, Words, icon_button},
};

/// 아래의 막대와 그 위의 빈 곳의 높이(dp).
const FOOT: f32 = 104.0;

const LABEL: Face = Face::new(Style::Label);
const CAPTION: Face = Face { even_digits: true, ..Face::new(Style::Caption) };

/// 머리의 버튼(dp).
const BUTTON: f32 = REACH;

/// 머리의 높이와 그 위에 비워 두는 높이(dp).
const BAR: f32 = TALL_BUTTON;
const ABOVE_BAR: f32 = S3;

/// 소리 줄의 위에 비워 두는 높이와, 소리 줄이 있을 때 글이 더 내려가는 높이(dp).
const ABOVE_SOUND: f32 = S2;
const BELOW_SOUND: f32 = S1;

pub struct Dictation {
    paper: Paper,
    /// 듣거나 전사하는 중이었는지 여부.
    working: bool,
    /// 이번에 받아쓰는 동안 앱이 알림을 보냈는지 여부. 받아쓰지 못한 까닭일 수 있다.
    told: bool,
}

impl Dictation {
    pub fn new(data: &Data) -> Self {
        Self { paper: Paper::new(true), working: is_working(data), told: false }
    }

    fn source(data: &Data) -> Source<'_> {
        let names = data.state.session.as_ref().map_or(&[][..], |session| &session.names);
        let (live, unheard) = (data.state.dictating(), data.state.unheard);
        Source {
            record: Self::record(data),
            segments: &data.segments,
            names,
            me: data.me(Self::record(data)),
            live,
            unheard,
            heard: None,
        }
    }

    fn record(data: &Data) -> u64 {
        data.state.session.as_ref().map_or(0, |session| session.record)
    }
}

fn is_working(data: &Data) -> bool {
    data.state.dictating() || data.state.transcribing()
}

impl Page for Dictation {
    fn keeps_place(&self) -> bool {
        true
    }

    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        // 아래의 막대가 듣는 동안 커지므로 자리를 더 비워 둔다.
        let foot = room.insets[2] + room.dp(FOOT);
        let id = Self::record(data);
        let (state, settings) = (&data.state, &data.state.settings);
        let sound = if state.taping {
            // 말끝을 듣는 동안에는 듣기가 끝났어도 아직 적고 있다.
            Some(Sound::Taping)
        } else if state.dictating() {
            // 첫 소리가 올 때까지, 그리고 공간이 모자라 그만 적은 뒤에도 자리를 비워 둔다. 없애면 말하는 글이 움직인다.
            (settings.tape && settings.keep != Keep::Never).then_some(Sound::Silent)
        } else {
            let length = state.session.as_ref().map_or(0, |session| session.tape_ms);
            self.paper.ear.sound(id, None, length, data, room.now)
        };
        let plan = self.paper.lay(Self::source(data), sound, foot, data, room);
        Plan { name: terms::dictation().to_owned(), ..plan }
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        sound::act(name, Self::record(data), data).unwrap_or_else(|| self.paper.act(name, number, Self::source(data)))
    }

    fn touched(&mut self, id: Id, at: Option<(f32, f32)>) {
        self.paper.reading.touched(id, at);
    }

    fn chosen(&self, from: At, to: At, data: &Data) -> Option<Result<Chosen, &'static str>> {
        Some(self.paper.reading.chosen(Self::source(data), from, to))
    }

    fn whole_text(&self, data: &Data) -> Option<String> {
        Some(Self::source(data).whole_text(self.paper.reading.as_it_was()))
    }

    fn deselected(&mut self) {
        self.paper.reading.deselected();
    }

    fn dragged(&mut self, id: Id, drag: Drag, _: &Data, _: Time) -> Vec<Act> {
        self.paper.reading.dragged(id, drag);
        Vec::new()
    }

    fn returned(&mut self) -> Vec<Act> {
        self.paper.reading.returned();
        Vec::new()
    }

    fn changed(&mut self, event: &Event, data: &Data, now: Time) -> Vec<Act> {
        self.paper.changed(event, Self::source(data), now);
        let was = std::mem::replace(&mut self.working, is_working(data));
        self.told = matches!(event, Event::Notice(_)) || self.told && was;
        let silent = data.segments.iter().all(|segment| segment.text.trim().is_empty());
        if was && !self.working && silent {
            // 간투어만 말해 다듬은 글이 비었을 때도 보여 줄 것이 없다.
            let failed = data.segments.iter().any(|segment| segment.state == SegmentState::Failed);
            // 받아쓰지 못한 까닭을 이미 알렸으면 덮지 않는다.
            let notice = Act::Notice { text: say::records::nothing_heard().to_owned(), undo: None };
            return (!failed && !self.told).then_some(notice).into_iter().chain([Act::Back]).collect();
        }
        Vec::new()
    }
}

/// 대화의 맨 위에 적는 날짜. 줄의 높이와 위아래의 빈 곳을 더한 것을 돌려준다.
///
/// 앱이 저절로 하는 일(`doing`)이 있으면 날짜의 옆에 적는다. 줄을 더하지 않으므로 생기고 없어져도 읽던 글이 움직이지 않는다.
fn day(text: &str, doing: Option<&str>, top: f32, room: &mut Room, items: &mut Vec<Item>) -> f32 {
    // 위의 버튼과 아래의 첫 말풍선에서 똑같이 떨어져 있게 한다.
    let top = top + room.dp(S2);
    let (left, width) = room.column();
    let (fill, ink, pad, gap) = (room.colors.surface, room.colors.ink_2, room.dp(S4), room.dp(S2));
    let mut shown: Vec<_> = [("day", Some(text)), ("doing", doing)]
        .into_iter()
        .filter_map(|(name, text)| Some((name, text?, Words::single(text?, CAPTION, room))))
        .collect();
    let all = |shown: &[(&str, &str, Words)]| {
        shown.iter().map(|(.., words)| words.width() + pad * 2.0 + gap).sum::<f32>() - gap
    };
    // 글자가 커서 나란히 들어가지 않으면 하는 일만 적는다.
    if shown.len() > 1 && all(&shown) > width {
        shown.remove(0);
    }
    let mut x = left + (width - all(&shown)) / 2.0;
    let high = shown[0].2.height() + room.dp(S1) * 2.0;
    for (name, text, words) in shown {
        let rect = Rect::new(x, top, words.width() + pad * 2.0, high);
        x += rect.w + gap;
        let look = Look::paint(|painter| {
            painter.fill(Rect::new(0.0, 0.0, rect.w, high), high / 2.0, fill);
            words.draw(painter, (0.0, (high - words.height()) / 2.0), rect.w, Side::Center, ink);
        });
        items.push(Item { enter: Enter::Fade, ..Item::new(Id::one(name), rect, look).node(Role::Text, text) });
    }
    // 첫 이름의 눌리는 곳이 날짜에 닿지 않게 한다.
    high + room.dp(S2) * 2.0
}

/// 머리와 글. 받아쓰는 화면과 기록이 함께 쓴다.
pub(super) struct Paper {
    pub reading: Reading,
    /// 기록의 내용을 받았는지 여부. 받기 전에는 무엇을 지우거나 바꾸는지 볼 수 없으므로 "더 보기"를 열지 못하게 한다.
    pub ready: bool,
    /// 뒤로 가는 화살표가 돌아간 각도. 듣는 동안에는 아래를 가리킨다.
    turn: Option<Track>,
    pub ear: Ear,
}

impl Paper {
    pub fn new(follow_end: bool) -> Self {
        Self { reading: Reading::new(follow_end), ready: true, turn: None, ear: Ear::default() }
    }

    pub fn changed(&mut self, event: &Event, source: Source, now: Time) {
        self.reading.changed(event, now);
        // 바꾸는 버튼이 사라지면 다듬은 글로 돌아간다. 받아쓰는 동안에도 다듬은 글만 보여 준다.
        // 긴 받아쓰기가 끝나면 구간마다 이벤트가 오므로, 필요할 때만 모든 구간을 센다.
        if self.reading.as_it_was() && (source.live || edit_count(source.segments) == 0) {
            self.reading.show_as_it_was(false);
        }
    }

    pub fn act(&mut self, name: &'static str, number: u64, source: Source) -> Vec<Act> {
        let record = source.record;
        match name {
            "versions" => {
                self.reading.show_as_it_was(!self.reading.as_it_was());
                vec![Act::Do(Order::Feel(Haptic::Tick))]
            }
            "copy" => {
                // 보이는 글을 복사한다.
                let as_it_was = self.reading.as_it_was();
                let done = if as_it_was { say::records::copied_as_spoken() } else { say::records::copied_all() };
                vec![
                    Act::Do(Order::Copy(source.whole_text(as_it_was))),
                    Act::Notice { text: done.to_owned(), undo: None },
                    Act::Do(Order::Feel(Haptic::Tick)),
                ]
            }
            "more" => vec![Act::Show(Window::More(record))],
            _ => self.reading.act(name, number, record).unwrap_or_default(),
        }
    }

    /// `sound`는 글의 위에 놓는 소리 줄이다.
    pub fn lay(&mut self, source: Source, sound: Option<Sound>, foot: f32, data: &Data, room: &mut Room) -> Plan {
        let (mut buttons, mut row) = (Vec::new(), Vec::new());
        let head = self.head(source, data, room, &mut buttons);
        let people = self.reading.people_height(source, room);
        let area = Area { top: head + people, bottom: foot };
        let top = area.top + room.dp(ABOVE_SOUND);
        let heard = match &sound {
            Some(Sound::Saved { heard, .. }) => *heard,
            _ => None,
        };
        let source = Source { heard, ..source };
        self.reading.above = sound.map_or(0.0, |sound| {
            // 말하기를 막 마친 화면에서 줄이 늘면 읽던 글이 그만큼 내려간다. 그때는 "더 보기"에만 있다.
            let place = if self.reading.follows_end() { Again::Beside } else { Again::Always };
            let again = if again::possible(source.record, data) { place } else { Again::No };
            sound::place(&sound, again, top, room, &mut row) + room.dp(BELOW_SOUND)
        });
        if self.reading.talks() && source.record > 0 {
            let doing = (data.state.redividing == Some(source.record)).then(say::records::redividing);
            let (text, top) = (data.whole_day(source.record), top + self.reading.above);
            self.reading.above += day(&text, doing, top, room, &mut row);
        }
        let mut items = Vec::new();
        let (height, scrolled) = self.reading.lay(source, area, room, &mut items);
        // 문단보다 뒤에 적는다. 목록의 줄은 고정되지 않은 첫 항목으로 펼쳐지므로, 앞에 적으면 글이 아니라 이 줄로 펼쳐진다.
        items.append(&mut row);
        Reading::edges(area, room, &mut items);
        self.reading.people(source, head, room, &mut items);
        items.append(&mut buttons);
        Plan { items, height, scrolled, ..Plan::default() }
    }

    /// 머리의 버튼과 측정값을 놓고, 머리가 끝나는 높이를 돌려준다.
    fn head(&mut self, source: Source, data: &Data, room: &mut Room, items: &mut Vec<Item>) -> f32 {
        let size = room.dp(BUTTON);
        // 다른 페이지의 뒤로 버튼([`Stack::back`])과 같은 차례로 반올림한다. 한 번에 하면 배율에 따라 1픽셀 어긋난다.
        let top = room.insets[0] + room.dp(ABOVE_BAR) + ((room.dp(BAR) - size) / 2.0).round();
        let (left, width) = room.column();
        let right = left + width;
        let (angle, name) = if source.live { (DOWN, say::records::minimize()) } else { (0.0, terms::back()) };
        let turn = self.turn.get_or_insert(Track::rest(angle));
        if room.reduced {
            *turn = Track::rest(angle);
        } else {
            turn.go(angle, Way::Spring(MORPH), room.now, room.now);
        }
        let mut back = icon_button(Id::one("back"), Icon::Left, name, (left, top), true, Act::Back, room).pinned();
        let (fill, ink, icon) = (room.colors.surface, room.colors.ink, room.dp(ICON_L));
        back.look = Look::Live(Rc::new(Arrow { turn: *turn, size, icon, fill, ink }));
        // 목록이 옆에 있으면 돌아갈 곳이 없다. 측정값을 그 자리부터 적는다.
        let listed = room.beside.is_some();
        if !listed {
            items.push(back);
        }
        let end = if source.live {
            let language = catalog::spoken(data.state.settings.language.as_deref());
            let chip = chip(language, right, top, room);
            let end = chip.rect.x;
            items.push(chip);
            end
        } else {
            let (at, act) = ((right - size, top), Act::Own("more", 0));
            let mut more = icon_button(Id::one("more"), Icon::More, say::records::more(), at, true, act, room).pinned();
            if !self.ready {
                more.look = faded(more.look);
                more.act = None;
                more.node.iter_mut().for_each(|node| node.enabled = false);
            }
            items.push(more);
            let left = right - size * 2.0 - room.dp(S2);
            if self.ready && !source.segments.is_empty() {
                let copy = icon_button(
                    Id::one("copy"),
                    Icon::Copy,
                    say::records::copy_all(),
                    (left, top),
                    true,
                    Act::Own("copy", 0),
                    room,
                );
                items.push(copy.pinned());
            }
            left
        };
        let start = if listed { left } else { left + size };
        self.measured(source, (start, end), (left, right), data, room, items)
    }

    /// 듣는 동안에는 실행 장치를, 그 뒤에는 받아쓴 시각과 길이를 평균 RTFx와 함께 보여 준다. 고친 곳이 있으면 눌러서 말한 그대로의
    /// 글과 오간다. 버튼 사이(`middle`)의 폭이 모자라면 그 아래에 화면의 폭(`whole`)으로 놓는다. 머리가 끝나는 높이를 돌려준다.
    fn measured(
        &self,
        source: Source,
        middle: (f32, f32),
        whole: (f32, f32),
        data: &Data,
        room: &mut Room,
        items: &mut Vec<Item>,
    ) -> f32 {
        let (audio_ms, wall_ms) = totals(source.segments);
        let mut facts = Vec::new();
        if source.live {
            facts.extend(data.state.ready().map(|ready| ready.device.label().to_owned()));
        } else {
            facts.extend(
                (source.record > 0).then(|| format!("{} {}", data.day_name(source.record), data.clock(source.record))),
            );
            // 받아쓴 글이 없으면 녹음의 길이를 적는다.
            let silent = source.segments.is_empty();
            facts.push(fmt::duration(if silent { data.tape_ms(source.record) } else { audio_ms }));
        }
        facts.extend((audio_ms > 0).then(|| format!("RTFx {}", fmt::speed(audio_ms, wall_ms))));
        let edits = if source.live { 0 } else { edit_count(source.segments) };

        let (ink, link) = (room.colors.ink_2, room.colors.accent);
        let mut lines = vec![facts.into_iter().map(|fact| (fact, ink)).collect::<Vec<_>>()];
        let switch =
            if self.reading.as_it_was() { say::records::show_tidied() } else { say::records::show_as_spoken() };
        if edits > 0 {
            lines.push(vec![(say::records::tidied_places(edits), ink), (switch.to_owned(), link)]);
        }
        let name = lines.iter().flatten().map(|(text, _)| text.as_str()).collect::<Vec<_>>().join(", ");
        let gap = room.dp(S2);
        let lines: Vec<Vec<_>> = lines
            .into_iter()
            .map(|line| line.into_iter().map(|(text, color)| (room.line(&text, CAPTION), color)).collect())
            .collect();
        let fit = |space: f32| {
            let mut rows: Vec<Vec<(crate::page::Line, _)>> = Vec::new();
            for line in &lines {
                let mut used = f32::INFINITY;
                for (text, color) in line {
                    if used + gap + text.width > space {
                        rows.push(Vec::new());
                        used = -gap;
                    }
                    used += gap + text.width;
                    rows.last_mut().expect("a row was just added").push((text.clone(), *color));
                }
            }
            rows
        };
        let bar = room.insets[0] + room.dp(ABOVE_BAR);
        // 가운데에 맞추지 않고 왼쪽 끝에서 시작한다.
        let flush = middle.0 == whole.0;
        let mut rows = fit(middle.1 - middle.0 - gap * 2.0);
        let below = rows.len() > lines.len();
        let (from, to) = if below { whole } else { middle };
        if below {
            rows = fit(to - from);
        }
        let lines = rows;
        let width = |line: &Vec<(crate::page::Line, _)>| {
            line.iter().map(|(text, _)| text.width).sum::<f32>() + gap * line.len().saturating_sub(1) as f32
        };
        let metrics = room.metrics(CAPTION);
        let wide = lines.iter().map(width).fold(0.0, f32::max);
        let all = metrics.line * lines.len() as f32;
        // 아래에 놓은 글은 누를 수 없으면 높이를 넓히지 않는다.
        let tall = if below && edits == 0 { all } else { room.dp(BUTTON).max(all) };
        // 줄마다 높이를 똑같이 나눠 가진다.
        let each = tall / lines.len().max(1) as f32;
        let look = Look::paint(|painter| {
            for (i, line) in lines.iter().enumerate() {
                let mut x = if flush { 0.0 } else { (wide - width(line)) / 2.0 };
                let baseline = each * i as f32 + (each - metrics.line) / 2.0 + metrics.baseline;
                for (text, color) in line {
                    let range = 0..text.letters.units().len();
                    painter.glyphs(&text.letters, range, x, baseline, CAPTION, *color);
                    x += text.width + gap;
                }
            }
        });
        let top = if below { bar + room.dp(BAR) } else { bar + room.dp((BAR - BUTTON) / 2.0) };
        let left = if flush { from } else { ((from + to - wide) / 2.0).max(from) };
        let rect = Rect::new(left, top, wide, tall);
        // 듣기가 끝나거나, 듣는 동안 RTFx가 붙어 가운데에 맞춘 글이 옮겨지면 다른 항목이 되어 서로 겹치며 바뀐다.
        let number = u64::from(source.live) + 2 * u64::from(source.live && audio_ms > 0);
        let mut item = Item::new(Id("measured", number), rect, look).pinned();
        (item.glides, item.enter) = (false, Enter::Fade);
        let role = if edits > 0 { Role::Button } else { Role::Text };
        if edits > 0 {
            item = item.act(Act::Own("versions", 0), Press::Small);
        }
        // 모델이 열리기 전에는 적을 것이 없을 수 있다.
        items.push(if name.is_empty() { item } else { item.node(role, name) });
        // 글자가 커서 두 줄이 버튼보다 높으면 머리가 그만큼 늘어난다.
        (bar + room.dp(BAR)).max(top + tall)
    }
}

/// 왼쪽을 가리키는 화살표를 아래로 돌리는 각도.
const DOWN: f32 = -90.0;

/// 돌아가는 화살표가 있는 버튼.
struct Arrow {
    turn: Track,
    size: f32,
    icon: f32,
    fill: Color,
    ink: Color,
}

impl Live for Arrow {
    fn version(&self) -> u64 {
        // 각도는 갈 곳과 멈추는 때가 같으면 같은 움직임이다.
        let turn = self.turn.end().as_millis() as u64 * 2 + u64::from(self.turn.target() == DOWN);
        turn << 32 | u64::from(self.ink.0 ^ self.fill.0.rotate_left(16))
    }

    fn next(&self, now: Time) -> Next {
        if now < self.turn.end() { Next::Vsync } else { Next::Rest }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let center = (self.size / 2.0, self.size / 2.0);
        painter.fill(Rect::new(0.0, 0.0, self.size, self.size), self.size / 2.0, self.fill);
        painter.icon(Icon::Left, center, self.icon, self.turn.at(now).at, self.ink);
    }
}

/// 누를 수 없는 것의 모습.
fn faded(look: Look) -> Look {
    let pose = Pose { alpha: 0.4, ..Pose::default() };
    Look::paint(|painter| painter.posed(pose, None, &mut |painter| look.draw(Time::ZERO, painter)))
}

/// 받아쓰는 언어를 고르는 버튼. `right`는 오른쪽 끝의 자리다.
fn chip(language: &Language, right: f32, top: f32, room: &mut Room) -> Item {
    let (line, metrics) = (room.line(language.short(), LABEL), room.metrics(LABEL));
    let (size, icon, colors) = (room.dp(BUTTON), room.dp(ICON_S), room.colors);
    let (start, gap, end) = (room.dp(S4), room.dp(S1), room.dp(S3));
    let width = start + line.width + gap + icon + end;
    let look = Look::paint(|painter| {
        painter.fill(Rect::new(0.0, 0.0, width, size), size / 2.0, colors.surface);
        let baseline = (size - metrics.line) / 2.0 + metrics.baseline;
        painter.glyphs(&line.letters, 0..line.letters.units().len(), start, baseline, LABEL, colors.ink);
        painter.icon(Icon::Down, (width - end - icon / 2.0, size / 2.0), icon, 0.0, colors.ink);
    });
    let item = Item::new(Id::one("language"), Rect::new(right - width, top, width, size), look).pinned();
    let mut item = item.act(Act::Show(Window::Language), Press::Small).node(Role::Button, terms::language());
    item.glides = false;
    if let Some(node) = &mut item.node {
        node.value = Some(language.label().to_owned());
    }
    item
}
