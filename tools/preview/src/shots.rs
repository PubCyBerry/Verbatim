//! 모든 페이지와 창을 색, 글자 크기, 방향마다 그려 한 페이지에 늘어놓는다. `cargo xtask preview --shots`가 이것을 파일로 나눈다.

use std::time::Duration;

use verbatim_core::say;
use verbatim_screen::{
    Calendar, Screen, Time,
    fake::FakeCalendar,
    sample::{App, Case, pages, windows},
};
use wasm_bindgen::JsCast;
use web_sys::{HtmlCanvasElement, HtmlElement, HtmlImageElement};

use crate::{DEVICES, Options, Preview, canvas::Canvas, document};

const TEXTS: [f32; 3] = [1.0, 1.3, 2.0];
/// 움직임이 끝나기를 기다리는 시간과, 그동안 그리는 간격.
const SETTLE: Duration = Duration::from_secs(3);
const STEP: Duration = Duration::from_millis(100);
/// 받아쓰는 페이지를 찍기 전에 말하는 시간. 끝난 구간과 말하고 있는 구간이 함께 나온다.
const SPEAK: Duration = Duration::from_secs(9);

/// `only`에 쉼표로 나눠 적은 이름만 그린다. 비어 있으면 모두 그린다.
pub fn show(only: &str) {
    let body = document().body().expect("the page has a body");
    body.set_inner_html("");
    body.set_class_name("shots");
    let sheet: HtmlCanvasElement = document().create_element("canvas").expect("a canvas can be made").unchecked_into();
    let mut faults = Vec::new();
    let pages = pages(0).map(|(key, ..)| (key.to_owned(), key, ""));
    // 구간과 화자의 창은 기록 위에 열린다. 나머지도 뒤에 글이 있어야 어둡게 한 면이 보인다.
    let windows = windows(0).map(|(key, ..)| (format!("window-{key}"), "record", key));
    let all: Vec<_> = pages.into_iter().chain(windows).collect();
    for device in DEVICES {
        // 전화기가 아닌 크기는 폭에 따라 달라지는 것만 본다.
        let phone = device == DEVICES[0];
        let (colors, texts, last) = match phone {
            true => (&[false, true][..], &TEXTS[..], String::new()),
            false => (&[false][..], &TEXTS[..1], format!("-{}", device.key)),
        };
        for (key, page, over) in &all {
            for wide in [false, true] {
                // 영어는 길이가 다르므로 배치만 본다.
                for (dark, english) in colors.iter().map(|&dark| (dark, false)).chain(phone.then_some((false, true))) {
                    for &text in texts {
                        let options = Options { device, dark, wide, reduced: false, outlines: false, english, text };
                        let (color, turn) = (if dark { "dark" } else { "light" }, if wide { "wide" } else { "tall" });
                        let language = if english { "-en" } else { "" };
                        let name = format!("{key}-{color}-{text:.1}-{turn}{last}{language}");
                        if !only.is_empty() && !only.split(',').any(|one| one == name) {
                            continue;
                        }
                        let found = draw(&sheet, page, over, options);
                        faults.extend(found.into_iter().map(|fault| format!("{name}: {fault}")));
                        put(&body, &sheet, &name);
                    }
                }
            }
        }
    }
    for fault in faults {
        let line = document().create_element("p").expect("a paragraph can be made");
        line.set_class_name("fault");
        line.set_text_content(Some(&fault));
        let _ = body.append_with_node_1(&line);
    }
}

/// 그린 것을 `name`이라는 이름의 그림으로 늘어놓는다.
fn put(body: &HtmlElement, sheet: &HtmlCanvasElement, name: &str) {
    let figure = document().create_element("figure").expect("a figure can be made");
    let image = HtmlImageElement::new().expect("an image can be made");
    image.set_alt(name);
    image.set_src(&sheet.to_data_url().expect("nothing from another site was drawn"));
    let caption = document().create_element("figcaption").expect("a caption can be made");
    caption.set_text_content(Some(name));
    let _ = figure.append_with_node_2(&image, &caption);
    let _ = body.append_with_node_1(&figure);
}

/// `page`와 그 위의 창 `over`를 움직임이 끝난 모습으로 그리고 화면이 어긴 약속을 돌려준다.
pub fn draw(sheet: &HtmlCanvasElement, page: &str, over: &str, options: Options) -> Vec<String> {
    say::choose(options.locale());
    let mut preview = Preview {
        screen: Screen::new(Box::new(FakeCalendar), options.shape(false)),
        canvas: Canvas::new(sheet.clone(), options.device.density),
        app: App::new(Case::Usual, FakeCalendar.now()),
        options,
        typing: false,
        // 브라우저에 다음 프레임을 부탁하지 않는다.
        waiting: true,
        later: Vec::new(),
        fixed: Some(Time::ZERO),
    };
    preview.resize();
    let first = preview.app.start();
    preview.apply(first);
    preview.open(page, over);
    preview.obey();
    let end = if page == "dictation" { SPEAK } else { SETTLE };
    while preview.now() < end {
        preview.fixed = Some(preview.now() + STEP);
        let events = preview.app.tick(preview.date());
        preview.apply(events);
        preview.screen.frame(preview.fixed.expect("it was just set"), &mut preview.canvas);
        preview.canvas.show(preview.screen.colors().canvas, &[]);
        preview.obey();
    }
    preview.canvas.take_faults()
}
