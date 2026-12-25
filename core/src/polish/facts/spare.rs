//! 빠지거나 생겨도 말한 사실이 그대로인 말.

use std::ops::Range;

use super::{
    align::{View, same, sentence},
    stem::kin,
    tok::Tok,
};
use crate::{
    refine::words::{has_hangul, is_hangul, same_josa},
    rewrite::facts::Value,
};

#[rustfmt::skip]
const FILLERS: [&str; 55] = [
    "음", "어", "그", "뭐", "뭐지", "뭐냐", "이제", "막", "좀", "약간", "그러니까", "그니까", "근데", "그런데", "그냥", "사실", "아", "앗", "자", "저기", "있잖아", "있잖아요", "뭐랄까", "뭐랄까요",
    "그게", "이게", "이렇게", "그리고", "또", "그럼", "아무튼", "암튼", "그래가지고", "아이고", "아유", "뭔가", "인제", "뭐더라", "뭐냐면", "다만", "에이", "뭐였지", "뭐야", "그치", "그렇지", "그렇게", "oh", "um", "uh", "so", "well", "like", "okay", "hey", "just",
];

/// 차례를 말할 뿐인 말.
#[rustfmt::skip]
const ORDERS: [&str; 27] = [
    "일단", "우선", "먼저", "그다음에", "그다음", "그다음엔", "그다음에는", "그담에", "다음에", "다음으로", "다음은", "마지막으로", "마지막에", "마지막", "끝으로", "그러고", "그런", "다음", "하고",
    "다섯째", "first", "second", "third", "then", "finally", "next", "lastly",
];

/// 줄마다 붙은 차례. "첫 번째로", "둘째는"
const NTH: [&str; 8] = ["첫 번째", "두 번째", "세 번째", "네 번째", "첫째", "둘째", "셋째", "넷째"];

/// "두 번째 서랍", "마지막 장"처럼 뒤의 이름을 꾸미는 차례인지 여부. "첫 번째로"와 "첫 번째, 예산"은 차례를 셀 뿐이다.
pub fn names_nth(tok: &Tok, next: Option<&Tok>) -> bool {
    #[rustfmt::skip]
    const NAMES: [&str; 14] = ["날", "주", "아이", "층", "딸", "아들", "줄", "칸", "장", "문", "집", "애", "언니", "형"];
    let Some(next) = next.filter(|_| tok.mark.is_none() && !tok.last) else { return false };
    tok.core.ends_with("번째")
        || tok.is(&["마지막"]) && !next.is(&["하나는"])
        || tok.is(&["첫째", "둘째", "셋째", "넷째"]) && NAMES.contains(&next.stem())
}

/// 뜻이 없는 영어 낱말.
#[rustfmt::skip]
const SMALL: [&str; 19] = [
    "a", "an", "the", "of", "to", "is", "are", "and", "that", "it", "also", "on", "at", "in", "be", "yeah", "ok", "it's", "then",
];

/// 여러 낱말로 된 군말.
const PHRASES: [&[&str]; 18] = [
    &["you", "know"],
    &["i", "mean"],
    &["i", "guess"],
    &["i'm", "thinking"],
    &["what", "i", "mean", "is"],
    &["oh", "wait"],
    &["after", "that"],
    &["as", "well"],
    &["아", "맞다"],
    &["내", "말은"],
    &["제", "말은"],
    &["말이", "길어졌는데"],
    &["말이", "좀", "길어졌는데"],
    &["좀", "말이", "길어졌는데"],
    &["뭐라고", "해야", "되지"],
    &["뭐라", "그러지"],
    &["뭐라고", "하지"],
    &["다름이", "아니라"],
];

/// 빠져도 사실이 그대로인 부사와 대명사. "더", "아직", "꼭", "다시"처럼 뜻을 바꾸는 것은 넣지 않는다.
#[rustfmt::skip]
pub const ADVERBS: [&str; 42] = [
    "한번", "그때", "그거를", "이거를", "거기서", "진짜", "정말", "이따", "이따가", "지금", "방금", "아까", "요즘", "딱", "쭉", "결국", "어차피", "솔직히", "특히", "역시", "물론", "게다가", "하여튼", "여튼", "아무래도", "웬만하면", "이왕이면", "이거", "이건", "이걸", "그거", "그건", "그걸", "저거", "여기", "거기", "여기에", "거기에", "참", "그러면", "그러면은", "아니면은",
];

/// 목록에서는 어느 활용이든 빠져도 되는 가벼운 동사와 형용사인지 여부. 적어 둔다거나, 있다거나, 넣는다는 말이다.
///
/// "없다"와 "사다", "끊다"처럼 뜻이 있는 것은 넣지 않는다.
pub fn is_light_verb(tok: &Tok) -> bool {
    #[rustfmt::skip]
    const VERBS: [&str; 43] = [
        "적고", "적어", "두고", "둘게", "써", "메모하고", "기록하고", "정리하고", "알리고", "알려", "공유하고", "공유드리고", "말하고", "말씀드리고", "얘기하고", "이야기하고", "전하고", "보고", "보니까", "있고",
        "있어", "나오고", "들어오고", "들어가고", "들어갔어요", "되고", "하고", "해", "필요하고", "필요해", "그러고", "그렇고", "나서", "끝나면", "이어서", "시작하고", "드리고", "드려요", "놓고", "놔", "놨고", "볼게", "주고",
    ];
    // "음식 나오면 가져다드려"의 "나오면"은 언제 할지를 말한 것이다. "끝나면"은 차례를 말할 뿐이다.
    let held = tok.supposes() && !tok.is(&["끝나면", "하면", "되면", "나면"])
        || tok.denies()
        || tok.ends_in(&["지"])
        || tok.mark == Some('?')
        || tok.value.is_some();
    // "필요 없어"의 "필요"나 "해 줘"의 "줘"는 가볍지 않다.
    let asks = tok.starts_in(&["줘", "주세", "주시", "주십", "주라"]) || tok.starts_in(&["써야"]);
    (tok.is_verb() || tok.is_surely_verb())
        && !tok.starts_in(&["보고서", "없"])
        && !held
        && !asks
        && VERBS.iter().any(|verb| kin(&tok.core, verb))
}

/// 내용이 없는 명사. "보내는 거랑", "해야 할 게"
pub fn is_thing(tok: &Tok) -> bool {
    #[rustfmt::skip]
    const FORMS: [&str; 35] = [
        "거", "것", "건", "걸", "게", "거야", "거예요", "거에요", "거고", "거고요", "거랑", "걸로", "겁니다", "거죠", "거지", "것들", "거래", "거래요", "거다", "건데", "건데요", "거라서", "것이", "것은", "것을",
        "것이다", "것입니다", "거요", "게요", "것에", "거에", "데", "데가", "곳", "곳은",
    ];
    tok.value.is_none() && tok.is(&FORMS)
}

/// "하다"의 활용인지 여부.
pub fn is_doing(tok: &Tok) -> bool {
    let known = tok.is(&["할", "함", "한", "해", "했음", "하셨어", "하셨어요", "하심", "합니다"]);
    tok.value.is_none() && !tok.denies() && tok.core.chars().count() < 6 && (known || kin(&tok.core, "하고"))
}

pub fn is_becoming(tok: &Tok) -> bool {
    tok.starts_in(&["되", "돼", "됩", "된", "됨", "될"])
        && !tok.starts_in(&["돼지", "된장"])
        && tok.core.chars().count() < 5
}

/// 맞출 때 남아도 아깝지 않은 말. 빠져도 되는지는 [`View::is_spare`]가 앞뒤를 보고 정한다.
pub fn light(tok: &Tok) -> bool {
    tok.is(&FILLERS) || tok.is(&ORDERS) || tok.is(&SMALL) || is_thing(tok) || is_doing(tok)
}

/// 뒤의 이름을 꾸미는 동사인지 여부. "산", "만든", "쓰던"
pub fn describes(tok: &Tok) -> bool {
    const OTHERS: [&str; 14] =
        ["안", "매일", "일단", "이번", "잠깐", "얼른", "한", "제일", "정말", "오늘", "내일", "원", "잔뜩", "전"];
    let last = tok.core.chars().last().filter(|c| is_hangul(*c));
    let ends = last.is_some_and(|c| matches!((c as u32 - 0xac00) % 28, 4 | 8));
    tok.value.is_none()
        && !tok.is(&OTHERS)
        && !tok.ends_in(&["면", "거든", "만"])
        && (ends && tok.josa().is_empty() || tok.ends_in(&["는", "던", "은"]) && !tok.is_verb())
}

/// 차례를 말하는 말인지 여부.
pub fn is_order(tok: &Tok) -> bool {
    tok.is(&ORDERS)
}

pub fn is_filler(tok: &Tok) -> bool {
    tok.is(&FILLERS)
}

/// 목록을 꺼내는 말. "정리하면", "알려 줄게"
pub fn announces(tok: &Tok) -> bool {
    #[rustfmt::skip]
    const HEADS: [&str; 27] = [
        "확인해", "확인하", "남길게", "남겨", "적어", "뭐랬냐면", "어떻게", "하냐면", "정리하면", "정리하자면", "정리할게", "정리해", "정리하", "알려", "말해", "말할", "말씀드리", "말씀드릴", "말인데", "말이야", "얘기하면", "얘기할게", "나눠", "불러", "줄게", "드릴게", "드려요",
    ];
    #[rustfmt::skip]
    const WHOLE: [&str; 19] = [
        "볼게", "볼게요", "보면", "드리면", "드리면요", "주면", "드립니다", "순서가", "있어", "있어요", "있습니다", "있는데", "있는데요", "많은데", "공유드리면", "공유할게요", "봤어", "봤어요", "드리면은",
    ];
    tok.starts_in(&HEADS) || tok.is(&WHOLE)
}

#[rustfmt::skip]
const TITLES: [&str; 32] = [
    "씨", "님", "팀장", "대리", "부장", "과장", "차장", "사장", "선배", "후배", "엄마", "아빠", "언니", "오빠", "동생", "할머니", "할아버지", "이모", "삼촌", "고모", "친구", "아내", "남편", "선생", "부모", "인턴",
    "어머니", "아버지", "교수", "원장", "기사", "여보",
];

/// 사람을 부르는 말인지 여부.
pub fn is_title(word: &str) -> bool {
    TITLES.iter().any(|title| word.ends_with(title))
}

/// 일을 하는 사람을 가리키는 말인지 여부.
pub fn is_person(tok: &Tok) -> bool {
    #[rustfmt::skip]
    const SELVES: [&str; 17] = ["당신", "니가", "네가", "저", "제", "나", "내", "너", "네", "우리", "저희", "각자", "본인", "다들", "누나", "형", "니"];
    // 이름에 자주 쓰는 첫 글자와 둘째 글자
    const FIRST: &str = "세채다민서지하영현준도예은유태재정성승우윤소연혜미경진상철병광동수";
    const SECOND: &str = "수지준우진현민서연은영희호훈석윤아원빈율하재경철환섭식태용균혁린별솔람규";
    #[rustfmt::skip]
    const THINGS: [&str; 30] = [ "글씨", "세수", "다수", "다원", "날씨", "솜씨",
        "소수", "정수", "하수", "우수", "예정", "수정", "영수", "성수", "유지", "소지", "지하", "진원", "예민", "기준", "수준", "보석", "성경", "도수", "정원", "소원", "지원", "하지", "상식", "정식",
    ];
    if tok.core.is_ascii() {
        return tok.is(&["i", "you", "he", "she", "we", "they"]);
    }
    // "민수: 자료 만들기"
    let labels = tok.mark == Some(':') && tok.josa().is_empty();
    if tok.value.is_some() || !labels && !matches!(tok.josa(), "이" | "가" | "은" | "는" | "께서") {
        return false;
    }
    let stem = tok.stem();
    let chars: Vec<char> = stem.chars().collect();
    let named = match chars[..] {
        // "도윤이 데리러 가고"의 "이"는 주어라는 뜻이 아니다.
        [a, b] => tok.josa() != "이" && FIRST.contains(a) && SECOND.contains(b),
        [a, b, '이'] => FIRST.contains(a) && SECOND.contains(b),
        _ => false,
    };
    !THINGS.contains(&stem) && (SELVES.contains(&stem) || is_title(stem) || named)
}

impl View<'_> {
    /// 문장이나 절의 처음인지 여부. 앞의 군말은 없는 것으로 본다.
    fn starts(&self, at: usize) -> bool {
        let before = self.old[..at].iter().rev().find(|tok| tok.mark.is_some() || !is_filler(tok));
        before.is_none_or(|tok| tok.mark.is_some() || tok.last || tok.is_verb())
    }

    /// "첫 번째 음악이 너무 크다 두 번째 의자가 불편하다"처럼 항목마다 차례를 센 것인지 여부. 첫 번째부터 항목의 수만큼 차례로 말했고 뒤의
    /// 이름이 저마다 달라야 한다. "첫 번째 원고"와 "두 번째 원고"는 이름의 일부다.
    pub fn counts_nth(&self) -> bool {
        let said: Vec<usize> = (0..self.old.len()).filter(|&i| self.old[i].core.ends_with("번째")).collect();
        let mut names: Vec<&str> = said.iter().filter_map(|&i| self.old.get(i + 1)).map(Tok::stem).collect();
        names.sort_unstable();
        names.dedup();
        said.len() > 1
            && said.len() == self.items.len()
            && names.len() == said.len()
            && said.iter().zip(NTH).all(|(&i, nth)| self.old[i].core == nth)
    }

    /// "하나 수압, 둘 햇빛, 셋 층간 소음"에서 항목을 열며 센 말인지 여부. "사과 하나, 배 둘"은 이름 뒤에서 수를 말한 것이다.
    fn counts_off(&self, at: usize) -> bool {
        const COUNTS: [&[&str]; 5] = [&["하나"], &["둘"], &["셋", "세"], &["넷", "네"], &["다섯"]];
        let old = self.old;
        if !self.is_list() || !COUNTS.iter().any(|words| old[at].is(words)) {
            return false;
        }
        let said: Vec<usize> = (0..old.len()).filter(|&i| COUNTS.iter().any(|words| old[i].is(words))).collect();
        // "확인할 거 하나 수압"
        let opens = said[0].checked_sub(1).is_none_or(|before| {
            let before = &old[before];
            before.mark.is_some() || is_thing(before) || announces(before) || matches!(before.josa(), "은" | "는")
        });
        let heads =
            |&i: &usize| old[i].mark.is_none() && !old[i].last && old.get(i + 1).is_some_and(|next| !is_thing(next));
        opens
            && said.len() > 1
            && said.len() == self.items.len()
            && said.iter().zip(COUNTS).all(|(&i, words)| old[i].is(words))
            && said.iter().all(heads)
    }

    /// 여러 낱말로 된 군말을 빠져도 되는 말로 적는다.
    pub fn free_phrases(&self, free: &mut [bool]) {
        for phrase in PHRASES {
            for at in 0..self.old.len().saturating_sub(phrase.len() - 1) {
                let range = at..at + phrase.len();
                let found = self.old[range.clone()].iter().zip(phrase).all(|(tok, word)| tok.core == **word);
                if found && range.clone().all(|i| self.to_new[i].is_none() || light(&self.old[i])) {
                    free[range].fill(true);
                }
            }
        }
    }

    /// 빠져도 말한 사실이 그대로인 말인지 여부.
    pub fn is_spare(&self, at: usize) -> bool {
        self.is_known(at) || self.is_loose(at)
    }

    /// 빠져도 되는 까닭을 아는 말인지 여부.
    fn is_known(&self, at: usize) -> bool {
        let old = self.old;
        let tok = &old[at];
        let (before, next) = (at.checked_sub(1).map(|i| &old[i]), old.get(at + 1));
        if self.counts_off(at) {
            return true;
        }
        if is_filler(tok) {
            return self.is_empty_word(at);
        }
        if tok.mark == Some('?') {
            return false;
        }
        let tells = matches!(tok.josa(), "은" | "는" | "이" | "가");
        if tok.is(&ORDERS) || tok.starts_in(&NTH) {
            // "the second drawer", "두 번째 골목 끝으로", "두 번째에"
            let placed = before.is_some_and(|tok| tok.is(&["the", "my", "your"])) && tok.core.is_ascii()
                || tok.is(&["끝으로"]) && !self.starts(at)
                || tok.starts_in(&NTH) && !matches!(tok.josa(), "" | "로" | "으로" | "은" | "는");
            // "첫째 예방 접종해야 돼. 둘째 예방 접종해야 돼."의 "첫째"는 아이다.
            let twin = |i: usize| {
                let same = |by: usize| old.get(i + by).zip(old.get(at + by)).is_some_and(|(a, b)| a.core == b.core);
                i != at && old[i].starts_in(&NTH) && same(1) && same(2)
            };
            let placed = placed || tok.starts_in(&NTH) && (0..old.len()).any(twin);
            let dated = placed || names_nth(tok, next) && !(tok.core.ends_with("번째") && self.counts_nth());
            return self.is_list() && !dated && (!tells || self.items.len() > 2)
                || self.starts(at) && tok.is(&["일단", "우선", "then"]);
        }
        // "하나는 ... 또 하나는", "마지막 하나는"
        if self.is_list() && tok.starts_in(&["하나"]) && tells {
            return self.items.len() > 1;
        }
        if self.is_list() && tok.is(&["다른"]) && next.is_some_and(|tok| tok.is(&["하나는"])) {
            return true;
        }
        // "목걸이를 만든 뒤에"를 "목걸이 만들기"로 나누면 "뒤에"는 차례일 뿐이다. "병원 뒤에"는 곳이다.
        if self.is_list() && tok.is(&["뒤에", "후에"]) && at > 0 {
            let made = self.to_new[at - 1].map(|j| &self.new[j]);
            return made.is_some_and(|new| new.item && new.last && new.is_verb() && !old[at - 1].is_verb());
        }
        // "the parts, they came late"
        if tok.is(&["it", "they", "he", "she"]) && before.is_some_and(|tok| tok.mark == Some(',')) {
            return true;
        }
        if tok.is(&["let's"]) || tok.is(&["for"]) && at == 0 {
            return self.is_list();
        }
        // "to", "on"은 목록의 머리글과 항목이 나뉘면서만 빠진다.
        if tok.is(&["to", "is", "are", "on", "at", "in", "be", "of"]) && !self.is_list() {
            return false;
        }
        if tok.is(&SMALL) || is_thing(tok) {
            return true;
        }
        // "한 5일 정도"
        if tok.is(&["한"]) && next.is_some_and(|tok| tok.value.is_some()) {
            return true;
        }
        if let Some(Value::Number { value, unit }) = &tok.value {
            let all = *value == 1000 * self.items.len() as i64
                && ["가지", "개", "군데", "곳", "종류", "단계", "건", "명", "편", "점"].contains(&unit.as_str());
            let alone = tok.ends_in(&["고요", "예요", "이야"])
                || tok.closes()
                || self.in_head(at)
                || next.is_none_or(|tok| announces(tok) || is_thing(tok) || is_doing(tok));
            return self.is_list() && all && alone;
        }
        if self.is_list()
            && (announces(tok) && self.in_head(at) || tok.is(&["그거", "그것", "이거야", "이렇게야", "등"]))
        {
            return true;
        }
        // "미루기로 했고", "해야 해", "예약을 하고". 지난 일이라는 말은 뺄 수 없다.
        if is_doing(tok) {
            let kept = |i: usize| self.to_new.get(i).is_some_and(Option::is_some);
            let beside = at > 0 && kept(at - 1) || kept(at + 1);
            let plain = self.is_list()
                && !tok.ends_in(&["려고"])
                && !tok.past()
                && !tok.supposes()
                && !tok.relays()
                && !tok.requests();
            // "이렇게 세 개로 하죠"
            let counted = self.is_list() && tok.closes() && before.is_some_and(|tok| tok.value.is_some());
            let after_thing = self.is_list() && !tok.requests() && (self.in_head(at) || before.is_some_and(is_thing));
            return after_thing || before.is_some_and(|tok| tok.ends_in(&["기로"])) || plain && (beside || counted);
        }
        // "넣으면 끝"
        if self.is_list() && tok.closes() && tok.is(&["끝", "끝나요", "끝이에요", "끝입니다", "끝이야"])
        {
            return before.is_some_and(Tok::supposes);
        }
        // "보내 주시면 됩니다"
        let steps = old[sentence(old, at).end - 1..].first().is_some_and(is_becoming);
        if self.is_list() && steps && tok.is(&["주시고", "주시고요"])
            || tok.starts_in(&["이상입니", "이상이에"]) && tok.closes()
        {
            return true;
        }
        // "물어볼 게 몇 가지 있는데", "이거 세 가지"
        if self.is_list() && tok.is(&["가지", "가지가"]) && before.is_some_and(|tok| tok.is(&["몇"])) {
            return true;
        }
        if self.is_list()
            && tok.is(&["갑시다", "가요", "가자"])
            && before.is_some_and(|tok| tok.is(&["걸로", "것으로"]))
        {
            return true;
        }
        if self.is_list() && tok.is(&["몇", "이거", "몇가지"]) {
            return next.is_some_and(|tok| tok.value.is_some() || tok.is(&["가지", "가지가", "개"]));
        }
        if self.is_list() && tok.is(&["but", "honestly", "basically", "also", "plus"]) {
            return true;
        }
        // "예약이 있어 가지고"
        if tok.is(&["가지고", "갖고"]) && before.is_some_and(|tok| tok.ends_in(&["어", "아", "해", "여", "와", "려"]))
        {
            return true;
        }
        // "한 30분 뒤에"
        if tok.is(&["한"]) && next.is_some_and(|tok| tok.value.is_some()) {
            return true;
        }
        // 말을 꺼내는 "아니 그 이제"
        if tok.is(&["아니"]) && at == 0 && tok.mark.is_none() && next.is_some_and(is_filler) {
            return true;
        }
        // "저 그 음 내일은"
        if tok.is(&["저"]) && (next.is_some_and(is_filler) || before.is_some_and(is_filler)) {
            return true;
        }
        if self.is_list() && tok.is(&["주시면", "주면"]) {
            return next.is_some_and(is_becoming);
        }
        if tok.is(&["그래서"]) {
            return self.starts(at) || before.is_some_and(|tok| tok.ends_in(&["서", "서요"]));
        }
        if tok.is(&["여보", "자기야", "얘들아"]) {
            return true;
        }
        // "the watch says"의 앞에 온 "actually". "actually make it"은 고쳐 말하는 신호다.
        if tok.is(&["actually"]) {
            return !next.is_some_and(|tok| tok.is(&["make", "let's", "no", "wait", "it's", "i'll", "do", "send"]));
        }
        // "그 정도야"
        if self.is_list() && tok.is(&["정도야", "정도예요", "정도고", "정도요"]) {
            return before.is_some_and(|tok| tok.is(&["그"]));
        }
        if self.is_list() && self.in_head(at) && tok.is(&["까먹지", "잊지", "말자"]) {
            return true;
        }
        if self.is_list() && tok.is(&["my"]) {
            return self.to_new.get(at + 1).is_some_and(Option::is_some);
        }
        if self.is_list() && self.is_told_in_head(at) {
            return true;
        }
        // "그 정도", "까지 하면", "다 되면"
        if self.is_list() && tok.is(&["정도", "정도면", "까지", "나서", "이", "다"]) {
            let bound = |tok: &Tok| {
                tok.starts_in(&["정도", "하면", "되면", "됐"]) || tok.is(&["있는", "있어", "있고", "있어요"])
            };
            return next.is_some_and(bound)
                || tok.starts_in(&["정도"]) && before.is_some_and(|tok| tok.is(&["이", "그"]))
                || tok.is(&["나서"]);
        }
        // "그 정도 넣으면 될 듯"
        let rounds = before.is_some_and(|tok| tok.is(&["정도", "정도만"])) && tok.is_verb() && !tok.requests();
        if self.is_list() && !self.in_head(at) && (rounds || tok.is(&["듯", "듯해", "듯요"])) {
            return true;
        }
        // "단체 주문 들어온 거"
        let modifies = next.is_some_and(is_thing) && tok.is(&["들어온", "있는", "남은", "나온", "들어갈"]);
        if self.is_list() && self.in_head(at) && modifies {
            return true;
        }
        // "하면 될 것 같아요", "미지근하다는 얘기가 있었어", "화분도 다 버려야"
        let unsure = tok.starts_in(&["같"]) && before.is_some_and(is_thing);
        let tales = tok.stem_is(&["얘기", "이야기"]) && next.is_some_and(|tok| tok.starts_in(&["있", "나오", "나왔"]));
        let all = tok.is(&["다", "모두", "전부"])
            && next.is_some_and(|tok| tok.is_verb() || tok.is_surely_verb())
            && self.to_new[at + 1].is_none();
        if self.is_list() && (unsure || tales || all) {
            return true;
        }
        // "one the team would love it, two caching gets harder"
        const COUNTS: [&str; 4] = ["one", "two", "three", "four"];
        if self.is_list() && tok.is(&COUNTS) {
            return (0..old.len()).filter(|&i| self.to_new[i].is_none() && old[i].is(&COUNTS)).count() > 1;
        }
        // "아 네 저기", "아 예 저기 그"
        if tok.is(&["네", "예"]) {
            return before.is_none_or(is_filler) && next.is_some_and(is_filler);
        }
        if tok.is(&["됐다", "됐어"]) && self.starts(at) {
            return true;
        }
        // 부정하는 말이 걸려 있으면 가벼운 말도 뺄 수 없다. "안 나와", "들어가지 않아"
        let denied = before.is_some_and(Tok::denies) || next.is_some_and(Tok::denies);
        let titled = tok.ends_in(&["기"]) && !self.in_head(at);
        if self.is_list() && is_light_verb(tok) && !titled && !denied && self.is_backed(at) {
            return true;
        }
        // "그 자료 있잖아요 그것 좀"
        if tok.is(&["그거", "그것", "걔가", "걔는", "걔", "있잖아", "있잖아요"]) {
            return old[sentence(old, at)].iter().any(|tok| tok.is(&["있잖아", "있잖아요"]));
        }
        // "For the trip we need to"
        if self.is_list() && self.in_head(at) && tok.is(&["i", "we", "need", "have", "should", "must"]) {
            return !old[at + 1..].iter().any(|tok| tok.core.is_ascii() && is_person(tok));
        }
        // "누르면 됩니다", "해야 돼"
        if is_becoming(tok) {
            return before.is_some_and(|tok| tok.supposes() || tok.ends_in(&["야"]) || is_thing(tok));
        }
        if tok.is(&["그래", "그래요", "그래서야", "때문이에요", "때문이야", "때문에", "때문입니다"])
        {
            return before.is_some_and(|tok| tok.ends_in(&["서", "기", "거"]));
        }
        // "저는 우리가 ... 것 같아요"
        if tok.is(&["저는", "제가", "나는", "난", "전", "나", "저", "내가", "우리", "저희가", "저희는"])
            && !self.is_list()
        {
            let hedged = old[sentence(old, at)].iter().any(|tok| tok.starts_in(&["같"]));
            return hedged || next.is_some_and(is_person) || self.is_speaker(at);
        }
        false
    }

    /// 빼도 말하는 사람의 일임을 알 수 있는 "나", "제가"인지 여부. "음식은 내가 할게"의 "내가"는 누가 하는지를 말한 것이다.
    fn is_speaker(&self, at: usize) -> bool {
        let range = sentence(self.old, at);
        let others = self.old[range.clone()].iter().enumerate().any(|(i, tok)| {
            let modifies = self.old.get(range.start + i + 1).is_some_and(is_thing);
            range.start + i != at
                && !modifies
                && !["저", "제", "나", "내", "저희"].contains(&tok.stem())
                && (matches!(tok.josa(), "은" | "는" | "도") || is_person(tok))
        });
        // "PPT 초안은 내가 수요일까지 올릴게"는 다른 사람을 말하지 않았고 "올릴게"만으로 말하는 사람의 일이다.
        let people =
            self.old.iter().any(|tok| is_person(tok) && !["저", "제", "나", "내", "저희"].contains(&tok.stem()));
        if !people && self.old[at].is(&["내가", "제가"]) && self.new.iter().any(|tok| tok.closes() && tok.promises())
        {
            return true;
        }
        let named = matches!(self.old[at].josa(), "가") || self.old[at].is(&["제가", "내가"]);
        let promises = self.old[range.end - 1].ends_in(&["게", "게요", "겠습니다", "겠어요"]);
        !others && (promises || !named || self.old[at].is(&["내가", "제가"]))
    }

    /// 이름씨도 수도 부정도 부탁도 아니어서, 그 절의 이름씨가 남아 있으면 빠져도 되는 말인지 여부.
    fn is_loose(&self, at: usize) -> bool {
        let old = self.old;
        let tok = &old[at];
        let (before, next) = (at.checked_sub(1).map(|i| &old[i]), old.get(at + 1));
        if !has_hangul(&tok.core) || tok.value.is_some() || tok.denies() || !self.keeps_clause(at) {
            return false;
        }
        if before.is_some_and(Tok::denies) || next.is_some_and(Tok::denies) {
            return false;
        }
        if tok.is(&ADVERBS) {
            return true;
        }
        // 해야 하는 일과 시킨 일은 머리글이 같은 일을 말할 때만 빠질 수 있다.
        // "버릴 거" 아래의 "버려야"
        let said = |other: &Tok| other.value.is_none() && kin(&other.core, &tok.core);
        let titled =
            self.is_list() && !self.in_head(at) && self.new.iter().any(|tok| tok.line < self.items[0] && said(tok));
        if titled && (tok.is_verb() || tok.is_surely_verb() || tok.ends_in(&["야"])) && !tok.requests() {
            return true;
        }
        // "장 볼 거" 아래의 "사야 되고"
        let buys = tok.starts_in(&["사야"])
            && self.new.iter().any(|tok| tok.line < self.items.first().copied().unwrap_or(0) && tok.is(&["볼", "살"]));
        if buys && !self.in_head(at) {
            return true;
        }
        let must = tok.ends_in(&["야", "야지", "야죠"]) && !tok.ends_in(&["이야", "거야"]);
        let bound = must || tok.requests() || tok.relays() || tok.supposes() || tok.mark == Some('?');
        let gone = tok.starts_in(&["없"]);
        self.is_list()
            && !self.in_head(at)
            && tok.is_surely_verb()
            && !bound
            && !gone
            && self.is_backed(at)
            && !self.drops_deeds(at)
    }

    /// 이 낱말이 있는 절에서 내용이 있는 말이 하나라도 답에 남았는지 여부. 절이 통째로 사라지면 말한 것이 빠진 것이다.
    fn keeps_clause(&self, at: usize) -> bool {
        let old = self.old;
        let ends = |tok: &Tok| tok.closes() || tok.mark.is_some() || tok.is_verb() && !is_thing(tok);
        let from = old[..at].iter().rposition(ends).map_or(0, |end| end + 1);
        let to = (at..old.len()).find(|&i| ends(&old[i])).unwrap_or(old.len() - 1);
        (from..=to).any(|i| self.to_new[i].is_some() && !light(&old[i]))
    }

    /// 항목마다 다른 일이 함께 빠졌는지 여부. "보험 환불하고 카드 끊고"가 "보험"과 "카드"만 남으면 무엇을 할지 모른다.
    fn drops_deeds(&self, at: usize) -> bool {
        let old = self.old;
        let lost = |i: usize| self.to_new[i].is_none() && !self.in_head(i) && old[i].is_verb() && !old[i].denies();
        !self.in_head(at)
            && (0..old.len()).any(|i| {
                i != at
                    && lost(i)
                    && !is_thing(&old[i])
                    && !light(&old[i])
                    && !is_light_verb(&old[i])
                    && !same(&old[i], &old[at])
            })
    }

    /// 가벼운 말이 빠져도 될 만큼 앞의 말이 남아 있는지 여부. "초는 집에 있어"의 "있어"가 빠지면 초가 할 일이나 살 것이 된다.
    fn is_backed(&self, at: usize) -> bool {
        let old = self.old;
        if self.in_head(at) {
            return true;
        }
        let from = old[..at]
            .iter()
            .rposition(|tok| tok.is_verb() && !tok.is(&["다"]) || tok.closes())
            .map_or(0, |end| end + 1);
        // 그것만 따로 말한 것이면 무엇이 어떻다는 말이 사라진다. "조명은 있어"
        // "미지근하다는 얘기가 있었어"의 "미지근하다는"은 화제가 아니다.
        let modifies = |tok: &Tok| tok.ends_in(&["다는", "라는", "하는", "되는", "있는", "없는"]);
        let topic = |tok: &Tok| !tok.is_verb() && !modifies(tok) && matches!(tok.josa(), "은" | "는" | "만");
        !(from..at).any(|i| !self.in_head(i) && topic(&old[i]))
    }

    /// 머리글이 이미 말한 부탁인지 여부. "준비물" 아래에서는 "챙겨 주세요"가 빠져도 되지만 "사 와"는 아니다.
    fn is_told_in_head(&self, at: usize) -> bool {
        let first = self.items[0];
        let title: Vec<&str> = self.new.iter().filter(|tok| tok.line < first).map(|tok| tok.core.as_str()).collect();
        let title = title.join(" ");
        let head = |words: &[&str]| words.iter().any(|word| title.contains(word));
        let old = self.old;
        let tok = &old[at];
        let after_items = !self.in_head(at) && self.to_new[at].is_none();
        let bring = |tok: &Tok| {
            tok.starts_in(&["챙겨", "챙기", "가져오", "가져와", "가져가", "준비해", "준비하", "넣", "있어야", "필요"])
        };
        if after_items
            && head(&[
                "준비물",
                "챙길",
                "챙겨야",
                "필요한",
                "가져올",
                "가져갈",
                "재료",
                "살 거",
                "살 것",
                "쓸 거",
                "쓸 것",
            ])
        {
            let near = |i: usize| old.get(i).is_some_and(bring);
            // "올 때 챙겨 와"는 누구에게 가져다 달라는 부탁이다.
            let fetch = |i: usize| old.get(i).is_some_and(|tok| tok.is(&["와", "와요", "오세요", "와라"]));
            if fetch(at) || bring(tok) && fetch(at + 1) {
                return false;
            }
            let asks = tok.starts_in(&["주세", "주시", "줘", "꼭"]) && (near(at + 1) || at > 0 && near(at - 1));
            // "침낭은 필요 없어"
            let denied = old.get(at + 1).is_some_and(|tok| tok.denies() || tok.starts_in(&["없"]));
            if (bring(tok) || asks) && !denied && self.is_backed(at) {
                return true;
            }
        }
        // "부탁할 거" 아래에서는 "확인해 주고"를 "확인하기"로 적을 수 있다.
        if head(&["부탁", "할 일", "해야 할", "할 거", "할 것", "요청", "법", "방법", "순서"])
            && tok.starts_in(&["주세", "주시", "주고", "줘"])
        {
            let kept = at > 0 && !old[at - 1].is(&["사다", "사"]) && self.to_new[at - 1].is_some();
            return kept && self.to_new[at].is_none();
        }
        // "떨어진 거" 아래의 "용지도 없네"
        let missing = tok.starts_in(&["없"]) && !tok.starts_in(&["없애"]);
        if after_items && missing && head(&["떨어진", "없는", "부족한", "모자란"]) {
            return true;
        }
        after_items && tok.starts_in(&["부탁드"]) && head(&["발주", "주문", "요청", "신청"])
    }

    /// 군말로 쓴 것인지 여부. 같은 글자라도 뜻이 있는 자리가 있다.
    fn is_empty_word(&self, at: usize) -> bool {
        #[rustfmt::skip]
        const VERBAL: [&str; 15] = [
            "to", "i", "you", "we", "they", "would", "don't", "really", "do", "looks", "feels", "sounds", "not", "i'd", "people",
        ];
        let old = self.old;
        let (before, next) = (at.checked_sub(1).map(|i| &old[i]), old.get(at + 1));
        let next_is = |words: &[&str]| next.is_some_and(|tok| tok.starts_in(words));
        match old[at].core.as_str() {
            // "저기 앉아"의 "저기"는 곳이고 "저기 환불은 5일 걸립니다"의 "저기"는 말을 꺼내는 말이다.
            "저기" => {
                let place = ["좀", "있", "보", "서", "놓", "놔", "앉", "가", "남", "비", "저", "약간"];
                let rest = old[at + 1..sentence(old, at).end].iter().filter(|tok| !is_filler(tok)).count();
                self.starts(at) && !next_is(&place) && (rest > 2 || old[at].mark.is_some())
            }
            // "그 사람"은 누구인지를 말한 것이다.
            "그" => !next
                .is_some_and(|tok| ["사람", "분", "날", "때", "쪽", "친구", "집", "아이", "애"].contains(&tok.stem())),
            "음" => !before.is_some_and(|tok| matches!(tok.josa(), "과" | "와" | "의")),
            // 물음에 한 대답
            // "뭐 좀 먹을래"의 "뭐"는 먹을 것이다.
            "뭐" => !next_is(&["좀", "필요", "먹", "하", "할", "살"]),
            "어" if before.is_some_and(|tok| tok.mark == Some('?')) => false,
            // "비 와. 그러니까 우산 챙겨."
            "그러니까" if self.starts(at) && !next.is_some_and(is_filler) => {
                old[sentence(old, at).end - 1].josa().is_empty()
                    && !old[sentence(old, at)].iter().any(|tok| tok.requests() || tok.is(&["챙겨"]))
            }
            // "이제 약을 안 먹어요", "이제 비었어"는 전과 달라졌다는 말이다.
            "이제" => {
                let here = &old[at + 1..sentence(old, at).end];
                let rest = here.iter().filter(|tok| !is_filler(tok)).count();
                !here.iter().any(|tok| tok.denies() || tok.starts_in(&["없"])) && rest > 1
            }
            "어" | "아" => !next_is(&["다르", "다른"]),
            // "토요일은 약간 좀 그래"는 곤란하다는 말이다.
            "좀" | "약간" => {
                if old[at].is(&["좀"]) && next_is(&["있다", "이따"]) {
                    return false;
                }
                let ahead = old[at + 1..].iter().find(|tok| !tok.is(&["좀", "약간"]));
                // "약간 좀 짜요"에서는 하나가 남아야 한다.
                let other = [at.wrapping_sub(1), at + 1]
                    .into_iter()
                    .find(|&i| old.get(i).is_some_and(|tok| tok.is(&["좀", "약간"]) && tok.core != old[at].core));
                if other.is_some_and(|i| self.to_new[i].is_none()) {
                    return false;
                }
                !ahead.is_some_and(|tok| tok.starts_in(&["그래", "그렇", "그런", "그랬"]))
            }
            "like" => {
                let paused = |tok: Option<&Tok>| tok.is_some_and(|tok| tok.mark == Some(','));
                !before.is_some_and(|tok| tok.is(&VERBAL))
                    || at > 1 && old[at].mark.is_none() && old[at - 2].is(&["have", "need", "want", "got", "going"])
                    || before.zip(next).is_some_and(|(before, next)| before.core == next.core)
                    || paused(before) && paused(Some(&old[at]))
            }
            "well" | "okay" => {
                let opens = [
                    "i", "the", "we", "it", "so", "this", "that", "she", "he", "they", "you", "let's", "um", "uh",
                    "i'm",
                ];
                let states = next.is_some_and(|tok| tok.is(&["is", "was", "then"]));
                self.starts(at)
                    && !states
                    && (at == 0 || old[at].mark.is_some() || next.is_some_and(|tok| tok.is(&opens)))
            }
            "so" | "hey" | "자" | "그럼" => self.starts(at) || before.is_some_and(|tok| tok.is(&["ok", "okay"])),
            "또" => self.is_list() || self.starts(at),
            // "이렇게 하고", "50명 정도로 그렇게 가는"
            "이렇게" => {
                next.is_none_or(|tok| tok.value.is_some() || is_doing(tok) || is_light_verb(tok)) || old[at].closes()
            }
            "그렇게" => before.is_some_and(|tok| tok.value.is_some() || matches!(tok.josa(), "로" | "으로")),
            "그치" | "그렇지" => old[at].closes() || self.starts(at),
            _ => true,
        }
    }

    /// `run`이 바로 옆의 말을 되풀이한 것이거나, 문장을 맺은 뒤에 앞의 말을 한 번 더 한 것인지 여부.
    pub fn repeats(&self, content: &[usize], run: Range<usize>) -> bool {
        /// 힘주어 되풀이하는 말.
        #[rustfmt::skip]
        const STRESSED: [&str; 14] =
            ["진짜", "정말", "아주", "너무", "엄청", "매우", "많이", "훨씬", "더", "very", "really", "so", "꼭", "빨리"];
        let tok = |i: usize| &self.old[content[i]];
        let len = run.len();
        if len == 1 && (tok(run.start).is(&STRESSED) || tok(run.start).ends_in(&["어도", "아도"])) {
            return false;
        }
        // 번호를 되풀이한 것은 말한 그대로여야 한다. "1 1 2 2"
        let number = |tok: &Tok| match &tok.value {
            Some(Value::Number { unit, .. }) => unit.is_empty(),
            Some(Value::Code(_)) => true,
            _ => false,
        };
        if run.clone().any(|i| number(tok(i))) {
            return false;
        }
        // "친구의 친구를", "그는 그가"는 되풀이가 아니다.
        let same = |a: &Tok, b: &Tok| {
            let role = |tok: &Tok| if tok.is_verb() { String::new() } else { same_josa(tok.josa()).to_owned() };
            let (x, y) = (role(a), role(b));
            // "하려고 했는데"는 한 일이 아니다.
            let intends = |tok: &Tok| tok.ends_in(&["려고", "려다", "려다가"]);
            // "먹지 말라고 했는데 다 먹었어"의 "먹었어"는 앞의 말을 되풀이한 것이 아니다.
            let past = a.is_verb() && b.is_verb() && a.past() != b.past();
            same(a, b) && !past && intends(a) == intends(b) && (x.starts_with(&y) || y.starts_with(&x))
        };
        let alike = |other: usize| (0..len).all(|k| same(tok(other + k), tok(run.start + k)));
        // "비가 오면은 비가 오면"에서는 가운데의 "오면은 비가"가 남을 수 있다.
        let doubled = |i: usize| {
            let kept = |other: usize| {
                let (first, last) = (content[i.min(other)], content[i.max(other)]);
                self.to_new[content[other]].is_some() && same(tok(other), tok(i)) && !self.starts_anew(first, last)
            };
            i >= len && kept(i - len) || i + len < content.len() && kept(i + len)
        };
        if run.clone().all(doubled) {
            return true;
        }
        // "you like you just you"
        let chained = |step: isize| {
            let mut at = run.start as isize;
            loop {
                at += step;
                match usize::try_from(at).ok().filter(|&at| at < content.len() && same(tok(at), tok(run.start))) {
                    Some(near) if self.to_new[content[near]].is_some() => {
                        let (first, last) = (content[near.min(run.start)], content[near.max(run.start)]);
                        return !self.starts_anew(first, last);
                    }
                    Some(_) => {}
                    None => return false,
                }
            }
        };
        if len == 1 && (chained(1) || chained(-1)) {
            return true;
        }
        if len > 3 || run.start < len || !tok(run.end - 1).closes() {
            return false;
        }
        // "넣지 말고 … 두지 마", "준비해 주시고 … 인쇄해 주세요"의 끝은 저마다 한 말이다.
        let end = tok(run.start);
        if len == 1 && (end.denies() || end.starts_in(&["주"]) || is_doing(end) || is_becoming(end)) {
            return false;
        }
        let after_end = tok(run.start - 1).is_verb() || tok(run.start - 1).closes();
        let from = sentence(self.old, content[run.start - 1]).start;
        let found = (0..=run.start - len).rev().any(|i| content[i] >= from && alike(i));
        // 앞에서 같은 구실을 한 가장 가까운 말이 다르면 고쳐 말한 것일 수 있다.
        let role = |tok: &Tok| (same_josa(tok.josa()).to_owned(), tok.value.is_some());
        let rival = run.clone().map(tok).any(|said| {
            let near = (0..run.start).rev().map(tok).find(|tok| role(tok) == role(said));
            (!said.josa().is_empty() || said.value.is_some()) && near.is_some_and(|near| !same(near, said))
        });
        after_end && found && !rival
    }

    /// 같은 이름을 다시 말했지만 뒤의 것은 다른 말에 걸리는지 여부. "형이 지금 형이 산 차를 타고 와"의 뒤의 "형이"는 차를 산 사람이고, "수미가 수미
    /// 엄마한테 전화한대"의 뒤의 "수미"는 엄마를 꾸민다.
    fn starts_anew(&self, first: usize, last: usize) -> bool {
        let old = self.old;
        let subject = |tok: &Tok| matches!(tok.josa(), "이" | "가" | "께서");
        // "학교에 학교 버스로 와"의 뒤의 "학교"도 버스를 꾸민다.
        let place = |tok: &Tok| matches!(tok.josa(), "을" | "를" | "에" | "에서" | "로" | "으로" | "한테" | "에게");
        if old[first].value.is_some() || !subject(&old[first]) && !place(&old[first]) {
            return false;
        }
        // "경비실에 아 경비실 문 닫았지 현관 앞에"의 "아"는 앞의 말을 버렸다는 말이다.
        if old[first + 1..last].iter().any(|tok| tok.is(&["아", "앗", "아니", "아차", "참"])) {
            return false;
        }
        let Some(next) = old.get(last + 1) else { return false };
        let owner = old[last].core == old[first].stem() && !next.is_verb() && !light(next) && !subject(next);
        owner && next.value.is_none() || subject(&old[last]) && last > first + 1 && describes(next) && !next.closes()
    }

    /// 답에만 있어도 되는 말인지 여부.
    pub fn is_filled(&self, at: usize) -> bool {
        #[rustfmt::skip]
        const EMPTY: [&str; 36] = [
            "다음", "다음과", "같습니다", "같아요", "같음", "같아", "일", "일은", "방법", "방법은", "이유", "이유는", "내용", "내용은", "순서", "목록", "항목", "뒤", "후", "다음에", "그리고",
            "때", "임", "이다", "입니다", "및", "for", "here", "are", "할", "사항", "점", "점이", "점은", "instead", "그냥",
    ];
        let tok = &self.new[at];
        // "정하지 않음 함", "만지면 안"
        let twice = at > 0 && self.new[at - 1].line == tok.line && self.new[at - 1].is_verb() && tok.is(&["함", "됨"]);
        if twice && !self.new[at - 1].ends_in(&["기로", "야", "려고", "라고", "다고", "자고"]) {
            return false;
        }
        if tok.is(&EMPTY) || tok.is(&SMALL) || is_thing(tok) {
            return true;
        }
        // 금지하는 말은 항목마다 하나씩만 다시 적을 수 있다.
        let denied = self.new.iter().filter(|other| other.line == tok.line && other.denies()).count();
        if self.banned.is_some() && (tok.denies() && tok.item && denied == 1 || is_becoming(tok)) {
            return true;
        }
        // "주방에 전해"를 "주방에 전해 드리기"로 적은 것
        if tok.item && tok.last && tok.is(&["주기", "드리기"]) && at > 0 {
            let said = self.to_old[at - 1].map(|i| &self.old[i]);
            if said.is_some_and(|said| said.closes() && said.ends_in(&["해", "려", "내", "여", "아", "어", "와", "줘"]))
            {
                return true;
            }
        }
        if (is_doing(tok) || is_becoming(tok)) && !tok.past() && !tok.supposes() && !tok.requests() {
            return true;
        }
        // "2시"를 "오후 2시"로 적은 것
        if tok.is(&["오후", "오전"])
            && let Some(Value::Time { minutes, .. }) = self.new.get(at + 1).and_then(|tok| tok.value.clone())
        {
            let hour = minutes / 60 % 12;
            return if tok.core == "오후" { (1..7).contains(&hour) } else { (8..12).contains(&hour) };
        }
        // "15명까지예요"를 "15명까지 가능"으로 적은 것
        if tok.is(&["가능"]) && at > 0 && self.new[at - 1].ends_in(&["까지"]) {
            return true;
        }
        // 뒤에서 부탁한 말을 머리글로 옮긴 것. "챙겨야 할 것:"
        if !tok.item && self.is_list() && tok.line < self.items[0] {
            const HEADS: [&str; 12] =
                ["일정", "계획", "방법", "만드는", "법", "상황", "준비", "현황", "정리", "할", "순서", "목록"];
            // "토요일 계획"은 말하지 않은 이름을 붙인 것이다. 말한 낱말만으로 머리글을 적는다.
            let named = tok.is(&["계획"]) && !self.old.iter().any(|said| said.starts_in(&["계획"]));
            if tok.is(&HEADS) && !named {
                return true;
            }
            // "반찬 있어"를 "있는 반찬"으로 적은 것
            if tok.is(&["있는", "남은", "필요한"]) {
                return self.old.iter().any(|said| kin(&said.core, &tok.core));
            }
        }
        if !tok.item {
            return self.is_list()
                && tok.starts_in(&["챙겨", "챙길", "가져"])
                && (0..self.old.len()).any(|i| self.to_new[i].is_none() && kin(&self.old[i].core, &tok.core));
        }
        // 여러 항목에 걸리는 사람과 조건을 항목마다 다시 적은 것
        let here = (0..self.new.len()).filter(|&j| self.new[j].line == tok.line);
        let first = here.filter_map(|j| self.to_old[j]).min().unwrap_or(0);
        // "설거지랑 빨래는 내가 하고"를 "설거지: 내가"와 "빨래: 내가"로 적은 것
        let linked = |i: &usize| self.old[*i].ends_in(&["랑"]) && !self.old[*i].closes();
        let count = (first..self.old.len()).take_while(linked).count();
        if let Some([topic, person, ..]) = self.old.get(first + count..)
            && count > 0
            && matches!(topic.josa(), "은" | "는")
            && is_person(person)
            && same(person, tok)
            && same_josa(person.josa()) == same_josa(tok.josa())
        {
            return true;
        }
        (sentence(self.old, first).start..first).any(|i| {
            let said = &self.old[i];
            let ends = |&i: &usize| self.old[i].mark.is_some() || self.old[i].ends_in(&["고", "면"]);
            let supposed = (i..first).find(ends).is_some_and(|end| self.old[end].supposes());
            let mine = |j: usize| self.new[j].line == tok.line && self.to_old[j].is_some() && is_person(&self.new[j]);
            let person = is_person(said) && !(0..self.new.len()).any(mine);
            let shared = supposed || !tok.denies() && person;
            shared && same(said, tok) && same_josa(said.josa()) == same_josa(tok.josa())
        })
    }
}
