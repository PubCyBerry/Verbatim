//! 화면 아래의 막대. 탭 사이에 마이크 버튼이 있고, 받아쓰는 페이지에서는 마이크 버튼이 막대 전체로 늘어난다.
//!
//! 마이크를 짧게 누르면 다시 누를 때까지, 길게 누르면 누르는 동안만 받아쓴다.

mod bar;
#[cfg(test)]
mod tests;

use std::{ops::Range, rc::Rc, time::Duration};
use verbatim_core::tokens::{BAR, LARGE, MOST_BAR, RAIL, REACH, S1, S3, S4, S5, S8, TALL_BUTTON, WIDE};

use verbatim_core::{
    compare::{Compare, Comparison},
    fmt,
    haptic::Haptic,
    import::Importing,
    ipc::{Command, Event},
    paint::{Face as Type, Icon, Rect, Style},
    play::{Play, Playing},
    say::{self, terms},
    state::{Engine, State},
};

use self::bar::{Aim, Bar, EDGE, Face, Frame, OVER, Part, Piece, ROUND, Spots, Texts};
use crate::{
    data::Data,
    item::{Act, Enter, Id, Item, Look, Node, Order, Press, Role},
    page::{Page, PageName, Plan, Room, Window},
    pages::home::open_file,
    screen::Shape,
    stage::Time,
    widgets::{CAPTION, Words},
};

/// 이보다 오래 누르고 있으면 누르는 동안만 받아쓰는 것으로 보고, 손을 떼는 순간 멈춘다.
const HOLD: Duration = Duration::from_millis(400);

/// 누른 뒤 듣기 시작했다는 상태를 기다리는 시간. 그동안 마이크 아이콘을 그대로 둔다.
const STARTING: Duration = Duration::from_millis(700);

/// 완료나 버리기를 누르거나 듣기가 끝난 뒤 이 안에 마이크를 누르면 끝내려고 두 번 누른 것으로 본다. 같은 자리에 "이어서 녹음"가 나타난다.
const TWICE: Duration = Duration::from_millis(500);

/// 언어를 바꾸면 이름도 바뀌도록 부를 때마다 읽는다.
type Name = fn() -> &'static str;

const TABS: [(PageName, Icon, Name); 4] = [
    (PageName::Home, Icon::Home, terms::home),
    (PageName::History, Icon::Recent, terms::records),
    (PageName::Dictionary, Icon::Book, terms::dictionary),
    (PageName::Settings, Icon::App, terms::settings),
];

/// 막대의 양옆과 아래에 비워 두는 폭(dp).
const BESIDE: f32 = S4;
const BELOW: f32 = S3;

/// 고른 탭의 바탕은 칸을 채우고 막대의 끝에서 이만큼 안쪽에 놓인다(dp). 모서리의 중심이 막대와 같아 끝의 칸에서 곡선이 나란하다.
const INSIDE: f32 = S3 / 2.0;
/// 마이크 버튼은 막대의 끝에서 이만큼 안쪽에 놓여 고른 탭의 바탕보다 두껍다(dp).
const MIC_INSIDE: f32 = S1;
/// 마이크 버튼과 옆의 칸의 사이(dp).
const APART: f32 = S1;
/// 탭 하나의 폭에 대한 마이크 버튼의 폭.
const MAIN: f32 = 1.2;

/// 왼쪽에 붙는 막대의 탭의 높이(dp).
const RAIL_TAB: f32 = 72.0;

/// 막대 위로 지나가는 글을 흐리는 높이(dp)와, 그 가운데 색이 다 찰 때까지의 비율.
const VEIL: f32 = S8;
const FILLED: f32 = 0.45;

/// 상태 표시줄 아래에서 글을 흐리는 높이(dp). 페이지의 맨 위에 비워 두는 높이와 같아, 스크롤하지 않은 글은 흐려지지 않는다.
const BRIM: f32 = S3;

const HEAD: Type = Type::new(Style::Head);
const DIGITS: Type = Type { even_digits: true, ..CAPTION };

const MIC: Id = Id::one("mic");

/// 막대도 페이지처럼 배치한다. 항목은 모두 [`crate::Item::pinned`]여야 한다.
pub struct Dock {
    /// 지금 보고 있는 페이지. 화면이 채운다.
    pub page: PageName,
    /// 처음 배치할 때 만든다.
    bar: Option<Rc<Bar>>,
    /// 마지막으로 받은 상태에서 듣고 있었는지 여부.
    listening: bool,
    /// 손가락으로 누르고 있는지 여부. 화면 낭독기로 누르면 떼는 때가 없다.
    touched: bool,
    /// 지금 누르고 있는 것이 받아쓰기를 시작했는지 여부.
    began: bool,
    /// 듣기 시작했다는 상태를 이때까지 기다린다.
    starting: Option<Time>,
    /// 완료나 버리기를 누르거나 듣기가 끝난 때.
    ended: Option<Time>,
    elapsed: String,
    /// 마지막으로 배치할 때 음성 모델을 견주는 페이지였는지 여부.
    compared: bool,
    /// 보고 있지 않은 기록의 소리라 멈추라고 한 것. 앱이 답하기 전에 되풀이하지 않는다.
    hushed: Option<Playing>,
    /// 마지막으로 받은 상태에서 받아쓰던 음성 파일의 기록. 아직 받은 상태가 없으면 바깥이 `None`이다.
    imported: Option<Option<u64>>,
}

fn ask(command: Command) -> Act {
    Act::Do(Order::Ask(command))
}

fn feel(haptic: Haptic) -> Act {
    Act::Do(Order::Feel(haptic))
}

impl Dock {
    pub fn new() -> Self {
        Self {
            page: PageName::Home,
            bar: None,
            listening: false,
            touched: false,
            began: false,
            starting: None,
            ended: None,
            elapsed: fmt::clock(0),
            compared: false,
            hushed: None,
            imported: None,
        }
    }

    /// 받아쓰는 페이지라 마이크 버튼이 막대 전체로 늘어나 있는지 여부. 음성 모델을 견주는 페이지에서는 버튼이 받아쓰기 대신 견줄 말을 듣는다.
    fn wide(&self) -> bool {
        matches!(self.page, PageName::Dictation | PageName::Compare)
    }

    /// 견줄 말을 듣는 페이지인지 여부.
    fn compares(&self) -> bool {
        self.page == PageName::Compare
    }

    /// 듣거나 멈춰 둔 소리 가운데 보고 있지 않은 기록의 것.
    fn astray(&self, state: &State) -> Option<Playing> {
        let shown = match self.page {
            PageName::Record(id) => Some(id),
            PageName::Dictation => state.session.as_ref().map(|session| session.record),
            _ => None,
        };
        state.playing.filter(|playing| shown != Some(playing.record))
    }

    /// 막대가 보여 줄 말을 듣고 있으면 듣기 시작한 시각.
    fn heard_since(&self, state: &State) -> Option<u64> {
        let compared = state.comparison.as_ref().filter(|comparison| self.compares() && comparison.listening);
        let dictated = state.dictating().then_some(state.recording_since);
        dictated.or(compared.map(|comparison| comparison.since))
    }

    fn transcribing(&self, state: &State) -> bool {
        if self.compares() { state.comparison.as_ref().is_some_and(Comparison::running) } else { state.transcribing() }
    }

    /// 듣기를 마치라고 한다.
    fn finish(&self) -> Act {
        ask(if self.compares() { Command::Compare(Compare::Done) } else { Command::Stop })
    }

    fn face(&self, data: &Data) -> Face {
        match (self.heard_since(&data.state).is_some(), self.wide()) {
            (true, true) => Face::Live,
            (true, false) => Face::Away,
            (false, false) => Face::Mic,
            (false, true) if self.starting.is_some() => Face::Mic,
            (false, true) if self.transcribing(&data.state) => Face::Transcribing,
            (false, true) => Face::Resume,
        }
    }

    /// 마이크를 눌렀다. 쓸 모델이 없으면 모델 페이지를 열고 받아쓰지 않는다.
    fn start(&mut self, data: &Data, now: Time) -> Vec<Act> {
        if self.ended.is_some_and(|ended| now.saturating_sub(ended) < TWICE) {
            return Vec::new();
        }
        if self.compares() {
            (self.began, self.starting) = (self.touched, Some(now + STARTING));
            return vec![ask(Command::Compare(Compare::Listen)), feel(Haptic::Start)];
        }
        match &data.state.engine {
            // 거절되고, 거절한 쪽이 까닭을 알린다.
            _ if data.state.waits_for_model() => vec![ask(Command::Start { resume: self.wide() })],
            // 모델을 여는 동안 한 말은 모아 두었다가 받아쓴다.
            Engine::Loading { .. } | Engine::Ready(_) => {
                (self.began, self.starting) = (self.touched, Some(now + STARTING));
                // 받아쓰는 페이지에서 누르면 방금 받아쓴 글에 잇는다. 받아쓰는 페이지는 듣기 시작했다는 상태가 오면 연다. 마이크
                // 권한이 없으면 시작하지 못한다.
                vec![ask(Command::Start { resume: self.wide() }), feel(Haptic::Start)]
            }
            Engine::NoModel | Engine::Failed(_) => vec![Act::Open(PageName::Models)],
        }
    }

    fn change_bar(&mut self, change: impl FnOnce(&mut Bar)) {
        if let Some(bar) = &mut self.bar {
            change(Rc::make_mut(bar));
        }
    }

    /// 듣기 시작한 뒤 흐른 시간을 고쳐 적고 다음에 고칠 때를 돌려준다. 듣기를 마치면 마지막 값에 멈춘다.
    fn tick(&mut self, data: &Data, now: Time) -> Option<Time> {
        let since = self.heard_since(&data.state)?;
        let past = data.calendar.now().saturating_sub(since);
        self.elapsed = fmt::clock(past);
        Some(now + Duration::from_millis(1000 - past % 1000))
    }

    fn lay_bar(&mut self, data: &Data, spots: Spots, room: &mut Room, items: &mut Vec<Item>) {
        let (wide, face) = (self.wide(), self.face(data));
        let Spots { ground, beside, mic, pill: whole, .. } = spots;

        if wide || !beside {
            items.push(veil(room.insets[3]..room.width, room));
        }

        let aim = Aim { face, wide, tab: self.page.index(), pressed: self.touched };
        let frame = Frame { spots, density: room.density, colors: room.colors, still: room.reduced };
        let elapsed = Words::single(&self.elapsed, DIGITS, room);
        let unheard = match &data.state.comparison {
            Some(comparison) if self.compares() => comparison.unheard.filter(|_| comparison.listening),
            _ => data.state.unheard.filter(|_| data.state.dictating()),
        };
        let resume = match &data.state.comparison {
            _ if !self.compares() => say::home::speak_on(),
            Some(_) => say::home::speak_again(),
            None => say::home::speak(),
        };
        let texts = Texts {
            tabs: TABS.map(|(_, _, name)| Words::single(name(), CAPTION, room)),
            transcribing: Words::single(say::common::transcribing(), HEAD, room),
            resume: Words::single(resume, HEAD, room),
            unheard: unheard.map(|why| Words::new(why.text(), CAPTION, frame.middle(&elapsed), room)),
            elapsed,
        };
        let bar = match &mut self.bar {
            Some(bar) => {
                Rc::make_mut(bar).go(aim, frame, texts, room.now);
                Rc::clone(bar)
            }
            None => Rc::clone(self.bar.insert(Rc::new(Bar::new(aim, frame, texts)))),
        };
        let live = |part| Look::Live(Rc::new(Piece { bar: Rc::clone(&bar), part }));

        let mut tabs = fixed(Item::new(Id::one("tabs"), ground, live(Part::Tabs)));
        (tabs.solid, tabs.bleed) = (true, room.dp(TALL_BUTTON));
        items.push(tabs);
        for (i, (page, icon, name)) in TABS.into_iter().enumerate() {
            let mut tab = fixed(Item::new(Id("tab", i as u64), spots.tabs[i], live(Part::Tab(i, icon))));
            if beside || !wide {
                tab = tab.act(Act::Open(page), Press::Small);
                tab.node = Some(Node { on: Some(i == aim.tab), ..Node::new(Role::Tab, name()) });
            }
            items.push(tab);
        }

        let mut pill = fixed(Item::new(Id::one("pill"), whole, live(Part::Pill)));
        pill.solid = wide;
        // 면은 마이크 버튼의 자리에서 시작해 옮겨 온다.
        pill.bleed = (whole.x - mic.x).max(whole.y - mic.y).max(0.0);
        if face == Face::Transcribing {
            pill = pill.node(Role::Text, say::common::transcribing());
        } else if let Some(why) = unheard.filter(|why| face == Face::Live && !why.text().is_empty()) {
            pill = pill.node(Role::Text, why.text());
        }
        items.push(pill);
        let round = room.dp(ROUND);
        let (inside, middle) = (room.dp(EDGE), whole.y + (whole.h - round) / 2.0);
        for (part, name, own, at) in [
            (Part::Discard, terms::cancel(), "discard", whole.x + inside),
            (Part::Done, terms::done(), "done", whole.x + whole.w - inside - round),
        ] {
            let mut button = fixed(Item::new(Id::one(own), Rect::new(at, middle, round, round), live(part)));
            if face == Face::Live {
                button = button.act(Act::Own(own, 0), Press::Small).node(Role::Button, name);
            }
            items.push(button);
        }

        let (id, name, rect) = match face {
            Face::Mic if !wide => (MIC, say::home::start_dictation(), mic),
            Face::Resume => (MIC, resume, whole),
            Face::Away => (Id::one("away"), say::home::open_dictation(), mic),
            _ => return,
        };
        let act = if face == Face::Away { Act::Open(PageName::Dictation) } else { Act::Own("mic", 0) };
        let mut button = fixed(Item::new(id, rect, Look::none())).act(act, Press::None).node(Role::Button, name);
        // 말을 놓치지 않게 닿는 순간 듣기 시작한다.
        button.at_once = face != Face::Away;
        items.push(button);
    }
}

impl Default for Dock {
    fn default() -> Self {
        Self::new()
    }
}

/// 막대의 자리.
pub(crate) fn place(room: &Room) -> Rect {
    let (bottom, (left, between)) = (room.insets[2], room.floor());
    let (width, tall) = ((between - 2.0 * room.dp(BESIDE)).min(room.dp(MOST_BAR)), room.dp(BAR));
    Rect::new(left + ((between - width) / 2.0).round(), room.height - bottom - room.dp(BELOW) - tall, width, tall)
}

/// 화면의 왼쪽에 세로로 붙은 막대의 폭(px). 폭이 좁거나 키가 작은 화면, 세로로 든 태블릿에서는 아래에 떠 있으므로 0이다.
pub(crate) fn beside(shape: &Shape, page: PageName) -> f32 {
    let Shape { width, height, density, insets, .. } = *shape;
    let room = width - insets[1] - insets[3] >= WIDE * density && height >= LARGE * density;
    let wide = room && width > height;
    if wide && page != PageName::Shortcut { (RAIL * density).round() } else { 0.0 }
}

/// 아래의 막대 뒤로 지나가는 글을 `across`에서 흐린다.
pub(crate) fn veil(across: Range<f32>, room: &Room) -> Item {
    let (left, width, canvas) = (across.start, across.end - across.start, room.colors.canvas);
    let top = place(room).y - room.dp(VEIL);
    let below = room.height - top;
    let look = Look::paint(|painter| {
        let filled = (below * FILLED).round();
        painter.shade(Rect::new(0.0, 0.0, width, filled), false, canvas.fade(0.0), canvas);
        painter.fill(Rect::new(0.0, filled, width, below - filled), 0.0, canvas);
    });
    fixed(Item::new(Id::one("veil"), Rect::new(left, top, width, below), look))
}

/// 상태 표시줄의 자리를 바탕색으로 덮어, `across`에서 스크롤한 글이 시계와 겹치지 않게 한다.
pub(crate) fn brim(across: Range<f32>, room: &Room) -> Item {
    let (left, width, top, height) = (across.start, across.end - across.start, room.insets[0], room.dp(BRIM));
    let canvas = room.colors.canvas;
    let look = Look::paint(|painter| {
        painter.fill(Rect::new(0.0, 0.0, width, top), 0.0, canvas);
        painter.shade(Rect::new(0.0, top, width, height), false, canvas, canvas.fade(0.0));
    });
    fixed(Item::new(Id::one("brim"), Rect::new(left, 0.0, width, top + height), look))
}

impl Spots {
    /// 화면의 아래에 떠 있는 막대. 탭 사이에 마이크 버튼이 있다.
    fn below(room: &Room) -> Self {
        let ground = place(room);
        let (pad, h) = (room.density * INSIDE, room.dp(BAR - 2.0 * MIC_INSIDE));
        let (inner, least) = (ground.w - 2.0 * pad, room.dp(REACH));
        // 좁은 화면에서는 마이크 버튼의 둘레부터 줄여, 탭이 누르기 어려울 만큼 좁아지지 않게 한다.
        let apart = room.dp(APART).min((inner - least * 4.0 - h) / 2.0).max(0.0);
        let each = ((inner - 2.0 * apart) / (4.0 + MAIN)).max(least);
        let gap = inner - each * 4.0;
        let tab = |i: usize| {
            let left = ground.x + pad + each * i as f32 + if i > 1 { gap } else { 0.0 };
            Rect { x: left, w: each, ..ground }
        };
        // 탭 넷만으로 차는 아주 좁은 화면에서는 옆의 탭에 조금 걸친다.
        let w = (gap - 2.0 * apart).max(h);
        let (x, y) = ground.center();
        Self {
            ground,
            beside: false,
            tabs: [0, 1, 2, 3].map(tab),
            mark: room.dp(BAR) - 2.0 * pad,
            mic: Rect::new(x - w / 2.0, y - h / 2.0, w, h),
            pill: ground.inset_by(0.0, -room.dp(OVER)),
        }
    }

    /// 화면의 왼쪽에 붙은 막대. 마이크 버튼은 태블릿을 쥔 엄지가 닿게 맨 아래에 있고, 듣는 동안에는 아래의 막대로 옮겨 간다.
    fn beside(room: &Room) -> Self {
        let (left, wide) = (room.rail.start, room.rail.end - room.rail.start);
        let (size, tall, pad) = (room.dp(BAR - 2.0 * MIC_INSIDE), room.dp(RAIL_TAB), room.density * INSIDE);
        // 화면 키보드가 열려도 자리를 옮기지 않는다. 키보드가 그 위를 덮는다.
        let covered = if room.typing { 0.0 } else { room.insets[2] };
        let mic = room.height - covered - room.dp(S5) - size;
        let first = mic - room.dp(S3) - tall * 4.0;
        let tab = |i: usize| Rect::new(left + pad, first + tall * i as f32, wide - 2.0 * pad, tall);
        Self {
            ground: Rect::new(0.0, 0.0, room.rail.end, room.height),
            beside: true,
            tabs: [0, 1, 2, 3].map(tab),
            mic: Rect::new(left + room.dp(MIC_INSIDE), mic, wide - 2.0 * room.dp(MIC_INSIDE), size),
            ..Self::below(room)
        }
    }
}

/// 마이크만 눌리는 막대. 막대의 면은 부르는 쪽이 그린다.
pub(crate) fn only_microphone(data: &Data, room: &mut Room) -> Vec<Item> {
    let mut items = Vec::new();
    Dock::new().lay_bar(data, Spots::below(room), room, &mut items);
    items.retain(|item| item.id == MIC || item.id == Id::one("pill") || item.id.0 == "tab");
    for item in items.iter_mut().filter(|item| item.id.0 == "tab") {
        (item.act, item.node) = (None, None);
    }
    items
}

/// 스스로 움직이는 것. 화면에는 화면 키보드에 자리를 비켜 주고 돌아올 때의 투명도만 맡긴다.
fn fixed(item: Item) -> Item {
    Item { glides: false, enter: Enter::Fade, ..item.pinned() }
}

impl Page for Dock {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        if self.page == PageName::Shortcut {
            return Plan::default();
        }
        if self.starting.is_some_and(|until| room.now >= until) {
            self.starting = None;
        }
        let compares = self.compares();
        if std::mem::replace(&mut self.compared, compares) != compares {
            // 어느 길로 나가든 하던 것을 멈추고 쓰던 모델을 다시 연다. 들어올 때는 남아 있던 것을 지운다.
            room.order(Order::Ask(Command::Compare(Compare::Leave)));
        }
        // 기록을 떠나면 소리를 멈출 버튼이 없다. 듣기를 누르자마자 떠나면 떠난 뒤에 들리기 시작하므로, 떠나는 때가 아니라 지금 들리는 것을 본다.
        let astray = self.astray(&data.state);
        if std::mem::replace(&mut self.hushed, astray) != astray && astray.is_some() {
            room.order(Order::Ask(Command::Play(Play::Stop)));
        }
        let second = self.tick(data, room.now);
        let mut items = vec![brim(room.insets[3]..room.width, room)];
        // 화면 키보드가 열려 있으면 글을 적는 칸을 가리지 않게 비켜 준다.
        let beside = !room.rail.is_empty();
        if beside || !room.typing {
            let spots = if beside { Spots::beside(room) } else { Spots::below(room) };
            self.lay_bar(data, spots, room, &mut items);
        }
        let wake = [second.filter(|_| !room.typing), self.starting].into_iter().flatten().min();
        Plan { items, wake, ..Plan::default() }
    }

    fn touched(&mut self, id: Id, at: Option<(f32, f32)>) {
        self.touched = id == MIC && at.is_some();
    }

    fn act(&mut self, name: &'static str, _: u64, data: &Data, now: Time) -> Vec<Act> {
        match name {
            "mic" => self.start(data, now),
            "done" => {
                self.ended = Some(now);
                vec![self.finish(), feel(Haptic::Done)]
            }
            "discard" if self.compares() => {
                self.ended = Some(now);
                vec![ask(Command::Compare(Compare::Discard)), feel(Haptic::Discard)]
            }
            // 이번에 말한 글이 있으면 먼저 묻는다. 묻는 동안 듣기가 끝나면 창이 스스로 닫힌다.
            "discard" if data.state.discarding(&data.segments).is_some() => {
                vec![Act::Show(Window::Discard)]
            }
            "discard" => {
                self.ended = Some(now);
                vec![ask(Command::Discard), feel(Haptic::Discard), Act::Drop]
            }
            _ => Vec::new(),
        }
    }

    fn released(&mut self, _: Id, held: Time, canceled: bool, _: &Data, now: Time) -> Vec<Act> {
        self.touched = false;
        if !std::mem::take(&mut self.began) || !canceled && held < HOLD {
            return Vec::new();
        }
        self.ended = Some(now);
        vec![self.finish(), feel(Haptic::Done)]
    }

    fn changed(&mut self, event: &Event, data: &Data, now: Time) -> Vec<Act> {
        match event {
            Event::Level(level) if self.heard_since(&data.state).is_some() => {
                self.change_bar(|bar| bar.hear(*level, now))
            }
            Event::State(state) => {
                // 화자만 다시 나누는 기록은 이미 열려 있고, 앱이 스스로 받아쓰는 기록은 열어 달라고 한 것이 아니다.
                let opens = |file: &&Importing| !file.dividing && !file.by_itself;
                let importing = state.importing.as_ref().filter(opens).map(|file| file.record);
                let before = self.imported.replace(importing);
                // 화면을 다시 만들었을 때 이미 받아쓰고 있던 파일은 열지 않는다.
                if let Some(id) = importing.filter(|_| before == Some(None)) {
                    return open_file(id);
                }
                let listening = self.heard_since(state).is_some();
                let before = std::mem::replace(&mut self.listening, listening);
                if before && !self.listening {
                    // 버릴지 묻는 창에서 버렸으면 막대는 누른 때를 모른다.
                    self.ended = Some(now);
                }
                if self.listening && !before {
                    self.starting = None;
                    self.change_bar(Bar::restart);
                    if state.dictating() {
                        // 마이크 버튼으로 시작했든 자동 시험처럼 화면 밖에서 시작했든 받아쓰는 페이지를 연다.
                        return vec![Act::Open(PageName::Dictation)];
                    }
                }
            }
            _ => {}
        }
        Vec::new()
    }
}
