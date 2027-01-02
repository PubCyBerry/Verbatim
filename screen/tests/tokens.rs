//! 색과 길이를 `core/src/tokens.rs`의 것으로만 쓰는지 본다. 어긋나면 그 줄을 알려 준다.
//!
//! - `Color(0x...)`를 직접 적지 않는다.
//! - `dp()`에 수를 바로 적지 않는다. 곱하고 나누는 수는 괜찮다.
//! - `dp()`에 넣는 상수의 값은 토큰이거나 4의 배수다.
//! - 화면의 폭을 정하는 300 이상의 수는 상수로도 적지 않는다.

use std::{fs, path::Path};

/// 이보다 큰 길이는 부품이 아니라 화면의 폭을 정하는 값으로 본다(dp).
const WIDTH: f32 = 300.0;

/// 규칙에서 벗어나도 되는 상수와 까닭. 간격이 아니라 그림의 생김새를 정하는 값만 둔다.
const EXCEPTIONS: [(&str, &str, &str); 7] = [
    ("dock/bar.rs", "RING", "도는 표시의 지름"),
    ("dock/bar.rs", "STEP", "파형에서 막대 하나가 차지하는 폭"),
    ("dock/bar.rs", "THICK", "파형의 막대의 폭"),
    ("widgets/live.rs", "SWITCH", "스위치의 폭과 높이"),
    ("widgets/live.rs", "SWITCH_KNOB", "스위치의 손잡이의 지름"),
    ("widgets/live.rs", "SWITCH_TRAVEL", "스위치의 손잡이가 옮겨 가는 거리. 폭에서 높이를 뺀 값이다"),
    ("widgets/live.rs", "KNOB", "슬라이더의 손잡이의 지름"),
];

/// 음성 키보드에서 수를 바로 적어도 되는 줄과 까닭. 줄에 이 글이 있으면 보지 않는다.
const KEYBOARD: [(&str, &str); 22] = [
    ("self.dp(1.7)", "사선의 옆을 비우는 폭"),
    ("shot", "찍은 화면을 줄인 그림의 비례"),
    ("let (w, h) = (self.dp(", "위와 같음"),
    ("self.dp(120.0)", "넓은 키인지 가르는 폭"),
    ("bulb(bar", "벽에 눌린 버튼의 모서리"),
    ("self.dp(100.0)", "마이크 버튼의 그림이 줄어들기 시작하는 높이"),
    ("self.dp(46.0)", "파형의 가장 큰 높이"),
    ("mix(6.0, 8.0, lit)", "기다리는 점의 지름"),
    ("* self.dp(14.0)", "기다리는 점 사이의 거리"),
    ("self.dp(2.5)", "키와 키 사이의 절반. 삼성 키보드와 같은 자리다"),
    ("self.dp(grow)", "그림자를 내리는 거리"),
    ("if self.low() {", "낮은 화면의 키와 줄의 높이"),
    ("self.dp(480.0)", "낮은 화면인지 가르는 높이"),
    ("self.row() < self.dp(40.0)", "낮은 줄인지 가르는 높이"),
    ("self.shape.insets, self.dp(3.0)", "판의 양옆. 삼성 키보드와 같은 자리다"),
    ("self.dp(52.0), self.dp(S2)", "파형을 담는 알약의 높이"),
    ("let most = self.dp(132.0)", "파형을 담는 알약의 폭"),
    ("swing * self.dp(5.0)", "버튼이 흔들리는 거리"),
    ("self.dp(42.0)", "이모지 하나의 폭"),
    ("self.dp(SPEECH_END) + self.sp(", "가장 긴 언어의 이름이 들어가는 폭"),
    ("self.dp(S10) + self.sp(", "그림과 네 글자의 이름이 들어가는 버튼의 폭"),
    ("self.dp(TEXT + END) + self.sp(", "알약에 글이 두 글자도 들어가지 않는 폭"),
];

/// 글에서 `name(`의 괄호 안의 것과, 그것이 시작하는 자리.
fn calls<'a>(text: &'a str, name: &str) -> Vec<(usize, &'a str)> {
    let starts = text.match_indices(name).filter(|(at, _)| {
        !text[..*at].ends_with(|c: char| c.is_alphanumeric() || c == '_') && !text[..*at].ends_with("fn ")
    });
    let inside = |(at, _): (usize, &str)| {
        let from = at + name.len();
        let mut depth = 1;
        let end = text[from..].find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        })?;
        Some((at, &text[from..from + end]))
    };
    starts.filter_map(inside).collect()
}

/// 식에서 곱하거나 나누지 않은 수.
fn bare_numbers(inside: &str) -> bool {
    let words: Vec<_> = inside.split_whitespace().map(|word| word.trim_matches(['(', ')', ','])).collect();
    words.iter().enumerate().any(|(i, word)| {
        let factor = |i: usize| words.get(i).is_some_and(|word| matches!(*word, "*" | "/"));
        word.starts_with(|c: char| c.is_ascii_digit()) && !factor(i + 1) && (i == 0 || !factor(i - 1))
    })
}

fn wrong(file: &str, text: &str) -> Vec<String> {
    let text = text.split("#[cfg(test)]\nmod tests {").next().unwrap_or(text);
    let line = |at: usize| text[..at].lines().count().max(1);
    let mut found = Vec::new();
    for (at, _) in text.match_indices("Color(0x") {
        found.push(format!("{file}:{} 색을 직접 적음", line(at)));
    }
    let lengths = calls(text, "dp(");
    for (at, inside) in &lengths {
        if bare_numbers(inside) {
            found.push(format!("{file}:{} dp({inside})", line(*at)));
        }
    }
    for (at, _) in text.match_indices("const ") {
        let Some((name, rest)) = text[at + 6..].split_once(": ") else { continue };
        let Some((kind, value)) = rest.split_once(" = ") else { continue };
        let used = lengths
            .iter()
            .any(|(_, inside)| inside.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == name));
        let value = value.split(';').next().unwrap_or_default();
        let numbers = || value.split(['(', ')', ',', ' ']).filter_map(|part| part.parse::<f32>().ok());
        if matches!(kind, "f32" | "(f32, f32)") && numbers().any(|number| number >= WIDTH) {
            found.push(format!("{file}:{} {name} = {value} 화면의 폭은 토큰으로 적음", line(at)));
            continue;
        }
        if !matches!(kind, "f32" | "(f32, f32)") || !used || EXCEPTIONS.iter().any(|e| (e.0, e.1) == (file, name)) {
            continue;
        }
        if numbers().any(|number| number % 4.0 != 0.0) {
            found.push(format!("{file}:{} {name} = {value}", line(at)));
        }
    }
    found
}

fn read(folder: &Path, root: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            read(&path, root, found);
        } else if path.extension().is_some_and(|kind| kind == "rs")
            && path.file_stem().is_some_and(|name| name != "tests")
        {
            let file = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            found.extend(wrong(&file, &fs::read_to_string(&path).unwrap()));
        }
    }
}

#[test]
fn colors_and_lengths_come_from_the_tokens() {
    let screen = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src");
    let mut found = wrong("surface.rs", &fs::read_to_string(core.join("surface.rs")).unwrap());
    read(&screen, &screen, &mut found);
    read(&core.join("surface"), &core, &mut found);
    assert!(found.is_empty(), "토큰이 아닌 값 {}곳\n{}", found.len(), found.join("\n"));
}

/// 음성 키보드에서는 키와 고리의 생김새를 정하는 상수가 많아, 바로 적은 수만 본다. 글자의 크기와 굵기, 그림의 선은 토큰에서만 정한다.
#[test]
fn the_keyboard_uses_the_same_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src/keyboard");
    let mut found = Vec::new();
    for file in ["draw.rs", "scene.rs", "clipping.rs"] {
        let text = fs::read_to_string(root.join(file)).unwrap();
        let text = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
        for (i, line) in text.lines().enumerate() {
            let bare =
                ["dp(", "sp("].iter().any(|name| calls(line, name).iter().any(|(_, inside)| bare_numbers(inside)));
            // 그림을 바로 그리면 선의 굵기를 그 자리에서 정하게 된다.
            let icon = line.contains("canvas.icon(") && !line.contains("size, line, ink");
            if icon || line.contains("Color(0x") || bare && !KEYBOARD.iter().any(|(known, _)| line.contains(known)) {
                found.push(format!("{file}:{} {}", i + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "토큰이 아닌 값 {}곳\n{}", found.len(), found.join("\n"));
    // 쓰지 않는 예외를 남겨 두면 새로 적은 수를 놓친다.
    let all = ["draw.rs", "scene.rs", "clipping.rs"].map(|file| fs::read_to_string(root.join(file)).unwrap()).concat();
    for (known, why) in KEYBOARD {
        assert!(all.contains(known), "쓰지 않는 예외: {known} ({why})");
    }
}

#[test]
fn a_value_that_is_not_a_token_is_found() {
    let found = |text: &str| wrong("a.rs", text).len();
    assert_eq!(found("let a = room.dp(S2) + room.dp(S1 * 2.0) + dp(BAR / 2.0);"), 0);
    assert_eq!(found("let a = room.dp(7.0);"), 1);
    assert_eq!(found("let a = room.dp(S2 + 6.0);"), 1);
    assert_eq!(found("const PAD: f32 = 10.0;\nlet a = room.dp(PAD);"), 1);
    assert_eq!(found("const PAD: f32 = 12.0;\nlet a = room.dp(PAD);"), 0);
    assert_eq!(found("const WIDEST: f32 = 480.0;\nlet a = room.dp(WIDEST);"), 1);
    assert_eq!(found("const WIDE: f32 = 800.0;\nlet a = WIDE * density;"), 1);
    assert_eq!(found("let a = Color(0xff00_0000);"), 1);
}
