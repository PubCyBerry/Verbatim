//! 글자마다 쓰는 방향. 아랍 문자나 히브리 문자가 있는 글에서 숫자와 로마자는 왼쪽에서 오른쪽으로 쓴다.
//!
//! 유니코드의 양방향 알고리즘(UAX #9)을 따른다. 받아쓴 글에 나오지 않는, 방향을 직접 정하는 제어 문자는 다루지 않는다.
//! 기기와 미리 보는 도구가 모두 이 판단을 쓴다.

use std::ops::Range;

/// 한 방향으로 그리는 조각.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub range: Range<usize>,
    /// 오른쪽에서 왼쪽으로 쓰는지 여부.
    pub backwards: bool,
}

/// 글자마다의 단계. 홀수면 오른쪽에서 왼쪽으로 쓴다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Levels {
    /// 줄바꿈으로 나눈 문단의 끝과 단계. 단계는 처음 나오는 글자의 방향을 따른다.
    bases: Vec<(usize, u8)>,
    each: Vec<u8>,
}

/// 방향을 정하는 데 필요한 글자의 갈래. 이름은 UAX #9의 것이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    L,
    R,
    /// 아랍 문자. 뒤에 오는 숫자가 `AN`이 된다.
    AL,
    EN,
    AN,
    ES,
    CS,
    ET,
    /// 앞 글자에 붙는 부호. UAX #9의 NSM이다.
    Mark,
    /// 공백과 기호. 둘레의 글자를 따른다.
    ON,
}

use Class::*;

/// 오른쪽에서 왼쪽으로 쓰는 글자인지 여부. 히브리 문자부터 아랍 문자의 확장까지와, 그 글자들의 모양을 따로 둔 자리다.
pub fn is_backwards(unit: u16) -> bool {
    matches!(unit, 0x0590..0x0900 | 0xfb1d..0xfe00 | 0xfe70..0xfeff)
}

fn class(letter: char) -> Class {
    match letter {
        '\u{300}'..='\u{36f}'
        | '\u{591}'..='\u{5bd}'
        | '\u{5bf}'
        | '\u{5c1}'..='\u{5c2}'
        | '\u{5c4}'..='\u{5c5}'
        | '\u{5c7}'
        | '\u{610}'..='\u{61a}'
        | '\u{64b}'..='\u{65f}'
        | '\u{670}'
        | '\u{6d6}'..='\u{6dc}'
        | '\u{6df}'..='\u{6e4}'
        | '\u{6e7}'..='\u{6e8}'
        | '\u{6ea}'..='\u{6ed}'
        | '\u{711}'
        | '\u{730}'..='\u{74a}'
        | '\u{7a6}'..='\u{7b0}'
        | '\u{8ca}'..='\u{8e1}'
        | '\u{8e3}'..='\u{8ff}'
        | '\u{200b}'..='\u{200d}'
        | '\u{20d0}'..='\u{20f0}'
        | '\u{fb1e}'
        | '\u{fe00}'..='\u{fe0f}' => Mark,
        '\u{660}'..='\u{669}' | '\u{66b}'..='\u{66c}' | '\u{600}'..='\u{605}' | '\u{6dd}' => AN,
        '0'..='9'
        | '\u{b2}'..='\u{b3}'
        | '\u{b9}'
        | '\u{6f0}'..='\u{6f9}'
        | '\u{2070}'
        | '\u{2074}'..='\u{2079}'
        | '\u{2080}'..='\u{2089}'
        | '\u{2488}'..='\u{249b}'
        | '\u{ff10}'..='\u{ff19}'
        | '\u{1d7ce}'..='\u{1d7ff}'
        | '\u{1f100}'..='\u{1f10a}' => EN,
        '+' | '-' | '\u{2212}' => ES,
        ',' | '.' | '/' | ':' | '\u{a0}' | '\u{60c}' => CS,
        '#' | '$' | '%' | '\u{a2}'..='\u{a5}' | '°' | '±' | '\u{66a}' | '‰' | '\u{20a0}'..='\u{20cf}' => ET,
        '\u{606}'..='\u{607}' | '\u{60e}'..='\u{60f}' | '\u{6de}' | '\u{6e9}' | '\u{fd3e}'..='\u{fd4f}' => ON,
        '\u{590}'..='\u{5ff}' | '\u{7c0}'..='\u{85f}' | '\u{200f}' | '\u{fb1d}'..='\u{fb4f}' => R,
        '\u{600}'..='\u{8ff}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefe}' => AL,
        '\u{200e}' => L,
        // 원 안의 수와 분수. 수를 나타내지만 글자로도 숫자로도 보지 않는다.
        '\u{bc}'..='\u{be}'
        | '\u{c78}'..='\u{c7e}'
        | '\u{17f0}'..='\u{17f9}'
        | '\u{2150}'..='\u{215f}'
        | '\u{2189}'
        | '\u{2460}'..='\u{2487}'
        | '\u{24ea}'..='\u{24ff}'
        | '\u{2776}'..='\u{2793}'
        | '\u{3251}'..='\u{325f}'
        | '\u{32b1}'..='\u{32bf}'
        | '\u{1f10b}'..='\u{1f10c}' => ON,
        letter if letter.is_alphanumeric() => L,
        _ => ON,
    }
}

/// 짝이 되는 닫는 괄호.
fn closing(letter: char) -> Option<char> {
    Some(match letter {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '〈' => '〉',
        '《' => '》',
        '「' => '」',
        '『' => '』',
        '【' => '】',
        _ => return None,
    })
}

impl Levels {
    /// 방향이 바뀌는 글의 단계. 오른쪽에서 왼쪽으로 쓰는 글자가 없으면 `None`이고, 그때는 글자마다 한 번 보는 것이 전부다.
    pub fn new(units: &[u16]) -> Option<Self> {
        if !units.iter().copied().any(is_backwards) {
            return None;
        }
        let letters: Vec<char> =
            char::decode_utf16(units.iter().copied()).map(|letter| letter.unwrap_or('\u{fffd}')).collect();
        let (mut bases, mut each) = (Vec::new(), Vec::with_capacity(units.len()));
        for letters in letters.split_inclusive(|&letter| letter == '\n') {
            let first = letters.iter().map(|&letter| class(letter)).find(|class| matches!(class, L | R | AL));
            let base = u8::from(matches!(first, Some(R | AL)));
            for (letter, level) in letters.iter().zip(levels(letters, base)) {
                each.extend(std::iter::repeat_n(level, letter.len_utf16()));
            }
            bases.push((each.len(), base));
        }
        Some(Self { bases, each })
    }

    /// `at`이 있는 문단의 단계.
    pub fn base(&self, at: usize) -> u8 {
        let index = self.bases.partition_point(|(end, _)| *end <= at).min(self.bases.len() - 1);
        self.bases[index].1
    }

    /// 한 줄에 놓이는 `range`를 왼쪽부터 놓을 조각으로 나눈다.
    pub fn runs(&self, units: &[u16], range: Range<usize>) -> Vec<Run> {
        // 줄 끝의 공백은 문단의 끝 쪽에 둔다.
        let spaces = units[range.clone()].iter().rev().take_while(|&&unit| matches!(unit, 0x20 | 0x0a)).count();
        let (text, base) = (range.end - spaces, self.base(range.start));
        let level = |at: usize| if at < text { self.each[at] } else { base };
        let mut runs: Vec<(Range<usize>, u8)> = Vec::new();
        for at in range {
            match runs.last_mut() {
                Some((run, own)) if *own == level(at) => run.end = at + 1,
                _ => runs.push((at..at + 1, level(at))),
            }
        }
        let most = runs.iter().map(|(_, level)| *level).max().unwrap_or(0);
        for least in (1..=most).rev() {
            for part in runs.chunk_by_mut(|a, b| (a.1 >= least) == (b.1 >= least)) {
                if part[0].1 >= least {
                    part.reverse();
                }
            }
        }
        runs.into_iter().map(|(range, level)| Run { range, backwards: level % 2 == 1 }).collect()
    }
}

fn levels(letters: &[char], base: u8) -> Vec<u8> {
    let own = if base == 1 { R } else { L };
    let mut classes: Vec<Class> = letters.iter().map(|&letter| class(letter)).collect();
    let marks: Vec<bool> = classes.iter().map(|&class| class == Mark).collect();
    // W1. 붙는 부호는 앞 글자를 따른다.
    let mut before = own;
    for class in &mut classes {
        if *class == Mark {
            *class = before;
        }
        before = *class;
    }
    // W2, W3. 아랍 문자 뒤의 숫자.
    let mut strong = own;
    for class in &mut classes {
        match *class {
            L | R | AL => strong = *class,
            EN if strong == AL => *class = AN,
            _ => {}
        }
        if *class == AL {
            *class = R;
        }
    }
    // W4. 수 가운데의 부호 하나.
    for at in 1..classes.len().saturating_sub(1) {
        let (left, right) = (classes[at - 1], classes[at + 1]);
        if left == right && matches!((classes[at], left), (ES | CS, EN) | (CS, AN)) {
            classes[at] = left;
        }
    }
    // W5, W6. 수에 붙은 단위와 나머지 부호.
    let mut at = 0;
    while at < classes.len() {
        let end = at + classes[at..].iter().take_while(|&&class| class == ET).count();
        if end > at {
            let beside = at > 0 && classes[at - 1] == EN || classes.get(end) == Some(&EN);
            classes[at..end].fill(if beside { EN } else { ON });
        }
        at = end.max(at + 1);
    }
    // W7. 왼쪽에서 오른쪽으로 쓰는 글자 뒤의 숫자.
    let mut strong = own;
    for class in &mut classes {
        match *class {
            L | R => strong = *class,
            EN if strong == L => *class = L,
            ES | CS => *class = ON,
            _ => {}
        }
    }
    pair(letters, &marks, &mut classes, own);
    // N1, N2. 공백과 기호는 양쪽의 방향이 같으면 그것을, 다르면 문단의 방향을 따른다.
    let mut at = 0;
    while at < classes.len() {
        let end = at + classes[at..].iter().take_while(|&&class| class == ON).count();
        if end > at {
            let left = at.checked_sub(1).map_or(own, |at| side(classes[at]));
            let right = classes.get(end).map_or(own, |&class| side(class));
            classes[at..end].fill(if left == right { left } else { own });
        }
        at = end.max(at + 1);
    }
    // I1, I2.
    let level = |class: Class| match (base, class) {
        (0, L) => 0,
        (0, R) | (1, R) => 1,
        _ => 2,
    };
    classes.into_iter().map(level).collect()
}

/// 기호의 방향을 정할 때 숫자는 오른쪽에서 왼쪽으로 쓰는 글자로 본다.
fn side(class: Class) -> Class {
    if class == L { L } else { R }
}

/// N0. 짝이 맞는 괄호는 방향이 같다.
fn pair(letters: &[char], marks: &[bool], classes: &mut [Class], own: Class) {
    let mut open: Vec<(char, usize)> = Vec::new();
    let mut pairs = Vec::new();
    for (at, &letter) in letters.iter().enumerate() {
        if classes[at] != ON {
            continue;
        }
        if let Some(close) = closing(letter) {
            open.push((close, at));
        } else if let Some(depth) = open.iter().rposition(|(close, _)| *close == letter) {
            pairs.push((open[depth].1, at));
            open.truncate(depth);
        }
    }
    pairs.sort_unstable();
    for (from, to) in pairs {
        let strong = |class: &Class| (*class != ON).then(|| side(*class));
        let mut within = classes[from + 1..to].iter().filter_map(strong).peekable();
        if within.peek().is_none() {
            continue;
        }
        let new = if within.any(|class| class == own) {
            own
        } else {
            classes[..from].iter().rev().find_map(strong).unwrap_or(own)
        };
        for at in [from, to] {
            classes[at] = new;
            for next in at + 1..classes.len() {
                if !marks[next] {
                    break;
                }
                classes[next] = new;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 왼쪽부터 놓은 조각. 오른쪽에서 왼쪽으로 쓰는 것은 앞에 `<`를 붙인다.
    fn placed(text: &str) -> Vec<String> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let levels = Levels::new(&units).expect("the text has letters written backwards");
        let mark = |run: Run| {
            let text = String::from_utf16(&units[run.range]).unwrap();
            if run.backwards { format!("<{text}") } else { text }
        };
        levels.runs(&units, 0..units.len()).into_iter().map(mark).collect()
    }

    #[test]
    fn only_text_with_letters_written_backwards_has_levels() {
        for text in ["", "오늘 회의는 3시", "今日は", "café 😀", "(a) 12%"] {
            assert_eq!(Levels::new(&text.encode_utf16().collect::<Vec<_>>()), None, "{text}");
        }
    }

    #[test]
    fn numbers_and_latin_letters_keep_their_direction() {
        for (text, expected) in [
            ("العربية", &["<العربية"][..]),
            ("سنبدأ بعد 15 دقيقة", &["< دقيقة", "15", "<سنبدأ بعد "]),
            ("شغل Wi-Fi الآن", &["< الآن", "Wi-Fi", "<شغل "]),
            ("언어: العربية", &["언어: ", "<العربية"]),
            ("שלום 1,234.5", &["1,234.5", "<שלום "]),
            ("مرحبا…", &["<مرحبا…"]),
        ] {
            assert_eq!(placed(text), expected, "{text}");
        }
    }

    #[test]
    fn signs_that_stand_for_numbers_do_not_set_the_direction() {
        for sign in "①⑳⓪❶➓㉑㊿½¼¾⅓↉¹²³⁰⁹₀₉⒈５".chars() {
            let units: Vec<u16> = format!("{sign} مرحبا").encode_utf16().collect();
            assert_eq!(Levels::new(&units).unwrap().base(0), 1, "{sign}");
        }
        // 로마 숫자와, 괄호나 원 안의 한자는 글자다.
        for sign in "Ⅳ㈠㊀".chars() {
            let units: Vec<u16> = format!("{sign} مرحبا").encode_utf16().collect();
            assert_eq!(Levels::new(&units).unwrap().base(0), 0, "{sign}");
        }
        assert_eq!(placed("① مرحبا بكم"), ["<① مرحبا بكم"]);
        assert_eq!(placed("½ كوب"), ["<½ كوب"]);
        assert_eq!(placed("م² واحد"), ["< واحد", "²", "<م"]);
    }

    #[test]
    fn brackets_go_with_what_they_hold() {
        assert_eq!(placed("شغل Android (v15)"), ["Android (v15)", "<شغل "]);
        assert_eq!(placed("العربية (ar)"), ["<)", "ar", "<العربية ("]);
    }

    #[test]
    fn every_paragraph_has_its_own_direction() {
        let units: Vec<u16> = "a مرحبا\nمرحبا a".encode_utf16().collect();
        let levels = Levels::new(&units).unwrap();
        assert_eq!([0, 7, 8, 14, 15].map(|at| levels.base(at)), [0, 0, 1, 1, 1]);
        let run = |range, backwards| Run { range, backwards };
        assert_eq!(levels.runs(&units, 0..7), [run(0..2, false), run(2..7, true)]);
        assert_eq!(levels.runs(&units, 8..15), [run(14..15, false), run(8..14, true)]);
    }

    #[test]
    fn a_line_is_placed_by_itself() {
        let units: Vec<u16> = "شغل Wi-Fi الآن".encode_utf16().collect();
        let levels = Levels::new(&units).unwrap();
        let run = |range, backwards| Run { range, backwards };
        // 줄의 끝에 남은 공백은 왼쪽에 온다.
        assert_eq!(levels.runs(&units, 4..10), [run(9..10, true), run(4..9, false)]);
        assert_eq!(levels.runs(&units, 3..3), []);
    }
}
