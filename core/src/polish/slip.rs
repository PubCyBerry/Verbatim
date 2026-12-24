//! 낱말은 거의 그대로인데 뜻이 뒤집힌 답을 막는다. 언어 모델이 드물게 하는 실수이고, 말한 글과 견주지 않으면 알아채기 어렵다.
//!
//! 막기만 한다. 맞춘 낱말의 짝 `pairs`(말한 글의 자리, 답의 자리)에서 때, 부정, 조건이 달라졌는지 본다.

use super::parts::Part;
use crate::refine::words::is_hangul;

/// 답의 낱말. 몇 번째 줄에 있는지와 함께 적는다.
pub type Told<'a, 'b> = (usize, &'a Part<'b>);

/// 까닭과, 답의 몇 번째 줄인지. 어느 줄인지 알 수 없으면 줄이 없다.
pub fn slips(old: &[Part], new: &[Told], pairs: &[(usize, usize)]) -> Vec<(&'static str, Option<usize>)> {
    let lines = [("바뀐 때", moves_hour(old, new)), ("생긴 부정", adds_denial(old, new, pairs))];
    let whole = [
        ("할 일과 한 일", flips_time(old, new, pairs)),
        ("다음", drops_next(old, pairs)),
        ("거둔 조건", drops_condition(old, new, pairs)),
        ("더한 일", drops_first(old, new)),
        ("사라진 일", loses_deed(old, pairs)),
    ];
    let whole = whole.into_iter().filter(|(_, broken)| *broken).map(|(why, _)| (why, None));
    lines.into_iter().filter(|(_, line)| line.is_some()).chain(whole).collect()
}

fn final_of(key: &str) -> Option<(&str, u32)> {
    let last = key.chars().last().filter(|c| is_hangul(*c))?;
    let code = last as u32 - 0xac00;
    (!code.is_multiple_of(28)).then(|| (&key[..key.len() - last.len_utf8()], code))
}

/// "할 일"과 "한 일", "살 거"와 "산 거"처럼 앞으로 할 일과 이미 한 일이 뒤바뀌었는지 여부.
fn flips_time(old: &[Part], new: &[Told], pairs: &[(usize, usize)]) -> bool {
    const NIEUN: u32 = 4;
    const RIEUL: u32 = 8;
    #[rustfmt::skip]
    const THINGS: [&str; 20] = [
        "일", "일은", "일이", "거", "것", "거는", "것은", "건", "게", "사람", "사람은", "곳", "곳은", "얘기", "얘기는", "이야기", "내용", "내용은", "데", "말",
    ];
    // 바로 뒤가 이름이어야 꾸미는 말이다.
    let names = |next: Option<&Part>| next.is_some_and(|next| THINGS.contains(&next.key.as_str()));
    let flipped = |a: &str, b: &str| {
        let (Some((x, i)), Some((y, j))) = (final_of(a), final_of(b)) else { return false };
        x == y && i / 28 == j / 28 && [i % 28, j % 28] != [i % 28; 2] && {
            let ends = [i % 28, j % 28];
            ends == [NIEUN, RIEUL] || ends == [RIEUL, NIEUN]
        }
    };
    // "오늘 보낸 메일"과 "오늘 보낼 메일"처럼 뒤의 이름이 짝이면 꾸미는 말도 짝이다.
    let modified = pairs.iter().any(|&(from, to)| {
        from > 0 && to > 0 && new[to - 1].0 == new[to].0 && flipped(&old[from - 1].key, &new[to - 1].1.key)
    });
    let korean = modified
        || old.iter().enumerate().any(|(at, part)| {
            names(old.get(at + 1))
                && (0..new.len()).any(|to| {
                    names(new.get(to + 1).map(|(_, part)| *part))
                    && flipped(&part.key, &new[to].1.key)
                    // "산 거는 두부고 살 거는 파야"처럼 둘 다 말했으면 짝을 알 수 없다.
                    && !old.iter().any(|other| other.key == new[to].1.key)
                })
        });
    // "The things I bought are"와 "Things to buy"
    let has = |words: &[&str], keys: &[&str]| keys.iter().any(|key| words.contains(key));
    let first = new.first().map_or(0, |(line, _)| *line);
    let head: Vec<&str> = new.iter().filter(|(line, _)| *line == first).map(|(_, part)| part.key.as_str()).collect();
    let said: Vec<&str> = old.iter().take(8).map(|part| part.key.as_str()).collect();
    const DONE: [&str; 6] = ["bought", "did", "finished", "completed", "packed", "sent"];
    let plan = head.windows(2).any(|two| two[0] == "to" && ["buy", "do", "finish", "pack", "send"].contains(&two[1]));
    let english = pairs.len() > 1 && plan && has(&DONE, &said) && !said.contains(&"to") && !has(&DONE, &head);
    korean || english
}

/// 말하지 않은 "저녁"이나 "내일"이 답에 있는지 여부.
fn moves_hour(old: &[Part], new: &[Told]) -> Option<usize> {
    #[rustfmt::skip]
    const HOURS: [&str; 16] = [
        "오전", "오후", "아침", "점심", "저녁", "새벽", "밤", "내일", "모레", "어제", "오늘", "morning", "afternoon", "evening", "tomorrow", "yesterday",
    ];
    let told = |part: &Part, hour: &str| part.key.starts_with(hour);
    let said = |hour: &str| old.iter().any(|part| part.key.contains(hour) || told(part, hour));
    let kept = |hour: &str| new.iter().find(|(_, part)| told(part, hour)).map(|(line, _)| *line);
    // "점심 먹고 2시에"를 "오후 2시에"로 적은 것은 덧붙인 것이다. 말한 때가 사라졌을 때만 바뀐 것이다.
    let lost = HOURS.iter().any(|hour| said(hour) && kept(hour).is_none());
    HOURS.iter().filter(|hour| lost && !said(hour)).find_map(|hour| kept(hour))
}

/// 하지 말라고 하지 않은 일에 부정이 붙었는지 여부. "전화하기"와 "전화하지 않기"
fn adds_denial(old: &[Part], new: &[Told], pairs: &[(usize, usize)]) -> Option<usize> {
    let denies = |key: &str| {
        ["안", "못"].contains(&key) || ["않", "말고", "말기", "마세요", "금지"].iter().any(|word| key.starts_with(word))
    };
    // 끝에서 한 번 말한 금지는 앞의 항목에도 적을 수 있다.
    let end = old.len().saturating_sub(4);
    let banned = (end..old.len()).any(|at| {
        // "그래도 안 되면 전화해"의 "안"은 조건 안의 부정이다.
        let inner = old.get(at + 1).is_some_and(|next| next.key.ends_with('면'));
        !inner && (denies(&old[at].key) || old[at].key.ends_with('마') || old[at].key == "말아")
    });
    if banned {
        return None;
    }
    // 답의 부정마다, 바로 앞에 맞춘 낱말의 둘레에 말한 부정이 있어야 한다.
    let added = new.iter().enumerate().find(|(to, (_, part))| {
        let to = *to;
        if !denies(&part.key) || pairs.iter().any(|(_, at)| *at == to) {
            return false;
        }
        // "손님이 안 오면"처럼 말한 부정을 항목마다 다시 적은 것
        let next = new.get(to + 1).map(|(_, part)| part.key.as_str());
        if old.windows(2).any(|two| denies(&two[0].key) && Some(two[1].key.as_str()) == next) {
            return false;
        }
        let near: Vec<usize> = pairs.iter().filter(|(_, at)| at.abs_diff(to) <= 2).map(|(from, _)| *from).collect();
        let said = |at: usize| {
            let word = |word: &&str| old[at].key.starts_with(*word);
            // 답의 다른 부정과 이미 맞춘 것은 이 부정의 까닭이 아니다.
            let used = pairs.iter().any(|(from, _)| *from == at);
            !used
                && (denies(&old[at].key)
                    || ["없", "마", "말", "아니", "싫", "안되", "안된", "안돼", "안됩", "못하", "못해", "못한"]
                        .iter()
                        .any(word))
        };
        !near.is_empty() && !near.iter().any(|at| (at.saturating_sub(2)..(at + 4).min(old.len())).any(said))
    });
    added.map(|(_, (line, _))| *line)
}

/// "다음 책 정하기"의 "다음"이 사라졌는지 여부. 차례를 말한 "다음"은 아니다.
fn drops_next(old: &[Part], pairs: &[(usize, usize)]) -> bool {
    #[rustfmt::skip]
    const NAMES: [&str; 16] = [
        "책", "회의", "모임", "수업", "시간", "역", "장", "버스", "차", "약속", "일정", "배포", "시험", "예약", "경기", "공연",
    ];
    let kept = |at: usize| pairs.iter().any(|(from, _)| *from == at);
    old.windows(2).enumerate().any(|(at, two)| {
        let named = NAMES.iter().any(|name| two[1].stem() == *name || two[1].key == *name);
        // "와이파이 잡은 다음", "3시 그 다음"
        let after = at > 0
            && old[at - 1].key != "건"
            && old[at - 1].josa().is_empty()
            && final_of(&old[at - 1].key).is_some_and(|(_, code)| code % 28 == 4);
        two[0].key == "다음" && named && !after && !kept(at) && kept(at + 1)
    })
}

/// 거둔 문장에서 말한 조건이, 그 문장의 다른 말은 남았는데 사라졌는지 여부. "시간 되면 민지한테 전화해 줘. 아니다 문자로 해 줘."
fn drops_condition(old: &[Part], new: &[Told], pairs: &[(usize, usize)]) -> bool {
    let kept = |at: usize| pairs.iter().any(|(from, _)| *from == at);
    let Some(end) = old.iter().position(|part| part.ends) else { return false };
    let first = &old[..=end];
    let Some(at) =
        first.iter().position(|part| ["되면", "오면", "나면", "있으면", "없으면"].contains(&part.key.as_str()))
    else {
        return false;
    };
    let told = new.iter().any(|(_, part)| part.key.ends_with('면'));
    at + 1 < first.len() && old.len() > first.len() && !kept(at) && !told && (at + 1..end).any(kept)
}

/// "I'll email Sam. Actually, Kim should know too. I'll email Kim."에서 더한 일을 바꾼 일로 보아 "Sam"을 버렸는지 여부. 우리말의 "도"는
/// [`accept`](super::accept)가 본다.
fn drops_first(old: &[Part], new: &[Told]) -> bool {
    let Some(end) = old.iter().position(|part| part.ends) else { return false };
    let (first, rest) = old.split_at(end + 1);
    let last = rest.iter().rev().skip(1).position(|part| part.ends).map_or(0, |at| rest.len() - 1 - at);
    // "that's too early"의 "too"는 더한다는 말이 아니다.
    let adds = rest[..last].iter().any(|part| part.key == "also" || part.key == "too" && (part.ends || part.paused));
    // "음료도 있어야겠네요", "빵도 떨어졌지"는 필요한 것을 하나 더 떠올린 말이다.
    const NEEDS: [&str; 6] = ["있어야", "필요", "떨어졌", "없지", "없네", "모자라"];
    let adds = adds
        || rest[..last].windows(2).any(|two| {
            let more = two[0].josa() == "도" && two[0].value.is_none();
            more && NEEDS.iter().any(|need| two[1].key.starts_with(need))
        });
    let lost = |part: &&Part| {
        !rest.iter().any(|other| other.key == part.key) && !new.iter().any(|(_, told)| told.key == part.key)
    };
    // 목록으로 적은 답은 항목마다 남았는지 `accept`가 본다.
    let single = new.last().is_some_and(|(line, _)| *line == 0);
    single && adds && first.iter().any(|part| lost(&part))
}

/// "금요일에 청소할게 아니 토요일에 할게"를 "토요일에 할게"로 줄여 무엇을 할지 사라졌는지 여부. "홍차로 할게"처럼 고른 것을 말했으면 아니다.
fn loses_deed(old: &[Part], pairs: &[(usize, usize)]) -> bool {
    let kept = |at: usize| pairs.iter().any(|(from, _)| *from == at);
    let asks = |at: usize| old.get(at).is_some_and(|part| ["줘", "줘요", "주세요"].contains(&part.key.as_str()));
    // "할게", "하자", "해 줘"
    let generic = |at: usize| {
        let key = old[at].key.as_str();
        ["할게", "할게요", "하자", "할래", "할래요", "하죠"].contains(&key) || key == "해" && asks(at + 1)
    };
    let decides = |at: usize| {
        let ends = ["게", "게요", "자", "래", "래요"].iter().any(|end| old[at].key.ends_with(end));
        old[at].key.chars().count() > 1 && old[at].josa().is_empty() && (ends || asks(at + 1)) && !generic(at)
    };
    (1..old.len()).filter(|&at| generic(at) && kept(at)).any(|at| {
        if ["로", "으로"].contains(&old[at - 1].josa()) {
            return false;
        }
        let Some(first) = (0..at).rev().find(|&before| decides(before)) else { return false };
        let start = (0..first).rev().find(|&before| old[before].ends || decides(before)).map_or(0, |end| end + 1);
        // 앞 문장의 말이 하나라도 남았으면 무엇에 대한 말인지 알 수 있다.
        !(start..=first).any(kept)
    })
}
