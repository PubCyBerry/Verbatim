//! 무엇을 하고 무엇을 하지 않는다고 말했는지 짝지어, 지시한 것만 뒤집혔는지 본다.
//!
//! 부정하는 말의 수만 세면 "수업은 없습니다. 숙제는 내야 합니다"처럼 시키지 않은 것까지 뒤집은 답을 놓친다.

use super::{check::denies, facts::Word};
use crate::refine::words::{is_hangul, may_end_clause};

/// 한다고 하거나(`denied`가 `false`) 하지 않는다고 말한 일 하나.
#[derive(Clone, Debug)]
struct Claim {
    deed: String,
    /// 같은 마디에서 앞에 있는 낱말. "음식은 됩니다"와 "물은 안 됩니다"를 구별한다.
    topics: Vec<String>,
    denied: bool,
    /// "강아지는", "유모차도"처럼 무엇에 대해 말하는지 밝힌 말.
    subject: Option<String>,
}

/// 어디에나 쓰는 말. 앞에 있는 낱말까지 같아야 같은 일이다. "이"는 있다와 없다, "아"는 안다와 모른다이다.
const GENERIC: [&str; 4] = ["되", "이", "하", "아"];

impl Claim {
    fn is_about(&self, other: &Self) -> bool {
        if let (Some(one), Some(other)) = (&self.subject, &other.subject)
                        // "현관문"과 "문"은 같은 것이다.
            && !one.ends_with(other.as_str())
            && !other.ends_with(one.as_str())
        {
            return false;
        }
        let near = self.topics.is_empty()
            || other.topics.is_empty()
            || self.topics.iter().any(|topic| other.topics.contains(topic));
        self.deed == other.deed && (near || !GENERIC.contains(&self.deed.as_str()))
    }
}

/// 활용해도 같은 부분. "챙겨도"와 "챙기세요", "벗지"와 "벗어", "내도"와 "내야"가 같다.
fn deed(word: &str) -> String {
    const FUSED: [(char, char); 12] = [
        ('돼', '되'),
        ('해', '하'),
        ('봐', '보'),
        ('와', '오'),
        ('줘', '주'),
        ('둬', '두'),
        ('워', '우'),
        ('져', '지'),
        ('켜', '키'),
        ('펴', '피'),
        ('써', '쓰'),
        ('꺼', '끄'),
    ];
    const ENDS: &str = "지고도야어아었았는은을습니면서세시게자라으다요네던더거건걸대답래겠죠냐실신십셨셔";
    let index = |c: char| c as u32 - 0xac00;
    let mut chars = word.chars();
    let Some(first) = chars.next().filter(|&c| is_hangul(c)) else { return word.to_owned() };
    let open = char::from_u32(first as u32 - index(first) % 28).unwrap_or(first);
    let open = FUSED.iter().find(|(fused, _)| *fused == open).map_or(open, |(_, plain)| *plain);
    let after = chars.next().filter(|&c| is_hangul(c));
    // "오르지"와 "올라요"
    let doubled = index(first) % 28 == 8 && after.is_some_and(|c| "라러랐렀".contains(c));
    let next = after.filter(|c| doubled || !ENDS.contains(*c));
    let next = next.and_then(|c| char::from_u32(0x1100 + index(c) / 588));
    [Some(open), next].into_iter().flatten().collect()
}

/// "오르지", "오르지는", "오르지도"에서 움직임을 나타내는 부분.
fn negated(word: &str) -> Option<&str> {
    ["지", "지는", "지도", "지가", "진"].iter().find_map(|end| word.strip_suffix(end))
}

fn claims(words: &[Word]) -> Vec<Claim> {
    let core = |at: usize| words.get(at).map_or("", |word| word.core.as_str());
    // 뒤의 말과 이어져 한 마디인 것. "드시면 안 됩니다", "드셔도 됩니다", "알고 있어"
    let joins = |at: usize| {
        let next = core(at + 1);
        core(at).ends_with(['면', '도', '야', '지', '고'])
            && (next == "안"
                || next == "못"
                || ["되", "된", "됩", "돼", "않", "마", "말", "있"].iter().any(|word| next.starts_with(word)))
    };
    let topics = |at: usize| -> Vec<String> {
        const SKIP: [&str; 16] =
            ["안", "못", "아직", "조금", "다", "잘", "꼭", "이", "그", "저", "수", "더", "좀", "근데", "그냥", "제가"];
        let start = (at.saturating_sub(6)..at)
            .rev()
            .find(|&at| {
                words[at].paused || words[at].raw.ends_with(['.', '!', '?']) || may_end_clause(core(at)) && !joins(at)
            })
            .map_or(at.saturating_sub(6), |at| at + 1);
        // "들어올 수 있어요"의 "들어올"은 무엇이 그런지 알려 주지 않는다.
        (start..at)
            .filter(|&at| core(at + 1) != "수")
            .map(|at| words[at].stem().to_owned())
            .filter(|stem| !SKIP.contains(&stem.as_str()))
            .collect()
    };
    // 말하는 사람과 때는 말투를 바꾸면서 달라지기도 한다.
    let subject = |at: usize| {
        const SELF: [&str; 14] =
            ["나", "저", "내", "제", "우리", "저희", "오늘", "내일", "지금", "이번", "주", "것", "건", "수"];
        let before = (at.saturating_sub(6)..at)
            .rev()
            .take_while(|&at| !words[at].raw.ends_with(['.', '!', '?']) && (!may_end_clause(core(at)) || joins(at)));
        let mut marked = before.filter(|&at| matches!(words[at].josa(), "은" | "는" | "도")).map(|at| words[at].stem());
        marked.find(|stem| !SELF.contains(stem)).map(str::to_owned)
    };
    let mut denied = Vec::new();
    let mut taken = vec![false; words.len()];
    for at in (0..words.len()).filter(|&at| denies(words, at)) {
        taken[at] = true;
        let key = core(at);
        let before = at.checked_sub(1).map_or("", core);
        let hard = ["어렵", "어려", "힘들"].iter().any(|word| key.starts_with(word));
        let (name, place) = if matches!(key, "안" | "못" | "않") {
            match deed(core(at + 1)) {
                // "결제 안 했어요"와 "결제하지 않았어요"
                name if name == "하" && at > 0 && matches!(words[at - 1].josa(), "" | "을" | "를") => {
                    (deed(words[at - 1].stem()), at + 1)
                }
                name => (name, at + 1),
            }
        } else if let Some(stem) = before.strip_suffix('기').filter(|stem| hard && !stem.is_empty()) {
            // "나가기 어렵습니다"
            (deed(stem), at - 1)
        } else if key.starts_with(['마', '말']) && at > 0 && !before.ends_with('지') {
            // "걱정 마"
            (deed(words[at - 1].stem()), at - 1)
        } else if let Some(stem) =
            negated(before).filter(|stem| !stem.is_empty() && !key.starts_with('모') && !key.starts_with('몰'))
        {
            (deed(stem), at - 1)
        } else if let Some((stem, _)) =
            key.split_once("지않").or(key.split_once("지못")).filter(|(stem, _)| !stem.is_empty())
        {
            (deed(stem), at)
        } else if let Some(able) =
            at.checked_sub(2).filter(|_| key.starts_with('없') && ["수", "수가", "수는", "수도"].contains(&before))
        {
            // "지킬 수 없어"와 "지키지 못해"
            (deed(core(able)), able)
        } else if key.starts_with('없') {
            ("이".to_owned(), at)
        } else if let Some(what) = at
            .checked_sub(2)
            .filter(|_| key.starts_with("아니") && ["건", "것은", "게", "것이", "거는"].contains(&before))
        {
            // "늘 오르는 건 아니래"와 "늘 오르지는 않아"
            (deed(core(what)), what)
        } else if key.starts_with("모르") || key.starts_with("모릅") || key.starts_with('몰') {
            ("아".to_owned(), at)
        } else if let Some(rest) = key.strip_prefix('안').filter(|rest| !rest.is_empty()) {
            (deed(rest), at)
        } else {
            continue;
        };
        if let Some(taken) = taken.get_mut(place) {
            *taken = true;
        }
        denied.push(Claim { deed: name, topics: topics(at), denied: true, subject: subject(place.min(at)) });
    }
    let mut out = denied;
    for at in (0..words.len()).filter(|&at| !taken[at]) {
        let key = core(at);
        // "가는 걸로"의 "가는"은 움직임이고 "숙제는"은 아니다.
        let thing = ["거", "걸", "것", "건", "게"].iter().any(|word| core(at + 1).starts_with(word));
        // "받을 수 있어요"
        let able = core(at + 1) == "수" && key.ends_with(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 8);
        // "그렇게 하면"은 한다는 말이 아니고, "늦지 안게"는 틀리게 적은 부정이다.
        let supposed =
            key.ends_with('면') || key.ends_with('지') && core(at + 1).starts_with(['안', '않', '못', '마', '말']);
        // "내야 합니다", "내도 됩니다"
        let must = key.ends_with(['야', '도'])
            && ["하", "해", "합", "한", "돼", "되", "된", "됩"].iter().any(|word| core(at + 1).starts_with(word));
        let verb = !supposed && (may_end_clause(key) || able || must || thing && key.ends_with(['는', '은', '을']));
        // "알고 있어"의 "있어"는 있다는 말이 아니다.
        let helps = key.starts_with('있')
            && at
                .checked_sub(1)
                .is_some_and(|at| core(at).ends_with('고') || ["수", "수가", "수는", "수도"].contains(&core(at)));
        if verb && !helps && !key.starts_with('같') {
            let name = if key.starts_with("괜찮") { "되".to_owned() } else { deed(key) };
            out.push(Claim { deed: name, topics: topics(at), denied: false, subject: subject(at) });
        }
    }
    out
}

fn says(claims: &[Claim], about: &Claim, denied: bool) -> bool {
    claims.iter().any(|claim| claim.denied == denied && claim.is_about(about))
}

/// 하지 않는다던 일을 한다고 했거나, 한다던 일을 하지 않는다고 했는지 여부.
pub fn flips(old: &[Word], new: &[Word]) -> bool {
    let (old, new) = (claims(old), claims(new));
    let turned = |one: &[Claim], other: &[Claim]| {
        one.iter().any(|claim| {
            claim.denied && !says(one, claim, false) && !says(other, claim, true) && says(other, claim, false)
        })
    };
    turned(&old, &new) || turned(&new, &old)
}

/// 지시가 무엇을 뒤집으라고 했으면, 답이 그대로 했고 나머지는 뒤집지 않았는지 여부. 그런 지시가 아니면 `None`.
pub fn obeys(order: &[Word], old: &[Word], new: &[Word], shortens: bool) -> Option<bool> {
    // 고치라고 시키는 말은 글에 넣을 말이 아니다.
    const COMMANDS: [&str; 30] = [
        "바꿔",
        "바꾸",
        "고쳐",
        "고치",
        "줘",
        "주세",
        "해",
        "하게",
        "하고",
        "써",
        "쓰",
        "적어",
        "줄여",
        "줄이",
        "말해",
        "전해",
        "맞춰",
        "맞추",
        "맞게",
        "넣어",
        "넣고",
        "빼",
        "보내",
        "이라고",
        "공손",
        "정중",
        "부드",
        "짧",
        "자연",
        "다시",
    ];
    let plain: Vec<Word> =
        order.iter().filter(|word| !COMMANDS.iter().any(|name| word.core.starts_with(name))).cloned().collect();
    let (told, before, after) = (claims(&plain), claims(old), claims(new));
    let asks = told.iter().any(|claim| {
        if claim.denied {
            !says(&before, claim, true) && (says(&before, claim, false) || says(&after, claim, true))
        } else {
            says(&before, claim, true)
        }
    });
    if !asks {
        return None;
    }
    // 시킨 것과 반대로 말했다.
    let against = told.iter().any(|claim| {
        let mixed = says(&told, claim, !claim.denied);
        !mixed && says(&after, claim, !claim.denied) && !says(&after, claim, claim.denied)
    });
    let words = |claim: &Claim| claim.topics.iter().any(|topic| plain.iter().any(|word| word.stem() == topic));
    let lost = before.iter().filter(|claim| claim.denied).any(|claim| {
        let gone = !says(&after, claim, true) && !says(&told, claim, false);
        gone && (says(&after, claim, false) || !shortens && !words(claim))
    });
    let added =
        after.iter().filter(|claim| claim.denied).any(|claim| !says(&before, claim, true) && !says(&told, claim, true));
    Some(!against && !lost && !added)
}

#[cfg(test)]
mod tests {
    use super::{super::facts::words, *};

    #[test]
    fn only_a_turned_deed_is_a_flip() {
        let flips = |old: &str, new: &str| flips(&words(old), &words(new));
        for (old, new) in [
            ("숙제는 안 내도 됩니다.", "숙제는 내야 합니다."),
            ("형은 알고 있어.", "형은 모르고 있어."),
            ("신발은 벗지 마세요.", "신발은 벗어 주세요."),
            ("서울에 없어요.", "서울에 있어요."),
            ("값이 늘 오르는 건 아니래.", "값이 늘 올라요."),
            ("오늘은 올 수 없어요.", "오늘은 올 수 있어요."),
            ("오늘은 못 와요.", "오늘은 올 수 있어요."),
        ] {
            assert!(flips(old, new) && flips(new, old), "{old} / {new}");
        }
        for (old, new) in [
            ("아직 결제 안 했어요.", "아직 결제하지 않았습니다."),
            ("오늘은 못 나가.", "오늘은 나가기 어렵습니다."),
            ("음식은 안 됩니다. 물은 됩니다.", "물은 됩니다. 음식은 안 됩니다."),
            ("그게 되겠냐고 했어.", "그게 될지 모르겠어."),
            ("걱정하지 마.", "걱정 마."),
            ("값이 늘 오르는 건 아니래.", "값이 늘 오르지는 않아."),
            ("다 끝난 건 아니에요.", "다 끝나지는 않았습니다."),
            ("오늘은 못 와요.", "오늘은 올 수 없습니다."),
            ("그 의견에는 동의하지 않아요.", "그 의견에는 동의할 수 없습니다."),
            ("그 약속은 지킬 수 없어.", "그 약속은 지키기 어렵습니다."),
        ] {
            assert!(!flips(old, new) && !flips(new, old), "{old} / {new}");
        }
    }

    #[test]
    fn an_order_turns_only_what_it_names() {
        let obeys = |order: &str, old: &str, new: &str| obeys(&words(order), &words(old), &words(new), false);
        let class = "내일 수업은 있습니다. 숙제는 안 내도 됩니다.";
        assert_eq!(obeys("수업이 없다고 바꿔", class, "내일 수업은 없습니다. 숙제는 안 내도 됩니다."), Some(true));
        assert_eq!(obeys("수업이 없다고 바꿔", class, "내일 수업은 없습니다. 숙제는 내야 합니다."), Some(false));
        assert_eq!(obeys("수업이 없다고 바꿔", class, "내일 수업은 있습니다. 숙제는 안 내도 됩니다."), Some(false));
        assert_eq!(obeys("더 공손하게 바꿔 줘", "약속은 바꾸지 않을게.", "약속은 바꾸겠습니다."), None);
    }
}
