//! 화면 낭독기가 읽는 목록과, 판이 바뀐 뒤 초점이 있는 곳.

use super::{
    Face,
    scene::{Enter, Order, SWITCH, Scene, Shape},
};
use crate::{
    keys::{Action, Cursor, Editor, Hangul, Memory},
    reader::{CLICK, FOCUS, FOCUSED, Focus, Told},
};

const PHONE: Shape = Shape { width: 360.0, insets: [0.0; 3], dp: 1.0, font: 1.0, screen: 780.0, top: 0.0 };
const TABLET: Shape = Shape { width: 1318.0, screen: 824.0, ..PHONE };
const TEXT: i32 = 0x1;
const LISTENING: Face = Face::Listening { since: 0, unheard: None };

/// 화면 낭독기를 켜고 쓰는 사람. 키를 짚어 초점을 두고 두 번 두드려 누른다.
struct Rig {
    scene: Scene,
    focus: Focus,
    now: u64,
}

impl Rig {
    fn new(shape: Shape) -> Self {
        let mut scene = Scene::new(Memory::default());
        scene.resize(shape);
        let start = Cursor { start: 0, end: 0, composed: -1 };
        scene.open(Editor::from_editor(TEXT, 0), "", start, Enter::Line, false);
        Self { scene, focus: Focus::default(), now: 10_000 }
    }

    fn split() -> Self {
        let mut rig = Self::new(TABLET);
        rig.scene.set_split([true, true]);
        rig
    }

    fn names(&self) -> Vec<String> {
        self.scene.entries(self.now).into_iter().map(|entry| entry.name).collect()
    }

    fn point(&mut self, name: &str) {
        let entries = self.scene.entries(self.now);
        let id = entries.iter().find(|entry| entry.name == name).unwrap_or_else(|| panic!("{name} is not there")).id;
        self.focus.perform(&entries, id, FOCUS, || false);
        assert_eq!(self.on(), name);
    }

    /// 초점이 있는 것을 두 번 두드린다.
    fn tap(&mut self) -> Vec<Order> {
        self.now += 2000;
        let id = self.focus.focused().expect("something has the focus").id;
        let entries = self.scene.entries(self.now);
        let (scene, now) = (&mut self.scene, self.now);
        assert!(self.focus.perform(&entries, id, CLICK, || scene.press_id(id, now)));
        self.settle();
        self.scene.take_orders()
    }

    fn settle(&mut self) {
        if self.scene.take_renamed(self.now) {
            self.focus.changed(|| self.scene.entries(self.now));
        }
    }

    /// 초점이 있는 것의 이름.
    fn on(&self) -> &str {
        self.focus.focused().map_or("", |entry| &entry.name)
    }
}

#[test]
fn the_focus_stays_where_it_was_pressed_when_the_board_changes() {
    for make in [|| Rig::new(PHONE), Rig::split] {
        let mut rig = make();
        rig.point("기호");
        for expected in ["문자 키보드", "기호", "문자 키보드"] {
            rig.focus.take();
            rig.tap();
            assert_eq!(rig.on(), expected);
            // 시스템에도 초점을 옮겼다고 알려야 화면 낭독기가 새 이름을 읽는다.
            let moved = |told: &Told| matches!(told, Told::One(FOCUSED, entry) if entry.name == expected);
            assert!(rig.focus.take().iter().any(moved), "{expected}");
        }
        rig.point("기호 더 보기");
        rig.tap();
        assert_eq!(rig.on(), "기호");
        rig.tap();
        assert_eq!(rig.on(), "기호 더 보기");
    }
}

#[test]
fn a_key_that_is_on_both_boards_keeps_the_focus() {
    for make in [|| Rig::new(PHONE), Rig::split] {
        let mut rig = make();
        rig.point("기호");
        rig.tap();
        rig.point("한/영 전환");
        for _ in 0..3 {
            rig.focus.take();
            let orders = rig.tap();
            assert!(!orders.iter().any(|order| matches!(order, Order::Type(Action::Commit(_)))), "{orders:?}");
            assert_eq!(rig.on(), "한/영 전환");
            // 초점이 그대로이므로 옮겼다고 알리지 않는다.
            assert!(!rig.focus.take().iter().any(|told| matches!(told, Told::One(FOCUSED, _))));
        }
        rig.point("스페이스");
        rig.scene.switch_language(rig.now);
        rig.settle();
        assert_eq!(rig.on(), "스페이스");
    }
}

#[test]
fn the_same_button_starts_and_finishes() {
    // 나눈 자판의 두 버튼은 저마다 초점을 지킨다.
    for (mut rig, count) in [(Rig::new(PHONE), 1), (Rig::split(), 2)] {
        for nth in 0..count {
            let entries = rig.scene.entries(rig.now);
            let mics: Vec<_> = entries.iter().filter(|entry| entry.name == "받아쓰기 시작").collect();
            assert_eq!(mics.len(), count);
            let id = mics[nth].id;
            rig.focus.perform(&entries, id, FOCUS, || false);
            assert!(rig.tap().contains(&Order::Listen));
            rig.scene.set_face(LISTENING, rig.now);
            rig.settle();
            assert_eq!((rig.on(), rig.focus.is_on(id)), ("받아쓰기 완료", true));
            assert!(rig.tap().contains(&Order::Stop));
            if count > 1 {
                // 전사하는 동안에는 위의 줄에 막대 하나만 있다.
                rig.scene.set_face(Face::Ready, rig.now);
                rig.settle();
                continue;
            }
            rig.scene.set_face(Face::Transcribing, rig.now);
            rig.settle();
            rig.scene.set_face(Face::Ready, rig.now);
            rig.settle();
            assert_eq!((rig.on(), rig.focus.is_on(id)), ("받아쓰기 시작", true));
        }
    }
}

/// 말이 없어 듣기가 저절로 끝나는 순간에 완료를 두 번 두드렸다. 다시 듣기 시작하지 않는다.
#[test]
fn finishing_just_after_it_ended_by_itself_does_not_start_again() {
    for mut rig in [Rig::new(PHONE), Rig::split()] {
        for next in [Face::Transcribing, Face::Ready] {
            rig.scene.set_face(LISTENING, rig.now);
            rig.settle();
            rig.point("받아쓰기 완료");
            let id = rig.focus.focused().unwrap().id;
            rig.now += 5000;
            rig.scene.set_rewriting(next == Face::Transcribing, rig.now);
            rig.scene.set_face(next, rig.now);
            rig.settle();
            rig.scene.take_orders();
            assert!(!rig.scene.press_id(id, rig.now + 900));
            assert!(!rig.scene.take_orders().contains(&Order::Listen));
            // 조금 뒤에 누르면 시작한다.
            assert!(rig.scene.press_id(id, rig.now + 1100));
            assert!(rig.scene.take_orders().contains(&Order::Listen));
            rig.now += 3000;
        }
    }
}

#[test]
fn everything_on_every_board_has_its_own_number() {
    let check = |rig: &Rig, case: &str| {
        let entries = rig.scene.entries(rig.now);
        for (i, entry) in entries.iter().enumerate() {
            assert!((0..1_000_000).contains(&entry.id) && !entry.name.is_empty(), "{case} {entry:?}");
            let same = entries[..i].iter().find(|other| other.id == entry.id);
            assert_eq!(same, None, "{case} {entry:?}");
        }
    };
    for hangul in Hangul::ALL {
        for make in [|| Rig::new(PHONE), Rig::split] {
            for voice in [false, true] {
                // 글, 이메일, 주소, 비밀번호, 숫자, 전화번호.
                for input_type in [0x1, 0x21, 0x11, 0x81, 0x2, 0x3] {
                    let mut rig = make();
                    rig.scene.set_cheonjiin(hangul == Hangul::Cheonjiin, rig.now);
                    let start = Cursor { start: 0, end: 0, composed: -1 };
                    rig.scene.open(Editor::from_editor(input_type, 0), "", start, Enter::Line, voice);
                    let case = format!("{hangul:?} {voice} {input_type:#x}");
                    check(&rig, &case);
                    for name in ["기호", "기호 더 보기", "한/영 전환", "문자 키보드", "한/영 전환", "이모지"]
                    {
                        if rig.names().iter().any(|other| other == name) {
                            rig.point(name);
                            rig.tap();
                            check(&rig, &format!("{case} {name}"));
                        }
                    }
                    rig.scene.set_face(LISTENING, rig.now);
                    check(&rig, &format!("{case} 듣는 중"));
                    for rewriting in [false, true] {
                        rig.scene.set_rewriting(rewriting, rig.now);
                        rig.scene.set_face(Face::Transcribing, rig.now);
                        check(&rig, &format!("{case} 전사 중, 다시 받아씀: {rewriting}"));
                    }
                    for fix in [false, true] {
                        rig.scene.set_face(Face::Blocked { reason: "모델", fix }, rig.now);
                        check(&rig, &format!("{case} 막힘, 앱을 엶: {fix}"));
                    }
                }
            }
        }
    }
}

#[test]
fn a_split_board_is_read_row_by_row() {
    let rig = Rig::split();
    let entries = rig.scene.entries(rig.now);
    let keys: Vec<_> = entries.iter().filter(|entry| entry.types).collect();
    assert!(keys.is_sorted_by_key(|entry| (entry.rect.y, entry.rect.x)));
    let row: Vec<_> =
        keys.iter().skip_while(|entry| entry.name != "shift").map(|entry| &*entry.name).take(12).collect();
    assert_eq!(row, ["shift", "ㅋ", "ㅌ", "ㅊ", "ㅍ", "ㅠ", "ㅠ", "ㅜ", "ㅡ", "쉼표", "마침표", "shift"]);
    let ends = entries.iter().filter(|entry| entry.name == "받아쓰기 시작").map(|entry| entry.rect.center().0);
    let ends: Vec<_> = ends.collect();
    assert!(ends[0] < 100.0 && ends[1] > 1218.0, "{ends:?}");
}

#[test]
fn the_space_bar_offers_to_switch_the_language() {
    let mut rig = Rig::new(PHONE);
    let entries = rig.scene.entries(rig.now);
    let more = entries.iter().filter_map(|entry| Some((&*entry.name, entry.more?)));
    let swipes = rig.scene.keys().swipes();
    assert_eq!(more.collect::<Vec<_>>(), if swipes { vec![("스페이스", (SWITCH, "한/영 전환"))] } else { vec![] });
}
