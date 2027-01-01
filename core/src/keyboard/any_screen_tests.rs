//! 음성 키보드의 모든 상태가 어느 크기와 배율의 화면에서도 맞는지 본다.

use std::collections::BTreeMap;

use super::{
    Face,
    paint::Rect,
    scene::{Enter, Node, Scene, Shape, Target},
    sudden_tests::{EVENTS, START, Seen, What, clashes, dice, name},
};
use crate::{
    keys::{Editor, Memory, Side},
    say::{Locale, within},
    sizes::{SIZES, Size, random},
};

/// 누를 수 있는 것의 가장 작은 크기(dp).
const LEAST: f32 = 40.0;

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
            dp: [1.5, 2.0, 2.125, 2.625, 3.0, 3.5, 4.0][pick("배율", 7)],
            font: [1.0, 1.3, 2.0][pick("글자", 3)],
            // 짧은 변이 600 dp 이상인 기기에서만 창을 필요한 만큼만 둔다.
            snug: size.width.min(size.height) >= 600.0 && pick("창", 2) == 1,
            bar: [24.0, 30.0, 40.0, 52.0][pick("막대", 4)],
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
        }
    }

    /// 화면의 크기를 알린다. 시스템이 창에 높이를 내주고 배치하게 하는 차례까지 한다.
    fn fit(&self, scene: &mut Scene) {
        scene.set_snug(self.snug);
        scene.resize(self.shape());
        self.lay(scene);
    }

    fn lay(&self, scene: &mut Scene) {
        let most = (self.shape().screen - self.bar * self.dp).round();
        scene.lay();
        let tall = if self.snug { (scene.height() + scene.headroom()).min(most) } else { most };
        scene.set_room(Some(tall));
    }

    fn scene(&self, voice: bool, floats: bool) -> Scene {
        let mut scene = Scene::new(Memory::default());
        self.fit(&mut scene);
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
                self.lay(scene);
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
        for (a, b) in clashes(&seen.marks) {
            found.push((format!("겹침: {} + {}", name(a, scene), name(b, scene)), String::new()));
        }
        let nodes = scene.nodes(now);
        // 전사하는 동안의 마이크는 읽기만 한다.
        let waits = *scene.face() == Face::Transcribing;
        let plain = |node: &&Node| match node.target {
            Target::Key(_) | Target::Emoji(_) | Target::Card => false,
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
            if wide.min(tall) < LEAST - 1.5 {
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

#[derive(Default)]
struct Found(BTreeMap<String, (usize, BTreeMap<String, usize>, String)>);

impl Found {
    fn add(&mut self, faults: Vec<(String, String)>, size: Size, case: &str) {
        for (what, how) in faults {
            let entry = self.0.entry(what).or_insert_with(|| (0, BTreeMap::new(), format!("{how} [{case}]")));
            entry.0 += 1;
            *entry.1.entry(size.name.to_owned()).or_default() += 1;
        }
    }

    fn tell(&self, name: &str) {
        println!("## {name}: {}가지", self.0.len());
        for (what, (times, sizes, first)) in &self.0 {
            let mut sizes: Vec<_> = sizes.iter().collect();
            sizes.sort_by_key(|(_, times)| std::cmp::Reverse(**times));
            let some: Vec<_> = sizes.iter().take(4).map(|(name, times)| format!("{name} {times}")).collect();
            println!("F {times:5} | {what} | 화면 {}가지: {} | {first}", sizes.len(), some.join(", "));
        }
    }
}

fn sizes() -> Vec<Size> {
    SIZES.into_iter().chain((0..40).map(random)).collect()
}

#[test]
fn every_state_fits_any_screen() {
    let mut found = Found::default();
    for (i, size) in sizes().into_iter().enumerate() {
        for (board, voice, floats) in [("자판", false, true), ("띄운 고리", true, true), ("내린 고리", true, false)]
        {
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
                    found.add(faults, size, &format!("{case:?} {locale:?}"));
                });
            }
        }
    }
    found.tell("한 가지 상태");
}

const BOARDS: [(&str, bool, bool); 3] = [("자판", false, true), ("띄운 고리", true, true), ("내린 고리", true, false)];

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
                found.add(
                    case.faults(&scene, &seen, now),
                    size,
                    &format!("{board} {} {case:?} {locale:?}", path.join(" > ")),
                );
            }
        });
    }
    found.tell("겹친 상태");
}

/// 고리를 화면의 위 끝과 아래 끝, 양옆까지 끌어 본다.
#[test]
fn the_ring_can_be_taken_anywhere_on_any_screen() {
    let (mut found, mut rows) = (Found::default(), Vec::new());
    for (i, size) in sizes().into_iter().enumerate() {
        for seed in 0..4_u64 {
            let case = Case::new(size, dice((i, seed)));
            let (shape, dp) = (case.shape(), case.dp);
            let (mut scene, mut now) = (case.scene(true, true), 1_000);
            case.wait(&mut scene, &mut now, 900);
            // 입력란이 화면의 맨 아래에 있다.
            let foot = scene.height() - shape.insets[2];
            // 입력란이 화면의 맨 아래에 있거나 맨 위에 있다.
            let low = seed % 2 == 0;
            let top = scene.height() - shape.screen + (case.bar + 56.0) * dp;
            scene.set_editor(if low { (foot - 56.0 * dp, foot) } else { (top, top + 56.0 * dp) }, None, now);
            case.wait(&mut scene, &mut now, 900);
            let mut ends = Vec::new();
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
                let ring = scene.fan().area();
                let screen = scene.height() - shape.screen;
                ends.push((
                    (ring.y - screen) / dp,
                    (scene.height() - ring.y - ring.h) / dp,
                    (scene.height() + scene.headroom()) / dp,
                ));
                found.add(case.faults(&scene, &seen, now), size, &format!("{way}로 끎 {case:?}"));
            }
            rows.push((size, case, low, ends));
        }
    }
    for (size, case, editor, ends) in &rows {
        let [(up, _, tall), (_, low, _)] = ends[..] else { unreachable!() };
        println!(
            "R {} {}x{} 입력란이 아래 {editor} 막대 {} 작은 창 {} | 위로 끌면 화면의 위에서 {up:.0} dp | 아래로 끌면 화면의 아래에서 {low:.0} dp | 창 {tall:.0} dp",
            size.name, size.width, size.height, case.bar, case.snug
        );
    }
    found.tell("옮긴 고리");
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
            found.add(faults, to, &case);
        });
    }
    found.tell("도중에 바뀐 화면");
}
