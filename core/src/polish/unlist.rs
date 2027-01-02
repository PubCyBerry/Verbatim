//! 목록으로 나눌 만큼 많지 않은 답을 문장으로 되돌린다.
//!
//! 둘을 나누면 "꺼내 놓고"가 "꺼내 놓기"가 되거나 동사가 떨어져 나가, 보내려던 글이 메모가 된다. 항목의 말끝은 바뀌어 있어 이어 붙여도 문장이 되지
//! 않으므로, 말한 글에서 모델이 뺀 군말만 뺀다.

use super::tok::{Tok, item, read};

/// 목록으로 나누는 가장 적은 항목의 수
const FEWEST: usize = 3;

/// `text`가 목록이지만 나눌 만큼 항목이 많지 않은지 여부.
///
/// "1번 청소, 2번 빨래"처럼 번호를 말했으면 둘이어도 나눈다.
pub fn is_short_list(said: &str, text: &str) -> bool {
    (1..FEWEST).contains(&items(text)) && items(said) == 0 && !counts_aloud(said, text)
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

/// 앞에 있는 글에 이어서 말한 `said`의 첫 "그리고"가 답 `answer`에서 빠졌으면, 그 말과 되살린 답.
///
/// 앞의 글과 잇는 말인지는 `said`만 보고 알 수 없으므로, 앞에 글이 있을 때만 부른다.
pub(crate) fn relink<'a>(said: &'a str, answer: &str) -> Option<(&'a str, String)> {
    const LINKS: [&str; 9] = ["그리고", "근데", "그런데", "그래서", "그럼", "그러면", "하지만", "그래도", "그러니까"];
    const SOUNDS: [&str; 6] = ["아", "어", "음", "그", "저기", "자"];
    let links = |word: &str| LINKS.contains(&letters(word).as_str());
    let sounds = |word: &str| SOUNDS.contains(&letters(word).as_str());
    let link = said.split_whitespace().find(|word| !sounds(word)).filter(|word| links(word))?;
    // "자 그럼 시작하겠습니다"의 "자"는 답에도 남을 수 있다.
    let lead: usize = answer.split_inclusive(char::is_whitespace).take_while(|word| sounds(word)).map(str::len).sum();
    let (lead, rest) = answer.split_at(lead);
    // "네 그럼 시작할게요"처럼 다른 말의 뒤로 옮겨 적기도 한다.
    let mut spelled = answer.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let kept = links(rest.split_whitespace().next()?) || spelled.by_ref().take(4).any(|word| word == letters(link));
    (!kept && item(answer).is_none()).then(|| (link, format!("{lead}{link} {rest}")))
}

/// 머뭇거리며 끼운 낱말인지 여부. "음", "뭐지"
///
/// "그리고", "또", "이렇게"처럼 앞뒤의 말을 잇는 것은 아니다. "아"는 "아 참"처럼 뒤의 말과 함께 뜻을 갖는다.
fn is_said_in_vain(word: &str) -> bool {
    const PAUSES: [&str; 13] =
        ["음", "어", "흠", "저기", "뭐지", "뭐냐", "그니까", "그러니까", "그", "좀", "um", "uh", "hmm"];
    let toks = read(word);
    !toks.is_empty() && toks.iter().all(|tok| tok.is(&PAUSES))
}

/// 다음 할 일로 이어지는 동사인지 여부. "닦고"
fn goes_on(word: &str) -> bool {
    read(word).last().is_some_and(|tok| tok.is_verb() && tok.ends_in(&["고"]))
}

/// 부탁으로 맺은 낱말인지 여부. "줘", "주세요"
fn is_request(word: &str) -> bool {
    read(word).last().is_some_and(Tok::requests)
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
}
