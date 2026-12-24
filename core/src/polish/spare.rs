//! 빼도 되는 묶음인지 정한다.

use std::{cell::RefCell, collections::HashMap};

use super::parts::Part;
use crate::{
    refine::{
        Kind, Rules, refine,
        words::{is_hangul, may_end_clause, same_josa},
    },
    rewrite::{check::kind, facts::Value},
};

/// 한 번에 빼는 가장 긴 묶음. 문장을 넘어 길게 빼는 것은 다듬기가 아니다.
const LONGEST: usize = 16;

pub struct Spare {
    known: Vec<(usize, usize)>,
    /// 뜻이 거의 없는 말까지 뺄 수 있는지 여부.
    pub wide: bool,
    /// 자리마다 [`Spare::reach`]의 결과.
    reached: RefCell<HashMap<usize, Vec<bool>>>,
}

/// 고쳐 말한다고 알리는 말. 앞에서 말이 끊겨야 하는 것은 `true`다.
#[rustfmt::skip]
const CUES: [(&[&str], bool); 48] = [
    (&["아", "죄송"], true), (&["아", "죄송합니다만"], true), (&["앗", "죄송합니다"], true), (&["앗", "죄송해요"], true), (&["앗", "죄송"], true), (&["앗", "미안"], true), (&["앗", "아니"], true), (&["아니", "죄송"], true), (&["아이고", "죄송합니다"], true), (&["죄송"], true), (&["미안"], true), (&["아", "미안해"], true), (&["아", "미안해요"], true),
    (&["아니", "아니"], false), (&["아", "아니"], false), (&["아니", "참"], true), (&["아니", "죄송합니다"], true), (&["아니", "죄송해요"], true),
    (&["아니", "미안"], true), (&["아니"], false), (&["아", "아니다"], true), (&["아니다"], true), (&["아니지"], true), (&["아", "죄송합니다"], true), (&["아", "죄송해요"], true),
    (&["아", "미안"], true), (&["죄송합니다"], true), (&["죄송해요"], true), (&["정정"], true), (&["정정할게요"], true), (&["정정합니다"], true),
    (&["잘못", "말했다"], true), (&["잘못", "말했네"], true), (&["잘못", "말했네요"], true), (&["잘못", "말했어요"], true), (&["no", "wait"], true),
    (&["wait", "no"], true), (&["actually", "no"], true), (&["no", "sorry"], true), (&["no"], true), (&["wait"], true), (&["oh", "sorry"], true),
    (&["sorry"], true), (&["actually"], true), (&["i", "mean"], true), (&["scratch", "that"], true), (&["いや"], true), (&["じゃなくて"], true),
];

/// 소리일 뿐이어서 말 사이가 끊겼으면 어디에 있어도 뺄 수 있는 말.
#[rustfmt::skip]
const SOUNDS: [&str; 18] = [
    "음", "으음", "음음", "어", "어어", "으", "um", "umm", "uh", "uhm", "erm", "hmm", "えーと", "えっと", "えー", "えーっと", "あのー", "んー",
];

/// 뜻이 있는 말로도 쓰지만, 소리일 뿐인 말의 바로 옆에서는 말을 고르는 것인 낱말.
const PAUSES: [&str; 8] = ["그", "저기", "이제", "뭐", "막", "그러니까", "그니까", "あの"];

/// 조사가 붙은 것처럼 보이지만 되풀이해서 뜻을 나타내는 말.
#[rustfmt::skip]
const DOUBLED: [&str; 44] = [
    "언제나", "너무나", "너무나도", "진실로", "때때로", "아이고", "집집마다", "사이사이에", "쌍쌍이", "당신은",
    "바로", "따로", "새로", "서로", "별로", "많이", "같이", "높이", "깊이", "굳이", "일일이", "가까이", "멀리", "빨리", "천천히", "하나", "나도", "너도",
    "누가", "누구는", "길이", "거의", "정말로", "진짜로", "실제로", "절대로", "스스로", "차례로", "다시는", "참으로", "날로", "줄줄이", "이리", "저리",
];

/// 되풀이해도 뜻이 더해지지 않는 말.
#[rustfmt::skip]
const PLAIN: [&str; 23] = [
    "오늘", "내일", "어제", "모레", "지금", "나", "너", "우리", "저희", "제가", "내가", "네가", "저는", "나는", "그리고", "그래서", "그런데", "근데",
    "하지만", "the", "a", "i", "we",
];

impl Spare {
    pub fn new(said: &str, parts: &[Part]) -> Self {
        let rules = Rules { notation: false, layout: false, ..Rules::ALL };
        let mut known = Vec::new();
        for edit in refine(said, &[], None, rules).edits {
            if !matches!(edit.kind, Kind::Filler | Kind::Repeat | Kind::Repair) {
                continue;
            }
            let inside = |part: &&Part| part.start >= edit.start && part.end <= edit.end;
            let from = parts.iter().position(|part| inside(&part));
            if let Some(from) = from {
                known.push((from, from + parts[from..].iter().take_while(|part| inside(part)).count()));
            }
        }
        Self { known, wide: false, reached: RefCell::default() }
    }

    /// `from`부터 `to` 앞까지를 통째로 빼도 되는지 여부.
    pub fn explains(&self, parts: &[Part], from: usize, to: usize) -> bool {
        // 고쳐 말한 뒤의 말은 뺄 수 없다. "화요일에 보자. 아니 수요일."을 "화요일에 보자."로 줄이면 잘못 말한 요일이 남는다. 까닭이
        // 무엇이든 신호가 든 묶음은 신호로 끝나야 한다.
        if parts[from..to].iter().any(signals) && cue(parts, from, to).is_none() {
            return false;
        }
        // 같은 자리를 여러 번 물으므로 한 번만 계산한다. 되풀이가 많은 글에서 몇 초씩 걸렸다.
        let mut known = self.reached.borrow_mut();
        let open = known.entry(from).or_insert_with(|| self.reach(parts, from));
        open.get(to - from).copied().unwrap_or(false)
    }

    /// `from`부터 낱말 몇 개까지를 통째로 빼도 되는지. 첫째 칸은 하나도 빼지 않은 것이다.
    fn reach(&self, parts: &[Part], from: usize) -> Vec<bool> {
        let to = parts.len().min(from + LONGEST);
        let mut open = vec![false; to - from + 1];
        open[0] = true;
        for at in from..to {
            if !open[at - from] {
                continue;
            }
            for (_, end) in self.known.iter().filter(|(start, end)| *start == at && *end <= to) {
                open[end - from] = true;
            }
            let part = &parts[at];
            // 문장의 맨 앞의 "어"는 대답이거나 놀란 소리일 수 있다. 그때는 규칙을 따른다.
            let fresh = at > from || at > 0 && parts[at - 1].paused && !parts[at - 1].ends;
            // 이미 말을 고르던 중이면 끊지 않아도 소리다. "그 음 제 생각에는"
            if SOUNDS.contains(&part.key.as_str()) && (part.paused && fresh || at > from) {
                open[at + 1 - from] = true;
            }
            if self.murmurs(parts, at, from) || self.wide && pads(parts, at, from) {
                open[at + 1 - from] = true;
            }
            for len in 1..=(to - at).min(6) {
                if repeated(parts, at, len) {
                    open[at + len - from] = true;
                }
            }
            for end in at + 1..=to {
                if repaired(parts, at, end) {
                    open[end - from] = true;
                }
            }
        }
        open
    }

    /// `at`의 낱말이 말을 고르느라 낸 소리인지 여부.
    fn murmurs(&self, parts: &[Part], at: usize, from: usize) -> bool {
        let part = &parts[at];
        let key = part.key.as_str();
        let sound = |at: usize| parts.get(at).is_some_and(|part| SOUNDS.contains(&part.key.as_str()));
        // "신청은 홈페이지에서 어 하시면 됩니다". "높은 음", "모음 어"는 소리의 이름이다.
        let opens = at == 0 || parts[at - 1].ends;
        // "양과 음", "높은 음"의 "음"은 소리의 이름이다.
        let led = |part: &Part| {
            !part.stem().is_empty() && ["에", "에서", "을", "를", "가", "로", "으로"].contains(&part.josa())
        };
        // "어"는 이름으로 쓰는 일이 드물다. "글자는 어 맞아요"의 "어"는 글자다.
        let free = |part: &Part| {
            let named = ["글자", "모음", "발음", "받침", "소리"].iter().any(|word| part.key.starts_with(word));
            // "아 다르고 어 다르다", "아 어 오 우"
            let next = parts.get(at + 1).map_or("", |part| part.key.as_str());
            let vowels = part.key.chars().count() == 1
                || next.starts_with("다르")
                || next.starts_with("달라")
                || next.chars().count() == 1;
            !named
                && !vowels
                && (!part.josa().is_empty() || may_end_clause(&part.key) || matches!(part.value, Some(Value::Day(_))))
        };
        // "어 그 음 우체국이". "어 그 사람 왔어"의 "어"는 대답일 수 있다.
        let begins = opens && SOUNDS.contains(&key) && parts.get(at + 1).is_some_and(hesitates) && sound(at + 2);
        // "그 뭐냐 충전기 어디 뒀어?"
        let seeks = |at: usize| {
            parts
                .get(at)
                .is_some_and(|part| ["뭐냐", "뭐지", "뭐더라", "뭐였지"].contains(&part.key.as_str()) && !part.ends)
                && parts.get(at + 1).is_some_and(|next| !next.key.starts_with(['묻', '물', '하', '했', '라', '고']))
                && parts.len() > at + 2
        };
        let searches =
            ["그", "저기"].contains(&key) && seeks(at + 1) || at > from && seeks(at) && hesitates(&parts[at - 1]);
        let inside =
            begins || searches || !opens && (key == "음" && led(&parts[at - 1]) || key == "어" && free(&parts[at - 1]));
        // "에 다음 주부터는"
        let start = opens
            && at + 1 < parts.len()
            && (key == "에" && parts[at + 1].value.is_some()
                || part.paused && ["えーと", "えっと", "えー", "えーっと", "あのー"].contains(&key));
        // "저 그 음"은 모두 말을 고르는 소리이고, "저 그 어제 산"의 "그"는 때를 가리킬 수 없다. "저 그 사람 알아요"는 아니다.
        let chain = |at: usize| (at..parts.len().min(at + 3)).take_while(|&at| hesitates(&parts[at])).last();
        let ahead = chain(at).is_some_and(|last| {
            (at..=last + 1).any(|at| at > 0 && sound(at))
                || last > at && parts.get(last + 1).is_some_and(|part| matches!(part.value, Some(Value::Day(_))))
        });
        // "저 저 가방 살래요"의 뒤의 "저"는 가방을 가리킨다.
        // "이 음 저 음"
        // "어 그 사람 왔어"의 "그"는 사람을 가리킨다.
        let timed = parts.get(at + 1).is_some_and(|part| matches!(part.value, Some(Value::Day(_))));
        let paired = at == from && at > 0 && sound(at - 1);
        let beside = !paired && hesitates(part) && (ahead || at > from && parts[at - 1].key != part.key && timed)
            || PAUSES.contains(&key) && key == "あの" && part.paused
            || key == "その" && part.paused && at > from;
        inside || start || beside
    }

    /// `from`부터 `at` 앞까지를 고쳐 말한 것으로 뺐을 때, 새 말이 물려받는 조사. "세 시에, 아니 네 시"
    pub fn inherited(&self, parts: &[Part], from: usize, at: usize) -> Option<String> {
        let (new, cue) = (parts.get(at)?, cue(parts, from, at)?);
        let old = &parts[cue - 1];
        let same = kind(old.value.as_ref()?) == kind(new.value.as_ref()?);
        (same && new.josa().is_empty() && !old.josa().is_empty() && !old.asks).then(|| old.josa().to_owned())
    }
}

/// 빼도 뜻이 달라지지 않는 군말인지 여부. 다른 뜻으로도 쓰는 말은 그렇게 읽힐 수 없는 자리에서만 고른다.
fn pads(parts: &[Part], at: usize, from: usize) -> bool {
    const LOOSE: [&str; 8] = ["아", "그", "저기", "이제", "뭐", "좀", "약간", "그러니까"];
    let key = parts[at].key.as_str();
    let next = parts.get(at + 1);
    let opens = at == 0 || parts[at - 1].ends || at > from;
    let beside = |part: Option<&Part>| part.is_some_and(|part| LOOSE.contains(&part.key.as_str()));
    let before = at.checked_sub(1).map(|at| &parts[at]);
    match key {
        _ if next.is_none() || parts[at].asks => false,
        // "좀 더 싼 거"
        "좀" => true,
        // "아 다르고 어 다르다", "아 어 오 우"
        "아" => {
            (at == 0 || at > from)
                && next.is_some_and(|next| {
                    !["다르", "자", "소리", "발음", "맞"].iter().any(|word| next.key.starts_with(word))
                        && !["어", "오", "우", "으", "이"].contains(&next.key.as_str())
                })
        }
        // "비 온대. 그러니까 우산 챙겨"의 "그러니까"는 까닭을 잇는다.
        "그러니까" | "그니까" | "so" => at == 0 || at > from && from == 0,
        // "저기 앉아"의 "저기", "이제 가자"의 "이제"는 뜻이 있다.
        // "아 저기 앉아", "저기 약간 남은 거"의 "저기"는 곳을 가리킨다. 군말이 이어지다가 "보고서를"처럼 할 말이 나올 때만 뺀다.
        "저기" => {
            let mut rest =
                parts[at + 1..].iter().skip_while(|part| LOOSE.contains(&part.key.as_str()) || part.key == "막");
            let told = rest.next().is_some_and(|part| ["이", "가", "을", "를"].contains(&part.josa()));
            opens && told && (beside(next) || parts[at].paused)
        }
        "이제" | "약간" => beside(next) || beside(before) || opens && parts[at].paused,
        // "뭐 먹을래"의 "뭐"는 묻는 말이다. 뒤에 "배송이"처럼 조사가 붙은 말이 오면 그렇게 읽을 수 없다.
        "뭐" => next.is_some_and(|next| ["이", "가", "은", "는"].contains(&next.josa())),
        // "그게 문이 안 열리는 게 아니라"
        // "드리고 싶은 말씀은 뭐냐면 그 계약을"
        "뭐냐면" | "뭐냐하면" => at > 0,
        "막" => at > from,
        "그게" => {
            // "그게 사실이 아니라고"의 "그게"는 "아니다"의 주어다.
            let denied = parts.get(at + 2).is_some_and(|part| {
                ["아니", "아닌", "맞", "되", "될", "된"].iter().any(|word| part.key.starts_with(word))
            });
            opens && !denied && next.is_some_and(|next| ["이", "가"].contains(&next.josa()))
        }
        // "we could like, move it"
        "like" => {
            let modal = |part: &Part| {
                ["could", "can", "should", "would", "might", "maybe", "just"].contains(&part.key.as_str())
            };
            parts[at].paused && before.is_some_and(modal)
        }
        _ => false,
    }
}

/// `at`부터 낱말 `len`개를 바로 뒤에서 똑같이 다시 말했는지 여부. 강조하느라 되풀이하는 말은 아니다.
fn repeated(parts: &[Part], at: usize, len: usize) -> bool {
    let Some(second) = parts.get(at + len..at + 2 * len) else { return false };
    let first = &parts[at..at + len];
    let (last, again) = (&first[len - 1], &second[len - 1]);
    // "온라인으로 온라인으로만", "정상이고 정상이고요"
    // "荷物は、荷物は明日届きます"
    let japanese = len == 1
        && last.paused
        && last.key.chars().count() > 2
        && last.key.ends_with(['は', 'が', 'を', 'に', 'で', 'も']);
    if japanese && again.key.starts_with(last.key.as_str()) && !first[0].ends {
        return true;
    }
    let longer = again.key.strip_prefix(last.key.as_str()).is_some_and(|rest| {
        rest.is_empty() || last.key.chars().count() > 2 && ["만", "는", "도", "요"].contains(&rest)
    });
    let same = first[..len - 1].iter().zip(second).all(|(a, b)| a.key == b.key) && longer;
    // "생일 선물은. 생일 선물은 책으로 하자"의 마침표는 말을 맺은 것이 아니라 쉬었다가 다시 말한 것이다.
    let hangs = |part: &Part| {
        !part.asks && !part.josa().is_empty() && !may_end_clause(&part.key) && part.key.contains(is_hangul)
    };
    let stops = first.iter().enumerate().any(|(at, part)| part.ends && !(at + 1 == len && hangs(part)));
    if !same || stops {
        return false;
    }
    // "사랑이 사랑이 아닌 거야"의 뒤의 말은 "아니다"의 보어다. "이 책 이 책 모두"는 하나씩 가리킨 말이다.
    let after = parts.get(at + 2 * len).map_or("", |part| part.key.as_str());
    if after == "다" || ["아니", "아닌", "아닐", "모두", "전부", "둘"].iter().any(|word| after.starts_with(word))
    {
        return false;
    }
    // "방 번호는 일공이 일공이"는 번호를 불러 준 것이다.
    let read = |part: &Part| part.key.chars().all(|c| "공영일이삼사오육칠팔구".contains(c));
    if first.iter().any(read) {
        return false;
    }
    let told = |part: &Part| {
        let key = part.key.as_str();
        // "먹어도 먹어도", "사람마다 사람마다", "가다가 가다가"
        let stresses = matches!(part.josa(), "의" | "도" | "마다") || key.ends_with("다가") || key.starts_with("어디");
        let noun = part.value.is_none() && !part.josa().is_empty() && !stresses && !DOUBLED.contains(&key);
        noun && !may_end_clause(key) && part.stem().chars().count() > 1 || PLAIN.contains(&key)
    };
    // "네가 가면 네가 가면", "사랑이 뭔지 사랑이 뭔지"는 힘주어 되풀이한 말이다.
    if len > 1 && last.key.contains(is_hangul) && may_end_clause(&last.key) {
        return false;
    }
    // "in the in the", "we should we should". "I know, I know"는 힘주어 한 말이다.
    const OPENERS: [&str; 19] = [
        "i", "we", "you", "they", "it", "the", "a", "to", "in", "on", "at", "of", "for", "from", "with", "but", "so",
        "if", "this",
    ];
    const SAID: [&str; 9] = ["know", "said", "promise", "see", "swear", "mean", "do", "am", "can"];
    if last.key.is_ascii() && len == 2 {
        return OPENERS.contains(&first[0].key.as_str()) && !SAID.contains(&last.key.as_str()) && !last.paused;
    }
    let moves =
        last.key.ends_with("어서") || last.key.ends_with("아서") || last.key.ends_with("이고") && last.key != "아이고";
    if len == 1 {
        told(last) || moves && last.key.chars().count() > 2
    } else {
        first.iter().any(told) && first.iter().any(|part| part.value.is_none())
    }
}

/// `from`부터 `to` 앞까지가 고쳐 말한 앞부분과 신호로 끝나면, 신호가 시작하는 자리.
fn cue(parts: &[Part], from: usize, to: usize) -> Option<usize> {
    CUES.iter().find_map(|(words, set_off)| {
        // 신호 뒤에 "음"이 더 있을 수 있다.
        let sounds = parts[from..to].iter().rev().take_while(|part| SOUNDS.contains(&part.key.as_str())).count();
        let end = to - sounds;
        let start = end.checked_sub(words.len()).filter(|start| *start > from)?;
        let same = parts[start..end].iter().zip(*words).all(|(part, word)| part.key == *word);
        // "아니 아니"는 앞에서 다룬다.
        let double = words.len() == 1 && start > from + 1 && ["아니", "아"].contains(&parts[start - 1].key.as_str());
        // 전사에는 쉼표가 자주 빠진다. 값을 고쳐 말하며 사과한 것은 끊지 않아도 알 수 있다.
        let clear = !set_off || parts[start - 1].paused || apologizes(&parts[start..end]);
        let weak = apologizes(&parts[start..end]) && !corrects(parts, start, end);
        (same && !double && clear && !weak && !parts[start - 1].asks).then_some(start)
    })
}

/// 앞의 말에 없던 조사가 고친 말에 붙어도 되는 것. "본관, 아니 별관에서"
const FOLLOWS: [&str; 15] =
    ["", "에", "에서", "로", "으로", "을", "를", "이", "가", "은", "는", "한테", "에게", "랑", "이랑"];

/// `from`부터 `to` 앞까지가 "세 시, 아니"처럼 뒤에서 고쳐 말한 앞부분과 신호인지 여부.
fn repaired(parts: &[Part], from: usize, to: usize) -> bool {
    // 무엇으로 할지 정하지 않은 말이다. "세 시에 갈까 아니 네 시에 갈까 고민이에요"
    #[rustfmt::skip]
    const OPEN: [&str; 34] = [
        "골고루", "똑같이", "반씩", "번갈", "하나씩", "각각", "정해", "둘",
        "언제든", "내내", "모두", "전부", "다들", "아니면",
        "고민", "모르", "헷갈", "고르", "골라", "선택", "상관", "둘다", "어느", "기억", "궁금", "아무", "왜", "제일", "가장", "양쪽", "maybe", "either",
        "which", "why",
    ];
    let Some(turn) = cue(parts, from, to) else { return false };
    let end = parts[to..].iter().position(|part| part.ends).map_or(parts.len(), |end| to + end + 1);
    if parts[to..end].iter().any(|part| part.key == "다" || OPEN.iter().any(|word| part.key.starts_with(word))) {
        return false;
    }
    let (old, new) = (&parts[from..turn], &parts[to..end]);
    if old.len() > new.len()
        || old.len() > 5
        || old.iter().any(|part| part.ends && !std::ptr::eq(part, &old[old.len() - 1]))
    {
        return false;
    }
    // "1층, 아니 지하 1층에서"
    if let ([was], [place, now, ..]) = (old, new)
        && ["지하", "지상", "본관", "별관", "신관"].contains(&place.key.as_str())
        && let (Some(a), Some(b)) = (&was.value, &now.value)
    {
        return was.paused
            && kind(a) == kind(b)
            && (was.josa().is_empty() || same_josa(was.josa()) == same_josa(now.josa()));
    }
    // 하나만 다르고 나머지는 같아야 한다.
    // "2층 회의실, 아니 3층 회의실로"의 끝은 조사만 붙은 것이다.
    let closes = |a: &Part, b: &Part| old.len() > 1 && std::ptr::eq(a, &old[old.len() - 1]) && a.key == b.stem();
    let mut turned = old.iter().zip(new).filter(|(a, b)| a.key != b.key && !closes(a, b));
    let last = &old[old.len() - 1];
    let (Some((was, now)), None) = (turned.next(), turned.next()) else { return false };
    // "회의가 월요일이야, 아니 화요일이야?"는 둘 가운데 무엇인지 묻는 말이다.
    let predicate = |part: &Part| may_end_clause(&part.key) || part.key.ends_with(['야', '요', '죠', '다']);
    if parts[end - 1].asks && predicate(was) {
        return false;
    }
    // "3시부터 4시, 아니 5시부터 6시까지"는 시작까지 고친 말이다.
    let starts = |part: &Part| matches!(part.josa(), "부터" | "에서");
    if starts(now) && !starts(was) && now.value.is_some() {
        return false;
    }
    // "We sold 3, actually 4 of them broke"의 4는 새 문장의 것이다.
    // 끊지 않고 이어 말한 "3시 아니 4시"는 둘 가운데 고르라는 말일 수 있다. 그때는 규칙을 따른다.
    // "을"과 "를"은 같은 조사다.
    let josa = |part: &Part| same_josa(part.josa()).to_owned();
    let named = is_name(was) && is_name(now) && !parts[end - 1].asks;
    // "밥이 아니 빵이"의 "아니"는 "아니라"일 수 있다. 자리를 나타내는 조사 뒤에서는 그렇게 읽을 수 없다.
    let placed = !matches!(was.josa(), "" | "이" | "가" | "을" | "를" | "은" | "는") && josa(was) == josa(now);
    let bare = named && was.josa().is_empty() && FOLLOWS.contains(&now.josa());
    // "강남에서 아니 종로에서 타도 돼요", "민수에게 아니 지수에게 맡길까?"는 둘 가운데 고르는 말일 수 있다.
    let offers = parts[to..end]
        .windows(2)
        .any(|pair| pair[0].key.ends_with('도') && pair[1].key.starts_with(['돼', '되', '괜']));
    let choice = !last.paused && (offers || parts[end - 1].asks);
    // "그 사람이 미안 내가 잘못했어 하더라고요"의 "미안"은 옮긴 말이다. 값을 고쳐 말한 것만 본다.
    let sorry = apologizes(&parts[turn..to]) && was.value.is_some() && now.value.is_some();
    if choice || !last.paused && !placed && !bare && !sorry {
        return false;
    }
    let english = parts[turn].key.is_ascii();
    if english && (!now.paused && !now.ends || from > 0 && parts[from - 1].key.starts_with("not")) {
        return false;
    }
    if let (Some(a), Some(b)) = (&was.value, &now.value) {
        let named = |value: &Value| !matches!(value, Value::Code(_) | Value::Address(_) | Value::Trend(_));
        // 조사가 새로 붙었으면 자리를 알려 주는 것뿐이어야 한다. "오늘 아니 내일이라도"
        let plain = ["", "에", "에는", "로", "으로", "이", "가", "은", "는", "을", "를"].contains(&now.josa());
        let fits = josa(was) == josa(now) || josa(now).is_empty() || josa(was).is_empty() && plain;
        return kind(a) == kind(b) && named(a) && fits;
    }
    // "two, no, three"
    const COUNTS: [&str; 12] =
        ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    if english {
        return COUNTS.contains(&was.key.as_str()) && COUNTS.contains(&now.key.as_str());
    }
    // "본관, 아니 별관에서"
    let place = josa(was).is_empty() && FOLLOWS.contains(&now.josa()) && named;
    was.value.is_none()
        && now.value.is_none()
        && was.has_letters()
        && (!may_end_clause(&was.key) || is_plain_noun(&was.key))
        && (!josa(was).is_empty() && josa(was) == josa(now) || place)
}

/// 이름을 부르거나 대답하는 말, 가리키는 말이 아닌 명사로 보이는지 여부.
fn is_name(part: &Part) -> bool {
    #[rustfmt::skip]
    const NOT: [&str; 34] = [
        "엄마", "아빠", "여보", "자기", "언니", "오빠", "누나", "선생님", "그래", "글쎄", "맞아", "아니", "진짜", "정말", "그냥", "이것", "그것", "저것", "이거", "그거",
        "저거", "여기", "거기", "저기", "근데", "일단", "사실", "그럼", "아마", "혹시", "조금", "많이", "우선", "이제",
    ];
    let stem = part.stem();
    part.value.is_none()
        && stem.chars().count() > 1
        && stem.chars().all(is_hangul)
        && !NOT.contains(&stem)
        && (!may_end_clause(&part.key) || is_plain_noun(stem))
        && !part.key.ends_with(['은', '는', '한', '운', '던', '히', '게'])
}

/// "하면"처럼 어미로 보이지만 명사인 말인지 여부.
fn is_plain_noun(word: &str) -> bool {
    ["라면", "냉면", "짜장면", "비빔면", "쫄면", "화면", "정면", "후면"].contains(&word)
}

/// 말을 고르면서도 쓰는 낱말인지 여부. "저"는 말하는 사람일 때가 많으므로 혼자서는 보지 않는다.
fn hesitates(part: &Part) -> bool {
    PAUSES.contains(&part.key.as_str()) || part.key == "저"
}

/// 고쳐 말한다는 신호에 사과하는 말이 있는지 여부. "아니 죄송합니다"의 "아니"는 그것만으로 신호이므로 사과로 보지 않는다.
fn apologizes(cue: &[Part]) -> bool {
    let is = |names: &[&str]| cue.iter().any(|part| names.iter().any(|name| part.key.starts_with(name)));
    is(&["죄송", "미안", "sorry"]) && !is(&["아니", "정정", "no", "wait"])
}

/// `start`부터 `end` 앞까지의 사과가 앞의 값을 고쳐 말하는 것인지 여부.
///
/// 사과는 그 자체가 할 말일 때가 더 많다. "오늘은 죄송합니다 내일은 꼭 갈게요"를 "내일은 꼭 갈게요"로 줄이면 사과가 사라진다. 앞뒤가 단위까지
/// 같은 수일 때만 고쳐 말한 것으로 본다.
fn corrects(parts: &[Part], start: usize, end: usize) -> bool {
    let was = &parts[start - 1];
    let Some(now) = parts.get(end) else { return false };
    let counted = |part: &Part| matches!(part.value, Some(Value::Number { .. } | Value::Time { .. }));
    let topic = |part: &Part| matches!(part.josa(), "은" | "는");
    // "8천 원 아 죄송합니다 9천 원". "10분 죄송합니다. 5분 뒤에 가요"는 늦는다고 사과한 말이다.
    let sighs = ["아", "앗", "아이고", "oh"].contains(&parts[start].key.as_str());
    let set_off = was.paused && !parts[end - 1].ends;
    counted(was) && counted(now) && !topic(was) && !topic(now) && (sighs || set_off)
}

/// 고쳐 말한다고 알리는 낱말인지 여부.
fn signals(part: &Part) -> bool {
    const WHOLE: [&str; 9] = ["no", "wait", "sorry", "actually", "scratch", "いや", "じゃなくて", "아참", "잘못"];
    const STARTS: [&str; 5] = ["아니", "정정", "죄송", "미안", "취소"];
    let key = part.key.as_str();
    WHOLE.contains(&key) || STARTS.iter().any(|start| key.starts_with(start))
}
