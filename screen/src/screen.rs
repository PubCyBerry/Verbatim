//! 화면 전체. 앱이 보낸 것과 손가락을 받아 페이지를 배치하고 그린다.

use std::time::Duration;

use verbatim_core::{
    flow::{Track, Way},
    guide::Step,
    ipc::{Command, Event},
    paint::{Colors, Face, LayerId, Letters, Rect},
    say,
    spring::TINT,
    surface::{self, Cause, Ids, News},
    tokens::{BESIDE_LIST, LARGE, LIST, PRESS},
};

use crate::{
    cover::At,
    data::{Calendar, Data},
    dock::{self, Dock},
    guide::Guide,
    item::{Act, Drag, Field, Grab, Id, Item, Look, Node, Order},
    nav::Turn,
    page::{Lines, Measured, Page, PageName, Plan, Room, Window},
    pages,
    scroll::{Scroll, Trail},
    sheet,
    stage::{Next, ROOT, Stage, Time},
    toast::{Notice, Toast},
};

type Surface = surface::Surface<Act>;

/// 손가락이 이보다 많이 움직이면 누른 것으로 보지 않는다(dp).
const SLOP: f32 = 8.0;

/// 적는 칸이 보이도록 스크롤할 때 칸의 너머에 비워 두는 높이(dp).
const REVEALED: f32 = 12.0;

/// 이만큼 누르고 있으면 길게 누른 것이다.
const HOLD: Duration = Duration::from_millis(400);

/// 듣는 동안 손을 대지 않으면 이만큼 쉬었다가 다음 프레임을 그린다. 새 글이 번지는 움직임이 거의 이어지므로, 주사율대로 그리면
/// 받아쓰는 데 드는 전력의 큰 몫이 화면에 쓰인다. 다음 vsync까지 더하면 1초에 30번쯤이다.
const CALM: Duration = Duration::from_millis(25);

/// 손을 댄 뒤 이만큼은 주사율대로 그린다. 던진 스크롤이 멎고 페이지가 바뀌는 시간보다 길다.
const LIVELY: Duration = Duration::from_secs(3);

/// 기기가 정하는 화면의 모양. 길이의 단위는 px이다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub width: f32,
    pub height: f32,
    /// 1 dp의 px.
    pub density: f32,
    /// 위, 오른쪽, 아래, 왼쪽에서 가려지는 폭. 화면 키보드가 열려 있으면 아래는 키보드의 높이다.
    pub insets: [f32; 4],
    pub typing: bool,
    pub dark: bool,
    /// 움직임을 줄이는 설정인지 여부.
    pub reduced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchKind {
    Down,
    Move,
    Up,
    /// 시스템이 손가락을 가져갔다. 누르던 것을 없던 일로 한다.
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub kind: TouchKind,
    /// 손가락의 번호. 먼저 닿은 손가락만 보고, 그 손가락을 뗄 때까지 다른 손가락은 넘긴다.
    pub pointer: i32,
    pub x: f32,
    pub y: f32,
    /// 이벤트가 생긴 시각. 받은 시각이 아니다. 화면이 늦게 받아도 누른 시간을 옳게 잰다.
    pub at: Time,
}

/// 화면 낭독기로 하는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Click,
    Hold,
    /// 막대의 값을 한 단계 올린다.
    More,
    Less,
}

/// 다른 스레드에서 잰 폭.
#[derive(Clone, Debug)]
pub struct Widths {
    pub letters: Letters,
    pub face: Face,
    pub widths: Vec<f32>,
}

/// 화면에 놓인 항목 하나. 자리는 화면의 왼쪽 위에서 잰다.
pub struct Laid<'a> {
    pub item: &'a Item,
    pub rect: Rect,
    /// 이 밖은 보이지 않는다.
    pub clip: Option<Rect>,
    /// 맨 위의 창에 있는지 여부. 창이 없으면 페이지에 있는지 여부.
    pub front: bool,
}

/// 화면에 그린 항목 하나의 지금 모습. 움직이는 동안에는 [`Laid`]와 자리가 다르다.
pub struct Shown<'a> {
    pub item: &'a Item,
    /// 몇 번째 판에 있는지. 페이지, 막대, 창, 알림이 저마다 판이다.
    pub board: u32,
    pub rect: Rect,
    pub alpha: f32,
    /// 없어져 사라지고 있는지 여부.
    pub leaves: bool,
}

/// 화면 낭독기에 알려 줄 것. 자리는 화면의 왼쪽 위에서 잰다.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// 같은 것은 배치가 바뀌어도 번호가 같다.
    pub key: i32,
    pub rect: Rect,
    pub node: Node,
    pub clicks: bool,
    pub holds: bool,
    /// 지금 글을 적고 있는 칸인지 여부. 그 자리에 온 시스템의 입력란이 스스로 읽히므로 화면은 알리지 않는다.
    pub typing: bool,
}

/// 눈으로 보는 차례로 늘어놓는다. 그리는 차례로는 글의 위에 떠 있는 머리의 버튼이 긴 글을 다 읽은 뒤에 온다.
///
/// `fixed`는 스크롤되지 않는지 여부다. 위쪽에 고정된 것, 스크롤되는 것, 아래쪽에 고정된 것의 차례로 읽는다. 그 안에서는 적힌 차례를 따르되,
/// 뚜렷하게 위에 있거나 같은 줄의 왼쪽에 있는 것을 먼저 읽는다.
fn by_sight(nodes: Vec<(bool, Placed)>, height: f32) -> Vec<Placed> {
    let mut parts: [Vec<Placed>; 3] = Default::default();
    for (fixed, new) in nodes {
        let part = &mut parts[if !fixed {
            1
        } else if new.rect.y < height / 2.0 {
            0
        } else {
            2
        }];
        let at = part.iter().position(|old| goes_before(new.rect, old.rect)).unwrap_or(part.len());
        part.insert(at, new);
    }
    parts.into_iter().flatten().collect()
}

fn goes_before(a: Rect, b: Rect) -> bool {
    // 누르는 자리를 넓혀 조금 겹친 것은 겹치지 않은 것으로 본다.
    let same_row = (a.center().1 - b.center().1).abs() < a.h.min(b.h) / 2.0;
    if same_row { a.x + a.w <= b.x + 1.0 } else { a.center().1 < b.y && a.y + a.h <= b.center().1 }
}

/// 페이지, 막대, 창을 가리키는 번호. 닫았다가 다시 열면 번호가 다르다.
type Place = u32;

/// 아래 막대의 번호.
const DOCK: Place = 0;

/// 알림의 번호. 언제나 맨 위에 있다.
const TOAST: Place = 1;

/// 페이지, 막대, 창 하나를 놓은 판.
struct Board {
    place: Place,
    surface: Surface,
    scroll: Scroll,
    /// 스크롤되는 내용의 높이.
    height: f32,
    /// 마지막으로 배치할 때 화면의 맨 위에 보이던 자리.
    laid_at: f32,
    /// 크기를 바꾸기 전에 보던 것.
    anchor: Option<Anchor>,
    /// 다시 배치해야 하는 까닭.
    cause: Option<Cause>,
    clip: Option<Rect>,
    wake: Option<Time>,
    name: String,
}

impl Board {
    fn new(place: Place, cause: Cause, ids: &mut Ids) -> Self {
        let surface = Surface::new(ids);
        Self {
            place,
            surface,
            scroll: Scroll::default(),
            height: 0.0,
            laid_at: 0.0,
            anchor: None,
            cause: Some(cause),
            clip: None,
            wake: None,
            name: String::new(),
        }
    }

    /// 크기가 바뀌기 전에, 맨 위에 다 보이는 항목을 적어 둔다. `top`은 가려지는 높이다.
    fn hold(&mut self, top: f32, now: Time) {
        let at = self.scroll.at(now);
        // 바꾼 뒤에 밀지 않았으면 앞에서 적어 둔 것을 그대로 쓴다. 펴서 내용이 다 보였다가 다시 접어도 처음 보던 곳으로 돌아간다.
        if let Some(anchor) = self.anchor.as_mut().filter(|anchor| (anchor.at - at).abs() < 1.0) {
            anchor.due = true;
            return;
        }
        let top = at + self.clip.map_or(top, |clip| clip.y);
        let below = self.surface.items().map(|(item, _)| item).filter(|item| !item.pinned && item.rect.y >= top);
        let first = below.min_by(|a, b| a.rect.y.total_cmp(&b.rect.y)).filter(|_| at > 0.0);
        let part = at / self.height.max(1.0);
        self.anchor = first.map(|item| Anchor { id: item.id, off: item.rect.y - top, part, at, due: true });
    }

    /// 다시 배치한 `items`에서 적어 둔 항목이 전과 같은 높이에 오게 스크롤한다. 그 항목이 아직 배치되지 않았으면 있을 만한 곳으로 간다.
    fn seek(&mut self, items: &[Item], room: &Room) {
        let Some(anchor) = self.anchor.as_mut().filter(|anchor| anchor.due) else { return };
        let top = self.clip.map_or(room.insets[0], |clip| clip.y);
        let half = (room.height - room.insets[2] - top) / 2.0;
        match items.iter().find(|item| item.id == anchor.id && !item.pinned) {
            Some(item) => self.scroll.jump(item.rect.y - top - anchor.off.min(half)),
            None => self.scroll.jump(self.height * anchor.part),
        }
        anchor.at = self.scroll.at(room.now);
    }

    /// 다시 배치하게 한다. 까닭이 여럿이면 움직임을 정하는 데 더 중요한 것을 남긴다.
    fn change(&mut self, cause: Cause) {
        let rank = |cause: Cause| match cause {
            Cause::Scroll => 0,
            Cause::Change => 1,
            Cause::Drag | Cause::Drop(_) => 2,
            Cause::Open | Cause::Raise => 3,
            Cause::Still => 4,
        };
        if self.cause.is_none_or(|old| rank(cause) >= rank(old)) {
            self.cause = Some(cause);
        }
    }

    /// 항목의 화면에서의 자리.
    fn rect(&self, item: &Item, now: Time) -> Rect {
        if item.pinned { item.rect } else { item.rect.shifted(0.0, -self.scroll.at(now)) }
    }

    /// `(x, y)`를 누르면 이 항목이 눌리는지 여부.
    fn touches(&self, item: &Item, (x, y): (f32, f32), now: Time) -> bool {
        let seen = item.pinned || self.clip.is_none_or(|clip| clip.contains(x, y));
        seen && self.rect(item, now).contains(x, y)
    }

    fn item(&self, id: Id) -> Option<&Item> {
        self.surface.items().map(|(item, _)| item).find(|item| item.id == id)
    }
}

struct Open {
    name: PageName,
    page: Box<dyn Page>,
    board: Board,
    /// 이 페이지를 연 방향.
    turn: Turn,
    /// 목록의 옆이 비지 않게 앱이 대신 연 것인지 여부. 사용자가 만지면 직접 연 것이 된다.
    by_app: bool,
}

/// 크기가 바뀌어도 화면에 남길 항목.
struct Anchor {
    id: Id,
    /// 가려지지 않는 곳의 맨 위에서 항목까지의 거리.
    off: f32,
    /// 내용의 높이에서 스크롤한 자리의 비율.
    part: f32,
    /// 적어 둘 때나 다시 맞췄을 때 스크롤한 자리.
    at: f32,
    /// 다시 배치한 뒤 아직 맞추지 않았는지 여부.
    due: bool,
}

/// 사라지고 있는 페이지나 창.
struct Gone {
    surface: Surface,
    top: f32,
    height: f32,
    level: Level,
}

/// 누를 수 있는 항목인지 여부.
fn pressed(item: &Item) -> bool {
    !item.for_reader && (item.act.is_some() || item.hold.is_some() || item.field.is_some())
}

/// 페이지의 전환.
struct Turning {
    turn: Turn,
    /// 떠나는 페이지. 목록과 글이 나란히 있다가 함께 떠나면 둘이다.
    gone: Vec<Gone>,
    /// 전환하기 전부터 보이던 곳. 그대로 있는 것은 움직이지 않는다.
    stays: Vec<Place>,
}

/// 사라지는 것이 놓이는 높이.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    /// 지금 페이지의 아래.
    Under,
    /// 지금 페이지의 위.
    Over,
    Window,
}

/// 손가락이 하고 있는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doing {
    /// 아직 누르고만 있다.
    Pressing,
    Scrolling(Place),
    Dragging(Place, Id),
    /// 할 일을 마쳤거나, 미끄러지던 것을 세우려고 누른 것이다.
    Nothing,
}

struct Finger {
    pointer: i32,
    /// 닿는 순간 동작한 항목.
    at_once: Option<(Place, Id)>,
    from: (f32, f32),
    last: (f32, f32),
    since: Time,
    trail: Trail,
    /// 누른 항목.
    on: Option<(Place, Id)>,
    /// 끌 수 있는 항목.
    grab: Option<(Place, Id, Grab)>,
    doing: Doing,
}

pub struct Screen {
    data: Data,
    shape: Shape,
    /// 처음은 항상 홈이고 끝이 지금 페이지다.
    pages: Vec<Open>,
    dock: Dock,
    dock_board: Board,
    toast: Toast,
    /// 녹음을 끝낼지 앱이 묻고 있는지 여부.
    asks_end: bool,
    /// 다음에 누를 것을 짚어 주는 면의 자리와, 마지막으로 짚은 것. 닫은 것은 다음 것으로 넘어갈 때까지 다시 짚지 않는다.
    guide: (Place, Option<Step>),
    /// 글을 고쳤지만 창이 열려 있어 아직 알리지 않았으면, 알릴 글.
    fixed: Option<String>,
    toast_board: Board,
    windows: Vec<(Box<dyn Page>, Board)>,
    gone: Vec<Gone>,
    /// 다음 프레임에 보여 줄 페이지의 전환.
    turning: Option<Turning>,
    /// 글을 적고 있는 칸과, 앱에 마지막으로 알린 모습.
    editing: Option<(Place, Id)>,
    /// 다음에 배치한 뒤 적고 있는 칸이 보이도록 스크롤할지 여부.
    reveals: bool,
    field: Option<Field>,
    orders: Vec<Order>,
    /// 마지막으로 알린 [`Command::Busy`].
    busy: bool,
    /// 손가락이 닿아 있거나 스크롤하고 있는지 여부. 손을 떼면 다음 프레임에서 정한다.
    handled: bool,
    lines: Lines,
    measured: Measured,
    /// [`Self::set_heard`]
    heard: bool,
    /// 글을 고르는 동안, 마지막으로 알린 스크롤한 자리.
    selecting: Option<f32>,
    nodes: Vec<Placed>,
    /// `nodes`를 만들 때 스크롤한 자리를 모두 더한 것.
    read_at: f32,
    ids: Ids,
    last_place: Place,
    finger: Option<Finger>,
    /// 입력란을 칸의 자리에서 옮겨 그린 거리.
    carried: (f32, f32),
    /// 마지막으로 손을 댄 때.
    touched: Time,
    /// 목록에서 길게 눌러 읽기를 기다리는 기록과, 그때의 페이지.
    offered: Option<(u64, PageName)>,
    /// 밝은 모드(0)와 어두운 모드(1)의 사이. 첫 프레임을 그리기 전에는 `None`이다.
    tint: Option<Track>,
    /// 이 프레임의 색.
    colors: Colors,
    /// 마지막으로 그린 차례.
    order: Option<Vec<LayerId>>,
}

const HOME: &str = "home is always there";

impl Screen {
    pub fn new(calendar: Box<dyn Calendar>, shape: Shape) -> Self {
        let (data, mut ids) = (Data::new(calendar), Ids::default());
        let dock_board = Board::new(DOCK, Cause::Open, &mut ids);
        let toast_board = Board::new(TOAST, Cause::Open, &mut ids);
        let board = Board::new(TOAST + 1, Cause::Open, &mut ids);
        let page = pages::open(PageName::Home, &data);
        Self {
            data,
            shape,
            pages: vec![Open { name: PageName::Home, page, board, turn: Turn::Side(false), by_app: false }],
            dock: Dock::new(),
            dock_board,
            toast: Toast::default(),
            asks_end: false,
            guide: (DOCK, None),
            fixed: None,
            toast_board,
            windows: Vec::new(),
            gone: Vec::new(),
            turning: None,
            editing: None,
            reveals: false,
            field: None,
            orders: Vec::new(),
            lines: Lines::default(),
            measured: Measured::new(),
            heard: true,
            selecting: None,
            nodes: Vec::new(),
            read_at: 0.0,
            ids,
            last_place: TOAST + 1,
            finger: None,
            tint: None,
            colors: Colors::between(f32::from(shape.dark)),
            carried: (0.0, 0.0),
            touched: Time::ZERO,
            offered: None,
            busy: false,
            handled: false,
            order: None,
        }
    }

    /// `name`만 보이는 작은 창의 화면.
    pub fn alone(name: PageName, calendar: Box<dyn Calendar>, shape: Shape) -> Self {
        let mut screen = Self::new(calendar, shape);
        let page = pages::open(name, &screen.data);
        (screen.pages[0].name, screen.pages[0].page) = (name, page);
        screen
    }

    /// 앱이 보낸 것을 받는다. 이어서 [`Self::frame`]을 부른다.
    pub fn apply(&mut self, event: Event, now: Time) {
        self.data.apply(&event);
        match &event {
            Event::Notice(text) => self.notify(Notice { text: text.clone(), undo: None }, now),
            Event::Denied(text) => {
                self.notify(Notice { text: text.clone(), undo: Some(Command::OpenAppSettings) }, now);
            }
            // 비슷한 곳을 고르는 창이 열려 있으면 알림이 버튼을 가린다. 닫힌 뒤에 알린다.
            Event::Fixed { more } => {
                let more = *more;
                let text = if more > 0 { say::sheets::fixed_more(more) } else { say::sheets::text_fixed().to_owned() };
                self.fixed = Some(text);
                self.tell_fixed(now);
            }
            Event::SpellingsFixed(count) => {
                self.fixed = Some(say::sheets::fixed_places(*count));
                self.tell_fixed(now);
            }
            Event::Spellings { groups, .. } if groups.is_empty() => {
                self.notify(Notice { text: say::sheets::no_variants().to_owned(), undo: None }, now);
            }
            // "더 보기"는 이미 닫혔다. 그사이에 다른 창을 열었으면 가로막지 않는다.
            Event::Spellings { record, groups } if self.windows.is_empty() => {
                self.run(vec![Act::Show(Window::Same { record: *record, groups: groups.clone() })], DOCK, now);
            }
            Event::Divided { record, people } => {
                let text = match people {
                    None => say::sheets::speakers_same().to_owned(),
                    Some((before, after)) if before == after => say::sheets::speakers_divided().to_owned(),
                    Some((_, after)) => say::sheets::speakers_now(*after),
                };
                let undo = people.map(|_| Command::UndoDivide(*record));
                self.notify(Notice { text, undo }, now);
            }
            Event::Tidied { places: 0, .. } => {
                self.notify(Notice { text: say::sheets::nothing_changed().to_owned(), undo: None }, now);
            }
            Event::Tidied { record, places } => {
                let text = say::sheets::places_changed(*places);
                self.notify(Notice { text, undo: Some(Command::UndoTidy(*record)) }, now);
            }
            Event::Record(record) if self.offered == Some((record.id, self.page_name())) => {
                self.offered = None;
                if self.windows.is_empty() {
                    self.run(vec![Act::Show(Window::Listed(record.id))], DOCK, now);
                }
            }
            Event::CostsData(fetch) => self.run(vec![Act::Show(Window::CostsData(*fetch))], DOCK, now),
            Event::AsksToNotify(why) => self.run(vec![Act::Show(Window::AllowNotifications(*why))], DOCK, now),
            Event::Reopen => self.run(vec![Act::Open(PageName::Dictation)], DOCK, now),
            Event::OpenSettings => {
                // 열어 둔 창이 설정을 가리지 않게 한다.
                while self.close(now) {}
                self.run(vec![Act::Open(PageName::Settings)], DOCK, now);
            }
            // 글을 고치는 창은 이미 닫혔다. 그사이에 다른 창을 열었으면 가로막지 않는다.
            Event::Alike(offer) if self.windows.is_empty() => {
                self.run(vec![Act::Show(Window::Alike(offer.clone()))], DOCK, now);
            }
            Event::Trimmed { record, tape_left } => {
                let text = if *tape_left { say::sheets::trimmed_text_only() } else { say::sheets::trimmed() };
                self.notify(Notice { text: text.to_owned(), undo: Some(Command::UndoTrim(*record)) }, now);
            }
            Event::State(state) if state.asks_end.is_some() != self.asks_end => {
                self.asks_end = state.asks_end.is_some();
                // 다른 창이 열려 있으면 가로막지 않는다. 알림에서 답할 수 있다.
                if self.asks_end && self.windows.is_empty() {
                    self.run(vec![Act::Show(Window::Ended)], DOCK, now);
                }
            }
            _ => {}
        }
        if matches!(event, Event::Records(_)) {
            // 보던 기록을 지웠거나, 비어 있던 목록에 기록이 생겼다.
            let seen = self.seen();
            let closed = self.fill();
            if self.seen() != seen {
                self.turn(Turn::Side(true), closed, seen, now);
            }
        }
        self.change(Cause::Change);
        for place in self.places() {
            if let Some((page, data)) = self.page(place) {
                let acts = page.changed(&event, data, now);
                self.run(acts, place, now);
            }
        }
    }

    /// [`Order::Measure`]로 맡긴 글의 폭을 받는다.
    pub fn measured(&mut self, widths: Vec<Widths>, _: Time) {
        self.measured = widths.into_iter().map(|text| ((text.letters, text.face), text.widths)).collect();
        self.change(Cause::Change);
    }

    /// 시스템이 글 고르기를 끝냈다. 고르는 동안 온 글을 이때 보여 준다.
    pub fn deselected(&mut self, now: Time) {
        self.end_selection(now);
    }

    fn end_selection(&mut self, now: Time) {
        self.selecting = None;
        // 손잡이를 끄는 도중에 끝났으면 손을 뗀 것이 오지 않는다. 그사이 다른 페이지나 창이 열렸어도 모두 세운다.
        let boards = self.pages.iter_mut().map(|open| &mut open.board);
        let boards = boards.chain(self.windows.iter_mut().map(|(_, board)| board));
        boards.for_each(|board| board.scroll.run(0.0, now));
        self.pages.iter_mut().for_each(|open| open.page.deselected());
        self.windows.iter_mut().for_each(|(page, _)| page.deselected());
        self.change(Cause::Change);
    }

    /// 화면의 크기나 색, 글꼴이 바뀌었다.
    pub fn resize(&mut self, shape: Shape, now: Time) {
        // 모양이 그대로인데 다시 불리면 손으로 민 자리를 되돌리지 않는다.
        self.reveals |= self.shape != shape;
        if (self.shape.width, self.shape.height) != (shape.width, shape.height) {
            // 크기가 바뀌면 차례가 같아도 가장 바깥의 층을 다시 그린다. 층의 밖은 잘린다.
            self.order = None;
        }
        // 키보드가 열리고 닫히는 것은 움직임을 끝내지 않는다. 적는 칸이 있는 창은 올라오는 도중에 키보드가 열린다.
        // 모드가 바뀌면 색만 바뀐다.
        let Shape { insets, typing, dark, .. } = shape;
        let only_covered = Shape { insets, typing, dark, ..self.shape } == shape;
        let seen = self.seen();
        if !only_covered {
            let top = self.shape.insets[0];
            let pages = self.pages.iter_mut().map(|open| (&open.page, &mut open.board));
            for (page, board) in pages.chain(self.windows.iter_mut().map(|(page, board)| (&*page, board))) {
                if !page.keeps_place() {
                    board.hold(top, now);
                }
            }
        }
        self.shape = shape;
        let closed = self.fill();
        if self.seen() != seen {
            self.turn(Turn::Side(true), closed, seen.clone(), now);
            self.reappear(&seen, now);
        }
        // 글자의 크기나 글꼴도 바뀌었을 수 있다. 바뀌지 않았으면 배치한 글이 폭을 이미 갖고 있다.
        self.measured.clear();
        self.change(if only_covered { Cause::Change } else { Cause::Still });
    }

    pub fn touch(&mut self, touch: Touch) {
        self.handled = true;
        let Touch { kind, pointer, x, y, at } = touch;
        self.touched = at;
        let known = self.finger.as_ref().map(|finger| finger.pointer);
        match kind {
            TouchKind::Down if known.is_none() => self.down(pointer, (x, y), at),
            _ if known != Some(pointer) => {}
            TouchKind::Down => {}
            TouchKind::Move => self.drag((x, y), at),
            TouchKind::Up => self.lift((x, y), at),
            TouchKind::Cancel => self.cancel_touch(at),
        }
    }

    /// 누르던 것을 없던 일로 한다. 화면을 다른 창으로 옮기면 앞 창에서 손가락을 뗀 것이 오지 않으므로, 옮길 때 부른다. 부르지 않으면
    /// 새 창의 첫 누름이 앞에서 누르던 것으로 이어진다.
    pub fn cancel_touch(&mut self, now: Time) {
        let Some(finger) = self.finger.take() else { return };
        self.release(&finger, now);
        if let Doing::Dragging(place, id) = finger.doing {
            self.dragged(place, id, &finger, (0.0, 0.0), true, now);
        }
        self.let_go(&finger, true, now);
    }

    /// 닿는 순간 동작한 항목이면 손을 뗀 것을 알린다.
    fn let_go(&mut self, finger: &Finger, canceled: bool, now: Time) {
        let Some((place, id)) = finger.at_once else { return };
        let held = now.saturating_sub(finger.since);
        if let Some((page, data)) = self.page(place) {
            let acts = page.released(id, held, canceled, data, now);
            self.change(Cause::Change);
            self.run(acts, place, now);
        }
    }

    /// 아무것도 닿지 않은 `at`의 둘레에서 눌린 것으로 볼 버튼. 작은 것을 [`PRESS`]까지 넓혀 보고, 여럿이면 가장 가까운 것이다.
    fn near(&self, at: (f32, f32), now: Time) -> Option<(Place, &Item)> {
        let least = PRESS * self.shape.density;
        for place in self.places().into_iter().rev() {
            let Some(board) = self.board(place) else { continue };
            let mut found: Option<(f32, &Item)> = None;
            for (item, _) in board.surface.items().rev() {
                let Rect { x, y, w, h } = board.rect(item, now);
                // 가장자리에서 벗어난 거리와, 벗어나도 되는 거리.
                let off = ((x - at.0).max(at.0 - x - w).max(0.0), (y - at.1).max(at.1 - y - h).max(0.0));
                let spare = (((least - w) / 2.0).max(0.0), ((least - h) / 2.0).max(0.0));
                let seen = item.pinned || board.clip.is_none_or(|clip| clip.contains(at.0, at.1));
                let far = off.0.max(off.1);
                // 받아쓴 글의 줄은 버튼이 아니라 화면 낭독기의 이름이 없다. 넓히면 줄 사이의 빈 곳까지 눌린다.
                if pressed(item)
                    && item.node.is_some()
                    && seen
                    && off.0 <= spare.0
                    && off.1 <= spare.1
                    && found.is_none_or(|(least, _)| far < least)
                {
                    found = Some((far, item));
                }
                // 이것에 가려진 것은 눌리지 않는다.
                if (item.solid || item.grab != Grab::None) && board.touches(item, at, now) {
                    return found.map(|(_, item)| (place, item));
                }
            }
            if let Some((_, item)) = found {
                return Some((place, item));
            }
            if place != TOAST && !self.windows.is_empty() {
                return None;
            }
        }
        None
    }

    fn down(&mut self, pointer: i32, at: (f32, f32), now: Time) {
        let scrolls = self.scrolls_at(at.0);
        self.handle(scrolls);
        let caught = self.board_mut(scrolls).is_some_and(|board| board.scroll.stop(now));
        let (mut on, mut grab, mut act) = (None, None, None);
        'search: for place in self.places().into_iter().rev() {
            let Some(board) = self.board(place) else { continue };
            for (item, _) in board.surface.items().rev().filter(|(item, _)| board.touches(item, at, now)) {
                if grab.is_none() && item.grab != Grab::None {
                    grab = Some((place, item.id, item.grab));
                }
                if on.is_none() && pressed(item) {
                    on = Some((place, item.id));
                    act = item.act.clone().filter(|_| item.at_once);
                }
                if item.solid || item.grab != Grab::None {
                    break 'search;
                }
            }
            // 창이 열려 있으면 뒤에 있는 것은 눌리지 않는다.
            if on.is_some() || place != TOAST && !self.windows.is_empty() {
                break;
            }
        }
        if on.is_none()
            && let Some((place, item)) = self.near(at, now)
        {
            on = Some((place, item.id));
            act = item.act.clone().filter(|_| item.at_once);
        }
        // 미끄러지는 목록을 세우려고 누른 것이다. 막대의 버튼은 그때도 눌린다.
        let caught = caught && on.is_none_or(|(place, _)| place == scrolls);
        let doing = match grab {
            _ if caught => Doing::Nothing,
            _ => Doing::Pressing,
        };
        let finger = Finger {
            pointer,
            at_once: None,
            from: at,
            last: at,
            since: now,
            trail: Trail::start(now, at),
            on,
            grab,
            doing,
        };
        if let Some((place, id)) = on.filter(|_| doing == Doing::Pressing) {
            let (fill, density, still) = (self.colors().fill, self.shape.density, self.shape.reduced);
            let mut ids = std::mem::take(&mut self.ids);
            if let Some(board) = self.board_mut(place) {
                board.surface.press(id, (fill, density), still, &mut ids, now);
            }
            self.ids = ids;
        }
        self.finger = Some(finger);
        if let (Some(act), Some((place, id)), Doing::Pressing) = (act, on, doing) {
            if let Some(finger) = &mut self.finger {
                (finger.doing, finger.at_once) = (Doing::Nothing, Some((place, id)));
            }
            self.point(place, id, Some(at), now);
            self.run(vec![act], place, now);
        }
    }

    fn drag(&mut self, at: (f32, f32), now: Time) {
        let Some(mut finger) = self.finger.take() else { return };
        finger.trail.push(now, at);
        let by = (at.0 - finger.from.0, at.1 - finger.from.1);
        if finger.doing == Doing::Pressing && by.0.abs().max(by.1.abs()) > SLOP * self.shape.density {
            let across = by.0.abs() > by.1.abs();
            // 내용이 긴 패널은 맨 위를 보고 있을 때만 끌어내린다. 아니면 내용을 민다.
            let scrolls = |place| self.board(place).is_some_and(|board| board.scroll.goes(-by.1, now));
            let grabbed = finger.grab.filter(|&(place, _, grab)| match grab {
                Grab::Across | Grab::Tap => across,
                Grab::Down => !across && !scrolls(place),
                Grab::None => false,
            });
            self.release(&finger, now);
            if self.selecting.is_some() && grabbed.is_some_and(|(.., grab)| grab == Grab::Down) {
                // 창을 끌면 글이 함께 움직여 고른 자리가 맞지 않는다.
                self.unselect(now);
            }
            finger.doing = match grabbed {
                Some((place, id, _)) => Doing::Dragging(place, id),
                None if !across => Doing::Scrolling(self.scrolls_at(finger.from.0)),
                None => Doing::Nothing,
            };
            // 누른 것인지 알아보느라 기다린 만큼만 뺀다. 프레임이 늦으면 멀리 민 것이 한 번에 오므로, 지금 자리에서 시작하면 그만큼 사라진다.
            let slop = SLOP * self.shape.density;
            let from = match across {
                true => (finger.from.0 + slop.copysign(by.0), at.1),
                false => (at.0, finger.from.1 + slop.copysign(by.1)),
            };
            (finger.from, finger.last) = (from, from);
        }
        let step = finger.last.1 - at.1;
        finger.last = at;
        match finger.doing {
            Doing::Scrolling(place) => {
                if let Some(board) = self.board_mut(place) {
                    board.scroll.pull(step, now);
                }
            }
            Doing::Dragging(place, id) => {
                self.dragged(place, id, &finger, finger.trail.velocity(now), false, now);
            }
            Doing::Pressing | Doing::Nothing => {}
        }
        self.finger = Some(finger);
    }

    fn lift(&mut self, at: (f32, f32), now: Time) {
        // 빠르게 밀면 움직인 것을 알리는 이벤트가 오지 않을 수 있다. 멀리서 뗐으면 누른 것이 아니다.
        if self.finger.as_ref().is_some_and(|finger| finger.doing == Doing::Pressing || finger.last != at) {
            self.drag(at, now);
        }
        // 누르고 있던 시간은 이벤트의 시각으로 잰다. 프레임이 늦어 길게 누른 것을 아직 처리하지 못했을 수 있다.
        self.hold(now);
        let Some(mut finger) = self.finger.take() else { return };
        let velocity = finger.trail.velocity(now);
        self.release(&finger, now);
        match finger.doing {
            // 글을 고르는 중에 짧게 누르면 고르기만 끝낸다.
            Doing::Pressing if self.selecting.is_some() => self.unselect(now),
            Doing::Pressing if let Some((place, id, Grab::Tap)) = finger.grab => {
                finger.last = at;
                // 값이 바뀐 것을 알린 다음 끝낸다.
                self.dragged(place, id, &finger, (0.0, 0.0), false, now);
                self.dragged(place, id, &finger, (0.0, 0.0), true, now);
            }
            Doing::Pressing => {
                if let Some((place, id)) = finger.on {
                    self.click(place, id, Some(at), now);
                }
            }
            Doing::Scrolling(place) => {
                let density = self.shape.density;
                if let Some(board) = self.board_mut(place) {
                    board.scroll.throw(-velocity.1, density, now);
                }
            }
            Doing::Dragging(place, id) => {
                finger.last = at;
                self.dragged(place, id, &finger, velocity, true, now);
            }
            Doing::Nothing => {}
        }
        self.let_go(&finger, false, now);
    }

    /// 누르던 모습을 되돌린다.
    fn release(&mut self, finger: &Finger, now: Time) {
        if let Some((place, id)) = finger.on
            && let Some(board) = self.board_mut(place)
        {
            board.surface.release(id, now);
        }
    }

    /// 길게 누르면 하는 일이 있는 항목을 누르고 있으면, 그 항목과 길게 누른 것이 되는 때.
    fn holds(&self) -> Option<(Place, Id, Time)> {
        let finger = self.finger.as_ref().filter(|finger| finger.doing == Doing::Pressing)?;
        let (place, id) = finger.on?;
        self.board(place)?.item(id)?.hold.as_ref()?;
        Some((place, id, finger.since + HOLD))
    }

    /// 오래 누르고 있었으면 길게 눌렀을 때의 일을 한다.
    fn hold(&mut self, now: Time) {
        let Some((place, id, _)) = self.holds().filter(|(.., at)| now >= *at) else { return };
        let Some(finger) = self.finger.take() else { return };
        self.release(&finger, now);
        let from = finger.from;
        self.finger = Some(Finger { doing: Doing::Nothing, ..finger });
        let act = self.board(place).and_then(|board| board.item(id)?.hold.clone());
        self.point(place, id, Some(from), now);
        self.run(act.into_iter().collect(), place, now);
    }

    fn dragged(&mut self, place: Place, id: Id, finger: &Finger, velocity: (f32, f32), ended: bool, now: Time) {
        let Some(board) = self.board(place) else { return };
        let Some(origin) = board.item(id).map(|item| board.rect(item, now)) else { return };
        let (from, last) = (finger.from, finger.last);
        let (at, by) = ((last.0 - origin.x, last.1 - origin.y), (last.0 - from.0, last.1 - from.1));
        let Some((page, data)) = self.page(place) else { return };
        let acts = page.dragged(id, Drag { at, by, velocity, ended }, data, now);
        if let Some(board) = self.board_mut(place) {
            board.change(if ended { Cause::Drop(velocity) } else { Cause::Drag });
        }
        self.run(acts, place, now);
    }

    /// 화면 낭독기로 `key`에 `gesture`를 한다. 없어졌거나 할 수 없는 일이면 `false`.
    pub fn perform(&mut self, key: i32, gesture: Gesture, now: Time) -> bool {
        let found = self.places().into_iter().find_map(|place| {
            let (item, _) = self.board(place)?.surface.items().find(|(_, layer)| layer.0 as i32 == key)?;
            Some((place, item.id, item.hold.clone(), item.node.as_ref().is_some_and(|node| node.range.is_some())))
        });
        let Some((place, id, hold, ranged)) = found else { return false };
        self.handle(place);
        match gesture {
            Gesture::Click => self.click(place, id, None, now),
            Gesture::Hold => {
                let Some(act) = hold else { return false };
                self.point(place, id, None, now);
                self.run(vec![act], place, now);
                true
            }
            Gesture::More | Gesture::Less => {
                let Some((page, data)) = self.page(place).filter(|_| ranged) else { return false };
                let acts = page.adjusted(id, gesture == Gesture::More, data);
                self.change(Cause::Change);
                self.run(acts, place, now);
                true
            }
        }
    }

    /// 화면 낭독기나 키보드로 한 화면쯤 민다. 더 갈 곳이 없으면 `false`. `x`는 낭독기가 읽는 항목이나 마우스의 자리이고, 목록이
    /// 나란하면 그 쪽을 민다.
    pub fn scroll(&mut self, forward: bool, x: Option<f32>, now: Time) -> bool {
        let place = x.map_or_else(|| self.scrolls(), |x| self.scrolls_at(x));
        let far = self.shape.height * 0.6;
        self.handle(place);
        let by = if forward { far } else { -far };
        self.board_mut(place).is_some_and(|board| board.scroll.goes(by, now) && board.scroll.glide(by, now))
    }

    /// 마우스를 `x`에 두고 휠을 굴렸다. `by`는 내용이 올라가는 거리(px)다.
    pub fn wheel(&mut self, x: f32, by: f32, now: Time) {
        self.touched = now;
        // 누른 채로 굴리면 손가락으로 미는 것과 겹친다.
        if self.finger.as_ref().is_some_and(|finger| finger.doing != Doing::Nothing) {
            self.cancel_touch(now);
        }
        let (place, still) = (self.scrolls_at(x), self.shape.reduced);
        self.handle(place);
        if let Some(board) = self.board_mut(place) {
            if still {
                board.scroll.jump(board.scroll.at(now) + by);
            } else {
                board.scroll.wheel(by, now);
            }
        }
    }

    /// 글을 고르는 동안 `velocity`(px/s)로 계속 민다. 0이면 선다.
    pub fn drift(&mut self, velocity: f32, now: Time) {
        let place = self.scrolls();
        let selecting = self.selecting.is_some();
        if let Some(board) = self.board_mut(place).filter(|_| selecting || velocity == 0.0) {
            board.scroll.run(velocity, now);
        }
    }

    /// 고른 것의 끝이 보이게 `by`(px)만큼 부드럽게 민다.
    pub fn nudge(&mut self, by: f32, now: Time) {
        let (place, still) = (self.scrolls(), self.shape.reduced);
        if let Some(board) = self.board_mut(place) {
            if still {
                board.scroll.jump(board.scroll.at(now) + by);
            } else {
                board.scroll.glide(by, now);
            }
        }
    }

    /// 맨 위에 있는 페이지나 창의 이름. 바뀌면 화면 낭독기가 읽는다.
    pub fn title(&self) -> &str {
        self.board(self.scrolls()).map_or("", |board| &board.name)
    }

    /// 고른 글을 고칠 수 있는 페이지인지 여부. 창의 글은 고치지 않는다.
    pub fn can_fix(&self) -> bool {
        let page = self.pages.last().filter(|_| self.windows.is_empty());
        page.is_some_and(|open| open.page.chosen((0, 0), (0, 0), &self.data).is_some())
    }

    /// 고른 글을 고치는 창을 연다. 고칠 수 없는 글이면 까닭을 알린다. 자리는 [`crate::Selection`]의 것과 같다.
    pub fn fix(&mut self, from: At, to: At, now: Time) {
        let page = self.pages.last().filter(|_| self.windows.is_empty());
        let act = match page.and_then(|open| open.page.chosen(from, to, &self.data)) {
            Some(Ok(chosen)) => Act::Show(Window::Fix(chosen)),
            Some(Err(why)) => Act::Notice { text: why.to_owned(), undo: None },
            None => return,
        };
        self.run(vec![act], DOCK, now);
    }

    /// 지금 페이지의 글을 모두 복사한다. 복사할 것이 없으면 `false`.
    pub fn copy_all(&mut self) -> bool {
        // 창이 열려 있으면 뒤에 있는 글은 복사하지 않는다.
        let page = match self.windows.last() {
            Some((page, _)) => Some(page),
            None => self.pages.last().map(|open| &open.page),
        };
        let text = page.and_then(|page| page.whole_text(&self.data)).filter(|text| !text.is_empty());
        let copied = text.is_some();
        self.orders.extend(text.map(Order::Copy));
        copied
    }

    fn click(&mut self, place: Place, id: Id, at: Option<(f32, f32)>, now: Time) -> bool {
        let Some(item) = self.board(place).and_then(|board| board.item(id)) else { return false };
        let act = item.act.clone();
        if item.field.is_some() {
            // 이미 적고 있는 칸이어도 다시 알려 키보드를 열게 한다.
            (self.editing, self.field) = (Some((place, id)), None);
            self.reveals = true;
            self.change(Cause::Change);
        }
        self.point(place, id, at, now);
        self.run(act.into_iter().collect(), place, now);
        true
    }

    /// 누른 자리를 페이지에 알린다.
    fn point(&mut self, place: Place, id: Id, at: Option<(f32, f32)>, now: Time) {
        let Some(board) = self.board(place) else { return };
        let Some(rect) = board.item(id).map(|item| board.rect(item, now)) else { return };
        if let Some((page, _)) = self.page(place) {
            page.touched(id, at.map(|at| (at.0 - rect.x, at.1 - rect.y)));
        }
    }

    /// 뒤로 간다. 닫거나 돌아갈 것이 없으면 `false`이고, 부른 쪽이 앱을 나간다.
    pub fn back(&mut self, now: Time) -> bool {
        if self.selecting.is_some() {
            self.unselect(now);
            return true;
        }
        // 나란한 목록에서 찾던 것도 뒤로 가면 끝난다.
        let list = self.list();
        let handled = match self.windows.last_mut() {
            Some((page, _)) => page.back(),
            None => {
                self.pages.last_mut().is_some_and(|open| open.page.back())
                    || list.is_some_and(|list| self.pages[list].page.back())
            }
        };
        if handled {
            self.change(Cause::Change);
        }
        if handled || self.close(now) {
            return true;
        }
        // 나란히 보이는 둘은 함께 떠난다. 옆의 것만 닫으면 그 자리를 다른 것으로 채워야 한다.
        let both = |list: &usize| self.pages.len() == list + 2 && self.page_name() != PageName::Dictation;
        if let Some(list) = self.list().filter(both) {
            let (seen, turn) = (self.seen(), self.pages[list].turn.back());
            let closed = self.pages.split_off(list);
            self.turn(turn, closed, seen.clone(), now);
            self.reappear(&seen, now);
            return true;
        }
        self.leave(Turn::back, now)
    }

    /// 목록이 나란하면 옆에 가장 새로운 기록이나 설정의 첫 페이지를 열고, 나란하지 않게 되면 앱이 연 것을 닫는다. 사용자가 연 것은 그대로 둔다.
    fn fill(&mut self) -> Vec<Open> {
        let (last, beside) = (self.pages.len() - 1, self.list());
        if beside.is_none() && self.pages[last].by_app {
            return self.pages.split_off(last);
        }
        let first = match self.pages[last].name {
            PageName::Settings => Some(PageName::Models),
            _ => self.data.records.first().map(|record| PageName::Record(record.id)),
        };
        if let Some(name) = first.filter(|_| beside == Some(last)) {
            if let PageName::Record(id) = name {
                self.orders.push(Order::Ask(Command::OpenRecord(id)));
            }
            let (page, board) = (pages::open(name, &self.data), self.new_board(Cause::Open));
            self.pages.push(Open { name, page, board, turn: Turn::Side(true), by_app: true });
        }
        Vec::new()
    }

    /// 앱이 대신 연 것을 사용자가 고르거나 만졌다.
    fn choose(&mut self) {
        self.pages.last_mut().expect(HOME).by_app = false;
    }

    /// 글 고르기를 끝내고 시스템에 알린다.
    fn unselect(&mut self, now: Time) {
        self.orders.push(Order::Select(None));
        self.end_selection(now);
    }

    /// 맨 위의 창을 닫는다.
    fn close(&mut self, now: Time) -> bool {
        if self.selecting.is_some() && !self.windows.is_empty() {
            self.unselect(now);
        }
        let Some((page, Board { mut surface, scroll, height, .. })) = self.windows.pop() else { return false };
        self.orders.extend(page.leaving(&self.data).map(Order::Ask));
        surface.close(now);
        self.gone.push(Gone { surface, top: scroll.at(now), height, level: Level::Window });
        self.change(Cause::Change);
        self.tell_fixed(now);
        true
    }

    /// 열린 창이 없으면 글을 고친 것을 알리고 되돌릴 수 있게 한다.
    fn tell_fixed(&mut self, now: Time) {
        if let Some(text) = self.fixed.take_if(|_| self.windows.is_empty()) {
            self.notify(Notice { text, undo: Some(Command::UndoFix) }, now);
        }
    }

    fn leave(&mut self, turn: impl Fn(Turn) -> Turn, now: Time) -> bool {
        self.offered = None;
        if self.pages.len() < 2 {
            return false;
        }
        let seen = self.seen();
        let left = self.pages.pop().expect("there are at least two");
        // 지우려고 닫은 기록은 아직 목록에 있다. 그것을 다시 열지 않게 목록이 새로 올 때 채운다.
        let listed = |id| self.data.records.iter().any(|record| record.id == id);
        if !matches!(left.name, PageName::Record(id) if listed(id)) {
            self.fill();
        }
        self.turn(turn(left.turn), vec![left], seen.clone(), now);
        self.reappear(&seen, now);
        true
    }

    /// 페이지를 바꾼 뒤에 부른다. `closed`는 닫은 페이지이고 `stays`는 바꾸기 전에 보이던 곳이다.
    fn turn(&mut self, turn: Turn, closed: Vec<Open>, stays: Vec<Place>, now: Time) {
        let seen = self.seen();
        let mut left: Vec<Board> = closed.into_iter().map(|open| open.board).collect();
        // 아래에 남을 페이지의 판은 떼어 낸다. 돌아오면 층은 새로 만들고, 스크롤한 자리는 그대로 둔다.
        for open in self.pages.iter_mut().filter(|open| !seen.contains(&open.board.place)) {
            let mut new = Board::new(open.board.place, Cause::Open, &mut self.ids);
            (new.scroll, new.height) = (open.board.scroll, open.board.height);
            left.push(std::mem::replace(&mut open.board, new));
        }
        left.retain(|board| stays.contains(&board.place));
        let level = if turn.covers() { Level::Under } else { Level::Over };
        let gone =
            |board: Board| Gone { surface: board.surface, top: board.scroll.at(now), height: board.height, level };
        let gone = left.into_iter().map(gone).collect();
        // 빠르게 바꾸면 앞의 전환을 보여 주기 전일 수 있다.
        if let Some(Turning { turn, gone, .. }) = self.turning.replace(Turning { turn, gone, stays }) {
            for mut before in gone {
                before.surface.go(turn, None, self.shape.density, now);
                self.gone.push(before);
            }
        }
        // 마이크를 누른 채 페이지가 바뀌면 그 손가락을 떼는 것까지 알려야 한다.
        self.finger = self.finger.take().filter(|finger| finger.at_once.is_some());
        if self.selecting.is_some() {
            self.unselect(now);
        }
        self.change(Cause::Change);
    }

    /// 가려져 있다가 다시 보이는 페이지에 알린다. `stays`는 바꾸기 전부터 보이던 곳이다.
    fn reappear(&mut self, stays: &[Place], now: Time) {
        for place in self.seen().into_iter().filter(|place| !stays.contains(place)) {
            let acts = self.page(place).map(|(page, _)| page.returned()).unwrap_or_default();
            self.run(acts, place, now);
        }
    }

    /// `row`가 있으면 그 줄을 펼쳐서 연다.
    fn open(&mut self, name: PageName, row: Option<Id>, by: Place, now: Time) {
        self.offered = None;
        let from = self.pages.last().expect(HOME);
        if from.name == name {
            self.choose();
            while self.close(now) {}
            return;
        }
        let turn = row.map_or_else(|| name.turn(from.name, from.turn), Turn::Unfold);
        let (seen, list) = (self.seen(), self.list());
        let kept = match (name, list) {
            // 탭은 홈 바로 위에 연다.
            _ if name.tab() == name && list.is_none_or(|list| self.pages[list].name != name) => 1,
            // 설정의 하위 페이지에서 더 들어가면 그 위에 쌓는다.
            (_, Some(list))
                if name.tab() == PageName::Settings
                    && self.pages[list + 1..].iter().any(|open| open.board.place == by) =>
            {
                self.pages.len()
            }
            // 옆에 있는 목록은 그대로 두고 옆만 바꾼다.
            (_, Some(list)) if name.tab() == self.pages[list].name && name != PageName::Dictation => list + 1,
            _ => self.pages.len(),
        };
        let closed = self.pages.split_off(kept);
        if name != PageName::Home && self.page_name() != name {
            let page = pages::open(name, &self.data);
            let board = self.new_board(Cause::Open);
            self.pages.push(Open { name, page, board, turn, by_app: false });
        }
        self.fill();
        while self.close(now) {}
        self.turn(turn, closed, seen, now);
    }

    /// 사용자가 `place`를 만졌다.
    fn handle(&mut self, place: Place) {
        if self.pages.last().is_some_and(|open| open.board.place == place) {
            self.choose();
        }
    }

    fn new_board(&mut self, cause: Cause) -> Board {
        self.last_place += 1;
        Board::new(self.last_place, cause, &mut self.ids)
    }

    fn notify(&mut self, notice: Notice, now: Time) {
        self.toast.show(notice, now);
        self.toast_board.change(Cause::Change);
    }

    /// 화면의 밖에서 페이지나 창을 연다. 항목을 누른 것과 같다.
    pub fn go(&mut self, act: Act, now: Time) {
        self.run(vec![act], DOCK, now);
    }

    /// PC의 글쇠를 눌렀다. 보고 있는 것이 그 글쇠를 썼으면 `true`.
    pub fn key(&mut self, code: u16, ctrl: bool, now: Time) -> bool {
        let place = self.scrolls();
        let Some(acts) = self.page(place).and_then(|(page, data)| page.key(code, ctrl, data)) else { return false };
        self.change(Cause::Change);
        self.run(acts, place, now);
        true
    }

    /// 입력란의 글이 바뀌었다.
    pub fn typed(&mut self, text: &str, now: Time) {
        let Some((place, id)) = self.editing else { return };
        // 입력란이 이미 이 글을 보여 주고 있으므로 다시 알리지 않는다.
        if let Some(field) = &mut self.field {
            text.clone_into(&mut field.text);
        }
        if let Some((page, data)) = self.page(place) {
            let acts = page.typed(id, text, data);
            self.change(Cause::Change);
            self.run(acts, place, now);
        }
    }

    /// 화면 키보드의 완료 버튼을 눌렀다.
    pub fn submitted(&mut self, now: Time) {
        let Some((place, id)) = self.editing else { return };
        if let Some((page, data)) = self.page(place) {
            let acts = page.submitted(id, data);
            self.change(Cause::Change);
            self.run(acts, place, now);
        }
    }

    /// `now`의 모습을 그리고 다음에 그릴 때를 돌려준다. 바탕은 칠하지 않으므로 그리는 쪽이 [`Self::colors`]의 `canvas`로 칠한다.
    pub fn frame(&mut self, now: Time, stage: &mut dyn Stage) -> Next {
        let tinting = self.tint(now);
        self.hold(now);
        self.show_guide(now);
        for place in self.places() {
            let due = self.board_mut(place).is_some_and(|board| board.wake.take_if(|wake| now >= *wake).is_some());
            if due && let Some((page, data)) = self.page(place) {
                let acts = page.woke(data, now);
                self.change(Cause::Change);
                self.run(acts, place, now);
            }
        }
        if !stage.holds(ROOT) {
            self.forget();
        }
        self.dock.page = self.page_name();
        let over = !self.windows.is_empty();
        if std::mem::replace(&mut self.toast.over_window, over) != over {
            self.toast_board.change(Cause::Change);
        }
        let mut laid = false;
        for place in self.places() {
            laid |= self.lay(place, now, stage);
        }
        if std::mem::take(&mut self.reveals)
            && let Some(place) = self.reveal(now)
        {
            laid |= self.lay(place, now, stage);
        }
        self.start_turn(now);

        let (size, still) = ((self.shape.width, self.shape.height), self.shape.reduced);
        self.gone.retain_mut(|gone| {
            let done = still || gone.surface.is_gone(now);
            if done {
                gone.surface.clear(stage);
            }
            !done
        });
        let mut order = Vec::new();
        let mut next = if self.gone.is_empty() && !tinting { Next::Rest } else { Next::Vsync };
        let ghosts = |gone: &mut [Gone], level: Level, order: &mut Vec<LayerId>, stage: &mut dyn Stage| {
            for gone in gone.iter_mut().filter(|gone| gone.level == level) {
                gone.surface.frame(now, gone.top, size, gone.height, stage);
                order.push(gone.surface.layer());
            }
        };
        let mut show = |board: &mut Board, order: &mut Vec<LayerId>, stage: &mut dyn Stage| {
            order.push(board.surface.layer());
            let soon = board.surface.frame(now, board.scroll.at(now), size, board.height, stage);
            next = next.sooner(if board.scroll.moves(now) { Next::Vsync } else { soon });
        };
        ghosts(&mut self.gone, Level::Under, &mut order, stage);
        let seen = self.seen();
        let pages = self.pages.iter_mut().map(|open| &mut open.board);
        pages.filter(|board| seen.contains(&board.place)).for_each(|board| show(board, &mut order, stage));
        ghosts(&mut self.gone, Level::Over, &mut order, stage);
        show(&mut self.dock_board, &mut order, stage);
        self.windows.iter_mut().for_each(|(_, board)| show(board, &mut order, stage));
        ghosts(&mut self.gone, Level::Window, &mut order, stage);
        show(&mut self.toast_board, &mut order, stage);

        if self.order.as_ref() != Some(&order) {
            stage.draw(ROOT, size, 0.0, &mut |painter| order.iter().for_each(|&layer| painter.layer(layer)));
            self.order = Some(order);
        }
        let top = self.board(self.scrolls()).map_or(0.0, |board| board.scroll.at(now));
        let tops =
            self.places().into_iter().filter_map(|place| self.board(place)).map(|board| board.scroll.at(now)).sum();
        if laid || tops != self.read_at {
            self.read_at = tops;
            self.edit(now);
            self.read(now);
        }
        let scrolls = |&place: &Place| self.board(place).is_some_and(|board| board.scroll.moves(now));
        self.handled = self.finger.is_some() || self.seen().iter().any(scrolls);
        self.carry(now);
        // 고르기는 배치하면서 시작하고, 그때의 자리는 스크롤한 만큼을 이미 넣은 것이다.
        for order in &self.orders {
            if let Order::Select(selection) = order {
                self.selecting = selection.as_ref().map(|_| top);
            }
        }
        if let Some(from) = self.selecting.as_mut().filter(|from| **from != top) {
            self.orders.push(Order::SlideSelection(*from - top));
            *from = top;
        }
        let boards = self.places().into_iter().filter_map(|place| self.board(place)?.wake);
        let wakes = self.holds().map(|(.., at)| at).into_iter().chain(boards);
        match wakes.fold(next, |next, at| next.sooner(Next::At(at))) {
            Next::Vsync if self.is_calm(now) => Next::At(now + CALM),
            next => next,
        }
    }

    /// 처음 쓰는 사람에게 다음에 누를 것을 짚어 준다. 홈만 보고 있을 때 나온다.
    fn show_guide(&mut self, now: Time) {
        if !self.data.state.guide {
            // 미뤘다가 다시 보여 줄 때는 같은 것부터 짚는다.
            self.guide.1 = None;
        }
        let Some(step) = Step::next(&self.data.state) else { return };
        let (place, last) = self.guide;
        if self.windows.iter().any(|(_, board)| board.place == place) {
            self.guide.1 = Some(step);
        } else if self.windows.is_empty() && self.page_name() == PageName::Home && last != Some(step) {
            self.cancel_touch(now);
            let board = self.new_board(Cause::Raise);
            self.guide = (board.place, Some(step));
            self.windows.push((Box::new(Guide), board));
            self.change(Cause::Change);
        }
    }

    /// 듣고 있고, 한동안 손을 대지 않았는지 여부.
    fn is_calm(&self, now: Time) -> bool {
        self.data.state.recording && self.finger.is_none() && now.saturating_sub(self.touched) > LIVELY
    }

    /// 층의 내용이 모두 지워졌다.
    fn forget(&mut self) {
        self.order = None;
        let pages = self.pages.iter_mut().map(|open| &mut open.board);
        let fixed = [&mut self.dock_board, &mut self.toast_board];
        let boards = pages.chain(fixed).chain(self.windows.iter_mut().map(|(_, board)| board));
        let gone = self.gone.iter_mut().chain(self.turning.iter_mut().flat_map(|turning| &mut turning.gone));
        boards.map(|board| &mut board.surface).chain(gone.map(|gone| &mut gone.surface)).for_each(Surface::forget);
    }

    /// 새 페이지를 배치한 뒤 두 페이지를 함께 움직인다.
    fn start_turn(&mut self, now: Time) {
        let Some(Turning { turn, gone, stays }) = self.turning.take() else { return };
        let (density, height) = (self.shape.density, self.shape.height);
        let seen = self.seen();
        let new = |board: &&mut Board| seen.contains(&board.place) && !stays.contains(&board.place);
        let mut boards: Vec<_> = self.pages.iter_mut().map(|open| &mut open.board).filter(new).collect();
        // 줄의 글과 펼친 글의 첫 줄을 겹쳐 두고 함께 옮긴다.
        let row = |surface: &Surface, top: f32, id: Id| {
            let (item, _) = surface.items().find(|(item, _)| item.id == id)?;
            let y = item.rect.y - top;
            (y > 0.0 && y + item.rect.h < height).then_some(y)
        };
        let first = |surface: &Surface, top: f32| {
            surface.items().map(|(item, _)| item).find(|item| !item.pinned).map(|item| item.rect.y - top)
        };
        let away = match (turn, gone.last(), boards.last()) {
            (Turn::Unfold(id), Some(old), Some(new)) => {
                row(&old.surface, old.top, id).zip(first(&new.surface, new.scroll.at(now)))
            }
            (Turn::Fold(id), Some(old), Some(new)) => {
                row(&new.surface, new.scroll.at(now), id).zip(first(&old.surface, old.top))
            }
            _ => None,
        };
        let away = away.map(|(row, text)| row - text);
        for Board { surface, .. } in boards.iter_mut().filter(|_| !self.shape.reduced) {
            if let (Turn::Fold(id), Some(away)) = (turn, away) {
                surface.bring(id, -away, now);
            }
            surface.come(turn, away, density, now);
        }
        for mut gone in gone {
            if let (Turn::Unfold(id), Some(away)) = (turn, away) {
                gone.surface.send(id, -away, now);
            }
            gone.surface.go(turn, away, density, now);
            self.gone.push(gone);
        }
    }

    /// 다시 배치해야 하면 배치한다.
    fn lay(&mut self, place: Place, now: Time, stage: &mut dyn Stage) -> bool {
        let Shape { width, height, density, mut insets, typing, reduced, .. } = self.shape;
        // 페이지는 가려지는 폭만 비우면 되고, 막대와 목록이 어디에 있는지 모른다.
        let rail = insets[3]..insets[3] + dock::beside(&self.shape, self.page_name());
        insets[3] = rail.end;
        let (mut colors, mut beside, edge) = (self.colors(), None, self.edge());
        let index = self.list();
        // 목록의 옆에 연 것. 거기에서 더 들어가도 목록은 그것을 고른 채로 있고, 말하는 동안에는 고른 것이 없다.
        let last = self.pages.len() - 1;
        let side = |list: usize| if self.page_name() == PageName::Dictation { last } else { last.min(list + 1) };
        let chosen = index.map(|list| &self.pages[side(list)]).map(|open| (open.name, open.board.place));
        let list = index.map(|list| self.pages[list].board.place);
        if list == Some(place) {
            // 목록의 바탕은 왼쪽의 막대와 이어진다.
            std::mem::swap(&mut colors.canvas, &mut colors.surface);
            (insets[1], beside) = (width - edge, chosen.map(|(name, _)| name));
        } else if list.is_some() && self.windows.iter().all(|(_, board)| board.place != place) {
            insets[3] = edge;
            beside = chosen.filter(|(_, at)| *at == place).map(|(name, _)| name.tab());
        }
        let (page, board): (&mut dyn Page, &mut Board) = if place == DOCK {
            (&mut self.dock, &mut self.dock_board)
        } else if place == TOAST {
            (&mut self.toast, &mut self.toast_board)
        } else if let Some((page, board)) = self.windows.iter_mut().find(|(_, board)| board.place == place) {
            (&mut **page, board)
        } else {
            let Some(open) = self.pages.iter_mut().find(|open| open.board.place == place) else { return false };
            (&mut *open.page, &mut open.board)
        };
        let top = board.scroll.at(now);
        if board.cause.is_none() && is_far(top, board.laid_at, height) {
            board.cause = Some(Cause::Scroll);
        }
        let Some(cause) = board.cause.take() else { return false };
        let at_end = board.scroll.at_end(now);
        let editing = self.editing.filter(|(at, _)| *at == place).map(|(_, id)| id);
        let mut room = Room {
            width,
            height,
            top,
            at_end,
            insets,
            rail,
            beside,
            typing,
            editing,
            density,
            colors,
            reduced,
            now,
            ruler: stage,
            measured: &self.measured,
            lines: &mut self.lines,
            orders: &mut self.orders,
        };
        let mut tries = 0;
        let mut items = loop {
            let Plan { items, height: all, scrolled, clip, wake, name } = page.lay(&self.data, &mut room);
            (board.clip, board.wake, board.name) = (clip, wake, name);
            board.surface.clip = clip;
            board.height = all;
            board.scroll.follow(scrolled);
            board.scroll.set_last(all - height);
            board.seek(&items, &room);
            // 끝에서 잘려 덜 움직였을 수 있다.
            board.laid_at = board.scroll.at(now);
            // 내용이 많이 짧아졌으면 보이는 곳이 배치한 곳에서 멀어, 그 가까이의 항목이 없다.
            let far = is_far(board.laid_at, room.top + scrolled, height);
            if tries == 2 || !far {
                break items;
            }
            (tries, room.top, room.at_end) = (tries + 1, board.laid_at, board.scroll.at_end(now));
        };
        // 적어 둔 항목이 그사이에 없어졌어도 여기에서 끝낸다. 두면 다음에 배치할 때마다 밀어 둔 곳에서 되돌아온다.
        board.anchor.iter_mut().for_each(|anchor| anchor.due = false);
        if list == Some(place) {
            let mut ground = Item::new(Id::one("ground"), Rect::new(0.0, 0.0, edge, height), Look::none()).pinned();
            (ground.back, ground.solid) = (Some((0.0, colors.canvas)), true);
            items.insert(0, ground);
            items.push(dock::brim(0.0..edge, &room));
            if room.rail.is_empty() && !typing {
                items.push(dock::veil(0.0..edge, &room));
            }
        }
        let cause = if reduced { Cause::Still } else { cause };
        let news = News { cause, view: (board.laid_at, board.laid_at + height), scrolled: board.laid_at - top };
        board.surface.set(items, news, &mut self.ids, now);
        true
    }

    /// 화면 낭독기가 켜져 있는지 여부. 꺼져 있으면 [`Self::nodes`]를 만들지 않는다. 처음에는 켜져 있는 것으로 본다.
    pub fn set_heard(&mut self, on: bool, now: Time) {
        if std::mem::replace(&mut self.heard, on) != on {
            self.read(now);
        }
    }

    /// 화면에 보이는 것. 화면 낭독기가 읽는 순서다.
    pub fn nodes(&self) -> &[Placed] {
        &self.nodes
    }

    /// 지금 놓인 항목을 뒤에 있는 것부터. 화면 낭독기가 읽지 않는 것까지 있어 배치를 검사할 때 쓴다.
    pub fn laid(&self, now: Time) -> Vec<Laid<'_>> {
        let front = self.scrolls();
        let boards = self.places().into_iter().filter_map(|place| self.board(place));
        let items = boards.flat_map(|board| {
            board.surface.items().map(move |(item, _)| Laid {
                item,
                rect: board.rect(item, now),
                clip: board.clip.filter(|_| !item.pinned),
                front: board.place == front,
            })
        });
        items.collect()
    }

    /// 지금 그리는 항목을 뒤에 있는 것부터. 함께 움직여야 하는 것이 따로 노는지 검사할 때 쓴다.
    pub fn shown(&self, now: Time) -> Vec<Shown<'_>> {
        let boards = self.places().into_iter().filter_map(|place| self.board(place));
        let items = boards.flat_map(|board| {
            let top = board.scroll.at(now).round();
            board.surface.shown(now).into_iter().map(move |(item, pose, leaves)| {
                let (x, y) = (pose.x + pose.pivot.0, pose.y + pose.pivot.1 - if item.pinned { 0.0 } else { top });
                let (left, up) = (pose.pivot.0 * pose.scale, pose.pivot.1 * pose.scale);
                let rect = Rect::new(x - left, y - up, item.rect.w * pose.scale, item.rect.h * pose.scale);
                Shown { item, board: board.place, rect, alpha: pose.alpha, leaves }
            })
        });
        items.collect()
    }

    /// 앱이 할 일을 가져간다. 화면의 함수를 부를 때마다 이어서 부른다.
    pub fn take_orders(&mut self) -> Vec<Order> {
        // 창을 닫으며 시킨 일보다 나중에 알린다. 적은 이름을 먼저 붙여야 한다.
        let busy = self.handled || !self.windows.is_empty() || self.editing.is_some();
        let busy = busy && self.data.state.redividing.is_some();
        if std::mem::replace(&mut self.busy, busy) != busy {
            self.orders.push(Order::Ask(Command::Busy(busy)));
        }
        std::mem::take(&mut self.orders)
    }

    /// 마지막으로 배치한 페이지의 높이.
    pub fn height(&self) -> f32 {
        self.pages.last().expect(HOME).board.height
    }

    /// 지금 보고 있는 페이지.
    pub fn page_name(&self) -> PageName {
        self.pages.last().expect(HOME).name
    }

    /// 이 프레임의 색. 모드를 바꾸는 동안에는 두 모드의 사이이므로, 바탕도 프레임마다 이 색으로 칠한다.
    pub fn colors(&self) -> Colors {
        // 아직 그리지 않았으면 처음 그릴 색이다.
        if self.tint.is_some() { self.colors } else { Colors::between(f32::from(self.is_dark())) }
    }

    /// 바뀐 모드의 색으로 바로 그린다. 화면이 보이지 않는 동안 바뀌었을 때 쓴다.
    pub fn skip_tint(&mut self) {
        self.tint = None;
    }

    /// 어두운 모드로 그릴지 여부. 색이 바뀌는 동안에는 바뀐 뒤의 모드다.
    pub fn is_dark(&self) -> bool {
        self.data.state.settings.appearance.is_dark(self.shape.dark)
    }

    /// 모드가 바뀌었으면 색을 이어서 바꾼다. 다음 프레임에도 바뀌면 `true`다.
    fn tint(&mut self, now: Time) -> bool {
        let to = f32::from(self.is_dark());
        let track = self.tint.get_or_insert(Track::rest(to));
        if self.shape.reduced {
            *track = Track::rest(to);
        } else if track.target() != to {
            track.go(to, Way::Ease(TINT), now, now);
        }
        let (part, moves) = (track.at(now).at, now < track.end());
        let colors = Colors::between(part);
        if self.colors != colors {
            self.colors = colors;
            self.change(Cause::Change);
        }
        moves
    }

    /// 왼쪽에 나란히 보이는 목록이 몇 번째 페이지인지. 둘이 들어가는 화면의 기록과 설정에만 있다.
    fn list(&self) -> Option<usize> {
        let name = self.page_name();
        let Shape { width, height, density, insets, .. } = self.shape;
        let rest = width - insets[1] - self.edge();
        let wide = rest >= BESIDE_LIST * density && width.min(height) >= LARGE * density;
        let lists = matches!(name.tab(), PageName::History | PageName::Settings) && name != PageName::Shortcut;
        self.pages.iter().position(|open| open.name == name.tab()).filter(|_| wide && lists)
    }

    /// 나란히 보이는 목록의 오른쪽 끝.
    fn edge(&self) -> f32 {
        let Shape { insets, density, .. } = self.shape;
        insets[3] + dock::beside(&self.shape, self.page_name()) + (LIST * density).round()
    }

    /// 지금 보이는 페이지.
    fn seen(&self) -> Vec<Place> {
        let last = self.pages.len() - 1;
        let list = self.list().filter(|&list| list < last);
        list.into_iter().chain([last]).map(|at| self.pages[at].board.place).collect()
    }

    /// 지금 보이는 곳. 뒤의 것이 위에 온다.
    fn places(&self) -> Vec<Place> {
        self.seen()
            .into_iter()
            .chain([DOCK])
            .chain(self.windows.iter().map(|(_, board)| board.place))
            .chain([TOAST])
            .collect()
    }

    /// 맨 위의 페이지가 이 기록의 글인지 여부.
    fn reads(&self, record: u64) -> bool {
        match self.page_name() {
            PageName::Record(id) => id == record,
            PageName::Dictation => self.data.state.session.as_ref().is_some_and(|session| session.record == record),
            _ => false,
        }
    }

    /// 위아래로 밀면 스크롤되는 곳.
    fn scrolls(&self) -> Place {
        self.windows.last().map_or(self.pages.last().expect(HOME).board.place, |(_, board)| board.place)
    }

    /// 화면의 `x`에서 위아래로 밀면 스크롤되는 곳.
    fn scrolls_at(&self, x: f32) -> Place {
        let list = self.list().filter(|_| self.windows.is_empty() && x < self.edge());
        list.map_or_else(|| self.scrolls(), |list| self.pages[list].board.place)
    }

    fn board(&self, place: Place) -> Option<&Board> {
        let seen = self.seen();
        let pages = self.pages.iter().map(|open| &open.board).filter(move |board| seen.contains(&board.place));
        let fixed = [&self.dock_board, &self.toast_board];
        let mut boards = pages.into_iter().chain(fixed).chain(self.windows.iter().map(|(_, board)| board));
        boards.find(|board| board.place == place)
    }

    fn boards_mut(&mut self) -> impl Iterator<Item = &mut Board> {
        let seen = self.seen();
        let pages = self.pages.iter_mut().map(|open| &mut open.board).filter(move |board| seen.contains(&board.place));
        let fixed = [&mut self.dock_board, &mut self.toast_board];
        pages.into_iter().chain(fixed).chain(self.windows.iter_mut().map(|(_, board)| board))
    }

    fn board_mut(&mut self, place: Place) -> Option<&mut Board> {
        self.boards_mut().find(|board| board.place == place)
    }

    fn page(&mut self, place: Place) -> Option<(&mut dyn Page, &Data)> {
        let seen = self.seen();
        let page: &mut dyn Page = if place == DOCK {
            &mut self.dock
        } else if place == TOAST {
            &mut self.toast
        } else if let Some((page, _)) = self.windows.iter_mut().find(|(_, board)| board.place == place) {
            &mut **page
        } else {
            let mut pages = self.pages.iter_mut().filter(|open| seen.contains(&open.board.place));
            &mut *pages.find(|open| open.board.place == place)?.page
        };
        Some((page, &self.data))
    }

    /// 보이는 것을 모두 다시 배치하게 한다.
    fn change(&mut self, cause: Cause) {
        self.boards_mut().for_each(|board| board.change(cause));
    }

    fn run(&mut self, acts: Vec<Act>, place: Place, now: Time) {
        for act in acts {
            match act {
                Act::Own(name, number) => {
                    // 앞의 일이 그 페이지를 닫았으면 할 일이 없다.
                    let Some((page, data)) = self.page(place) else { continue };
                    let acts = page.act(name, number, data, now);
                    debug_assert!(!acts.contains(&Act::Own(name, number)), "{name} would never end");
                    self.change(Cause::Change);
                    self.run(acts, place, now);
                }
                Act::Do(order) => {
                    let fixes = matches!(
                        order,
                        Order::Ask(Command::FixAlike { .. } | Command::FixSpellings { .. } | Command::UndoFix)
                    );
                    if fixes {
                        // 함께 고친 것을 곧 알리거나, 고친 것을 되돌린다.
                        self.fixed = None;
                    }
                    if let Order::Ask(Command::OpenRecord(id)) = &order {
                        // 비운 채로 답을 기다리면 화면이 깜박인다.
                        self.data.recall(*id);
                        self.change(Cause::Change);
                    }
                    self.orders.push(order);
                }
                Act::Offer(id) => {
                    self.offered = Some((id, self.page_name()));
                    self.run(vec![Act::Do(Order::Ask(Command::OpenRecord(id)))], place, now);
                }
                Act::Open(name) => self.open(name, None, place, now),
                Act::Unfold { page, row } => self.open(page, Some(row), place, now),
                Act::Focus(id) => {
                    (self.editing, self.field) = (Some((place, id)), None);
                    self.reveals = true;
                    self.change(Cause::Change);
                }
                Act::Show(window) => {
                    // 옆에 펼친 기록을 목록에서 길게 눌렀으면, 지울 때 그 글도 닫아야 한다.
                    let window = match window {
                        Window::Listed(record) if self.reads(record) => Window::More(record),
                        window => window,
                    };
                    if self.selecting.is_some() {
                        self.unselect(now);
                    }
                    // 안내는 다른 창의 밑에 남지 않는다. 남으면 두 번 어두워지고, 안내가 끝날 때 위의 창도 닫힌다.
                    if self.windows.last().is_some_and(|(_, board)| board.place == self.guide.0) {
                        self.close(now);
                    }
                    let page = sheet::open(window, &self.data);
                    let board = self.new_board(Cause::Raise);
                    self.windows.push((page, board));
                    self.change(Cause::Change);
                }
                // 이미 닫힌 창이나 떠난 페이지가 부르면 할 일이 없다.
                Act::Back => match self.windows.iter().position(|(_, board)| board.place == place) {
                    // 그 창의 위에 열린 창도 함께 닫는다.
                    Some(index) => (index..self.windows.len()).for_each(|_| {
                        self.close(now);
                    }),
                    None if self.board(place).is_none() => {}
                    None => {
                        while self.close(now) {}
                        self.leave(Turn::back, now);
                    }
                },
                Act::Drop => {
                    self.leave(|_| Turn::Drop, now);
                }
                Act::Notice { text, undo } => self.notify(Notice { text, undo }, now),
            }
        }
    }

    fn read(&mut self, now: Time) {
        let mut nodes = std::mem::take(&mut self.nodes);
        nodes.clear();
        // 창이 열려 있으면 뒤에 있는 것은 읽지 않는다.
        let places = if self.windows.is_empty() { self.places() } else { vec![self.scrolls(), TOAST] };
        for board in places.into_iter().filter(|_| self.heard).filter_map(|place| self.board(place)) {
            let items = board.surface.items().map(|(item, _)| item).enumerate();
            let covers: Vec<_> = items.filter(|(_, item)| item.pinned && item.solid).collect();
            let found = board.surface.items().enumerate().filter_map(|(place, (item, layer))| {
                let node = item.node.clone()?;
                let rect = board.rect(item, now);
                // 앞에 있는 머리나 아래의 막대에 다 가려진 것은 읽지 않는다. 패널의 바탕은 내용의 뒤에 있다.
                let hidden = |&(above, cover): &(usize, &Item)| {
                    let Rect { y, h, .. } = cover.rect;
                    above > place && rect.y >= y && rect.y + rect.h <= y + h
                };
                if !item.pinned && covers.iter().any(hidden) {
                    return None;
                }
                let (clicks, holds) = (item.act.is_some() || item.field.is_some(), item.hold.is_some());
                let typing = self.editing == Some((board.place, item.id));
                Some((item.pinned, Placed { key: layer.0 as i32, rect, node, clicks, holds, typing }))
            });
            nodes.extend(by_sight(found.collect(), self.shape.height));
        }
        self.nodes = nodes;
    }

    /// 적고 있는 칸이 화면 키보드에 가리거나 화면 밖에 있으면 보이는 곳까지 스크롤한다. 스크롤한 곳을 돌려준다.
    fn reveal(&mut self, now: Time) -> Option<Place> {
        let (place, id) = self.editing?;
        let Shape { height, insets, density, reduced, .. } = self.shape;
        let board = self.board_mut(place)?;
        let item = board.item(id).filter(|item| !item.pinned)?;
        let rect = board.rect(item, now);
        let top = board.clip.map_or(insets[0], |clip| clip.y.max(insets[0]));
        let (under, over) = (rect.y + rect.h - (height - insets[2]), rect.y - top);
        if under <= 0.0 && over >= 0.0 {
            return None;
        }
        // 칸의 위쪽이 가려지면서까지 올리지 않는다.
        let apart = REVEALED * density;
        let by = if over < 0.0 { over - apart } else { (under + apart).min(over) };
        if reduced {
            board.scroll.jump(board.scroll.at(now) + by);
        } else {
            board.scroll.glide(by, now);
        }
        Some(place)
    }

    /// 글을 적는 칸이 움직이는 동안 입력란도 함께 옮긴다.
    fn carry(&mut self, now: Time) {
        let editing = self.editing.filter(|_| self.field.is_some());
        let away = editing.and_then(|(place, id)| Some(self.board(place)?.surface.away(id, now)));
        if let Some((x, y)) = away.filter(|away| *away != self.carried) {
            self.carried = (x, y);
            self.orders.push(Order::CarryField(x, y));
        }
    }

    /// 글을 적는 칸이 생기거나 옮겨 가거나 없어지면 입력란에 알린다.
    fn edit(&mut self, now: Time) {
        let mut found: Option<((Place, Id), Field)> = None;
        for board in self.places().into_iter().filter_map(|place| self.board(place)) {
            for (item, field) in board.surface.items().filter_map(|(item, _)| Some((item, item.field.as_ref()?))) {
                let at = (board.place, item.id);
                if self.editing == Some(at) || field.opens && found.is_none() {
                    found = Some((at, Field { rect: board.rect(item, now), ..field.clone() }));
                }
            }
        }
        let field = found.as_ref().map(|(_, field)| field);
        // 칸을 옮긴 뒤 아직 알리지 않았으면 `self.field`는 비어 있다. 그때 칸이 없어져도 없앤다고 알려야 한다.
        if if field.is_some() { self.field.as_ref() != field } else { self.editing.is_some() } {
            self.orders.push(Order::Edit(field.cloned()));
            // 입력란을 새 자리에 놓으면 앞서 옮긴 거리는 없어진다.
            self.carried = (0.0, 0.0);
        }
        (self.editing, self.field) = found.unzip();
    }
}

#[cfg(test)]
impl Screen {
    pub(crate) fn notice_text(&self) -> Option<String> {
        self.toast.notice().map(|notice| notice.text.clone())
    }
}

/// `laid`에서 배치한 뒤 `top`까지 옮겨져 다시 배치해야 하는지 여부.
fn is_far(top: f32, laid: f32, height: f32) -> bool {
    (top - laid).abs() > height * Room::NEAR / 2.0
}

#[cfg(test)]
mod tests;
