//! 회의에서 정하거나, 맡거나, 미룬 것으로 보이는 말을 찾는다. 회의록에 넣을지는 사용자가 정한다.
//!
//! 언어 모델은 정했다가 바꾼 것과 농담을 잘 가리지 못해 쓰지 않는다. 우리말은 정하거나 맡는 말의 끝이 뚜렷하므로("그걸로 해요",
//! "제가 할게요") 말끝으로 찾는다. 빠뜨리는 것보다 많이 보여 주는 쪽을 택한다. 다른 언어의 글에서는 찾지 못한다.

use std::collections::{HashMap, HashSet};

use crate::{
    refine::words::is_hangul,
    rewrite::facts::{self, Value},
};

/// 한 시간에 보여 주는 후보의 수. 더 보여 줘도 담는 것은 늘지 않고 틀린 것만 늘었다.
const AN_HOUR: u64 = 90;

/// 뜻이 있는 낱말이 이보다 적으면 그 말만으로는 무엇인지 알기 어렵다. "네, 세 개 알아볼게요."
const CLEAR: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// 정한 것.
    Decided,
    /// 할 일.
    Task,
    /// 미룬 것.
    Later,
}

/// 한 사람이 이어서 한 말.
#[derive(Clone, Copy, Debug)]
pub struct Line<'a> {
    pub speaker: Option<i32>,
    pub text: &'a str,
}

/// 뒤에서 달라진 값의 종류.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Changed {
    Date,
    Time,
    Money,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// 몇 번째 말인지.
    pub line: usize,
    pub kind: Kind,
    /// 바로 앞의 말과 함께 봐야 무엇인지 아는지 여부.
    pub unclear: bool,
    /// 뒤에서 같은 것의 다른 값을 말했으면 그 종류와, 그 말이 몇 번째인지. 바뀌었다는 뜻은 아니다.
    pub changed: Option<(Changed, usize)>,
}

/// `length_ms` 동안 한 말에서 회의록에 넣을 만한 것. 말한 차례대로다.
pub fn candidates(lines: &[Line], length_ms: u64) -> Vec<Candidate> {
    let said: Vec<Said> = lines.iter().map(|line| Said::new(line.text)).collect();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    said.iter().flat_map(|said| &said.nouns).for_each(|noun| *seen.entry(noun).or_default() += 1);
    // 회의 내내 나오는 낱말은 같은 일인지 알려 주지 않는다.
    let is_rare = |noun: &str| seen[noun] * 5 < lines.len().max(15);

    let kinds: Vec<Option<Kind>> = said.iter().map(Said::kind).collect();
    let mut found: Vec<(i32, Candidate)> = Vec::new();
    for (line, kind) in kinds.iter().enumerate().filter_map(|(line, kind)| Some((line, (*kind)?))) {
        let now = &said[line];
        let related = |later: &Said| later.revises || now.nouns.intersection(&later.nouns).any(|noun| is_rare(noun));
        let changed = (line + 1..lines.len())
            .filter(|&later| kinds[later].is_some() || said[later].revises)
            .filter(|&later| kind != Kind::Later && related(&said[later]))
            .find_map(|later| Some((now.differs(&said[later])?, later)));
        let handed = kind == Kind::Task
            && (line + 1..lines.len()).any(|later| {
                let shared = now.nouns.intersection(&said[later].nouns).filter(|noun| is_rare(noun)).count();
                kinds[later] == Some(Kind::Task) && lines[later].speaker != lines[line].speaker && shared > 1
            });
        let unclear = now.nouns.len() < CLEAR;
        let worth = now.worth(kind) - 3 * i32::from(changed.is_some() || handed) - i32::from(unclear);
        found.push((worth, Candidate { line, kind, unclear: unclear && line > 0, changed }));
    }
    let most = (length_ms * AN_HOUR).div_ceil(3_600_000) as usize;
    // 짧은 회의에서도 몇 개는 보여 준다.
    if found.len() > most.max(5) {
        found.sort_by_key(|(worth, candidate)| (-worth, candidate.line));
        found.truncate(most.max(5));
        found.sort_by_key(|(_, candidate)| candidate.line);
    }
    found.into_iter().map(|(_, candidate)| candidate).collect()
}

/// 말 하나를 견주기 쉽게 나눈 것.
struct Said {
    /// 물음과 군말을 뺀 글. 낱말 사이는 빈칸 하나다.
    plain: String,
    /// 조사를 뗀 낱말. 대답, 가리키는 말, 말끝은 없다.
    nouns: HashSet<String>,
    values: Vec<(Changed, i64)>,
    /// 기한이나 수를 말했는지 여부.
    exact: bool,
    /// 앞에서 정한 것을 바꾸는 말인지 여부.
    revises: bool,
}

/// 말끝을 찾을 때 건너뛰는 낱말. 글에서는 지우지 않는다. 지우는 자동 포맷의 간투어는 뜻이 있는지까지 가리므로 여기와 다르다.
const FILLERS: [&str; 8] = ["그러니까", "이제", "약간", "뭐", "좀", "음", "어", "그"];

const IDLE: [&str; 31] = [
    "네",
    "예",
    "아",
    "응",
    "그럼",
    "그러면",
    "그래",
    "그래요",
    "그건",
    "그거",
    "그걸",
    "이거",
    "이건",
    "저는",
    "제가",
    "내가",
    "나는",
    "저",
    "제",
    "우리",
    "아니",
    "좋아요",
    "좋습니다",
    "맞아요",
    "알겠습니다",
    "같이",
    "하고",
    "그렇게",
    "그때",
    "오늘은",
    "가요",
];

impl Said {
    fn new(text: &str) -> Self {
        let kept: Vec<&str> = text.split_whitespace().filter(|word| !FILLERS.contains(word)).collect();
        let mut plain = String::new();
        let mut from = 0;
        for (at, word) in kept.iter().enumerate() {
            let ends = word.ends_with(['.', '?', '!', '…']);
            if ends || at + 1 == kept.len() {
                if !word.ends_with('?') {
                    plain.extend(kept[from..=at].iter().flat_map(|word| [word, " "]));
                }
                from = at + 1;
            }
        }
        let words = facts::words(text);
        let nouns = words.iter().filter(|word| !is_ending(&word.core)).map(|word| word.stem());
        let nouns = nouns.filter(|noun| noun.chars().nth(1).is_some() && !IDLE.contains(noun)).map(str::to_owned);
        let found = facts::facts(&words);
        let value = |fact: &facts::Fact| match &fact.value {
            // "3일 동안"의 단위는 "일간"이다. 달을 말하지 않은 날짜는 "일"이다.
            Value::Number { value, unit } if matches!(unit.as_str(), "날짜" | "일") => Some((Changed::Date, *value)),
            Value::Number { value, unit } if unit == "원" => Some((Changed::Money, *value)),
            Value::Time { minutes, .. } => Some((Changed::Time, minutes % 720)),
            _ => None,
        };
        let soon = ["까지", "오늘", "내일", "이번 주", "다음 주", "요일"];
        Self {
            exact: !found.is_empty() || soon.iter().any(|word| text.contains(word)),
            values: found.iter().filter_map(value).collect(),
            revises: ["바꿔", "바꿀", "고칠게", "고쳤", "지우고", "없던"].iter().any(|word| plain.contains(word)),
            nouns: nouns.collect(),
            plain,
        }
    }

    fn has(&self, words: &[&str]) -> bool {
        words.iter().any(|word| self.plain.contains(word))
    }

    /// `first` 바로 뒤의 낱말이 `second` 가운데 하나로 시작하는지 여부.
    fn follows(&self, first: &[&str], second: &[&str]) -> bool {
        let words: Vec<&str> = self.plain.split(' ').collect();
        words.windows(2).any(|pair| {
            first.iter().any(|end| pair[0].ends_with(end)) && second.iter().any(|start| pair[1].starts_with(start))
        })
    }

    fn kind(&self) -> Option<Kind> {
        if self.puts_off() {
            Some(Kind::Later)
        } else if self.settles() || self.exact && self.agrees() {
            Some(Kind::Decided)
        } else if self.promises() || self.assigns() {
            Some(Kind::Task)
        } else {
            None
        }
    }

    fn puts_off(&self) -> bool {
        let passes = self.follows(&[""], &["넘어가고", "넘어가죠", "넘어가요"]) && !self.has(&["안 넘어가"]);
        passes
            || self.has(&["남겨 둘", "남겨둘", "안 정", "못 정", "정하지 말고"])
            || self.follows(&["다음"], &["모임", "회의", "번에"])
            || self.has(&["다음 주 회의"])
            || self.follows(&["다시"], &["얘기", "이야기", "논의"])
            || self.follows(&["나중에"], &["해", "하", "정", "얘기"])
            || self.follows(&["끝나고", "다녀와서", "되면", "보고"], &["정", "얘기", "다시", "봐"])
    }

    /// "그걸로 해요", "빼고 가요"처럼 정하는 말인지 여부.
    fn settles(&self) -> bool {
        let chosen = ["해요", "하죠", "합시다", "가요", "바꿔요", "바꿀게", "하고", "할게요", "해.", "해,"];
        let orders = ["빼요.", "팔아요.", "사요.", "시켜요.", "써요."];
        self.follows(&["로"], &chosen)
            || self.has(&["하기로", "빼고 가요", "포기할게", "안 되겠어요"])
            || self.follows(&["기로"], &["했", "해", "하"])
            || self.has(&["는 안 돼요", "은 안 돼요", "대로 가요"])
            || self.plain.split(' ').any(|word| orders.contains(&word))
    }

    /// 값을 말하며 받아들이는 말인지 여부.
    fn agrees(&self) -> bool {
        self.has(&[
            "좋아요",
            "좋습니다",
            "그래요",
            "오케이",
            "걸로",
            "하자",
            "불러요",
            "마감해",
            "앉혀",
            "적어 주세요",
            "적었",
        ]) || self.follows(&["면"], &["된다", "돼요", "됩니다"])
    }

    /// "올릴게요", "맡겠습니다"처럼 스스로 하겠다는 말인지 여부.
    fn promises(&self) -> bool {
        self.plain.split(' ').any(|word| {
            let word = word.trim_end_matches(['.', ',', '!', '~']);
            let will = word.strip_suffix("게요").or_else(|| word.strip_suffix('게')).is_some_and(ends_with_rieul);
            let formal =
                word.strip_suffix("겠습니다").is_some_and(|verb| !verb.ends_with(['르', '되', '좋', '있', '알']));
            will || formal
        })
    }

    /// 남에게 맡기거나 부탁하는 말인지 여부.
    fn assigns(&self) -> bool {
        let named = self.plain.split(' ').any(|word| ["씨", "씨가", "씨는", "씨로", "님이", "님께서"].contains(&word));
        named && self.has(&["주세요", "주시고", "맡는", "맡기", "맡아", "고칠게"])
            || self.follows(&["봐", "해", "있어"], &["주세요"]) && self.nouns.len() > 1
    }

    /// 회의를 진행하거나 인사하는 말, "~하면 제가"처럼 정해지지 않은 말인지 여부.
    fn is_talk(&self) -> bool {
        let hypothetical = self.plain.split(' ').zip(self.plain.split(' ').skip(1)).any(|(first, second)| {
            second == "제가" && first.ends_with('면') && !matches!(first, "그러면" | "그럼" | "아니면")
        });
        hypothetical
            || self.has(&[
                "시작할게",
                "말씀드리겠",
                "알겠습니다.",
                "일어나겠",
                "적으면서",
                "전할게요",
                "따라갈게",
                "반대하지",
            ])
    }

    fn worth(&self, kind: Kind) -> i32 {
        2 * i32::from(kind == Kind::Later)
            + 2 * i32::from(self.exact)
            + 2 * i32::from(self.settles() || self.promises() || self.assigns())
            - 4 * i32::from(self.is_talk())
    }

    /// `later`에서 달라진 값의 종류. 같은 값도 함께 말했으면 달라진 것으로 보지 않는다.
    fn differs(&self, later: &Said) -> Option<Changed> {
        self.values.iter().find_map(|&(kind, value)| {
            let mut others =
                later.values.iter().filter(|(other, _)| *other == kind).map(|(_, other)| *other).peekable();
            others.peek()?;
            let near = |other: i64| kind != Changed::Money || value * 2 < other * 5 && other * 2 < value * 5;
            let others: Vec<i64> = others.collect();
            (!others.contains(&value) && others.into_iter().any(near)).then_some(kind)
        })
    }
}

/// 받침이 ㄹ인 글자로 끝나는지 여부. "할", "올릴"
fn ends_with_rieul(word: &str) -> bool {
    word.chars().last().is_some_and(|last| is_hangul(last) && (last as u32 - 0xac00) % 28 == 8)
}

/// 일의 이름이 아니라 말을 맺거나 잇는 낱말인지 여부.
fn is_ending(word: &str) -> bool {
    ["게", "게요", "니다", "세요", "어요", "아요", "해요", "네요", "까요", "죠", "고요", "거든요", "는데", "는데요"]
        .iter()
        .any(|end| word.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600_000;

    /// 두 사람이 번갈아 말한 것으로 둔다.
    fn find(texts: &[&str]) -> Vec<Candidate> {
        let line = |(i, &text): (usize, &&'static str)| Line { speaker: Some(i as i32 % 2), text };
        let texts: Vec<&'static str> = texts.iter().map(|text| &*String::leak((*text).to_owned())).collect();
        candidates(&texts.iter().enumerate().map(line).collect::<Vec<_>>(), HOUR)
    }

    fn kind(text: &str) -> Option<Kind> {
        find(&[text]).first().map(|candidate| candidate.kind)
    }

    #[test]
    fn the_end_of_a_sentence_tells_what_was_settled() {
        for (text, expected) in [
            ("그럼 장소는 시청 앞으로 해요.", Kind::Decided),
            ("간판은 그대로 쓰기로 했어요.", Kind::Decided),
            ("그럼 초대장에서 사진은 빼요.", Kind::Decided),
            ("12시부터 2시, 좋습니다.", Kind::Decided),
            ("명단은 제가 내일까지 정리할게요.", Kind::Task),
            ("현수막은 제가 주문하겠습니다.", Kind::Task),
            ("마이크는 지우 씨가 챙겨 주세요.", Kind::Task),
            ("기념품은 다음 모임에서 정해요.", Kind::Later),
            ("그건 예산 나온 거 보고 다시 얘기해요.", Kind::Later),
        ] {
            assert_eq!(kind(text), Some(expected), "{text}");
        }
    }

    #[test]
    fn questions_and_small_talk_are_left_out() {
        for text in [
            "장소는 시청 앞으로 할까요?",
            "명단은 누가 정리해요?",
            "어제 비가 정말 많이 왔어요.",
            "저는 배가 불러서 안 넘어가요.",
            "잘 모르겠습니다.",
            "Let's meet at noon.",
            "",
        ] {
            assert_eq!(kind(text), None, "{text}");
        }
    }

    #[test]
    fn a_later_value_of_the_same_thing_is_told() {
        let found = find(&[
            "공연 날짜는 5월 3일로 해요.",
            "입장료는 8천 원으로 해요.",
            "그날 공연장이 쉰대요.",
            "그럼 공연 날짜는 5월 10일로 바꿔요.",
            "네, 5월 10일로 적었어요.",
            "입장료는 그대로 8,000원으로 해요.",
        ]);
        let changed: Vec<_> = found.iter().map(|candidate| (candidate.line, candidate.changed)).collect();
        assert_eq!(changed[..2], [(0, Some((Changed::Date, 3))), (1, None)]);
        assert!(changed[2..].iter().all(|(_, changed)| changed.is_none()), "{changed:?}");
        // 다른 일의 값이다.
        let apart = find(&["간식비는 3만 원으로 해요.", "현수막은 4만 원으로 해요."]);
        assert!(apart.iter().all(|candidate| candidate.changed.is_none()), "{apart:?}");
    }

    #[test]
    fn a_short_answer_needs_what_was_said_before() {
        let found =
            find(&["의자는 스무 개쯤 빌려야겠네요.", "네, 그건 제가 할게요.", "현수막 문구는 제가 내일 보낼게요."]);
        let unclear: Vec<_> = found.iter().map(|candidate| (candidate.line, candidate.unclear)).collect();
        assert_eq!(unclear, [(1, true), (2, false)]);
        // 앞에 한 말이 없다.
        assert!(!find(&["제가 할게요."])[0].unclear);
    }

    #[test]
    fn a_long_list_keeps_the_clearest_in_the_order_they_were_said() {
        let mut texts = vec!["줄 서면 제가 번호표를 나눠 줄게요."; 40];
        texts[7] = "포스터는 제가 금요일까지 붙일게요.";
        texts[31] = "뒤풀이 장소는 다음 모임에서 정해요.";
        let lines: Vec<Line> = texts.iter().map(|text| Line { speaker: None, text }).collect();
        // 10분에는 15개까지다.
        let found: Vec<usize> = candidates(&lines, HOUR / 6).iter().map(|candidate| candidate.line).collect();
        assert_eq!(found.len(), 15);
        assert!(found.is_sorted() && found.contains(&7) && found.contains(&31), "{found:?}");
        assert_eq!(candidates(&lines[..1], 0).len(), 1);
    }
}
