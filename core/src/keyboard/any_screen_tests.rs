//! 음성 키보드의 모든 상태가 어느 크기와 배율의 화면에서도 맞는지 본다.

use std::collections::BTreeMap;

use super::{
    Face,
    paint::Rect,
    scene::{Enter, Node, Scene, Shape, Target},
    sudden_tests::{EVENTS, START, Seen, What, clashes, dice, name, place_editor},
};
use crate::{
    clip::Preview,
    keys::{Code, Editor, Gestures, Key, Layer, Memory, Side},
    say::{Locale, within},
    sizes::{DEVICES, SIZES, Size, density, random},
};

/// 누를 수 있는 것의 가장 작은 크기(dp).
const LEAST: f32 = 40.0;

/// 높이가 660 dp보다 낮은 화면에서는 고리를 줄이므로, 거기에 있는 버튼도 작다.
const LEAST_OF_LOW_RING: f32 = 30.0;

/// 화면 하나와, 그것을 어떻게 내주는지.
#[derive(Clone, Copy, Debug)]
struct Case {
    size: Size,
    dp: f32,
    font: f32,
    snug: bool,
    /// 상태 막대의 높이(dp). 시스템은 키보드의 창에 그 아래만 내준다.
    bar: f32,
    side: Option<Side>,
}

impl Case {
    /// `seed`마다 다른 글자 크기, 배율, 창, 버튼의 쪽을 고른다.
    fn new(size: Size, seed: u64) -> Self {
        let pick = |what: &str, most: u64| (dice((seed, size.name, what)) % most) as usize;
        Self {
            size,
            // 설정에서 화면의 크기를 바꾸면 딱 떨어지지 않는 배율이 된다.
            dp: (240 + pick("배율", 401)) as f32 / 160.0,
            font: [1.0, 1.3, 2.0][pick("글자", 3)],
            // 짧은 변이 600 dp 이상인 기기에서만 창을 필요한 만큼만 둔다.
            snug: size.width.min(size.height) >= 600.0 && pick("창", 2) == 1,
            bar: [0.0, 24.0, 30.0, 48.0, 60.0][pick("막대", 5)],
            side: [None, Some(Side::Left), Some(Side::Right)][pick("쪽", 3)],
        }
    }

    fn shape(&self) -> Shape {
        let Size { width, height, .. } = self.size;
        let insets = [0.0, 0.0, (24.0 * self.dp).round()];
        Shape {
            width: (width * self.dp).round(),
            insets,
            dp: self.dp,
            font: self.font,
            screen: (height * self.dp).round(),
            top: (self.bar * self.dp).round(),
        }
    }

    /// 화면의 크기를 알리고 배치한다.
    fn fit(&self, scene: &mut Scene) {
        scene.set_snug(self.snug);
        scene.resize(self.shape());
        scene.lay();
    }

    fn scene(&self, voice: bool, floats: bool) -> Scene {
        let mut scene = Scene::new(Memory::default());
        self.fit(&mut scene);
        scene.set_split([self.font < 2.0; 2]);
        scene.set_emojis(true);
        scene.set_grounded(!floats);
        scene.open(Editor::from_editor(1, 4), "", START, Enter::Send, voice);
        scene.move_to(self.side);
        scene
    }

    /// `ms` 동안 그린다. 마지막 모습을 돌려준다.
    fn wait(&self, scene: &mut Scene, now: &mut u64, ms: u64) -> Seen {
        let mut seen = Seen::default();
        let end = *now + ms;
        for step in [0, 16, 32, ms / 2, ms - 32, ms - 16, ms] {
            *now = (end - ms + step).max(*now);
            while scene.wake().is_some_and(|at| at <= *now) {
                scene.tick(*now);
            }
            scene.footprint(*now);
            if scene.is_misfit() {
                scene.lay();
            }
            seen = Seen::new(self.shape().width);
            scene.draw(&mut seen, *now);
        }
        seen
    }

    /// 지금 보이는 것에서 어긋난 것.
    fn faults(&self, scene: &Scene, seen: &Seen, now: u64) -> Vec<(String, String)> {
        let (shape, dp) = (self.shape(), self.dp);
        let (top, bottom) = (-scene.headroom(), scene.height());
        let mut found = Vec::new();
        let window = scene.headroom() + scene.height();
        let most = (shape.screen - self.bar * self.dp).round();
        if window > most + 1.0 {
            found.push(("창이 내준 높이보다 큼".to_owned(), format!("{:.0} dp 넘침", (window - most) / dp)));
        }
        for mark in &seen.marks {
            let Rect { x, y, w, h } = mark.shown;
            let over = (top - y).max(y + h - bottom) / dp;
            if over > 1.0 {
                found.push((format!("위나 아래로 나감: {}", name(mark, scene)), format!("{over:.0} dp")));
            }
            let over = (-x).max(x + w - shape.width) / dp;
            if over > 1.0 && matches!(mark.what, What::Text(_) | What::Icon(_)) {
                found.push((format!("옆으로 나감: {}", name(mark, scene)), format!("{over:.0} dp")));
            }
        }
        // 작은 글자를 키의 위에 적으면 글의 줄은 닿아도 글자는 닿지 않는다.
        let mut marks = seen.marks.clone();
        for mark in marks.iter_mut().filter(|mark| matches!(mark.what, What::Text(_))) {
            mark.shown = mark.shown.inset_by(0.0, mark.shown.h * 0.15);
        }
        for (a, b) in clashes(&marks) {
            found.push((format!("겹침: {} + {}", name(a, scene), name(b, scene)), String::new()));
        }
        let nodes = scene.nodes(now);
        // 전사하는 동안의 마이크는 읽기만 한다.
        let waits = *scene.face() == Face::Transcribing;
        let plain = |node: &&Node| match node.target {
            Target::Key(_) | Target::Emoji(_) => false,
            Target::Mic | Target::MicLeft => !waits,
            _ => true,
        };
        let kind = |node: &Node| format!("{:?}", node.target);
        for node in nodes.iter().filter(plain) {
            let Rect { x, y, w, h } = node.rect;
            let over = (-x).max(x + w - shape.width).max(top - y).max(y + h - bottom) / dp;
            if over > 1.0 {
                found.push((format!("누르는 곳이 창 밖: {}", kind(node)), format!("{over:.0} dp")));
            }
            // 둥근 고리의 버튼은 자리가 네모가 아니므로, 눌리는 곳을 점마다 눌러 잰다.
            let target = single(node.target);
            let (cx, cy) = node.rect.center();
            let hits = |x: f32, y: f32| scene.under(x, y, now).map(single) == Some(target);
            if !hits(cx, cy) {
                let other = scene.under(cx, cy, now);
                found.push((format!("가운데를 눌러도 눌리지 않음: {}", kind(node)), format!("{other:?}")));
                continue;
            }
            let reach = |dx: f32, dy: f32| {
                let inside = |step: f32| {
                    let (x, y) = (cx + dx * step, cy + dy * step);
                    (0.0..=shape.width).contains(&x) && y >= top && y <= bottom && hits(x, y)
                };
                (1..200).map(|step| step as f32 * dp).take_while(|&step| inside(step)).last().unwrap_or(0.0) / dp
            };
            let [wide, tall] = [(1.0, 0.0), (0.0, 1.0)].map(|(dx, dy)| reach(dx, dy) + reach(-dx, -dy) + 1.0);
            let least = match node.target {
                // 좁은 화면에서는 이모지의 묶음이 한 줄을 똑같이 나눠 쓴다.
                Target::Group(_) => LEAST.min(shape.width / dp / 10.5),
                _ if scene.voice() && self.size.height < 660.0 => LEAST_OF_LOW_RING,
                _ => LEAST,
            };
            if wide.min(tall) < least - 1.5 {
                found.push((format!("누르는 곳이 작음: {}", kind(node)), format!("{wide:.0}x{tall:.0} dp")));
            }
        }
        found
    }
}

/// 나눈 판의 양쪽에 있는 것은 하나로 본다.
fn single(target: Target) -> Target {
    match target {
        Target::MicLeft => Target::Mic,
        Target::DoneLeft => Target::Done,
        target => target,
    }
}

/// 어긋난 것마다 처음 나온 경우.
#[derive(Default)]
struct Found(BTreeMap<String, String>);

impl Found {
    fn add(&mut self, faults: Vec<(String, String)>, case: &str) {
        for (what, how) in faults {
            self.0.entry(what).or_insert_with(|| format!("{how} [{case}]"));
        }
    }

    #[track_caller]
    fn check(&self) {
        assert!(self.0.is_empty(), "{:#?}", self.0);
    }
}

fn sizes() -> Vec<Size> {
    // 앱을 나눈 창에서 써도 키보드는 화면 전체에 놓이므로, 좁으면서 낮은 것은 없다.
    let real = |size: &Size| size.width.max(size.height) >= 560.0;
    SIZES.into_iter().chain((0..60).map(random)).filter(real).collect()
}

/// 판의 이름, 음성 판인지 여부, 고리를 띄우는지 여부.
const BOARDS: [(&str, bool, bool); 3] = [("자판", false, true), ("띄운 고리", true, true), ("내린 고리", true, false)];

#[test]
fn every_state_fits_any_screen() {
    let mut found = Found::default();
    for (i, size) in sizes().into_iter().enumerate() {
        for (board, voice, floats) in BOARDS {
            for (state, act) in std::iter::once(("그대로", (|_, _| {}) as fn(&mut Scene, u64))).chain(EVENTS) {
                let case = Case::new(size, dice((i, board, state)));
                let locale = if dice((i, state)) % 2 == 0 { Locale::Korean } else { Locale::English };
                within(locale, || {
                    let (mut scene, mut now) = (case.scene(voice, floats), 1_000);
                    case.wait(&mut scene, &mut now, 900);
                    act(&mut scene, now);
                    let seen = case.wait(&mut scene, &mut now, 1_200);
                    let faults = case.faults(&scene, &seen, now);
                    let faults =
                        faults.into_iter().map(|(what, how)| (format!("{board} | {state} | {what}"), how)).collect();
                    found.add(faults, &format!("{case:?} {locale:?}"));
                });
            }
        }
    }
    found.check();
}

/// 여러 상태를 겹친다. 사용자가 쓰는 동안에는 한 가지만 있는 때가 드물다.
#[test]
fn states_on_top_of_each_other_fit_any_screen() {
    let mut found = Found::default();
    for round in 0..3_000_u64 {
        let all = sizes();
        let size = all[(dice((round, "화면")) % all.len() as u64) as usize];
        let (board, voice, floats) = BOARDS[(dice((round, "판")) % 3) as usize];
        let case = Case::new(size, round);
        let locale = if round % 2 == 0 { Locale::Korean } else { Locale::English };
        within(locale, || {
            let (mut scene, mut now) = (case.scene(voice, floats), 1_000);
            case.wait(&mut scene, &mut now, 900);
            let mut path = Vec::new();
            for step in 0..5 {
                let (event, act) = EVENTS[(dice((round, step)) % EVENTS.len() as u64) as usize];
                path.push(event);
                act(&mut scene, now);
                let seen = case.wait(&mut scene, &mut now, 900);
                found
                    .add(case.faults(&scene, &seen, now), &format!("{board} {} {case:?} {locale:?}", path.join(" > ")));
            }
        });
    }
    found.check();
}

/// 창을 필요한 만큼만 두는 화면에서 고리를 내리면 고리의 위에 자리가 없다. 붙여넣기 알약은 아래의 알릴 글과도 겹치지 않는다.
#[test]
fn the_clip_of_a_lowered_ring_leaves_the_words_below_it_alone() {
    let mut found = Found::default();
    for side in [None, Some(Side::Left), Some(Side::Right)] {
        for font in [1.0, 2.0] {
            let size = Size { name: "펼친 기기", width: 1156.0, height: 1079.0 };
            let case = Case { size, dp: 2.625, font, snug: true, bar: 30.0, side };
            let (mut scene, mut now) = (case.scene(true, false), 1_000);
            scene.set_copied(true);
            scene.set_preview(Some(Preview::Line("관리사무소 앞으로 와 주세요".to_owned())));
            scene.show_rehearing(now);
            let seen = case.wait(&mut scene, &mut now, 2_700);
            let texts = seen.marks.iter().filter(|mark| matches!(mark.what, What::Text(_))).count();
            assert!(texts >= 3, "{case:?}: {texts}");
            found.add(case.faults(&scene, &seen, now), &format!("{case:?}"));
        }
    }
    found.check();
}

/// 끌어다 두지 않은 고리는 앱의 아래 끝에 있고, 거기에서 입력란을 가릴 때만 그 바로 위로 올라간다. 둘레에 글을 둘 자리가 모자라도 옮기지 않는다.
#[test]
fn the_ring_moves_only_for_the_field_itself() {
    let mut ways = [0; 2];
    for (i, size) in sizes().into_iter().enumerate() {
        for side in [None, Some(Side::Left), Some(Side::Right)] {
            let case = Case { side, ..Case::new(size, i as u64) };
            let (shape, dp) = (case.shape(), case.dp);
            let (mut scene, mut now) = (case.scene(true, true), 1_000);
            case.wait(&mut scene, &mut now, 900);
            // 꼭 맞닿는 높이에서는 소수의 끝자리로 갈리므로 3 dp 비켜 잰다.
            for up in (3..size.height as u32).step_by(8) {
                let (top, bottom) = place_editor(&mut scene, up as f32, now);
                case.wait(&mut scene, &mut now, 1_500);
                let (ring, foot) = (scene.fan().area(), scene.height() - shape.insets[2]);
                let most = shape.screen - shape.top - shape.insets[2] - 10.0 * dp - ring.h;
                // 고리의 위쪽은 둥글어 24 dp까지 겹쳐도 가리지 않는다.
                let covers = bottom > foot - ring.h + 12.0 * dp;
                let under = if covers { foot - top + 10.0 * dp } else { 12.0 * dp };
                let under = under.clamp(12.0 * dp, most.max(12.0 * dp));
                let is = foot - ring.y - ring.h;
                assert!((is - under).abs() < 0.5, "{} {} {up} {case:?}", is / dp, under / dp);
                ways[usize::from(covers)] += 1;
            }
        }
    }
    assert!(ways.iter().all(|&count| count > 1_000), "{ways:?}");
}

/// 고리의 둘레에 나오는 알림과 알약은 입력란을 덮지 않는다. 입력란이 어디에 있든, 고리를 어디에 두었든 그렇다.
#[test]
fn what_floats_around_the_ring_stays_off_the_field() {
    const NOTES: [&str; 9] = [
        "알림",
        "긴 알림",
        "누르는 알림",
        "복사한 글 미리 보기",
        "찍은 화면",
        "자동 완성 제안",
        "사전의 단어로 바꾸기",
        "다시 받아쓴 글",
        "쓸 수 없음",
    ];
    let notes = NOTES.map(|name| *EVENTS.iter().find(|(event, _)| *event == name).unwrap());
    let (mut found, mut checked, mut ways, mut full) = (Found::default(), 0, [0; 3], BTreeMap::new());
    for (i, size) in sizes().into_iter().enumerate() {
        for seed in 0..120_u64 {
            let pick = |what: &str, most: u64| dice((i, seed, what)) % most;
            let case = Case::new(size, dice((i, seed)));
            let (note, act) = notes[pick("알림", 9) as usize];
            let (mut scene, mut now) = (case.scene(true, true), 1_000);
            let rise = [0, pick("높이", 1_001) as u16][pick("끌어 둠", 2) as usize];
            scene.set_gestures(Gestures { rise, ..Gestures::default() }, now);
            case.wait(&mut scene, &mut now, 900);
            // 글이 나오지 않는 화면도 함께 움직여 고리의 자리를 견준다.
            let (mut calm, mut then) = (case.scene(true, true), now);
            calm.set_gestures(Gestures { rise, ..Gestures::default() }, then);
            act(&mut scene, now);
            case.wait(&mut scene, &mut now, 900);
            case.wait(&mut calm, &mut then, 900);
            // 나타나 있는 동안 입력란이 움직인다.
            let (top, bottom) = place_editor(&mut scene, pick("입력란", size.height as u64) as f32, now);
            let seen = case.wait(&mut scene, &mut now, 1_500);
            let case_name = format!("{note} {rise} {top:.0}..{bottom:.0} {case:?}");
            found.add(case.faults(&scene, &seen, now), &case_name);
            let ring = scene.fan().area();
            place_editor(&mut calm, pick("입력란", size.height as u64) as f32, then);
            case.wait(&mut calm, &mut then, 1_500);
            assert_eq!(ring.center(), calm.fan().area().center(), "글을 두려고 고리를 옮김: {case_name}");
            let dp = case.dp;
            let foot = scene.height() - case.shape().insets[2];
            let high = scene.height() - case.shape().screen + case.shape().top;
            // 낮은 화면에는 입력란의 위와 아래 어디에도 고리가 들어가지 않는 자리가 있다.
            let low = top - high < ring.h + 22.0 * dp && foot - bottom < ring.h + 22.0 * dp;
            // 글을 두려고 고리를 옮기지는 않는다. 가운데에 있는 고리의 위와 아래가 모두 모자라고 옆도 좁은 자리가 있다.
            let [over, under] = match top < ring.center().1 {
                true => [ring.y - bottom, foot - ring.y - ring.h],
                false => [ring.y - high, top - ring.y - ring.h],
            };
            let wide = (case.shape().width - ring.w) / 2.0 >= 200.0 * dp;
            if low || scene.leans_to() == 0.0 && !wide && over.max(under) < 53.0 * dp {
                *full.entry(format!("{}x{}", size.width, size.height)).or_insert(0) += 1;
                continue;
            }
            checked += 1;
            let over = |rect: Rect| (rect.y + rect.h).min(bottom) - rect.y.max(top);
            let rects = match note {
                "자동 완성 제안" => vec![scene.offer_area(now).unwrap()],
                _ => {
                    // 고리에 있는 것은 뺀다. 둥근 고리는 모서리가 비어 있다.
                    let apart = |rect: &Rect| {
                        let ((x, y), (cx, cy)) = (rect.center(), ring.center());
                        (x - cx).hypot(y - cy) > ring.h / 2.0
                    };
                    seen.marks.iter().filter(|mark| mark.alpha > 0.5).map(|mark| mark.shown).filter(apart).collect()
                }
            };
            assert!(!rects.is_empty(), "{case_name}");
            for rect in rects {
                if scene.leans_to() == 0.0 {
                    let (y, (_, cy)) = (rect.center().1, ring.center());
                    ways[if y < cy - ring.h / 2.0 {
                        0
                    } else if y > cy + ring.h / 2.0 {
                        1
                    } else {
                        2
                    }] += 1;
                }
                if over(rect) > 1.0 {
                    found.add(
                        vec![(format!("입력란을 덮음: {note}"), format!("{:.0} dp", over(rect) / case.dp))],
                        &case_name,
                    );
                }
            }
        }
    }
    found.check();
    println!("{checked} {ways:?} {full:?}");
    assert!(checked > 5_000 && ways.iter().all(|&count| count > 100), "{checked} {ways:?} {full:?}");
}

/// 고리를 화면의 위 끝과 아래 끝, 양옆까지 끌어 본다.
#[test]
fn the_ring_can_be_taken_anywhere_on_any_screen() {
    let mut found = Found::default();
    for (i, size) in sizes().into_iter().enumerate() {
        for seed in 0..4_u64 {
            let case = Case::new(size, dice((i, seed)));
            let (shape, dp) = (case.shape(), case.dp);
            let (mut scene, mut now) = (case.scene(true, true), 1_000);
            case.wait(&mut scene, &mut now, 900);
            // 입력란이 화면의 맨 아래에 있거나 상태 막대의 바로 아래에 있다. 더 내려오면 낮은 화면에서는 고리가 가리지 않으려고 덜 내려간다.
            let low = seed % 2 == 0;
            let foot = scene.height() - shape.insets[2];
            let top = scene.height() - shape.screen + shape.top;
            scene.set_editor(if low { (foot - 56.0 * dp, foot) } else { (top, top + 56.0 * dp) }, None, now);
            case.wait(&mut scene, &mut now, 900);
            for (way, by) in [("위", -3.0), ("아래", 3.0)] {
                let (x, y) = scene.fan().disc().center();
                scene.down(0, x, y, now);
                for step in 1..=12_u8 {
                    scene.drag(0, x, y + by * shape.screen * f32::from(step) / 12.0, now + u64::from(step) * 30);
                }
                now += 800;
                scene.up(0, x, y + by * shape.screen, now);
                scene.take_orders();
                let seen = case.wait(&mut scene, &mut now, 1_500);
                let mut faults = case.faults(&scene, &seen, now);
                let ring = scene.fan().area();
                // 입력란을 가리지 않는 쪽으로는 상태 막대의 바로 아래와 내비게이션 막대의 바로 위까지 간다.
                let gap = match by < 0.0 {
                    true => ring.y - (scene.height() - shape.screen + shape.top),
                    false => foot - ring.y - ring.h,
                };
                if low == (by < 0.0) && !(8.0..=14.0).contains(&(gap / dp)) {
                    faults.push((format!("{way} 끝까지 가지 않음"), format!("{:.0} dp 남음", gap / dp)));
                }
                found.add(faults, &format!("{way}로 끎 {case:?}"));
            }
        }
    }
    found.check();
}

/// 고리를 끌어다 둔 뒤에 돌리거나 접고 편다. 쓸 수 있는 높이에서 차지하는 비율은 그대로이고, 입력란을 가리지 않는 것이 먼저다.
#[test]
fn the_ring_keeps_its_share_of_the_height_when_the_screen_changes() {
    let (all, mut checked) = (sizes(), 0);
    for round in 0..600_u64 {
        let pick = |what: &str| all[(dice((round, what)) % all.len() as u64) as usize];
        let before = Case::new(pick("앞"), round);
        let Size { name, width, height } = pick("뒤");
        // 절반은 같은 화면을 돌린다.
        let to = if round % 2 == 0 {
            Size { name: "돌림", width: before.size.height, height: before.size.width }
        } else {
            Size { name, width, height }
        };
        let after = Case { side: before.side, font: before.font, dp: before.dp, ..Case::new(to, round + 1) };
        let (mut scene, mut now) = (before.scene(true, true), 1_000);
        // 입력란은 맨 아래에 있다. 끌 수 있는 곳이 가장 넓다.
        let bar = |case: &Case, scene: &mut Scene, tall: f32, now: u64| {
            let foot = scene.height() - case.shape().insets[2];
            scene.set_editor((foot - tall * case.dp, foot), None, now);
        };
        bar(&before, &mut scene, 20.0, now);
        before.wait(&mut scene, &mut now, 900);
        let share = |case: &Case, scene: &Scene| {
            let (ring, shape) = (scene.fan().area(), case.shape());
            let room = shape.screen - shape.top - shape.insets[2] - ring.h - 22.0 * case.dp;
            (scene.height() - shape.insets[2] - 12.0 * case.dp - ring.y - ring.h) / room
        };
        let (x, y) = scene.fan().disc().center();
        let up = before.shape().screen * (dice((round, "높이")) % 100) as f32 / 100.0;
        scene.down(0, x, y, now);
        for step in 1..=12_u8 {
            scene.drag(0, x, y - up * f32::from(step) / 12.0, now + u64::from(step) * 30);
        }
        now += 800;
        scene.up(0, x, y - up, now);
        before.wait(&mut scene, &mut now, 1_500);
        let (put, was) = (scene.keys().gestures().rise, share(&before, &scene));
        after.fit(&mut scene);
        bar(&after, &mut scene, 20.0, now);
        after.wait(&mut scene, &mut now, 1_500);
        let is = share(&after, &scene);
        let ring = scene.fan().area();
        let foot = scene.height() - after.shape().insets[2];
        // 입력란의 바로 위보다 낮아지지는 않는다.
        let held = (foot - 30.0 * after.dp - ring.y - ring.h).abs() < 2.0 * after.dp;
        checked += usize::from(put != 0 && !held);
        assert!(put == 0 || held || (was - is).abs() < 0.01, "{was} {is} {before:?} {after:?}");
        // 입력란이 높아지면 비율보다 그것을 가리지 않는 것이 먼저다.
        bar(&after, &mut scene, 100.0, now);
        after.wait(&mut scene, &mut now, 1_500);
        let ring = scene.fan().area();
        let free = after.shape().screen - after.shape().top - after.shape().insets[2] - ring.h;
        if free > 120.0 * after.dp {
            assert!(ring.y + ring.h <= foot - 99.0 * after.dp, "{before:?} {after:?}");
        }
    }
    assert!(checked > 200, "{checked}");
}

/// 쓰는 도중에 접거나 펴고, 돌리고, 나눈다. 앱이 키보드를 새로 만들지 않고 크기만 바꾸는 때와, 새로 만들어 이어받는 때를 모두 본다.
#[test]
fn a_screen_that_changes_midway_keeps_what_was_going_on() {
    let mut found = Found::default();
    let all = sizes();
    for round in 0..3_000_u64 {
        let pick = |what: &str| all[(dice((round, what)) % all.len() as u64) as usize];
        let (from, to) = (pick("앞"), pick("뒤"));
        let (before, after) = (Case::new(from, round), Case::new(to, round + 1));
        // 같은 기기의 배율과 버튼의 쪽은 그대로다.
        let after = Case { side: before.side, font: before.font, dp: before.dp, ..after };
        let (board, voice, floats) = BOARDS[(dice((round, "판")) % 3) as usize];
        let locale = if round % 2 == 0 { Locale::Korean } else { Locale::English };
        within(locale, || {
            let (mut scene, mut now) = (before.scene(voice, floats), 1_000);
            before.wait(&mut scene, &mut now, 900);
            let mut path = Vec::new();
            for step in 0..2 {
                let (event, act) = EVENTS[(dice((round, step)) % EVENTS.len() as u64) as usize];
                path.push(event);
                act(&mut scene, now);
                // 움직이는 도중에도 바뀐다.
                before.wait(&mut scene, &mut now, [40, 120, 900][(dice((round, step, "쉼")) % 3) as usize]);
            }
            // 고리를 끄는 도중에도 바뀐다.
            if round % 5 == 0 && scene.voice() {
                let (x, y) = scene.fan().disc().center();
                scene.down(0, x, y, now);
                scene.drag(0, x - 60.0 * before.dp, y - 90.0 * before.dp, now + 30);
                path.push("끄는 중");
                now += 60;
            }
            let was = (scene.face().clone(), scene.voice(), scene.toward());
            after.fit(&mut scene);
            let seen = after.wait(&mut scene, &mut now, 1_500);
            let is = (scene.face().clone(), scene.voice(), scene.toward());
            let case = format!("{board} {} | {} -> {after:?} {locale:?}", path.join(" > "), from.name);
            let mut faults = after.faults(&scene, &seen, now);
            if was != is {
                faults.push(("상태가 달라짐".to_owned(), format!("{was:?} -> {is:?}")));
            }
            found.add(faults, &case);
        });
    }
    found.check();
}

/// 키에 적은 글자와 길게 누르는 글자는 키의 밖으로 나가지 않는다. 시스템의 글자를 키워도, 어느 언어와 판에서도 그렇다.
#[test]
fn the_letters_stay_inside_their_keys() {
    let mut count = 0;
    for (i, size) in sizes().into_iter().enumerate() {
        for (split, font) in [false, true].into_iter().flat_map(|split| [0.9, 1.0, 1.3, 2.0].map(|font| (split, font)))
        {
            let case = Case { font, ..Case::new(size, i as u64) };
            for turns in 0..4 {
                let (mut scene, mut now) = (case.scene(false, true), 1_000);
                scene.set_split([split; 2]);
                scene.lay();
                if turns % 2 == 1 {
                    scene.switch_language(now);
                }
                let symbols = |key: &Key| turns > 1 && key.code == Code::Layer(Layer::Symbols);
                let at = scene.keys().board().keys().iter().position(symbols);
                if let Some(at) = at {
                    scene.press(Target::Key(at), now);
                }
                let seen = case.wait(&mut scene, &mut now, 900);
                let keys: Vec<_> = scene.keys().board().keys().iter().map(|key| key.rect).collect();
                let caps: Vec<Rect> = keys.into_iter().map(|rect| scene.cap(rect)).collect();
                for mark in seen.marks.iter().filter(|mark| matches!(mark.what, What::Text(_))) {
                    let (cx, cy) = mark.rect.center();
                    let Some(cap) = caps.iter().find(|cap| cap.contains(cx, cy)) else { continue };
                    // 글자는 글의 줄보다 작다. 낱자 하나는 폭도 글의 폭보다 좁다.
                    let single = matches!(&mark.what, What::Text(text) if text.chars().count() == 1);
                    let side = if single { 0.15 } else { 0.0 };
                    let ink = mark.rect.inset_by(mark.rect.w * side, mark.rect.h * 0.15);
                    let inside = ink.x >= cap.x
                        && ink.x + ink.w <= cap.x + cap.w
                        && ink.y >= cap.y
                        && ink.y + ink.h <= cap.y + cap.h;
                    assert!(inside, "{} {:?} in {cap:?} {split} {turns} {case:?}", name(mark, &scene), mark.rect);
                    count += 1;
                }
            }
        }
    }
    assert!(count > 10_000, "{count}");
}

/// 넓은 자판의 글자는 시스템의 글자를 줄여도 작아지지 않는다. 휴대폰에서는 따라 작아진다.
#[test]
fn smaller_system_letters_do_not_shrink_the_wide_board() {
    for (name, width, height) in [("태블릿", 824.0, 1318.0), ("펼친 화면", 841.0, 673.0), ("휴대폰", 412.0, 915.0)]
    {
        let tall = [0.85, 0.9, 1.0, 1.3].map(|font| {
            let size = Size { name, width, height };
            let case = Case { size, dp: 2.0, font, snug: false, bar: 24.0, side: None };
            let (mut scene, mut now) = (case.scene(false, true), 1_000);
            let seen = case.wait(&mut scene, &mut now, 900);
            ["ㅂ", "!#1"].map(|text| {
                let found = seen.marks.iter().find(|mark| mark.what == What::Text(text.to_owned()));
                found.unwrap_or_else(|| panic!("no {text} on {name}")).rect.h
            })
        });
        assert_eq!(tall[0] == tall[2] && tall[1] == tall[2], name != "휴대폰", "{name} {tall:?}");
        assert!(tall[3][0] > tall[2][0], "{name} {tall:?}");
    }
}

/// Ctrl을 누른 판도 나누든 나누지 않든 어느 화면에서나 들어간다.
#[test]
fn the_control_board_fits_every_large_screen() {
    let control = Code::Layer(Layer::Control);
    let (mut found, mut boards) = (Found::default(), 0);
    for (i, size) in sizes().into_iter().enumerate() {
        for (split, side) in [false, true]
            .into_iter()
            .flat_map(|split| [None, Some(Side::Left), Some(Side::Right)].map(|side| (split, side)))
        {
            let case = Case { side, ..Case::new(size, i as u64) };
            let (mut scene, mut now) = (case.scene(false, true), 1_000);
            scene.set_split([split; 2]);
            scene.lay();
            case.wait(&mut scene, &mut now, 900);
            let Some(at) = scene.keys().board().keys().iter().position(|key| key.code == control) else { continue };
            boards += 1;
            scene.press(Target::Key(at), now);
            let seen = case.wait(&mut scene, &mut now, 900);
            assert_eq!(scene.keys().board().layer, Layer::Control);
            found.add(case.faults(&scene, &seen, now), &format!("{split} {case:?}"));
        }
    }
    assert!(boards > 50, "{boards}");
    found.check();
}

/// 화면의 크기를 설정에서 바꾸면 배율이 딱 떨어지지 않아, 셈한 자리의 끝자리가 어긋난다. 그래도 그리다가 멈추지 않고 줄 안에 있다.
#[test]
fn every_state_is_drawn_at_any_display_size() {
    for (i, (short, long, dpi)) in DEVICES.into_iter().enumerate() {
        for (width, height) in [(short, long), (long, short)] {
            for percent in (85..=145).step_by(3) {
                let dp = density(dpi, percent);
                let size = Size { name: "기기", width: width / dp, height: height / dp };
                for side in [None, Some(Side::Left), Some(Side::Right)] {
                    for (board, voice, floats) in BOARDS {
                        let case = Case { dp, side, ..Case::new(size, dice((i, percent, board))) };
                        let (mut scene, mut now) = (case.scene(voice, floats), 1_000);
                        for (_, act) in EVENTS {
                            act(&mut scene, now);
                            now += 400;
                            scene.nodes(now);
                            scene.draw(&mut Seen::new(width), now);
                        }
                        // 복사한 글의 알약이 남은 자리를 꽉 채운다.
                        scene.set_face(Face::Ready, now);
                        scene.set_copied(true);
                        scene.set_preview(Some(Preview::Hidden));
                        for undoes in [false, true] {
                            scene.set_tidied(undoes, now);
                            let pill = scene.clip_in_row(scene.tail() - scene.reserved());
                            assert!(pill.x >= 0.0 && pill.x + pill.w <= width + 0.5, "{case:?}: {pill:?}");
                            scene.draw(&mut Seen::new(width), now);
                        }
                    }
                }
            }
        }
    }
}

/// 내려온 고리의 아래에는 복사한 글의 알약이 있다. 다시 받아쓰는 중이라는 글을 거기에 겹쳐 적지 않는다.
#[test]
fn a_status_is_not_written_over_the_preview() {
    let listen = |scene: &mut Scene, now| scene.set_face(Face::Listening { since: 0, unheard: None }, now);
    for size in sizes() {
        for (font, rehears) in [(1.0, true), (1.0, false), (2.0, true), (2.0, false)] {
            let snug = size.width.min(size.height) >= 600.0;
            let case = Case { size, dp: 2.625, font, snug, bar: 30.0, side: None };
            let (mut scene, mut now) = (case.scene(true, false), 1_000);
            listen(&mut scene, now);
            case.wait(&mut scene, &mut now, 900);
            scene.set_face(Face::Ready, now);
            case.wait(&mut scene, &mut now, 900);
            scene.set_copied(true);
            scene.set_preview(Some(Preview::Hidden));
            match rehears {
                true => scene.show_rehearing(now),
                false => scene.set_fixed(Some(crate::say::keyboard::rehearing().to_owned()), now),
            }
            let seen = case.wait(&mut scene, &mut now, 3_000);
            assert!(clashes(&seen.marks).is_empty(), "{case:?} {rehears}");
        }
    }
}

/// 접는 기기를 펼친 직후처럼 상태 막대의 높이만 나중에 바로잡혀도, 맨 위에 둔 고리와 창이 그 높이를 따른다.
#[test]
fn the_ring_follows_a_status_bar_that_is_told_late() {
    for (i, size) in sizes().into_iter().enumerate() {
        for (early, late) in [(52.0, 24.0), (24.0, 52.0)] {
            let late = Case { bar: late, ..Case::new(size, i as u64) };
            let early = Case { bar: early, ..late };
            let place = |first: Case| {
                let (mut scene, mut now) = (first.scene(true, true), 1_000);
                scene.set_gestures(Gestures { rise: Gestures::TOP, ..Gestures::default() }, now);
                first.wait(&mut scene, &mut now, 900);
                late.fit(&mut scene);
                let seen = late.wait(&mut scene, &mut now, 1_500);
                assert!(late.faults(&scene, &seen, now).is_empty(), "{late:?}");
                (scene.fan().area().y, scene.height() + scene.headroom())
            };
            assert_eq!(place(early), place(late), "{early:?} {late:?}");
        }
    }
}

#[test]
fn the_keyboard_fits_in_the_height_the_system_gives() {
    // 내비게이션 막대의 자리로 떼는 높이(dp).
    for carved in [0.0, 24.0, 48.0] {
        for (seed, size) in (0..).zip(SIZES.into_iter().chain((0..300).map(random))) {
            let case = Case { snug: false, ..Case::new(size, seed) };
            for voice in [false, true] {
                let mut scene = case.scene(voice, true);
                let shape = case.shape();
                let tall = shape.screen - shape.top - (carved * case.dp).round();
                let used = scene.measure(shape, tall);
                // 낮은 화면에서는 글자 자판만으로도 더 높을 수 있다. 그때는 위를 비우지 않는다.
                let most = tall.max(scene.height());
                // 자리와 높이를 저마다 반올림하므로 1 px는 어긋날 수 있다.
                assert!(used <= most + 1.0, "{case:?} voice={voice} carved={carved}: {used} of {tall}");
            }
        }
    }
}
