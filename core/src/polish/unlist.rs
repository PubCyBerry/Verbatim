//! 목록으로 나눌 만큼 많지 않은 답을 문장으로 되돌린다.
//!
//! 둘을 나누면 "꺼내 놓고"가 "꺼내 놓기"가 되거나 동사가 떨어져 나가, 보내려던 글이 메모가 된다. 항목의 말끝은 바뀌어 있어 이어 붙여도 문장이 되지
//! 않으므로, 말한 글에서 모델이 뺀 군말만 뺀다.

use std::collections::HashSet;

use super::facts::{goes_on, is_request, is_said_in_vain, item};

/// 목록으로 나누는 가장 적은 항목의 수
const FEWEST: usize = 3;

/// `text`가 목록이지만 나눌 만큼 항목이 많지 않은지 여부.
///
/// "1번 청소, 2번 빨래"처럼 번호를 말했으면 둘이어도 나눈다.
pub fn is_short_list(said: &str, text: &str) -> bool {
    (1..FEWEST).contains(&items(text)) && items(said) == 0 && !counts_aloud(said, text)
}

/// 한 항목에 말한 글의 두 문장이 섞였는지 여부. `answer`는 모델이 적은 글이다.
///
/// "수건 보내 주세요. 거기 마당에 풀장이 있더라고요."에서 빠진 말을 되살리다가 "수건 거기 마당에 풀장이 있더라고요"가 한 항목이 되는 때가 있다.
pub fn straddles(said: &str, answer: &str, text: &str) -> bool {
    let wrote: HashSet<String> = answer.lines().filter_map(item).map(letters).collect();
    let words: Vec<&str> = said.split_whitespace().collect();
    let place = |word: &str| {
        let mut found = (0..words.len()).filter(|&at| letters(words[at]) == letters(word));
        found.next().filter(|_| found.next().is_none())
    };
    text.lines().filter_map(item).filter(|line| !wrote.contains(&letters(line))).any(|line| {
        let line: Vec<&str> = line.split_whitespace().collect();
        line.windows(2).any(|two| {
            let (Some(from), Some(to)) = (place(two[0]), place(two[1])) else { return false };
            from + 1 < to && words[from + 1..to].iter().any(|word| word.ends_with(['.', '?', '!']))
        })
    })
}

/// 할 일이 목록의 제목이 되었는지 여부. "달걀 걷어서 닦고:"
///
/// "버그가 3개 있는데:"는 운을 떼는 말이라 제목으로 알맞고, "재고"와 "광고"는 이름이다.
pub fn is_led_by_task(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    lines.windows(2).any(|two| {
        let title = two[0].trim_end().strip_suffix(':').filter(|_| item(two[0]).is_none() && item(two[1]).is_some());
        title.and_then(|title| title.split_whitespace().next_back()).is_some_and(goes_on)
    })
}

/// 목록으로 나눈 `answer`를 문장으로 되돌린 글. 말한 글에서 모델이 뺀 군말만 빼고, 부호 없이 이어 말한 두 부탁의 사이에는 마침표를 찍는다.
pub fn unlist(said: &str, answer: &str) -> String {
    /// 모델이 말끝을 바꾸거나 더 적은 낱말을 건너뛰는 수
    const SKIPS: usize = 6;
    let kept: Vec<(String, bool)> = answer
        .lines()
        .flat_map(|line| item(line).unwrap_or(line).split_whitespace().enumerate())
        .map(|(at, word)| (letters(word), at == 0))
        .collect();
    let mut from = 0;
    let mut parted = false;
    let mut out: Vec<String> = Vec::new();
    for word in said.split_whitespace() {
        let found = kept[from..].iter().take(SKIPS).position(|(kept, _)| *kept == letters(word));
        if let Some(at) = found {
            from += at + 1;
            // "예약해 줘 수요일에 …"에서 다음 항목이 시작하는 자리
            if let Some(last) = out.last_mut()
                && kept[from - 1].1
                && last.ends_with(char::is_alphanumeric)
                && is_request(last)
            {
                last.push('.');
                parted = true;
            }
        } else if is_said_in_vain(word) {
            continue;
        }
        out.push(word.to_owned());
    }
    let mut text = out.join(" ");
    if parted && text.ends_with(char::is_alphanumeric) {
        // "사 줘 언제 와"의 끝은 모델이 묻는 말로 보았다.
        text.push(if answer.trim_end().ends_with('?') { '?' } else { '.' });
    }
    text
}

fn items(text: &str) -> usize {
    text.lines().filter(|line| item(line).is_some()).count()
}

/// 번호를 말했고 그 번호가 항목의 앞에 적혔는지 여부.
fn counts_aloud(said: &str, text: &str) -> bool {
    // "첫째는 3시"의 "첫째"는 사람이다.
    const COUNTS: [[&str; 2]; 3] = [["1번", "2번"], ["일번", "이번"], ["첫번째", "두번째"]];
    let (said, text) = (letters(said), letters(text));
    COUNTS.iter().any(|[one, two]| said.contains(one) && said.contains(two) && !text.contains(one))
}

fn letters(text: &str) -> String {
    text.chars().filter(|letter| letter.is_alphanumeric()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_are_not_a_list() {
        for (said, answer, text) in [
            (
                "월요일에 3층 예약해 줘 수요일에 3층 예약해 줘",
                "1. 월요일에 3층 예약하기\n2. 수요일에 3층 예약하기",
                "월요일에 3층 예약해 줘. 수요일에 3층 예약해 줘.",
            ),
            ("우유 사 줘 언제 와", "- 우유 사기\n- 언제 와?", "우유 사 줘. 언제 와?"),
            (
                "초코 아침에 산책, 저녁에 목욕 시켜 줘.",
                "초코:\n1. 아침에 산책\n2. 저녁에 목욕 시켜 줘",
                "초코 아침에 산책, 저녁에 목욕 시켜 줘.",
            ),
            (
                "음 애들한테 신발 사이즈부터 물어봐 줘. 그리고 볼링장에 전화해 줘.",
                "1. 애들한테 신발 사이즈부터 물어봐 줘.\n2. 볼링장에 전화해 줘.",
                "애들한테 신발 사이즈부터 물어봐 줘. 그리고 볼링장에 전화해 줘.",
            ),
            ("먼저 물을 끓이고 그다음 면을 넣어.", "1. 물 끓이기\n2. 면 넣기", "먼저 물을 끓이고 그다음 면을 넣어."),
        ] {
            assert!(is_short_list(said, answer), "{said}");
            assert_eq!(unlist(said, answer), text);
        }
        for (said, text) in [
            ("우유랑 빵이랑 달걀 사 와.", "사 와:\n- 우유\n- 빵\n- 달걀"),
            ("1번 청소 2번 빨래", "1. 청소\n2. 빨래"),
            ("할 일\n- 청소\n- 빨래", "할 일\n- 청소\n- 빨래"),
            ("청소하고 빨래해.", "청소하고 빨래해."),
        ] {
            assert!(!is_short_list(said, text), "{said}");
        }
    }

    #[test]
    fn a_task_is_not_a_title() {
        assert!(is_led_by_task("달걀 걷어서 닦고:\n1. 10개씩 담기\n2. 스티커 붙이기\n3. 창고에 넣기"));
        for title in ["재고:", "퇴근하실 때 할 일:", "출근하면:", "마트 가서:", "신문 광고:", "버그가 3개 있는데:"]
        {
            assert!(!is_led_by_task(&format!("{title}\n- 하나\n- 둘\n- 셋")), "{title}");
        }
    }

    #[test]
    fn an_item_does_not_run_over_a_sentence() {
        let said = "수영복이랑 수건 보내 주세요. 뭐지 거기 마당에 풀장이 있더라고요. 속옷도 챙겨 주세요.";
        let answer = "보내 주세요:\n- 수영복\n- 수건\n- 속옷";
        assert!(straddles(said, answer, "보내 주세요:\n- 수영복\n- 수건 거기 마당에 풀장이 있더라고요\n- 속옷"));
        assert!(!straddles(said, answer, answer));
        assert!(!straddles(said, answer, "보내 주세요:\n- 수영복\n- 수건\n- 속옷도 챙겨 주세요"));
    }
}
