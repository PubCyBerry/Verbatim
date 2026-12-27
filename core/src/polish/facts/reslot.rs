//! 말을 맺기 전에 까닭을 대고 바꾼 말을, 새로 정한 말로 이은 글을 만든다. "휴가는 강릉으로 거기 숙소가 다 찼더라 남해로 가자"
//!
//! 끊긴 말의 끝과 새로 정한 말이 같은 자리를 채울 때만 만든다. 까닭의 낱말은 보지 않으므로, 모델의 답이 앞의 것을 빼고 새것을 남겼을 때만
//! 쓴다. 할 일이 둘인 말과 약에 관한 말은 만들지 않는다.

use super::{
    spare::is_filler,
    tok::{Tok, read},
    unsure::{Unsure, cares},
};
use crate::{refine::words::same_josa, rewrite::facts::Value};

/// 까닭을 맺은 말끝
const TOLD: [&str; 20] = [
    "지",
    "지요",
    "죠",
    "네",
    "네요",
    "구나",
    "군요",
    "더라",
    "더라고",
    "더라고요",
    "겠다",
    "잖아",
    "잖아요",
    "던데",
    "던데요",
    "거든",
    "거든요",
    "대요",
    "래요",
    "더라구요",
];

/// 자리를 나타내는 조사
const SLOTS: [&str; 10] = ["로", "에", "에서", "한테", "께", "에게", "까지", "부터", "를", "만"];

/// 하루의 앞뒤를 가르는 말. "저녁 8시에 … 9시 반에"의 "저녁"은 새 때에도 걸린다.
const HALVES: [&str; 8] = ["오전", "오후", "아침", "점심", "저녁", "밤", "새벽", "낮"];

fn is_verb(tok: &Tok) -> bool {
    tok.is_verb() || tok.is_surely_verb() || tok.requests() || tok.promises()
}

fn slot(tok: &Tok) -> Option<&str> {
    let josa = same_josa(tok.josa());
    SLOTS.contains(&josa).then_some(josa)
}

/// 끊긴 말의 끝 `old`와 새로 정한 말 `new`가 같은 자리를 채우는지 여부.
fn fills(toks: &[Tok], old: usize, new: usize) -> bool {
    let (was, now) = (&toks[old], &toks[new]);
    let when = |tok: &Tok| matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }));
    match (&was.value, &now.value) {
        (Some(Value::Number { unit: a, .. }), Some(Value::Number { unit: b, .. })) => {
            a == b && same_josa(was.josa()) == same_josa(now.josa())
        }
        (Some(_), Some(_)) => when(was) && when(now) && slot(was).is_some() && slot(was) == slot(now),
        (None, None) if slot(was).is_some() => {
            slot(was) == slot(now) || slot(was) == Some("께") && slot(now) == Some("한테")
        }
        // "저녁은 삼겹살 아 어제도 고기 먹었지 칼국수로 하자"
        (None, None) => {
            let topic = old > 0 && matches!(toks[old - 1].josa(), "은" | "는");
            let paused = was.mark == Some(',') || toks.get(old + 1).is_some_and(is_filler);
            topic && paused && was.josa().is_empty() && !is_verb(was) && slot(now) == Some("로")
        }
        _ => false,
    }
}

/// 까닭의 뒤 `from`부터의 글에서 새로 정한 말의 자리. 앞에는 그것을 꾸미는 말만 있고, 뒤에는 동사가 바로 와야 한다.
fn decided(toks: &[Tok], old: usize, from: usize) -> Option<usize> {
    let new = (from..toks.len()).find(|&at| {
        let next = toks.get(at + 1);
        // "다음 주 화요일에", "세아 씨한테"
        let leads = next.is_some_and(|next| next.value.is_some() && toks[at].value.is_some() || next.stem() == "씨");
        !toks[at].josa().is_empty() || !leads && (toks[at].value.is_some() || is_verb(&toks[at]))
    })?;
    let next = toks.get(new + 1)?;
    // "2시에 모이겠지 3시에 끝내자"와 "강남역에서 … 판교역에서 내려"의 앞의 것은 시작하는 때와 타는 곳이라 함께 필요하다.
    const ENDS: [&str; 9] = ["끝나", "끝내", "닫", "내리", "내려", "들르", "들러", "들렀", "마치"];
    let after = &toks[new + 1..toks.len().min(new + 5)];
    // "2층에 올려 둔 거 내려 줘"의 "2층에"는 옮길 곳이 아니다.
    let modifies = after
        .windows(2)
        .any(|two| two[0].is(&["거", "것", "걸", "거를", "것을", "것도"]) && !two[1].starts_in(&["같"]));
    if after.iter().take(2).any(|tok| tok.starts_in(&ENDS)) || modifies {
        return None;
    }
    // "붙여 주세요", "하는 게 어때"
    let joined = next.ends_in(&["여", "겨", "워", "려", "쳐", "어", "아", "러", "해", "와", "내"])
        && toks.get(new + 2).is_some_and(is_verb);
    let deed = is_verb(next) || joined || next.is(&["하는", "하기", "사", "갖다"]);
    (fills(toks, old, new) && deed && !toks[new].closes()).then_some(new)
}

/// 새로 정한 말로 이은 글과 뺀 말. `answer`가 앞의 것을 빼고 새것을 남긴 답이 아니면 `None`이다.
pub fn reslot(said: &str, answer: &str) -> Option<Unsure> {
    let (said, answer) = (said.trim(), answer.trim());
    if said.contains('\n') || super::super::is_long(said) || super::super::is_long(answer) {
        return None;
    }
    let (toks, new) = (read(said), read(answer));
    let alike = |a: &Tok, b: &Tok| a.core == b.core || a.value.is_some() && a.value == b.value;
    let kept = |tok: &Tok| new.iter().any(|other| alike(tok, other));
    // "도윤 씨한테"는 "도윤"으로 견준다.
    let name = |at: usize| if at > 0 && toks[at].stem() == "씨" { &toks[at - 1] } else { &toks[at] };
    if cares(&toks) {
        return None;
    }
    let (old, why, now) = (1..toks.len()).find_map(|end| {
        let last = &toks[end - 1];
        // "회색으로 할래요"는 옮긴 말이 아니다.
        let wants = last.ends_in(&["래요"]) && !last.relays();
        if !last.ends_in(&TOLD) || last.requests() || wants {
            return None;
        }
        let start = toks[..end - 1].iter().rposition(Tok::stops).map_or(0, |at| at + 1);
        // 까닭의 바로 앞까지가 끊긴 말이다. 어디서 나뉘는지는 답에서 빠진 말로 안다.
        let old = (start..end - 1).find(|&at| {
            let why = &toks[at + 1..end];
            // 맺은 말이 있으면 다른 규칙이 본다. "2시에 앞에서 볼까 … 4시에 보자"
            let decides = |tok: &Tok| {
                tok.requests() || tok.promises() || tok.ends_in(&["자", "까", "래", "래요"]) && is_verb(tok)
            };
            let cut = why.len() > 1
                && (is_filler(&why[0]) || !is_verb(&why[0]) && !why[0].ends_in(&["요", "래"]))
                && !why[..why.len() - 1].iter().any(decides);
            let turns = why.iter().any(|tok| tok.starts_in(&["아니"]) || tok.is(&["말고", "잠깐", "취소", "정정"]));
            let open = !toks[start..at].iter().any(|tok| tok.is_surely_verb() || tok.closes() || decides(tok));
            at > start && cut && !turns && open && !kept(name(at)) && decided(&toks, at, end).is_some()
        })?;
        Some((old, end, decided(&toks, old, end)?))
    })?;
    // 새로 정한 말과 앞의 화제가 답에 있어야 모델도 바꾼 말로 읽은 것이다.
    let start = toks[..old].iter().rposition(Tok::stops).map_or(0, |at| at + 1);
    // 까닭의 "하나도 없더라"는 괜찮다.
    if toks[start..=old].iter().chain(&toks[why..]).any(|tok| tok.josa().ends_with('도')) {
        return None;
    }
    let topic = toks[start..old].iter().filter(|tok| matches!(tok.josa(), "은" | "는"));
    if !kept(name(now)) || !topic.clone().all(kept) || topic.count() == 0 && !toks[start..old].iter().any(kept) {
        return None;
    }
    // "지하 식당에서"의 "지하"도 함께 뺀다. 답에 남은 말과 조사가 붙은 말은 꾸미는 말이 아니다.
    // "회사 앞 고깃집에서 … 역 앞 횟집에서"의 "앞"은 새로 정한 말에 있어서 답에 남았다.
    let own = |tok: &Tok| kept(tok) && !toks[why..=now].iter().any(|other| alike(tok, other));
    let from = (start..old).rev().find(|&at| own(&toks[at]) || !toks[at].josa().is_empty()).map_or(start, |at| at + 1);
    let from = from.min(old);
    // "저녁 8시에 … 9시 반에"
    let bare = matches!(toks[now].value, Some(Value::Time { half: false, .. }));
    let half = toks[from..=old].iter().flat_map(|tok| tok.raw.split(' ')).find(|word| bare && HALVES.contains(word));
    let raw = |toks: &[Tok]| toks.iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>().join(" ");
    let parts = [raw(&toks[..from]), half.unwrap_or_default().to_owned(), raw(&toks[why..])];
    let mut text = parts.iter().filter(|part| !part.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" ");
    // 머뭇거린 말로 시작하면 뺀다.
    if let Some((first, rest)) = text.split_once(' ')
        && read(first).iter().all(|tok| is_filler(tok) && tok.is(&["음", "어", "그"]))
    {
        text = rest.to_owned();
    }
    if !text.ends_with(['.', '?', '!']) {
        text.push(if answer.ends_with('?') { '?' } else { '.' });
    }
    let dropped = raw(&toks[from..why]).trim_end_matches(['.', ',', '?', '!']).to_owned();
    Some(Unsure { text, dropped })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_changed_before_the_end_is_joined() {
        for (said, answer, text) in [
            (
                "이번 겨울 휴가는 속초로 거기 방이 하나도 없더라 여수로 가자 여보.",
                "이번 겨울 휴가는 여수로 가자 여보.",
                "이번 겨울 휴가는 여수로 가자 여보.",
            ),
            (
                "할머니 선물은 운동화로 음 요즘 거의 안 나가시잖아 담요로 하는 게 어때?",
                "할머니 선물은 담요로 하는 게 어때?",
                "할머니 선물은 담요로 하는 게 어때?",
            ),
            (
                "아버지 선물은 등산화로 음 무릎이 안 좋으시잖아 안마기로 하는 게 어때?",
                "아버지 선물은 안마기로 하는 게 어때?",
                "아버지 선물은 안마기로 하는 게 어때?",
            ),
            (
                "면담은 1시에 제가 그때 외부 미팅이 있네요 4시 반에 오시면 됩니다.",
                "면담은 4시 30분에 오시면 됩니다.",
                "면담은 4시 반에 오시면 됩니다.",
            ),
            (
                "회식은 회사 앞 고깃집에서 거기 이번 주 공사하지 역 앞 횟집에서 하자.",
                "회식은 역 앞 횟집에서 하자.",
                "회식은 역 앞 횟집에서 하자.",
            ),
            (
                "이 건은 하준 씨한테 아 하준 씨 다음 주 휴가구나 서아 씨한테 넘겨 줘.",
                "이 건은 서아 씨한테 넘겨 줘.",
                "이 건은 서아 씨한테 넘겨 줘.",
            ),
            // 답이 까닭을 뒤로 옮겼거나, 다른 말까지 뺐다.
            (
                "공연은 12일에 아 그날 정기 점검이라던데 13일에 할게요.",
                "공연은 13일에 할게요. 그날 정기 점검이라던데.",
                "공연은 13일에 할게요.",
            ),
            (
                "등록금은 제가 카드로 지금 한도가 모자라네요 계좌로 보내 드릴게요.",
                "등록금은 계좌로 보내 드릴게요.",
                "등록금은 제가 계좌로 보내 드릴게요.",
            ),
        ] {
            let told = reslot(said, answer).unwrap_or_else(|| panic!("{said}"));
            assert_eq!(told.text, text);
        }
    }

    #[test]
    fn what_may_be_two_things_is_left() {
        for (said, answer) in [
            ("보일러가 자꾸 관리실에 전화 좀 해줄래?", "관리실에 전화 좀 해줄래?"),
            ("어제 보낸 파일이 혹시 지금 통화 가능하세요?", "지금 통화 가능하세요?"),
            ("우유는 냉장고에 아 냉장고 비어 있지 빵은 식탁에 놔 줘", "빵은 식탁에 놔 줘."),
            ("우유는 냉장고에 아 냉장고 비어 있지 식탁에 빵 놔 줘", "식탁에 빵 놔 줘."),
            ("오전에 병원에 병원 일찍 열지 오후에 은행에 들러 줘", "오후에 은행에 들러 줘."),
            ("벽지는 회색으로 할래요, 아니 아이보리로 할래요.", "벽지는 아이보리로 할래요."),
            ("맥주 두 병 내지 세 병 시켜 줘.", "맥주 세 병 시켜 줘."),
            ("우리 내일 2시에 도서관 앞에서 볼까 아 맞다 나 2시에 수업 있지 4시에 보자", "우리 내일 4시에 보자."),
            ("모임은 1시에 그때 다들 도착하겠지 4시에 끝내자.", "모임은 4시에 끝내자."),
            ("전시는 9시에 그때 문을 열거든요 6시에 닫습니다.", "전시는 6시에 닫습니다."),
            ("기차는 수원역에서 거기 주차장이 있지 대전역에서 내려.", "기차는 대전역에서 내려."),
            ("상자는 1층에 거기 자리가 비어 있네 3층에 쌓아 둔 거 옮겨 줘.", "상자는 3층에 쌓아 둔 거 옮겨 줘."),
            ("책은 도서관에 거기 반납함이 있더라 서점에 들러 줘.", "책은 서점에 들러 줘."),
            ("약은 아침에 아침엔 두 알이지 저녁에 드세요", "약은 저녁에 드세요."),
            ("휴가는 속초로 거기 방이 없더라 여수로 가자", "휴가는 속초로 가자."),
            ("창고 열쇠를 아 열쇠 내가 갖고 있지 창고 청소 좀 해 줘", "창고 청소 좀 해 줘."),
        ] {
            assert_eq!(reslot(said, answer), None, "{said}");
        }
    }
}
