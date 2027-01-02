//! 키에 적는 글자와 그림을 칠해지는 자리로 잰다. 정렬, 여백, 선의 굵기가 어느 판과 크기에서도 어긋나지 않는지 본다.

use std::collections::BTreeMap;

use super::{
    Face,
    fit_tests::{advance, ink::inked},
    paint::{Align, Canvas, Color, Icon, Rect, Step, Type},
    scene::{Enter, Scene, Shape, Target},
};
use crate::{
    ipc::Level,
    keys::{Code, Cursor, Editor, Layer, Memory},
    sizes::{SIZES, Size, random},
    tokens::{LETTER, STEM},
};

/// 칠한 것과 칠해진 자리.
#[derive(Debug)]
enum Ink {
    Text(String, Rect, Type),
    /// 그림과 선의 굵기.
    Icon(Icon, Rect, f32),
    Fill(Rect),
}

#[derive(Default)]
struct Inks(Vec<Ink>);

impl Canvas for Inks {
    fn round_rect(&mut self, rect: Rect, _: f32, _: Color) {
        self.0.push(Ink::Fill(rect));
    }

    fn icon(&mut self, icon: Icon, (x, y): (f32, f32), size: f32, line: f32, _: Color) {
        let (ink, scale) = (icon.ink(), size / Icon::BOX);
        let at = |from: f32, center: f32| center + (from - Icon::BOX / 2.0) * scale;
        self.0.push(Ink::Icon(icon, Rect::new(at(ink.x, x), at(ink.y, y), ink.w * scale, ink.h * scale), line));
    }

    fn shape(&mut self, _: &[Step], _: f32, _: Color) {}

    fn picture(&mut self, _: Rect, _: f32, _: f32) {}

    fn text(&mut self, text: &str, (x, y): (f32, f32), align: Align, kind: Type, _: Color) {
        let wide = self.width(text, kind);
        let x = match align {
            Align::Start => x,
            Align::Center => x - wide / 2.0,
            Align::End => x - wide,
        };
        let ink = self.ink(text, kind).shifted(x, y);
        self.0.push(Ink::Text(text.to_owned(), ink, kind));
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        text.chars().map(advance).sum::<f32>() * kind.size
    }

    fn ink(&mut self, text: &str, kind: Type) -> Rect {
        let [x, y, w, h] = inked(text, self.width(text, kind), kind.size);
        Rect::new(x, y, w, h)
    }

    fn clipped(&mut self, _: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        draw(self);
    }
}

const START: Cursor = Cursor { start: 0, end: 0, composed: -1 };
const BOARDS: [&str; 8] = ["한글", "영문", "기호", "둘째 기호", "천지인", "숫자", "Ctrl", "숫자 줄 없음"];

fn board(size: Size, font: f32, split: bool, name: &str) -> (Scene, Inks) {
    let dp = 2.0;
    let mut scene = Scene::new(Memory::default());
    let (width, screen) = (size.width * dp, size.height * dp);
    scene.resize(Shape { width, insets: [0.0; 3], dp, font, screen, top: 48.0 });
    scene.set_split([split; 2]);
    scene.set_number_row(name != "숫자 줄 없음");
    scene.open(Editor::from_editor(if name == "숫자" { 2 } else { 1 }, 4), "", START, Enter::Search, false);
    scene.set_cheonjiin(name == "천지인", 0);
    if name == "영문" {
        scene.switch_language(0);
    }
    let steps: &[Code] = match name {
        "기호" => &[Code::Layer(Layer::Symbols)],
        "둘째 기호" => &[Code::Layer(Layer::Symbols), Code::Layer(Layer::More)],
        "Ctrl" => &[Code::Layer(Layer::Control)],
        _ => &[],
    };
    for code in steps {
        let at = scene.keys().board().keys().iter().position(|key| key.code == *code);
        // 휴대폰에는 Ctrl이 없다.
        at.into_iter().for_each(|at| scene.press(Target::Key(at), 0));
    }
    scene.draw(&mut Inks::default(), 0);
    let mut inks = Inks::default();
    scene.draw(&mut inks, 9000);
    (scene, inks)
}

fn large_sizes() -> impl Iterator<Item = Size> {
    SIZES.into_iter().chain((0..60).map(random)).filter(|size| size.width.min(size.height) >= 600.0)
}

#[test]
fn letters_hints_and_icons_line_up_on_every_board() {
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    let (mut hints, mut icons) = (0, 0);
    for size in SIZES.into_iter().chain((0..60).map(random)) {
        for (split, font) in [false, true].into_iter().flat_map(|split| [0.9, 1.0, 1.3, 2.0].map(|font| (split, font)))
        {
            for name in BOARDS {
                let (mut scene, inks) = board(size, font, split, name);
                let dp = scene.shape.dp;
                let keys: Vec<_> = scene.keys().board().keys().to_vec();
                let mut tell = |what: String, how: String| {
                    found.entry(what).or_insert_with(|| format!("{how} [{name} {split} {font} {size:?}]"));
                };
                let line = scene.key_type(LETTER, false).size * STEM;
                let mut gaps = Vec::new();
                for key in &keys {
                    let cap = scene.cap(key.rect);
                    let (cx, cy) = cap.center();
                    let inside = |ink: &Rect| cap.contains(ink.center().0, ink.center().1);
                    let texts = inks.0.iter().filter_map(|ink| match ink {
                        Ink::Text(text, ink, kind) if inside(ink) => Some((text, ink, kind)),
                        _ => None,
                    });
                    let texts: Vec<_> = texts.collect();
                    for (icon, ink, width) in inks.0.iter().filter_map(|ink| match ink {
                        Ink::Icon(icon, ink, width) if inside(ink) => Some((icon, ink, width)),
                        _ => None,
                    }) {
                        icons += 1;
                        let (x, y) = ink.center();
                        if (x - cx).hypot(y - cy) > 0.5 * dp {
                            tell(
                                format!("가운데에 있지 않은 그림 {icon:?}"),
                                format!("{:.1} {:.1}", (x - cx) / dp, (y - cy) / dp),
                            );
                        }
                        if (width - line).abs() > 0.01 || ink.w > cap.w - 3.0 * dp || ink.h > cap.h - 3.0 * dp {
                            tell(
                                format!("선이나 크기가 다른 그림 {icon:?}"),
                                format!("{} {} {ink:?} {cap:?}", width / dp, line / dp),
                            );
                        }
                    }
                    let Some((text, main, _)) = texts.first() else { continue };
                    if (main.center().0 - cx).abs() > 0.5 * dp && key.code != Code::Space {
                        tell(
                            format!("가로의 가운데에 있지 않은 글자 {text}"),
                            format!("{:.1}", (main.center().0 - cx) / dp),
                        );
                    }
                    if main.x < cap.x
                        || main.x + main.w > cap.x + cap.w
                        || main.y < cap.y
                        || main.y + main.h > cap.y + cap.h
                    {
                        tell(format!("키를 넘는 글자 {text}"), format!("{main:?} {cap:?}"));
                    }
                    let Some((hint, ink, _)) = texts.get(1) else { continue };
                    hints += 1;
                    let (right, top) = ((cap.x + cap.w - ink.x - ink.w) / dp, (ink.y - cap.y) / dp);
                    if right < 3.9 || top < 3.7 {
                        tell(format!("끝에 가까운 첨자 {hint}"), format!("오른쪽 {right:.1} 위 {top:.1}"));
                    }
                    let (beside, below) = ((ink.x - main.x - main.w) / dp, (main.y - ink.y - ink.h) / dp);
                    if beside.max(below) < 0.1 {
                        tell(format!("글자에 닿은 첨자 {text} {hint}"), format!("옆 {beside:.1} 아래 {below:.1}"));
                    }
                    gaps.push((cap.w.round() as i32, right));
                }
                // 폭이 같은 키에서는 오른쪽의 여백이 모두 같다.
                for (wide, gap) in &gaps {
                    let other = gaps.iter().find(|(other, _)| other == wide).expect("itself").1;
                    if (gap - other).abs() > 0.2 {
                        tell("첨자마다 다른 오른쪽의 여백".to_owned(), format!("{gap} {other}"));
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    assert!(hints > 5_000 && icons > 5_000, "{hints} {icons}");
}

/// 듣는 동안의 파형은 가장 넓은 화면에서도 막대의 왼쪽 끝까지 이어진다. 막 듣기 시작했을 때도 그렇다.
#[test]
fn the_wave_reaches_the_far_end_of_any_bar() {
    for size in large_sizes() {
        for (split, heard) in [(false, 1), (false, 300), (true, 1), (true, 300)] {
            let (mut scene, _) = board(size, 1.0, split, "한글");
            scene.set_face(Face::Listening { since: 9000, unheard: None }, 9000);
            for i in 0..heard {
                scene.level(Level { db: -20.0, voice: true }, 9000 + i * 128);
            }
            let now = 9000 + heard * 128 + 2000;
            while let Some(at) = scene.wake().filter(|at| *at <= now) {
                scene.tick(at);
            }
            let mut inks = Inks::default();
            scene.draw(&mut inks, now);
            let (bar, dp) = (scene.bar(now), scene.shape.dp);
            let dots = inks.0.iter().filter_map(|ink| match ink {
                Ink::Fill(rect) if (rect.w - 3.0 * dp).abs() < 0.1 && bar.contains(rect.x, rect.center().1) => {
                    Some(rect.x)
                }
                _ => None,
            });
            let mut dots: Vec<f32> = dots.collect();
            dots.sort_by(f32::total_cmp);
            let (first, last) = (dots[0] - bar.x, bar.x + bar.w - dots[dots.len() - 1]);
            assert!(first < 24.0 * dp && last < 32.0 * dp, "{} {} {size:?} {split} {heard}", first / dp, last / dp);
            assert!(dots.windows(2).all(|pair| pair[1] - pair[0] < 7.0 * dp), "{size:?} {split} {heard}");
        }
    }
}
