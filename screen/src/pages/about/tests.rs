use verbatim_core::{
    ipc::Event,
    paint::Rect,
    say::{Locale, within},
    settings::Settings,
    state::{State, Transfer},
    update::Release,
};

use super::*;
use crate::{
    PageName, Screen, Shape,
    fake::{FakeCalendar, FakeStage},
};

const SHAPE: Shape = Shape {
    width: 360.0,
    height: 800.0,
    density: 1.0,
    insets: [24.0, 0.0, 16.0, 0.0],
    typing: false,
    dark: false,
    reduced: false,
};

fn ready() -> Status {
    let version = "0.99.10".parse().unwrap();
    let Release { version, bytes, .. } =
        Release { version, url: String::new(), bytes: 19_465_468, sha256: String::new() };
    Status::Ready { version, bytes }
}

fn prepared() -> Status {
    Status::Prepared { version: "0.99.10".parse().unwrap() }
}

fn every() -> [Status; 12] {
    let transfer = Transfer { done_bytes: 9_000_000, total_bytes: 19_465_468, ..Transfer::default() };
    let failed = [Trouble::Ask, Trouble::Receive, Trouble::Space, Trouble::Refused, Trouble::Install, Trouble::Busy];
    let [ask, receive, space, refused, install, busy] = failed.map(Status::Failed);
    [Status::Unknown, Status::Asking, Status::Latest, ready(), Status::Receiving(transfer), ask, receive, space]
        .into_iter()
        .chain([refused, install, busy, prepared()])
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

/// 앱 정보를 연 화면.
fn open(status: Status, keyboard: Setup, shape: Shape, scale: f32) -> Screen {
    let mut state = State::new(Settings::default());
    (state.update, state.keyboard) = (status, keyboard);
    let mut screen = Screen::new(Box::new(FakeCalendar), shape);
    screen.apply(Event::State(Box::new(state)), Time::ZERO);
    screen.go(Act::Open(PageName::About), Time::ZERO);
    let mut stage = FakeStage { scale, ..FakeStage::new() };
    for i in 0..100 {
        screen.frame(Time::from_millis(i * 16), &mut stage);
    }
    screen.take_orders();
    screen
}

fn names(screen: &Screen) -> Vec<String> {
    screen.nodes().iter().map(|placed| placed.node.name.to_string()).collect()
}

/// 이름이 `name`인 버튼을 눌렀을 때 시키는 일.
fn press(screen: &mut Screen, name: &str) -> Vec<Order> {
    let at = Time::from_secs(10);
    let button = screen.nodes().iter().find(|placed| placed.node.name == name && placed.clicks);
    let key = button.unwrap_or_else(|| panic!("no {name}: {:?}", names(screen))).key;
    screen.perform(key, crate::screen::Gesture::Click, at);
    screen.take_orders()
}

#[test]
fn each_state_offers_the_one_thing_to_do_next() {
    let asks = |status, button, command: Command| {
        let orders = press(&mut open(status, Setup::On, SHAPE, 1.0), button);
        assert!(orders.contains(&Order::Ask(command)), "{status:?}: {orders:?}");
    };
    asks(Status::Unknown, "업데이트 확인", Command::CheckUpdate);
    asks(Status::Latest, "업데이트 확인", Command::CheckUpdate);
    asks(Status::Failed(Trouble::Ask), "업데이트 확인", Command::CheckUpdate);
    asks(ready(), "업데이트", Command::Update);
    asks(Status::Installing, "업데이트", Command::Update);
    asks(prepared(), "업데이트", Command::Update);
    asks(Status::Failed(Trouble::Busy), "업데이트", Command::Update);
    asks(Status::Receiving(Transfer { total_bytes: 9, ..Transfer::default() }), "취소", Command::CancelUpdate);
    // 확인하는 동안에는 다시 누를 수 없다.
    let screen = open(Status::Asking, Setup::On, SHAPE, 1.0);
    assert!(!screen.nodes().iter().any(|placed| placed.node.name == "업데이트 확인" && placed.clicks));
}

#[test]
fn the_pages_open_in_the_browser() {
    let mut screen = open(Status::Unknown, Setup::On, SHAPE, 1.0);
    let page = |orders: Vec<Order>| {
        orders
            .into_iter()
            .find_map(|order| if let Order::Ask(Command::OpenUrl(url)) = order { Some(url) } else { None })
    };
    assert_eq!(page(press(&mut screen, "변경 사항")).as_deref(), Some(RELEASES));
    assert_eq!(page(press(&mut screen, "문제 신고")), Some(report(VERSION)));
}

#[test]
fn updating_by_itself_is_off_until_it_is_chosen_and_only_on_a_phone() {
    assert!(!Settings::default().updates);
    let acts = About::default().act("switch", AUTO, &Data::new(Box::new(FakeCalendar)), Time::ZERO);
    assert_eq!(acts, flip(true, Command::Change(Change::Updates(true))));
    let has = |keyboard| {
        names(&open(Status::Unknown, keyboard, SHAPE, 1.0)).iter().any(|name| name.starts_with("자동 업데이트"))
    };
    assert!(has(Setup::On) && !has(Setup::Unsupported));
}

/// 어느 상태, 언어, 크기에서도 버튼이 서로나 줄의 밖으로 나가지 않는다.
#[test]
fn the_buttons_stay_apart_and_inside_their_row() {
    for (width, scale) in [(280.0, 1.5), (360.0, 1.0), (360.0, 2.0), (824.0, 1.0), (824.0, 2.0)] {
        for locale in [Locale::Korean, Locale::English] {
            within(locale, || {
                for status in every() {
                    let screen = open(status, Setup::On, Shape { width, ..SHAPE }, scale);
                    let laid = screen.laid(Time::from_secs(10));
                    let of = |kinds: &[&str]| -> Vec<Rect> {
                        laid.iter().filter(|laid| kinds.contains(&laid.item.id.0)).map(|laid| laid.rect).collect()
                    };
                    let (rows, buttons) = (of(&["row"]), of(&["button", "second-button"]));
                    assert!(buttons.len() == 3, "{width} {scale} {status:?}: {}", buttons.len());
                    for (i, button) in buttons.iter().enumerate() {
                        let group = rows[0].x..rows[0].x + rows[0].w;
                        let inside = button.x >= group.start && button.x + button.w <= group.end + 0.5;
                        assert!(inside, "{width} {scale} {status:?}: {button:?} {rows:?}");
                        // 눌리는 곳은 위아래로 넓혀 두어 조금 겹칠 수 있다.
                        let apart = |other: &Rect| {
                            let side = button.x + button.w <= other.x + 0.5 || other.x + other.w <= button.x + 0.5;
                            side || button.y + button.h <= other.y + 9.0 || other.y + other.h <= button.y + 9.0
                        };
                        assert!(buttons[i + 1..].iter().all(apart), "{width} {scale} {status:?}: {buttons:?}");
                    }
                }
            });
        }
    }
}
