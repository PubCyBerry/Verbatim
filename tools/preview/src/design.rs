//! 디자인의 값을 한눈에 보는 화면. 색, 글자, 간격, 부품, 움직임을 코드의 값 그대로 그린다. `target/preview.html#design`으로 연다.
//!
//! 스크립트 없이도 보이는 HTML이라, 그려진 것을 그대로 저장해 휴대폰에서 볼 수 있다.

use std::{fmt::Write, time::Duration};

use verbatim_core::{
    paint::{Color, Colors},
    spring::{
        COME, DIM, FADE_IN, FADE_OUT, GLIDE, INK, LEAVE, LIT, MORPH, PRESSED, PRESSED_WIDE, Place, SLIDE, SNAP, Spring,
        TOUCH,
    },
    tokens::{
        HAIR, ICON_L, ICON_M, ICON_S, REACH, ROUND_L, ROUND_M, ROUND_S, S1, S2, S3, S4, S5, S6, S8, S10, Style,
        TALL_BUTTON, TALL_ROW, TIGHT, Theme,
    },
};
use wasm_bindgen::JsCast;
use web_sys::HtmlCanvasElement;

use crate::{DEVICES, Options, board, document, shots};

const CSS: &str = "
.design { display: block; padding: 24px 20px 64px; background: #fff; max-width: 720px; margin: auto; }
.design h1 { font: 700 28px/36px 'Pretendard Variable', system-ui, sans-serif; letter-spacing: -.03em; margin: 0 0 32px; }
.design h2 { font: 600 17px/24px 'Pretendard Variable', system-ui, sans-serif; margin: 40px 0 12px; }
.design h3 { font: 500 14px/20px 'Pretendard Variable', system-ui, sans-serif; color: #5b606b; margin: 20px 0 8px; }
.design .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(96px, 1fr)); gap: 12px; }
.design .mode { border-radius: 20px; padding: 16px; margin-bottom: 12px; font-size: 12px; line-height: 16px; }
.design .chip { height: 44px; border-radius: 12px; margin-bottom: 4px; box-shadow: inset 0 0 0 1px #80808040; }
.design .row { display: grid; grid-template-columns: 116px 1fr; gap: 12px; align-items: center; min-height: 44px; font-size: 14px; }
.design .row small, .design .note { color: #5b606b; font-size: 12px; }
.design .bar { background: #3556f2; height: 12px; }
.design .box { background: #e8e9ed; width: 88px; height: 64px; }
.design .shots { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; }
.design .shots img { width: 100%; max-width: none; max-height: none; border-radius: 20px; }
.design .shots svg { width: 100%; border-radius: 20px; font-family: 'Pretendard Variable', system-ui, sans-serif; }
.design .rail { position: relative; height: 44px; border-radius: 22px; background: #f6f6f8; }
.design .rail i { position: absolute; left: 6px; top: 6px; width: 32px; height: 32px; border-radius: 16px; background: #111318; animation: 2.4s infinite both; }
@media (prefers-reduced-motion: reduce) { .design .rail i { animation: none; } }
";

fn css(color: Color) -> String {
    let (color, alpha) = (color.0 & 0xff_ffff, color.0 >> 24);
    if alpha == 0xff { format!("#{color:06x}") } else { format!("#{color:06x}{alpha:02x}") }
}

/// 색 하나와 그 이름.
fn chips(html: &mut String, colors: &[(&str, Color)], ink: Color, back: Color, title: &str) {
    let (ink, back) = (css(ink), css(back));
    let _ = write!(html, r#"<div class="mode" style="background:{back};color:{ink}"><p>{title}</p><div class="grid">"#);
    for (name, color) in colors {
        let _ = write!(html, r#"<div><div class="chip" style="background:{0}"></div>{name}<br>{0}</div>"#, css(*color));
    }
    html.push_str("</div></div>");
}

fn app(colors: &Colors) -> Vec<(&'static str, Color)> {
    let Colors { canvas, surface, raised, fill, bubble, line, ink, ink_2, ink_3, on_ink, accent, accent_soft, .. } =
        *colors;
    let Colors { danger, pill, pill_fill, on_pill, on_pill_2, .. } = *colors;
    vec![
        ("canvas", canvas),
        ("surface", surface),
        ("raised", raised),
        ("fill", fill),
        ("bubble", bubble),
        ("line", line),
        ("ink", ink),
        ("ink_2", ink_2),
        ("ink_3", ink_3),
        ("on_ink", on_ink),
        ("accent", accent),
        ("accent_soft", accent_soft),
        ("danger", danger),
        ("pill", pill),
        ("pill_fill", pill_fill),
        ("on_pill", on_pill),
        ("on_pill_2", on_pill_2),
    ]
}

/// 키보드에서 앱과 값이 다른 색. 같은 것은 되풀이하지 않는다.
fn keyboard(theme: &Theme, colors: &Colors) -> Vec<(&'static str, Color)> {
    let known = app(colors);
    let own = [
        ("canvas", theme.canvas),
        ("key", theme.key),
        ("fill", theme.fill),
        ("press", theme.press),
        ("ink_3", theme.ink_3),
        ("pill", theme.pill),
        ("pill_fill", theme.pill_fill),
    ];
    own.into_iter().filter(|color| !known.contains(color)).collect()
}

/// `spring`이 지나는 자리를 CSS의 `linear()`로.
fn easing(spring: Spring) -> String {
    let whole = spring.duration().as_secs_f32();
    let at = |i: usize| spring.at(Place::rest(0.0), 1.0, Duration::from_secs_f32(whole * i as f32 / 40.0)).at;
    let points: Vec<_> = (0..=40).map(|i| format!("{:.4}", at(i))).collect();
    format!("linear({})", points.join(","))
}

/// 오른쪽으로 갔다가 돌아오는 움직임. 2.4초 가운데 앞과 뒤에서 한 번씩 움직이고 나머지는 멈춰 있다.
fn moving(html: &mut String, name: &str, use_: &str, spring: Spring) {
    let (part, ease) = (spring.duration().as_secs_f32() / 2.4 * 100.0, easing(spring));
    let _ = write!(
        html,
        "<style>@keyframes go-{name}{{0%{{left:6px;animation-timing-function:{ease}}}{part:.2}%,50%{{left:calc(100% - 38px)}}\
         50%{{left:calc(100% - 38px);animation-timing-function:{ease}}}{0:.2}%,100%{{left:6px}}}}</style>\
         <div class=row><div>{name}<br><small>{use_}<br>{1} ms</small></div><div class=rail><i style='animation-name:go-{name}'></i></div></div>",
        50.0 + part,
        spring.duration().as_millis(),
    );
}

fn fading(html: &mut String, name: &str, use_: &str, time: Duration) {
    let part = time.as_secs_f32() / 2.4 * 100.0;
    let _ = write!(
        html,
        "<style>@keyframes go-{name}{{0%{{opacity:0}}{part:.2}%,50%{{opacity:1}}{0:.2}%,100%{{opacity:0}}}}</style>\
         <div class=row><div>{name}<br><small>{use_}<br>{1} ms</small></div><div class=rail><i style='animation-name:go-{name}'></i></div></div>",
        50.0 + part,
        time.as_millis(),
    );
}

pub fn show() {
    let mut html = format!("<style>{CSS}</style><h1>디자인</h1><h2>색</h2>");
    for (name, colors) in [("밝은 모드", Colors::LIGHT), ("어두운 모드", Colors::DARK)] {
        chips(&mut html, &app(&colors), colors.ink, colors.canvas, name);
        let speakers: Vec<_> = colors.speakers.iter().flat_map(|tone| [("", tone.back), ("", tone.ink)]).collect();
        chips(&mut html, &speakers, colors.ink, colors.canvas, &format!("화자, {name}"));
    }
    html.push_str("<h3>음성 키보드에서 앱과 다른 색</h3>");
    for (name, theme, colors) in
        [("밝은 모드", Theme::LIGHT, Colors::LIGHT), ("어두운 모드", Theme::DARK, Colors::DARK)]
    {
        chips(&mut html, &keyboard(&theme, &colors), theme.ink, theme.canvas, name);
    }

    html.push_str("<h2>글자</h2>");
    for style in Style::ALL {
        let value = style.value();
        let _ = write!(
            html,
            r#"<div class="row"><div>{style:?}<br><small>{0} / {1}, {2}</small></div><div style="font-size:{0}px;line-height:{1}px;font-weight:{2};letter-spacing:{3}em">말한 대로</div></div>"#,
            value.size, value.line, value.weight, value.spacing
        );
    }

    html.push_str("<h2>간격</h2>");
    let steps = [("HAIR", HAIR), ("TIGHT", TIGHT), ("S1", S1), ("S2", S2), ("S3", S3), ("S4", S4), ("S5", S5)];
    for (name, wide) in steps.into_iter().chain([("S6", S6), ("S8", S8), ("S10", S10)]) {
        let _ = write!(
            html,
            r#"<div class="row" style="min-height:24px"><div>{name} <small>{wide} dp</small></div><div class="bar" style="width:{wide}px"></div></div>"#
        );
    }

    html.push_str("<h2>모서리</h2><div class=grid>");
    for (name, round) in [("ROUND_S", ROUND_S), ("ROUND_M", ROUND_M), ("ROUND_L", ROUND_L)] {
        let _ = write!(
            html,
            r#"<div><div class="box" style="border-radius:{round}px"></div><small>{name}<br>{round} dp</small></div>"#
        );
    }
    html.push_str("</div><h2>크기</h2><div class=grid style='align-items:end'>");
    let sizes = [("ICON_S", ICON_S), ("ICON_M", ICON_M), ("ICON_L", ICON_L), ("REACH", REACH)];
    for (name, size) in sizes.into_iter().chain([("TALL_BUTTON", TALL_BUTTON), ("TALL_ROW", TALL_ROW)]) {
        let _ = write!(
            html,
            r#"<div><div class="box" style="width:{size}px;height:{size}px;border-radius:4px"></div><small>{name}<br>{size} dp</small></div>"#
        );
    }

    html.push_str("</div><h2>부품</h2><h3>앱</h3><div class=shots>");
    let sheet: HtmlCanvasElement = document().create_element("canvas").expect("a canvas can be made").unchecked_into();
    for (page, over) in
        [("home", ""), ("record", ""), ("settings", ""), ("models", ""), ("record", "more"), ("record", "delete-npu")]
    {
        for dark in [false, true] {
            let options = Options {
                device: DEVICES[0],
                dark,
                wide: false,
                reduced: false,
                outlines: false,
                english: false,
                text: 1.0,
            };
            shots::draw(&sheet, page, over, options);
            let image = sheet.to_data_url().expect("nothing from another site was drawn");
            let _ = write!(html, r#"<img alt="{page} {over}" src="{image}">"#);
        }
    }

    html.push_str("</div><h2>음성 키보드의 부품</h2>");
    board::show(&mut html);

    html.push_str("<h2>움직임</h2>");
    for (name, use_, spring) in [
        ("TOUCH", "누를 때", TOUCH),
        ("SNAP", "작은 것이 제자리로", SNAP),
        ("GLIDE", "큰 것이 옮겨 갈 때", GLIDE),
        ("MORPH", "모양이 바뀔 때", MORPH),
        ("SLIDE", "던진 것이 멈출 때", SLIDE),
        ("COME", "고리가 나타날 때", COME),
        ("LEAVE", "고리가 사라질 때", LEAVE),
    ] {
        moving(&mut html, name, use_, spring);
    }
    for (name, use_, time) in [
        ("FADE_IN", "나타날 때", FADE_IN),
        ("FADE_OUT", "사라질 때", FADE_OUT),
        ("LIT", "눌린 줄이 드러날 때", LIT),
        ("DIM", "눌린 줄이 사라질 때", DIM),
        ("INK", "글이 확정될 때", INK),
    ] {
        fading(&mut html, name, use_, time);
    }
    let _ = write!(html, "<p class=note>눌린 크기: 버튼 {PRESSED}배, 화면만 한 줄 {PRESSED_WIDE}배</p>");

    let body = document().body().expect("the page has a body");
    body.set_class_name("design");
    body.set_inner_html(&html);
}
