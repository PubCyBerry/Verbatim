use std::{cell::RefCell, rc::Rc};

use verbatim_core::paint::{Color, Painter, Pose};

use super::*;
use crate::{
    fake::{FakeCalendar, FakeStage},
    item::{Enter, Live, Look, Press, Role},
    mark::Mark,
    page::Window,
};

const SHAPE: Shape =
    Shape { width: 360.0, height: 800.0, density: 1.0, insets: [0.0; 4], typing: false, dark: false, reduced: false };

const ROW: f32 = 60.0;

/// 창의 색. 줄의 색은 줄의 번호다.
const SCRIM: u32 = 0xf0_0000;
const PANEL: u32 = 0xf0_0001;

fn ms(ms: u64) -> Time {
    Time::from_millis(ms)
}

/// 페이지가 받은 것과 보여 줄 줄.
#[derive(Default)]
struct Script {
    rows: Vec<u64>,
    seen: Vec<String>,
    /// 끌어서 옮긴 거리.
    pulled: f32,
    spins_until: Time,
    wake: Option<Time>,
    /// 뒤로 가기를 먼저 받을지 여부.
    searching: bool,
    /// 창의 내용이 화면보다 긴지 여부.
    long: bool,
    turns: u64,
}

type Shared = Rc<RefCell<Script>>;

/// 고정된 머리 아래에 줄이 있는 페이지.
struct List(Shared);

struct Spinner {
    until: Time,
    turns: u64,
}

impl Live for Spinner {
    fn version(&self) -> u64 {
        self.turns
    }

    fn next(&self, now: Time) -> Next {
        if now < self.until { Next::Vsync } else { Next::Rest }
    }

    fn draw(&self, now: Time, painter: &mut dyn Painter) {
        let part = now.min(self.until).as_secs_f32();
        painter.fill(Rect::new(0.0, 0.0, 10.0 + part, 10.0), 5.0, Color(0xff00_0000));
    }
}

fn square(size: (f32, f32), color: u32) -> Look {
    Look::paint(|painter| painter.fill(Rect::new(0.0, 0.0, size.0, size.1), 0.0, Color(0xff00_0000 | color)))
}

impl Page for List {
    fn lay(&mut self, _: &Data, room: &mut Room) -> Plan {
        let script = self.0.borrow();
        let mut items = Vec::new();
        for (i, &row) in script.rows.iter().enumerate() {
            let top = 100.0 + i as f32 * ROW;
            if room.is_near(top, ROW) {
                let rect = Rect::new(0.0, top, room.width, ROW);
                let look = square((room.width, ROW), row as u32);
                let mut item = Item::new(Id("row", row), rect, look).act(Act::Own("row", row), Press::Wide);
                item.hold = Some(Act::Own("hold", row));
                items.push(item.node(Role::Button, format!("줄 {row}")));
            }
        }
        let live = Spinner { until: script.spins_until, turns: script.turns };
        items.push(
            Item::new(Id::one("spinner"), Rect::new(300.0, 20.0, 20.0, 20.0), Look::Live(Rc::new(live))).pinned(),
        );
        let mut head = Item::new(Id::one("head"), Rect::new(0.0, 0.0, 200.0, 50.0), square((200.0, 50.0), 1)).pinned();
        (head.solid, head.act, head.press) = (true, Some(Act::Own("head", 0)), Press::Small);
        items.push(head);
        let mut mic = Item::new(Id::one("mic"), Rect::new(300.0, 700.0, 60.0, 60.0), square((60.0, 60.0), 4)).pinned();
        (mic.act, mic.at_once) = (Some(Act::Own("mic", 0)), true);
        items.push(mic);
        Plan {
            items,
            height: 100.0 + script.rows.len() as f32 * ROW,
            wake: script.wake,
            name: "목록".to_owned(),
            ..Plan::default()
        }
    }

    fn act(&mut self, name: &'static str, number: u64, _: &Data, _: Time) -> Vec<Act> {
        self.0.borrow_mut().seen.push(format!("{name} {number}"));
        Vec::new()
    }

    fn released(&mut self, id: Id, held: Time, canceled: bool, _: &Data, _: Time) -> Vec<Act> {
        self.0.borrow_mut().seen.push(format!("released {} after {} ms, canceled: {canceled}", id.0, held.as_millis()));
        Vec::new()
    }

    fn woke(&mut self, _: &Data, now: Time) -> Vec<Act> {
        let mut script = self.0.borrow_mut();
        script.wake = None;
        script.seen.push(format!("woke at {}", now.as_millis()));
        Vec::new()
    }

    fn back(&mut self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().searching)
    }

    fn touched(&mut self, _: Id, at: Option<(f32, f32)>) {
        let Some(at) = at else { return };
        self.0.borrow_mut().seen.push(format!("at {:.0},{:.0}", at.0, at.1));
    }
}

/// 아래로 끌어 닫는 창.
struct Panel(Shared);

impl Page for Panel {
    fn lay(&mut self, _: &Data, room: &mut Room) -> Plan {
        let (width, pulled) = (room.width, self.0.borrow().pulled);
        let mut scrim =
            Item::new(Id::one("scrim"), Rect::new(0.0, 0.0, width, room.height), square((width, room.height), SCRIM));
        (scrim.enter, scrim.act) = (Enter::Fade, Some(Act::Back));
        let mut panel =
            Item::new(Id::one("panel"), Rect::new(0.0, 500.0 + pulled, width, 300.0), square((width, 300.0), PANEL));
        (panel.enter, panel.grab) = (Enter::Slide(0.0, 300.0), Grab::Down);
        let mut items = vec![scrim.pinned(), panel.pinned()];
        if !self.0.borrow().long {
            return Plan { items, ..Plan::default() };
        }
        for i in 0..20 {
            let rect = Rect::new(0.0, 540.0 + i as f32 * ROW, width, ROW);
            let item = Item::new(Id("option", i), rect, square((width, ROW), 0xe0_0000 + i as u32));
            items.push(item.act(Act::Own("option", i), Press::Wide));
        }
        let clip = Some(Rect::new(0.0, 540.0, width, 260.0));
        Plan { items, height: 540.0 + 20.0 * ROW, clip, ..Plan::default() }
    }

    fn act(&mut self, name: &'static str, number: u64, _: &Data, _: Time) -> Vec<Act> {
        self.0.borrow_mut().seen.push(format!("{name} {number}"));
        Vec::new()
    }

    fn dragged(&mut self, _: Id, drag: Drag, _: &Data, _: Time) -> Vec<Act> {
        self.0.borrow_mut().pulled = if drag.ended { 0.0 } else { drag.by.1.max(0.0) };
        if drag.ended && drag.velocity.1 > 1_000.0 { vec![Act::Back] } else { Vec::new() }
    }
}

struct Rig {
    screen: Screen,
    stage: FakeStage,
    script: Shared,
    now: u64,
}

impl Rig {
    fn new(rows: u64) -> Self {
        Self::shaped(rows, SHAPE)
    }

    fn shaped(rows: u64, shape: Shape) -> Self {
        let script = Shared::default();
        script.borrow_mut().rows = (0..rows).collect();
        let mut screen = Screen::new(Box::new(FakeCalendar), shape);
        screen.pages[0].page = Box::new(List(script.clone()));
        let mut rig = Self { screen, stage: FakeStage::new(), script, now: 0 };
        rig.frame();
        rig
    }

    fn frame(&mut self) -> Next {
        let next = self.screen.frame(ms(self.now), &mut self.stage);
        // 놓인 층에 내용이 없으면 여기에서 멈춘다.
        self.stage.picture();
        next
    }

    /// 다 멈출 때까지 그린다.
    fn settle(&mut self) {
        for _ in 0..3_000 {
            match self.frame() {
                Next::Vsync => self.now += 8,
                Next::At(at) => self.now = (at.as_millis() as u64).max(self.now + 1),
                Next::Rest => return,
            }
        }
        panic!("it never rests");
    }

    fn touch(&mut self, kind: TouchKind, x: f32, y: f32) {
        self.screen.touch(Touch { kind, pointer: 0, x, y, at: ms(self.now) });
    }

    fn tap(&mut self, x: f32, y: f32) {
        self.touch(TouchKind::Down, x, y);
        self.now += 30;
        self.touch(TouchKind::Up, x, y);
    }

    /// `(x, y)`에서 `by`만큼 6단계로 끌고 뗀다.
    fn swipe(&mut self, (x, y): (f32, f32), by: (f32, f32), step_ms: u64) {
        self.touch(TouchKind::Down, x, y);
        for i in 1..=6 {
            self.now += step_ms;
            let part = i as f32 / 6.0;
            self.touch(TouchKind::Move, x + by.0 * part, y + by.1 * part);
            self.frame();
        }
        self.touch(TouchKind::Up, x + by.0, y + by.1);
    }

    fn seen(&self) -> Vec<String> {
        std::mem::take(&mut self.script.borrow_mut().seen)
    }

    fn show(&mut self) {
        let board = self.screen.new_board(Cause::Raise);
        self.screen.windows.push((Box::new(Panel(self.script.clone())), board));
        self.screen.change(Cause::Change);
    }

    fn rows(&mut self, change: impl FnOnce(&mut Vec<u64>)) {
        change(&mut self.script.borrow_mut().rows);
        self.screen.change(Cause::Change);
    }

    /// 색이 `color`인 것의 화면에서의 자리와 투명도.
    fn find(&self, color: u32) -> Option<Pose> {
        let color = Color(0xff00_0000 | color);
        let is = |mark: &Mark| matches!(mark, Mark::Fill { color: own, .. } if *own == color);
        self.stage.placed().into_iter().find(|(_, marks)| marks.iter().any(is)).map(|(pose, _)| pose)
    }
}

#[test]
fn nothing_is_drawn_again_when_nothing_changed() {
    let mut rig = Rig::new(8);
    rig.settle();
    let drawn = rig.stage.drawn;
    rig.now += 1_000;
    assert_eq!(rig.frame(), Next::Rest);
    rig.screen.change(Cause::Change);
    rig.frame();
    assert_eq!(rig.stage.drawn, drawn);
}

#[test]
fn scrolling_only_moves_what_is_there() {
    let mut rig = Rig::new(200);
    rig.settle();
    let drawn = rig.stage.drawn;
    // 새 줄이 필요 없는 만큼만 민다.
    rig.swipe((100.0, 700.0), (0.0, -100.0), 60);
    rig.frame();
    let top = rig.screen.pages[0].board.scroll.at(ms(rig.now));
    // 누른 것인지 알아보느라 기다린 8 dp를 뺀 만큼이다.
    assert!((top - 92.0).abs() < 0.01, "{top}");
    // 눌린 면을 만들고 줄의 차례에 넣는 데 세 번을 그린다.
    assert!(rig.stage.drawn - drawn <= 3, "{} layers were drawn", rig.stage.drawn - drawn);
}

#[test]
fn a_tap_acts_and_a_scroll_does_not() {
    let mut rig = Rig::new(200);
    rig.tap(50.0, 130.0);
    assert_eq!(rig.seen(), ["at 50,30", "row 0"]);
    rig.swipe((50.0, 700.0), (0.0, -300.0), 8);
    assert!(rig.seen().is_empty());
    rig.frame();
    assert!(rig.screen.pages[0].board.scroll.moves(ms(rig.now)));
    // 미끄러지는 것을 세우려고 누른 것은 누른 것이 아니다.
    rig.now += 50;
    rig.tap(50.0, 400.0);
    assert!(rig.seen().is_empty());
    assert!(!rig.screen.pages[0].board.scroll.moves(ms(rig.now)));
    rig.tap(50.0, 400.0);
    assert_eq!(rig.seen().len(), 2);
}

#[test]
fn a_long_press_acts_once_even_when_frames_are_late() {
    let mut rig = Rig::new(8);
    rig.touch(TouchKind::Down, 50.0, 130.0);
    rig.now = 399;
    rig.frame();
    assert!(rig.seen().is_empty());
    rig.now = 400;
    rig.frame();
    assert_eq!(rig.seen(), ["at 50,30", "hold 0"]);
    rig.touch(TouchKind::Up, 50.0, 130.0);
    assert!(rig.seen().is_empty());
    // 프레임이 한 번도 오지 않았어도 누른 시간으로 가른다.
    rig.touch(TouchKind::Down, 50.0, 190.0);
    rig.now += 700;
    rig.touch(TouchKind::Up, 50.0, 190.0);
    assert_eq!(rig.seen(), ["at 50,30", "hold 1"]);
}

#[test]
fn rows_glide_to_their_new_place_and_new_ones_appear() {
    let mut rig = Rig::new(4);
    rig.settle();
    let start = rig.now;
    rig.rows(|rows| rows.insert(0, 9));
    rig.frame();
    // 줄 2는 바로 아래로 옮겨 가지 않고 있던 곳에서 출발한다.
    let row = |rig: &Rig| rig.find(2).map(|pose| pose.y);
    assert_eq!(row(&rig), Some(100.0 + 2.0 * ROW));
    assert_eq!(rig.find(9).map(|pose| pose.alpha), Some(0.0));
    rig.now = start + 120;
    rig.frame();
    assert!((221.0..279.0).contains(&row(&rig).unwrap()), "{:?}", row(&rig));
    rig.settle();
    assert_eq!((row(&rig), rig.find(9).map(|pose| (pose.y, pose.alpha))), (Some(280.0), Some((100.0, 1.0))));
}

#[test]
fn a_removed_row_fades_and_its_layer_goes_away() {
    let mut rig = Rig::new(4);
    rig.settle();
    let layers = rig.stage.layers.len();
    rig.rows(|rows| rows.retain(|&row| row != 3));
    rig.now += 8;
    rig.frame();
    rig.now += 50;
    rig.frame();
    assert!((0.1..0.9).contains(&rig.find(3).unwrap().alpha));
    rig.settle();
    assert_eq!((rig.find(3), rig.stage.layers.len()), (None, layers - 1));
}

#[test]
fn a_live_item_is_drawn_until_it_rests() {
    let mut rig = Rig::new(1);
    rig.settle();
    {
        let mut script = rig.script.borrow_mut();
        (script.spins_until, script.turns) = (ms(rig.now + 80), 1);
    }
    rig.screen.change(Cause::Change);
    let drawn = rig.stage.drawn;
    rig.settle();
    // 80 ms 동안 8 ms마다 그리고 마지막 모습을 한 번 더 그린다.
    assert_eq!(rig.stage.drawn - drawn, 11);
}

#[test]
fn a_window_catches_touches_and_follows_the_finger() {
    let mut rig = Rig::new(20);
    rig.show();
    rig.settle();
    assert_eq!(rig.find(PANEL).map(|pose| pose.y), Some(500.0));
    // 창의 바탕을 눌러도 뒤의 어두운 면을 누른 것이 되지 않는다.
    rig.tap(50.0, 700.0);
    rig.settle();
    assert_eq!((rig.screen.windows.len(), rig.seen().len()), (1, 0));
    // 천천히 끌면 손가락을 따라갔다가 돌아온다.
    rig.touch(TouchKind::Down, 50.0, 520.0);
    for y in [540.0, 560.0, 580.0] {
        rig.now += 40;
        rig.touch(TouchKind::Move, 50.0, y);
        rig.frame();
    }
    assert_eq!(rig.find(PANEL).map(|pose| pose.y), Some(552.0));
    rig.now += 200;
    rig.touch(TouchKind::Up, 50.0, 580.0);
    rig.frame();
    assert_eq!(rig.find(PANEL).map(|pose| pose.y), Some(552.0));
    rig.settle();
    assert_eq!(rig.find(PANEL).map(|pose| pose.y), Some(500.0));
    // 돌아가는 도중에 다시 잡아도 튀지 않는다.
    rig.swipe((50.0, 520.0), (0.0, 120.0), 40);
    rig.now += 40;
    rig.frame();
    let before = rig.find(PANEL).unwrap().y;
    assert!((501.0..620.0).contains(&before), "{before}");
    rig.touch(TouchKind::Down, 50.0, 610.0);
    rig.touch(TouchKind::Move, 50.0, 620.0);
    rig.frame();
    assert!((rig.find(PANEL).unwrap().y - before).abs() <= 2.5);
    rig.touch(TouchKind::Up, 50.0, 620.0);
    rig.settle();
    // 던지면 닫힌다.
    rig.swipe((50.0, 520.0), (0.0, 200.0), 8);
    rig.settle();
    assert_eq!((rig.screen.windows.len(), rig.find(PANEL)), (0, None));
    // 창의 바깥을 눌러도 닫힌다.
    rig.show();
    rig.settle();
    rig.tap(50.0, 100.0);
    rig.settle();
    assert_eq!((rig.screen.windows.len(), rig.find(SCRIM)), (0, None));
}

#[test]
fn pages_keep_their_scroll_and_their_layers_go_away() {
    let mut rig = Rig::new(200);
    rig.settle();
    rig.screen.pages[0].board.scroll.jump(3_000.0);
    rig.settle();
    let before: Vec<u32> = rig.stage.layers.keys().copied().collect();
    let layers = before.len();
    rig.screen.run(vec![Act::Open(PageName::Settings)], DOCK, ms(rig.now));
    rig.settle();
    let left = before.iter().filter(|id| rig.stage.layers.contains_key(id)).count();
    // 아래의 막대는 그대로 있다.
    assert!(left < 20, "{left} layers of {layers} are left");
    assert!(rig.screen.back(ms(rig.now)));
    rig.settle();
    assert_eq!(rig.screen.pages[0].board.scroll.at(ms(rig.now)), 3_000.0);
    assert_eq!(rig.stage.layers.len(), layers);
}

#[test]
fn reduced_motion_goes_straight_to_the_end() {
    let mut rig = Rig::shaped(8, Shape { reduced: true, ..SHAPE });
    rig.rows(|rows| rows.reverse());
    assert_eq!(rig.frame(), Next::Rest);
    assert_eq!(rig.find(7).map(|pose| pose.y), Some(100.0));
    rig.show();
    assert_eq!(rig.frame(), Next::Rest);
    assert_eq!(rig.find(PANEL).map(|pose| pose.y), Some(500.0));
    rig.screen.back(ms(rig.now));
    assert_eq!(rig.frame(), Next::Rest);
    assert!(rig.screen.gone.is_empty());
}

#[test]
fn a_notice_leaves_by_itself() {
    let mut rig = Rig::new(1);
    rig.screen.apply(Event::Notice("저장했습니다".to_owned()), ms(rig.now));
    let next = std::iter::repeat_with(|| (rig.now += 8, rig.frame()).1).find(|next| *next != Next::Vsync);
    assert_eq!(next, Some(Next::At(ms(4_000))));
    assert!(rig.screen.toast.notice().is_some());
    rig.settle();
    assert!(rig.screen.toast.notice().is_none());
}

#[test]
fn lifting_from_the_microphone_is_told_even_after_the_page_changed() {
    let mut rig = Rig::new(4);
    rig.touch(TouchKind::Down, 320.0, 720.0);
    assert_eq!(rig.seen(), ["at 20,20", "mic 0"]);
    // 다른 손가락은 보지 않는다.
    let other = |kind| Touch { kind, pointer: 1, x: 50.0, y: 130.0, at: ms(200) };
    rig.screen.touch(other(TouchKind::Down));
    rig.screen.touch(other(TouchKind::Up));
    assert!(rig.seen().is_empty());
    rig.now = 500;
    rig.touch(TouchKind::Up, 320.0, 720.0);
    assert_eq!(rig.seen(), ["released mic after 500 ms, canceled: false"]);
    rig.touch(TouchKind::Down, 320.0, 720.0);
    rig.now = 600;
    rig.touch(TouchKind::Cancel, 320.0, 720.0);
    assert_eq!(rig.seen()[2], "released mic after 100 ms, canceled: true");
    // 누르는 사이에 페이지가 바뀌어도 손가락은 남는다.
    rig.touch(TouchKind::Down, 320.0, 720.0);
    rig.screen.go(Act::Open(PageName::Dictation), ms(700));
    assert!(rig.screen.finger.is_some());
}

#[test]
fn a_finger_left_on_the_last_window_does_not_reach_the_next_one() {
    let mut rig = Rig::new(4);
    rig.touch(TouchKind::Down, 50.0, 130.0);
    rig.now = 100;
    rig.screen.cancel_touch(ms(rig.now));
    rig.now = 500;
    rig.tap(50.0, 190.0);
    assert_eq!(rig.seen(), ["at 50,30", "row 1"]);

    // 마이크를 누르던 중이면 손을 뗀 것으로 알린다.
    rig.touch(TouchKind::Down, 320.0, 720.0);
    rig.now += 100;
    rig.screen.cancel_touch(ms(rig.now));
    assert_eq!(rig.seen()[2], "released mic after 100 ms, canceled: true");
    // 누르던 것이 없으면 아무 일도 하지 않는다.
    rig.screen.cancel_touch(ms(rig.now));
    assert!(rig.seen().is_empty());
}

#[test]
fn a_page_wakes_when_it_asked_to() {
    let mut rig = Rig::new(4);
    rig.script.borrow_mut().wake = Some(ms(700));
    rig.screen.change(Cause::Change);
    assert_eq!(rig.frame(), Next::At(ms(700)));
    rig.settle();
    assert_eq!(rig.seen(), ["woke at 700"]);
}

#[test]
fn back_asks_the_page_first_and_a_page_closes_the_windows_over_it() {
    let mut rig = Rig::new(4);
    rig.script.borrow_mut().searching = true;
    assert!(rig.screen.back(ms(0)) && !rig.screen.back(ms(0)));
    // 창이 열린 채 페이지가 돌아가라고 하면 창도 닫힌다.
    rig.screen.go(Act::Open(PageName::Settings), ms(0));
    let page = rig.screen.pages[1].board.place;
    rig.show();
    rig.show();
    rig.screen.run(vec![Act::Back], page, ms(0));
    assert_eq!((rig.screen.windows.len(), rig.screen.page_name()), (0, PageName::Home));
    // 이미 떠난 페이지의 일은 아무것도 닫지 않는다.
    rig.show();
    rig.screen.run(vec![Act::Back], page, ms(0));
    assert_eq!(rig.screen.windows.len(), 1);
    // 창이 부르면 그 창과 그 위의 창만 닫는다.
    rig.show();
    rig.show();
    let second = rig.screen.windows[1].1.place;
    rig.screen.run(vec![Act::Back], second, ms(0));
    assert_eq!(rig.screen.windows.len(), 1);
}

#[test]
fn a_row_unfolds_into_a_page_and_folds_back() {
    let mut rig = Rig::new(8);
    rig.settle();
    let row = |rig: &Rig| rig.find(3).map(|pose| pose.y);
    assert_eq!(row(&rig), Some(280.0));
    rig.screen.go(Act::Unfold { page: PageName::Dictation, row: Id("row", 3) }, ms(rig.now));
    rig.now += 60;
    rig.frame();
    rig.now += 40;
    rig.frame();
    // 받아쓰는 화면에는 아직 글이 없으므로 줄은 제자리에서 흐려진다.
    assert_eq!(rig.screen.pages[1].turn, Turn::Unfold(Id("row", 3)));
    rig.settle();
    assert_eq!(row(&rig), None);
    rig.screen.back(ms(rig.now));
    rig.settle();
    assert_eq!(row(&rig), Some(280.0));
}

#[test]
fn a_long_window_scrolls_and_is_pulled_down_only_from_its_top() {
    let mut rig = Rig::new(4);
    rig.script.borrow_mut().long = true;
    rig.show();
    rig.settle();
    let option = |rig: &Rig| rig.find(0xe0_0000).map(|pose| pose.y);
    assert_eq!(option(&rig), Some(540.0));
    rig.swipe((50.0, 700.0), (0.0, -120.0), 60);
    rig.now += 200;
    rig.settle();
    let moved = option(&rig).unwrap();
    assert!(moved < 460.0 && rig.find(PANEL).unwrap().y == 500.0);
    // 패널의 위로 넘친 것은 눌리지 않는다.
    rig.tap(50.0, 470.0);
    assert!(rig.seen().is_empty());
    assert_eq!(rig.screen.windows.len(), 0, "the scrim was touched");
    rig.show();
    rig.settle();
    // 맨 위에서 끌어내리면 패널이 따라온다.
    rig.touch(TouchKind::Down, 50.0, 600.0);
    for y in [620.0, 640.0] {
        rig.now += 40;
        rig.touch(TouchKind::Move, 50.0, y);
        rig.frame();
    }
    assert_eq!(rig.find(PANEL).map(|pose| pose.y), Some(532.0));
}

#[test]
fn a_reader_can_hold_and_scroll() {
    let mut rig = Rig::new(60);
    rig.settle();
    assert_eq!(rig.screen.title(), "목록");
    let key = rig.screen.nodes()[0].key;
    assert!(rig.screen.perform(key, Gesture::Hold, ms(rig.now)));
    assert_eq!(rig.seen(), ["hold 0"]);
    assert!(!rig.screen.perform(key, Gesture::More, ms(rig.now)));
    assert!(!rig.screen.scroll(false, ms(rig.now)) && rig.screen.scroll(true, ms(rig.now)));
    rig.settle();
    assert_eq!(rig.screen.pages[0].board.scroll.at(ms(rig.now)).round(), 480.0);
}

/// 되풀이해도 같은 순서로 나오는 수.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % sides
    }
}

#[test]
fn what_changed_bit_by_bit_is_the_same_as_drawing_it_all() {
    let mut dice = Dice(107);
    for round in 0..20 {
        let mut rig = Rig::new(30);
        let mut next_row = 1_000;
        for step in 0..50 {
            let place = (dice.roll(360) as f32, dice.roll(800) as f32);
            match dice.roll(12) {
                0 => rig.tap(place.0, place.1),
                1 | 2 => {
                    let by = (dice.roll(100) as f32 - 50.0, dice.roll(900) as f32 - 450.0);
                    rig.swipe(place, by, 4 + dice.roll(30) as u64);
                }
                3 | 4 => {
                    next_row += 1;
                    let at = dice.roll(30);
                    rig.rows(|rows| rows.insert(at.min(rows.len()), next_row));
                }
                5 | 6 => {
                    let at = dice.roll(30);
                    rig.rows(|rows| {
                        if at < rows.len() {
                            rows.remove(at);
                        }
                    });
                }
                7 => {
                    let (a, b) = (dice.roll(20), dice.roll(20));
                    rig.rows(|rows| {
                        if a.max(b) < rows.len() {
                            rows.swap(a, b);
                        }
                    });
                }
                8 => rig.show(),
                9 => {
                    let names = [PageName::Settings, PageName::Home, PageName::Models, PageName::Dictation];
                    rig.screen.run(vec![Act::Open(names[dice.roll(4)])], DOCK, ms(rig.now));
                }
                10 => drop(rig.screen.back(ms(rig.now)).then_some(())),
                _ => {
                    let dark = !rig.screen.shape.dark;
                    rig.screen.resize(Shape { dark, ..rig.screen.shape }, ms(rig.now));
                }
            }
            for _ in 0..dice.roll(4) {
                rig.now += dice.roll(120) as u64;
                rig.frame();
            }
            if dice.roll(3) > 0 {
                continue;
            }
            rig.touch(TouchKind::Cancel, 0.0, 0.0);
            rig.settle();
            let mut whole = FakeStage::new();
            assert_eq!(rig.screen.frame(ms(rig.now), &mut whole), Next::Rest);
            assert_eq!(rig.stage.layers, whole.layers, "round {round}, step {step}");
        }
    }
}

#[test]
fn every_window_can_be_opened() {
    let mut rig = Rig::new(1);
    rig.screen.run(vec![Act::Show(Window::Language)], DOCK, ms(0));
    rig.settle();
    assert_eq!(rig.screen.windows.len(), 1);
}

#[test]
fn the_keyboard_does_not_cover_the_field_being_written() {
    // 가로 화면에서는 키보드가 창의 절반 넘게 가린다.
    for reduced in [false, true] {
        let mut rig = Rig::new(1);
        let wide = Shape { width: 780.0, height: 360.0, reduced, ..rig.screen.shape };
        rig.screen.resize(wide, ms(rig.now));
        rig.screen.go(Act::Show(Window::Word(None)), ms(rig.now));
        rig.settle();
        let heard = Id::one("heard-field");
        let place = rig.screen.scrolls();
        assert!(rig.screen.click(place, heard, None, ms(rig.now)));
        rig.settle();
        let mut insets = wide.insets;
        insets[2] = 200.0;
        rig.screen.resize(Shape { insets, typing: true, ..wide }, ms(rig.now));
        rig.settle();
        let board = rig.screen.board(place).unwrap();
        let rect = board.rect(board.item(heard).unwrap(), ms(rig.now));
        assert!(rect.y >= wide.insets[0] && rect.y + rect.h <= 160.0, "{rect:?}, reduced={reduced}");
        // 그 뒤에 손으로 민 것은 되돌리지 않는다.
        rig.screen.board_mut(place).unwrap().scroll.jump(0.0);
        rig.screen.resize(rig.screen.shape, ms(rig.now));
        rig.settle();
        assert_eq!(rig.screen.board(place).unwrap().scroll.at(ms(rig.now)), 0.0);
    }
}

#[test]
fn what_leaves_fades_in_front_of_what_it_was_in_front_of() {
    let item = |name: &'static str| {
        let look = Look::paint(|painter| painter.fill(Rect::new(0.0, 0.0, 10.0, 10.0), 0.0, Color(0xff00_0000)));
        Item::new(Id::one(name), Rect::new(0.0, 0.0, 10.0, 10.0), look).pinned()
    };
    let mut ids = Ids::default();
    let mut surface = Surface::new(&mut ids);
    let news = |cause| News { cause, view: (0.0, 100.0), scrolled: 0.0 };
    let mut set = |surface: &mut Surface, names: &[&'static str], cause| {
        surface.set(names.iter().map(|name| item(name)).collect(), news(cause), &mut ids, ms(0));
        surface.names()
    };
    assert_eq!(set(&mut surface, &["veil", "chip", "text", "top"], Cause::Open), ["veil", "chip", "text", "top"]);
    // 바탕을 덮는 것의 앞에 있던 것은 사라지는 동안에도 그 앞에 있다.
    assert_eq!(set(&mut surface, &["veil", "top", "new"], Cause::Change), ["veil", "chip", "text", "top", "new"]);
    assert_eq!(set(&mut surface, &["new"], Cause::Change), ["veil", "chip", "text", "top", "new"]);
}

#[test]
fn turning_the_screen_makes_every_whole_layer_as_large_as_the_screen() {
    // 층의 밖은 잘리므로, 옛 크기로 남은 층이 있으면 넓어진 쪽이 비어 보인다.
    let mut rig = Rig::new(1);
    rig.settle();
    for _ in 0..2 {
        let old = rig.screen.shape;
        let turned = Shape { width: old.height, height: old.width, ..old };
        rig.screen.resize(turned, ms(rig.now));
        rig.settle();
        let root = &rig.stage.layers[&ROOT.0];
        assert_eq!(root.size, (turned.width, turned.height));
        let mut whole = 0;
        for mark in &root.marks {
            let Mark::Layer(layer) = mark else { continue };
            assert_eq!(rig.stage.layers[&layer.0].size, root.size, "{layer:?}");
            whole += 1;
        }
        assert!(whole > 0, "the screen has no layer");
    }
}

#[test]
fn words_can_be_selected_in_a_window() {
    /// 길게 누르면 글을 고르는 창.
    struct Talk(Rc<RefCell<usize>>, bool);

    impl Page for Talk {
        fn lay(&mut self, _: &Data, room: &mut Room) -> Plan {
            if std::mem::take(&mut self.1) {
                let selection = crate::item::Selection {
                    blocks: Vec::new(),
                    from: (0, 0),
                    to: (0, 1),
                    seen: (0.0, 1.0),
                    veil: None,
                };
                room.order(Order::Select(Some(selection)));
            }
            let mut panel = Item::new(Id::one("panel"), Rect::new(0.0, 500.0, room.width, 300.0), Look::none());
            panel.grab = Grab::Down;
            Plan { items: vec![panel.pinned()], ..Plan::default() }
        }

        fn whole_text(&self, _: &Data) -> Option<String> {
            Some("창의 글".to_owned())
        }

        fn deselected(&mut self) {
            *self.0.borrow_mut() += 1;
        }
    }

    let show = || {
        let mut rig = Rig::new(1);
        rig.settle();
        let ended = Rc::new(RefCell::new(0));
        let board = rig.screen.new_board(Cause::Raise);
        rig.screen.windows.push((Box::new(Talk(ended.clone(), true)), board));
        rig.settle();
        assert!(matches!(rig.screen.take_orders()[..], [Order::Select(Some(_))]));
        (rig, ended)
    };
    // 뒤에 있는 페이지가 아니라 창의 글을 복사하고, 고르기가 끝난 것을 창에도 알린다.
    let (mut rig, ended) = show();
    assert!(rig.screen.copy_all());
    assert_eq!(rig.screen.take_orders(), [Order::Copy("창의 글".to_owned())]);
    rig.screen.deselected(ms(rig.now));
    assert_eq!((*ended.borrow(), rig.screen.take_orders()), (1, vec![]));
    // 창이 닫히거나 끌려 가면 고르기도 끝난다.
    let (mut rig, _) = show();
    rig.screen.close(ms(rig.now));
    assert_eq!(rig.screen.take_orders(), [Order::Select(None)]);
    let (mut rig, ended) = show();
    for (kind, y) in [(TouchKind::Down, 520.0), (TouchKind::Move, 560.0)] {
        rig.screen.touch(Touch { kind, pointer: 0, x: 100.0, y, at: ms(rig.now) });
        rig.now += 16;
    }
    assert_eq!((*ended.borrow(), rig.screen.take_orders()), (1, vec![Order::Select(None)]));
}

#[test]
fn a_window_keeps_rising_when_the_keyboard_opens() {
    let mut rig = Rig::new(1);
    rig.settle();
    let shape = rig.screen.shape;
    rig.screen.go(Act::Show(Window::Word(None)), ms(rig.now));
    rig.frame();
    // 창의 제목이 보이는 높이.
    let title = |rig: &Rig| {
        let board = &rig.screen.windows[0].1;
        let layer = board.surface.items().find(|(item, _)| item.id == Id::one("title")).unwrap().1;
        rig.stage.layers[&layer.0].pose.y
    };
    let mut last = title(&rig);
    for step in 0..100 {
        rig.now += 8;
        if step == 5 {
            let mut insets = shape.insets;
            insets[2] = 300.0;
            rig.screen.resize(Shape { insets, typing: true, ..shape }, ms(rig.now));
        }
        rig.frame();
        let now = title(&rig);
        assert!((now - last).abs() < 60.0, "{last} -> {now} at step {step}");
        last = now;
    }
    rig.settle();
    let field = rig.screen.nodes().iter().find(|placed| placed.node.role == Role::Field).unwrap().rect;
    assert!(field.y + field.h <= shape.height - 300.0);
}

#[test]
fn the_field_goes_away_when_its_window_closes_right_after_moving_to_it() {
    let mut rig = Rig::new(1);
    rig.screen.go(Act::Show(Window::Word(None)), ms(rig.now));
    rig.settle();
    rig.screen.typed("rust", ms(rig.now));
    rig.settle();
    rig.screen.take_orders();
    // 첫 번째는 다음 칸으로 옮기고, 그것을 그리기 전에 온 두 번째가 저장하고 닫는다.
    rig.screen.submitted(ms(rig.now));
    rig.screen.submitted(ms(rig.now));
    rig.settle();
    assert!(rig.screen.windows.is_empty());
    assert!(rig.screen.take_orders().contains(&Order::Edit(None)));
}

#[test]
fn a_swipe_that_comes_in_one_event_still_scrolls() {
    // 프레임이 늦으면 멀리 민 것이 이벤트 하나로 온다. 나눠서 온 것과 같은 만큼 움직여야 한다.
    let tops = [1, 2, 6, 24].map(|parts| {
        let mut rig = Rig::new(200);
        rig.settle();
        rig.touch(TouchKind::Down, 100.0, 700.0);
        for part in 1..=parts {
            rig.now += 600 / parts;
            rig.touch(TouchKind::Move, 100.0, 700.0 - 300.0 * part as f32 / parts as f32);
        }
        // 멈췄다가 떼면 던지지 않는다.
        rig.now += 200;
        rig.touch(TouchKind::Up, 100.0, 400.0);
        rig.settle();
        rig.screen.pages[0].board.scroll.at(ms(rig.now))
    });
    assert!(tops.iter().all(|top| (top - 292.0).abs() < 0.01), "{tops:?}");
}

#[test]
fn a_finger_lifted_far_away_has_not_tapped() {
    // 빠르게 밀면 움직인 것을 알리는 이벤트 없이 누르고 뗀 것만 올 수 있다.
    let tops = [60, 600].map(|held| {
        let mut rig = Rig::new(200);
        rig.settle();
        rig.seen();
        rig.touch(TouchKind::Down, 100.0, 600.0);
        rig.now += held;
        rig.touch(TouchKind::Up, 100.0, 200.0);
        rig.settle();
        assert!(rig.seen().iter().all(|seen| !seen.starts_with("row") && !seen.starts_with("at")), "after {held} ms");
        rig.screen.pages[0].board.scroll.at(ms(rig.now))
    });
    assert!(tops[0] > tops[1] && tops[1] > 0.0, "a faster swipe goes farther: {tops:?}");
    // 조금 움직인 것은 그대로 누른 것이다.
    let mut rig = Rig::new(200);
    rig.settle();
    rig.seen();
    rig.touch(TouchKind::Down, 100.0, 600.0);
    rig.now += 60;
    rig.touch(TouchKind::Up, 105.0, 605.0);
    assert!(!rig.seen().is_empty());
}

#[test]
fn the_settings_of_the_keyboard_open_the_settings_from_anywhere() {
    let mut screen = Screen::new(Box::new(crate::fake::FakeCalendar), SHAPE);
    screen.apply(Event::OpenSettings, ms(0));
    assert_eq!(screen.page_name(), PageName::Settings);
    for page in [PageName::Settings, PageName::Models, PageName::Dictation, PageName::Record(7)] {
        screen.go(Act::Open(page), ms(100));
        screen.go(Act::Show(Window::Language), ms(200));
        screen.apply(Event::OpenSettings, ms(300));
        assert_eq!(screen.page_name(), PageName::Settings);
        // 뒤로 가면 창이 아니라 홈이 나온다.
        assert!(screen.back(ms(400)) && screen.page_name() == PageName::Home, "{page:?}");
    }
}

#[test]
fn words_that_are_not_listed_open_again_when_they_are_brought_back() {
    let mut screen = Screen::new(Box::new(crate::fake::FakeCalendar), SHAPE);
    assert_eq!(screen.page_name(), PageName::Home);
    screen.apply(Event::Reopen, ms(0));
    assert_eq!(screen.page_name(), PageName::Dictation);
}

#[test]
fn it_draws_less_often_while_listening_until_it_is_touched() {
    let mut rig = Rig::new(3);
    rig.settle();
    rig.now = 60_000;
    {
        let mut script = rig.script.borrow_mut();
        (script.spins_until, script.turns) = (ms(1_000_000), 1);
    }
    rig.screen.change(Cause::Change);
    // 듣지 않을 때는 움직이는 동안 주사율대로 그린다.
    assert_eq!(rig.frame(), Next::Vsync);
    rig.screen.data.state.recording = true;
    assert_eq!(rig.frame(), Next::At(ms(60_000) + CALM));
    rig.touch(TouchKind::Down, 330.0, 400.0);
    assert_eq!(rig.frame(), Next::Vsync);
    // 손을 댄 채 오래 있어도 끌면 바로 따라간다.
    rig.now += 10_000;
    assert_eq!(rig.frame(), Next::Vsync);
    rig.touch(TouchKind::Up, 330.0, 400.0);
    rig.now += LIVELY.as_millis() as u64;
    assert_eq!(rig.frame(), Next::Vsync);
    rig.now += 1;
    assert_eq!(rig.frame(), Next::At(ms(rig.now) + CALM));
}
