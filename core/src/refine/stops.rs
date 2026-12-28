//! 말을 쉰 자리에 찍힌 마침표를 뺀다. "이번 행사는. 다음 주 토요일에. 시청 앞에서 합니다."
//!
//! 음성 모델은 구간마다 끝에 마침표를 찍으므로, 말하다 쉬면 문장의 가운데에도 마침표가 남는다. 끝난 문장의 마침표를 빼면 두 문장이 붙어 뜻을
//! 알기 어려워지므로, 끝나지 않은 것이 구간의 마지막 낱말로 분명할 때만 뺀다.

use super::{
    Around, Piece,
    doc::{Break, Doc, Token},
    edit::Kind,
    filler, fragment,
    words::{CONNECTIVES, is_hangul, split_josa},
};
use crate::keys::lexicon;

/// 이보다 오래 쉬었으면 다른 말을 시작한 것으로 본다.
const LONGEST_MS: u64 = 2_000;

/// "했는데.", "하고."처럼 끝난 말일 수도 있는 것은 이만큼 안에 이어 말했을 때만 이어진 것으로 본다.
const SOON_MS: u64 = 1_000;

/// 문장의 끝에는 오지 않는 조사. "도", "만", "까지", "부터"는 "내일까지.", "저도."처럼 대답의 끝일 때가 많아 넣지 않는다.
#[rustfmt::skip]
const JOSA: [&str; 27] = ["은", "는", "이", "가", "을", "를", "의", "에", "에서", "에는", "에서는", "으로", "으로는", "로", "로는", "과", "와", "랑", "이랑", "하고", "에게", "에게는", "한테", "한테는", "께", "께서", "보다"];

/// 한 낱말뿐이어도 대답이 아닌 조사. "제가.", "일정을."
const ALONE_JOSA: [&str; 11] = ["은", "는", "이", "가", "을", "를", "의", "에는", "에서는", "으로는", "로는"];

/// 뒤에 말이 이어져야 하는 부사와 접속하는 말.
#[rustfmt::skip]
const LEADS: [&str; 69] = ["그리고", "그래서", "그런데", "근데", "그러면", "하지만", "또는", "혹은", "및", "아주", "너무", "매우", "되게", "굉장히", "약간", "가장", "제일", "일단", "우선", "이제", "만약", "만약에", "왜냐하면", "특히", "사실", "사실은", "그", "이", "저", "막", "좀", "이렇게", "그렇게", "저렇게", "그러니까", "그니까", "그냥", "다시", "계속", "아마", "이번", "다음", "저번", "지난", "여러", "한", "두", "세", "우리", "저희", "안", "못", "잘", "꼭", "다", "매주", "더", "덜", "건", "이건", "그건", "저건", "걸", "이걸", "그걸", "저걸", "지금", "또", "아직"];

/// 한 낱말로도 대답이 되는 말. "그냥.", "그러니까."
#[rustfmt::skip]
const ANSWERS: [&str; 36] = ["그", "이", "저", "막", "좀", "너무", "이렇게", "그렇게", "저렇게", "그러니까", "그냥", "다시", "다음", "저번", "지난", "다", "잘", "꼭", "못", "안", "이번", "우리", "저희", "한", "두", "세", "더", "덜", "건", "걸", "이걸", "그걸", "저걸", "지금", "또", "아직"];

/// 뒤의 명사를 꾸미는 말의 끝. 앞이 흔한 명사일 때만 본다. "중요한", "진행될"
const DESCRIBES: [&str; 8] = ["한", "할", "된", "될", "하던", "되던", "적인", "하는"];

/// 그것만으로 뒤를 꾸미는 말인 것이 분명한 말의 끝.
#[rustfmt::skip]
const DESCRIBING: [&str; 47] = ["로운", "러운", "려운", "까운", "거운", "쉬운", "같은", "다른", "이런", "그런", "저런", "어떤", "모든", "있던", "없던", "했던", "하신", "주신", "내신", "오신", "드린", "드릴", "있을", "없을", "했을", "가신", "보신", "계신", "으신", "드신", "시킨", "바뀐", "올린", "내린", "걸린", "열린", "알린", "만든", "보낸", "끝낸", "고친", "마친", "적힌", "찍힌", "어진", "아진", "려진"];

/// 말을 잇는 어미.
#[rustfmt::skip]
const LINKS: [&str; 33] = ["는데", "은데", "한데", "인데", "하고", "되고", "있고", "없고", "않고", "같고", "지고", "오고", "가고", "리고", "이고", "해서", "어서", "아서", "여서", "와서", "가서", "돼서", "려서", "져서", "면서", "니까", "지만", "려고", "더니", "라서", "길래", "느라", "으니"];

/// 새 문장을 여는 말. 앞의 말이 끝난 것일 수 있다.
#[rustfmt::skip]
const OPENERS: [&str; 18] = ["네", "예", "아", "어", "음", "자", "아니", "아니요", "응", "맞아요", "맞습니다", "그래", "그래요", "안녕하세요", "감사합니다", "오케이", "네네", "예예"];

/// 뒤의 구간에서 같은 사람이 이어 한 말.
#[derive(Clone, Copy)]
pub struct Next<'a> {
    pub text: &'a str,
    /// 이어 말하기까지 쉰 시간(ms).
    pub silence: u64,
    /// 마지막 구간의 글에서 이 사람의 말이 시작하는 자리. 앞에는 다른 사람의 말이 있을 수 있다.
    pub from: usize,
}

/// 끝에 마침표가 찍힌 구간들에서, 문장이 다음 구간으로 이어지는 곳의 마침표를 뺀다.
pub fn run(doc: &mut Doc, around: Around, pieces: usize) {
    for at in 1..doc.tokens.len() {
        let [last, next] = [&doc.tokens[at - 1], &doc.tokens[at]];
        if last.piece() == next.piece() || next.lead != Break::None || !is_stop(last) {
            continue;
        }
        let spans = around.spans;
        let (Some(before), Some(after)) = (spans.get(last.piece()), spans.get(next.piece())) else { continue };
        let start = doc.sentence_start(at - 1);
        let sentence = Sentence {
            tokens: &doc.tokens[start..at],
            silence: after.start.saturating_sub(before.end),
            asked: was_asked(doc, start, around.asked, 0),
            follows: follows(doc, start),
        };
        if sentence.goes_on(&doc.tokens[at..doc.sentence_end(at)]) {
            doc.tokens[at - 1].set_tail("", Kind::Notation);
        }
    }
    let (Some(next), Some(last)) = (around.next, doc.tokens.len().checked_sub(1)) else { return };
    if doc.tokens[last].piece() + 1 != pieces || !is_stop(&doc.tokens[last]) {
        return;
    }
    let mut after = Doc::new(&[Piece { text: next.text, words: &[], language: None }]);
    filler::sounds(&mut after);
    // 다른 사람의 말은 이 문장이 아니다.
    let own = |at: &usize| {
        let token = &doc.tokens[*at];
        token.piece() + 1 < pieces || token.span().start >= next.from
    };
    let Some(start) = (doc.sentence_start(last)..=last).find(own) else { return };
    let sentence = Sentence {
        tokens: &doc.tokens[start..=last],
        silence: next.silence,
        asked: was_asked(doc, start, around.asked, next.from),
        follows: follows(doc, start),
    };
    if !after.tokens.is_empty() && sentence.goes_on(&after.tokens[..after.sentence_end(0)]) {
        doc.tokens[last].set_tail("", Kind::Notation);
    }
}

/// 음성 모델이 구간의 끝에 찍은 마침표인지 여부.
fn is_stop(token: &Token) -> bool {
    token.tail == "." && token.ends() && !token.quoted
}

/// `start`에서 시작하는 문장이 다른 사람의 물음에 답한 것인지 여부. `from`의 앞은 다른 사람의 말이다.
fn was_asked(doc: &Doc, start: usize, asked: &[bool], from: usize) -> bool {
    let token = &doc.tokens[start];
    match start.checked_sub(1).map(|at| &doc.tokens[at]).filter(|before| before.piece() == token.piece()) {
        Some(before) => before.asks() && before.span().start < from && token.span().start >= from,
        None => asked.get(token.piece()).copied().unwrap_or_default(),
    }
}

/// `start`에서 시작하는 문장의 바로 앞에 같은 구간의 말이 있는지 여부.
fn follows(doc: &Doc, start: usize) -> bool {
    start.checked_sub(1).is_some_and(|at| doc.tokens[at].piece() == doc.tokens[start].piece())
}

/// 구간의 끝에서 마침표가 찍힌 문장.
struct Sentence<'a, 'b> {
    tokens: &'a [Token<'b>],
    /// 이어 말하기까지 쉰 시간(ms).
    silence: u64,
    /// 다른 사람의 물음에 답한 것인지 여부.
    asked: bool,
    /// 바로 앞에 같은 구간에서 끝난 문장이 있는지 여부.
    follows: bool,
}

impl Sentence<'_, '_> {
    /// 문장이 `next`로 이어지는지 여부.
    fn goes_on(&self, next: &[Token]) -> bool {
        let (Some((last, before)), Some(first)) = (self.tokens.split_last(), next.first()) else { return false };
        // "3시에"처럼 수로 시작해도 된다.
        if self.silence > LONGEST_MS || !last.core.ends_with(is_hangul) || first.among(&OPENERS) {
            return false;
        }
        // "갔어요, 어제 시장에."는 앞에서 문장이 끝났다.
        if before.iter().any(finishes) {
            return false;
        }
        let count = before.iter().filter(|token| !token.key.is_empty()).count();
        let (alone, short) = (count == 0, count < 2);
        // 물음에 답한 "내일 회의실에서."와 "네, 시간 되면."은 끝난 말이다.
        let agrees = before.first().is_some_and(|token| token.among(&["네", "예", "아니요", "아뇨", "응"]));
        let answers = (self.asked || agrees) && count < 3;
        let asks = next[next.len() - 1].asks();
        if LEADS.contains(&&*last.key) {
            // "그건 아직."도 뒤가 물음이면 대답이다.
            return !(alone || answers || short && asks) || !last.among(&ANSWERS);
        }
        // 이어지는 말도 접속하는 말로 시작하면 앞의 말을 그만두고 새로 시작한 것이다.
        let restarts = first.among(&CONNECTIVES);
        if supposes(&last.key) {
            return !restarts && !(agrees && answers);
        }
        if last.key == "게" || last.among(&["이게", "그게", "저게"]) {
            // "생각보다 좁아요. 새로 산 게."는 끝난 말에 덧붙인 것이다.
            return count >= 2 && !answers && !restarts && !asks && !self.follows;
        }
        if links(&last.key) {
            // 뒤가 물음이거나 "어,"로 뜸을 들이며 시작했으면 다른 이야기일 때가 많다. 뜸 들인 말은 이미 빠졌다.
            let turns = asks || !first.opens_piece();
            let whole = !alone || last.key.ends_with("는데");
            return whole && !answers && !restarts && !turns && self.silence <= SOON_MS;
        }
        // "그건 제가.", "이쪽으로.", "담당은 팀장님이."는 짧은 대답일 수 있다.
        !restarts
            && (describes(&last.key)
                || ends_with_josa(&last.key, alone, short)
                    && !(count < 3 && asks)
                    && !(answers && may_answer(&last.key)))
    }
}

/// 물음에 답한 말의 끝일 수 있는지 여부. "은"과 "을"이 붙은 말로는 답을 끝맺지 않는다.
fn may_answer(key: &str) -> bool {
    !matches!(split_josa(key).1, "은" | "는" | "을" | "를" | "의" | "에는" | "에서는" | "으로는" | "로는")
}

/// 문장을 끝맺은 용언인지 여부.
fn finishes(token: &Token) -> bool {
    // "봐요", "돼요"처럼 줄어든 것까지 "요"로 안다.
    const NOUNS: [&str; 7] = ["필요", "중요", "수요", "주요", "소요", "개요", "토요"];
    let key = token.key.as_str();
    let polite = key.ends_with('요') && !NOUNS.iter().any(|noun| key.ends_with(noun));
    // "갔어"
    let past = || {
        key.strip_suffix('어')
            .and_then(|stem| stem.chars().last())
            .is_some_and(|c| is_hangul(c) && (c as u32 - '가' as u32) % 28 == 20)
    };
    // "이상하네 이게", "빨리 와, 회의실로". 쉼표가 있으면 낮춤말의 끝으로도 본다.
    let plain = || {
        let ends = ["네", "더라", "거든", "잖아", "구나"].iter().any(|end| key.ends_with(end));
        ends && key.chars().nth(2).is_some() && !lexicon::contains(key)
    };
    let set_off = || {
        let ends = [
            "네", "라", "거든", "잖아", "나", "군", "다", "지", "자", "어", "아", "해", "게", "래", "대", "까", "니",
            "냐", "와", "워", "줘", "돼", "마",
        ];
        token.has_comma() && !supposes(key) && !links(key) && ends.iter().any(|end| key.ends_with(end))
    };
    polite || past() || plain() || set_off() || ["니다", "죠", "줘", "줄래", "봐"].iter().any(|end| key.ends_with(end))
}

/// "하면", "오시면"처럼 뒤에 말이 이어져야 하는 가정인지 여부. "왔으면"은 바라는 말로 끝난 것일 수 있다.
fn supposes(key: &str) -> bool {
    let Some(stem) = key.strip_suffix("면은").or_else(|| key.strip_suffix('면')) else { return false };
    let wish = stem
        .strip_suffix('으')
        .and_then(|stem| stem.chars().last())
        .is_some_and(|c| (c as u32).wrapping_sub('가' as u32) % 28 == 20);
    #[rustfmt::skip]
    const NOUNS: [&str; 32] = ["화면", "장면", "측면", "표면", "정면", "전면", "라면", "냉면", "방면", "외면", "당면", "도면", "평면", "겉면", "양면", "국면", "단면", "벽면", "바닥면", "대면", "직면", "옆면", "앞면", "뒷면", "복면", "읍면", "숙면", "쫄면", "빔면", "국수면", "컵라면", "봉지라면"];
    // "더라면", "가려면"의 "라면"은 음식이 아니다.
    let food = key == "라면" || ["컵라면", "봉지라면"].iter().any(|noun| key.ends_with(noun));
    let noun = NOUNS.iter().any(|noun| key.ends_with(noun)) && (food || !key.ends_with("라면"));
    const VERBS: [&str; 10] = ["하면", "되면", "가면", "오면", "보면", "사면", "주면", "쓰면", "자면", "타면"];
    let listed = key.chars().count() == 2 && lexicon::contains(key) && !VERBS.contains(&key);
    !stem.is_empty() && !wish && !noun && !listed
}

/// 뒤에 명사가 와야 하는 말인지 여부. "진행하는", "새로운"
fn describes(key: &str) -> bool {
    let made = || {
        DESCRIBES
            .iter()
            .filter_map(|end| key.strip_suffix(end))
            .any(|noun| noun.chars().nth(1).is_some() && lexicon::contains(noun))
    };
    // "김유신"처럼 이름일 수 있다.
    let named = || {
        let first = key
            .chars()
            .next()
            .is_some_and(|first| "김이박최정강조윤장임한오서신권황안송전홍유고문양손배백허남심노".contains(first));
        key.ends_with('신') && key.chars().count() == 3 && first
    };
    DESCRIBING.iter().any(|end| key.ends_with(end)) && !named()
        || !lexicon::contains(key) && (made() || key.strip_suffix('던').is_some_and(|stem| !stem.is_empty()))
        // 받침 뒤에는 조사 "는"이 오지 않는다. "있는", "먹는"
        || key.strip_suffix('는').and_then(|stem| stem.chars().last()).is_some_and(closed)
        || ["하는", "되는", "가는", "오는", "보는", "나오는", "들어가는", "그런", "이런"].contains(&key)
}

fn closed(c: char) -> bool {
    is_hangul(c) && !(c as u32 - '가' as u32).is_multiple_of(28)
}

fn links(key: &str) -> bool {
    let linked = LINKS.iter().any(|end| key.ends_with(end)) && key != "어서";
    let past = ["고", "는데", "지만", "으니까"].iter().any(|end| {
        key.strip_suffix(end)
            .and_then(|stem| stem.chars().last())
            .is_some_and(|c| is_hangul(c) && (c as u32 - '가' as u32) % 28 == 20)
    });
    // "먹고", "퇴근하고". "간다고", "오라고"는 옮긴 말의 끝이다.
    let quotes = || ["다고", "라고", "냐고", "자고"].iter().any(|end| key.ends_with(end));
    let joins = key.ends_with('고') && key.chars().nth(1).is_some() && !quotes();
    // "나와서", "챙겨서"처럼 줄어든 것. "안내서"는 명사다.
    let contracted = || {
        key.strip_suffix('서').is_some_and(|stem| {
            let last =
                stem.chars().last().filter(|&c| is_hangul(c) && !closed(c)).map(|c| (c as u32 - '가' as u32) / 28 % 21);
            // ㅏ, ㅐ, ㅓ, ㅕ, ㅘ, ㅙ, ㅝ
            matches!(last, Some(0 | 1 | 4 | 6 | 9 | 10 | 14))
                && stem.chars().nth(1).is_some()
                && !lexicon::contains(stem)
        })
    };
    // "광고", "부서"는 명사다. 낱말 목록에는 "있는데"처럼 자주 쓰는 용언도 있으므로 끝이 분명하면 목록을 보지 않는다.
    linked || !lexicon::contains(key) && (past || split_josa(key).1.is_empty() && (joins || contracted()))
}

/// 문장의 끝에 오지 않는 조사가 붙은 명사인지 여부. `alone`은 문장에 이 낱말뿐인지, `short`는 많아야 두 낱말인지 여부다.
fn ends_with_josa(key: &str, alone: bool, short: bool) -> bool {
    let (stem, josa) = split_josa(key);
    if !JOSA.contains(&josa) || alone && !ALONE_JOSA.contains(&josa) {
        return false;
    }
    if matches!(josa, "은" | "는") {
        // 명사에 붙었든 "좋은", "하는"처럼 뒤를 꾸미든 문장의 끝에는 오지 않는다. 받침이 없는 이름의 "은"("하은")은 조사로 나뉘지 않는다.
        // "지금은."은 대답일 수 있다.
        return !alone || !TIMES.contains(&stem);
    }
    if ["제가", "내가", "네가", "저희가", "우리가", "누가"].contains(&key) {
        return alone || !short;
    }
    if matches!(josa, "을" | "를") {
        // "일을"의 "을"이든 "있을"의 "을"이든 뒤에 말이 온다.
        return !["가을", "마을", "노을", "고을"].iter().any(|noun| key.ends_with(noun));
    }
    // "많이", "휴가"의 끝은 조사가 아니다.
    if lexicon::contains(key) {
        return false;
    }
    let long = stem.chars().nth(1).is_some();
    let known =
        || lexicon::contains(stem) || fragment::NOUNS.contains(&stem) || PLACES.contains(&stem) || lexicon_tail(stem);
    match josa {
        "에서" | "에는" | "에서는" | "에게" | "에게는" | "한테" | "한테는" | "께서" | "으로는" => {
            long || known()
        }
        // "들어가"의 "가"는 용언의 끝이다.
        "가" => (known() || long && !stem.chars().last().is_some_and(opens_verb)) && !(short && names_person(stem)),
        // "담당은 재훈이"는 끝난 말일 수 있다.
        "이" => (known() || long && stem.ends_with(['들', '님', '분'])) && !(short && names_person(stem)),
        // "비 때문에", "하기 전에"로 끝맺는 말이 많다.
        "에" => stem != "때문" && stem != "전" && (long || known()),
        // "그걸로", "이대로"는 대답의 끝일 수 있다.
        "로" | "으로" => known() && !short,
        _ => known(),
    }
}

/// "은"을 붙여 혼자 대답이 되는 때와 정도.
#[rustfmt::skip]
const TIMES: [&str; 16] = [
    "지금", "요즘", "오늘", "내일", "어제", "가끔", "아직", "당분간", "평소", "보통", "대개", "처음", "이번", "조금", "당장", "주말",
];

/// 사람을 부르는 말로 끝나는지 여부. "팀장님", "김 대리"
fn names_person(stem: &str) -> bool {
    ["님", "분", "씨", "장", "대리", "이사", "사원", "주임", "선생", "대표"].iter().any(|end| stem.ends_with(end))
}

/// 자리와 때를 나타내는 한 글자 말.
const PLACES: [&str; 14] = ["앞", "뒤", "옆", "위", "밑", "안", "속", "때", "곳", "것", "점", "쪽", "중", "달"];

/// "가"를 붙여 용언이 되는 말의 끝인지 여부. "들어가", "올라가", "가져가"
fn opens_verb(c: char) -> bool {
    // ㅏ, ㅓ, ㅕ
    is_hangul(c) && !closed(c) && matches!((c as u32 - '가' as u32) / 28 % 21, 0 | 4 | 6)
}

/// 아는 낱말로 끝나는 이은 말인지 여부. "신제품", "주간회의"
fn lexicon_tail(stem: &str) -> bool {
    stem.char_indices().skip(1).any(|(at, _)| stem[at..].chars().nth(1).is_some() && lexicon::contains(&stem[at..]))
}

#[cfg(test)]
mod tests {
    use crate::refine::{Around, Piece, Rules, apply, refine_record};

    /// 구간들을 `silence`만큼 쉬며 말했을 때의 글.
    fn joined(texts: &[&str], silence: u64) -> String {
        let pieces: Vec<Piece> = texts.iter().map(|text| Piece { text, words: &[], language: Some("ko") }).collect();
        let spans: Vec<_> = (0..texts.len() as u64).map(|at| at * (2_000 + silence)).map(|at| at..at + 2_000).collect();
        let refined = refine_record(&pieces, Around { spans: &spans, ..Around::default() }, Rules::ALL);
        for (text, refined) in texts.iter().zip(&refined) {
            assert_eq!(apply(text, &refined.edits), refined.text);
        }
        refined.iter().map(|refined| refined.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_period_in_the_middle_of_a_sentence_is_removed() {
        for (texts, wanted) in [
            (
                &["이번 행사는.", "다음 주 토요일에.", "시청 앞 광장에서 합니다."][..],
                "이번 행사는 다음 주 토요일에 시청 앞 광장에서 합니다.",
            ),
            (&["준비물은 각자 좀.", "챙겨 오시면 됩니다."], "준비물은 각자 좀 챙겨 오시면 됩니다."),
            (&["지금 진행하는.", "공사가 있어요."], "지금 진행하는 공사가 있어요."),
            (&["그건 새로운.", "방법이에요."], "그건 새로운 방법이에요."),
            (&["자료는 받았는데.", "아직 못 봤어요."], "자료는 받았는데 아직 못 봤어요."),
            (&["그리고.", "일정을.", "바꿔야 해요."], "그리고 일정을 바꿔야 해요."),
            (&["제가.", "할게요."], "제가 할게요."),
            (&["날씨가 추워지면.", "안에서 해요."], "날씨가 추워지면 안에서 해요."),
            (&["자료를 보내면.", "확인해 볼게요."], "자료를 보내면 확인해 볼게요."),
            (&["그 일정은 아직.", "정하지 못했어요."], "그 일정은 아직 정하지 못했어요."),
            (&["지금 제일 급한 게.", "일정이에요."], "지금 제일 급한 게 일정이에요."),
            (&["비가 많이 오게 돼서.", "행사를 미뤘어요."], "비가 많이 오게 돼서 행사를 미뤘어요."),
            (&["방이 하나 더 있는데.", "넓어요."], "방이 하나 더 있는데 넓어요."),
            (&["상자를 하나 만들면.", "책을 넣을 수 있어요."], "상자를 하나 만들면 책을 넣을 수 있어요."),
            (&["처음에는.", "큰 방도 생각했거든요."], "처음에는 큰 방도 생각했거든요."),
            (&["선생님도 말씀하셨고 또.", "교장 선생님도 오셨어요."], "선생님도 말씀하셨고 또 교장 선생님도 오셨어요."),
            (&["우리가 할 일을.", "나눠서 적어 봤어요."], "우리가 할 일을 나눠서 적어 봤어요."),
            (&["시간이 되시면.", "들러 주세요."], "시간이 되시면 들러 주세요."),
            (&["하면.", "되겠네요."], "하면 되겠네요."),
            (&["예전에 쓰던.", "양식이에요."], "예전에 쓰던 양식이에요."),
            (&["어제 보내신.", "자료를 봤어요."], "어제 보내신 자료를 봤어요."),
            (&["비용이 생각보다.", "많이 나왔어요."], "비용이 생각보다 많이 나왔어요."),
            (&["제가 말씀드린 건.", "그게 아니에요."], "제가 말씀드린 건 그게 아니에요."),
            (&["물건을 챙겨서.", "나갈게요."], "물건을 챙겨서 나갈게요."),
        ] {
            assert_eq!(joined(texts, 500), wanted);
        }
    }

    #[test]
    fn a_period_that_may_end_a_sentence_is_kept() {
        for texts in [
            &["어제 다녀왔어요.", "사람이 많았어요."][..],
            &["마감은 다음 주 토요일.", "잊지 마세요."],
            &["갔어요, 어제 시장에.", "사람이 많았어요."],
            &["저도.", "같이 갈게요."],
            &["네.", "알겠습니다."],
            &["그냥.", "별일 아니에요."],
            &["토요일에.", "다른 건 없어요."],
            &["안으로 들어가.", "문을 닫아."],
            &["고기는 많이.", "채소는 조금."],
            &["비가 오기 때문에.", "못 갔어요."],
            &["이번 행사는.", "네, 말씀하세요."],
            &["꼭 온다고.", "약속했어요."],
            &["어디로 가는?", "길이에요."],
            &["어제 봐요, 시장에.", "사람이 많았어요."],
            &["그건 제가.", "언제까지 할까요?"],
            &["지금은.", "괜찮아요."],
            &["이쪽 회의실로.", "앉으세요."],
            &["담당은 팀장님이.", "일정은 정했어요?"],
            &["자료는 받았는데.", "회의는 언제예요?"],
            &["새 화면.", "예쁘네요."],
            &["이번 일정은.", "네네, 말씀하세요."],
            &["그건 아니지, 어제 와서.", "말했잖아요."],
            &["그건 아직.", "언제 정해요?"],
            &["생각보다 좁아요. 새로 산 게.", "그래서 바꿀까 해요."],
            &["생각보다 좁아요. 새로 산 게.", "바꿀까 해요."],
            &["참 이상하네 이게.", "다시 해 봤어요."],
            &["빨리 와, 회의실에.", "다들 기다려."],
            &["맛있더라, 새로 생긴 가게는.", "사람도 많고."],
            &["네, 시간 되면.", "연락드릴게요."],
            &["비가 좀 왔으면.", "날이 너무 더워요."],
            &["그분 이름은 김유신.", "장군이에요."],
        ] {
            assert_eq!(joined(texts, 500), texts.join(" "));
        }
    }

    #[test]
    fn a_noun_that_ends_like_a_condition_is_kept() {
        #[rustfmt::skip]
        let nouns = [
            "대면", "비대면", "직면", "옆면", "앞면", "복면", "읍면", "컵라면", "비빔면", "칼국수면", "도면", "이미지도면", "설계도면", "화면", "첫화면", "장면",
            "측면", "라면", "냉면", "국면", "지면", "내면", "양면", "표면", "반면", "수면", "외면", "전면", "이면", "단면", "겉면", "뒷면", "바닥면", "평면", "쫄면", "숙면",
        ];
        for noun in nouns {
            let texts = [format!("다음은 {noun}."), "그건 내일 볼게요.".to_owned()];
            assert_eq!(joined(&[&texts[0], &texts[1]], 500), texts.join(" "));
        }
        assert_eq!(
            joined(&["이번 회의는 비대면.", "자료는 미리 보낼게요."], 500),
            "이번 회의는 비대면. 자료는 미리 보낼게요."
        );
        // "가면"은 가정일 때가 많다.
        for text in ["집에 가면", "자료를 보내면", "그게 사실이라면", "일찍 알았더라면"] {
            assert_eq!(joined(&[&format!("{text}."), "연락할게요."], 500), format!("{text} 연락할게요."));
        }
    }

    #[test]
    fn a_long_silence_keeps_the_period() {
        let texts = ["이번 행사는.", "시청 앞에서 합니다."];
        assert_eq!(joined(&texts, 2_500), texts.join(" "));
        // 끝난 말일 수도 있는 것은 더 짧게 쉬었을 때만 잇는다.
        let texts = ["자료는 받았는데.", "아직 못 봤어요."];
        assert_eq!(joined(&texts, 1_500), texts.join(" "));
    }
}
