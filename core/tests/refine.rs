//! 자동 포맷을 시험 자료로 확인한다. 자료의 형식은 `refine/ko.txt`에 있다.

use verbatim_core::{
    refine::{Piece, Refined, Rules, apply, refine, refine_all},
    speaker::Word,
};

const FILES: [(&str, &str); 6] = [
    ("ko", include_str!("refine/ko.txt")),
    ("en", include_str!("refine/en.txt")),
    ("ko-unseen", include_str!("refine/ko-unseen.txt")),
    ("en-unseen", include_str!("refine/en-unseen.txt")),
    ("review", include_str!("refine/review.txt")),
    ("numbers", include_str!("refine/numbers.txt")),
];

struct Case<'a> {
    line: usize,
    spoken: Vec<&'a str>,
    wanted: String,
    kind: char,
}

fn cases(text: &str) -> Vec<Case<'_>> {
    let mut cases = Vec::new();
    let mut spoken = Vec::new();
    for (line, text) in text.lines().enumerate().filter(|(_, text)| !text.is_empty() && !text.starts_with('#')) {
        let (mark, text) = (text.chars().next().unwrap(), &text[2..]);
        let line = line + 1;
        match mark {
            '<' => spoken.push(text),
            '>' => {
                let wanted = text.replace("\\n", "\n");
                cases.push(Case { line, spoken: std::mem::take(&mut spoken), wanted, kind: '>' });
            }
            _ => cases.push(Case { line, spoken: vec![text], wanted: text.to_owned(), kind: mark }),
        }
    }
    cases
}

/// 화면이 구간을 잇는 방법과 같다.
fn joined(texts: impl IntoIterator<Item = String>) -> String {
    let mut out = String::new();
    for text in texts.into_iter().filter(|text| !text.is_empty()) {
        if !out.is_empty() && !text.starts_with('\n') {
            out.push(' ');
        }
        out += &text;
    }
    out
}

fn refined(spoken: &[&str], language: Option<&str>) -> String {
    let pieces: Vec<Piece> = spoken.iter().map(|&text| Piece { text, words: &[], language }).collect();
    joined(refine_all(&pieces, Rules::ALL).into_iter().map(|r| r.text))
}

#[test]
fn every_case_comes_out_as_written() {
    let mut wrong = Vec::new();
    for (file, text) in FILES {
        let cases = cases(text);
        for case in &cases {
            for language in [Some(if file.starts_with("en") { "en" } else { "ko" }), None] {
                let got = refined(&case.spoken, language);
                if got != case.wanted {
                    wrong.push(format!(
                        "{file}:{} {}\n  said {:?}\n  want {:?}\n  got  {got:?}",
                        case.line, case.kind, case.spoken, case.wanted
                    ));
                    break;
                }
            }
        }
        let count = |kind| cases.iter().filter(|case| case.kind == kind).count();
        println!("{file}: {} fixed, {} kept, {} left to a model", count('>'), count('='), count('~'));
    }
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong.join("\n"));
}

/// 말한 글의 낱말마다 시각을 붙인다. 낱말 하나가 100 ms다.
fn timed(text: &str) -> Vec<Word> {
    let word = |(i, text): (usize, &str)| Word {
        text: text.to_owned(),
        start_ms: i as i64 * 100,
        end_ms: i as i64 * 100 + 100,
    };
    text.split_whitespace().enumerate().map(word).collect()
}

fn check(text: &str, refined: &Refined) {
    assert_eq!(apply(text, &refined.edits), refined.text);
    assert!(refined.edits.windows(2).all(|pair| pair[0].end <= pair[1].start), "{text}: {:?}", refined.edits);
    // 단어 타임스탬프의 단어가 다듬은 글에 차례로 있어야 화자별로 나누고 화면에 보여 줄 수 있다.
    let mut rest = refined.text.as_str();
    for word in &refined.words {
        let at = rest.find(&word.text).unwrap_or_else(|| panic!("{text}: {word:?} is not in {:?}", refined.text));
        rest = &rest[at + word.text.len()..];
    }
    assert!(refined.words.windows(2).all(|pair| pair[0].end_ms <= pair[1].start_ms));
    // 남은 낱말마다 시각이 있어야 한다. 목록의 번호는 말한 것이 아니다.
    let mut at = 0;
    let timed: Vec<_> = refined
        .words
        .iter()
        .map(|word| {
            let start = at + refined.text[at..].find(&word.text).expect("checked above");
            at = start + word.text.len();
            start..at
        })
        .collect();
    for line in refined.text.lines() {
        for (i, word) in line.split_whitespace().enumerate() {
            let start = word.as_ptr() as usize - refined.text.as_ptr() as usize;
            let range = start..start + word.len();
            let order = i == 0 && word.strip_suffix('.').is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
            let has_time = timed.iter().any(|t| t.start < range.end && range.start < t.end);
            let mark = !word.contains(char::is_alphanumeric);
            assert!(has_time || order || mark, "{text}: {word:?} has no time in {refined:?}");
        }
    }
}

#[test]
fn edits_and_word_times_match_the_text() {
    for (_, text) in FILES {
        for case in cases(text) {
            for spoken in case.spoken {
                check(spoken, &refine(spoken, &timed(spoken), None, Rules::ALL));
            }
        }
    }
}

#[test]
fn any_mix_of_words_is_handled() {
    let words: Vec<&str> = FILES
        .iter()
        .flat_map(|(_, text)| cases(text))
        .flat_map(|case| case.spoken)
        .flat_map(str::split_whitespace)
        .collect();
    // 시험마다 같은 순서가 나오는 난수.
    let mut seed = 1u32;
    let mut random = |limit: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % limit
    };
    for _ in 0..5_000 {
        let pieces: Vec<String> = (0..1 + random(3))
            .map(|_| (0..random(14)).map(|_| words[random(words.len())]).collect::<Vec<_>>().join(" "))
            .collect();
        let timed: Vec<Vec<Word>> = pieces.iter().map(|text| timed(text)).collect();
        let input: Vec<Piece> =
            pieces.iter().zip(&timed).map(|(text, words)| Piece { text, words, language: Some("ko") }).collect();
        for (text, refined) in pieces.iter().zip(refine_all(&input, Rules::ALL)) {
            check(text, &refined);
        }
    }
}

/// 나란한 두 수의 뒤만 숫자로 바꾸지 않는다. "두 3개"
#[test]
fn two_numbers_are_never_changed_by_half() {
    const NATIVE: [&str; 10] = ["한", "두", "세", "네", "다섯", "여섯", "일곱", "여덟", "아홉", "열"];
    const SINO: [&str; 9] = ["일", "이", "삼", "사", "오", "육", "칠", "팔", "구"];
    const COUNTED: [&str; 14] =
        ["개", "명", "시", "시간", "번", "마리", "살", "잔", "권", "장", "대", "배", "통", "분기"];
    #[rustfmt::skip]
    const MEASURED: [&str; 24] = [
        "분", "초", "년", "월", "일", "주", "층", "호선", "학년", "분기", "퍼센트", "미터", "킬로", "원", "만 원", "만원", "십 분", "십분",
        "백 명", "천 원", "도", "점", "회", "번",
    ];
    const AROUND: [(&str, &str); 4] =
        [("", " 있어."), ("그건 ", "쯤이야."), ("그건 약 ", "만 돼."), ("그건 ", " 아니 여덟 개야.")];
    let mut wrong = Vec::new();
    for (numbers, units) in [(&NATIVE[..], &COUNTED[..]), (&SINO[..], &MEASURED[..])] {
        for (at, first) in numbers.iter().enumerate() {
            for (next, second) in numbers.iter().enumerate().filter(|(next, _)| *next != at) {
                // 다른 말일 수 있는 것은 바로 다음 수가 이어질 때만 수로 본다. "한 세 시", "네 세 개요", "이 오 분"
                if matches!(*first, "한" | "네" | "이" | "일" | "오") && next != at + 1 {
                    continue;
                }
                let said = units.iter().flat_map(|unit| [format!("{second} {unit}"), format!("{second}{unit}")]);
                for said in said.flat_map(|said| AROUND.map(|(before, after)| format!("{before}{first} {said}{after}")))
                {
                    let got = refine(&said, &[], Some("ko"), Rules::ALL).text;
                    let alone = format!("{first} ");
                    if got.split(&alone).skip(1).any(|rest| rest.starts_with(|c: char| c.is_ascii_digit())) {
                        wrong.push(format!("{said} -> {got}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong.join("\n"));
}

/// 두 수를 이어 한 덩이로 말한 것은 모두 숫자로 적거나 모두 말한 대로 둔다. "두 개에서 3개"
#[test]
fn a_spoken_range_is_changed_whole_or_not_at_all() {
    #[rustfmt::skip]
    const NATIVE: [&str; 14] = [
        "한", "두", "세", "네", "다섯", "여섯", "일곱", "여덟", "아홉", "열", "열두", "열다섯", "스무", "서른",
    ];
    #[rustfmt::skip]
    const SINO: [&str; 16] = [
        "일", "이", "삼", "사", "오", "육", "칠", "팔", "구", "십", "십오", "이십", "이십오", "삼십", "백", "이백",
    ];
    const COUNTED: [&str; 11] = ["개", "명", "시", "시간", "마리", "살", "잔", "권", "장", "대", "배"];
    #[rustfmt::skip]
    const MEASURED: [&str; 16] = [
        "분", "초", "년", "월", "일", "층", "번", "학년", "퍼센트", "미터", "킬로", "개월", "원", "만 원", "점", "회",
    ];
    let mut wrong = Vec::new();
    let mut read = 0;
    for (numbers, units) in [(&NATIVE[..], &COUNTED[..]), (&SINO[..], &MEASURED[..])] {
        for (at, low) in numbers.iter().enumerate() {
            for high in &numbers[at + 1..] {
                for unit in units {
                    let ends = |text: &str| !(text.chars().last().unwrap() as u32 - 0xac00).is_multiple_of(28);
                    let or = |text: &str| if ends(text) { "이나" } else { "나" };
                    for gap in ["", " "] {
                        let high = format!("{high}{gap}{unit}");
                        for said in [
                            format!("{low}{gap}{unit}에서 {high} 정도야."),
                            format!("{low}{gap}{unit}부터 {high}까지야."),
                            format!("{low}{gap}{unit}{} {high}면 돼.", or(unit)),
                            format!("{low}{gap}{unit} 내지 {high}면 돼."),
                            format!("{low}{gap}{unit} 아니면 {high} 줘."),
                            format!("{low}{gap}{unit}, {high} 줘."),
                            format!("{high}, {low}{gap}{unit} 줘."),
                            format!("{low}에서 {high} 정도야."),
                            format!("{low}{} {high}면 돼.", or(low)),
                            format!("{low} 내지 {high}면 돼."),
                        ] {
                            let got = refine(&said, &[], Some("ko"), Rules::ALL).text;
                            let count = got
                                .split_whitespace()
                                .filter(|word| word.starts_with(|c: char| c.is_ascii_digit()))
                                .count();
                            read += usize::from(count == 2);
                            if count == 1 {
                                wrong.push(format!("{said} -> {got}"));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(read > 5000, "only {read} are read");
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong[..wrong.len().min(60)].join("\n"));
}

/// 한 글자씩 띄어 적은 수는 그 수로 읽거나 말한 대로 둔다. "이 십 일 층"이 "20일 층"이 되면 안 된다.
#[test]
fn a_number_spaced_out_is_read_whole_or_not_at_all() {
    const DIGITS: [&str; 10] = ["", "일", "이", "삼", "사", "오", "육", "칠", "팔", "구"];
    let mut wrong = Vec::new();
    let mut read = 0;
    for number in 11..10_000usize {
        let places = [(1000, "천"), (100, "백"), (10, "십"), (1, "")];
        let mut words = Vec::new();
        for (place, name) in places {
            let digit = number / place % 10;
            // 앞의 "일"은 말하지 않는다. "백 이 십"
            if digit > 0 && (digit > 1 || place == 1) {
                words.push(DIGITS[digit]);
            }
            if digit > 0 && place > 1 {
                words.push(name);
            }
        }
        let spaced = words.join(" ");
        for unit in ["층", "명", "번", "년", "퍼센트", "킬로", "개", "대", "분", "회"] {
            // 단위마다 모두 보면 오래 걸린다.
            if number > 200 && number % 11 != unit.len() {
                continue;
            }
            for (before, after) in [("", "이야."), ("그건 ", "으로 해.")] {
                let said = format!("{before}{spaced} {unit}{after}");
                let got = refine(&said, &[], Some("ko"), Rules::ALL).text;
                let digits: String = got.chars().filter(char::is_ascii_digit).collect();
                read += usize::from(!digits.is_empty());
                if !digits.is_empty() && digits != number.to_string() || digits.is_empty() && got != said {
                    wrong.push(format!("{said} -> {got}"));
                }
            }
        }
    }
    assert!(read > 5000, "only {read} are read");
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong[..wrong.len().min(60)].join("\n"));
}

/// `cargo test --release -p verbatim-core --test refine -- --ignored --nocapture`
#[test]
#[ignore = "measures the speed"]
fn speed() {
    for (file, text) in FILES {
        let spoken: Vec<&str> = cases(text).into_iter().flat_map(|case| case.spoken).collect();
        let mut long = String::new();
        while long.chars().count() < 1000 {
            spoken.iter().for_each(|text| long = format!("{long} {text}"));
        }
        let long: String = long.chars().take(1000).collect();
        let words = timed(&long);
        let mut times: Vec<_> = (0..200)
            .map(|_| {
                let started = std::time::Instant::now();
                std::hint::black_box(refine(&long, &words, Some("ko"), Rules::ALL));
                started.elapsed()
            })
            .collect();
        times.sort_unstable();
        println!("{file}: 1,000 characters in {:?} (median), {:?} (slowest)", times[100], times[199]);
    }
}

/// 긴 받아쓰기 전체를 다듬는 시간. 길이가 두 배가 되면 시간도 두 배쯤이어야 한다.
#[test]
#[ignore = "measures the speed"]
fn long_speed() {
    let spoken: Vec<&str> = FILES.iter().flat_map(|(_, text)| cases(text)).flat_map(|case| case.spoken).collect();
    for count in [400, 800, 1600] {
        // 구간 하나는 100자쯤이다.
        let mut sentences = spoken.iter().cycle();
        let texts: Vec<String> = (0..count)
            .map(|_| {
                let mut text = String::new();
                while text.chars().count() < 95 {
                    text = format!("{text} {}", sentences.next().unwrap());
                }
                text
            })
            .collect();
        let words: Vec<Vec<Word>> = texts.iter().map(|text| timed(text)).collect();
        let piece = |(text, words)| Piece { text, words, language: Some("ko") };
        let pieces: Vec<Piece> =
            texts.iter().map(String::as_str).zip(words.iter().map(Vec::as_slice)).map(piece).collect();
        let time = |_| {
            let started = std::time::Instant::now();
            std::hint::black_box(refine_all(&pieces, Rules::ALL));
            started.elapsed()
        };
        let chars: usize = texts.iter().map(|text| text.chars().count()).sum();
        println!("{count} segments, {chars} characters in {:?}", (0..7).map(time).min().unwrap());
    }
}
