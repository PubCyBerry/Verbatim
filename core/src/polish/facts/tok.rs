//! 견줄 낱말과, 낱말 하나에서 알 수 있는 뜻의 표시.

use crate::{
    refine::words::{has_hangul, is_hangul, split_josa},
    rewrite::facts::{Value, facts, words},
};

/// 낱말 하나. 수와 단위, 때처럼 값이 되는 말은 여러 낱말이어도 하나로 묶는다.
#[derive(Clone, Debug)]
pub struct Tok {
    pub raw: String,
    /// 부호를 뺀 글자.
    pub core: String,
    pub value: Option<Value>,
    pub line: usize,
    /// 목록의 항목에 있는지 여부.
    pub item: bool,
    /// 줄의 마지막 낱말인지 여부.
    pub last: bool,
    /// 바로 뒤의 부호.
    pub mark: Option<char>,
    /// 부호는 없지만 말끝을 보면 문장을 맺은 것인지 여부. 받아쓴 글에는 마침표가 없을 때가 많다.
    pub ends: bool,
}

/// 목록의 항목이면 앞의 표시를 뺀 글.
pub fn item(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let bullet = ["- ", "* ", "• "].iter().find_map(|mark| line.strip_prefix(mark));
    bullet.or_else(|| {
        let digits = line.find(|c: char| !c.is_ascii_digit()).filter(|at| (1..3).contains(at))?;
        line[digits..].strip_prefix(". ")
    })
}

pub fn read(text: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    for (line, text) in text.lines().enumerate() {
        let (body, is_item) = item(text).map_or((text, false), |body| (body, true));
        let mut words = words(body);
        for i in 1..words.len() {
            // "할 일 세 가지"의 "일 세"는 때가 아니다.
            if words[i].core == "일" && ["할", "한", "하는"].contains(&words[i - 1].core.as_str()) {
                words[i].core.push('은');
            }
        }
        for i in 1..words.len() {
            // "끄지 마시고"는 "커피 마시고"와 다르다.
            if words[i].core.starts_with("마시") && words[i - 1].core.ends_with('지') {
                words[i].core = "말고".to_owned();
            }
        }
        for i in 1..words.len() {
            // "하지 말 것"의 "말"은 "하는 말"과 다르다.
            if words[i].core == "말" && words[i - 1].core.ends_with('지') {
                words[i].core = "말기".to_owned();
            }
        }
        for word in &mut words {
            // "하나만 사"를 `facts`가 1만으로 읽는다.
            if word.core == "하나만" {
                word.core = "하나".to_owned();
            }
            // "페트병 두 개래"도 `facts`가 읽지 못한다.
            if ["개래", "명이래", "장이래", "시래", "병이래", "권이래"].contains(&word.core.as_str()) {
                let kept = word.core.trim_end_matches("이래").trim_end_matches('래').len();
                word.core.truncate(kept);
            }
            // "11만 원임"은 `facts`가 읽지 못한다.
            if ["원임", "명임", "개임", "시임", "분임", "일임"].iter().any(|tail| word.core.ends_with(tail))
            {
                word.core.truncate(word.core.len() - "임".len());
                word.core.push_str("이다");
            }
        }
        let facts = facts(&words);
        let mut at = 0;
        while at < words.len() {
            // "세차"와 "사이다"에는 수가 없다.
            let plain = ["세차", "사이다"].iter().any(|word| words[at].core.starts_with(word));
            let fact = facts.iter().find(|fact| fact.from == at && !plain);
            let to = fact.map_or(at + 1, |fact| fact.to.max(at + 1));
            let raw = words[at..to].iter().map(|word| word.raw).collect::<Vec<_>>().join(" ");
            let core = words[at..to].iter().map(|word| word.core.as_str()).collect::<Vec<_>>().join(" ");
            let mark = raw.trim_end_matches(['"', '\'', ')', '”', '’']).chars().last();
            let core = core.replace('’', "'");
            out.push(Tok {
                value: fact.map(|fact| fact.value.clone()).or_else(|| half(&core)),
                line,
                item: is_item,
                last: to == words.len(),
                mark: mark.filter(|c| ".?!,:;…".contains(*c)),
                raw,
                core,
                ends: false,
            });
            at = to;
        }
    }
    for i in 1..out.len() {
        out[i - 1].ends = out[i - 1].line == out[i].line && out[i - 1].mark.is_none() && out[i - 1].finishes(&out[i]);
    }
    out
}

/// "오전이 낫겠다"처럼 `facts`가 때로 읽지 않는 "오전"과 "오후".
fn half(core: &str) -> Option<Value> {
    let part = ["오전", "오후"].into_iter().find(|part| split_josa(core).0 == *part)?;
    Some(Value::Day(part))
}

/// 마지막 글자의 받침 번호. 한글이 아니면 `None`.
fn final_of(c: char) -> Option<u32> {
    is_hangul(c).then(|| (c as u32 - 0xac00) % 28)
}

impl Tok {
    pub fn josa(&self) -> &str {
        let word = self.core.rsplit(' ').next().unwrap_or_default();
        // "미용실 갔다가"의 "가"도 조사가 아니다. "바다가"와 다르다.
        let went = word.strip_suffix("다가").and_then(|stem| stem.chars().last());
        if went.is_some_and(|c| c == '하' || final_of(c) == Some(20)) {
            return "";
        }
        // "6킬로"의 "로"는 조사가 아니다.
        if word.ends_with("킬로") {
            return "";
        }
        // "9시까지고", "5시부터예요"
        let bare = ["이고요", "고요", "이고", "고", "입니다", "이에요", "예요", "이야", "야", "이다", "요"]
            .iter()
            .find_map(|tail| word.strip_suffix(tail))
            .map(split_josa)
            .filter(|(_, josa)| matches!(*josa, "까지" | "부터"));
        bare.unwrap_or_else(|| split_josa(word)).1
    }

    pub fn stem(&self) -> &str {
        let word = self.core.rsplit(' ').next().unwrap_or_default();
        let josa = if self.josa().is_empty() { "" } else { split_josa(word).1 };
        &self.core[..self.core.len() - josa.len()]
    }

    pub fn stem_is(&self, words: &[&str]) -> bool {
        words.contains(&self.stem())
    }

    pub fn is(&self, words: &[&str]) -> bool {
        words.contains(&self.core.as_str())
    }

    pub fn ends_in(&self, tails: &[&str]) -> bool {
        tails.iter().any(|tail| self.core.ends_with(tail))
    }

    pub fn starts_in(&self, heads: &[&str]) -> bool {
        heads.iter().any(|head| self.core.starts_with(head))
    }

    /// 뒤에 `next`가 이어질 때 이 말로 문장을 맺었는지 여부.
    fn finishes(&self, next: &Tok) -> bool {
        #[rustfmt::skip]
        const LINKS: [&str; 10] = ["는데요", "은데요", "인데요", "서요", "고요", "면요", "는요", "은요", "니까요", "잖아요"];
        #[rustfmt::skip]
        const PLAIN: [&str; 39] = [
            "줘", "하자", "가자", "보자", "먹자", "거야", "이야", "있어", "없어", "같아", "돼", "겠다", "했다", "한다", "는다", "않아", "좋아", "많아", "낫다", "아니다", "맞아", "있지", "구나", "더라", "르다", "비싸다", "크다", "작다", "멀다", "높다", "많다", "좋다", "할래", "갈래", "먹을래", "너라", "마라", "됐다", "어라",
        ];
        if !has_hangul(&self.core)
            || self.ends_in(&LINKS)
            || next.starts_in(&["가지고", "않", "못", "주", "줘", "보이", "봐", "싶", "요"])
        {
            return false;
        }
        if self.ends_in(&["요", "니다", "시오", "죠", "니까"]) {
            return self.level_of(true) == Some(true);
        }
        let promise = self.core.strip_suffix('게').and_then(|rest| rest.chars().last()).and_then(final_of) == Some(8);
        self.value.is_none()
            && (promise || self.ends_in(&PLAIN) || self.past() && self.ends_in(&["어", "다"]) || self.relays())
    }

    /// 부호나 줄로 문장을 맺었는지 여부.
    pub fn stops(&self) -> bool {
        self.last || matches!(self.mark, Some('.' | '?' | '!'))
    }

    /// 말하는 사람이 하겠다는 말인지 여부. "물어볼게"
    pub fn promises(&self) -> bool {
        let end = self.core.trim_end_matches('요').strip_suffix('게').and_then(|rest| rest.chars().last());
        end.and_then(final_of) == Some(8)
    }

    /// 문장이 여기에서 끝났는지 여부.
    pub fn closes(&self) -> bool {
        self.last || self.ends || matches!(self.mark, Some('.' | '?' | '!'))
    }

    /// 하지 않거나 할 수 없다는 말인지 여부.
    pub fn denies(&self) -> bool {
        #[rustfmt::skip]
        const HEADS: [&str; 21] = [
            "않", "못", "금지", "말기", "말고", "말아", "마세요", "마십", "말자", "말라", "말래", "말게", "불가", "아니", "아닌", "아닙", "아님", "아녜", "마라", "말어", "말렴",
        ];
        let joined = self.core.strip_prefix('안').and_then(|rest| rest.chars().next());
        self.is(&["안", "not", "no", "never", "cannot", "without", "마"])
            || self.core.ends_with("n't")
            || self.starts_in(&HEADS)
            || joined.is_some_and(|c| "해했하할한되돼됐될된됩됨".contains(c))
            || ["지마", "지말", "지않", "치않"].iter().any(|word| self.core.contains(word))
    }

    /// 지난 일로 말했는지 여부. "만들었고", "보냄"은 아니다.
    pub fn past(&self) -> bool {
        self.value.is_none()
            && !self.ends_in(&["다가"])
            && self.core.chars().any(|c| final_of(c) == Some(20) && !"있겠".contains(c))
    }

    /// 옮긴 말인지 여부. "맡기래요", "온대"
    pub fn relays(&self) -> bool {
        const WHOLE: [&str; 10] = ["그래", "원래", "노래", "이래", "저래", "거래", "미래", "빨래", "아래", "모래"];
        let word = self.core.trim_end_matches('요');
        let before = |tail: char| word.strip_suffix(tail).and_then(|rest| rest.chars().last());
        word.ends_with("하재")
            || before('래').and_then(final_of).is_some_and(|last| last != 8 && !WHOLE.contains(&word))
            || before('대').is_some_and(|c| matches!(final_of(c), Some(4 | 20)) || "없좋많같않싶".contains(c))
    }

    /// 조건인지 여부. "오면"
    pub fn supposes(&self) -> bool {
        #[rustfmt::skip]
        const NOUNS: [&str; 22] = [
            "소면", "당면", "중면", "도면", "수면", "가면", "생면", "라면", "냉면", "화면", "정면", "측면", "비빔면", "쫄면", "컵라면", "표면", "방면", "장면", "반면", "전면", "후면", "면",
        ];
        let bare = self.core.strip_suffix('은').unwrap_or(&self.core);
        self.is(&["if", "unless"])
            || self.value.is_none() && self.ends_in(&["면", "면요", "면은"]) && !NOUNS.contains(&bare)
    }

    /// 명사의 끝과 겹치지 않아 틀림없이 동사나 형용사인지 여부. "담요", "충전기"는 아니다.
    pub fn is_surely_verb(&self) -> bool {
        #[rustfmt::skip]
        const ENDS: [&str; 34] = [
            "고요", "는데", "은데", "인데", "니까", "어서", "아서", "해서", "거든", "지만", "는데요", "어요", "아요", "해요", "돼요", "세요", "니다", "더라", "더라고", "네요", "었어", "았어", "했어", "겠어", "겠다", "한다", "된다",
            "는다", "있어", "해야", "어야", "아야", "으면", "하면",
        ];
        let linked = self.core.ends_with('고') && self.is_verb() && self.core.chars().count() > 1;
        self.value.is_none() && has_hangul(&self.core) && (linked || self.ends_in(&ENDS) || self.past())
    }

    /// 부탁하는 말인지 여부.
    pub fn requests(&self) -> bool {
        self.starts_in(&["줘", "주세요", "주십", "주라", "줄래", "부탁", "바랍", "바라"])
            || self.ends_in(&["세요", "십시오", "줘", "줘요"])
            || self.ends_in(&["너라", "아라", "어라", "해라"])
            || self.is(&["와", "와요", "please"])
    }

    /// 동사나 형용사로 보이는지 여부.
    pub fn is_verb(&self) -> bool {
        #[rustfmt::skip]
        const ENDS: [&str; 45] = [
            "고", "고요", "기", "기로", "면", "서", "까", "다", "요", "죠", "자", "게", "네", "함", "됨", "임", "음", "줘", "해", "돼", "와", "봐", "내", "어", "아", "려고", "러", "는데", "은데", "지만", "니까", "며", "래", "대", "세", "가", "지",
            "꿔", "려", "켜", "해도", "더라", "너라", "해라", "란다",
        ];
        #[rustfmt::skip]
                        const NOUNS: [&str; 62] = [ "상자", "감자", "여자", "남자", "혼자", "숫자", "글자", "액자", "딸기", "여기", "거기", "저기", "바닷가재",
            "라면", "냉면", "화면", "광고", "로고", "냉장고", "원고", "고고", "창고", "사고", "최고", "보고", "신고", "경고", "재고", "참고", "감기", "이야기", "얘기", "경기", "전기", "휴가", "평가", "가게", "무게", "의자", "과자", "피자", "모자", "담당자", "참석자", "고기", "돼지고기", "모기", "비행기",
            "자전거", "세탁기", "청소기", "커피", "휴지", "편지", "강아지", "바지", "최대", "시대", "침대", "상대", "노래", "빨래",
        ];
        if self.value.is_some() || self.core.is_ascii() || self.is(&NOUNS)
            // "딸기로"
            || self.core.strip_suffix('로').is_some_and(|stem| NOUNS.contains(&stem))
        {
            return false;
        }
        self.ends_in(&ENDS) && self.josa().is_empty()
            || self.is(&["가", "와"])
            || self.ends_in(&["기로", "으면", "하고"])
    }

    /// 높임말로 맺었으면 `true`, 반말이면 `false`. 맺지 않았거나 "~기", "~함"이면 `None`.
    pub fn level(&self) -> Option<bool> {
        self.level_of(self.closes())
    }

    fn level_of(&self, closes: bool) -> Option<bool> {
        #[rustfmt::skip]
        const PLAIN: [&str; 23] = [
            "어", "아", "해", "야", "자", "게", "래", "지", "냐", "줘", "돼", "와", "봐", "네", "대", "까", "다", "라", "가", "사", "써", "꿔", "려",
        ];
        if !has_hangul(&self.core) {
            return None;
        }
        // "오니까"는 까닭이고 "-고요"는 "-고"로 이을 수 있다.
        let because = self.core.strip_suffix("니까").and_then(|rest| rest.chars().last());
        if because.and_then(final_of).is_some_and(|last| last != 17) || self.ends_in(&["고요", "니까요", "나요"])
        {
            return None;
        }
        if self.ends_in(&["요", "니다", "니까", "시오", "죠", "시다"]) {
            return Some(true);
        }
        // "어디야", "가?"의 끝은 조사와 같은 글자다.
        let short = self.ends_in(&["야", "냐"]) || self.is(&["가", "와"]);
        let plain = closes && self.ends_in(&PLAIN) && (short || self.josa().is_empty() && self.is_verb());
        (plain && !self.ends_in(&["다가", "는지", "은지"])).then_some(false)
    }
}
