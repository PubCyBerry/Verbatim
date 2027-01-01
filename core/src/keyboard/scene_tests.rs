//! 화면의 시험. 360 x 780 dp인 휴대폰을 손가락으로 누른다.

use super::{
    Face, Field, Typing,
    card::Card,
    draw::two_lines,
    fixing::Miss,
    hand::Seat,
    hinting::Hinting,
    paint::{Align, Canvas, Color, Icon, Rect, Step, Type},
    scene::{Caption, ERASE, Enter, FIX, Node, Order, SPACE, Scene, Shape, Tap, Target},
};
use crate::{
    catalog::LANGUAGES,
    clip::Preview,
    haptic::Haptic,
    keys::{Action, Code, Cursor, Editor, Gestures, Grip, Language, Layer, Memory, Shared, Side, Switch},
    mishear::Offer,
    say::{Locale, within},
    state::{Segment, SegmentState},
    writer::Failure,
};

const SHAPE: Shape = Shape { width: 360.0, insets: [0.0; 3], dp: 1.0, font: 1.0, screen: 780.0 };
const START: Cursor = Cursor { start: 0, end: 0, composed: -1 };
const TEXT: i32 = 0x1;
const LISTENING: Face = Face::Listening { since: 0, unheard: None };

fn open(input_type: i32, voice: bool) -> Scene {
    let mut scene = Scene::new(Memory::default());
    scene.resize(SHAPE);
    scene.open(Editor::from_editor(input_type, 0), "", START, Enter::Line, voice);
    scene
}

fn rect(scene: &Scene, target: Target, now: u64) -> Rect {
    scene.nodes(now).into_iter().find(|node| node.target == target).expect("it is on the screen").rect
}

fn key(scene: &mut Scene, code: Code) -> Target {
    let keys = scene.keys().board().keys();
    Target::Key(keys.iter().position(|key| key.code == code).expect("the key is on the board"))
}

/// `target`의 가운데를 `held`(ms) 동안 누른다.
fn press(scene: &mut Scene, target: Target, now: u64, held: u64) -> Vec<Order> {
    let (x, y) = rect(scene, target, now).center();
    scene.down(0, x, y, now);
    scene.up(0, x, y, now + held);
    scene.take_orders()
}

fn typed(orders: &[Order]) -> String {
    let text = |order: &Order| match order {
        Order::Type(Action::Commit(text) | Action::Compose(text)) => Some(text.to_string()),
        _ => None,
    };
    orders.iter().filter_map(text).collect::<Vec<_>>().join(" ")
}

fn has(orders: &[Order], order: &Order) -> bool {
    orders.contains(order)
}

#[test]
fn secrets_and_numbers_are_typed_by_hand() {
    assert!(open(TEXT, true).choice().unwrap());
    assert!(!open(TEXT, false).choice().unwrap());
    // 비밀번호, 숫자, 전화번호를 적는 곳의 판은 기억하지 않는다.
    for input_type in [0x81, 0x2, 0x3] {
        let mut scene = open(input_type, true);
        assert_eq!(scene.choice(), None);
        assert_ne!(scene.keys().board().layer, Layer::Voice);
    }
}

#[test]
fn the_microphone_listens_when_it_is_touched() {
    let mut scene = open(TEXT, true);
    let orders = press(&mut scene, Target::Mic, 0, 80);
    assert!(has(&orders, &Order::Listen) && !has(&orders, &Order::Stop));
    // 누르고 있으면 누르는 동안만 받아쓴다. 그 사이에 막대가 바뀌어도 마찬가지다.
    let mut scene = open(TEXT, true);
    let (x, y) = rect(&scene, Target::Mic, 0).center();
    scene.down(0, x, y, 0);
    scene.set_face(LISTENING, 50);
    scene.drag(0, x + 5.0, y, 300);
    scene.up(0, x, y, 900);
    assert!(has(&scene.take_orders(), &Order::Stop));
}

#[test]
fn the_microphone_above_the_letters_listens_in_place() {
    let mut scene = open(TEXT, false);
    let board = scene.keys().board().clone();
    let (x, y) = rect(&scene, Target::Mic, 0).center();
    scene.down(0, x, y, 0);
    assert_eq!(scene.take_orders().iter().filter(|order| **order == Order::Listen).count(), 1);
    scene.set_face(LISTENING, 50);
    // 누르고 있었으면 손을 뗄 때 끝난다. 치던 자판은 그대로다.
    scene.up(0, x, y, 1000);
    assert!(has(&scene.take_orders(), &Order::Stop) && *scene.keys().board() == board);
    // 받아쓸 수 없으면 듣지 않고 이유를 보여 준다. 그 글을 누르면 앱이 열린다.
    let mut scene = open(TEXT, false);
    scene.set_face(Face::Blocked { reason: "모델", fix: true }, 0);
    assert!(!has(&press(&mut scene, Target::Mic, 0, 30), &Order::Listen));
    assert!(has(&press(&mut scene, Target::Ask, 600, 30), &Order::OpenApp(true)));
    // 화면 낭독기로 눌러도 같다. 조합하던 글자는 확정한 다음에 듣는다.
    let mut scene = open(TEXT, false);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 0, 30);
    scene.press(Target::Mic, 100);
    let orders = scene.take_orders();
    let at = |order: Order| orders.iter().position(|other| *other == order).expect("it was ordered");
    assert!(at(Order::Type(Action::Finish)) < at(Order::Listen), "{orders:?}");
}

#[test]
fn the_voice_board_opened_while_listening_gives_way_to_the_letters() {
    let listening = || {
        let mut scene = open(TEXT, false);
        scene.set_face(LISTENING, 0);
        assert!(
            press(&mut scene, Target::Expand, 1000, 30)
                .iter()
                .all(|order| !matches!(order, Order::Stop | Order::Discard))
        );
        assert_eq!((scene.keys().board().layer, scene.choice()), (Layer::Voice, Some(false)));
        scene
    };
    // 다 들으면 저절로 돌아온다.
    let mut scene = listening();
    assert!(has(&press(&mut scene, Target::Done, 2000, 30), &Order::Stop));
    scene.set_face(Face::Transcribing, 2100);
    assert_eq!(scene.keys().board().layer, Layer::Voice);
    scene.set_face(Face::Ready, 2500);
    assert_eq!(scene.keys().board().layer, Layer::Letters(Language::Hangul));
    // 자판으로 바꾸는 키를 누르면 말한 글을 넣으며 끝낸다.
    let mut scene = listening();
    let orders = press(&mut scene, Target::Board, 2000, 30);
    assert!(has(&orders, &Order::Stop) && !has(&orders, &Order::Discard), "{orders:?}");
    // 음성 판에서 시작했으면 끝난 뒤에도 그대로 있고, 듣지 않을 때는 판만 바꾼다.
    let mut scene = open(TEXT, true);
    scene.set_face(LISTENING, 0);
    scene.set_face(Face::Ready, 2000);
    assert_eq!(scene.keys().board().layer, Layer::Voice);
    assert!(!has(&press(&mut scene, Target::Board, 4000, 30), &Order::Stop));
}

#[test]
fn tapping_the_microphone_twice_only_listens() {
    // 듣는 동안의 막대는 이 자리에서 음성 판을 연다.
    let mut scene = open(TEXT, false);
    let (x, y) = rect(&scene, Target::Mic, 0).center();
    for (now, listening) in [(0, false), (150, false), (400, true), (650, false)] {
        if listening {
            scene.set_face(LISTENING, now);
        }
        scene.take_renamed(now);
        scene.down(0, x, y, now);
        scene.up(0, x, y, now + 60);
    }
    assert_eq!(scene.take_orders().iter().filter(|order| **order == Order::Listen).count(), 1);
    assert_ne!(scene.keys().board().layer, Layer::Voice);
}

#[test]
fn the_emoji_button_can_be_left_out() {
    for voice in [true, false] {
        let mut scene = open(TEXT, voice);
        scene.set_emojis(false);
        assert!(!scene.nodes(0).iter().any(|node| node.target == Target::Emojis));
        // 있던 자리를 눌러도 이모지 판이 열리지 않는다.
        let at = scene.first().x + 66.0;
        scene.down(0, at, 20.0, 0);
        scene.up(0, at, 20.0, 50);
        assert!(!scene.emojis_open());
    }
}

#[test]
fn the_microphone_is_in_the_middle_until_something_is_typed() {
    let mic = |scene: &Scene| rect(scene, Target::Mic, 0);
    let mut scene = open(TEXT, false);
    let middle = mic(&scene);
    assert_eq!((middle.center().0, middle.w), (180.0, 120.0));
    // 낱말 사이에서도 오른쪽에 그대로 있어 치는 동안 자리가 바뀌지 않는다.
    for code in [Code::Char('ㅎ'), Code::Char('ㅗ'), Code::Space, Code::Char('ㅎ')] {
        let at = key(&mut scene, code);
        press(&mut scene, at, 0, 30);
        let mic = mic(&scene);
        assert!(mic.w == 52.0 && mic.x + mic.w > 355.0, "{code:?} {mic:?}");
    }
    let end = mic(&scene);
    // 앱이 치던 글을 둔 채 입력란을 다시 열면 그대로이고, 보낸 뒤처럼 비었거나 다른 입력란이면 가운데로 돌아간다.
    let editor = || Editor::from_editor(TEXT, 0);
    let typed = Cursor { start: 2, end: 2, composed: -1 };
    scene.open(editor(), "호 ", typed, Enter::Line, false);
    assert_eq!(mic(&scene), end);
    scene.move_on();
    scene.open(editor(), "호 ", typed, Enter::Line, false);
    assert_eq!(mic(&scene), middle);
    scene.open(editor(), "", START, Enter::Line, false);
    assert_eq!(mic(&scene), middle);
}

#[test]
fn the_voice_board_and_the_letters_are_one_tap_apart() {
    let mut scene = open(TEXT, false);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 0, 30);
    // 듣기를 시작하지 않고 판만 바꾸며, 다음에 열 때도 그 판이다.
    let orders = press(&mut scene, Target::Board, 1000, 30);
    assert!(has(&orders, &Order::Type(Action::Finish)) && !has(&orders, &Order::Listen), "{orders:?}");
    assert_eq!((scene.keys().board().layer, scene.choice()), (Layer::Voice, Some(true)));
    assert!(scene.nodes(1100).iter().any(|node| node.target == Target::Board));
    // 돌아올 때는 막대가 마이크 버튼의 자리에 앉은 뒤에 버튼으로 바뀐다. 그동안 버튼은 하나만 보인다.
    press(&mut scene, Target::Board, 2000, 30);
    assert!(scene.shown.at(2100) == 1.0 && scene.wake().is_some());
    scene.tick(2600);
    let (bar, mic) = (scene.bar(2600), rect(&scene, Target::Mic, 2600).inset_by(2.5, 4.0));
    assert!(
        scene.shown.at(2600) == 0.0 && (bar.x - mic.x).abs() < 1.0 && (bar.w - mic.w).abs() < 1.0,
        "{bar:?} {mic:?}"
    );
    // 비밀번호 칸에는 음성 판이 없다.
    assert!(!open(0x81, false).nodes(0).iter().any(|node| node.target == Target::Board));
}

#[test]
fn the_keys_of_both_boards_stay_while_the_boards_change() {
    let mut scene = open(TEXT, true);
    let voice = scene.bar(1000);
    press(&mut scene, Target::Board, 1000, 30);
    // 큰 마이크 버튼이 위의 줄로 날아가 앉는다.
    let flying = scene.bar(1060);
    assert!(scene.shown.at(1060) == 1.0 && flying.w < voice.w && flying.h < voice.h, "{flying:?}");
    // 판의 키는 바로 눌리고, 보이는 것만 이어서 바뀐다.
    assert!(scene.turn.at(1040) < 0.2 && scene.moves(1040));
    let letter = key(&mut scene, Code::Char('ㅎ'));
    assert_eq!(typed(&press(&mut scene, letter, 1040, 30)), "ㅎ");
    assert_eq!((scene.turn.at(2000), scene.moves(3000)), (1.0, false));
    // 자판끼리는 더 짧게 바뀌고, 움직임을 줄이면 모두 바로 바뀐다.
    let symbols = key(&mut scene, Code::Layer(Layer::Symbols));
    press(&mut scene, symbols, 4000, 30);
    assert!(scene.turn.at(4040) < 1.0 && !scene.moves(4500));
    scene.set_still(true);
    press(&mut scene, Target::Board, 5000, 30);
    assert_eq!(scene.turn.at(5000), 1.0);
    // 되돌릴 것이 없어도 되돌리기의 자리는 늘 있다. 고리의 맨 위다.
    rect(&scene, Target::Speech, 6000);
    let (x, y) = scene.fan().spot(3).center();
    scene.down(0, x, y, 6000);
    scene.up(0, x, y, 6050);
    assert!(!has(&scene.take_orders(), &Order::Undo) && scene.refuses(Target::Undo));
    scene.set_undo(true);
    let undo = rect(&scene, Target::Undo, 8000);
    assert!((undo.center().0 - x).abs() < 0.1 && (undo.center().1 - y).abs() < 0.1, "{undo:?}");
    scene.down(0, x, y, 8000);
    scene.up(0, x, y, 8050);
    assert!(has(&scene.take_orders(), &Order::Undo));
}

#[test]
fn one_button_keeps_the_microphone_in_the_middle() {
    let strip = |scene: &Scene, now| {
        let nodes = scene.nodes(now).into_iter().filter(|node| node.rect.y < 44.0 && !node.types);
        nodes.map(|node| node.target).collect::<Vec<_>>()
    };
    let open = || {
        let mut scene = open(TEXT, false);
        scene.set_emojis(false);
        scene.set_fixable(true, false);
        scene
    };
    let mut scene = open();
    let (app, slot) = (rect(&scene, Target::Board, 0), rect(&scene, Target::Fix, 0));
    assert!((app.x - (360.0 - slot.x - slot.w)).abs() < 0.1 && app.w == slot.w);
    assert_eq!(strip(&scene, 0), [Target::Board, Target::Mic, Target::Fix]);
    // 복사한 글이 있으면 같은 자리에 붙여넣기가 나온다.
    scene.set_copied(true);
    assert_eq!(
        (strip(&scene, 0), rect(&scene, Target::Paste, 0)),
        (vec![Target::Board, Target::Mic, Target::Paste], slot)
    );
    // 거듭 눌러도 한 번만 붙여넣고, 말로 고치기나 받아쓰기를 시작하지 않는다.
    let (x, y) = slot.center();
    let mut orders = Vec::new();
    for at in [0, 200, 400] {
        scene.down(0, x, y, at);
        scene.up(0, x, y, at + 50);
        orders.extend(scene.take_orders());
    }
    assert_eq!(orders.iter().filter(|order| **order == Order::Type(Action::Paste)).count(), 1, "{orders:?}");
    assert!(!has(&orders, &Order::Listen) && !has(&orders, &Order::Fix), "{orders:?}");
    // 되돌릴 것이나 고른 글이 있으면 그것이 먼저이고, 붙여넣기는 앱 버튼의 옆으로 간다.
    for (chosen, target) in [(false, Target::Undo), (true, Target::Fix)] {
        let mut scene = open();
        scene.set_copied(true);
        scene.set_tidied(true, 0);
        scene.set_fixable(true, chosen);
        assert_eq!(strip(&scene, 1000), [Target::Board, Target::Paste, Target::Mic, target]);
        assert_eq!(rect(&scene, target, 1000), slot);
    }
    // 되돌린 뒤 1초 동안은 같은 자리를 거듭 눌러도 말로 고치기가 시작되지 않는다.
    let mut scene = open();
    scene.set_tidied(true, 0);
    let (orders, last) =
        tap_on(&mut scene, Target::Undo, 5, |scene: &mut Scene, now: u64| scene.set_tidied(false, now));
    assert!(!has(&orders, &Order::Fix), "{orders:?}");
    scene.tick(last + 1100);
    assert_eq!(strip(&scene, last + 1100), [Target::Board, Target::Mic, Target::Fix]);
}

#[test]
fn a_refused_button_goes_dark_and_shakes_without_words() {
    let mut scene = open(TEXT, false);
    scene.set_fixable(true, false);
    press(&mut scene, Target::Fix, 0, 30);
    scene.refuse(Target::Fix, 100);
    assert!(!scene.nodes(100).iter().any(|node| node.target == Target::Ask) && scene.notice_shown().is_none());
    assert_ne!(scene.keys().board().layer, Layer::Voice);
    // 양쪽으로 흔들리고, 흔들림이 멈춘 뒤에도 어둡다가 밝아진다.
    let aside: Vec<_> = (100..460).step_by(10).map(|at| scene.refusal(Target::Fix, at).1).collect();
    assert!(aside.iter().any(|&x| x > 2.0) && aside.iter().any(|&x| x < -2.0), "{aside:?}");
    assert_eq!(scene.refusal(Target::Fix, 500), (1.0, 0.0));
    assert_eq!((scene.refusal(Target::Mic, 200), scene.wake()), ((0.0, 0.0), Some(1100)));
    scene.tick(1100);
    assert_eq!((scene.refusal(Target::Fix, 3000).0, scene.wake(), scene.moves(3000)), (0.0, None, false));
    // 움직임을 줄이면 흔들지 않는다.
    scene.set_still(true);
    scene.refuse(Target::Fix, 4000);
    assert_eq!(scene.refusal(Target::Fix, 4030), (1.0, 0.0));
    // 붙여넣지 못했으면 버튼을 잠시 더 두고 알린 뒤 치운다. 그 자리에 다른 버튼이 바로 나오지 않는다.
    let mut scene = open(TEXT, false);
    scene.set_fixable(true, false);
    scene.set_copied(true);
    press(&mut scene, Target::Paste, 0, 30);
    scene.refuse(Target::Paste, 40);
    assert!(!scene.nodes(500).iter().any(|node| node.target == Target::Fix));
}

#[test]
fn the_microphone_is_struck_out_where_it_cannot_listen() {
    let mut scene = open(0x81, false);
    scene.wait_again(0);
    assert!(scene.moves(50) && scene.muted.at(3000) == 1.0);
    let orders = press(&mut scene, Target::Mic, 3000, 30);
    assert!(!has(&orders, &Order::Listen) && has(&orders, &Order::Feel(Haptic::Threshold)), "{orders:?}");
    assert_ne!(scene.keys().board().layer, Layer::Voice);
    assert!(scene.refuses(Target::Mic));
    // 다른 칸으로 옮기면 돌아온다.
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, false);
    scene.wait_again(4000);
    assert_eq!(scene.muted.at(6000), 0.0);
    // 앱에서 받아쓰는 중이면 기다리면 되므로 흔들기만 하고, 해결할 것이 있으면 까닭을 보여 준다.
    for fix in [false, true] {
        let mut scene = open(TEXT, false);
        scene.set_face(Face::Blocked { reason: "까닭", fix }, 0);
        assert_eq!(scene.muted.at(3000), 1.0);
        assert!(!has(&press(&mut scene, Target::Mic, 3000, 30), &Order::Listen));
        assert_eq!(scene.is_asking(), fix);
    }
}

#[test]
fn the_fix_button_does_not_flash_before_the_microphone_listens() {
    let mut scene = open(TEXT, false);
    scene.set_fixable(true, false);
    let (x, y) = rect(&scene, Target::Mic, 0).center();
    scene.down(0, x, y, 0);
    let fix = |scene: &Scene, now| scene.nodes(now).iter().any(|node| node.target == Target::Fix);
    assert!(!fix(&scene, 10));
    // 앱이 듣지 못하면 다시 나온다.
    scene.tick(600);
    assert!(fix(&scene, 600));
}

#[test]
fn the_voice_bar_comes_out_of_the_microphone() {
    // 음성 판의 막대는 이 버튼이 있던 자리에서 나온다.
    let mut scene = open(TEXT, false);
    let pill = rect(&scene, Target::Mic, 0).inset_by(2.5, 4.0);
    let (x, y) = pill.center();
    scene.down(0, x, y, 100);
    let bar = scene.bar(100);
    assert!((bar.x - pill.x).abs() < 1.0 && (bar.w - pill.w).abs() < 1.0, "{bar:?} {pill:?}");
}

type Change = Box<dyn Fn(&mut Scene)>;

#[test]
fn the_microphone_never_covers_the_rest_of_the_strip() {
    // 글, 비밀번호, 이메일, 주소, 여러 줄.
    for input_type in [TEXT, 0x81, 0x21, 0x11, 0x2_0001] {
        for (width, font) in [(320.0, 1.0), (360.0, 1.0), (360.0, 2.0), (412.0, 1.3), (780.0, 1.0)] {
            let mut scene = open(input_type, false);
            scene.resize(Shape { width, font, ..SHAPE });
            let home = rect(&scene, Target::Mic, 0);
            assert!((home.center().0 - width / 2.0).abs() < 0.1 && home.w == 120.0 && home.y == 0.0);
            let mut steps: Vec<Change> = vec![
                Box::new(|scene| scene.set_copied(true)),
                Box::new(|scene| scene.set_fixable(true, true)),
                Box::new(|scene| scene.set_copied(false)),
            ];
            if input_type == TEXT {
                steps.push(Box::new(|scene| {
                    for c in "ㅎㅗㅣㅇㅡㅣ".chars() {
                        let letter = key(scene, Code::Char(c));
                        press(scene, letter, 0, 30);
                    }
                }));
            }
            steps.push(Box::new(|scene| scene.notify("알림".to_owned(), 0)));
            for layer in [Code::Layer(Layer::Symbols), Code::Layer(Layer::More), Code::Letters] {
                steps.push(Box::new(move |scene| {
                    let next = key(scene, layer);
                    press(scene, next, 0, 30);
                }));
            }
            for step in steps {
                step(&mut scene);
                let mic = rect(&scene, Target::Mic, 0);
                assert!(
                    mic == home || mic.x + mic.w >= width.min(640.0) - 4.0,
                    "{input_type:#x} {width} {font}: {mic:?}"
                );
                // 같은 줄의 다른 것과 겹치지 않고, 왼쪽부터 읽는다.
                let row: Vec<_> = scene.nodes(0).into_iter().filter(|node| node.rect.y < 44.0 && !node.types).collect();
                let mut end = 0.0;
                for node in &row {
                    assert!(node.rect.x >= end - 0.1 && node.rect.w >= 40.0, "{width} {font}: {node:?} {end}");
                    end = node.rect.x + node.rect.w;
                }
            }
        }
    }
    // 숫자판과 이모지 판에는 없다. 천지인에는 판에 키가 있어 위의 줄에는 두지 않고, 기호 판에는 둔다.
    let shown = |scene: &Scene| scene.nodes(0).iter().any(|node| node.target == Target::Mic);
    assert!(!shown(&open(0x2, false)));
    let mut scene = open(TEXT, false);
    press(&mut scene, Target::Emojis, 0, 30);
    assert!(!shown(&scene));
    let mut scene = open(TEXT, false);
    scene.set_cheonjiin(true, 0);
    assert!(!shown(&scene));
    key(&mut scene, Code::Voice);
    let symbols = key(&mut scene, Code::Layer(Layer::Symbols));
    press(&mut scene, symbols, 0, 30);
    assert!(shown(&scene));
}

#[test]
fn the_bar_grows_from_the_microphone() {
    let mut scene = open(TEXT, false);
    let home = rect(&scene, Target::Mic, 0);
    let inside = |bar: Rect| bar.x >= home.x && bar.x + bar.w <= home.x + home.w && bar.y >= 0.0 && bar.h <= home.h;
    assert!(inside(scene.bar(0)), "{:?}", scene.bar(0));
    // 듣는 동안 글자 판을 열면 막대가 위의 줄에 앉고, 끝나면 버튼으로 돌아온다.
    scene.set_face(LISTENING, 1000);
    // 양옆에는 버리기와 완료가 앱 버튼과 고치기 버튼의 자리에 있다.
    let (bar, app) = (scene.bar(3000), scene.first());
    let [discard, done] = [Target::Discard, Target::Done].map(|target| rect(&scene, target, 3000));
    assert!(discard == app && bar.x == app.x + app.w && (bar.x + bar.w - done.x).abs() < 0.1, "{bar:?} {done:?}");
    assert!((bar.center().0 - SHAPE.width / 2.0).abs() < 0.1);
    assert!(!scene.nodes(3000).iter().any(|node| node.target == Target::Mic));
    scene.set_face(Face::Ready, 4000);
    assert!(inside(scene.bar(6000)), "{:?}", scene.bar(6000));
    assert_eq!(rect(&scene, Target::Mic, 6000), home);
}

#[test]
fn each_kind_of_key_feels_different() {
    let mut scene = open(TEXT, false);
    for (code, tap) in [
        (Code::Char('ㅎ'), Tap::Letter),
        (Code::Space, Tap::Function),
        (Code::Enter, Tap::Function),
        (Code::Shift, Tap::Function),
        (Code::Delete, Tap::Delete),
    ] {
        let target = key(&mut scene, code);
        let orders = press(&mut scene, target, 0, 30);
        assert_eq!(orders.iter().filter(|order| matches!(order, Order::Tap(_))).count(), 1, "{code:?}");
        assert!(has(&orders, &Order::Tap(tap)), "{code:?}: {orders:?}");
        // 화면 낭독기로 눌러도 같다.
        scene.press(target, 100);
        assert!(has(&scene.take_orders(), &Order::Tap(tap)), "{code:?}");
    }
}

#[test]
fn holding_delete_keeps_the_phone_buzzing() {
    // 지우기를 누르고 `until`까지 기다리는 동안 울린 시각.
    let hold = |text: &str, until: u64| {
        let mut scene = open(TEXT, false);
        let at = text.encode_utf16().count() as i32;
        let cursor = Cursor { start: at, end: at, composed: -1 };
        scene.open(Editor::from_editor(TEXT, 0), text, cursor, Enter::Line, false);
        let target = key(&mut scene, Code::Delete);
        let (x, y) = rect(&scene, target, 0).center();
        let mut buzzes = Vec::new();
        scene.down(0, x, y, 1000);
        let mut now = 1000;
        loop {
            let count = scene.take_orders().iter().filter(|order| **order == Order::Tap(Tap::Delete)).count();
            assert!(count <= 1);
            buzzes.extend((count > 0).then_some(now));
            match scene.wake().filter(|at| *at <= until) {
                Some(at) => {
                    now = at;
                    scene.tick(now);
                }
                None => break,
            }
        }
        scene.up(0, x, y, until);
        scene.take_orders();
        scene.tick(until + 1000);
        assert!(!has(&scene.take_orders(), &Order::Tap(Tap::Delete)), "손을 떼면 멈춘다");
        buzzes
    };
    let buzzes = hold(&"가나다라 ".repeat(12), 4000);
    let gaps: Vec<u64> = buzzes.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(gaps.len() > 12 && gaps[1..].iter().all(|gap| (80..=200).contains(gap)), "{gaps:?}");
    assert!(gaps[1..10].iter().all(|gap| *gap == 80), "{gaps:?}");
    // 더 지울 글이 없으면 울리지 않는다.
    let buzzes = hold("가나다", 4000);
    assert!(*buzzes.last().unwrap() < 1700, "{buzzes:?}");
}

#[test]
fn the_symbol_boards_have_no_emoji_key() {
    let mut scene = open(TEXT, false);
    for layer in [Layer::Symbols, Layer::More, Layer::Emoji] {
        scene.keys().show(layer);
        assert!(scene.keys().board().find(Code::Layer(Layer::Emoji)).is_none(), "{layer:?}");
        assert!(scene.nodes(0).iter().any(|node| node.target == Target::Emojis), "{layer:?}");
    }
}

#[test]
fn the_hangul_board_changes_while_the_keyboard_is_open() {
    let mut scene = open(TEXT, false);
    let height = scene.height();
    scene.set_cheonjiin(true, 0);
    let target = key(&mut scene, Code::Stroke('ㄱ'));
    assert!(has(&press(&mut scene, target, 1000, 30), &Order::Tap(Tap::Letter)));
    assert_eq!(scene.height(), height);
    // 숫자 화면에 다녀와도 천지인이고, 판에 있는 마이크 키를 눌러도 천지인이다.
    let voice = key(&mut scene, Code::Voice);
    press(&mut scene, voice, 1500, 30);
    key(&mut scene, Code::Stroke('ㄱ'));
    let away = key(&mut scene, Code::Layer(Layer::Symbols));
    press(&mut scene, away, 2000, 30);
    let back = key(&mut scene, Code::Letters);
    press(&mut scene, back, 3000, 30);
    key(&mut scene, Code::Stroke('ㄱ'));
    scene.set_cheonjiin(false, 4000);
    key(&mut scene, Code::Char('ㄱ'));
}

#[test]
fn a_large_screen_keeps_the_board_narrow_and_low() {
    let sizes = [(824.0, 1318.0), (1318.0, 824.0), (650.0, 824.0), (960.0, 600.0), (600.0, 960.0)];
    for ((width, screen), dp) in sizes.into_iter().flat_map(|size| [1.0, 2.125].map(|dp| (size, dp))) {
        let mut scene = open(TEXT, true);
        let insets = [0.0, 0.0, 24.0 * dp];
        scene.resize(Shape { width: width * dp, insets, dp, font: 1.0, screen: screen * dp });
        scene.set_number_row(true);
        scene.set_fixable(true, true);
        assert!(scene.height() <= 0.4 * screen * dp + 1.0, "{width} x {screen}: {}", scene.height());
        let nodes = scene.nodes(0);
        let (left, right) = nodes.iter().fold((f32::MAX, 0.0_f32), |(left, right), node| {
            (left.min(node.rect.x), right.max(node.rect.x + node.rect.w))
        });
        assert!(right - left <= 640.0 * dp + 0.1 && (left + right - width * dp).abs() < 0.1, "{left} {right}");
        // 고치기 버튼은 마이크 버튼의 둘레에 있다.
        let (fix, mic) = (rect(&scene, Target::Fix, 0), rect(&scene, Target::Mic, 0));
        assert!(fix.x < mic.x && fix.x + fix.w > mic.x - 24.0 * dp && fix.w >= 30.0 * dp, "{fix:?} {mic:?}");
        for node in nodes.iter().filter(|node| node.types) {
            assert!(node.rect.h >= 32.0 * dp, "{width} x {screen}: {node:?}");
        }
    }
}

#[test]
fn cheonjiin_is_narrower_only_on_a_large_screen() {
    let sizes = [
        (360.0, 780.0, 354.0),
        (412.0, 915.0, 406.0),
        (448.0, 997.0, 442.0),
        (915.0, 412.0, 640.0),
        (824.0, 1318.0, 464.0),
        (1318.0, 824.0, 464.0),
    ];
    for (width, screen, expected) in sizes {
        let mut scene = open(TEXT, false);
        scene.resize(Shape { width, insets: [0.0; 3], dp: 1.0, font: 1.0, screen });
        let qwerty = scene.board();
        scene.set_cheonjiin(true, 0);
        let board = scene.board();
        assert!((board.w - expected).abs() < 0.1, "{width} x {screen}: {board:?}");
        assert_eq!((board.y, board.h, board.center()), (qwerty.y, qwerty.h, qwerty.center()));
        if expected == 464.0 {
            // 가장 좁은 키도 누르기 쉬운 폭이다.
            let nodes = scene.nodes(0);
            let keys = nodes.iter().filter(|node| node.types && node.rect.y > 44.0 + 46.0);
            assert!(keys.map(|node| node.rect.w).fold(f32::MAX, f32::min) >= 43.5);
        }
    }
}

/// `line`을 복사한 것이 무엇인지 보여 준다.
fn preview(line: &str) -> Option<Preview> {
    Preview::of(line)
}

#[test]
fn what_was_copied_is_shown_before_it_is_pasted() {
    let line = "회의는 3시에 본관 2층에서 하고, 자료는 메일로 보낼게요";
    let find = |scene: &Scene, target: Target| scene.nodes(0).into_iter().find(|node| node.target == target);
    // 좁은 휴대폰에서 넓은 태블릿까지 왼쪽의 버튼과 마이크 버튼의 사이에 놓인다.
    for (width, font) in [(280.0, 1.0), (320.0, 1.3), (360.0, 1.0), (430.0, 1.0), (824.0, 1.0), (1400.0, 1.3)] {
        for undo in [false, true] {
            let mut scene = open(TEXT, false);
            scene.resize(Shape { width, font, screen: 1400.0, ..SHAPE });
            scene.set_copied(true);
            scene.set_tidied(undo, 0);
            scene.set_preview(preview(line));
            let what = format!("{width} {font} {undo}");
            let node = find(&scene, Target::Paste).expect(&what);
            assert_eq!(node.label, format!("붙여넣기, {line}"));
            let (pill, mic) = (node.rect, rect(&scene, Target::Mic, 0));
            let left = rect(&scene, Target::Board, 0);
            assert!(mic.w >= 44.0 && pill.x >= left.x + left.w && pill.x + pill.w <= mic.x, "{what}: {pill:?} {mic:?}");
            assert!(undo || pill.w >= (width - 120.0 - 52.0).min(400.0), "{what}: {pill:?}");
            if undo {
                let undo = rect(&scene, Target::Undo, 0);
                assert!(pill.x + pill.w <= undo.x && undo.x + undo.w <= mic.x + 0.1, "{what}: {pill:?} {undo:?}");
            }
        }
    }
    // 글을 치기 시작하면 사라지고 마이크 버튼은 그 자리에 있다.
    let mut scene = open(TEXT, false);
    let centered = rect(&scene, Target::Mic, 0);
    scene.set_copied(true);
    scene.set_preview(preview(line));
    let mic = rect(&scene, Target::Mic, 0);
    assert_ne!(mic, centered);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 0, 30);
    assert!(find(&scene, Target::Paste).is_none_or(|node| node.label == "붙여넣기"));
    assert_eq!(rect(&scene, Target::Mic, 0), mic);
    // 민감한 것은 내용을 알리지 않는다.
    let mut scene = open(TEXT, false);
    scene.set_copied(true);
    scene.set_preview(Some(Preview::Hidden));
    assert_eq!(find(&scene, Target::Paste).unwrap().label, "붙여넣기, 가려진 내용");
    // 누르면 한 번 붙여넣고, 다시 보여 줄 것이 없으면 마이크 버튼이 가운데로 돌아온다.
    assert!(has(&press(&mut scene, Target::Paste, 0, 30), &Order::Type(Action::Paste)));
    scene.set_preview(None);
    scene.tick(1100);
    assert_eq!(find(&scene, Target::Paste).unwrap().label, "붙여넣기");
    assert_eq!(rect(&scene, Target::Mic, 1100), centered);
}

/// 손이 정해지면 글이 나오고 사라져도 버튼은 그대로다. 그 손 쪽 끝에서부터 음성 키보드, 마이크, 이모지가 있고, 글이 반대쪽에 있다.
#[test]
fn the_buttons_stay_at_the_hand_while_words_come_and_go() {
    type Act = fn(&mut Scene);
    let acts: [(&str, Act); 12] = [
        ("낱말을 침", |scene| {
            let letter = key(scene, Code::Char('ㅎ'));
            press(scene, letter, 1000, 30);
        }),
        ("복사한 글", |scene| {
            scene.set_copied(true);
            scene.set_preview(preview("내일 10시에 만나요"));
        }),
        ("복사한 글을 접음", |scene| scene.set_preview(None)),
        ("알림", |scene| scene.notify("고칠 글이 없습니다".to_owned(), 1000)),
        ("알림을 치움", |scene| scene.clear_notice()),
        ("자동 완성 제안", |scene| scene.set_offers(true)),
        ("자동 완성 제안 없음", |scene| scene.set_offers(false)),
        ("정리함", |scene| scene.set_tidied(true, 1000)),
        ("다른 입력란", |scene| scene.move_on()),
        ("바꿀 말", |scene| scene.set_hint(hint("쿠버네티스", "Kubernetes"))),
        ("바꿀 말과 되돌리기", |scene| scene.set_tidied(true, 1000)),
        ("바꿀 말 없음", |scene| scene.set_hint(None)),
    ];
    for (width, emojis, grip) in [320.0, 360.0, 412.0, 780.0].into_iter().flat_map(|width| {
        [(true, Grip::Left), (true, Grip::Right), (false, Grip::Left), (false, Grip::Right)].map(|(e, g)| (width, e, g))
    }) {
        let mut scene = open(TEXT, false);
        scene.resize(Shape { width, ..SHAPE });
        scene.set_emojis(emojis);
        scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
        scene.set_fixable(true, false);
        let kept = [Target::Board, Target::Mic, Target::Emojis];
        let places = |scene: &Scene| {
            let nodes = scene.nodes(1000);
            kept.map(|target| nodes.iter().find(|node| node.target == target).map(|node| node.rect))
        };
        let (first, strip) = (places(&scene), scene.strip());
        // 끝에서부터 빈틈없이 붙어 있다.
        let mut from = 0.0;
        for place in first.into_iter().flatten() {
            let edge = if grip == Grip::Left { place.x - strip.x } else { strip.x + strip.w - place.x - place.w };
            assert!((edge - from).abs() < 0.1, "{width} {grip:?}: {first:?}");
            from += place.w;
        }
        for (name, act) in acts {
            act(&mut scene);
            assert_eq!(places(&scene), first, "{width} 이모지={emojis} {grip:?} {name}");
            // 버튼끼리, 그리고 글과 겹치지 않는다.
            let row: Vec<_> = scene.nodes(1000).into_iter().filter(|node| node.rect.y < 1.0).collect();
            for pair in row.windows(2) {
                let [one, two] = pair else { unreachable!() };
                assert!(one.rect.x + one.rect.w <= two.rect.x + 0.1, "{width} {grip:?} {name}: {one:?} {two:?}");
            }
            let inside =
                |node: &Node| node.rect.x >= strip.x - 0.1 && node.rect.x + node.rect.w <= strip.x + strip.w + 0.1;
            assert!(row.iter().all(inside), "{width} {grip:?} {name}");
        }
    }
}

/// 듣는 동안에는 시작한 자리를 다시 누르면 끝나고, 버리기는 그 안쪽에 있다. 판에 마이크 키가 있는 천지인에서도 겹치지 않는다.
#[test]
fn listening_ends_where_it_was_started() {
    for (grip, cheonjiin) in [Grip::Left, Grip::Right].into_iter().flat_map(|g| [(g, false), (g, true)]) {
        let mut scene = open(TEXT, false);
        scene.set_cheonjiin(cheonjiin, 0);
        scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
        let mic = scene.mic_button().center();
        scene.set_face(Face::Listening { since: 1000, unheard: None }, 1000);
        let mut ends = [Target::Discard, Target::Done, Target::Expand].map(|target| rect(&scene, target, 3000));
        let mut wanted = vec![(ends[1].center(), true), (ends[0].center(), false)];
        if !cheonjiin {
            wanted.push((mic, true));
        }
        // 버리기와 완료의 그림은 버튼 하나의 폭이고, 나머지는 줄의 끝까지 파형이다.
        let (strip, mark, wave) = (scene.strip(), scene.done_mark(), scene.wave_of(scene.strip_side()));
        assert!(mark.w == 44.0 && ends[0].w == 44.0 && (strip.w - wave.w - 88.0).abs() < 3.0, "{mark:?} {wave:?}");
        for ((x, y), done) in wanted {
            scene.down(0, x, y, 3000);
            scene.up(0, x, y, 3030);
            let orders = scene.take_orders();
            assert_eq!(
                (has(&orders, &Order::Stop), has(&orders, &Order::Discard)),
                (done, !done),
                "{grip:?} {cheonjiin} {x}"
            );
        }
        if grip == Grip::Right {
            ends.reverse();
        }
        assert!(ends.windows(2).all(|pair| pair[0].x + pair[0].w <= pair[1].x + 0.1), "{grip:?} {cheonjiin}: {ends:?}");
    }
}

/// 음성 키보드 버튼을 거듭 누르면, 떠 있는 고리의 마이크가 같은 자리에 와도 듣기가 시작되지 않는다. 다른 자리는 바로 눌린다.
#[test]
fn a_double_tap_on_the_voice_button_does_not_listen() {
    for grip in [Grip::Left, Grip::Right] {
        let mut scene = open(TEXT, false);
        scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
        let (x, y) = rect(&scene, Target::Board, 1000).center();
        // 화면에서 같은 자리는 키보드의 아래 끝에서 재야 한다.
        let up = scene.height() - y;
        let tap = |scene: &mut Scene, now: u64| {
            // 고리가 제자리로 가는 동안 프레임마다 그린다.
            (now - 180..=now).step_by(15).for_each(|at| scene.sway(at));
            let y = scene.height() - up;
            scene.down(0, x, y, now);
            scene.up(0, x, y, now + 40);
            has(&scene.take_orders(), &Order::Listen)
        };
        assert!(!tap(&mut scene, 1000) && scene.voice());
        assert!(!tap(&mut scene, 1200), "{grip:?}");
        // 그 자리는 정말 마이크다. 자리가 잡힌 뒤에는 눌린다.
        assert!(tap(&mut scene, 1600), "{grip:?}");
        // 판을 연 뒤 마이크의 가운데를 누르면 바로 듣는다. 자판으로 돌아와 마이크를 눌러도 그렇다.
        let mut scene = open(TEXT, false);
        scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
        press(&mut scene, Target::Board, 1000, 30);
        press(&mut scene, Target::Board, 1700, 30);
        assert!(!scene.voice() && has(&press(&mut scene, Target::Mic, 1800, 30), &Order::Listen), "{grip:?}");
        let mut scene = open(TEXT, false);
        scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
        press(&mut scene, Target::Board, 1000, 30);
        assert!(has(&press(&mut scene, Target::Mic, 1150, 30), &Order::Listen), "{grip:?}");
    }
}

/// 이모지 판을 연 자리를 다시 누르면 닫힌다.
#[test]
fn the_emojis_close_where_they_were_opened() {
    for (grip, cheonjiin) in [Grip::Off, Grip::Left, Grip::Right].into_iter().flat_map(|g| [(g, false), (g, true)]) {
        let mut scene = open(TEXT, false);
        scene.set_cheonjiin(cheonjiin, 0);
        scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
        let (layer, (x, y)) = (scene.keys().board().layer, rect(&scene, Target::Emojis, 1000).center());
        for (at, open) in [(1000, true), (3000, false)] {
            scene.down(0, x, y, at);
            scene.up(0, x, y, at + 30);
            assert_eq!(scene.emojis_open(), open, "{grip:?} 천지인={cheonjiin}");
        }
        assert_eq!(scene.keys().board().layer, layer);
    }
}

#[test]
fn the_row_makes_way_for_what_was_copied() {
    let paint = |scene: &Scene, at: u64| scene.draw(&mut Texts::default(), at);
    let seen = |scene: &Scene, at: u64| {
        paint(scene, at);
        scene.mic_drawn(at).center().0
    };
    let mut scene = open(TEXT, false);
    paint(&scene, 0);
    paint(&scene, 2000);
    let home = scene.mic_drawn(2000);
    scene.set_copied(true);
    scene.set_preview(preview("내일 10시에 만나요"));
    let [mic, first, pill] = [Target::Mic, Target::Board, Target::Paste].map(|target| rect(&scene, target, 2000));
    assert!([first, pill, mic].windows(2).all(|pair| pair[0].x + pair[0].w <= pair[1].x), "{first:?} {pill:?} {mic:?}");
    // 뚝 옮기지 않고, 줄을 가로지르지 않고 간다.
    paint(&scene, 2000);
    let path: Vec<_> = (2000..3000).step_by(16).map(|at| seen(&scene, at)).collect();
    assert!((path[0] - home.center().0).abs() < 1.0 && scene.moves(2050), "{path:?}");
    let (from, to) = (path[0], mic.center().0);
    assert!((path.last().unwrap() - to).abs() < 0.5, "{path:?}");
    let (low, high) = (from.min(to) - 6.0, from.max(to) + 6.0);
    assert!(path.iter().all(|x| (low..high).contains(x)), "{path:?}");
    assert!(!scene.moves(4000));
    // 치기 시작해도 버튼이 자리를 바꾸지 않는다.
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 4000, 30);
    assert_eq!([rect(&scene, Target::Mic, 4100), rect(&scene, Target::Board, 4100)], [mic, first]);
    // 보내고 나면 왔던 길로 돌아간다.
    paint(&scene, 6000);
    scene.move_on();
    scene.set_copied(false);
    scene.keys().sync("");
    scene.set_preview(None);
    paint(&scene, 6000);
    let back: Vec<_> = (6000..7000).step_by(16).map(|at| seen(&scene, at)).collect();
    assert!((back[0] - to).abs() < 1.0 && (back.last().unwrap() - from).abs() < 0.5, "{back:?}");
    assert!(back.iter().all(|x| (low..high).contains(x)), "{back:?}");
    // 붙여넣으면 앱이 입력란을 다시 연다. 움직이던 것이 끊기지 않는다.
    let mut scene = open(TEXT, false);
    paint(&scene, 0);
    scene.set_copied(true);
    scene.set_preview(preview("내일 10시에 만나요"));
    paint(&scene, 0);
    paint(&scene, 2000);
    scene.set_preview(None);
    paint(&scene, 2000);
    let editor = Editor::from_editor(TEXT, 0);
    scene.open(editor, "내일 10시에 만나요", Cursor { start: 11, end: 11, composed: -1 }, Enter::Line, false);
    paint(&scene, 2050);
    assert!(scene.moves(2060) && (200.0..325.0).contains(&scene.mic_drawn(2060).center().0));
    // 키보드를 열 때부터 있던 것은 키보드와 함께 나온다.
    let mut scene = open(TEXT, false);
    scene.set_copied(true);
    scene.set_preview(preview("내일 10시에 만나요"));
    let mic = rect(&scene, Target::Mic, 0);
    assert_eq!(scene.mic_drawn(0), mic);
    paint(&scene, 0);
    assert!(!scene.moves(10));
}

#[test]
fn on_a_split_board_it_sits_between_the_two_microphones() {
    // 펼친 휴대폰, 8.8인치와 12.4인치 태블릿의 세로와 가로.
    for (width, screen) in [(673.0, 841.0), (640.0, 1024.0), (824.0, 1318.0), (1318.0, 824.0)] {
        for (emojis, grip) in [(false, Grip::Auto), (true, Grip::Auto), (false, Grip::Left)] {
            let mut scene = open(TEXT, false);
            scene.set_emojis(emojis);
            scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
            scene.set_split([true; 2]);
            scene.resize(Shape { width, screen, ..SHAPE });
            let mics = |scene: &Scene| (scene.mic_twin().unwrap(), scene.mic_button());
            let before = mics(&scene);
            scene.draw(&mut Texts::default(), 0);
            scene.set_copied(true);
            scene.set_preview(preview("회의는 3시에 본관 2층에서 하고, 자료는 메일로 보낼게요"));
            let pill = rect(&scene, Target::Paste, 0);
            let (one, other) = mics(&scene);
            // 두 마이크 버튼은 그대로 있고 알약은 그 가운데에 있다.
            assert_eq!((one, other), before, "{width} {emojis} {grip:?}");
            assert_eq!(scene.mic_drawn(30), other, "{width} {emojis} {grip:?}");
            let middle = (one.x + other.x + other.w) / 2.0;
            assert!((pill.center().0 - middle).abs() < 1.0 && pill.w >= 340.0, "{width} {emojis} {grip:?}: {pill:?}");
            for node in scene.nodes(0).iter().filter(|node| node.rect.y < 10.0 && node.target != Target::Paste) {
                let Rect { x, w, .. } = node.rect;
                assert!(x + w <= pill.x || x >= pill.x + pill.w, "{width} {emojis} {grip:?}: {node:?} {pill:?}");
            }
        }
    }
}

#[test]
fn offers_of_the_autofill_service_come_first() {
    let shown = |scene: &Scene, target: Target| scene.nodes(0).iter().any(|node| node.target == target);
    // 비밀번호와 숫자를 적는 칸에서도 나온다. 버튼과 겹치지 않는다.
    for kind in [TEXT, 0x81, 0x2, 0x21] {
        for (width, font) in [(280.0, 1.0), (360.0, 1.3), (1400.0, 1.0)] {
            let mut scene = open(kind, false);
            scene.resize(Shape { width, font, screen: 1400.0, ..SHAPE });
            scene.set_copied(true);
            scene.set_preview(preview("내일 10시에 만나요"));
            assert_eq!(scene.offer_area(0), None);
            scene.set_offers(true);
            let area = scene.offer_area(0).unwrap();
            // 여섯 자리 번호가 들어간다.
            assert!(area.w >= 120.0 && area.x >= 0.0 && area.x + area.w <= width, "{kind:#x} {width}: {area:?}");
            assert!(!shown(&scene, Target::Paste));
            for node in scene.nodes(0).iter().filter(|node| node.rect.y < 10.0) {
                let Rect { x, w, .. } = node.rect;
                assert!(x + w <= area.x + 0.1 || x >= area.x + area.w - 0.1, "{kind:#x} {width}: {node:?} {area:?}");
            }
            scene.set_offers(false);
            assert!(scene.offer_area(0).is_none() && shown(&scene, Target::Paste));
        }
    }
    // 나눈 판에서는 두 마이크 버튼의 가운데에 놓이고 마이크 버튼은 그대로 있다.
    for (width, screen) in [(673.0, 841.0), (640.0, 1024.0), (1318.0, 824.0)] {
        let mut scene = open(TEXT, false);
        scene.set_split([true; 2]);
        scene.resize(Shape { width, screen, ..SHAPE });
        let mics = |scene: &Scene| (scene.mic_twin().unwrap(), scene.mic_button());
        let (one, other) = mics(&scene);
        scene.set_offers(true);
        let area = scene.offer_area(0).unwrap();
        assert!((area.center().0 - (one.x + other.x + other.w) / 2.0).abs() < 1.0, "{width}: {area:?}");
        assert_eq!(mics(&scene), (one, other));
    }
    // 글을 치기 시작하면 낱말의 제안에 자리를 내준다.
    let mut scene = open(TEXT, false);
    scene.set_offers(true);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 0, 30);
    assert_eq!(scene.offer_area(100), None);
    // 음성 판에서는 고리의 바깥에 놓이고 키보드가 누른 것을 받는다.
    let mut scene = open(TEXT, true);
    scene.set_offers(true);
    let area = scene.offer_area(0).unwrap();
    assert!(scene.footprint(0).unwrap().contains(&area));
    scene.set_face(LISTENING, 100);
    assert_eq!(scene.offer_area(200), None);
}

#[test]
fn what_was_copied_floats_beside_the_ring() {
    for grip in [Grip::Off, Grip::Left, Grip::Right] {
        let mut scene = open(TEXT, true);
        scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
        // 고리가 옆면으로 가기 시작한다.
        scene.nodes(0);
        scene.set_copied(true);
        let small = rect(&scene, Target::Paste, 5000);
        scene.set_preview(preview("내일 10시에 만나요"));
        let pill = rect(&scene, Target::Paste, 5000);
        assert!(pill.w > 4.0 * small.w && pill.x >= 0.0 && pill.x + pill.w <= 360.0, "{grip:?}: {pill:?}");
        // 고리의 버튼을 가리지 않는다.
        for node in scene.nodes(5000).iter().filter(|node| node.target != Target::Paste) {
            let (x, y) = node.rect.center();
            assert!(!pill.contains(x, y), "{grip:?}: {node:?}");
        }
        // 뒤의 앱 대신 키보드가 누른 것을 받는다.
        assert!(scene.footprint(5000).unwrap().contains(&pill), "{grip:?}");
        assert!(has(&press(&mut scene, Target::Paste, 5000, 30), &Order::Type(Action::Paste)), "{grip:?}");
    }
}

fn hint(from: &str, to: &str) -> Option<(String, String)> {
    Some((from.to_owned(), to.to_owned()))
}

#[test]
fn a_word_to_swap_is_shown_without_moving_the_ring() {
    let find =
        |scene: &Scene, target: Target, now: u64| scene.nodes(now).into_iter().find(|node| node.target == target);
    for (grip, copied) in
        [Grip::Off, Grip::Left, Grip::Right].into_iter().flat_map(|grip| [(grip, false), (grip, true)])
    {
        let what = format!("{grip:?} {copied}");
        let mut scene = open(TEXT, true);
        scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
        scene.nodes(0);
        scene.set_copied(copied);
        if copied {
            scene.set_preview(preview("내일 10시에 만나요"));
        }
        let ring = |scene: &Scene| {
            let fixed = |node: &Node| !matches!(node.target, Target::Paste | Target::Hint);
            scene.nodes(5000).into_iter().filter(fixed).map(|node| (node.target, node.rect)).collect::<Vec<_>>()
        };
        let before = ring(&scene);
        scene.set_hint(hint("김민수", "김민서"));
        assert_eq!(ring(&scene), before, "{what}");
        let node = find(&scene, Target::Hint, 5000).expect(&what);
        assert_eq!(node.label, "바꾸기, 김민수, 김민서");
        let pill = node.rect;
        assert!(pill.h >= 40.0 && pill.x >= 0.0 && pill.x + pill.w <= 360.0, "{what}: {pill:?}");
        assert!(scene.footprint(5000).unwrap().iter().any(|area| area.union(pill) == *area), "{what}");
        // 붙여넣기는 겹치지 않는 작은 버튼이 되거나, 자리가 없으면 잠시 없다.
        if let Some(paste) = find(&scene, Target::Paste, 5000) {
            assert!(copied && paste.label == "붙여넣기" && paste.rect.y >= pill.y + pill.h, "{what}: {paste:?}");
        }
        assert_eq!(find(&scene, Target::Paste, 5000).is_some(), copied && grip == Grip::Off, "{what}");
        let orders = press(&mut scene, Target::Hint, 5000, 30);
        assert!(has(&orders, &Order::Take) && !has(&orders, &Order::Type(Action::Paste)), "{what}: {orders:?}");
        // 거듭 누른 손가락이 다음 제안이나 붙여넣기를 누르지 않는다.
        scene.set_hint(hint("헥사곤", "Hexagon"));
        assert!(find(&scene, Target::Hint, 5100).is_none(), "{what}");
        let (x, y) = pill.center();
        scene.down(0, x, y, 5300);
        scene.up(0, x, y, 5330);
        assert!(!scene.take_orders().iter().any(|order| matches!(order, Order::Take | Order::Type(_))), "{what}");
        scene.tick(6100);
        assert_eq!(find(&scene, Target::Hint, 6100).expect(&what).rect, pill);
        // 듣기 시작하면 사라진다.
        scene.set_face(LISTENING, 7000);
        assert!(find(&scene, Target::Hint, 7000).is_none(), "{what}");
    }
}

#[test]
fn a_word_to_swap_fits_in_the_row() {
    let find = |scene: &Scene, target: Target| scene.nodes(0).into_iter().find(|node| node.target == target);
    for (width, font) in [(280.0, 1.0), (320.0, 1.3), (360.0, 1.0), (824.0, 1.0)] {
        for undo in [false, true] {
            let what = format!("{width} {font} {undo}");
            let mut scene = open(TEXT, false);
            scene.resize(Shape { width, font, screen: 1400.0, ..SHAPE });
            scene.set_copied(true);
            scene.set_tidied(undo, 0);
            let mic = rect(&scene, Target::Mic, 0);
            scene.set_hint(hint("쿠버네티스", "Kubernetes"));
            let pill = find(&scene, Target::Hint).expect(&what).rect;
            assert!(find(&scene, Target::Paste).is_none(), "{what}");
            for node in scene.nodes(0).iter().filter(|node| node.rect.y < 10.0 && node.target != Target::Hint) {
                let Rect { x, w, .. } = node.rect;
                assert!(x + w <= pill.x + 0.1 || x >= pill.x + pill.w - 0.1, "{what}: {node:?} {pill:?}");
            }
            // 바뀔 말은 좁아도 다 보인다. 좁은 화면에서 되돌리기까지 있으면 뒤를 줄인다.
            let mut texts = Texts::default();
            scene.draw(&mut texts, 0);
            scene.draw(&mut texts, 3000);
            let whole = texts.0.iter().any(|(text, ..)| text == "Kubernetes");
            assert!(whole || undo && width < 340.0, "{what}");
            // 지나가면 마이크 버튼이 있던 자리로 돌아간다.
            scene.set_hint(None);
            assert_eq!(rect(&scene, Target::Mic, 0), mic, "{what}");
        }
    }
    // 글을 치기 시작하면 낱말의 제안에 자리를 내준다.
    let mut scene = open(TEXT, false);
    scene.set_hint(hint("헥사곤", "Hexagon"));
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 0, 30);
    assert!(find(&scene, Target::Hint).is_none());
}

#[test]
fn hints_come_one_by_one_and_those_seen_but_not_taken_are_told() {
    let offer = |wrong: &str, right: &str| Offer {
        heard: format!("{wrong}의"),
        text: format!("{right}의"),
        wrong: wrong.to_owned(),
        right: right.to_owned(),
    };
    let start = || {
        let mut typing = Typing::new("", Field::from_editor(TEXT, 0), 0);
        let offers = vec![offer("헥사곤", "Hexagon"), offer("김민수", "김민서")];
        let text = "헥사곤의 발표는 김민수의 일이에요.".to_owned();
        typing.update(&Segment { state: SegmentState::Done, text, offers, ..Segment::default() });
        (open(TEXT, true), typing, Hinting::default())
    };
    let label =
        |scene: &Scene| scene.nodes(0).into_iter().find(|node| node.target == Target::Hint).map(|node| node.label);
    let (mut scene, mut typing, mut hinting) = start();
    // 정리하는 동안에는 기다린다.
    assert!(hinting.follow(&mut scene, Some(&mut typing), false, 0).is_none() && label(&scene).is_none());
    assert!(hinting.follow(&mut scene, Some(&mut typing), true, 100).is_none());
    assert_eq!(label(&scene).as_deref(), Some("바꾸기, 헥사곤, Hexagon"));
    let taken = hinting.take().unwrap();
    let to = typing.offering(&taken).unwrap().to;
    typing.take(&taken, &to);
    assert!(hinting.follow(&mut scene, Some(&mut typing), true, 2000).is_none());
    assert_eq!(label(&scene).as_deref(), Some("바꾸기, 김민수, 김민서"));
    // 보고도 누르지 않고 이어 말했다.
    scene.set_face(LISTENING, 4000);
    let passed = hinting.follow(&mut scene, Some(&mut typing), false, 4000);
    assert_eq!(passed, Some(offer("김민수", "김민서")));
    scene.set_face(Face::Ready, 5000);
    assert!(hinting.follow(&mut scene, Some(&mut typing), true, 5000).is_none() && label(&scene).is_none());
    // 보자마자 없어졌거나 다른 것에 가려 보이지 않던 것은 세지 않는다.
    for covered in [false, true] {
        let (mut scene, mut typing, mut hinting) = start();
        if covered {
            scene.notify("알림".to_owned(), 0);
        }
        hinting.follow(&mut scene, Some(&mut typing), true, 0);
        typing.moved("");
        let gone = if covered { 3000 } else { 500 };
        assert!(hinting.follow(&mut scene, Some(&mut typing), true, gone).is_none(), "{covered}");
    }
    // 입력란을 떠난다.
    let (mut scene, mut typing, mut hinting) = start();
    hinting.follow(&mut scene, Some(&mut typing), true, 0);
    assert_eq!(hinting.end(3000), Some(offer("헥사곤", "Hexagon")));
}

#[test]
fn only_a_large_screen_splits_the_board() {
    let edges = |scene: &Scene| {
        let keys = scene.nodes(0).into_iter().filter(|node| matches!(node.target, Target::Key(_)));
        keys.fold((f32::MAX, 0.0_f32), |(l, r), node| (l.min(node.rect.x), r.max(node.rect.x + node.rect.w)))
    };
    let split = |scene: &Scene| scene.keys.board().split;
    let mut scene = open(TEXT, false);
    let turn = |scene: &mut Scene, width: f32, screen: f32| {
        scene.resize(Shape { width, insets: [0.0; 3], dp: 1.0, font: 1.0, screen });
    };
    turn(&mut scene, 824.0, 1318.0);
    let height = scene.height();
    assert!(!split(&scene));
    // 세로에서만 나눈다.
    scene.set_split([true, false]);
    assert!(split(&scene));
    assert_eq!((edges(&scene), scene.height()), ((3.0, 821.0), height));
    turn(&mut scene, 1318.0, 824.0);
    assert!(!split(&scene));
    scene.set_split([false, true]);
    assert!(split(&scene));
    assert_eq!(edges(&scene), (3.0, 1315.0));
    // 전화기와 화면을 나눠 좁아진 앱에서는 켜도 나누지 않는다.
    scene.set_split([true, true]);
    for (width, screen) in [(360.0, 780.0), (780.0, 360.0), (412.0, 915.0), (400.0, 1318.0)] {
        turn(&mut scene, width, screen);
        assert!(!split(&scene), "{width} x {screen}");
    }
}

#[test]
fn a_split_board_answers_at_both_ends_and_not_in_the_middle() {
    for cheonjiin in [false, true] {
        let mut scene = open(TEXT, false);
        scene.resize(Shape { width: 1318.0, insets: [0.0; 3], dp: 1.0, font: 1.0, screen: 824.0 });
        scene.set_cheonjiin(cheonjiin, 0);
        scene.set_split([true, true]);
        let y = scene.board().y + scene.board().h * 0.5;
        scene.take_orders();
        scene.down(0, 659.0, y, 1000);
        scene.up(0, 659.0, y, 1040);
        assert!(!scene.take_orders().iter().any(|order| matches!(order, Order::Type(_))));
        // 양쪽에 있는 키는 누른 쪽만 눌린 것으로 보인다.
        let (x, y) = scene.nodes(1500).into_iter().find(|node| node.switches).unwrap().rect.center();
        scene.down(0, x, y, 1500);
        let keys = scene.keys.board().keys();
        assert_eq!(keys.iter().filter(|key| scene.keys.pressed(key)).count(), 1);
        scene.up(0, x, y, 1540);
        assert!(has(&scene.take_orders(), &Order::Type(Action::Commit(" ".chars().collect()))));
        let mut spaces: Vec<Rect> =
            scene.nodes(2000).into_iter().filter(|node| node.switches).map(|node| node.rect).collect();
        spaces.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert_eq!(spaces.len(), 2);
        assert!(spaces[0].x + spaces[0].w < 659.0 && spaces[1].x > 659.0);
    }
}

#[test]
fn copied_text_is_pasted_with_one_press() {
    let shown = |scene: &Scene| scene.nodes(0).iter().any(|node| node.target == Target::Paste);
    for voice in [false, true] {
        let mut scene = open(TEXT, voice);
        assert!(!shown(&scene));
        scene.set_copied(true);
        assert!(has(&press(&mut scene, Target::Paste, 0, 30), &Order::Type(Action::Paste)));
        // 거듭 눌러도 한 번만 붙여넣고, 잠시 뒤에 다시 나온다.
        assert!(!shown(&scene));
        scene.tick(1030);
        // 버튼은 같은 줄의 다른 것과 겹치지 않는다.
        let paste = rect(&scene, Target::Paste, 0);
        for node in scene.nodes(0).iter().filter(|node| node.target != Target::Paste) {
            let Rect { x, y, w, .. } = node.rect;
            let ringed = voice
                && (node.rect.center().0 - paste.center().0).hypot(node.rect.center().1 - paste.center().1) >= 38.0;
            assert!(y >= 44.0 || ringed || x + w <= paste.x || x >= paste.x + paste.w, "{node:?}");
        }
        scene.set_copied(false);
        assert!(!shown(&scene));
    }
    // 비밀번호 관리자에서 복사해 넣을 수 있게 비밀번호를 적는 칸에도 있다. 키 입력만 받는 칸에는 없다.
    for (kind, expected) in [(0x81, true), (0x91, true), (0x12, true), (0x2, true), (0x21, true), (0x0, false)] {
        let mut scene = open(kind, false);
        scene.set_copied(true);
        assert_eq!(shown(&scene), expected, "{kind:#x}");
    }
    // 낱말을 적는 동안에는 제안이 나올 자리를 비워 둔다.
    let mut scene = open(TEXT, false);
    scene.set_copied(true);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 0, 30);
    assert!(!shown(&scene));
    let space = key(&mut scene, Code::Space);
    press(&mut scene, space, 100, 30);
    // 제안을 누르려던 손가락이 닿지 않게 잠시 뒤에 나온다.
    assert!(!shown(&scene));
    scene.tick(1130);
    assert!(shown(&scene));
    // 듣는 동안에는 자리를 내어 준다.
    let mut scene = open(TEXT, true);
    scene.set_copied(true);
    scene.set_face(LISTENING, 0);
    assert!(!shown(&scene));
}

#[test]
fn a_new_screenshot_comes_before_the_words() {
    let shown = |scene: &Scene| scene.nodes(0).iter().any(|node| node.target == Target::Paste);
    let words = |scene: &Scene| scene.nodes(0).iter().any(|node| matches!(node.target, Target::Suggestion(_)));
    // "ㅋㅋ"로 시작하는 낱말은 앱에 든 목록에도 없다.
    let typing = |offers: bool| {
        let mut scene = open(TEXT, false);
        let letter = key(&mut scene, Code::Char(if offers { 'ㅎ' } else { 'ㅋ' }));
        press(&mut scene, letter, 0, 30);
        if !offers {
            press(&mut scene, letter, 500, 30);
        }
        assert_eq!((words(&scene), shown(&scene)), (offers, false));
        scene
    };
    for offers in [false, true] {
        // 낱말을 적다가 화면을 찍었다.
        let mut scene = typing(offers);
        scene.set_image(1, true, true);
        assert!(shown(&scene) && !words(&scene));
        // 다시 알려도 그대로다. 이어서 치면 제안에 자리를 내어 준다. 제안이 없으면 낱말을 적는 중이어도 있다.
        scene.set_image(1, true, true);
        assert!(shown(&scene));
        let letter = key(&mut scene, Code::Char(if offers { 'ㅗ' } else { 'ㅋ' }));
        press(&mut scene, letter, 1000, 30);
        scene.set_image(1, true, true);
        assert_eq!((words(&scene), shown(&scene)), (offers, !offers));
        // 또 찍으면 다시 먼저 보인다. 붙여넣으면 끝난다.
        scene.set_image(2, true, true);
        assert!(shown(&scene) && !words(&scene));
        assert!(has(&press(&mut scene, Target::Paste, 5000, 30), &Order::Type(Action::Paste)));
        scene.set_image(2, true, false);
        assert!(!shown(&scene));
        // 오래된 그림은 먼저 보이지 않는다.
        let mut scene = typing(offers);
        scene.set_image(3, false, false);
        assert_eq!((words(&scene), shown(&scene)), (offers, !offers));
    }
}

#[test]
fn an_asking_notice_opens_the_app_once() {
    let ask = |scene: &Scene| scene.nodes(0).into_iter().find(|node| node.target == Target::Ask);
    for voice in [false, true] {
        let mut scene = open(TEXT, voice);
        scene.set_face(Face::Blocked { reason: "마이크 권한이 필요합니다", fix: true }, 0);
        scene.ask("사진을 허용해 주세요".to_owned(), 0);
        assert_eq!(ask(&scene).expect("it can be pressed").label, "사진을 허용해 주세요");
        assert!(has(&press(&mut scene, Target::Ask, 100, 30), &Order::OpenApp(false)));
        assert!(ask(&scene).is_none() && !scene.is_notifying());
    }
    // 말하기 시작하면 치운다.
    let mut scene = open(TEXT, true);
    scene.ask("사진을 허용해 주세요".to_owned(), 0);
    scene.set_face(LISTENING, 1000);
    assert!(!scene.is_notifying());
    // 글자를 치거나 시간이 지나면 치운다. 다른 알림은 누를 수 없다.
    let mut scene = open(TEXT, false);
    scene.ask("사진을 허용해 주세요".to_owned(), 0);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 100, 30);
    assert!(!scene.is_notifying());
    scene.ask("사진을 허용해 주세요".to_owned(), 0);
    scene.tick(19_000);
    assert!(scene.is_asking());
    scene.tick(21_000);
    assert!(!scene.is_asking());
    // 같은 입력란을 다시 열어도 남은 시간만큼 이어서 보인다.
    scene.ask("사진을 허용해 주세요".to_owned(), 0);
    let ask_left = scene.take_ask(5000).expect("it is still shown");
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, false);
    assert!(!scene.is_asking());
    scene.ask_until(ask_left.0, ask_left.1);
    assert!(scene.is_asking() && ask(&scene).is_some());
    assert!(scene.take_ask(21_000).is_none() && !scene.is_notifying());
    scene.notify("되돌릴 수 없습니다".to_owned(), 30_000);
    assert_eq!(scene.take_ask(30_000), None);
    assert!(scene.is_notifying());
    assert!(ask(&scene).is_none());
}

/// 누른 자리를 `gap`(ms)마다 거듭 누르고, 그동안 한 일을 모은다. 앱이 할 일은 `answer`가 한다.
fn tap_on(scene: &mut Scene, target: Target, times: u64, answer: impl Fn(&mut Scene, u64)) -> (Vec<Order>, u64) {
    const GAP: u64 = 400;
    let (x, y) = rect(scene, target, 1000).center();
    let mut orders = Vec::new();
    for now in (0..times).map(|i| 1000 + i * GAP) {
        scene.tick(now);
        scene.down(0, x, y, now);
        scene.up(0, x, y, now + 40);
        orders.extend(scene.take_orders());
        answer(scene, now + 60);
    }
    (orders, 1000 + (times - 1) * GAP + 60)
}

#[test]
fn tapping_on_does_not_paste() {
    let pastes = |orders: &[Order]| has(orders, &Order::Type(Action::Paste));
    let shown = |scene: &Scene| scene.nodes(0).iter().any(|node| node.target == Target::Paste);
    let check = |mut scene: Scene, target, answer: &dyn Fn(&mut Scene, u64)| {
        scene.set_copied(true);
        let place = rect(&scene, target, 1000);
        let (orders, last) = tap_on(&mut scene, target, 5, answer);
        assert!(!pastes(&orders), "{target:?}: {orders:?}");
        // 그만 누르고 1초가 지나면 같은 자리에서 붙여넣을 수 있다.
        assert!(!shown(&scene), "{target:?}");
        scene.tick(last + 900);
        assert!(!shown(&scene), "{target:?}");
        assert!(scene.wake().is_some());
        scene.tick(last + 1100);
        assert!(shown(&scene), "{target:?}");
        let paste = rect(&scene, Target::Paste, 0);
        let covers = paste.x < place.x + place.w && place.x < paste.x + paste.w;
        assert!(covers || target == Target::Cease, "the button takes the place of {target:?}");
        assert!(pastes(&press(&mut scene, Target::Paste, last + 1200, 30)));
    };
    // 낱말의 제안.
    let memory = Shared::default();
    let permit = crate::habits::Permit::said_in_app();
    (1..=2).for_each(|id| memory.hear(&permit, crate::record::Source::App, id, "회의록"));
    let mut scene = Scene::new(memory);
    scene.resize(SHAPE);
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, false);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 0, 30);
    check(scene, Target::Suggestion(0), &|_, _| {});
    // 글자 판의 멈추기.
    let mut scene = open(TEXT, false);
    scene.set_fixable(true, false);
    scene.think("공손하게 바꿔 줘".to_owned(), 0);
    check(scene, Target::Cease, &|scene, now| scene.rest(now));
}

#[test]
fn a_picture_can_be_pasted_right_after_speaking() {
    for width in [320.0, 360.0, 412.0, 780.0] {
        for font in [1.0, 1.3, 2.0] {
            for speech in LANGUAGES.map(|language| language.label()) {
                let mut scene = open(TEXT, true);
                scene.resize(Shape { width, font, ..SHAPE });
                scene.set_speech(speech);
                scene.set_copied(true);
                let paste = rect(&scene, Target::Paste, 1000);
                scene.set_undo(true);
                let undo = rect(&scene, Target::Undo, 1000);
                // 이름이 바뀌거나 한쪽이 없어져도 두 버튼은 제자리에 있다.
                for (tidied, fixed) in [(false, false), (true, false), (true, true)] {
                    scene.set_tidied(tidied, 0);
                    scene.set_fixed(fixed.then(|| "금요일로 바꿈".to_owned()), 0);
                    assert_eq!((rect(&scene, Target::Paste, 1000), rect(&scene, Target::Undo, 1000)), (paste, undo));
                }
                scene.set_fixed(None, 0);
                // 고리의 버튼과 겹치지 않고 화면 안에 있다.
                let ((x, y), (a, b)) = (paste.center(), undo.center());
                assert!((x - a).hypot(y - b) >= (paste.w + undo.w) / 2.0 && x + paste.w / 2.0 <= width, "{width}");
                assert!(rect(&scene, Target::Speech, 1000).w >= 30.0, "{width} {font} {speech}");
                scene.set_copied(false);
                assert_eq!(rect(&scene, Target::Undo, 1000), undo);
            }
        }
    }
}

#[test]
fn removing_the_speech_never_pastes() {
    let mut scene = open(TEXT, true);
    scene.set_copied(true);
    scene.set_undo(true);
    let (x, y) = rect(&scene, Target::Undo, 1000).center();
    let (orders, last) = tap_on(&mut scene, Target::Undo, 1, |scene, _| scene.set_undo(false));
    assert!(has(&orders, &Order::Undo));
    // 거듭 누른 손가락은 빈 자리에 닿는다. 붙여넣기는 기다리지 않고 바로 할 수 있다.
    scene.down(0, x, y, last);
    scene.up(0, x, y, last + 40);
    let orders = scene.take_orders();
    assert!(orders.iter().all(|order| matches!(order, Order::Tap(_))) && !scene.refuses(Target::Undo), "{orders:?}");
    assert!(has(&press(&mut scene, Target::Paste, last + 100, 30), &Order::Type(Action::Paste)));
}

#[test]
fn an_answer_that_comes_while_stopping_does_not_paste() {
    let mut scene = open(TEXT, false);
    scene.set_copied(true);
    scene.think("공손하게 바꿔 줘".to_owned(), 0);
    let (x, y) = rect(&scene, Target::Cease, 1000).center();
    // 누르기 직전에 답이 왔다.
    scene.rest(1000);
    scene.down(0, x, y, 1050);
    scene.up(0, x, y, 1090);
    assert!(!has(&scene.take_orders(), &Order::Type(Action::Paste)));
}

#[test]
fn a_double_tap_on_discard_does_not_open_the_voice_board() {
    let mut scene = open(TEXT, false);
    scene.set_face(LISTENING, 0);
    let (x, y) = rect(&scene, Target::Discard, 1000).center();
    assert!(has(&press(&mut scene, Target::Discard, 1000, 30), &Order::Discard));
    scene.set_face(Face::Ready, 1050);
    scene.down(0, x, y, 1200);
    scene.up(0, x, y, 1230);
    assert_ne!(scene.keys().board().layer, Layer::Voice);
    press(&mut scene, Target::Board, 1700, 30);
    assert_eq!(scene.keys().board().layer, Layer::Voice);
}

#[test]
fn the_paste_button_leaves_room_on_narrow_screens_and_ignores_hidden_words() {
    for width in [280.0, 320.0, 360.0] {
        let mut scene = open(TEXT, true);
        scene.resize(Shape { width, ..SHAPE });
        scene.set_copied(true);
        // 고리와 화면의 끝 사이에 들어간다.
        let (paste, undo) = (rect(&scene, Target::Paste, 0), scene.undo_button());
        assert!(paste.x + paste.w <= width && paste.w >= 36.0, "{width}: {paste:?}");
        let above = paste.y + paste.h <= undo.y;
        assert!(above || paste.x >= undo.x + undo.w, "{width}: {paste:?} {undo:?}");
    }
}

/// 버튼이 바뀌었는데 다시 그리지 않으면, 보이는 것과 다른 버튼이 눌린다.
#[test]
fn whatever_changes_the_buttons_is_drawn_again() {
    let mut seed = 7u32;
    let mut random = move |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % below
    };
    for _ in 0..300 {
        let mut scene = open(TEXT, random(2) == 0);
        scene.set_still(true);
        let seen = |scene: &Scene, now| -> Vec<(Target, String)> {
            scene.nodes(now).into_iter().map(|node| (node.target, node.label)).collect()
        };
        let mut now = 1000;
        let mut drawn = seen(&scene, now);
        scene.take_dirty();
        for _ in 0..60 {
            now += u64::from(random(700));
            let on = random(2) == 0;
            let what = random(15);
            match what {
                0 => scene.set_undo(on),
                1 => scene.set_fixed(on.then(|| "금요일로 바꿈".to_owned()), now),
                2 => scene.set_copied(on),
                3 => scene.set_fixable(on, random(2) == 0),
                4 => scene.set_fixing(on.then(|| Caption::Target("고칠 글".to_owned())), now),
                5 => scene.think("공손하게".to_owned(), now),
                6 => scene.rest(now),
                7 => scene.show_card(on.then(card), now),
                8 => scene.set_face(if on { LISTENING } else { Face::Ready }, now),
                9 => scene.notify("알림".to_owned(), now),
                10 => scene.tick(now),
                11 => scene.set_tidied(on, now),
                12 => scene.set_landing(on, now),
                _ => {
                    let nodes = scene.nodes(now);
                    let target = nodes[random(nodes.len() as u32) as usize].target;
                    scene.press(target, now);
                }
            }
            let next = seen(&scene, now);
            let dirty = scene.take_dirty();
            assert!(dirty || next == drawn, "{what} {on}: {drawn:?} -> {next:?}");
            if dirty {
                drawn = next;
            }
        }
    }
}

#[test]
fn listening_goes_on_while_typing() {
    let mut scene = open(TEXT, false);
    scene.set_face(LISTENING, 0);
    assert_eq!(scene.choice(), Some(false));
    // 막대는 위의 줄에 있고 판의 키를 가리지 않는다.
    assert!(rect(&scene, Target::Done, 2000).y < 44.0);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    assert_eq!(typed(&press(&mut scene, letter, 2000, 30)), "ㅎ");
    assert!(has(&press(&mut scene, Target::Done, 3000, 30), &Order::Stop));
    assert!(has(&press(&mut scene, Target::Discard, 3500, 30), &Order::Discard));
}

#[test]
fn another_keyboard_is_chosen_only_by_holding_the_language_key() {
    let mut scene = open(TEXT, false);
    let language = key(&mut scene, Code::Language);
    let picks = |orders: &[Order]| has(orders, &Order::Type(Action::Keyboards));
    assert!(!picks(&press(&mut scene, language, 0, 30)));
    let (x, y) = rect(&scene, language, 1000).center();
    scene.down(1, x, y, 1000);
    scene.tick(1000 + 400);
    assert!(picks(&scene.take_orders()));
    scene.up(1, x, y, 1500);
}

#[test]
fn a_button_left_by_the_finger_does_nothing() {
    let mut scene = open(TEXT, true);
    scene.set_face(LISTENING, 0);
    let (x, y) = rect(&scene, Target::Discard, 0).center();
    scene.down(0, x, y, 0);
    scene.drag(0, x, y - 60.0, 50);
    scene.up(0, x, y, 100);
    assert!(!has(&scene.take_orders(), &Order::Discard));
}

#[test]
fn a_screen_reader_hears_about_new_names_only() {
    let mut scene = open(TEXT, false);
    assert!(scene.take_renamed(0));
    let letter = key(&mut scene, Code::Char('ㅋ'));
    // "ㅋㅋ"부터는 제안이 없어 이름이 바뀌지 않는다.
    press(&mut scene, letter, 0, 30);
    press(&mut scene, letter, 500, 30);
    let _ = scene.take_renamed(0);
    press(&mut scene, letter, 1000, 30);
    assert!(!scene.take_renamed(0));
    for (i, code) in [Code::Shift, Code::Layer(Layer::Symbols)].into_iter().enumerate() {
        let target = key(&mut scene, code);
        press(&mut scene, target, 2000 + 1000 * i as u64, 30);
        assert!(scene.take_renamed(0), "{code:?}");
    }
    scene.set_face(LISTENING, 5000);
    assert!(scene.take_renamed(0));
}

#[test]
fn a_cancelled_touch_types_nothing_and_stops_listening() {
    let mut scene = open(TEXT, false);
    let targets = ['ㅎ', 'ㅋ'].map(|c| key(&mut scene, Code::Char(c)));
    let [first, second] = targets.map(|target| rect(&scene, target, 0).center());
    scene.down(1, second.0, second.1, 0);
    scene.cancel_finger(1, 20);
    scene.down(0, first.0, first.1, 40);
    scene.up(0, first.0, first.1, 60);
    assert_eq!(typed(&scene.take_orders()), "ㅎ");

    for held in [100, 900] {
        let mut scene = open(TEXT, true);
        let (x, y) = rect(&scene, Target::Mic, 0).center();
        scene.down(0, x, y, 0);
        scene.set_face(LISTENING, 50);
        scene.take_orders();
        scene.cancel(held);
        assert_eq!(has(&scene.take_orders(), &Order::Stop), held > 400);
    }
}

/// 글쇠를 누르고 있는 사이에 앱이 같은 입력란을 다시 열어도, 손을 떼면 그 글자를 적는다. 다른 입력란이면 적지 않는다.
#[test]
fn a_key_held_while_the_field_is_reopened_is_typed() {
    for stays in [true, false] {
        let mut scene = open(TEXT, false);
        let target = key(&mut scene, Code::Char('ㄱ'));
        let (x, y) = rect(&scene, target, 0).center();
        scene.down(0, x, y, 0);
        if stays {
            scene.keys().hold_on();
        }
        scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, false);
        scene.up(0, x, y, 60);
        assert_eq!(typed(&scene.take_orders()), if stays { "ㄱ" } else { "" }, "stays={stays}");
        // 다음에 다른 입력란을 열 때까지 이어지지 않는다.
        scene.down(0, x, y, 1000);
        scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, false);
        scene.up(0, x, y, 1060);
        assert_eq!(typed(&scene.take_orders()), "", "stays={stays}");
    }
}

#[test]
fn two_fingers_type_in_the_order_they_touched() {
    let mut scene = open(TEXT, false);
    let targets = ['ㅎ', 'ㅏ', 'ㄴ'].map(|c| key(&mut scene, Code::Char(c)));
    let [first, second, third] = targets.map(|target| rect(&scene, target, 0).center());
    scene.down(0, first.0, first.1, 0);
    scene.down(1, second.0, second.1, 40);
    scene.up(0, first.0, first.1, 60);
    scene.down(0, third.0, third.1, 80);
    scene.up(1, second.0, second.1, 90);
    scene.up(0, third.0, third.1, 120);
    assert!(typed(&scene.take_orders()).ends_with("ㅎ 하 한"));
}

#[test]
fn the_language_list_covers_the_board() {
    let mut scene = open(TEXT, true);
    press(&mut scene, Target::Speech, 0, 30);
    assert!(!scene.nodes(1000).iter().any(|node| node.types || node.target == Target::Mic));
    assert!(has(&press(&mut scene, Target::Language(2), 1000, 30), &Order::Language(2)));
    assert!(scene.nodes(2000).iter().any(|node| node.target == Target::Mic));
}

#[test]
fn an_emoji_under_a_button_is_not_read_in_its_place() {
    let mut scene = open(TEXT, false);
    press(&mut scene, Target::Emojis, 0, 30);
    let (x, y) = rect(&scene, Target::Emoji(20), 1000).center();
    let mut partly = false;
    // 칸의 높이를 넘게 조금씩 민다.
    for by in 1..=60 {
        scene.down(0, x, y, 1000 * by);
        for step in 1..=10 {
            scene.drag(0, x, y - (by * step) as f32 / 10.0, 1000 * by + 20 * step);
        }
        scene.cancel(1000 * by + 300);
        let nodes = scene.nodes(1000 * by + 900);
        let (emojis, others): (Vec<_>, Vec<_>) = nodes.iter().partition(|node| matches!(node.target, Target::Emoji(_)));
        assert!(!emojis.is_empty());
        partly |= emojis.iter().any(|node| node.rect.h < node.rect.w - 1.0);
        for (emoji, other) in emojis.iter().flat_map(|emoji| others.iter().map(move |other| (emoji.rect, other))) {
            let below = other.rect.y + other.rect.h - 0.01 <= emoji.y || emoji.y + emoji.h - 0.01 <= other.rect.y;
            assert!(below, "{by}: {emoji:?} is under {other:?}");
        }
    }
    assert!(partly, "no emoji went under a button");
}

#[test]
fn emojis_open_with_one_press_and_the_same_place_goes_back() {
    let layer = |scene: &mut Scene| scene.keys().board().layer;
    {
        let mut scene = open(TEXT, false);
        let before = layer(&mut scene);
        let place = rect(&scene, Target::Emojis, 0);
        press(&mut scene, Target::Emojis, 0, 30);
        assert_eq!(layer(&mut scene), Layer::Emoji);
        assert_eq!(rect(&scene, Target::Emojis, 1000), place);
        // 입력란이 다시 열리면 이모지 판의 앞에 있던 판이 열려야 한다.
        assert_eq!(scene.choice(), Some(false));
        // 묶음은 버튼과 겹치지 않고 누를 만큼 넓다.
        for node in scene.nodes(1000).iter().filter(|node| matches!(node.target, Target::Group(_))) {
            let Rect { x, w, .. } = node.rect;
            assert!(w >= 36.0 && (x + w <= place.x || x >= place.x + place.w), "{node:?}");
            let group = scene.nodes(1000).into_iter().filter(|other| other.rect.contains(x + w / 2.0, 20.0)).count();
            assert_eq!(group, 1);
        }
        press(&mut scene, Target::Emojis, 1000, 30);
        assert_eq!(layer(&mut scene), before);
    }
    // 마지막에 있던 판으로 돌아간다.
    let mut scene = open(TEXT, false);
    press(&mut scene, Target::Emojis, 0, 30);
    let back = key(&mut scene, Code::Letters);
    press(&mut scene, back, 100, 30);
    let letters = layer(&mut scene);
    assert!(matches!(letters, Layer::Letters(_)));
    let symbols = key(&mut scene, Code::Layer(Layer::Symbols));
    for (target, now, expected) in
        [(symbols, 500, Layer::Symbols), (Target::Emojis, 700, Layer::Emoji), (Target::Emojis, 1000, Layer::Symbols)]
    {
        press(&mut scene, target, now, 30);
        assert_eq!(layer(&mut scene), expected);
    }
    // 비밀번호와 숫자를 적는 칸, 음성 판에는 없다.
    for (kind, voice) in [(0x81, false), (0x2, false), (0x3, false), (TEXT, true)] {
        let scene = open(kind, voice);
        assert!(!scene.nodes(0).iter().any(|node| node.target == Target::Emojis), "{kind:#x}");
    }
}

#[test]
fn a_dragged_emoji_list_types_nothing() {
    let mut scene = open(TEXT, false);
    press(&mut scene, Target::Emojis, 0, 30);
    let before = rect(&scene, Target::Emoji(8), 1000);
    assert!(!typed(&press(&mut scene, Target::Emoji(8), 1000, 30)).is_empty());
    scene.down(0, 100.0, 180.0, 2000);
    for i in 1..=6 {
        scene.drag(0, 100.0, 180.0 - 15.0 * i as f32, 2000 + i * 16);
    }
    scene.up(0, 100.0, 90.0, 2100);
    assert_eq!(typed(&scene.take_orders()), "");
    // 움직였다는 알림 없이 손을 뗀 곳만 멀어도 민 것이다.
    scene.down(0, 100.0, 180.0, 3000);
    scene.up(0, 100.0, 90.0, 3040);
    assert_eq!(typed(&scene.take_orders()), "");
    let shown = scene.nodes(4000).into_iter().find(|node| node.target == Target::Emoji(8));
    assert!(shown.is_none_or(|node| node.rect.y < before.y - 40.0));
}

#[test]
fn everything_stays_inside_and_can_be_reached() {
    let shapes = [
        SHAPE,
        Shape { width: 780.0, insets: [32.0, 24.0, 0.0], screen: 360.0, ..SHAPE },
        Shape { width: 740.0, screen: 850.0, font: 2.0, ..SHAPE },
        Shape { width: 280.0, screen: 653.0, ..SHAPE },
    ];
    let faces =
        [Face::Ready, LISTENING, Face::Transcribing, Face::Blocked { reason: "마이크 권한이 필요합니다", fix: true }];
    for shape in shapes {
        for (input_type, voice) in [(TEXT, true), (TEXT, false), (0x81, false), (0x2, false)] {
            for face in &faces {
                let mut scene = open(input_type, voice);
                scene.resize(shape);
                scene.set_fixable(true, true);
                scene.set_face(face.clone(), 0);
                let height = scene.height();
                assert!(height + scene.headroom() < shape.screen, "{shape:?}");
                assert!(height < shape.screen * 0.62, "{height} of {}", shape.screen);
                for node in scene.nodes(5000) {
                    let Rect { x, y, w, h } = node.rect;
                    let [left, right, _] = shape.insets;
                    assert!(x >= left - 0.1 && x + w <= shape.width - right + 0.1, "{node:?}");
                    assert!(
                        y >= -scene.headroom() && y + h <= height + 0.1 && w >= 24.0 && h >= 26.0,
                        "{node:?} of {shape:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn every_board_is_as_tall_as_the_others() {
    let mut scene = open(TEXT, true);
    for shown in [false, true] {
        scene.set_number_row(shown);
        assert_eq!(scene.take_resized(), shown);
        let height = scene.height();
        press(&mut scene, Target::Board, 0, 30);
        assert_eq!(scene.keys().board().rows, if shown { 5 } else { 4 });
        assert_eq!((scene.height(), scene.take_resized()), (height, false));
        scene.keys().show(Layer::Voice);
    }
}

#[test]
fn the_screen_rests_when_nothing_happens() {
    let mut scene = open(TEXT, true);
    assert!(!scene.moves(0));
    scene.set_face(LISTENING, 0);
    assert!(scene.moves(100) && !scene.moves(2000));
    assert_eq!(scene.wake(), None);
    // 움직임을 줄이도록 설정했으면 바로 바뀐다.
    scene.set_still(true);
    scene.set_face(Face::Ready, 3000);
    assert!(!scene.moves(3000));
}

#[test]
fn choosing_from_a_held_key_is_felt() {
    let mut scene = open(TEXT, false);
    let letter = key(&mut scene, Code::Char('ㅂ'));
    let (x, y) = rect(&scene, letter, 0).center();
    scene.down(0, x, y, 0);
    let wake = scene.wake().expect("it waits for a long press");
    scene.tick(wake);
    assert!(has(&scene.take_orders(), &Order::Feel(Haptic::Threshold)));
    scene.up(0, x, y, wake + 50);
    assert_eq!(typed(&scene.take_orders()), "1");
}

#[test]
fn the_fix_button_listens_for_an_order() {
    let shown = |scene: &Scene| scene.nodes(5000).iter().any(|node| node.target == Target::Fix);
    let mut scene = open(TEXT, true);
    assert!(!shown(&scene));
    scene.set_fixable(true, true);
    let (fix, mic) = (rect(&scene, Target::Fix, 0), rect(&scene, Target::Mic, 0));
    assert!(fix.w >= 36.0 && fix.center().0 < mic.x);
    let orders = press(&mut scene, Target::Fix, 0, 80);
    assert!(has(&orders, &Order::Fix) && !has(&orders, &Order::Stop) && !has(&orders, &Order::Listen));
    // 듣는 동안에는 아래의 줄이 고칠 글과 들은 지시를 보여 준다.
    scene.set_fixing(Some(Caption::Target("목요일에 봐요".to_owned())), 0);
    scene.set_face(LISTENING, 100);
    assert!(!shown(&scene) && !scene.nodes(1000).iter().any(|node| node.target == Target::Speech));
    assert!(has(&press(&mut scene, Target::Done, 1000, 30), &Order::Stop));

    // 누르고 있으면 말이 끝나도 손을 뗄 때까지 듣는다.
    for held in [false, true] {
        let mut scene = open(TEXT, true);
        scene.set_fixable(true, true);
        let (x, y) = rect(&scene, Target::Fix, 0).center();
        scene.down(0, x, y, 0);
        scene.set_face(LISTENING, 50);
        if !held {
            scene.up(0, x, y, 80);
        }
        scene.take_orders();
        scene.set_quiet(Some(3000));
        assert_eq!(scene.wake(), Some(3000));
        scene.tick(3000);
        assert_eq!((has(&scene.take_orders(), &Order::Stop), scene.wake()), (!held, None));
        scene.up(0, x, y, 3500);
        assert_eq!(has(&scene.take_orders(), &Order::Stop), held);
    }

    // 고른 글이 없으면 글자 판의 제안을 가리지 않는다.
    let mut scene = open(TEXT, false);
    scene.set_fixable(true, false);
    assert!(shown(&scene));
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 0, 30);
    assert!(!shown(&scene));
    // 받아쓸 수 없으면 버튼이 없다.
    let mut scene = open(TEXT, false);
    scene.set_fixable(true, true);
    assert!(rect(&scene, Target::Fix, 0).y < 44.0);
    assert!(has(&press(&mut scene, Target::Fix, 0, 30), &Order::Fix));
    // 지시도 치던 자판에서 듣는다.
    scene.set_fixing(Some(Caption::Target("내일 봐".to_owned())), 50);
    scene.set_face(LISTENING, 60);
    assert_ne!(scene.keys().board().layer, Layer::Voice);
    scene.set_face(Face::Ready, 1000);
    scene.set_fixing(None, 60);
    scene.set_face(Face::Blocked { reason: "모델", fix: true }, 0);
    assert!(!shown(&scene));
}

#[test]
fn a_fixed_text_can_be_restored() {
    for copied in [false, true] {
        let mut scene = open(TEXT, true);
        scene.set_copied(copied);
        scene.set_undo(true);
        assert!(has(&press(&mut scene, Target::Undo, 0, 30), &Order::Undo));
        scene.set_fixed(Some("금요일로 바꿈".to_owned()), 0);
        let orders = press(&mut scene, Target::Undo, 0, 30);
        assert!(has(&orders, &Order::Unfix) && !has(&orders, &Order::Undo));
        // 다 되돌리면 그 자리가 빈다. 거듭 누른 손가락이 받아쓴 글을 지우지 않는다.
        scene.set_fixed(None, 0);
        scene.set_undo(false);
        let (x, y) = scene.undo_button().center();
        scene.down(0, x, y, 1100);
        scene.up(0, x, y, 1150);
        let orders = scene.take_orders();
        assert!(!orders.iter().any(|order| matches!(order, Order::Undo | Order::Unfix | Order::Type(_))), "{orders:?}");
        scene.set_undo(true);
        assert!(has(&press(&mut scene, Target::Undo, 0, 30), &Order::Undo));
        // 알림은 고리의 밖에 있으므로 그동안에도 되돌릴 수 있다.
        scene.notify("'회의'를 찾지 못했습니다".to_owned(), 0);
        assert!(scene.nodes(0).iter().any(|node| node.target == Target::Undo));
        assert!(scene.wake().is_some());
        scene.tick(5000);
        assert!(rect(&scene, Target::Undo, 5000).w > 0.0);
        // 다시 받아쓰면 되돌릴 수 없다.
        scene.set_fixed(Some("금요일로 바꿈".to_owned()), 0);
        scene.set_face(LISTENING, 0);
        scene.set_face(Face::Ready, 1000);
        assert!(!scene.nodes(2000).iter().any(|node| node.target == Target::Undo));
    }
}

#[test]
fn a_finger_meant_for_the_bar_starts_nothing() {
    for ordered in [true, false] {
        let mut scene = open(TEXT, true);
        scene.set_fixable(true, true);
        if ordered {
            scene.set_fixing(Some(Caption::Target("목요일".to_owned())), 0);
        }
        scene.set_face(LISTENING, 0);
        scene.take_renamed(0);
        let [discard, middle] = [rect(&scene, Target::Discard, 1000).center(), (180.0, 88.0)];
        scene.set_fixing(None, 1000);
        scene.set_face(Face::Ready, 1000);
        scene.take_renamed(1000);
        // 버리기를 두 번 눌렀거나, 스스로 끝난 직후에 눌렀다.
        let mut touch = |(x, y): (f32, f32), now| {
            scene.down(0, x, y, now);
            scene.up(0, x, y, now + 30);
            scene.take_orders()
        };
        assert!(!has(&touch(discard, 1100), &Order::Fix));
        // 보통 받아쓰기는 멈추자마자 이어서 말할 수 있다.
        assert_eq!(has(&touch(middle, 1200), &Order::Listen), !ordered);
        scene.tick(1500);
        assert!(has(&press(&mut scene, Target::Fix, 1600, 30), &Order::Fix));
        assert!(has(&press(&mut scene, Target::Mic, 1700, 30), &Order::Listen));
    }
}

#[test]
fn a_double_tap_on_the_bar_does_not_listen_again() {
    let mut scene = open(TEXT, true);
    scene.set_face(LISTENING, 0);
    let (x, y) = (180.0, 88.0);
    let tap = |scene: &mut Scene, now| {
        scene.down(0, x, y, now);
        scene.up(0, x, y, now + 40);
        scene.take_orders()
    };
    assert!(has(&tap(&mut scene, 1000), &Order::Stop));
    // 말한 것이 없으면 전사할 것도 없어 바로 처음으로 돌아온다.
    scene.set_face(Face::Ready, 1080);
    assert!(!has(&tap(&mut scene, 1200), &Order::Listen));
    assert!(has(&tap(&mut scene, 1700), &Order::Listen));
}

#[test]
fn a_double_tap_on_a_starting_button_keeps_listening() {
    for (target, order) in [(Target::Mic, Order::Listen), (Target::Fix, Order::Fix)] {
        let mut scene = open(TEXT, true);
        scene.set_fixable(true, true);
        let (x, y) = rect(&scene, target, 0).center();
        let tap = |scene: &mut Scene, now| {
            scene.down(0, x, y, now);
            scene.up(0, x, y, now + 40);
            scene.take_orders()
        };
        let ends = |orders: &[Order]| has(orders, &Order::Stop) || has(orders, &Order::Discard);
        scene.take_renamed(0);
        assert!(has(&tap(&mut scene, 0), &order));
        // 마이크 버튼은 같은 자리가 완료로 바뀐다. 고치기 버튼의 자리에는 아무것도 없다.
        scene.set_face(LISTENING, 60);
        scene.take_renamed(60);
        assert!(!ends(&tap(&mut scene, 180)), "{target:?}");
        assert_eq!(ends(&tap(&mut scene, 700)), target == Target::Mic);
    }
}

/// 추천을 누르려는 순간 손이 바뀐 것을 알아내거나 휴대폰을 휙 돌려 마이크가 그 자리로 왔다. 바로 누른 것은 받지 않는다.
#[test]
fn a_finger_going_for_a_word_does_not_listen_when_the_microphone_comes() {
    for (flicked, side) in [(false, 1.0), (false, -1.0), (true, 1.0), (true, -1.0)] {
        for (late, listens) in [(200, false), (400, true)] {
            let mut scene = gripped(Grip::Auto, false);
            scene.set_gestures(Gestures { grip: Grip::Auto, flick: true, ..Gestures::default() }, 0);
            let mut now = 1000;
            type_with(&mut scene, &mut now, side);
            tap_key(&mut scene, &mut now, Code::Char('ㅂ'), 0.5);
            let (mic, mut before) = (rect(&scene, Target::Mic, now), Vec::new());
            let word = ['ㅂ', 'ㅐ', 'ㄷ', 'ㅑ', 'ㅈ'].map(Code::Char).into_iter().chain([Code::Space]);
            for code in word.cycle().take(100) {
                scene.take_renamed(now);
                before = scene.nodes(now);
                if flicked {
                    now += 2000;
                    scene.flick(Side::Left, now);
                } else {
                    tap_key(&mut scene, &mut now, code, 0.5 - 0.35 * side);
                }
                if rect(&scene, Target::Mic, now) != mic {
                    break;
                }
            }
            scene.take_renamed(now);
            scene.take_orders();
            let (x, y) = rect(&scene, Target::Mic, now).center();
            let was = before.iter().find(|node| node.rect.contains(x, y)).map(|node| node.target);
            assert!(matches!(was, Some(Target::Suggestion(_))), "{flicked} {side} {was:?}");
            scene.down(0, x, y, now + late);
            assert_eq!(!scene.take_orders().is_empty(), listens, "{flicked} {side} {late}");
        }
    }
}

#[test]
fn a_late_finger_does_not_stop_the_order_just_given() {
    // 완료를 두 번 눌렀거나, 지시가 스스로 끝난 직후에 막대를 눌렀다. 그 자리는 이미 "멈추기"다.
    for pressed in [true, false] {
        let mut scene = open(TEXT, true);
        scene.set_fixable(true, false);
        scene.set_fixing(Some(Caption::Target("내일 봐".to_owned())), 0);
        scene.set_face(LISTENING, 0);
        scene.take_renamed(0);
        let tap = |scene: &mut Scene, now| {
            scene.down(0, 180.0, 88.0, now);
            scene.up(0, 180.0, 88.0, now + 40);
            scene.take_orders()
        };
        if pressed {
            assert!(has(&tap(&mut scene, 1000), &Order::Stop));
        }
        scene.set_face(Face::Ready, 1080);
        scene.think("공손하게".to_owned(), 1080);
        scene.take_renamed(1080);
        assert!(!has(&tap(&mut scene, 1200), &Order::Cease), "{pressed}");
        scene.tick(1600);
        assert!(has(&tap(&mut scene, 1700), &Order::Cease), "{pressed}");
    }
}

#[test]
fn a_finger_beside_the_board_types_nothing() {
    // 가로로 든 태블릿과 휴대폰에서는 판이 가운데에만 있다.
    for (width, screen) in [(1318.0, 824.0), (780.0, 360.0)] {
        for voice in [false, true] {
            let mut scene = open(TEXT, voice);
            scene.resize(Shape { width, screen, ..SHAPE });
            let keys: Vec<Rect> = scene.nodes(0).into_iter().filter(|node| node.types).map(|node| node.rect).collect();
            let left = keys.iter().fold(f32::MAX, |left, key| left.min(key.x));
            let right = keys.iter().fold(0.0_f32, |right, key| right.max(key.x + key.w));
            assert!(left > 50.0 && width - right > 50.0, "{left} {right}");
            for (index, y) in keys.iter().map(|key| key.center().1).enumerate() {
                let now = index as u64 * 5000;
                for x in [10.0, width - 10.0] {
                    scene.down(0, x, y, now);
                    scene.tick(now + 1500);
                    scene.up(0, x, y, now + 3000);
                    assert_eq!(scene.take_orders(), [], "{x} {y}");
                }
                if voice {
                    // 음성 판의 키는 가운데의 고리에 있다.
                    continue;
                }
                // 끝의 키에서 조금 벗어난 곳은 그 키를 누른 것으로 본다.
                scene.down(0, right + 10.0, y, now + 4000);
                scene.up(0, right + 10.0, y, now + 4030);
                assert!(!scene.take_orders().is_empty(), "{y}");
            }
        }
    }
}

fn card() -> Card {
    Card { text: "내일 봬요.".to_owned(), parts: Vec::new(), note: None }
}

#[test]
fn thinking_can_be_stopped() {
    let mut scene = open(TEXT, true);
    scene.set_fixable(true, false);
    scene.think("공손하게".to_owned(), 0);
    assert!(scene.wake().is_some_and(|wake| wake <= 200));
    scene.take_dirty();
    scene.set_opening(true);
    assert!(scene.take_dirty());
    let targets: Vec<Target> = scene.nodes(1000).iter().filter(|node| !node.types).map(|node| node.target).collect();
    assert_eq!(targets, [Target::Board, Target::Cease]);
    assert!(has(&press(&mut scene, Target::Cease, 1000, 30), &Order::Cease));
    scene.rest(1050);
    // 두 번 눌러도 마이크가 켜지지 않는다.
    let (x, y) = (180.0, 88.0);
    scene.down(0, x, y, 1200);
    scene.up(0, x, y, 1230);
    assert!(!has(&scene.take_orders(), &Order::Listen));
    assert_eq!(scene.wake(), None);
    // 글자 판을 열어도 멈출 수 있다.
    let mut scene = open(TEXT, false);
    scene.think("공손하게".to_owned(), 0);
    assert!(rect(&scene, Target::Cease, 1000).y < 44.0);
}

#[test]
fn an_answer_is_shown_beside_the_buttons() {
    let mut scene = open(TEXT, true);
    scene.set_fixable(true, false);
    scene.set_fixed(Some("LFM3 1.2초".to_owned()), 0);
    scene.show_card(Some(card()), 0);
    let [text, mic, fix] = [Target::Card, Target::Mic, Target::Fix].map(|target| rect(&scene, target, 1000));
    assert!(text.x + text.w <= mic.x && text.x + text.w <= fix.x && mic.h >= 44.0 && fix.h >= 34.0);
    scene.nodes(0);
    assert!(has(&press(&mut scene, Target::Undo, 1000, 30), &Order::Unfix));
    // 새로 말하면 치운다.
    assert!(has(&press(&mut scene, Target::Mic, 1000, 30), &Order::Listen));
    scene.set_face(LISTENING, 1100);
    scene.set_face(Face::Ready, 3000);
    assert!(!scene.nodes(4000).iter().any(|node| node.target == Target::Card));
}

#[test]
fn a_doubtful_answer_can_be_undone_at_once() {
    let mut scene = open(TEXT, true);
    scene.set_fixable(true, false);
    scene.set_fixed(Some("LFM3 1.2초".to_owned()), 0);
    scene.show_card(Some(card().with_note(Some("금액이 바뀌었을 수 있습니다: 3만 원 → 5만 원".to_owned()))), 0);
    // 묻지 않으므로 다른 버튼을 그대로 쓸 수 있다.
    let shown = |scene: &Scene, target| scene.nodes(1000).iter().any(|node| node.target == target);
    assert!([Target::Card, Target::Mic, Target::Fix, Target::Undo].into_iter().all(|target| shown(&scene, target)));
    assert!(has(&press(&mut scene, Target::Undo, 1000, 30), &Order::Unfix));
    let erase = key(&mut scene, Code::Delete);
    assert!(press(&mut scene, erase, 2000, 30).iter().any(|order| matches!(order, Order::Type(_))));
}

/// 듣는 동안에는 쉬며 정리한 글이 있을 때만 되돌리기 버튼이 보이고, 눌러도 듣기는 이어진다.
#[test]
fn what_was_arranged_while_listening_can_be_undone() {
    let mut scene = open(TEXT, true);
    let shown = |scene: &Scene| scene.nodes(9000).iter().any(|node| node.target == Target::Undo);
    scene.set_undo(true);
    assert!(shown(&scene));
    assert!(has(&press(&mut scene, Target::Mic, 1000, 30), &Order::Listen));
    scene.set_face(LISTENING, 1100);
    scene.set_undo(true);
    // 문장마다 다듬은 것은 말이 끝난 뒤에 되돌린다.
    scene.set_tidied(true, 5000);
    assert!(!shown(&scene));
    scene.set_paused(true);
    assert!(shown(&scene));
    let orders = press(&mut scene, Target::Undo, 9000, 30);
    assert!(has(&orders, &Order::Untidy) && !has(&orders, &Order::Stop), "{orders:?}");
    // 다시 말하기 시작하면 되돌릴 수 없어 사라지고, 그 자리에 지우기 버튼이 나오지 않는다.
    scene.set_tidied(false, 9100);
    assert!(!shown(&scene));
    // 자판을 열면 막대가 그 줄을 쓴다.
    scene.set_tidied(true, 9200);
    scene.keys.show(Layer::Symbols);
    assert!(!shown(&scene));
}

#[test]
fn a_card_stays_inside_every_screen() {
    let shapes = [
        SHAPE,
        Shape { width: 780.0, insets: [32.0, 24.0, 0.0], screen: 360.0, ..SHAPE },
        Shape { width: 740.0, screen: 850.0, font: 2.0, ..SHAPE },
        Shape { width: 280.0, screen: 653.0, ..SHAPE },
    ];
    for shape in shapes {
        let mut scene = open(TEXT, true);
        scene.resize(shape);
        scene.set_fixable(true, false);
        scene.show_card(Some(card()), 0);
        let nodes = scene.nodes(1000);
        let shown = [Target::Card, Target::Mic, Target::Fix, Target::Speech, Target::Board];
        let above: Vec<Rect> = nodes.iter().filter(|node| shown.contains(&node.target)).map(|node| node.rect).collect();
        assert_eq!(above.len(), shown.len(), "{shape:?}");
        for (i, a) in above.iter().enumerate() {
            assert!(
                a.x >= shape.insets[0] && a.x + a.w <= shape.width - shape.insets[1] && a.w >= 24.0 && a.h >= 24.0,
                "{a:?}"
            );
            for b in &above[i + 1..] {
                // 둥근 버튼이므로 모서리는 겹칠 수 있다.
                let near = |a: f32, b: f32| a <= b + a.min(24.0);
                let apart =
                    near(a.x + a.w, b.x) || near(b.x + b.w, a.x) || near(a.y + a.h, b.y) || near(b.y + b.h, a.y);
                assert!(apart, "{a:?} and {b:?} of {shape:?}");
            }
        }
    }
}

#[test]
fn a_notice_can_wait_until_what_is_shown_was_read() {
    let until = |scene: &Scene| scene.notice.as_ref().map(|(_, until)| *until);
    let text = || "뒤가 빠졌거나 틀렸을 수 있습니다".to_owned();
    // 보이는 것이 없으면 바로 보인다.
    let mut scene = open(TEXT, true);
    scene.tell_after(text(), 1000);
    assert_eq!(until(&scene), Some(5000));
    // 고친 글을 보여 주는 카드가 먼저다.
    let mut scene = open(TEXT, true);
    scene.show_card(Some(card()), 0);
    scene.tell_after(text(), 1000);
    assert_eq!((until(&scene), scene.wake()), (None, Some(5000)));
    scene.tick(5000);
    assert_eq!(until(&scene), Some(9000));
    scene.tick(9000);
    assert!(!scene.is_notifying());
    // 앞의 알림이 있으면 그 뒤에 보인다.
    scene.notify("앞의 알림".to_owned(), 10_000);
    scene.tell_after(text(), 11_000);
    scene.tick(14_000);
    assert_eq!(scene.take_notice(), Some(text()));
    // 기다리는 동안 다시 말하면 말이 끝난 뒤에 보이고, 다른 입력란이 열리면 버린다.
    let mut scene = open(TEXT, false);
    scene.notify("앞의 알림".to_owned(), 0);
    scene.tell_after(text(), 1000);
    scene.set_face(Face::Listening { since: 0, unheard: None }, 2000);
    scene.tick(5000);
    assert_eq!(until(&scene), None);
    scene.set_face(Face::Ready, 8000);
    assert_eq!(until(&scene), Some(12_000));
    scene.show_card(Some(card()), 13_000);
    scene.clear_notice();
    scene.tell_after(text(), 13_000);
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, true);
    assert!(!scene.is_notifying());
}

#[test]
fn a_note_is_read_with_the_text() {
    let mut scene = open(TEXT, true);
    scene.show_card(Some(card().with_note(Some("이름을 확인해 주세요".to_owned()))), 0);
    let node = scene.nodes(1000).into_iter().find(|node| node.target == Target::Card).expect("the card is shown");
    assert_eq!(node.label, "고친 글, 이름을 확인해 주세요, 내일 봬요.");
}

#[test]
fn a_notice_can_outlive_the_field_that_showed_it() {
    let mut scene = open(TEXT, true);
    scene.notify("화면이 바뀌어 지시를 버렸습니다".to_owned(), 0);
    let notice = scene.take_notice();
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, true);
    assert_eq!((scene.wake(), scene.take_notice()), (None, None));
    // 다시 보이면 처음부터 센다. 돌리는 동안에는 키보드가 보이지 않는다.
    scene.notify(notice.expect("it was shown"), 3000);
    assert_eq!(scene.wake(), Some(7000));
}

#[test]
fn a_notice_hidden_while_listening_is_shown_afterwards() {
    let listening = Face::Listening { since: 0, unheard: None };
    // 자판에서는 막대가 가린다. 음성 판에서는 가리지 않으므로 바로 보인다.
    for (voice, at) in [(false, 9000), (true, 1000)] {
        let mut scene = open(TEXT, voice);
        scene.set_face(listening.clone(), 0);
        scene.tell("모델 파일이 깨져 지웠습니다".to_owned(), 1000);
        assert!(scene.is_notifying());
        assert_eq!(scene.notice.as_ref().map(|(_, until)| *until), voice.then_some(at + 4000));
        scene.set_face(Face::Transcribing, 8000);
        scene.set_face(Face::Ready, 9000);
        assert_eq!(scene.notice.as_ref().map(|(_, until)| *until), Some(at + 4000));
        // 한 번만 보인다.
        scene.clear_notice();
        scene.set_face(listening.clone(), 20_000);
        scene.set_face(Face::Ready, 21_000);
        assert!(!scene.is_notifying());
    }
    // 고칠 말을 듣는 동안에는 음성 판에서도 가린다.
    let mut scene = open(TEXT, true);
    scene.set_face(listening, 0);
    scene.set_fixing(Some(Caption::Target("내일 봐".to_owned())), 0);
    scene.tell("모델 파일이 깨져 지웠습니다".to_owned(), 1000);
    assert_eq!(scene.take_notice(), None);
    scene.set_face(Face::Ready, 9000);
    assert!(scene.take_notice().is_some());
}

#[test]
fn a_field_opened_again_does_not_keep_thinking() {
    let mut scene = open(TEXT, true);
    scene.think("공손하게".to_owned(), 0);
    let editor = || Editor::from_editor(TEXT, 0);
    scene.open(editor(), "", START, Enter::Line, true);
    assert_eq!(scene.wake(), None);
    assert!(!scene.nodes(1000).iter().any(|node| node.target == Target::Cease));
    // 전사를 기다리는 점은 입력란이 다시 열려도 움직인다.
    scene.set_face(LISTENING, 0);
    scene.set_face(Face::Transcribing, 100);
    scene.open(editor(), "", START, Enter::Line, true);
    assert!(scene.wake().is_some());
}

#[test]
fn thinking_ends_whoever_clears_it() {
    let mut scene = open(TEXT, true);
    scene.think("공손하게".to_owned(), 0);
    // 글을 쳐서 고칠 글이 없어지면 앱은 듣던 것부터 치운다.
    scene.set_fixing(None, 0);
    scene.rest(100);
    assert_eq!(scene.wake(), None);
    let mic = rect(&scene, Target::Mic, 5000);
    assert!(mic.w > 90.0 && mic.h > 90.0, "{mic:?}");
}

#[test]
fn an_answer_leaves_the_letters_alone() {
    // 자판에서 시켰으면 답이 와도 판을 바꾸지 않아 치던 글자가 그대로 들어간다. 확인할 것이 있을 때만 알린다.
    let mut scene = open(TEXT, false);
    scene.think("공손하게".to_owned(), 0);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    let (x, y) = rect(&scene, letter, 1500).center();
    scene.down(0, x, y, 1500);
    scene.show_card(Some(card()), 1600);
    scene.set_fixed(Some("모델 4초".to_owned()), 1600);
    scene.up(0, x, y, 1700);
    assert_eq!((typed(&scene.take_orders()).as_str(), scene.choice()), ("ㅎ", Some(false)));
    assert!(!scene.thinks() && scene.card_shown().is_none() && !scene.is_notifying());
    assert!(scene.nodes(3000).iter().any(|node| node.target == Target::Undo));
    scene.show_card(Some(Card { note: Some("금액이 바뀌었을 수 있습니다".to_owned()), ..card() }), 4000);
    assert!(scene.is_notifying());
    // 음성 판에서는 바뀐 곳을 카드로 보여 준다.
    let mut scene = open(TEXT, true);
    scene.show_card(Some(card()), 0);
    assert!([Target::Card, Target::Mic].iter().all(|target| scene.nodes(3000).iter().any(|n| n.target == *target)));
}

#[test]
fn the_reason_is_read_before_the_app_opens() {
    let mut scene = open(TEXT, false);
    scene.set_face(Face::Blocked { reason: "마이크 권한이 필요합니다", fix: true }, 0);
    for (start, held) in [(1000, 30), (11_000, 700)] {
        assert!(!has(&press(&mut scene, Target::Mic, start, held), &Order::OpenApp(true)));
        assert!(scene.nodes(start + 2000).iter().any(|node| node.label.contains("마이크 권한이 필요합니다")));
        assert!(has(&press(&mut scene, Target::Ask, start + 2000, 30), &Order::OpenApp(true)));
    }
}

/// 적은 글과 그 자리만 모으는 그림판. 글자의 폭은 한글이면 크기만큼, 나머지는 그보다 좁다.
#[derive(Default)]
struct Texts(Vec<(String, (f32, f32), f32)>);

impl Canvas for Texts {
    fn round_rect(&mut self, _: Rect, _: f32, _: Color) {}

    fn shape(&mut self, _: &[Step], _: f32, _: Color) {}

    fn icon(&mut self, _: Icon, _: (f32, f32), _: f32, _: Color) {}

    fn picture(&mut self, _: Rect, _: f32, _: f32) {}

    fn text(&mut self, text: &str, at: (f32, f32), _: Align, kind: Type, _: Color) {
        let wide = self.width(text, kind);
        self.0.push((text.to_owned(), at, wide));
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        text.chars().map(|c| if c.is_ascii() { 0.62 } else { 1.0 } * kind.size).sum()
    }

    fn clipped(&mut self, _: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        draw(self);
    }
}

/// 그린 것마다 가운데의 자리와 모양을 모으는 그림판.
#[derive(Default)]
struct Strokes(Vec<((f32, f32), String)>);

impl Canvas for Strokes {
    fn round_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.0.push((rect.center(), format!("면 {rect:?} {radius} {:08x}", color.0)));
    }

    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, color: Color) {
        self.0.push((center, format!("그림 {icon:?} {center:?} {size} {:08x}", color.0)));
    }

    fn shape(&mut self, steps: &[Step], round: f32, color: Color) {
        let Some(Step::Move(x, y)) = steps.first() else { return };
        self.0.push(((*x, *y), format!("꼴 {steps:?} {round} {:08x}", color.0)));
    }

    fn picture(&mut self, rect: Rect, radius: f32, _: f32) {
        self.0.push((rect.center(), format!("사진 {rect:?} {radius}")));
    }

    fn text(&mut self, text: &str, at: (f32, f32), _: Align, kind: Type, color: Color) {
        self.0.push((at, format!("글 {text} {at:?} {} {:08x}", kind.size, color.0)));
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        Texts::default().width(text, kind)
    }

    fn clipped(&mut self, _: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        draw(self);
    }
}

#[test]
fn the_letters_change_without_the_keys_blinking() {
    const SYMBOLS: Code = Code::Layer(Layer::Symbols);
    const MORE: Code = Code::Layer(Layer::More);
    let order =
        [Code::Language, SYMBOLS, MORE, SYMBOLS, Code::Letters, SYMBOLS, Code::Language, SYMBOLS, MORE, Code::Language];
    // 글, 이메일, 주소를 적는 칸을 숫자 줄이 있을 때와 없을 때 본다.
    for (input_type, numbers) in [(TEXT, true), (TEXT, false), (0x21, true), (0x11, true), (0x11, false)] {
        let mut scene = open(input_type, false);
        scene.set_number_row(numbers);
        let mut now = 1000;
        for code in order {
            let before = scene.keys().board().layer;
            let target = key(&mut scene, code);
            let place = rect(&scene, target, now);
            press(&mut scene, target, now, 30);
            let (after, board) = (scene.keys().board().layer, scene.board());
            assert_ne!(before, after);
            // 누른 키는 놓을 때 움직이므로 뺀다.
            let mut drawn = |at: u64| {
                let mut strokes = Strokes::default();
                scene.draw(&mut strokes, at);
                let holds = |rect: Rect, (x, y): (f32, f32)| {
                    (rect.x..rect.x + rect.w).contains(&x) && (rect.y..rect.y + rect.h).contains(&y)
                };
                let keys = strokes.0.into_iter().filter(|(at, _)| holds(board, *at) && !holds(place, *at));
                keys.map(|(_, stroke)| stroke).collect::<Vec<_>>()
            };
            let frames: Vec<_> = (now + 30..now + 700).step_by(16).map(&mut drawn).collect();
            let settled = drawn(now + 2000);
            assert!(settled.len() > 60, "{settled:?}");
            // 글자만 짧게 바뀐다. 키의 바탕은 옅어지거나 없어지지 않아 깜박이지 않는다.
            let caps = |strokes: &[String]| {
                let solid = strokes.iter().filter(|stroke| stroke.starts_with('면'));
                let colors = solid.filter_map(|stroke| stroke.rsplit(' ').next());
                colors.filter(|color| !color.starts_with("00") && *color != "0").map(str::to_owned).collect::<Vec<_>>()
            };
            for (i, frame) in frames.iter().enumerate() {
                let caps = caps(frame);
                assert!(
                    caps.iter().all(|color| color.len() == 8 && color.starts_with("ff")),
                    "{before:?} -> {after:?}, frame {i}: {caps:?}"
                );
                assert!(i < 16 || *frame == settled, "{before:?} -> {after:?}, frame {i}");
            }
            now += 3000;
        }
    }
}

#[test]
fn the_names_of_keys_stay_inside_the_keys() {
    for (width, font) in [(320.0, 1.3), (320.0, 1.0), (360.0, 1.3), (411.0, 1.0)] {
        let mut scene = open(TEXT, false);
        scene.resize(Shape { width, font, ..SHAPE });
        for (code, name) in [(Code::Language, "한/영"), (Code::Layer(Layer::Symbols), "!#1")] {
            let target = key(&mut scene, code);
            // 그린 키는 누를 수 있는 자리보다 양옆이 2.5dp씩 좁다.
            let cap = rect(&scene, target, 1000).inset(2.5);
            let mut texts = Texts::default();
            scene.draw(&mut texts, 1000);
            let (_, at, wide) = texts.0.iter().find(|(text, ..)| text == name).expect("the name is drawn");
            assert!(
                at.0 - wide / 2.0 >= cap.x && at.0 + wide / 2.0 <= cap.x + cap.w,
                "{name} {width} {font}: {wide} in {cap:?}"
            );
        }
    }
}

#[test]
fn every_notice_fits_the_strip() {
    // 한글은 글자의 크기만큼, 나머지는 그보다 좁다. 휴대폰의 글꼴에서는 이보다 조금 좁다.
    let mut width = |text: &str, size: f32| {
        let wide = |c: char| {
            if c == ' ' {
                0.3
            } else if c.is_ascii() {
                0.62
            } else {
                1.0
            }
        };
        text.chars().map(|c| wide(c) * size).sum::<f32>()
    };
    // 자판에서는 마이크 버튼의 왼쪽까지만 쓰므로 조금 작아질 수 있다.
    let rooms = [true, false].map(|voice| {
        let scene = open(TEXT, voice);
        if !voice {
            return scene.tail() - scene.lead() - 4.0;
        }
        // 음성 판에서는 맨 아래의 줄에 적는다.
        scene.status_room().w - 28.0
    });
    let least = 11.0;
    let misses = [
        Miss::Silent,
        Miss::Unread,
        Miss::Missing("다음 주 목요일 오후 세 시".to_owned()),
        Miss::Repeated(12),
        Miss::Moved,
        Miss::Empty,
        Miss::Unreadable,
        Miss::Refused,
        Miss::Cut,
        Miss::Unanswered,
        Miss::Unsure,
        Miss::Turned,
        Miss::NoWriter,
        Miss::TooLong,
        Miss::Unchanged,
        Miss::Late,
        Miss::Nothing,
    ];
    let failures = [
        Failure::NoModel,
        Failure::Damaged,
        Failure::Suspect,
        Failure::Newer,
        Failure::Outdated,
        Failure::NoMemory,
        Failure::Stopped,
        Failure::TooLong,
        Failure::Broken(String::new()),
    ];
    // 앱의 다른 곳에서 알리는 글. 키보드가 열려 있으면 여기에도 나온다.
    let others = [
        "마이크 권한이 없어 받아쓰기를 시작할 수 없습니다",
        "저장 공간이 부족해 기록을 저장하지 못했습니다. 앱으로 돌아오면 다시 저장합니다",
        "저장 공간이 부족해 화자의 이름을 저장하지 못했습니다. 공간을 비운 뒤 다시 적어 주세요",
        "저장 공간이 부족합니다. 12.3 GB를 더 비워 주세요",
        "NPU로 실행하던 중 앱이 종료되어 모델을 CPU로 엽니다",
        "세 번 열지 못해 NPU를 쓰지 않습니다. 모델 목록에서 다시 검증하세요",
        "인터넷 연결이 끊겨 받기를 멈췄습니다. 앱을 열면 이어 받습니다",
        "Wi-Fi가 없어 받기를 멈췄습니다. 앱을 열면 이어 받습니다",
        "답이 도중에 끊겼습니다",
    ];
    let english = within(Locale::English, || misses.iter().map(Miss::text).collect::<Vec<_>>());
    let texts = misses.iter().map(Miss::text).chain(failures.iter().map(|failure| failure.text().to_owned()));
    for text in texts.chain(others.map(str::to_owned)).chain(english) {
        for room in rooms {
            let (size, first, rest) = two_lines(&text, room, &mut width);
            assert!(width(first, size) <= room && width(rest, size) <= room, "{room}: {first} / {rest}");
            assert_eq!(format!("{first} {rest}").trim_end(), text);
            // 할 일을 알리는 글은 작아지지 않는다.
            assert!(size >= least || text.contains("저장"), "{text}: {size}");
        }
    }
}

#[test]
fn a_tidied_text_is_reverted_before_it_is_removed() {
    let undo = |scene: &Scene, now| scene.nodes(now).into_iter().find(|node| node.target == Target::Undo);
    for copied in [false, true] {
        let mut scene = open(TEXT, true);
        scene.set_copied(copied);
        scene.set_undo(true);
        let place = rect(&scene, Target::Undo, 0);
        scene.set_tidied(true, 0);
        // 이름만 바뀐다. 말하는 언어의 버튼은 그대로 있다.
        let node = undo(&scene, 1000).expect("it can be reverted");
        assert_eq!((node.rect, node.label.as_str()), (place, "정리하기 전으로 되돌리기"));
        assert!(scene.nodes(1000).iter().any(|node| node.target == Target::Speech));
        // 거듭 눌러도 한 번만 되돌리고, 말한 글을 지우거나 붙여넣지 않는다.
        let (orders, last) =
            tap_on(&mut scene, Target::Undo, 5, |scene: &mut Scene, now: u64| scene.set_tidied(false, now));
        assert_eq!(orders.iter().filter(|order| **order == Order::Untidy).count(), 1, "{orders:?}");
        assert!(!orders.iter().any(|order| matches!(order, Order::Undo | Order::Unfix | Order::Type(_))), "{orders:?}");
        // 그만 누르고 1초가 지나면 지우기가 나온다.
        scene.tick(last + 900);
        assert_eq!(undo(&scene, last + 900), None);
        assert!(scene.wake().is_some());
        scene.tick(last + 1100);
        let node = undo(&scene, last + 1100).expect("the speech can be removed");
        assert_eq!((node.rect, node.label.as_str()), (place, "받아쓴 글 지우기"));
        assert!(has(&press(&mut scene, Target::Undo, last + 1200, 30), &Order::Undo));
    }
}

#[test]
fn a_tidied_text_is_reverted_on_the_letter_board() {
    let find = |scene: &Scene, target, now| scene.nodes(now).into_iter().find(|node| node.target == target);
    for (width, font) in [(320.0, 1.0), (320.0, 1.3), (360.0, 1.0), (360.0, 1.3), (412.0, 1.0), (780.0, 1.3)] {
        for (copied, emojis) in [(false, true), (true, true), (false, false), (true, false)] {
            let mut scene = open(TEXT, false);
            scene.resize(Shape { width, font, ..SHAPE });
            scene.set_emojis(emojis);
            scene.set_copied(copied);
            // 받아쓴 글을 지우는 버튼은 음성 판에만 있다.
            scene.set_undo(true);
            assert_eq!(find(&scene, Target::Undo, 0), None);
            scene.set_tidied(true, 0);
            let node = find(&scene, Target::Undo, 1000).expect("it can be reverted");
            assert_eq!(node.label, "정리하기 전으로 되돌리기");
            // 이모지 버튼까지 있으면 좁은 화면에서는 붙여넣기가 가운데의 마이크 버튼과 겹치므로 두지 않는다.
            assert_eq!(find(&scene, Target::Paste, 1000).is_some(), copied && (!emojis || width > 400.0));
            let mut end = 0.0;
            for node in scene.nodes(1000).into_iter().filter(|node| node.rect.y < 44.0 && !node.types) {
                let Rect { x, w, .. } = node.rect;
                assert!(x >= end - 0.1 && w >= 44.0 && x + w <= width, "{width} {font} {copied}: {node:?}");
                end = x + w;
            }
            // 거듭 눌러도 한 번만 되돌리고, 그 자리에 제안이나 붙여넣기가 바로 나오지 않는다.
            let (orders, last) =
                tap_on(&mut scene, Target::Undo, 5, |scene: &mut Scene, now: u64| scene.set_tidied(false, now));
            assert_eq!(orders.iter().filter(|order| **order == Order::Untidy).count(), 1, "{orders:?}");
            assert!(!orders.iter().any(|order| matches!(order, Order::Undo | Order::Type(_))), "{orders:?}");
            assert_eq!(find(&scene, Target::Paste, last + 900), None);
            scene.tick(last + 1100);
            assert_eq!(find(&scene, Target::Paste, last + 1100).is_some(), copied);
            assert_eq!(find(&scene, Target::Undo, last + 1100), None);
        }
    }
    // 글을 고르면 고치기 버튼에 자리를 내어 준다.
    let mut scene = open(TEXT, false);
    scene.set_tidied(true, 0);
    scene.set_fixable(true, true);
    assert!(find(&scene, Target::Undo, 1000).is_none() && find(&scene, Target::Fix, 1000).is_some());
}

/// 정리한 글을 넣고 확인하기 전에는 되돌리기가 나올 자리를 눌러도 말한 글을 지우지 않는다.
#[test]
fn nothing_can_be_pressed_before_a_tidied_text_is_seen() {
    let find = |scene: &Scene, target| scene.nodes(1000).into_iter().find(|node| node.target == target);
    for (voice, font, lands) in [false, true]
        .into_iter()
        .flat_map(|voice| [(1.0, true), (1.0, false), (1.3, true)].map(|(font, lands)| (voice, font, lands)))
    {
        let mut scene = open(TEXT, voice);
        scene.resize(Shape { width: 320.0, font, ..SHAPE });
        scene.set_undo(true);
        assert_eq!(find(&scene, Target::Undo).is_some(), voice);
        scene.set_landing(true, 1000);
        assert_eq!(find(&scene, Target::Undo), None);
        let (x, y) = scene.undo_button().center();
        scene.down(0, x, y, 1000);
        scene.up(0, x, y, 1030);
        assert!(!scene.take_orders().iter().any(|order| !matches!(order, Order::Tap(_))), "{voice} {font}");
        if lands {
            // 확인하면 비워 둔 자리에 버튼이 나온다.
            scene.set_tidied(true, 1000);
            scene.set_landing(false, 1000);
            let undo = find(&scene, Target::Undo).expect("it can be reverted");
            assert_eq!((undo.rect.center(), undo.label.as_str()), ((x, y), "정리하기 전으로 되돌리기"));
        } else {
            // 들어가지 않았으면 말한 글은 잠시 뒤부터 전처럼 지울 수 있다.
            scene.set_landing(false, 1000);
            assert_eq!(find(&scene, Target::Undo), None);
            scene.tick(1999);
            assert_eq!(find(&scene, Target::Undo), None);
            scene.tick(2000);
            assert_eq!(find(&scene, Target::Undo).is_some(), voice);
        }
    }
}

/// 알림이 위의 줄을 모두 쓰면 그 밑의 제안은 보이지 않는다. 보이지 않는 것은 읽거나 누를 수 없다.
#[test]
fn words_under_a_notice_cannot_be_pressed() {
    let mut scene = open(TEXT, false);
    let letter = key(&mut scene, Code::Char('ㅎ'));
    press(&mut scene, letter, 0, 30);
    let word = scene.nodes(0).into_iter().find(|node| node.target == Target::Suggestion(0)).expect("a word is shown");
    scene.notify("알림".to_owned(), 1000);
    scene.take_orders();
    let (x, y) = word.rect.center();
    scene.down(0, x, y, 1100);
    scene.up(0, x, y, 1150);
    assert!(!scene.take_orders().iter().any(|order| matches!(order, Order::Type(_))));
    assert!(!scene.nodes(1200).iter().any(|node| matches!(node.target, Target::Suggestion(_))));
}

/// 거듭 누른 손가락 때문에 버튼을 비운 자리에서 낱말의 제안이 눌리지 않는다.
#[test]
fn nothing_takes_the_place_while_the_button_is_held_back() {
    let find = |scene: &Scene, target| scene.nodes(0).into_iter().find(|node| node.target == target);
    for lands in [false, true] {
        let mut scene = open(TEXT, false);
        let letter = key(&mut scene, Code::Char('ㅎ'));
        press(&mut scene, letter, 0, 30);
        assert!(find(&scene, Target::Suggestion(0)).is_some());
        scene.set_tidied(true, 500);
        scene.set_tidied(false, 1000);
        scene.set_landing(true, 1000);
        let quiet = |scene: &mut Scene, now| {
            assert_eq!((find(scene, Target::Undo), find(scene, Target::Suggestion(0))), (None, None));
            let (x, y) = scene.undo_button().center();
            scene.down(0, x, y, now);
            scene.up(0, x, y, now + 30);
            assert!(!scene.take_orders().iter().any(|order| !matches!(order, Order::Tap(_))), "{lands}");
        };
        quiet(&mut scene, 1100);
        if lands {
            scene.set_tidied(true, 1200);
            scene.set_landing(false, 1200);
            quiet(&mut scene, 1300);
            scene.tick(2300);
            assert!(find(&scene, Target::Undo).is_some());
        } else {
            // 들어가지 않았으면 누르려던 자리에 제안이 곧바로 나오지 않는다.
            scene.set_landing(false, 1200);
            quiet(&mut scene, 1300);
            scene.tick(2300);
            assert!(find(&scene, Target::Suggestion(0)).is_some());
        }
    }
}

#[test]
fn a_text_tidied_while_listening_can_be_reverted_afterwards() {
    let undo = |scene: &Scene, now| scene.nodes(now).into_iter().find(|node| node.target == Target::Undo);
    let blocked = Face::Blocked { reason: "마이크 권한이 필요합니다", fix: true };
    for after in [&[Face::Ready][..], &[Face::Transcribing, Face::Ready], &[blocked.clone(), Face::Ready], &[blocked]] {
        let mut scene = open(TEXT, true);
        scene.set_face(LISTENING, 0);
        // 마이크를 켠 채 쉬는 동안 모두 확정되었다. 그 뒤로는 알리는 일이 없다.
        scene.set_undo(true);
        scene.set_tidied(true, 1000);
        assert_eq!(undo(&scene, 2000), None);
        for (at, face) in (3000..).step_by(1000).zip(after) {
            scene.set_face(face.clone(), at);
            assert_eq!(undo(&scene, at).is_some(), *face != Face::Transcribing, "{face:?}");
        }
        let node = undo(&scene, 9000).expect("it can be reverted");
        assert_eq!(node.label, "정리하기 전으로 되돌리기");
    }
}

#[test]
fn a_fix_by_order_is_reverted_before_the_tidying() {
    let mut scene = open(TEXT, true);
    scene.set_undo(true);
    scene.set_tidied(true, 0);
    scene.set_fixed(Some("금요일로 바꿈".to_owned()), 0);
    assert!(has(&press(&mut scene, Target::Undo, 1000, 30), &Order::Unfix));
    scene.set_fixed(None, 1000);
    assert!(has(&press(&mut scene, Target::Undo, 3000, 30), &Order::Untidy));
    // 다시 받아쓰거나 다른 칸을 열면 되돌릴 수 없다.
    scene.set_face(LISTENING, 4000);
    scene.set_face(Face::Ready, 5000);
    assert!(!scene.nodes(7000).iter().any(|node| node.target == Target::Undo));
    scene.set_tidied(true, 7000);
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, true);
    assert!(!scene.nodes(8000).iter().any(|node| node.target == Target::Undo));
}

#[test]
fn a_slow_arrangement_is_shown_after_a_second_and_changes_nothing_else() {
    for voice in [true, false] {
        let mut scene = open(TEXT, voice);
        scene.set_copied(true);
        scene.set_undo(true);
        let nodes = scene.nodes(0);
        scene.take_dirty();
        scene.set_arranging(true, 0);
        // 거듭 알려도 처음부터 다시 세지 않는다.
        scene.set_arranging(true, 600);
        assert_eq!(scene.wake(), Some(1000));
        scene.tick(999);
        assert!(!scene.take_dirty() && scene.arranged.at(999) == 0.0);
        scene.tick(1000);
        assert!(scene.take_dirty() && scene.moves(1010));
        assert_eq!((scene.arranged.at(3000), scene.moves(3000)), (1.0, false));
        // 자판의 넓은 마이크 버튼만 글이 나올 자리를 비켜 준다. 오른쪽 끝은 그대로다.
        let fixed = |nodes: &[super::scene::Node]| {
            let ends =
                |node: &super::scene::Node| (node.target == Target::Mic && !voice).then_some(node.rect.x + node.rect.w);
            nodes.iter().map(|node| (node.target, ends(node).ok_or(node.rect))).collect::<Vec<_>>()
        };
        assert_eq!(fixed(&scene.nodes(3000)), fixed(&nodes));
        scene.set_arranging(false, 3000);
        assert!(scene.take_dirty() && scene.arranged.at(3050) > 0.0);
        assert_eq!(scene.arranged.at(5000), 0.0);
    }
    // 1초 안에 끝나거나, 다시 듣거나, 다른 입력란이 열리면 나오지 않는다.
    for end in [
        |scene: &mut Scene| scene.set_arranging(false, 900),
        |scene: &mut Scene| scene.set_face(LISTENING, 900),
        |scene: &mut Scene| scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, true),
    ] {
        let mut scene = open(TEXT, true);
        scene.set_arranging(true, 0);
        end(&mut scene);
        scene.tick(1100);
        assert_eq!(scene.arranged.at(2000), 0.0);
    }
}

#[test]
fn a_field_opened_again_does_not_bring_back_the_erase_button_early() {
    let undo = |scene: &Scene, now| scene.nodes(now).into_iter().find(|node| node.target == Target::Undo);
    let mut scene = open(TEXT, true);
    scene.set_undo(true);
    scene.set_tidied(true, 0);
    let (x, y) = rect(&scene, Target::Undo, 1000).center();
    assert!(has(&press(&mut scene, Target::Undo, 1000, 30), &Order::Untidy));
    scene.set_tidied(false, 1030);
    // 글이 바뀌자 앱이 입력란을 다시 열었거나, 화면이 바뀌어 키보드를 새로 만들었다.
    let mut renewed = open(TEXT, true);
    renewed.take_after(&scene, 1100);
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, true);
    for mut scene in [scene, renewed] {
        // 다시 열리는 동안 누른 것은 닿지 않았다. 열린 때부터 1초를 다시 센다.
        scene.wait_again(1900);
        scene.set_undo(true);
        for now in [2800, 3000, 3200] {
            scene.tick(now);
            assert_eq!(undo(&scene, now), None, "{now}");
            scene.down(0, x, y, now);
            scene.up(0, x, y, now + 40);
            assert!(!has(&scene.take_orders(), &Order::Undo), "{now}");
        }
        // 거듭 누르기를 그치고 1초가 지나면 나온다.
        scene.tick(4300);
        assert!(undo(&scene, 4300).is_some());
    }
}

#[test]
fn swiping_the_space_bar_shows_and_feels_the_next_language() {
    for still in [false, true] {
        let mut scene = open(TEXT, false);
        scene.set_still(still);
        let space = key(&mut scene, Code::Space);
        let (x, y) = rect(&scene, space, 0).center();
        let felt = |scene: &mut Scene| {
            scene.take_orders().iter().filter(|order| **order == Order::Feel(Haptic::Threshold)).count()
        };
        scene.down(0, x, y, 1000);
        scene.drag(0, x + 18.0, y, 1150);
        assert_eq!((felt(&mut scene), scene.switches), (0, false));
        assert!(scene.swipe.at(1150) > 0.0);
        // 넘어가는 자리에서 한 번만 울리고, 되돌아오면 바꾸지 않는다.
        scene.drag(0, x + 22.0, y, 1250);
        scene.drag(0, x + 44.0, y, 1280);
        assert_eq!((felt(&mut scene), scene.switches), (1, true));
        scene.drag(0, x + 10.0, y, 1400);
        assert!(!scene.switches);
        scene.up(0, x + 10.0, y, 1450);
        assert!(typed(&scene.take_orders()).contains(' '));
        assert_eq!(scene.swipe.at(3000), 0.0);
        // 바꾸면 다음 언어의 이름이 있던 자리에서 가운데로 온다. 띄어 쓰지 않는다.
        scene.down(0, x, y, 4000);
        scene.drag(0, x + 30.0, y, 4250);
        let away = scene.swipe.at(4250);
        scene.up(0, x + 30.0, y, 4250);
        assert_eq!(typed(&scene.take_orders()), "");
        assert_eq!(scene.keys().language(), Language::Latin);
        assert!(still || (scene.swipe.at(4250) - (away - 1.0)).abs() < 0.01);
        assert_eq!((scene.swipe.at(6000), scene.switches, scene.moves(6000)), (0.0, false, false));
    }
}

#[test]
fn a_screen_reader_switches_the_language_from_the_space_bar() {
    for switch in Switch::ALL {
        let mut scene = open(TEXT, false);
        scene.set_gestures(Gestures { switch, ..Gestures::default() }, 0);
        let nodes = scene.nodes(0);
        let marked: Vec<_> = nodes.iter().filter(|node| node.switches).map(|node| node.label.as_str()).collect();
        assert_eq!(marked, if switch.swipes() { vec!["띄어쓰기"] } else { vec![] });
        assert_eq!(nodes.iter().any(|node| node.label == "한/영 바꾸기"), switch.has_key());
        scene.switch_language(100);
        assert_eq!(scene.keys().language(), Language::Latin);
        assert_eq!(typed(&scene.take_orders()), "");
    }
}

#[test]
fn layer_keys_open_their_board_wherever_they_are_tapped() {
    for (width, screen) in [(412.0, 915.0), (824.0, 1318.0), (1318.0, 824.0)] {
        for (numbers, back) in [(false, false), (false, true), (true, false), (true, true)] {
            for (fx, fy) in (1..10).flat_map(|a| [2, 5, 8].map(|b| (a as f32 / 10.0, b as f32 / 10.0))) {
                let mut scene = open(TEXT, false);
                scene.set_number_row(numbers);
                scene.resize(Shape { width, insets: [0.0; 3], dp: 1.0, font: 1.0, screen });
                scene.set_cheonjiin(true, 0);
                if back {
                    let symbols = key(&mut scene, Code::Layer(Layer::Symbols));
                    scene.press(symbols, 1000);
                    scene.take_orders();
                }
                let code = if back { Code::Letters } else { Code::Layer(Layer::Symbols) };
                let before = scene.keys().board().layer;
                let target = key(&mut scene, code);
                let r = rect(&scene, target, 5000);
                let (x, y) = (r.x + r.w * fx, r.y + r.h * fy);
                scene.down(0, x, y, 5000);
                scene.drag(0, x + 0.5, y, 5030);
                scene.up(0, x, y, 5060);
                assert_eq!(typed(&scene.take_orders()), "", "{width} {code:?} at {fx}, {fy}");
                assert_ne!(scene.keys().board().layer, before, "{width} {code:?} at {fx}, {fy}");
            }
        }
    }
}

#[test]
fn boards_opened_from_cheonjiin_are_as_narrow() {
    let mut scene = open(TEXT, false);
    scene.resize(Shape { width: 824.0, insets: [0.0; 3], dp: 1.0, font: 1.0, screen: 1318.0 });
    scene.set_cheonjiin(true, 0);
    let narrow = scene.board();
    let mut now = 1000;
    for code in [Code::Layer(Layer::Symbols), Code::Layer(Layer::More), Code::Letters] {
        let target = key(&mut scene, code);
        scene.press(target, now);
        now += 1000;
        assert_eq!(scene.board(), narrow, "{code:?}");
    }
    // 영문 판은 넓다.
    scene.switch_language(now + 1000);
    assert_eq!(scene.board().w, 640.0);
}

#[test]
fn the_microphone_listens_while_only_a_rewrite_is_left() {
    for voice in [true, false] {
        let mut scene = open(TEXT, voice);
        scene.set_face(Face::Transcribing, 0);
        // 아직 보이지 않은 글이 있으면 듣지 않는다.
        for (at, rewriting) in [(2000, false), (4000, true), (6000, false)] {
            scene.set_rewriting(rewriting, 0);
            let (x, y) = rect(&scene, Target::Mic, at).center();
            scene.down(1, x, y, at);
            scene.up(1, x, y, at + 30);
            assert_eq!(has(&scene.take_orders(), &Order::Listen), rewriting, "{voice} {at}");
            scene.press(Target::Mic, at + 1000);
            assert_eq!(has(&scene.take_orders(), &Order::Listen), rewriting, "{voice} {at}");
        }
    }
}

fn tap_key(scene: &mut Scene, now: &mut u64, code: Code, part: f32) {
    *now += 200;
    let target = key(scene, code);
    let at = rect(scene, target, *now);
    let (x, y) = (at.x + at.w * part, at.center().1);
    scene.down(0, x, y, *now);
    scene.up(0, x, y, *now + 40);
}

/// 낱말 하나를 띄어쓰기 없이 친다. `side`는 키의 가운데에서 벗어나는 쪽으로, 두 손이면 0이다.
fn type_word(scene: &mut Scene, now: &mut u64, side: f32) {
    for letter in ['ㅂ', 'ㅐ', 'ㄷ', 'ㅑ', 'ㅈ'] {
        tap_key(scene, now, Code::Char(letter), 0.5 + 0.35 * side);
    }
}

fn type_with(scene: &mut Scene, now: &mut u64, side: f32) {
    for _ in 0..8 {
        type_word(scene, now, side);
        tap_key(scene, now, Code::Space, 0.5);
    }
}

fn gripped(grip: Grip, voice: bool) -> Scene {
    let mut scene = open(TEXT, voice);
    scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
    scene
}

/// "자동"에서 손을 알아낸 뒤 계속 치면, 추천이 나오고 사라져도 세 버튼이 그 손 쪽 끝에 그대로 있다.
#[test]
fn the_buttons_stay_at_the_found_hand_while_typing_goes_on() {
    for (side, right) in [(1.0, true), (-1.0, false)] {
        let mut scene = gripped(Grip::Auto, false);
        let mut now = 1000;
        type_with(&mut scene, &mut now, side);
        let places =
            |scene: &Scene, at| [Target::Board, Target::Mic, Target::Emojis].map(|target| rect(scene, target, at));
        let (found, strip) = (places(&scene, now), scene.strip());
        let edge = if right { strip.x + strip.w - found[0].x - found[0].w } else { found[0].x - strip.x };
        assert!(edge.abs() < 0.1, "{found:?}");
        assert!(found.windows(2).all(|pair| (pair[0].x > pair[1].x) == right), "{found:?}");
        let (mut with, mut without) = (0, 0);
        for _ in 0..4 {
            for code in ['ㅂ', 'ㅐ', 'ㄷ', 'ㅑ', 'ㅈ'].map(Code::Char).into_iter().chain([Code::Space]) {
                tap_key(&mut scene, &mut now, code, 0.5);
                for at in (now..now + 200).step_by(16) {
                    scene.tick(at);
                    assert_eq!(places(&scene, at), found, "{code:?}");
                }
                let words: Vec<_> =
                    scene.nodes(now).into_iter().filter(|node| matches!(node.target, Target::Suggestion(_))).collect();
                // 추천은 세 버튼의 반대쪽에 있다.
                assert!(words.iter().all(|word| (word.rect.x < found[2].x) == right), "{words:?}");
                if words.is_empty() { without += 1 } else { with += 1 }
            }
        }
        assert!(with > 4 && without > 0, "추천이 있을 때 {with}번, 없을 때 {without}번");
    }
}

#[test]
fn the_buttons_gather_to_the_hand_that_types() {
    let far = |scene: &Scene, now| (rect(scene, Target::Board, now).x, rect(scene, Target::Mic, now));
    for (side, right) in [(1.0, true), (-1.0, false)] {
        let mut scene = gripped(Grip::Auto, false);
        let first = far(&scene, 0);
        let mut now = 1000;
        type_with(&mut scene, &mut now, side);
        scene.take_orders();
        // 치는 동안에도 그 손 쪽에 있다.
        let typing = far(&scene, now);
        assert!(typing != first && (typing.1.x < typing.0) == right, "{first:?} {typing:?}");
        // 치다가 음성 판으로 넘어가면 바로 그 손 쪽에 있다.
        press(&mut scene, Target::Board, now, 30);
        assert_eq!(rect(&scene, Target::Mic, now + 1000).center().0 > 180.0, right);
        assert!(scene.footprint(now + 1000).is_some());
        press(&mut scene, Target::Board, now + 1500, 30);
        // 보내고 나면 앱이 빈 입력란을 다시 연다.
        scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, false);
        let (moved, end) = far(&scene, now + 2000);
        // 치기 전과 치는 동안의 자리가 같다.
        assert_eq!((moved, end), typing);
        // 두 손으로 쳐도 마지막 손 쪽에 그대로 있다.
        type_with(&mut scene, &mut now, 0.0);
        scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, false);
        assert_eq!(far(&scene, now + 2000), (moved, end));
    }
}

/// 위의 줄에 손가락을 댄 채로 쳐서, 버튼은 가운데에 있는데 오른손으로 쓰는 것을 막 알아낸 키보드. 돌려주는 값은 손을 뗀 시각이다.
fn found_a_hand() -> (Scene, u64) {
    let (mut typed, mut now) = (open(TEXT, false), 1000);
    let (x, y) = rect(&typed, Target::Board, now).center();
    typed.down(1, x, y, now);
    for _ in 0..3 {
        type_word(&mut typed, &mut now, 1.0);
    }
    let mut scene = open(TEXT, false);
    scene.take_after(&typed, now);
    let shift = key(&mut scene, Code::Shift);
    press(&mut scene, shift, now + 300, 40);
    (scene, now + 340)
}

#[test]
fn the_hand_changes_while_typing() {
    let (mut scene, mut now) = (gripped(Grip::Auto, false), 1000);
    // 띄어쓰기를 누르지 않아도 알아낸 글자에서 바로 바뀐다.
    type_word(&mut scene, &mut now, 1.0);
    assert_eq!(scene.toward(), Some(Side::Right));
    // 위의 줄의 버튼을 누르고 있으면 뗀 뒤에 바뀐다.
    let (x, y) = rect(&scene, Target::Board, now).center();
    scene.down(1, x, y, now);
    type_word(&mut scene, &mut now, -1.0);
    type_word(&mut scene, &mut now, -1.0);
    assert_eq!(scene.toward(), Some(Side::Right));
    scene.cancel(now);
    scene.tick(now + 400);
    assert_eq!(scene.toward(), Some(Side::Left));
    // 천지인의 획도 글자다.
    let mut strokes = gripped(Grip::Auto, false);
    strokes.set_cheonjiin(true, 0);
    for _ in 0..3 {
        for stroke in ['ㅣ', 'ㅡ'] {
            tap_key(&mut strokes, &mut now, Code::Stroke(stroke), 0.9);
        }
    }
    assert_eq!(strokes.toward(), Some(Side::Right));
    // 비밀번호를 치는 동안에는 알아내지 않는다.
    let mut secret = gripped(Grip::Auto, false);
    secret.set_gestures(Gestures { flick: true, ..Gestures::default() }, 0);
    assert!(secret.watches_flicks());
    // InputType.TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_PASSWORD
    secret.open(Editor::from_editor(0x81, 0), "", START, Enter::Line, false);
    for letter in "qpwoeiqpwoei".chars() {
        tap_key(&mut secret, &mut now, Code::Char(letter), 0.9);
    }
    assert_eq!((secret.seat().hand(), secret.hand_score()), (None, 0.0));
    assert!(!secret.watches_flicks());
}

#[test]
fn a_side_chosen_while_the_keyboard_is_closed_is_used_from_the_first_frame() {
    for text in ["", "안녕 "] {
        let (mut scene, mut now) = (gripped(Grip::Off, false), 1000);
        type_word(&mut scene, &mut now, 0.0);
        scene.take_orders();
        scene.nodes(now);
        // 설정에서 왼쪽을 고르고 쓰던 입력란으로 돌아온다.
        scene.arrive_anew();
        scene.set_gestures(Gestures { grip: Grip::Left, ..Gestures::default() }, now);
        let end = Cursor { start: text.chars().count() as i32, end: text.chars().count() as i32, composed: -1 };
        scene.open(Editor::from_editor(TEXT, 0), text, end, Enter::Line, false);
        scene.draw(&mut Strokes::default(), now);
        assert_eq!(scene.leaning(), -1.0, "{text:?}");
    }
}

#[test]
fn the_buttons_go_straight_to_the_new_hand_after_typing() {
    let mut scene = Scene::new(Memory::default());
    scene.resize(SHAPE);
    // EditorInfo.IME_ACTION_SEND
    scene.open(Editor::from_editor(TEXT, 4), "", START, Enter::Send, false);
    // 앞서 왼손으로 쓰던 사람이 오른손으로 친다.
    scene.recall_seat(Seat::default().follow(Some(Side::Left)));
    let mut now = 1000;
    type_with(&mut scene, &mut now, 1.0);
    scene.sway(now + 2000);
    let send = key(&mut scene, Code::Enter);
    press(&mut scene, send, now + 2000, 40);
    // 앞의 손 쪽으로 갔다가 돌아오지 않는다.
    let place = |scene: &Scene, at| {
        scene.sway(at);
        scene.leaning()
    };
    let mut last = 0.0;
    for at in (now + 2000..now + 4000).step_by(16) {
        scene.tick(at);
        let to = place(&scene, at);
        assert!(to >= last - 0.03, "{at}: {last} {to}");
        last = to;
    }
    assert!(last > 0.99);
}

#[test]
fn the_buttons_wait_for_the_fingers_to_rest_before_moving() {
    let (mut scene, up) = found_a_hand();
    let place = |scene: &Scene, now| rect(scene, Target::Board, now).x;
    let first = place(&scene, up);
    let due = scene.wake().expect("the move is waiting");
    assert!((up + 300..up + 600).contains(&due), "{due} {up}");
    scene.tick(due - 1);
    assert_eq!(place(&scene, due - 1), first);
    // 그사이에 다시 닿으면 뗄 때까지 옮기지 않는다.
    let mic = rect(&scene, Target::Board, due).center();
    scene.down(0, mic.0, mic.1, due - 1);
    scene.tick(due + 2000);
    assert_eq!(place(&scene, due + 2000), first);
    scene.cancel(due + 2000);
    scene.take_orders();
    scene.tick(due + 2399);
    assert_eq!(place(&scene, due + 2399), first);
    scene.tick(due + 2400);
    assert!(place(&scene, due + 2400) > first + 100.0);
    assert!(has(&scene.take_orders(), &Order::Feel(Haptic::Tick)));
    // 다 옮긴 뒤에는 다시 깨우지 않는다.
    scene.tick(due + 5000);
    assert!(!has(&scene.take_orders(), &Order::Feel(Haptic::Tick)));
}

#[test]
fn moving_to_the_hand_does_not_shake_the_microphone() {
    let (mut scene, up) = found_a_hand();
    scene.set_face(LISTENING, up);
    scene.take_orders();
    scene.tick(up + 1000);
    assert_eq!(scene.seat().hand(), Some(Side::Right));
    assert!(!has(&scene.take_orders(), &Order::Feel(Haptic::Tick)));
}

#[test]
fn the_last_hand_is_used_from_the_start() {
    let mut scene = gripped(Grip::Auto, true);
    let middle = rect(&scene, Target::Mic, 0).center().0;
    scene.recall_seat(Seat::default().follow(Some(Side::Left)));
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, true);
    assert!(rect(&scene, Target::Mic, 0).center().0 < middle - 60.0);
    assert!(!scene.moves(0), "it is there from the start");
    assert_eq!(scene.seat().hand(), Some(Side::Left));
    // 직접 고른 자리가 먼저다.
    scene.set_gestures(Gestures { grip: Grip::Right, ..Gestures::default() }, 0);
    assert!(rect(&scene, Target::Mic, 2000).center().0 > middle + 60.0);
}

#[test]
fn gathered_buttons_do_not_overlap() {
    for grip in [Grip::Left, Grip::Right] {
        for (width, emojis) in [(320.0, false), (320.0, true), (360.0, true), (412.0, true)] {
            {
                let mut scene = gripped(grip, false);
                scene.set_emojis(emojis);
                scene.set_fixable(true, false);
                scene.resize(Shape { width, ..SHAPE });
                let shown = [Target::Board, Target::Emojis, Target::Fix, Target::Mic, Target::Undo];
                let nodes = scene.nodes(5000);
                let nodes: Vec<_> = nodes.iter().filter(|node| shown.contains(&node.target)).collect();
                for (i, a) in nodes.iter().enumerate() {
                    assert!(a.rect.x >= 0.0 && a.rect.x + a.rect.w <= width, "{:?} {width}", a.target);
                    for b in &nodes[i + 1..] {
                        let (a, b, who) = (a.rect, b.rect, (a.target, b.target));
                        let apart = a.x + a.w <= b.x + 0.5 || b.x + b.w <= a.x + 0.5;
                        let above = a.y + a.h <= b.y + 0.5 || b.y + b.h <= a.y + 0.5;
                        assert!(apart || above, "{who:?} {width} {emojis}");
                    }
                }
            }
        }
    }
}

#[test]
fn passwords_do_not_tell_the_hand() {
    let mut scene = open(0x81, false);
    let now = &mut 1000;
    for _ in 0..8 {
        for (letter, took) in [('q', 250), ('e', 200), ('o', 330), ('i', 200), ('w', 330)] {
            *now += took;
            let target = key(&mut scene, Code::Char(letter));
            press(&mut scene, target, *now, 30);
        }
        let space = key(&mut scene, Code::Space);
        let at = rect(&scene, space, *now);
        scene.down(0, at.x + at.w * 0.9, at.center().1, *now + 200);
        scene.up(0, at.x + at.w * 0.9, at.center().1, *now + 230);
    }
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, false);
    let first = rect(&open(TEXT, false), Target::Board, 0);
    assert_eq!(rect(&scene, Target::Board, *now + 5000), first);
}

#[test]
fn the_ring_floats_above_the_app_for_a_single_hand() {
    for (grip, right) in [(Grip::Left, false), (Grip::Right, true)] {
        let mut scene = gripped(grip, true);
        scene.set_fixable(true, false);
        scene.nodes(0);
        assert!(scene.footprint(0).is_some());
        scene.draw(&mut Texts::default(), 3000);
        let [ring, wave, foot] = scene.footprint(3000).expect("it floats");
        assert_eq!(wave, ring);
        scene.set_face(LISTENING, 3000);
        let wave = scene.footprint(3000).expect("it floats")[1];
        scene.set_face(Face::Ready, 3000);
        // 위로는 비워 둔 높이까지, 아래로는 대화 앱의 입력란이 보일 만큼 띄운다.
        assert!(ring.y >= -scene.headroom() && ring.y + ring.h <= foot.y - 80.0, "{ring:?} {foot:?}");
        assert!(foot.x == 0.0 && foot.w == SHAPE.width && foot.y + foot.h == scene.height());
        assert!(wave.x >= 0.0 && wave.x + wave.w <= SHAPE.width);
        for node in scene.nodes(3000).iter().filter(|node| node.rect.y < foot.y) {
            let (x, y) = node.rect.center();
            assert!(ring.contains(x, y) && (x > SHAPE.width / 2.0) == right, "{node:?}");
        }
        // 빈 곳은 앱의 것이다. 손가락이 와도 아무 일도 하지 않는다.
        let x = if right { 40.0 } else { SHAPE.width - 40.0 };
        scene.down(0, x, 30.0, 3100);
        scene.up(0, x, 30.0, 3130);
        assert_eq!(scene.take_orders(), []);
        // 언어 목록이나 카드가 판을 덮으면 내려온다.
        press(&mut scene, Target::Speech, 4000, 30);
        scene.draw(&mut Texts::default(), 6000);
        assert_eq!(scene.footprint(6000), None);
    }
    // 두 손이면 가운데에 띄우고, 자판은 띄우지 않는다.
    let mut scene = gripped(Grip::Off, true);
    let ring = scene.footprint(0).expect("it floats")[0];
    assert!((ring.center().0 - SHAPE.width / 2.0).abs() < 0.1);
    // 듣는 동안의 파형은 오른쪽에만 있다.
    scene.set_face(LISTENING, 0);
    let wave = scene.footprint(0).expect("it floats")[1];
    assert!(wave.x > SHAPE.width / 2.0 && wave.x + wave.w <= SHAPE.width);
    assert_eq!(gripped(Grip::Right, false).footprint(0), None);
}

#[test]
fn the_ring_erases_while_it_is_held() {
    let mut scene = open(TEXT, true);
    let erase = key(&mut scene, Code::Delete);
    let (x, y) = rect(&scene, erase, 0).center();
    let erases = |orders: &[Order]| {
        orders.iter().filter(|order| matches!(order, Order::Type(Action::Delete(_) | Action::Erase))).count()
    };
    // 누르고 있으면 되풀이해 지우고, 손가락이 조금 움직여도 이어진다.
    scene.down(0, x, y, 0);
    assert!(erases(&scene.take_orders()) == 1);
    scene.drag(0, x + 20.0, y - 10.0, 100);
    for now in (200..1200).step_by(20) {
        scene.tick(now);
    }
    scene.up(0, x + 20.0, y - 10.0, 1200);
    assert!(erases(&scene.take_orders()) > 5);
    // 듣는 동안에는 없다.
    scene.set_face(LISTENING, 2000);
    assert!(!scene.nodes(3000).iter().any(|node| node.target == erase));
}

#[test]
fn the_ring_sends_but_not_right_after_discarding() {
    let mut scene = open(TEXT, true);
    let send = key(&mut scene, Code::Enter);
    let (x, y) = rect(&scene, send, 0).center();
    let sends = |orders: &[Order]| orders.iter().any(|order| matches!(order, Order::Type(_)));
    assert!(sends(&press(&mut scene, send, 0, 30)));
    scene.set_face(LISTENING, 1000);
    scene.take_renamed(1000);
    press(&mut scene, Target::Discard, 3000, 30);
    scene.set_face(Face::Ready, 3050);
    scene.take_renamed(3050);
    for (now, sent) in [(3700, false), (4200, true)] {
        scene.down(0, x, y, now);
        scene.up(0, x, y, now + 30);
        assert_eq!(sends(&scene.take_orders()), sent, "{now}");
    }
}

#[test]
fn the_keyboard_button_stays_while_listening() {
    let mut scene = open(TEXT, true);
    let place = rect(&scene, Target::Board, 0);
    scene.set_face(LISTENING, 0);
    assert_eq!(rect(&scene, Target::Board, 1000), place);
    let orders = press(&mut scene, Target::Board, 1000, 30);
    assert!(has(&orders, &Order::Stop) && !has(&orders, &Order::Discard));
    assert!(matches!(scene.keys().board().layer, Layer::Letters(_)));
}

#[test]
fn the_ring_stays_clear_of_the_send_button() {
    let mut scene = gripped(Grip::Right, true);
    let under = |scene: &mut Scene, now| {
        scene.draw(&mut Texts::default(), now);
        let [ring, _, foot] = scene.footprint(now + 3000).expect("it floats");
        foot.y - ring.y - ring.h
    };
    // 입력란의 자리를 모르면 넉넉히 띄운다.
    let usual = under(&mut scene, 0);
    assert!(usual >= 80.0, "{usual}");
    let foot = scene.height();
    // 입력란이 늘어나는 만큼 올라가고, 줄면 내려온다.
    for (i, height) in [52.0, 96.0, 140.0, 52.0].into_iter().enumerate() {
        let now = 5000 * (i as u64 + 1);
        scene.set_editor((foot - height, foot - 8.0), None, now);
        let under = under(&mut scene, now);
        // 마이크 버튼도 함께 간다.
        let (bar, ring) = (scene.bar(now + 3000), scene.footprint(now + 3000).expect("it floats")[0]);
        assert!((bar.center().1 - ring.center().1).abs() < 1.0, "{bar:?} {ring:?}");
        assert!((under - height - 10.0).abs() < 1.0, "{height}: {under}");
    }
    // 앱이 내려오기 전의 자리는 쓰지 않는다. 새 자리가 오지 않으면 거기에 있는 칸이다.
    scene.set_editor((-70.0, -10.0), None, 40_000);
    assert!((under(&mut scene, 40_000) - 62.0).abs() < 1.0);
    assert_eq!(scene.wake(), Some(40_300));
    scene.tick(40_300);
    assert!((under(&mut scene, 41_000) - 12.0).abs() < 1.0);
    // 화면을 가득 채운 입력란이거나 위에 있는 찾기 칸이면 낮게 둔다.
    for (top, bottom) in [(-500.0, foot - 4.0), (-500.0, -450.0)] {
        scene.set_editor((foot - 52.0, foot - 8.0), None, 44_000);
        scene.set_editor((top, bottom), None, 44_100);
        assert!((under(&mut scene, 45_000) - 12.0).abs() < 1.0);
    }
    // 가장 높이 띄워도 비워 둔 곳을 넘지 않는다.
    // 화면을 가득 채운 입력란에서 아래쪽 줄에 적으면 그 줄을 피한다.
    scene.set_editor((-500.0, foot - 4.0), Some((foot - 120.0, foot - 100.0)), 46_000);
    assert!((under(&mut scene, 47_000) - 130.0).abs() < 1.0);
    // 가운데쯤의 칸도 가리지 않는다.
    scene.set_editor((foot - 200.0, foot - 160.0), None, 48_000);
    assert!((under(&mut scene, 48_500) - 210.0).abs() < 1.0);
    scene.set_editor((foot - 260.0, foot - 215.0), None, 48_600);
    scene.tick(48_900);
    assert!((under(&mut scene, 49_000) - 12.0).abs() < 1.0);
    scene.set_editor((foot - 243.0, foot - 190.0), None, 49_500);
    scene.tick(49_800);
    under(&mut scene, 50_000);
    assert!(scene.footprint(60_000).expect("it floats")[0].y >= -scene.headroom());
}

/// 고리의 버튼은 마이크 버튼의 둘레에 있다. 무엇이 어떤 차례로 바뀌어도 한 장면도 떨어지지 않아야 한다.
#[test]
fn the_ring_and_the_microphone_never_part() {
    let steps: [fn(&mut Scene, u64); 9] = [
        |scene, now| scene.set_gestures(Gestures { grip: Grip::Right, ..Gestures::default() }, now),
        |scene, now| scene.set_editor((scene.stage().h - 140.0, scene.stage().h - 8.0), None, now),
        |scene, now| scene.set_face(LISTENING, now),
        |scene, now| scene.set_editor((scene.stage().h - 52.0, scene.stage().h - 8.0), None, now),
        |scene, now| scene.set_face(Face::Transcribing, now),
        |scene, now| scene.set_gestures(Gestures { grip: Grip::Left, ..Gestures::default() }, now),
        |scene, now| scene.set_face(Face::Ready, now),
        |scene, now| scene.show_card(Some(card()), now),
        |scene, _| scene.set_number_row(true),
    ];
    for gap in [40, 170, 2000] {
        let mut scene = open(TEXT, true);
        for (i, step) in steps.iter().enumerate() {
            let start = 1000 + i as u64 * gap;
            step(&mut scene, start);
            for now in (start..start + gap).step_by(8) {
                scene.draw(&mut Texts::default(), now);
                let (bar, disc) = (scene.bar(now), scene.fan().disc());
                assert!(
                    (bar.x - disc.x).abs() + (bar.y - disc.y).abs() + (bar.w - disc.w).abs() < 0.5,
                    "{i} {gap} {now}: {bar:?} {disc:?}"
                );
            }
        }
    }
}

/// 고리를 `from`에서 `by`만큼 끌어, 마지막 80 ms 동안 `flick`만큼 던진다.
fn throw_ring(scene: &mut Scene, from: (f32, f32), by: f32, flick: f32, now: u64) -> Vec<Order> {
    let (x, y) = from;
    scene.down(0, x, y, now);
    for i in 1..=20 {
        scene.drag(0, x + by * i as f32 / 20.0, y, now + i * 16);
    }
    // 잠깐 멈췄다가 던진다.
    let start = now + 520;
    scene.drag(0, x + by, y, start);
    for i in 1..=5 {
        scene.drag(0, x + by + flick * i as f32 / 5.0, y, start + i * 16);
    }
    scene.up(0, x + by + flick, y, start + 81);
    scene.take_orders()
}

#[test]
fn the_ring_slides_to_the_side_it_is_thrown_to() {
    let place = |scene: &Scene, now| scene.footprint(now).expect("it floats")[0].center().0;
    // 천천히 놓으면 가까운 곳으로, 던지면 던진 쪽으로 간다.
    for (by, flick, grip) in [
        (150.0, 0.0, Grip::Right),
        (-150.0, 0.0, Grip::Left),
        (40.0, 60.0, Grip::Right),
        (-40.0, -60.0, Grip::Left),
        (50.0, 0.0, Grip::Off),
    ] {
        let mut scene = open(TEXT, true);
        let from = rect(&scene, Target::Board, 0).center();
        let orders = throw_ring(&mut scene, from, by, flick, 1000);
        assert!(
            !orders.iter().any(|order| matches!(order, Order::Type(_) | Order::Stop | Order::Listen)),
            "{orders:?}"
        );
        // 끌어 놓아도 설정은 "자동"으로 남는다.
        assert_eq!(scene.keys().gestures().grip, Grip::Auto, "{by} {flick}");
        assert!(!orders.iter().any(|order| matches!(order, Order::Place(..))), "{orders:?}");
        let to = match grip {
            Grip::Left => 0.0..60.0,
            Grip::Right => 300.0..360.0,
            _ => 170.0..190.0,
        };
        assert!(to.contains(&place(&scene, 4000)), "{grip:?} {}", place(&scene, 4000));
        // 손을 뗀 자리에서 튀지 않고 이어서 가고, 지나쳤다 돌아오지 않는다.
        let mut last = scene.bar(1601).center().0;
        for now in (1601..2400).step_by(8) {
            let at = scene.bar(now).center().0;
            assert!((at - last).abs() < 24.0, "{grip:?} {now}: {last} {at}");
            last = at;
        }
        assert!(!scene.moves(4000));
    }
}

#[test]
fn a_ring_put_by_hand_follows_only_when_the_hand_changes() {
    let place = |scene: &Scene, now| scene.footprint(now).expect("it floats")[0].center().0;
    let types = |scene: &mut Scene, now: &mut u64, side| {
        press(scene, Target::Board, *now, 30);
        *now += 1000;
        type_with(scene, now, side);
        press(scene, Target::Board, *now + 1000, 30);
        *now += 5000;
        scene.tick(*now);
        *now += 2000;
        place(scene, *now)
    };
    let mut scene = open(TEXT, true);
    let from = rect(&scene, Target::Board, 0).center();
    throw_ring(&mut scene, from, 150.0, 0.0, 1000);
    let now = &mut 5000;
    // 왼손으로 쓰면서 오른쪽에 두었다. 두 손으로 써도, 다시 왼손으로 써도 그대로다.
    for side in [-1.0, 0.0, -1.0] {
        assert!(types(&mut scene, now, side) > 300.0, "{side}");
    }
    // 저장했다가 새로 연 키보드도 같다.
    let kept: Seat = serde_json::from_str(&serde_json::to_string(&scene.seat()).unwrap()).unwrap();
    let mut again = open(TEXT, true);
    again.recall_seat(kept);
    assert!(place(&again, 0) > 300.0);
    // 다른 손으로 바꾸면 그 손을 따르고, 그 뒤로는 끌기 전처럼 손을 따라간다.
    assert!(types(&mut scene, now, 1.0) > 300.0);
    assert!(scene.seat().placed().is_none());
    assert!(types(&mut scene, now, -1.0) < 60.0);
}

/// 음성 판을 열고, 휴대폰을 돌려 고리를 옮길지 정한 키보드.
fn flicked_by(grip: Grip, flick: bool) -> Scene {
    let mut scene = open(TEXT, true);
    scene.set_gestures(Gestures { grip, flick, ..Gestures::default() }, 0);
    scene
}

#[test]
fn a_flick_sends_the_ring_across() {
    let place = |scene: &Scene, now| scene.footprint(now).expect("it floats")[0].center().0;
    let mut scene = flicked_by(Grip::Auto, true);
    scene.flick(Side::Left, 1000);
    assert!(has(&scene.take_orders(), &Order::Feel(Haptic::Threshold)));
    // 뛰지 않고 이어서 간다.
    let mut last = scene.bar(1000).center().0;
    for now in (1000..2000).step_by(8) {
        let at = scene.bar(now).center().0;
        assert!((at - last).abs() < 24.0, "{now}: {last} {at}");
        last = at;
    }
    assert!(place(&scene, 3000) < 60.0);
    // 듣는 동안에도 옮기지만 마이크에 들어가지 않게 울리지 않고, 듣기는 이어진다.
    scene.set_face(LISTENING, 4000);
    scene.take_orders();
    scene.flick(Side::Left, 5000);
    assert_eq!(scene.take_orders(), []);
    assert!(place(&scene, 7000) > 300.0);
    // 다음에 열 때도 기억하고, 시간이 지나도 저절로 돌아가지 않는다.
    scene.tick(9000);
    let mut again = open(TEXT, true);
    again.recall_seat(scene.seat());
    assert!(place(&again, 0) > 300.0);
}

#[test]
fn a_flick_moves_the_buttons_above_the_keys_too() {
    let mut scene = gripped(Grip::Auto, false);
    assert!(!scene.watches_flicks(), "it starts turned off");
    scene.set_gestures(Gestures { flick: true, ..Gestures::default() }, 0);
    // 처음에는 쥔 손 쪽으로, 그 뒤로는 반대쪽으로 간다. 왼손에 쥔 채로 어느 쪽에나 둘 수 있다.
    for (side, leans) in [(Side::Left, -1.0), (Side::Right, 1.0), (Side::Left, -1.0)] {
        scene.flick(Side::Left, 1000);
        assert!(has(&scene.take_orders(), &Order::Feel(Haptic::Threshold)));
        scene.sway(3000);
        assert_eq!((scene.toward(), scene.leaning()), (Some(side), leans));
    }
    // 왼손으로 치면서 오른쪽으로 보내도 되돌아가지 않고, 손을 바꾸면 그 손을 따른다.
    let mut now = 4000;
    type_word(&mut scene, &mut now, -1.0);
    // 손을 떼자마자 끝난 것은 누를 때 밀린 것이 되돌아온 것이다.
    scene.flick(Side::Left, now + 200);
    assert_eq!(scene.toward(), Some(Side::Left));
    scene.flick(Side::Left, now + 400);
    type_with(&mut scene, &mut now, -1.0);
    assert_eq!(scene.toward(), Some(Side::Right));
    scene.flick(Side::Left, now + 400);
    type_with(&mut scene, &mut now, -1.0);
    assert_eq!(scene.toward(), Some(Side::Left));
    type_with(&mut scene, &mut now, 1.0);
    assert_eq!(scene.toward(), Some(Side::Right));
    scene.flick(Side::Left, now + 400);
    // 누르고 있는 동안에는 누르려던 버튼이 달아나지 않는다.
    let (x, y) = rect(&scene, Target::Board, now).center();
    scene.down(0, x, y, now);
    scene.flick(Side::Left, now + 400);
    assert_eq!(scene.toward(), Some(Side::Left));
    scene.cancel(now);
    // 이모지 판의 위의 줄에는 옮길 것이 없다.
    scene.keys().show(Layer::Emoji);
    assert!(!scene.watches_flicks());
}

#[test]
fn a_flick_does_nothing_where_the_ring_should_stay() {
    let place = |scene: &Scene| scene.footprint(9000).map(|ring| ring[0].center().0);
    let flicked = |scene: &mut Scene| {
        let before = place(scene);
        scene.flick(Side::Left, 1000);
        assert!(!scene.watches_flicks() || !scene.take_orders().is_empty());
        place(scene) != before
    };
    assert!(flicked(&mut flicked_by(Grip::Auto, true)));
    assert!(!flicked(&mut flicked_by(Grip::Auto, false)));
    assert!(!flicked(&mut flicked_by(Grip::Right, true)));
    assert!(!flicked(&mut flicked_by(Grip::Off, true)));
    assert!(!flicked(&mut open(TEXT, true)), "it starts turned off");
    // 넓은 화면에서도 되고, 낮은 화면에서는 고리를 옮길 자리가 없다.
    for (width, screen, moves) in [(1280.0, 800.0, true), (673.0, 841.0, true), (780.0, 360.0, false)] {
        let mut scene = flicked_by(Grip::Auto, true);
        scene.resize(Shape { width, screen, ..SHAPE });
        assert_eq!(flicked(&mut scene), moves, "{width} x {screen}");
    }
    // 고리에 손가락이 닿아 있으면 누르려던 버튼이 움직이지 않는다.
    let mut held = flicked_by(Grip::Auto, true);
    let (x, y) = rect(&held, Target::Board, 500).center();
    held.down(0, x, y, 900);
    let before = place(&held);
    held.flick(Side::Left, 1000);
    assert_eq!(place(&held), before);
}

#[test]
fn a_side_chosen_in_the_settings_does_not_follow_the_hand() {
    let mut scene = gripped(Grip::Left, true);
    scene.recall_seat(Seat::default().follow(Some(Side::Right)));
    assert!(rect(&scene, Target::Mic, 2000).center().0 < 60.0);
    // 골라 둔 채로 끌면 고른 값이 바뀐다.
    let from = rect(&scene, Target::Board, 2000).center();
    let orders = throw_ring(&mut scene, from, 250.0, 60.0, 3000);
    assert!(has(&orders, &Order::Place(Grip::Right, 0)), "{orders:?}");
}

#[test]
fn an_answer_floats_beside_the_ring_until_it_is_read() {
    for grip in [Grip::Off, Grip::Left, Grip::Right] {
        let mut scene = gripped(grip, true);
        scene.nodes(0);
        scene.show_card(Some(card()), 1000);
        scene.draw(&mut Strokes::default(), 3000);
        let [ring, area, _] = scene.footprint(3000).expect("it still floats");
        assert!(area.h < 60.0 && area.w > 150.0, "{grip:?} {area:?}");
        assert!(area.x >= ring.x + ring.w || area.x + area.w <= ring.x, "{grip:?} {ring:?} {area:?}");
        assert!(area.x >= 0.0 && area.x + area.w <= 360.0, "{grip:?} {area:?}");
        // 무엇으로 얼마나 걸려 고쳤는지는 적지 않는다.
        scene.set_fixed(Some("고쳤습니다".to_owned()), 3000);
        let mut strokes = Strokes::default();
        scene.draw(&mut strokes, 3100);
        assert!(!strokes.0.iter().any(|(_, stroke)| stroke.contains("고쳤습니다")));
        // 긴 글이어도 고리보다 높아지지 않는다.
        let long = Card { text: "내일 회의는 세 시에 봬요. ".repeat(40), ..card() };
        scene.show_card(Some(long), 4000);
        scene.draw(&mut Strokes::default(), 6000);
        assert!(scene.footprint(6000).unwrap()[1].h <= ring.h + 0.1);
        // 누르면 닫힌다.
        press(&mut scene, Target::Card, 7000, 30);
        assert!(scene.card_shown().is_none() && scene.footprint(9000).is_some());
    }
}

/// 휴대폰, 접는 휴대폰, 태블릿, 나눈 화면. 폭과 높이(dp)다.
const SCREENS: [(f32, f32); 10] = [
    (320.0, 640.0),
    (360.0, 780.0),
    (412.0, 915.0),
    (640.0, 1024.0),
    (673.0, 841.0),
    (800.0, 1280.0),
    (1024.0, 640.0),
    (1280.0, 800.0),
    (1400.0, 876.0),
    (650.0, 824.0),
];

#[test]
fn the_ring_reaches_every_edge_of_any_screen() {
    for (width, screen) in SCREENS {
        for (grip, edge) in [(Grip::Left, 0.0), (Grip::Right, width)] {
            let mut scene = gripped(grip, true);
            scene.resize(Shape { width, screen, ..SHAPE });
            scene.nodes(0);
            let ring = scene.footprint(4000).expect("it floats")[0];
            scene.nodes(4000);
            let disc = scene.fan().disc();
            let gap = (edge - if grip == Grip::Left { disc.x } else { disc.x + disc.w }).abs();
            assert!(gap <= 6.0, "{width}x{screen} {grip:?}: {gap}");
            // 가장 높이 올리면 상태 막대의 바로 아래까지 간다.
            let gestures = Gestures { height: 2000, ..scene.keys().gestures() };
            scene.set_gestures(gestures, 4000);
            let high = scene.footprint(8000).unwrap()[0];
            let top = high.y + screen - scene.height();
            assert!((38.0..60.0).contains(&top), "{width}x{screen} {grip:?}: {top}");
            assert!(high.y < ring.y && high.y >= -scene.headroom() && scene.height() + scene.headroom() <= screen);
            // 거기에서도 파형과 고친 글이 화면 안에 있다.
            scene.nodes(8000);
            for rect in [scene.wave_pill(), scene.status_room()] {
                assert!(rect.x >= 0.0 && rect.x + rect.w <= width && rect.w > 60.0, "{width}: {rect:?}");
                assert!(rect.y >= -scene.headroom() && rect.y + rect.h <= scene.height(), "{width}: {rect:?}");
            }
        }
        // 가운데에서 맨 위에 두면 알리는 글은 고리의 아래에 있다.
        let mut scene = gripped(Grip::Off, true);
        scene.resize(Shape { width, screen, ..SHAPE });
        scene.set_gestures(Gestures { grip: Grip::Off, height: 2000, ..Gestures::default() }, 0);
        scene.nodes(0);
        let ring = scene.footprint(4000).unwrap()[0];
        scene.nodes(4000);
        assert!(scene.status_room().y >= ring.y + ring.h, "{width}x{screen}");
    }
}

#[test]
fn the_ring_stays_inside_the_window_the_system_gives() {
    let mut scene = gripped(Grip::Right, true);
    scene.set_room(Some(600.0));
    scene.resize(SHAPE);
    scene.set_gestures(Gestures { grip: Grip::Right, height: 2000, ..Gestures::default() }, 0);
    assert!(scene.height() + scene.headroom() <= 600.0);
    assert!(scene.footprint(4000).unwrap()[0].y >= -scene.headroom());
}

#[test]
fn a_space_is_typed_from_the_ring() {
    for grip in [Grip::Off, Grip::Left, Grip::Right] {
        let mut scene = gripped(grip, true);
        let space = key(&mut scene, Code::Space);
        scene.nodes(0);
        let (x, y) = rect(&scene, space, 3000).center();
        scene.down(0, x, y, 3000);
        scene.up(0, x, y, 3060);
        let orders = scene.take_orders();
        assert!(orders.iter().any(|order| matches!(order, Order::Type(_))), "{grip:?} {orders:?}");
        // 오래 누르거나 끌면 커서가 아니라 고리가 움직인다.
        scene.down(0, x, y, 5000);
        scene.tick(5600);
        scene.drag(0, x, y - 60.0, 5700);
        assert!(scene.is_carried(), "{grip:?}");
        scene.up(0, x, y - 60.0, 5900);
        let orders = scene.take_orders();
        assert!(!orders.iter().any(|order| matches!(order, Order::Type(_))), "{grip:?} {orders:?}");
        // 듣는 동안에는 다른 버튼과 함께 숨는다.
        scene.set_face(LISTENING, 8000);
        assert!(!scene.nodes(9000).iter().any(|node| node.label == "띄어쓰기"));
    }
}

#[test]
fn the_ring_stays_as_high_as_it_is_left() {
    let top = |scene: &Scene, now| scene.footprint(now).expect("it floats")[0].y;
    let carry = |scene: &mut Scene, (dx, dy): (f32, f32), now: u64| {
        let (x, y) = rect(scene, Target::Board, now).center();
        scene.down(0, x, y, now);
        for i in 1..=20 {
            scene.drag(0, x + dx * i as f32 / 20.0, y + dy * i as f32 / 20.0, now + i * 16);
        }
        // 멈춘 뒤에 놓는다.
        scene.drag(0, x + dx, y + dy, now + 600);
        let held = scene.bar(now + 600).center().1;
        scene.up(0, x + dx, y + dy, now + 800);
        assert!((scene.bar(now + 801).center().1 - held).abs() < 6.0);
        scene.take_orders()
    };
    let mut scene = open(TEXT, true);
    let foot = scene.stage().h;
    scene.set_editor((foot - 52.0, foot - 8.0), None, 0);
    let usual = top(&scene, 900);
    // 위로 옮기면 거기에 서고, 옆의 자리를 고르는 방법은 그대로다.
    let orders = carry(&mut scene, (0.0, -100.0), 1000);
    assert!(orders.iter().any(|order| matches!(order, Order::Place(Grip::Auto, 1..))), "{orders:?}");
    let raised = top(&scene, 4000);
    // 끌기 시작한 것을 알아볼 때까지 움직인 만큼은 따라가지 않는다.
    assert!((80.0..100.0).contains(&(usual - raised)), "{usual} {raised}");
    // 옆으로 옮기다가 조금 휘어도 높이는 그대로다.
    carry(&mut scene, (150.0, -15.0), 5000);
    assert_eq!(scene.seat().placed().unwrap().side, Some(Side::Right));
    assert!((top(&scene, 8000) - raised).abs() < 1.0);
    // 엄지가 둥글게 움직여 덜 옮긴 쪽으로 휘어도 많이 옮긴 쪽만 바뀐다.
    let mut bent = open(TEXT, true);
    let orders = carry(&mut bent, (30.0, -120.0), 1000);
    assert!(orders.iter().any(|order| matches!(order, Order::Place(Grip::Auto, 1..))), "{orders:?}");
    let height = bent.keys().gestures().height;
    carry(&mut bent, (150.0, -30.0), 5000);
    assert_eq!(bent.seat().placed().unwrap().side, Some(Side::Right));
    assert_eq!(bent.keys().gestures().height, height);
    // 옆면에 붙은 고리는 마이크 버튼의 높이를 모두 넣어 뒤로 가기 손짓보다 먼저 받는다.
    let (claimed, disc) = (scene.claimed(8000).expect("it floats"), scene.fan().disc());
    assert!(claimed.h <= 200.1 && claimed.y < disc.y && claimed.y + claimed.h > disc.y + disc.h, "{claimed:?}");
    assert!(claimed.x + claimed.w >= 360.0);
    // 너무 높이 끌면 둘 수 있는 가장 높은 곳에 선다.
    carry(&mut scene, (0.0, -400.0), 9000);
    assert!(top(&scene, 12_000) >= -scene.headroom());
    // 입력란보다 아래로 끌면 입력란의 바로 위로 돌아오고, 그 뒤로는 입력란을 따른다.
    let orders = carry(&mut scene, (0.0, 500.0), 13_000);
    assert!(has(&orders, &Order::Place(Grip::Auto, 0)), "{orders:?}");
    assert!((top(&scene, 16_000) - usual).abs() < 1.0);
    // 끌어다 둔 높이에 다른 입력란이 있으면 그 아래로 내려온다.
    carry(&mut scene, (0.0, -200.0), 17_000);
    let bottom = top(&scene, 20_000) + 60.0;
    scene.set_editor((bottom - 44.0, bottom), None, 20_100);
    assert!(top(&scene, 24_000) >= bottom, "{} {bottom}", top(&scene, 24_000));
}

#[test]
fn the_ring_follows_the_finger_and_can_be_carried_from_the_microphone() {
    let mut scene = open(TEXT, true);
    let (x, y) = rect(&scene, Target::Mic, 0).center();
    scene.down(0, x, y, 1000);
    assert!(has(&scene.take_orders(), &Order::Listen));
    let start = scene.bar(1000).center().0;
    scene.drag(0, x - 40.0, y, 1200);
    // 듣기 시작한 것은 그만둔다.
    assert!(has(&scene.take_orders(), &Order::Discard));
    scene.drag(0, x - 120.0, y, 1400);
    let moved = start - scene.bar(1400).center().0;
    assert!((60.0..125.0).contains(&moved), "{moved}");
    scene.cancel(1500);
    assert!(!scene.is_carried());
    // 누르고 말하는 동안에는 손가락이 움직여도 끌리지 않는다.
    let mut scene = open(TEXT, true);
    scene.down(0, x, y, 1000);
    scene.set_face(LISTENING, 1100);
    scene.drag(0, x - 60.0, y, 4000);
    assert!(!scene.is_carried());
    scene.up(0, x - 60.0, y, 4100);
    let orders = scene.take_orders();
    assert!(has(&orders, &Order::Stop) && !has(&orders, &Order::Discard));
    // 살짝 흔들린 것은 누른 것이고, 지우기를 누르고 있을 때는 끌지 않는다.
    let mut scene = open(TEXT, true);
    let (x, y) = rect(&scene, Target::Board, 0).center();
    scene.down(0, x, y, 1000);
    scene.drag(0, x + 8.0, y, 1050);
    scene.up(0, x + 8.0, y, 1080);
    assert!(matches!(scene.keys().board().layer, Layer::Letters(_)));
    let mut scene = open(TEXT, true);
    let erase = key(&mut scene, Code::Delete);
    let (x, y) = rect(&scene, erase, 0).center();
    scene.down(0, x, y, 1000);
    scene.drag(0, x - 60.0, y, 1200);
    assert!(!scene.is_carried());
}

#[test]
fn the_ring_comes_and_goes_as_one() {
    let alpha = |scene: &Scene, now| {
        let mut strokes = Strokes::default();
        scene.draw(&mut strokes, now);
        // 마이크 버튼의 진하기. 맨 끝의 여덟 자리가 색이다.
        let button = strokes.0.iter().rfind(|(_, stroke)| stroke.starts_with("그림 Mic")).expect("it is drawn");
        u8::from_str_radix(&button.1[button.1.len() - 8..button.1.len() - 6], 16).unwrap()
    };
    let mut scene = open(TEXT, true);
    scene.arrive_anew();
    // 열리는 동안 자리를 셈해도 나타나기 시작하지 않는다.
    scene.nodes(0);
    assert!(scene.moves(1000));
    assert_eq!(alpha(&scene, 1000), 0);
    let shown: Vec<u8> = (1000..1500).step_by(16).map(|now| alpha(&scene, now)).collect();
    assert!(shown.is_sorted() && shown[5] < 40 && shown[10] > 40 && *shown.last().unwrap() == 255, "{shown:?}");
    // 닫히기 시작하면 시스템이 다 밀기 전에 사라지고, 닫히지 않았으면 돌아온다.
    scene.fade_away(3000);
    assert!(alpha(&scene, 3000 + Scene::LEAVING) < 60 && !scene.is_floating());
    // 사라지는 고리는 눌리지 않는다.
    let (x, y) = rect(&scene, Target::Mic, 3100).center();
    scene.down(0, x, y, 3100);
    scene.up(0, x, y, 3130);
    assert_eq!(scene.take_orders(), []);
    scene.stay(3700);
    assert_eq!(alpha(&scene, 5000), 255);
    // 우리 앱처럼 입력란의 자리를 모르면 띄우지 않는다.
    let mut scene = Scene::new(Memory::default());
    scene.resize(SHAPE);
    scene.set_grounded(true);
    scene.open(Editor::from_editor(TEXT, 0), "", START, Enter::Line, true);
    assert_eq!(scene.footprint(0), None);
}

#[test]
fn a_finger_going_for_stop_does_not_send_the_text() {
    let sends = |scene: &mut Scene, now| {
        let (x, y) = scene.fan().spot(6).center();
        scene.down(0, x, y, now);
        scene.up(0, x, y, now + 30);
        scene.take_orders().iter().any(|order| matches!(order, Order::Type(_)))
    };
    // 멈추려는 순간 답이 오거나, 다른 까닭으로 듣기가 끝났다.
    for thinks in [true, false] {
        for (late, sent) in [(50, false), (800, false), (1100, true)] {
            let mut scene = open(TEXT, true);
            if thinks {
                scene.think("공손하게".to_owned(), 1000);
                scene.take_renamed(1000);
                scene.set_fixing(None, 5000);
                scene.rest(5000);
            } else {
                scene.set_face(LISTENING, 1000);
                scene.take_renamed(1000);
                scene.set_face(Face::Ready, 5000);
            }
            scene.take_renamed(5000);
            assert_eq!(sends(&mut scene, 5000 + late), sent, "{thinks} {late}");
        }
    }
}

#[test]
fn carrying_the_ring_never_throws_words_away() {
    let discards = |scene: &mut Scene| has(&scene.take_orders(), &Order::Discard);
    // 받아쓸 수 없어 듣지 않았으면 버릴 것도 없다. 앞서 받아쓴 글이 지워지면 안 된다.
    let mut scene = open(TEXT, true);
    scene.set_face(Face::Blocked { reason: "모델", fix: true }, 0);
    let (x, y) = rect(&scene, Target::Mic, 1000).center();
    scene.down(0, x, y, 1000);
    scene.drag(0, x + 60.0, y, 1200);
    assert!(scene.is_carried() && !discards(&mut scene));
    // 한마디라도 들었으면 끌지 않는다.
    let mut scene = open(TEXT, true);
    scene.down(0, x, y, 1000);
    scene.set_face(LISTENING, 1050);
    scene.level(crate::ipc::Level { db: -20.0, voice: true }, 1200);
    scene.drag(0, x + 60.0, y, 1300);
    assert!(!scene.is_carried() && !discards(&mut scene));
    // 시스템이 취소하면 끌기 전의 자리로 돌아가고, 끄는 동안 닿은 다른 손가락은 듣기를 시작하지 않는다.
    let mut scene = open(TEXT, true);
    let (x, y) = rect(&scene, Target::Board, 0).center();
    let place = scene.bar(0).center().0;
    scene.down(0, x, y, 1000);
    scene.drag(0, x + 120.0, y, 1200);
    let mic = scene.bar(1200).center();
    scene.down(1, mic.0, mic.1, 1250);
    assert!(!has(&scene.take_orders(), &Order::Listen));
    scene.cancel(1300);
    assert!(!scene.take_orders().iter().any(|order| matches!(order, Order::Place(..))));
    scene.nodes(1300);
    assert!((scene.bar(4000).center().0 - place).abs() < 0.5);
}

#[test]
fn everything_on_the_ring_is_the_keyboards_to_press() {
    for grip in [Grip::Left, Grip::Right, Grip::Off] {
        let mut scene = gripped(grip, true);
        scene.set_copied(true);
        scene.set_undo(true);
        scene.nodes(0);
        let areas = scene.footprint(3000).expect("it floats");
        for node in scene.nodes(3000) {
            let Rect { x, y, w, h } = node.rect;
            let holds = |area: &Rect| {
                x >= area.x - 0.1
                    && y >= area.y - 0.1
                    && x + w <= area.x + area.w + 0.1
                    && y + h <= area.y + area.h + 0.1
            };
            assert!(areas.iter().any(holds), "{grip:?} {node:?} {areas:?}");
        }
    }
    // 지시를 듣는 동안에도 자판으로 돌아가는 버튼을 읽는다.
    let mut scene = open(TEXT, true);
    scene.set_fixing(Some(Caption::Target("내일 봐".to_owned())), 0);
    scene.set_face(LISTENING, 100);
    assert!(scene.nodes(1000).iter().any(|node| node.target == Target::Board));
}

/// 자판을 그리는 화면(dp). 접는 휴대폰의 덮개와 펼친 화면, 휴대폰, 태블릿과, 그것을 가로로 들거나 둘로 나눈 것이다.
const BOARDS: [(&str, f32, f32); 20] = [
    ("덮개 화면, 좁은 것", 280.0, 653.0),
    ("덮개 화면", 344.0, 882.0),
    ("덮개 화면, 가로", 882.0, 344.0),
    ("휴대폰, 작은 것", 320.0, 640.0),
    ("휴대폰", 360.0, 780.0),
    ("휴대폰, 큰 것", 412.0, 915.0),
    ("휴대폰, 가로", 780.0, 360.0),
    ("휴대폰, 위아래로 나눔", 360.0, 380.0),
    ("펼친 화면", 673.0, 841.0),
    ("펼친 화면, 가로", 841.0, 673.0),
    ("펼친 화면, 반으로 나눔", 336.0, 841.0),
    ("8.8인치", 640.0, 1024.0),
    ("8.8인치, 가로", 1024.0, 640.0),
    ("8.8인치, 가로를 반으로 나눔", 512.0, 640.0),
    ("11인치", 800.0, 1280.0),
    ("11인치, 가로", 1280.0, 800.0),
    ("12.4인치", 824.0, 1318.0),
    ("12.4인치, 가로", 1318.0, 824.0),
    ("12.4인치, 가로를 반으로 나눔", 653.0, 824.0),
    ("가장 넓은 것", 1400.0, 876.0),
];

/// 어느 화면에서나 키가 화면 안에 있고, 겹치지 않고, 누를 수 있는 크기다. `--nocapture`로 돌리면 화면마다 가장 작은 키를 표로 보여 준다.
#[test]
fn every_board_fits_any_screen() {
    println!("| 화면 | 크기(dp) | 나눔 | 가장 좁은 글자 키 | 가장 좁은 키 | 가장 낮은 키 | 키보드의 높이 |");
    println!("|---|---|---|---|---|---|---|");
    for ((name, width, screen), wanted) in BOARDS.into_iter().flat_map(|size| [(size, false), (size, true)]) {
        let shape = Shape { width, insets: [0.0, 0.0, 24.0], dp: 1.0, font: 1.0, screen };
        let large = width.min(screen) >= 600.0;
        let (mut letter, mut narrow, mut low, mut tall) = (f32::MAX, f32::MAX, f32::MAX, 0.0_f32);
        for cheonjiin in [false, true] {
            for (layer, numbers) in [
                Layer::Letters(Language::Hangul),
                Layer::Letters(Language::Latin),
                Layer::Symbols,
                Layer::More,
                Layer::Pad,
                Layer::Emoji,
            ]
            .into_iter()
            .flat_map(|layer| [(layer, false), (layer, true)])
            {
                let mut scene = open(TEXT, false);
                scene.resize(shape);
                scene.set_number_row(numbers);
                scene.set_cheonjiin(cheonjiin, 0);
                scene.set_split([wanted; 2]);
                scene.keys.show(layer);
                let case = format!("{name} {width}x{screen} {layer:?} {cheonjiin} {numbers} {wanted}");
                let board = scene.keys().board().clone();
                assert_eq!(board.split, wanted && large && layer != Layer::Emoji, "{case}");
                tall = tall.max(scene.height());
                assert!(scene.height() <= screen * 0.72, "{case}: {}", scene.height());
                let places: Vec<Rect> = board.keys().iter().map(|key| scene.place(key.rect)).collect();
                for (i, (key, place)) in board.keys().iter().zip(&places).enumerate() {
                    assert!(place.x >= -0.01 && place.x + place.w <= width + 0.01, "{case} {key:?}");
                    assert!(place.y >= 0.0 && place.y + place.h <= scene.height() + 0.01, "{case} {key:?}");
                    for other in &places[..i] {
                        let across = place.x + place.w > other.x + 0.05 && other.x + other.w > place.x + 0.05;
                        let down = place.y + place.h > other.y + 0.05 && other.y + other.h > place.y + 0.05;
                        assert!(!(across && down), "{case} {key:?}");
                    }
                    (narrow, low) = (narrow.min(place.w), low.min(place.h));
                    if matches!(key.code, Code::Char(c) if c.is_alphabetic()) {
                        letter = letter.min(place.w);
                    }
                }
                // 위의 줄에 있는 것도 화면 안에 있고 서로 겹치지 않는다.
                if layer != Layer::Emoji {
                    // 화면이 낮으면 위의 줄도 40 dp로 낮다.
                    let above = |node: &Node| !matches!(node.target, Target::Key(_));
                    let strip: Vec<Rect> = scene.nodes(0).into_iter().filter(above).map(|node| node.rect).collect();
                    for (i, a) in strip.iter().enumerate() {
                        assert!(a.x >= -0.01 && a.x + a.w <= width + 0.01, "{case} {a:?}");
                        let clear = |b: &Rect| a.x + a.w <= b.x + 0.05 || b.x + b.w <= a.x + 0.05;
                        assert!(strip[..i].iter().all(clear), "{case} {a:?} {strip:?}");
                    }
                }
            }
        }
        // 판의 폭이 정해져 있어 좁은 화면에서는 키도 좁다. 넓은 화면에서 나눈 판은 그보다 넓어야 한다.
        assert!(letter >= if large { 46.0 } else { width.min(640.0) / 10.0 - 1.0 }, "{name} {wanted}: {letter}");
        assert!(narrow >= if large { 36.0 } else { 26.0 } && low >= 28.0, "{name} {wanted}: {narrow} {low}");
        let split = if wanted && large { "나눔" } else { "나누지 않음" };
        if !wanted || large {
            println!(
                "| {name} | {width:.0} x {screen:.0} | {split} | {letter:.0} | {narrow:.0} | {low:.0} | {tall:.0} |"
            );
        }
    }
}

/// 나눈 판을 두 손으로 쥐고 있으면 어느 엄지로든 말하기 시작하고, 같은 자리에서 끝낸다.
#[test]
fn only_the_ring_goes_to_the_hand_on_a_split_board() {
    let build = |side: Option<Side>, voice| {
        let mut scene = open(TEXT, voice);
        scene.resize(Shape { width: 1280.0, screen: 800.0, ..SHAPE });
        scene.set_split([true, true]);
        scene.set_fixable(true, false);
        if let Some(side) = side {
            let grip = if side == Side::Left { Grip::Left } else { Grip::Right };
            scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
        }
        scene
    };
    let places = |scene: &Scene| scene.nodes(3000).iter().map(|node| (node.target, node.rect)).collect::<Vec<_>>();
    let middle = build(None, true).footprint(3000).expect("it floats")[0].center().0;
    for side in [Side::Left, Side::Right] {
        let ring = build(Some(side), true).footprint(3000).expect("it floats")[0].center().0;
        assert!(if side == Side::Left { ring < middle - 300.0 } else { ring > middle + 300.0 }, "{side:?} {ring}");
        for face in [Face::Ready, LISTENING] {
            let [plain, leaned] = [None, Some(side)].map(|side| {
                let mut scene = build(side, false);
                scene.set_face(face.clone(), 0);
                (places(&scene), scene.leaning())
            });
            assert_eq!(leaned, plain, "{side:?} {face:?}");
        }
    }
}

#[test]
fn a_split_board_has_a_microphone_at_both_ends() {
    for left in [true, false] {
        let mut scene = open(TEXT, false);
        scene.resize(Shape { width: 1318.0, screen: 824.0, ..SHAPE });
        assert_eq!(scene.mic_twin(), None);
        scene.set_split([true, true]);
        scene.set_fixable(true, false);
        let (one, other) = (scene.mic_twin().unwrap(), scene.mic_button());
        assert!(one.x <= 3.0 && other.x + other.w >= 1315.0 && one.w == other.w);
        let fix = rect(&scene, Target::Fix, 0);
        assert!(fix.x >= scene.lead() && fix.x + fix.w <= other.x + 0.1, "{fix:?}");
        // 글을 치기 시작해도 자리가 그대로다. 위의 줄의 나머지는 두 버튼의 사이에 있다.
        key(&mut scene, Code::Char('ㄱ'));
        assert_eq!((scene.mic_twin(), scene.mic_button()), (Some(one), other));
        assert!(scene.lead() >= one.x + one.w && scene.tail() <= other.x);
        let (x, y) = if left { one } else { other }.center();
        scene.take_orders();
        scene.take_renamed(1000);
        scene.down(0, x, y, 1000);
        scene.up(0, x, y, 1040);
        assert!(has(&scene.take_orders(), &Order::Listen));
        scene.set_face(LISTENING, 1050);
        scene.take_renamed(1050);
        // 막대는 누른 쪽에서 늘어난다.
        assert_eq!(scene.bar(1050).center().0 < 659.0, left);
        // 곧바로 다시 누른 것은 두 번 누른 것이다.
        scene.down(0, x, y, 1100);
        scene.up(0, x, y, 1120);
        assert!(!has(&scene.take_orders(), &Order::Stop));
        for (x, y) in [one.center(), other.center()] {
            let mut scene = open(TEXT, false);
            scene.resize(Shape { width: 1318.0, screen: 824.0, ..SHAPE });
            scene.set_split([true, true]);
            scene.set_face(LISTENING, 1050);
            scene.nodes(5000);
            scene.take_orders();
            scene.down(0, x, y, 5000);
            scene.up(0, x, y, 5040);
            assert!(has(&scene.take_orders(), &Order::Stop));
        }
    }
}

fn split_scene(cheonjiin: bool) -> Scene {
    let mut scene = open(TEXT, false);
    scene.resize(Shape { width: 1318.0, screen: 824.0, ..SHAPE });
    scene.set_cheonjiin(cheonjiin, 0);
    scene.set_split([true, true]);
    scene
}

/// 말을 마치고 글이 다 나온 뒤 다시 받아쓰기만 남았으면, 양쪽 끝에서 바로 이어 말한다.
#[test]
fn both_ends_listen_again_while_the_text_is_rewritten() {
    for (left, rewriting) in [(true, true), (false, true), (true, false), (false, false)] {
        let mut scene = split_scene(false);
        let end = if left { scene.mic_twin().unwrap() } else { scene.mic_button() };
        scene.set_face(LISTENING, 1000);
        scene.set_face(Face::Transcribing, 5000);
        scene.set_rewriting(rewriting, 5000);
        scene.nodes(8000);
        assert_eq!(scene.offers.at(8000) > 0.99, rewriting);
        scene.take_orders();
        let (x, y) = end.center();
        scene.down(0, x, y, 8000);
        scene.up(0, x, y, 8040);
        // 말한 글이 아직 나오지 않았으면 시작하지 않는다.
        assert_eq!(has(&scene.take_orders(), &Order::Listen), rewriting, "{left}");
        scene.set_rewriting(false, 9000);
        scene.set_face(Face::Ready, 9000);
        assert_eq!(scene.offers.target(), 0.0);
    }
}

/// 화면 낭독기로도 양쪽의 버튼을 따로 누를 수 있다.
#[test]
fn a_screen_reader_finds_the_microphones_at_both_ends() {
    let find = |scene: &Scene, target| scene.nodes(5000).into_iter().filter(|node| node.target == target).count();
    let mut scene = split_scene(false);
    assert_eq!((find(&scene, Target::Mic), find(&scene, Target::MicLeft)), (1, 1));
    let mut ids: Vec<i32> = scene.nodes(5000).iter().map(|node| node.id).collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count);
    scene.take_orders();
    scene.press(Target::MicLeft, 5000);
    assert!(has(&scene.take_orders(), &Order::Listen));
    scene.set_face(LISTENING, 5010);
    assert!(scene.bar(5010).center().0 < 659.0);
    assert_eq!((find(&scene, Target::Done), find(&scene, Target::DoneLeft)), (1, 1));
    scene.press(Target::DoneLeft, 8000);
    assert!(has(&scene.take_orders(), &Order::Stop));
    scene.set_face(Face::Transcribing, 8010);
    scene.set_rewriting(true, 8010);
    assert_eq!((find(&scene, Target::Mic), find(&scene, Target::MicLeft)), (1, 1));
    // 나누지 않은 판에는 하나뿐이다.
    let scene = open(TEXT, false);
    assert_eq!((find(&scene, Target::Mic), find(&scene, Target::MicLeft)), (1, 0));
}

/// 천지인은 마이크가 판에 있다. 막대는 누른 쪽의 키에서 나온다.
#[test]
fn the_bar_comes_from_the_microphone_key_that_was_pressed() {
    for left in [true, false] {
        let mut scene = split_scene(true);
        let keys = scene.keys().board().clone();
        let mics = keys.keys().iter().filter(|key| key.code == Code::Voice).map(|key| scene.place(key.rect));
        let mic = mics.into_iter().find(|rect| (rect.x < 659.0) == left).unwrap();
        let (x, y) = mic.center();
        scene.take_orders();
        scene.down(0, x, y, 1000);
        scene.up(0, x, y, 1040);
        assert!(has(&scene.take_orders(), &Order::Listen));
        scene.set_face(LISTENING, 1050);
        assert_eq!(scene.bar(1050).center().0 < 659.0, left);
    }
}

/// 나눈 판이 음성 판으로 바뀌는 동안 사라지는 키는 있던 자리에서 사라진다.
#[test]
fn leaving_keys_stay_where_they_were() {
    let mut scene = split_scene(false);
    let board = scene.keys().board().clone();
    let before: Vec<Rect> = board.keys().iter().map(|key| scene.cap(key.rect)).collect();
    scene.press(Target::Board, 1000);
    assert!(scene.voice());
    let after: Vec<Rect> = board.keys().iter().map(|key| scene.cap_of(&board, key.rect)).collect();
    assert_eq!(before, after);
    assert!(after.iter().any(|rect| rect.x < 10.0) && after.iter().any(|rect| rect.x + rect.w > 1300.0));
}

#[test]
fn hearing_again_is_told_from_arranging() {
    let mut scene = open(TEXT, true);
    scene.show_rehearing(0);
    assert!(scene.rehears);
    scene.set_arranging(false, 2000);
    assert!(scene.rehears, "the words stay the same while they fade");
    scene.set_arranging(true, 5000);
    assert!(!scene.rehears);
}

/// 길게 누르는 글자가 있는 키와 없는 키가 한 줄에 있어도 글자의 높이는 같다.
#[test]
fn the_letters_of_a_row_stand_on_one_line() {
    let symbols = [Code::Layer(Layer::Symbols)];
    let more = [Code::Layer(Layer::Symbols), Code::Layer(Layer::More)];
    for (kind, codes) in [(TEXT, &[][..]), (TEXT, &symbols), (TEXT, &more), (0x2, &[]), (0x3, &[])] {
        let mut scene = open(kind, false);
        for code in codes {
            let at = scene.keys().board().keys().iter().position(|key| key.code == *code);
            scene.press(Target::Key(at.expect("the key is on the board")), 0);
        }
        let mut texts = Texts::default();
        scene.draw(&mut texts, 9000);
        let mut rows: Vec<(f32, Vec<f32>)> = Vec::new();
        let board = scene.keys().board().clone();
        for key in board.keys().iter().filter(|key| matches!(key.code, Code::Char(_))) {
            let cap = scene.cap(key.rect);
            // 작게 적은 글자는 키의 가운데에서 멀다.
            let inside = |(_, (x, y), _): &&(String, (f32, f32), f32)| {
                (x - cap.center().0).abs() < 0.5 && (y - cap.center().1).abs() < cap.h / 4.0
            };
            let (_, (_, y), _) = texts.0.iter().find(inside).expect("the letter is on the key");
            match rows.iter_mut().find(|(top, _)| (*top - cap.y).abs() < 0.5) {
                Some((_, row)) => row.push(*y),
                None => rows.push((cap.y, vec![*y])),
            }
        }
        for (_, row) in rows {
            assert!(row.iter().all(|y| (y - row[0]).abs() < 0.01), "{kind:#x} {codes:?}: {row:?}");
        }
    }
}

/// 고리의 그림은 칠한 부분의 가운데가 버튼의 가운데에 있다.
#[test]
fn the_icons_of_the_ring_are_centered() {
    #[derive(Default)]
    struct Icons(Vec<(Icon, (f32, f32), f32)>);
    impl Canvas for Icons {
        fn round_rect(&mut self, _: Rect, _: f32, _: Color) {}
        fn shape(&mut self, _: &[Step], _: f32, _: Color) {}
        fn picture(&mut self, _: Rect, _: f32, _: f32) {}
        fn text(&mut self, _: &str, _: (f32, f32), _: Align, _: Type, _: Color) {}
        fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, _: Color) {
            self.0.push((icon, center, size));
        }
        fn width(&mut self, text: &str, kind: Type) -> f32 {
            Texts::default().width(text, kind)
        }
        fn clipped(&mut self, _: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
            draw(self);
        }
    }
    let scene = open(TEXT, true);
    let mut icons = Icons::default();
    scene.draw(&mut icons, 9000);
    for (index, wanted) in [(FIX, Icon::Fix), (ERASE, Icon::Delete), (SPACE, Icon::Space)] {
        let (_, (_, y), size) = icons.0.iter().find(|(icon, ..)| *icon == wanted).expect("the icon is on the ring");
        let ink = wanted.ink();
        let middle = y + (ink.center().1 - Icon::BOX / 2.0) * size / Icon::BOX;
        assert!((middle - scene.fan().spot(index).center().1).abs() < 1.0, "{wanted:?} {middle}");
    }
}

/// 키보드가 닫힌 뒤에 알약에 보이던 글이 남지 않는다.
#[test]
fn what_the_pill_showed_is_not_kept_after_it_is_forgotten() {
    for hints in [false, true] {
        let mut scene = open(1, false);
        scene.set_copied(true);
        scene.set_preview(Some(Preview::Line("복사한 글".to_owned())));
        scene.set_hint(hints.then(|| hint("김민수", "김민서")).flatten());
        scene.draw(&mut Texts::default(), 0);
        assert!(scene.clip.holds_text());
        scene.forget_text();
        assert!(scene.preview.is_none() && scene.hint.is_none() && !scene.clip.holds_text(), "{hints}");
    }
}
