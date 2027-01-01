//! 음성 키보드의 부품. 기기와 같은 장면(`Scene`)을 SVG로 그려 디자인을 한눈에 보는 화면에 넣는다.

use std::fmt::Write;

use verbatim_core::{
    habits::Permit,
    ipc::Level,
    keyboard::{
        Face,
        card::Card,
        paint::{Canvas, Type},
        scene::{Enter, Scene, Shape, Target},
    },
    keys::{Code, Cursor, Editor, Layer, Shared},
    record::Source,
    rewrite::Part,
};
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::{document, svg::Svg};

const SHAPE: Shape = Shape { width: 360.0, insets: [0.0, 0.0, 24.0], dp: 1.0, font: 1.0, screen: 780.0, top: 30.0 };

/// 그리는 때(ms). 앞의 움직임이 모두 끝나 있다.
const LATE: u64 = 9000;

/// 고리의 위로 보이는 높이. 알림이 들어간다.
const ABOVE: f32 = 72.0;

/// 부품 하나. 이름, 음성 판에서 여는지, 여는 방법.
type Piece = (&'static str, bool, fn(&mut Scene));

const PIECES: [Piece; 10] = [
    ("말하기 전", true, |_| {}),
    ("듣는 중", true, listen),
    ("정리 중", true, |scene| {
        said(scene);
        scene.set_arranging(true, 0);
        scene.tick(1000);
    }),
    ("말한 뒤", true, said),
    ("고친 글", true, |scene| {
        let text = "내일 네 시에 본관에서 만나요";
        let at = text.find("네 시").expect("the text has it");
        let part = Part { was: "세 시".to_owned(), now: at..at + "네 시".len() };
        said(scene);
        scene.show_card(Some(Card { text: text.to_owned(), parts: vec![part], note: None }), 0);
    }),
    ("알림", true, |scene| scene.notify("수정할 텍스트가 없습니다".to_owned(), LATE - 500)),
    ("키보드", false, |scene| "ㅎㅗㅣ".chars().for_each(|c| press(scene, Code::Char(c)))),
    ("자판에서 듣는 중", false, listen),
    ("기호", false, |scene| press(scene, Code::Layer(Layer::Symbols))),
    ("이모지", false, |scene| scene.press(Target::Emojis, 0)),
];

fn said(scene: &mut Scene) {
    scene.set_undo(true);
    scene.set_copied(true);
    scene.set_fixable(true, false);
}

fn listen(scene: &mut Scene) {
    scene.set_face(Face::Listening { since: 1000, unheard: None }, 1000);
    for i in 0..60 {
        let loud = ((i as f32 * 0.9).sin() * 0.5 + 0.5) * ((i as f32 * 0.23).sin() * 0.5 + 0.5);
        scene.level(Level { db: -56.0 + loud * 42.0, voice: loud > 0.12 }, 1000);
        scene.tick(1060);
        scene.tick(1120);
    }
}

fn press(scene: &mut Scene, code: Code) {
    let at = scene.keys().board().keys().iter().position(|key| key.code == code);
    scene.press(Target::Key(at.expect("the key is on the board")), 0);
}

/// 부품마다 밝은 모드와 어두운 모드의 그림을 나란히 넣는다.
pub fn show(html: &mut String) {
    let sheet: HtmlCanvasElement = document().create_element("canvas").expect("a canvas can be made").unchecked_into();
    let context: CanvasRenderingContext2d =
        sheet.get_context("2d").ok().flatten().expect("Chrome has a 2D canvas").unchecked_into();
    let wide = |text: &str, kind: Type| {
        let weight = if kind.medium { 500 } else { 400 };
        context.set_font(&format!("{weight} {}px system-ui, sans-serif", kind.size));
        context.measure_text(text).map_or(0.0, |metrics| metrics.width() as f32)
    };
    for (name, voice, run) in PIECES {
        let _ = write!(html, "<h3>{name}</h3><div class=shots>");
        for dark in [false, true] {
            let memory = Shared::default();
            let permit = Permit::said_in_app();
            (1..=2).for_each(|id| memory.hear(&permit, Source::App, id, "회의 회의록 회의실"));
            let mut scene = Scene::new(memory);
            scene.resize(SHAPE);
            scene.set_theme(dark);
            scene.set_face(Face::Ready, 0);
            let none = Cursor { start: 0, end: 0, composed: -1 };
            scene.open(Editor::from_editor(0x1, 4), "", none, Enter::Send, voice);
            run(&mut scene);
            // 카드의 높이는 한 번 그린 뒤에 정해진다.
            scene.draw(&mut Svg::new(0, &wide) as &mut dyn Canvas, LATE - 1000);
            // 같은 페이지의 그림끼리 자르는 자리의 이름이 겹치지 않게 한다.
            let mut svg = Svg::new(html.len(), &wide);
            scene.draw(&mut svg, LATE);
            // 고리를 띄우면 뒤에 있는 앱이 보인다.
            let behind = if dark { "#000" } else { "#dfe3ea" };
            let (behind, head) = match scene.footprint(LATE) {
                // 고리와 그 위의 알림까지만 보인다.
                Some([ring, beside, _]) => (behind, (ABOVE - ring.y.min(beside.y)).max(0.0)),
                None => ("none", 0.0),
            };
            let w = SHAPE.width;
            let h = scene.height() + head;
            let _ = write!(
                html,
                r#"<svg role="img" aria-label="{name}" viewBox="0 -{head} {w} {h}"><rect y="-{head}" width="{w}" height="{h}" fill="{behind}"/>{}</svg>"#,
                svg.text
            );
        }
        html.push_str("</div>");
    }
}
