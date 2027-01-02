//! 위의 줄의 빈 곳을 두 번 두드려 버튼을 옮기는 것. 지금 자리, 두드린 곳, 줄의 상태, 자판, 때를 모두 엮어 본다.
//!
//! 두드린 곳에서 가장 가까운 자리로 간다. 지금 어디에 있는지는 보지 않는다.

use std::fmt::Write;

use super::{
    Face,
    paint::Icon,
    scene::{Enter, Order, Scene, Shape},
    sudden_tests::{Seen, What, dice},
};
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

const ROWS: [&str; 6] = ["비어 있음", "글을 친 뒤", "낱말의 제안", "알림", "붙여넣기 버튼", "듣는 중"];

/// 두드리는 때와 횟수.
const TIMES: [&str; 5] = ["멈춰 있음", "옮겨지는 도중", "방금 옮긴 직후", "세 번", "네 번"];

fn name(place: Option<Side>) -> &'static str {
    match place {
        Some(Side::Left) => "왼쪽",
        None => "가운데",
        Some(Side::Right) => "오른쪽",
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
    // 옮기지 않는 때에는 가운데로 정한 버튼이 줄의 끝에 있기도 하므로, 그린 것이 아니라 정한 것을 본다.
    let went = if stays(board.0, row) { Some(rig.scene.toward()) } else { rig.place() };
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
    assert!(cases > 900, "{cases}");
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

/// 나눈 자판에서는 마이크 버튼이 늘 바깥쪽 끝에 같은 폭으로 있다. 양쪽에서 한쪽으로 모으면 그쪽은 그대로 있고, 반대쪽으로 옮길 때도 줄이 비는
/// 프레임이 없다.
#[test]
fn a_split_board_keeps_what_stays_and_is_never_empty() {
    for board in BOARDS.iter().filter(|board| board.3) {
        for (from, to) in PLACES.into_iter().flat_map(|from| PLACES.map(|to| (from, to))).filter(|(a, b)| a != b) {
            let mut rig = Rig::new(board, from, "비어 있음");
            let (strip, before) = (rig.scene.strip(), rig.frame());
            let at = rig.spot(to).expect("the middle of the row is vacant");
            rig.tap(at);
            rig.tap(at);
            let looks: Vec<_> = (0..60).map(|_| rig.frame()).collect();
            let after = looks.last().unwrap();
            let strong = |marks: &[(f32, f32, f32)]| marks.iter().map(|mark| mark.2).fold(0.0, f32::max);
            for (frame, look) in looks.iter().enumerate() {
                let case = format!("{} {from:?} {to:?} {frame}", board.0);
                assert!(strong(&look.mics) > 0.3 && strong(&look.others) > 0.3, "{case}: {:?}", look.mics);
                // 앞에도 뒤에도 있는 것은 그 자리에 그대로 있다.
                let stays = |all: fn(&Look) -> &Vec<(f32, f32, f32)>| {
                    let kept = all(&before).iter().filter(|mark| all(after).contains(mark));
                    kept.for_each(|mark| assert!(all(look).contains(mark), "{case}: {mark:?} {:?}", all(look)));
                };
                stays(|look| &look.mics);
                stays(|look| &look.others);
                for mic in &look.mics {
                    let (near, width) = ((mic.0 - strip.x).min(strip.x + strip.w - mic.1), mic.1 - mic.0);
                    assert!(
                        near < 8.0 && (width - (before.mics[0].1 - before.mics[0].0)).abs() < 0.1,
                        "{case}: {mic:?}"
                    );
                }
            }
            let kept = before.mics.iter().filter(|mic| after.mics.contains(mic)).count();
            assert_eq!(kept, usize::from(from.is_none() || to.is_none()), "{from:?} {to:?}");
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
