//! 받아쓴 글의 움직임을 눈으로 본다. 시각마다 그릴 조각을 SVG로 적어, 재생하고 멈출 수 있는 HTML 하나로 만든다.
//!
//! ```text
//! cargo run -p verbatim-core --example flow -- widths.json flow.html
//! cargo run --release -p verbatim-core --example flow -- time
//! ```
//!
//! `widths.json`은 `{"글자": 폭}`이고 폭의 단위는 글자 크기 1000이다. 없으면 어림한 폭을 쓴다. `time`은 1만 자 기록에서 글을 바꾸고
//! 그리는 데 걸리는 시간을 잰다.

use std::{
    collections::HashMap,
    env,
    fmt::Write as _,
    fs,
    time::{Duration, Instant},
};

use verbatim_core::{
    flow::{Align, Block, Part, Piece, Story, Text, View},
    paint::{Bounds, Face, Han, Letter, Letters, Metrics, Ruler, Spot, Style},
    refine::{Rules, refine},
    words::{stem, tokens},
};

const FACE: Face = Face::new(Style::Prose);
const WIDTH: f32 = 320.0;
const EM: f32 = 20.0;
const LINE: f32 = 32.0;

/// 글자마다 폭을 아는 글꼴.
struct Font<F>(F);

impl<F: Fn(u16) -> f32> Ruler for Font<F> {
    fn metrics(&mut self, _: Face) -> Metrics {
        Metrics { em: EM, line: LINE, baseline: LINE - 9.5, fonts: 0 }
    }

    fn widths(&mut self, text: &Letters, _: Face, out: &mut Vec<f32>) {
        out.extend(text.units().iter().map(|&unit| (self.0)(unit)));
    }

    fn block(&mut self, _: &Letters, _: f32, _: Face) -> Bounds {
        Bounds { height: LINE, end: (0.0, 0.0) }
    }

    fn block_letter(&mut self, _: &Letters, _: f32, _: Face, _: (f32, f32)) -> Letter {
        Letter { start: 0, near: 0, hit: false }
    }

    fn block_spots(&mut self, _: &Letters, _: f32, _: Face, _: std::ops::Range<usize>, _: &mut Vec<Spot>) {}
}

/// 화면 한 장면. 시각(ms)과 그때의 문단들.
struct Scene {
    name: &'static str,
    steps: Vec<(u64, Vec<Vec<Part>>)>,
}

fn part(key: i32, text: &str) -> Part {
    Part { key: (key, 0), tokens: tokens(text, &[]), removed: None, pending: false, fresh: true }
}

fn live(key: i32, text: &str) -> Part {
    Part { pending: true, ..part(key, text) }
}

/// 확정되어 다듬은 글.
fn done(key: i32, said: &str, rules: Rules) -> Part {
    let refined = refine(said, &[], Some("ko"), rules);
    let removed = refined.edits.iter().filter(|edit| edit.text.is_empty());
    let removed = removed.flat_map(|edit| tokens(&said[edit.start..edit.end], &[]));
    let removed = removed.map(|token| stem(&token.text).to_owned()).collect();
    Part { removed: Some(removed), ..part(key, &refined.text) }
}

fn scenes() -> Vec<Scene> {
    let first = "음, 다음 주 발표 자료는 목요일까지 목요일까지 초안을 만들게요.";
    let time = "회의는 내일 세 시 아니 네 시에 삼 층에서 하죠.";
    let list = "살 것은 첫째 우유 둘째 달걀 셋째 식빵이에요.";
    let grows = |key: i32, text: &'static str, start: u64, every: u64| {
        let words: Vec<_> = text.trim_end_matches('.').split(' ').collect();
        (1..=words.len())
            .step_by(2)
            .enumerate()
            .map(move |(i, n)| (start + i as u64 * every, vec![vec![live(key, &words[..n].join(" "))]]))
    };
    let segment = Rules::ALL.for_segment();
    let unfolded =
        Part { removed: Some(Vec::new()), ..part(1, "살 것은\n1. 우유\n2. 달걀\n3. 식빵이에요.") };
    let one = |parts: Vec<Part>| vec![parts];
    let said = [
        "어 회의 장소는 3층 회의실이에요.",
        "아니 5층 회의실이에요.",
        "그 자료는 제가 어 준비할게요.",
        "발표는 민지 님이 하고 그 질문은 제가 받을게요.",
    ];
    let whole = |refined: bool| {
        let each = said.iter().enumerate().map(|(i, said)| match (refined, i) {
            (false, _) => part(i as i32 + 1, said),
            // 뒤의 구간이 앞 구간의 말을 고친다.
            (true, 0) => Part {
                removed: Some(["어", "3층", "회의실이에요"].map(str::to_owned).to_vec()),
                ..part(1, "회의 장소는")
            },
            (true, 1) => Part { removed: Some(vec!["아니".to_owned()]), ..part(2, "5층 회의실이에요.") },
            (true, _) => done(i as i32 + 1, said, segment),
        });
        one(each.collect())
    };
    let below = || vec![part(2, "그럼 저녁에 봬요.")];
    let midway = "음, 이번 주에 발표 자료는 목요일까지 만들게요.";
    vec![
        Scene { name: "말하는 동안", steps: grows(1, first, 0, 480).collect() },
        Scene {
            name: "간투어와 되풀이",
            steps: vec![
                (0, one(vec![live(1, first.trim_end_matches('.'))])),
                (900, one(vec![done(1, first, segment)])),
            ],
        },
        Scene {
            name: "고친 말과 표기",
            steps: vec![(0, one(vec![live(1, time.trim_end_matches('.'))])), (900, one(vec![done(1, time, segment)]))],
        },
        Scene { name: "목록", steps: vec![(0, one(vec![part(1, list)])), (900, one(vec![unfolded.clone()]))] },
        Scene {
            name: "움직이는 도중에 바뀜",
            steps: vec![
                (0, one(vec![live(1, "음, 다음 주 발표")])),
                (300, one(vec![live(1, "음, 다음 주에 발표 자료는")])),
                (420, one(vec![live(1, "음, 이번 주에 발표 자료는 목요일")])),
                (560, one(vec![done(1, midway, segment)])),
                (640, one(vec![done(1, midway, segment), live(2, "그리고 회의는")])),
            ],
        },
        Scene { name: "여러 구간이 한꺼번에 바뀜", steps: vec![(0, whole(false)), (900, whole(true))] },
        Scene {
            name: "아래 문단이 밀려남",
            steps: vec![(0, vec![vec![part(1, list)], below()]), (900, vec![vec![unfolded], below()])],
        },
    ]
}

/// 1만 자 기록에서 보통 하는 일의 시간. 되풀이한 값의 가운데 값이다.
fn time() {
    let said = "음, 다음 주 발표 자료는 목요일까지 만들고 그 회의는 내일 네 시에 삼 층에서 할게요. ";
    let segment = Rules::ALL.for_segment();
    let paragraphs = |refined: usize| {
        let parts = |i: usize| (0..4).map(move |j| (i * 4 + j) as i32);
        let one =
            |key: i32| if (key as usize) < refined { done(key, said, segment) } else { part(key, said.trim_end()) };
        (0..50)
            .map(|i| Block {
                text: Text::new(parts(i).map(one).collect()),
                gap: 20.0,
                han: Han::System,
                side: Align::Start(0.0),
            })
            .collect::<Vec<_>>()
    };
    let view = View { top: 0.0, height: 700.0, above: 0.0, below: 0.0, at_end: false };
    let even = || Font(|_| 17.0);
    let middle = |mut run: Box<dyn FnMut() -> Duration>| {
        let mut all: Vec<_> = (0..51).map(|_| run()).collect();
        all.sort();
        all[25]
    };
    let timed = |refined: usize| {
        middle(Box::new(move || {
            let mut story = Story::new();
            story.show(paragraphs(0), &mut even(), FACE, WIDTH, view, Duration::ZERO);
            let new = paragraphs(refined);
            let start = Instant::now();
            story.show(new, &mut even(), FACE, WIDTH, view, Duration::from_secs(9));
            start.elapsed()
        }))
    };
    let letters: usize = paragraphs(0).iter().map(|block| block.text.letters().units().len()).sum();
    let open = middle(Box::new(move || {
        let (new, mut story) = (paragraphs(0), Story::new());
        let start = Instant::now();
        story.show(new, &mut even(), FACE, WIDTH, view, Duration::ZERO);
        start.elapsed()
    }));
    println!("{letters} letters: open {open:?}, change one segment {:?}, change all {:?}", timed(1), timed(200));
    let mut story = Story::new();
    story.show(paragraphs(0), &mut even(), FACE, WIDTH, view, Duration::ZERO);
    story.show(paragraphs(200), &mut even(), FACE, WIDTH, view, Duration::from_secs(9));
    let mut pieces = 0;
    let start = Instant::now();
    for frame in 0..60 {
        story.draw(Duration::from_secs(9) + Duration::from_millis(frame * 10), 0.0, view.height, |_, _| pieces += 1);
    }
    println!("draw while all of the screen moves: {:?} a frame, {} pieces", start.elapsed() / 60, pieces / 60);
}

fn main() {
    let mut arguments = env::args().skip(1).peekable();
    if arguments.peek().is_some_and(|mode| mode == "time") {
        return time();
    }
    let read = |path: String| {
        serde_json::from_str(&fs::read_to_string(path).expect("the file can be read")).expect("a map of widths")
    };
    let known: HashMap<String, f32> = arguments.next().filter(|path| path != "-").map(read).unwrap_or_default();
    let out = arguments.next().unwrap_or_else(|| "flow.html".to_owned());
    let width = |unit: u16| {
        let letter = char::from_u32(u32::from(unit)).unwrap_or(' ');
        let guess = match letter {
            ' ' | '\n' => 0.22,
            c if c.is_ascii() => 0.52,
            _ => 0.9,
        };
        // 받아쓴 글의 자간은 -0.02em이다.
        (known.get(&letter.to_string()).map_or(guess, |width| width / 1000.0) - 0.02) * EM
    };
    let mut font = Font(width);

    let mut scenes_json = Vec::new();
    for Scene { name, steps } in scenes() {
        let mut flow = Story::new();
        let view = View { top: 0.0, height: 600.0, above: 0.0, below: 0.0, at_end: false };
        let end = steps.last().map_or(0, |(at, _)| at + 1200);
        let mut steps = steps.into_iter().peekable();
        let mut frames = Vec::new();
        // 초당 120번 그리는 화면과 같은 간격.
        for frame in 0..=end * 3 / 25 {
            let now = Duration::from_micros(frame * 25_000 / 3);
            while let Some((_, parts)) = steps.next_if(|(at, _)| u128::from(*at) <= now.as_millis()) {
                let blocks = parts
                    .into_iter()
                    .map(|parts| Block { text: Text::new(parts), gap: 20.0, han: Han::System, side: Align::Start(0.0) })
                    .collect();
                flow.show(blocks, &mut font, FACE, WIDTH, view, now);
            }
            let mut svg = String::new();
            flow.draw(now, view.top, view.height, |_, piece| draw(&mut svg, &piece));
            if let Some(caret) = flow.caret(now) {
                // 지금 화면처럼 공백 하나를 두고 그린다.
                let (x, y, r) = (caret.x + 15.0, caret.y + 15.0, 4.5 * caret.scale);
                let _ = write!(
                    svg,
                    "<circle cx='{x:.1}' cy='{y:.1}' r='{r:.2}' fill='#8398ff' opacity='{:.2}'/>",
                    caret.alpha
                );
            }
            frames.push(svg);
        }
        scenes_json.push(serde_json::json!({ "name": name, "frames": frames }));
    }
    let page = include_str!("flow.html")
        .replace("/*SCENES*/", &serde_json::to_string(&scenes_json).expect("strings can be written"));
    fs::write(&out, page).expect("the page can be written");
    println!("wrote {out}");
}

fn draw(svg: &mut String, piece: &Piece) {
    let Piece { letters, range, x, y, width, scale, shown, alpha, ink, strike, .. } = piece;
    if *alpha < 0.004 || *shown < 0.004 {
        return;
    }
    let text = String::from_utf16_lossy(&letters.units()[range.clone()]).replace('&', "&amp;").replace('<', "&lt;");
    // 어두운 모드의 --ink-3과 --ink.
    let mix = |from: f32, to: f32| (from + (to - from) * ink).round() as u8;
    let color = format!("rgb({},{},{})", mix(127.0, 243.0), mix(133.0, 244.0), mix(145.0, 246.0));
    let bottom = y + LINE;
    let _ = write!(
        svg,
        "<g transform='translate({x:.2} {bottom:.2}) scale({scale:.3})' opacity='{alpha:.3}' fill='{color}'>"
    );
    // 접히는 낱말은 찌그러뜨리지 않고 오른쪽부터 자른다.
    let clip = if *shown < 0.999 {
        format!(" style='clip-path:inset(0 {:.1}% 0 0)'", (1.0 - shown) * 100.0)
    } else {
        String::new()
    };
    let _ = write!(svg, "<g{clip}><text y='-9.5' textLength='{width:.2}' xml:space='preserve'>{text}</text>");
    if *strike > 0.0 {
        let _ = write!(svg, "<rect x='-2.4' y='-15' height='1.5' width='{:.2}'/>", (width + 4.8) * strike);
    }
    svg.push_str("</g></g>");
}
