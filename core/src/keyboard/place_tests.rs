//! 위의 줄의 빈 곳을 두 번 두드려 버튼을 옮기는 것. 지금 자리, 두드린 곳, 줄의 상태, 자판, 때를 모두 엮어 본다.
//!
//! 두드린 곳에서 가장 가까운 자리로 간다. 지금 어디에 있는지는 보지 않는다.

use std::fmt::Write;

use super::{
    Face,
    paint::{Align, Canvas, Color, Icon, Rect, Step, Type},
    scene::{Enter, Order, Scene, Shape, Target},
    sudden_tests::{Seen, What, dice},
};
use crate::clip::Preview;
use crate::keys::{Code, Cursor, Editor, Memory, Side};

const START: Cursor = Cursor { start: 0, end: 0, composed: -1 };
const PLACES: [Option<Side>; 3] = [Some(Side::Left), None, Some(Side::Right)];

/// 이름, 폭과 높이(dp), 나눔.
const BOARDS: [(&str, f32, f32, bool); 6] = [
    ("휴대폰", 360.0, 780.0, false),
    ("덮개 화면", 344.0, 882.0, false),
    ("휴대폰 가로", 780.0, 360.0, false),
    ("태블릿", 824.0, 1318.0, false),
    ("태블릿 나눔", 824.0, 1318.0, true),
    ("태블릿 가로 나눔", 1318.0, 824.0, true),
];

const ROWS: [&str; 11] = [
    "비어 있음",
    "글을 친 뒤",
    "낱말의 제안",
    "알림",
    "붙여넣기 버튼",
    "듣는 중",
    "되돌리기",
    "붙여넣기와 되돌리기",
    "복사한 글",
    "찍은 화면",
    "바꿀 말",
];

/// 알약이 있는 줄. 가운데로 정한 마이크 버튼이 줄의 끝에 있다.
const PILLS: [&str; 3] = ["복사한 글", "찍은 화면", "바꿀 말"];

/// 두드리는 때와 횟수.
const TIMES: [&str; 5] = ["멈춰 있음", "옮겨지는 도중", "방금 옮긴 직후", "세 번", "네 번"];

fn name(place: Option<Side>) -> &'static str {
    match place {
        Some(Side::Left) => "왼쪽",
        None => "가운데",
        Some(Side::Right) => "오른쪽",
    }
}

/// 이름과 가운데와, 옅어진 정도.
type Body = (String, (f32, f32), f32);

/// 위의 줄의 버튼의 그림만 적는 그림판. 진하기는 그 그림의 색에 견준다.
#[derive(Default)]
struct Buttons {
    strip: Rect,
    width: f32,
    /// 알약의 바탕의 색.
    fill: u32,
    found: Vec<Body>,
}

impl Canvas for Buttons {
    fn icon(&mut self, icon: Icon, (x, y): (f32, f32), size: f32, _: f32, color: Color) {
        let inside = x + size / 2.0 > 0.0
            && x - size / 2.0 < self.width
            && y + size / 2.0 > 0.0
            && y - size / 2.0 < self.strip.h;
        let shown = matches!(icon, Icon::Voice | Icon::Smile | Icon::Mic | Icon::Paste | Icon::Undo);
        if inside && shown {
            self.found.push((format!("{icon:?}"), (x, y), (color.0 >> 24) as f32 / 255.0));
        }
    }

    fn clipped(&mut self, _: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        draw(self);
    }

    fn round_rect(&mut self, rect: Rect, _: f32, color: Color) {
        let tall = (30.0..40.0).contains(&rect.h) && rect.w > 60.0;
        if color.0 & 0x00ff_ffff == self.fill && tall && rect.y < self.strip.h {
            self.found.push(("알약".to_owned(), rect.center(), (color.0 >> 24) as f32 / 255.0));
        }
    }

    fn shape(&mut self, _: &[Step], _: f32, _: Color) {}

    fn picture(&mut self, rect: Rect, _: f32, alpha: f32) {
        self.found.push(("찍은 화면".to_owned(), rect.center(), alpha));
    }

    fn text(&mut self, text: &str, (x, y): (f32, f32), _: Align, _: Type, color: Color) {
        // 되돌리기의 이름은 버튼이 넓어지면서 드러난다.
        if y < self.strip.h && !["실행취소", "붙여넣기"].contains(&text) {
            let name = if text.contains('→') { "바꿀 말" } else { "글" };
            self.found.push((name.to_owned(), (x, y), (color.0 >> 24) as f32 / 255.0));
        }
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        text.chars().map(crate::keyboard::fit_tests::advance).sum::<f32>() * kind.size
    }

    fn ink(&mut self, text: &str, kind: Type) -> Rect {
        Rect::new(0.0, 0.0, self.width(text, kind), kind.size)
    }
}

/// 마이크 버튼의 면, 음성 키보드와 이모지 버튼의 그림이 보이는 자리와 진하기.
#[derive(Default)]
struct Look {
    mics: Vec<(f32, f32, f32)>,
    others: Vec<(f32, f32, f32)>,
}

struct Rig {
    scene: Scene,
    now: u64,
    row: &'static str,
}

impl Rig {
    fn new(&(_, width, screen, split): &(&str, f32, f32, bool), place: Option<Side>, row: &'static str) -> Self {
        let mut scene = Scene::new(Memory::default());
        scene.resize(Shape { width, insets: [0.0; 3], dp: 1.0, font: 1.0, screen, top: 24.0 });
        scene.set_split([split; 2]);
        scene.set_emojis(true);
        scene.open(Editor::from_editor(1, 0), "", START, Enter::Line, false);
        scene.move_to(place);
        let mut rig = Self { scene, now: 1_000, row };
        rig.wait(1_000);
        rig.fill();
        rig.wait(1_500);
        rig.scene.take_orders();
        rig
    }

    /// 줄을 `row`의 상태로 만든다.
    fn fill(&mut self) {
        match self.row {
            "글을 친 뒤" => {
                self.key(Code::Char('ㅋ'));
                self.key(Code::Space);
            }
            "낱말의 제안" => self.key(Code::Char('ㄱ')),
            "알림" => self.scene.notify("되돌릴 내용이 없습니다".to_owned(), self.now),
            "붙여넣기 버튼" => self.scene.set_copied(true),
            "되돌리기" => self.scene.set_tidied(true, self.now),
            "붙여넣기와 되돌리기" => {
                self.scene.set_copied(true);
                self.scene.set_tidied(true, self.now);
            }
            "복사한 글" => {
                self.scene.set_copied(true);
                self.scene.set_preview(Some(Preview::Line("관리사무소 앞으로 와 주세요, 세 시까지요".to_owned())));
            }
            "찍은 화면" => {
                self.scene.set_image(1, true, true);
                self.scene.set_preview(Some(Preview::Line("방금 찍은 화면".to_owned())));
            }
            "바꿀 말" => self.scene.set_hint(Some(("헥사곤".to_owned(), "Hexagon".to_owned()))),
            "듣는 중" => self.scene.set_face(Face::Listening { since: self.now, unheard: None }, self.now),
            _ => {}
        }
    }

    fn key(&mut self, code: Code) {
        let rect = self.scene.keys().board().find(code).expect("the key is there").rect;
        let at = self.scene.place(rect).center();
        self.tap(at);
        self.wait(60);
    }

    fn frame(&mut self) -> Look {
        self.now += 16;
        while self.scene.wake().is_some_and(|at| at <= self.now) {
            self.scene.tick(self.now);
        }
        let _ = self.scene.take_renamed(self.now);
        let mut seen = Seen::new(self.scene.shape.width);
        self.scene.draw(&mut seen, self.now);
        let strip = self.scene.strip();
        let mut look = Look::default();
        let ink = self.scene.theme().ink.0 & 0x00ff_ffff;
        for mark in seen.marks.iter().filter(|mark| mark.rect.center().1 < strip.h) {
            let span = (mark.rect.x, mark.rect.x + mark.rect.w, mark.alpha);
            match &mark.what {
                What::Fill if mark.is(ink) && mark.rect.h > 30.0 && mark.rect.w < 130.0 => look.mics.push(span),
                What::Icon(Icon::Voice | Icon::Smile) => look.others.push(span),
                _ => {}
            }
        }
        look
    }

    /// 위의 줄에 보이는 버튼의 그림마다 이름과 가운데와, 옅어진 정도.
    fn bodies(&mut self) -> Vec<Body> {
        self.now += 16;
        let (strip, width, fill) =
            (self.scene.strip(), self.scene.shape.width, self.scene.theme().fill.0 & 0x00ff_ffff);
        let mut seen = Buttons { strip, width, fill, ..Buttons::default() };
        self.scene.draw(&mut seen, self.now);
        seen.found
    }

    fn wait(&mut self, ms: u64) {
        (0..ms / 16).for_each(|_| drop(self.frame()));
    }

    fn tap(&mut self, (x, y): (f32, f32)) {
        self.scene.down(0, x, y, self.now);
        self.scene.up(0, x, y, self.now + 10);
    }

    /// 세 자리에서 마이크 버튼의 가운데.
    fn seats(&self) -> [f32; 3] {
        let strip = self.scene.strip();
        PLACES.map(|place| match place {
            None => strip.center().0,
            side => self.scene.mic_home_of(side).center().0,
        })
    }

    /// `place`에 가장 가까운 빈 곳들의 가운데. 버튼이 있어 빈 곳이 없으면 `None`이다.
    fn spot(&self, place: Option<Side>) -> Option<(f32, f32)> {
        let (strip, seats) = (self.scene.strip(), self.seats());
        let y = strip.center().1;
        let nearest = |x: f32| (0..3).min_by(|a, b| (seats[*a] - x).abs().total_cmp(&(seats[*b] - x).abs())).unwrap();
        let free: Vec<_> = (0..strip.w as usize)
            .map(|x| strip.x + x as f32)
            .filter(|&x| PLACES[nearest(x)] == place && self.scene.under(x, y, self.now).is_none())
            .collect();
        // 단추의 틈처럼 손가락이 들어가지 않는 곳은 빈 곳이 아니다.
        (free.len() >= 16).then(|| (free[free.len() / 2], y))
    }

    /// 마이크 버튼이 실제로 그려진 자리.
    fn place(&mut self) -> Option<Option<Side>> {
        let look = self.frame();
        let seats = self.seats();
        let strong: Vec<_> = look.mics.iter().filter(|mic| mic.2 > 0.9).collect();
        match strong[..] {
            [] => None,
            // 나눈 자판의 가운데는 양쪽에 하나씩 있는 것이다.
            [_, _] => Some(None),
            [mic] => {
                let center = (mic.0 + mic.1) / 2.0;
                let near = (0..3).min_by(|a, b| (seats[*a] - center).abs().total_cmp(&(seats[*b] - center).abs()));
                Some(PLACES[near.unwrap()])
            }
            _ => panic!("{strong:?}"),
        }
    }
}

/// 움직이는 동안 어긋난 것.
#[derive(Default)]
struct Faults {
    /// 마이크 버튼이 다른 버튼을 가린 프레임의 수.
    covered: usize,
    /// 마이크 버튼의 가장 좁은 폭과 가장 넓은 폭.
    wide: Option<(f32, f32)>,
}

impl Faults {
    fn see(&mut self, look: &Look) {
        for mic in look.mics.iter().filter(|mic| mic.2 > 0.1) {
            let over = |other: &&(f32, f32, f32)| other.2 > 0.1 && mic.0 < other.1 && other.0 < mic.1;
            self.covered += usize::from(look.others.iter().any(|other| over(&other)));
            let (least, most) = self.wide.unwrap_or((f32::MAX, 0.0));
            self.wide = Some((least.min(mic.1 - mic.0), most.max(mic.1 - mic.0)));
        }
    }
}

/// 표의 한 줄. 어디로 갔는지와 움직이는 동안 어긋난 것을 돌려준다. 그 자리에 버튼이 있어 두드릴 곳이 없으면 `None`이다.
fn run(
    board: &(&str, f32, f32, bool),
    from: Option<Side>,
    to: Option<Side>,
    row: &'static str,
    time: &str,
) -> Option<(Option<Option<Side>>, Faults)> {
    let mut rig = Rig::new(board, from, row);
    let mut faults = Faults::default();
    let mut watch = |rig: &mut Rig, ms: u64| (0..ms / 16).for_each(|_| faults.see(&rig.frame()));
    if matches!(time, "옮겨지는 도중" | "방금 옮긴 직후") {
        // 다른 곳으로 먼저 옮긴다.
        let other = PLACES
            .into_iter()
            .find(|place| *place != from && *place != to)
            .or(PLACES.into_iter().find(|place| *place != from))?;
        let at = rig.spot(other)?;
        rig.tap(at);
        watch(&mut rig, 176);
        rig.tap(at);
        watch(&mut rig, if time == "옮겨지는 도중" { 96 } else { 352 });
    }
    let at = rig.spot(to)?;
    let count = if time == "세 번" {
        3
    } else if time == "네 번" {
        4
    } else {
        2
    };
    for _ in 0..count {
        rig.tap(at);
        watch(&mut rig, 176);
    }
    watch(&mut rig, 1_500);
    // 옮기지 않는 때와 알약이 있는 줄에서는 가운데로 정한 버튼이 줄의 끝에 있기도 하므로, 그린 것이 아니라 정한 것을 본다.
    let went = if stays(board.0, row) || PILLS.contains(&row) { Some(rig.scene.toward()) } else { rig.place() };
    Some((went, faults))
}

/// 두드려도 옮기지 않는 때인지 여부.
fn stays(board: &str, row: &str) -> bool {
    board == "휴대폰 가로" || matches!(row, "낱말의 제안" | "알림" | "듣는 중")
}

/// 어디에 있어야 하는지.
fn wanted(board: &str, from: Option<Side>, to: Option<Side>, row: &str) -> Option<Side> {
    // 가로로 든 휴대폰은 줄이 낮아 늘 처음의 배치다. 제안이나 알림이 있거나 듣는 중에는 줄에 빈 곳이 없다.
    if stays(board, row) { from } else { to }
}

/// 지금 자리, 두드린 곳, 줄의 상태, 자판, 때를 모두 엮은 표. 두드린 곳으로 가고, 마이크 버튼은 다른 버튼을 가리지 않는다.
#[test]
fn two_taps_bring_the_microphone_to_the_tapped_place_in_every_case() {
    let (mut wrong, mut cases) = (String::new(), 0);
    for board in &BOARDS {
        for (row, time) in ROWS.into_iter().flat_map(|row| TIMES.map(|time| (row, time))) {
            for (from, to) in PLACES.into_iter().flat_map(|from| PLACES.map(|to| (from, to))) {
                let Some((went, faults)) = run(board, from, to, row, time) else { continue };
                cases += 1;
                let want = wanted(board.0, from, to, row);
                if went != Some(want) || faults.covered > 0 {
                    let (went, covered) = (went.map_or("없음", name), faults.covered);
                    let (from, to, want) = (name(from), name(to), name(want));
                    let _ = writeln!(
                        wrong,
                        "{} > {row} > {time} > {from}에서 {to} 두드림: {went}({want}이어야 함), 가린 프레임 {covered}",
                        board.0
                    );
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
    assert!(cases > 1_500, "{cases}");
}

/// 버튼의 폭은 자리마다 같고, 옮겨지는 동안 커지거나 작아지지 않는다.
#[test]
fn the_microphone_keeps_its_size_while_it_moves() {
    for board in BOARDS.iter().filter(|board| !board.3 && board.0 != "휴대폰 가로") {
        for (from, to) in PLACES.into_iter().flat_map(|from| PLACES.map(|to| (from, to))) {
            for time in TIMES {
                let Some((_, faults)) = run(board, from, to, "비어 있음", time) else { continue };
                let (least, most) = faults.wide.expect("the microphone is always there");
                assert!(most - least < 0.5, "{} {from:?} {to:?} {time}: {least} {most}", board.0);
            }
        }
    }
}

/// 어떤 차례와 사이로 두드려도 마지막으로 두 번 두드린 곳에 멈추고, 어느 프레임에서도 다른 버튼을 가리지 않는다.
#[test]
fn the_microphone_stops_where_it_was_last_sent() {
    for (index, board) in BOARDS.iter().enumerate().filter(|(_, board)| board.0 != "휴대폰 가로") {
        for round in 0..40 {
            let pick = |step: usize, what: &str, of: u64| dice((index, round, step, what)) % of;
            let mut rig = Rig::new(board, PLACES[round % 3], ROWS[[0, 0, 1, 4][round % 4]]);
            let (mut want, mut faults, mut path) = (rig.scene.toward(), Faults::default(), Vec::new());
            for step in 0..8 {
                let to = PLACES[pick(step, "자리", 3) as usize];
                // 그 자리에 버튼이 있으면 두드릴 빈 곳이 없다.
                let Some(at) = rig.spot(to) else { continue };
                let (gap, rest) = (40 + pick(step, "사이", 300), [0, 48, 160, 320, 700][pick(step, "쉼", 5) as usize]);
                path.push(format!("{} {gap} {rest}", name(to)));
                for ms in [gap, rest] {
                    rig.tap(at);
                    (0..ms / 16).for_each(|_| faults.see(&rig.frame()));
                }
                want = to;
            }
            (0..100).for_each(|_| faults.see(&rig.frame()));
            let orders = rig.scene.take_orders();
            assert!(
                !orders.iter().any(|order| matches!(order, Order::Listen | Order::Type(_))),
                "{path:?}: {orders:?}"
            );
            let went = rig.place();
            assert_eq!((went, faults.covered), (Some(want), 0), "{} {round} {path:?}", board.0);
        }
    }
}

/// 버튼은 옅어지며 사라지거나 나타나지 않는다. 보이는 채로 미끄러지거나, 화면의 모서리로 들어가고 모서리에서 나온다. 한 프레임에
/// 건너뛰는 것도 없고, 앞에도 뒤에도 있는 것은 그 자리에 그대로 있다.
#[test]
fn nothing_fades_or_jumps_while_the_buttons_move() {
    for board in BOARDS.iter().filter(|board| board.0 != "휴대폰 가로") {
        let rows = ROWS.into_iter().filter(|row| !["글을 친 뒤", "낱말의 제안", "알림", "듣는 중"].contains(row));
        for (row, emojis) in rows.flat_map(|row| [(row, true), (row, false)]) {
            // 버튼의 폭보다 멀리 건너뛰지 않는다. 아주 넓은 나눈 판에서는 줄을 가로지르는 것이 그만큼 빠르다.
            let most = (board.1 * 0.065).max(44.0);
            for (from, to, turns) in PLACES
                .into_iter()
                .flat_map(|from| PLACES.map(|to| (from, to)))
                .filter(|(from, to)| from != to)
                .flat_map(|(from, to)| [None, Some(4), Some(10)].map(|turns| (from, to, turns)))
            {
                let mut rig = Rig::new(board, from, row);
                rig.scene.set_emojis(emojis);
                rig.wait(1_500);
                let mut last = rig.bodies();
                rig.scene.move_to(to);
                for frame in 0..60 {
                    if turns == Some(frame) {
                        rig.scene.move_to(from);
                    }
                    let bodies = rig.bodies();
                    let case = format!("{} {row} {emojis} {from:?} {to:?} {turns:?} {frame}", board.0);
                    for (name, (x, y), alpha) in &bodies {
                        // 자리가 모자라 바꿀 말을 뺐던 좁은 알약은, 다 미끄러진 뒤에 제자리에서 글만 바뀐다.
                        if row == "바꿀 말" && ["바꿀 말", "글"].contains(&&**name) && !rig.scene.is_sliding(rig.now)
                        {
                            continue;
                        }
                        assert!(*alpha > 0.99, "{case}: {name} {alpha}");
                        // 보이던 것은 이어서 오고, 새로 보이는 것은 끝에서 나온다.
                        let near = last
                            .iter()
                            .any(|(other, at, _)| other == name && (at.0 - x).abs() < most && (at.1 - y).abs() < 0.5);
                        let enters = *x < 24.0 || *x > board.1 - 24.0;
                        assert!(near || enters, "{case}: {name} {x} {y}: {last:?}");
                    }
                    for (name, (x, y), _) in &last {
                        if row == "바꿀 말" && ["바꿀 말", "글"].contains(&&**name) && !rig.scene.is_sliding(rig.now)
                        {
                            continue;
                        }
                        let near = bodies
                            .iter()
                            .any(|(other, at, _)| other == name && (at.0 - x).abs() < most && (at.1 - y).abs() < 0.5);
                        let leaves = *x < 24.0 || *x > board.1 - 24.0;
                        assert!(near || leaves, "{case}: {name} {x} {y} 사라짐: {bodies:?}");
                    }
                    last = bodies;
                }
            }
        }
    }
}

/// 왼쪽과 가운데를 오가면 음성 키보드와 이모지 버튼은 움직이지 않는다.
#[test]
fn what_stays_in_its_place_does_not_move() {
    for board in BOARDS.iter().filter(|board| board.0 != "휴대폰 가로") {
        for (from, to) in [(Some(Side::Left), None), (None, Some(Side::Left))] {
            let mut rig = Rig::new(board, from, "비어 있음");
            let edge = |rig: &mut Rig| {
                let bodies = rig.bodies();
                // 나눈 판에서는 왼쪽의 마이크 버튼도 그대로다.
                let stays = |name: &str, x: f32| name != "Mic" || board.3 && x < board.1 / 2.0;
                bodies.into_iter().filter(|(name, (x, _), _)| stays(name, *x)).collect::<Vec<_>>()
            };
            let before = edge(&mut rig);
            assert_eq!(before.len(), if board.3 { 3 } else { 2 });
            rig.scene.move_to(to);
            (0..60).for_each(|frame| assert_eq!(edge(&mut rig), before, "{} {from:?} {to:?} {frame}", board.0));
        }
    }
}

/// 이모지 판을 연 자리를 다시 누르면 닫힌다.
#[test]
fn the_emoji_button_stays_where_it_was_pressed() {
    for (board, place) in BOARDS.iter().flat_map(|board| PLACES.map(|place| (board, place))) {
        let mut rig = Rig::new(board, place, "비어 있음");
        let at = rig.scene.emojis_button().center();
        for open in [true, false] {
            rig.tap(at);
            rig.wait(800);
            assert_eq!(rig.scene.emojis_open(), open, "{} {place:?}", board.0);
        }
    }
}

/// 옮긴 직후에 마이크 버튼을 급히 이어 눌러도 곧 듣기 시작한다. 네 번 이어서 두드린 것으로는 시작하지 않는다.
#[test]
fn a_moved_microphone_listens_soon_even_when_pressed_in_a_hurry() {
    for board in BOARDS.iter().filter(|board| board.0 != "휴대폰 가로") {
        for gap in [96, 192, 288, 320] {
            let mut rig = Rig::new(board, Some(Side::Left), "비어 있음");
            let at = rig.scene.mic_home_of(Some(Side::Right)).center();
            let moved = rig.now + 176;
            for _ in 0..2 {
                rig.tap(at);
                rig.wait(176);
            }
            assert_eq!(rig.scene.toward(), Some(Side::Right));
            rig.scene.take_orders();
            let started = loop {
                rig.tap(at);
                if rig.scene.take_orders().contains(&Order::Listen) {
                    break rig.now - moved;
                }
                rig.wait(gap);
                assert!(rig.now < moved + 2_000, "{} {gap}", board.0);
            };
            assert!((300..=600 + gap).contains(&started), "{} {gap}: {started}", board.0);
        }
    }
}

/// 듣는 동안 완료의 그림은 누르는 자리의 안에 있고, 시작한 마이크 버튼의 자리를 다시 누르면 끝난다. 파형은 그 바로 옆부터 눌린다.
#[test]
fn listening_ends_at_the_microphone_and_the_wave_opens_beside_it() {
    for (board, place) in BOARDS.iter().flat_map(|board| PLACES.map(|place| (board, place))) {
        for emojis in [false, true] {
            let mut rig = Rig::new(board, place, "비어 있음");
            rig.scene.set_emojis(emojis);
            rig.wait(500);
            let (mics, strip) = ([rig.scene.mic_twin(), Some(rig.scene.mic_button())], rig.scene.strip());
            rig.scene.set_face(Face::Listening { since: rig.now, unheard: None }, rig.now);
            rig.wait(1_000);
            let case = format!("{} {place:?} {emojis}", board.0);
            let under = |x: f32| rig.scene.under(x, strip.center().1, rig.now);
            let mark = rig.scene.done_mark();
            assert_eq!(under(mark.center().0), Some(Target::Done), "{case}");
            let side = rig.scene.strip_side();
            if side.is_none() && !board.3 {
                continue;
            }
            for mic in mics.into_iter().flatten() {
                assert_eq!(under(mic.center().0), Some(Target::Done), "{case}");
                // 마이크 버튼의 안쪽 끝을 넘으면 파형이다.
                let inner = if mic.center().0 < strip.center().0 { mic.x + mic.w + 4.0 } else { mic.x - 4.0 };
                assert_eq!(under(inner), Some(Target::Expand), "{case}");
            }
        }
    }
}

/// 복사한 것이나 바꿀 말의 알약이 있어도 두드릴 빈 곳이 있다. 알약을 두드린 것은 옮기는 것이 아니다.
#[test]
fn there_is_room_to_tap_beside_a_pill() {
    for (board, place) in BOARDS.iter().flat_map(|board| PLACES.map(|place| (board, place))) {
        if board.0 == "휴대폰 가로" {
            continue;
        }
        for row in PILLS {
            let rig = Rig::new(board, place, row);
            let strip = rig.scene.strip();
            let y = strip.center().1;
            let free: Vec<_> = (0..strip.w as usize)
                .filter_map(|x| rig.scene.vacant(strip.x + x as f32, y, rig.now))
                .filter(|to| *to != place)
                .collect();
            assert!(free.len() >= 40, "{} {place:?} {row}: {}", board.0, free.len());
            let (x, y) = rig.scene.pill_button().center();
            assert_eq!(rig.scene.vacant(x, y, rig.now), None);
        }
    }
}

/// 쪽을 옮기지 않아도, 옆에 버튼이 생기거나 없어져 자리가 바뀐 버튼은 이어서 미끄러진다.
#[test]
fn a_button_that_gives_way_slides_to_its_new_place() {
    type Act = fn(&mut Scene, u64);
    let undone: Act = |scene, now| scene.set_tidied(false, now);
    let tidied: Act = |scene, now| scene.set_tidied(true, now);
    let pasted: Act = |scene, _| scene.set_copied(false);
    let copied: Act = |scene, _| scene.set_copied(true);
    for (board, place) in BOARDS.iter().flat_map(|board| PLACES.map(|place| (board, place))) {
        for (row, act) in [
            ("붙여넣기와 되돌리기", undone),
            ("붙여넣기 버튼", tidied),
            ("붙여넣기와 되돌리기", pasted),
            ("되돌리기", copied),
        ] {
            for emojis in [true, false] {
                let mut rig = Rig::new(board, place, row);
                rig.scene.set_emojis(emojis);
                rig.wait(1_500);
                let mut last = rig.bodies();
                let first = last.clone();
                act(&mut rig.scene, rig.now);
                let frames: Vec<_> = (0..60).map(|_| rig.bodies()).collect();
                let after = frames.last().unwrap();
                let there = |all: &[Body], name: &str| all.iter().any(|(other, ..)| other == name);
                // 앞에도 뒤에도 있는 것만 본다. 생기거나 없어지는 것은 제자리에서 나타나고 사라진다.
                for name in ["Paste", "Undo"].into_iter().filter(|name| there(&first, name) && there(after, name)) {
                    for (frame, bodies) in frames.iter().enumerate() {
                        let case = format!("{} {place:?} {row} {emojis} {frame} {name}", board.0);
                        let find = |all: &[Body]| all.iter().filter(|body| body.0 == name).cloned().collect::<Vec<_>>();
                        let (now, was) = (find(bodies), find(&last));
                        assert!(now.len() == 1 && now[0].2 > 0.99, "{case}: {now:?}");
                        assert!((now[0].1.0 - was[0].1.0).abs() < 44.0, "{case}: {was:?} {now:?}");
                        last.clone_from(bodies);
                    }
                    last.clone_from(&first);
                }
            }
        }
    }
}
