//! 문단을 줄로 나눈다. 글자의 폭만 받으므로 Android의 버전과 PC에서 결과가 같다.
//!
//! 한국어와 로마자는 공백에서만 나누고, 일본어와 중국어는 글자 사이에서 나누되 금칙을 지킨다. 태국어처럼 공백 없이 쓰고
//! 사전이 있어야 낱말을 아는 글과, 오른쪽에서 왼쪽으로 쓰는 글은 다루지 않는다.
//!
//! 자리는 모두 UTF-16으로 센다. Android가 폭을 그 단위로 준다.

/// 줄 하나. `end`와 `width`에는 줄 끝의 공백이 들어 있지 않다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub width: f32,
}

/// 줄을 나눌 수 있는 자리.
#[derive(Clone, Copy)]
struct Chance {
    /// 다음 줄이 시작하는 자리와, 문단의 처음부터 그 자리까지의 폭.
    next: (usize, f32),
    /// 공백을 뺀 줄의 끝과, 문단의 처음부터 그 자리까지의 폭.
    end: (usize, f32),
}

/// `text`를 폭이 `limit`을 넘지 않는 줄로 나눈다. `text`에는 줄바꿈 문자가 없어야 한다.
///
/// `widths`는 UTF-16 글자마다의 폭이다. 앞 글자와 한 덩어리인 글자의 폭은 0이다(`Paint.getTextRunAdvances`). 한 줄보다 긴
/// 낱말은 덩어리 사이에서 나누고, 한 덩어리가 `limit`보다 넓으면 그대로 둔다.
pub fn wrap(text: &str, widths: &[f32], limit: f32) -> Vec<Line> {
    let mut lines = Vec::new();
    let (mut at, mut x) = (0, 0.0);
    let (mut start, mut end) = ((0, 0.0), (0, 0.0));
    let mut chance: Option<Chance> = None;
    let mut before = [None; 2];
    for letter in text.chars() {
        let next = at + letter.len_utf16();
        let width: f32 = widths[at..next].iter().sum();
        if can_break(before, letter) {
            chance = Some(Chance { next: (at, x), end });
        }
        if !is_space(letter) {
            // 처음에는 나눌 수 있는 자리에서 나누고, 남은 낱말이 한 줄보다 길면 이 글자의 앞에서 한 번 더 나눈다.
            while x + width - start.1 > limit && at > start.0 {
                let cut = match chance.take() {
                    Some(chance) => chance,
                    None if width > 0.0 && !joins(letter) && before[1] != Some(JOINER) => Chance { next: (at, x), end },
                    None => break,
                };
                lines.push(Line { start: start.0, end: cut.end.0, width: cut.end.1 - start.1 });
                start = cut.next;
            }
            end = (next, x + width);
        }
        (at, x) = (next, x + width);
        before = [before[1], Some(letter)];
    }
    lines.push(Line { start: start.0, end: end.0.max(start.0), width: (end.1 - start.1).max(0.0) });
    lines
}

/// `next`의 앞에서 줄을 나눌 수 있는지 여부. `before`는 그 앞의 두 글자.
fn can_break(before: [Option<char>; 2], next: char) -> bool {
    let [earlier, Some(last)] = before else { return false };
    // 공백은 앞줄의 끝에 붙는다.
    if is_space(next) {
        return false;
    }
    if is_space(last) {
        return true;
    }
    if joins(next) || last == JOINER || never_starts(next) || never_ends(last) {
        return false;
    }
    // 낱말을 잇는 표시의 뒤. 날짜, 음수, 주소의 `//`는 나누지 않는다.
    if matches!(last, '-' | '/') {
        return earlier.is_some_and(char::is_alphabetic) && next.is_alphabetic();
    }
    // 한글에 붙은 한자, 괄호, 그림 문자는 한 낱말이다(前대통령, 「토지」를).
    if is_hangul(last) || is_hangul(next) {
        return false;
    }
    is_wide(last) || is_wide(next)
}

const JOINER: char = '\u{200d}';

/// 줄을 나눌 수 있는 공백. 줄을 나누지 않는 공백(U+00A0, U+202F)은 들어가지 않는다.
fn is_space(letter: char) -> bool {
    matches!(letter, ' ' | '\t' | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200b}' | '\u{205f}' | '\u{3000}')
}

/// 앞 글자와 떨어질 수 없는 글자. 결합 문자, 그림 문자의 피부색과 모양, 국기의 글자.
pub fn joins(letter: char) -> bool {
    matches!(letter,
        '\u{a0}' | '\u{202f}' | '\u{2060}' | '\u{feff}' | JOINER
        | '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}'
        | '\u{302a}'..='\u{302f}' | '\u{3099}'..='\u{309a}' | '\u{fe00}'..='\u{fe0f}' | '\u{fe20}'..='\u{fe2f}'
        | '\u{1f1e6}'..='\u{1f1ff}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}' | '\u{e0100}'..='\u{e01ef}')
}

fn is_hangul(letter: char) -> bool {
    matches!(letter, '가'..='힣' | '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' | '\u{a960}'..='\u{a97f}' | '\u{d7b0}'..='\u{d7ff}')
}

/// 공백 없이 쓰는 글자. 한자, 가나, 전각 기호, 그림 문자.
fn is_wide(letter: char) -> bool {
    matches!(letter,
        '\u{2600}'..='\u{27bf}' | '\u{2e80}'..='\u{2fdf}' | '\u{3001}'..='\u{30ff}' | '\u{3100}'..='\u{312f}'
        | '\u{31a0}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe4f}'
        | '\u{ff01}'..='\u{ff9f}' | '\u{ffe0}'..='\u{ffe6}' | '\u{1f000}'..='\u{1faff}' | '\u{20000}'..='\u{3ffff}')
}

/// 줄의 처음에 올 수 없는 글자. 공백 뒤에서는 올 수 있다.
fn never_starts(letter: char) -> bool {
    "!),.:;?]}%’”…‥›»°‰℃\
     、。，．：；？！）］｝〕〉》」』】〙〗〟・％～〜｡｣､･\
     ー々〻ゝゞヽヾ゛゜ｰﾞﾟ\
     ぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶｧｨｩｪｫｬｭｮｯ"
        .contains(letter)
        || matches!(letter, '\u{31f0}'..='\u{31ff}')
}

/// 줄의 끝에 올 수 없는 글자.
fn never_ends(letter: char) -> bool {
    "([{‘“‹«（［｛〔〈《「『【〘〖〝｢$¥£₩＄￥".contains(letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 한글과 전각 글자의 폭은 2, 나머지는 1로 보고 나눈 줄.
    fn lines(text: &str, limit: f32) -> Vec<String> {
        let mut widths = Vec::new();
        for letter in text.chars() {
            let width = if joins(letter) {
                0.0
            } else if is_hangul(letter) || is_wide(letter) {
                2.0
            } else {
                1.0
            };
            widths.push(width);
            widths.extend((1..letter.len_utf16()).map(|_| 0.0));
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        let lines = wrap(text, &widths, limit);
        for line in &lines {
            let width: f32 = widths[line.start..line.end].iter().sum();
            assert_eq!(line.width, width, "{line:?}");
        }
        lines.iter().map(|line| String::from_utf16(&units[line.start..line.end]).unwrap()).collect()
    }

    /// 나눌 수 있는 자리마다 `|`를 넣은 글.
    fn chances(text: &str) -> String {
        let (mut shown, mut before) = (String::new(), [None; 2]);
        for letter in text.chars() {
            if can_break(before, letter) {
                shown.push('|');
            }
            shown.push(letter);
            before = [before[1], Some(letter)];
        }
        shown
    }

    #[test]
    fn korean_breaks_only_at_spaces() {
        for expected in [
            "오늘 |회의는 |세 |시에 |시작합니다.",
            "매출이 |3.5% |늘었고, |2026-12-23에 |발표합니다.",
            "회의(오전)에서 |정한 |것은 |\"그대로\" |둡니다.",
            "前대통령이 |「토지」를 |읽었다…",
            "좋아요😀 |정말요?",
        ] {
            assert_eq!(chances(&expected.replace('|', "")), expected);
        }
    }

    #[test]
    fn latin_breaks_at_spaces_and_after_joining_marks() {
        for expected in [
            "We're |on-|device, |not |in |the |cloud.",
            "and/|or |24/7 |at |-5 |degrees",
            "https://example.com",
            "10\u{a0}km |away",
        ] {
            assert_eq!(chances(&expected.replace('|', "")), expected);
        }
    }

    #[test]
    fn japanese_and_chinese_break_between_letters_but_keep_their_marks() {
        for expected in [
            "今|日|は、|東|京|で|す。",
            "「は|い」|と|言っ|た。",
            "コー|ヒー|を|ちょっ|と|飲|む",
            "他|说：|“你|好！”|然|后|走|了。",
            "価|格|は|￥500|で|す",
            "Rust|で|書|く",
        ] {
            assert_eq!(chances(&expected.replace('|', "")), expected);
        }
    }

    #[test]
    fn letters_of_one_picture_stay_together() {
        assert_eq!(chances("👍🏽👨‍👩‍👧🇰🇷"), "👍🏽|👨‍👩‍👧🇰🇷");
        assert_eq!(lines("👨‍👩‍👧", 1.0), ["👨‍👩‍👧"]);
    }

    #[test]
    fn a_line_is_filled_up_to_the_limit() {
        assert_eq!(lines("오늘 회의는 세 시에", 11.0), ["오늘 회의는", "세 시에"]);
        assert_eq!(lines("오늘 회의는 세 시에", 10.9), ["오늘", "회의는 세", "시에"]);
        assert_eq!(lines("今日は、東京です。", 6.0), ["今日", "は、東", "京で", "す。"]);
    }

    #[test]
    fn spaces_hang_at_the_end_of_a_line() {
        assert_eq!(lines("가나   다라", 4.0), ["가나", "다라"]);
        assert_eq!(lines("가나   ", 4.0), ["가나"]);
        assert_eq!(lines("", 4.0), [""]);
        assert_eq!(lines("  ", 1.0), [""]);
    }

    #[test]
    fn a_word_longer_than_a_line_is_cut() {
        assert_eq!(lines("가 나다라마바", 5.0), ["가", "나다", "라마", "바"]);
        assert_eq!(lines("e\u{301}e\u{301}e\u{301}", 2.0), ["e\u{301}e\u{301}", "e\u{301}"]);
        assert_eq!(lines("가나", 1.0), ["가", "나"]);
    }
}
