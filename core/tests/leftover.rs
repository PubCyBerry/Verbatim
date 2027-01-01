//! 글을 `core/src/say/`로 옮긴 파일에 한국어가 다시 적히지 않는지 본다.
//!
//! 파일을 다 옮기면 맡은 묶음의 목록에 넣는다. 규칙은 docs/standards/translation.md에 있다.

use std::{fs, path::Path};

/// 저장소의 파일과, 옮기지 않고 남겨 둔 글. 자판의 글자처럼 화면의 언어와 관계없는 것만 남긴다.
type Done = (&'static str, &'static [&'static str]);

/// 공통 글과 고치기.
const COMMON: &[Done] = &[
    ("core/src/keyboard/caution.rs", &[]),
    ("core/src/keys/lexicon.rs", &[]),
    ("core/src/state.rs", &[]),
    ("core/src/writer.rs", &[]),
    ("core/src/catalog.rs", &["한국어"]),
    ("core/src/download.rs", &[]),
    ("core/src/ending.rs", &[]),
    ("core/src/fmt.rs", &[]),
    ("core/src/phrases.rs", &[]),
    ("core/src/record.rs", &[]),
    ("core/src/screenshot.rs", &[]),
    ("core/src/send.rs", &[]),
    ("core/src/tidy.rs", &[]),
    ("core/src/work.rs", &[]),
];

/// 홈, 모델, 설정.
const SETTINGS: &[Done] = &[
    ("core/src/appearance.rs", &[]),
    ("core/src/keys/gesture.rs", &[]),
    ("screen/src/dock.rs", &[]),
    ("screen/src/pages/autofill.rs", &[]),
    ("screen/src/pages/compare.rs", &[]),
    ("screen/src/pages/gestures.rs", &[]),
    ("screen/src/pages/home.rs", &[]),
    ("screen/src/pages/models.rs", &[]),
    ("screen/src/pages/settings.rs", &[]),
    ("screen/src/pages/typing.rs", &[]),
    ("screen/src/sheet/choices.rs", &[]),
    ("screen/src/sheet/model.rs", &[]),
];

/// 기록, 사전, 창.
const RECORDS: &[Done] = &[
    ("screen/src/data.rs", &[]),
    ("screen/src/pages/dictation.rs", &[]),
    ("screen/src/pages/dictionary.rs", &[]),
    ("screen/src/pages/history.rs", &[]),
    ("screen/src/pages/lessons.rs", &[]),
    ("screen/src/pages/phrases.rs", &[]),
    ("screen/src/pages/record.rs", &[]),
    ("screen/src/pages/sound.rs", &[]),
    ("screen/src/reading.rs", &[]),
    ("screen/src/screen.rs", &[]),
    ("screen/src/sheet.rs", &[]),
    ("screen/src/sheet/again.rs", &[]),
    ("screen/src/sheet/confirm.rs", &[]),
    ("screen/src/sheet/fixing.rs", &[]),
    ("screen/src/sheet/license.rs", &[]),
    ("screen/src/sheet/more.rs", &[]),
    ("screen/src/sheet/name.rs", &[]),
    ("screen/src/sheet/same.rs", &[]),
    ("screen/src/sheet/segment.rs", &[]),
    ("screen/src/sheet/speaker.rs", &[]),
    ("screen/src/toast.rs", &[]),
    ("screen/src/widgets.rs", &[]),
    ("screen/src/widgets/live.rs", &[]),
];

/// 음성 키보드, 알림, 오류. 음성 키보드에 남긴 글은 자판의 글자와, 나타나고 사라지는 것을 가리는 이름이다.
const KEYBOARD: &[Done] = &[
    ("app/src/controller/again.rs", &[]),
    ("app/src/controller/compare.rs", &[]),
    ("app/src/controller/dividing.rs", &[]),
    ("app/src/controller/engine.rs", &[]),
    ("app/src/controller/import.rs", &[]),
    ("app/src/controller/picked.rs", &[]),
    ("engine/src/asr.rs", &[]),
    ("engine/src/check.rs", &[]),
    ("app/src/controller/mod.rs", &["Android의 음성 키보드만 부른다"]),
    ("app/src/controller/playing.rs", &[]),
    ("app/src/controller/recording.rs", &[]),
    ("app/src/controller/rehear.rs", &[]),
    ("app/src/controller/sending.rs", &[]),
    ("app/src/controller/session.rs", &[]),
    ("app/src/controller/taping.rs", &[]),
    ("app/src/controller/transfers.rs", &[]),
    ("app/src/sound.rs", &[]),
    ("app/src/platform/android.rs", &[]),
    ("app/src/platform/desktop.rs", &[]),
    ("app/src/platform/android/autofill.rs", &[]),
    ("app/src/platform/android/picking.rs", &[]),
    ("app/src/platform/android/screenshots.rs", &[]),
    ("app/src/platform/android/service.rs", &[]),
    ("app/src/platform/android/screen/selection.rs", &[]),
    ("core/src/bubble.rs", &[]),
    ("app/src/platform/windows.rs", &["Windows 시작 시 자동 실행", "자동 실행 설정을 변경하지 못했습니다"]),
    ("core/src/keyboard.rs", &[]),
    ("core/src/keyboard/asking.rs", &[]),
    ("core/src/keyboard/card.rs", &[]),
    ("core/src/keyboard/clipping.rs", &["고리", "위의 줄"]),
    (
        "core/src/keyboard/draw.rs",
        &[
            "한",
            "가",
            "한/영",
            "한국어",
            "왼쪽",
            "오른쪽",
            "끝 {text}",
            "옆",
            "판",
            "키보드",
            "이모지",
            "지시",
            "수정할 텍스트",
            "고리",
            "고리의 옆",
            "고리의 그림",
            "고리의 글",
            "위의 줄",
            "어두움",
            "밝음",
            "줄의 오른쪽",
            "줄의 왼쪽",
        ],
    ),
    (
        "core/src/keyboard/fixing.rs",
        &["다시 받아쓰기({label})", "부호", "마침표", "온점", "쉼표", "반점", "물음표", "느낌표", "말줄임"],
    ),
    ("core/src/keyboard/left_out.rs", &[]),
    ("core/src/keyboard/scene.rs", &["아래", "오른쪽", "왼쪽", "위"]),
    ("core/src/keys/emoji.rs", &[]),
    ("app/src/platform/android/keyboard.rs", &[]),
    ("app/src/platform/android/keyboard/revive.rs", &[]),
    ("app/src/platform/android/keyboard/view.rs", &[]),
];

#[test]
fn moved_files_hold_no_korean() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut left = Vec::new();
    for (path, kept) in [COMMON, SETTINGS, RECORDS, KEYBOARD].concat() {
        let source = fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        let korean = strings(&source).into_iter().filter(|(_, text)| text.chars().any(is_hangul));
        left.extend(
            korean.filter(|(_, text)| !kept.contains(text)).map(|(line, text)| format!("{path}:{line}: {text}")),
        );
    }
    assert!(left.is_empty(), "core/src/say/로 옮기지 않은 글\n{}", left.join("\n"));
}

fn is_hangul(letter: char) -> bool {
    matches!(letter, '가'..='힣' | '\u{3131}'..='\u{318e}')
}

/// 시험이 아닌 코드의 문자열과 그 줄 번호. 주석과 글자 하나(`'가'`)는 뺀다.
///
/// 시험은 파일의 끝에 있는 것으로 보고, `#[cfg(test)]`가 붙은 `mod`의 앞까지만 읽는다. 다른 파일을 가리키는 `mod 이름;`은 지나간다.
fn strings(source: &str) -> Vec<(usize, &str)> {
    let tests = source.match_indices("#[cfg(test)]").map(|(at, _)| at);
    let is_module = |at: &usize| {
        let line = source[*at..].lines().nth(1).unwrap_or_default();
        line.contains('{') && line.split_whitespace().any(|word| word == "mod")
    };
    let code = &source[..tests.into_iter().find(is_module).unwrap_or(source.len())];
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(letter) = code[at..].chars().next() {
        let rest = &code[at..];
        let length = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if let Some((open, close)) = quotes(code, at) {
            let text = &rest[open..];
            let end = if open == 1 { closing(text) } else { text.find(&close) }.unwrap_or(text.len());
            found.push((code[..at].matches('\n').count() + 1, &text[..end]));
            (open + end + close.len()).min(rest.len())
        } else if letter == '\'' {
            character(rest)
        } else {
            letter.len_utf8()
        };
        at += length;
    }
    found
}

/// `at`에서 문자열이 시작하면 여는 표시의 길이와 닫는 표시.
fn quotes(code: &str, at: usize) -> Option<(usize, String)> {
    let rest = &code[at..];
    if rest.starts_with('"') {
        return Some((1, "\"".to_owned()));
    }
    // `for"`처럼 이름의 끝에 있는 r은 아니다.
    let named = code[..at].chars().next_back().is_some_and(|before| before.is_alphanumeric() && before != 'b');
    let raw = rest.strip_prefix('r').filter(|_| !named)?;
    let hashes = raw.len() - raw.trim_start_matches('#').len();
    raw[hashes..].starts_with('"').then(|| (hashes + 2, format!("\"{}", "#".repeat(hashes))))
}

/// `\"`가 아닌 따옴표의 자리.
fn closing(text: &str) -> Option<usize> {
    let mut escaped = false;
    text.char_indices().find_map(|(at, letter)| {
        let ends = letter == '"' && !escaped;
        escaped = letter == '\\' && !escaped;
        ends.then_some(at)
    })
}

/// `'"'` 같은 글자의 길이. lifetime이면 따옴표만 센다.
fn character(rest: &str) -> usize {
    let mut letters = rest.char_indices().skip(1);
    match letters.next() {
        Some((_, '\\')) => rest[3..].find('\'').map_or(1, |end| end + 4),
        Some(_) => letters.next().filter(|(_, end)| *end == '\'').map_or(1, |(at, _)| at + 1),
        None => 1,
    }
}

#[test]
fn only_strings_outside_comments_and_tests_are_read() {
    let source = r##"// "주석"
/// "설명"
fn f<'a>(x: &'a str) -> char {
    let quote = ('"', '\'', '\\', '가');
    say("홈", r#"그는 "네"라고"#, "a\"나\"", for_r"다");
    '"'
}
#[cfg(test)]
use x;
#[cfg(test)]
mod early;
const A: &str = "라";
#[cfg(test)]
pub(super) mod tests { const B: &str = "시험"; }
"##;
    let found = strings(source);
    assert_eq!(found, [(5, "홈"), (5, "그는 \"네\"라고"), (5, "a\\\"나\\\""), (5, "다"), (12, "라")]);
}
