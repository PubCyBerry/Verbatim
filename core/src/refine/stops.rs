//! 말을 쉰 자리에 찍힌 마침표를 뺀다. "이번 행사는. 다음 주 토요일에. 시청 앞에서 합니다."
//!
//! 음성 모델은 구간마다 끝에 마침표를 찍으므로, 말하다 쉬면 문장의 가운데에도 마침표가 남는다. 끝난 문장의 마침표를 빼면 두 문장이 붙어 뜻을
//! 알기 어려워지므로, 끝나지 않은 것이 구간의 마지막 낱말로 분명할 때만 뺀다.

use std::ops::Range;

use super::{
    doc::{Break, Doc, Token},
    edit::Kind,
    fragment,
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
const ALONE_JOSA: [&str; 7] = ["은", "는", "이", "가", "을", "를", "의"];

/// 뒤에 말이 이어져야 하는 부사와 접속하는 말.
#[rustfmt::skip]
const LEADS: [&str; 70] = ["그리고", "그래서", "그런데", "근데", "그러면", "하지만", "또는", "혹은", "및", "아주", "너무", "매우", "되게", "굉장히", "약간", "가장", "제일", "일단", "우선", "이제", "만약", "만약에", "왜냐하면", "특히", "사실", "사실은", "그", "이", "저", "막", "좀", "이렇게", "그렇게", "저렇게", "그러니까", "그니까", "그냥", "다시", "계속", "아마", "이번", "다음", "저번", "지난", "여러", "한", "두", "세", "우리", "저희", "안", "못", "잘", "꼭", "다", "매주", "더", "덜", "건", "이건", "그건", "저건", "게", "이게", "그게", "저게", "걸", "이걸", "그걸", "저걸"];

/// 한 낱말로도 대답이 되는 말. "그냥.", "그러니까."
#[rustfmt::skip]
const ANSWERS: [&str; 34] = ["그", "이", "저", "막", "좀", "너무", "이렇게", "그렇게", "저렇게", "그러니까", "그냥", "다시", "다음", "저번", "지난", "다", "잘", "꼭", "못", "안", "이번", "우리", "저희", "한", "두", "세", "더", "덜", "건", "게", "걸", "이걸", "그걸", "저걸"];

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
const OPENERS: [&str; 16] =
    ["네", "예", "아", "어", "음", "자", "아니", "아니요", "응", "맞아요", "맞습니다", "그래", "그래요", "안녕하세요", "감사합니다", "오케이"];

/// `spans`는 구간마다 말한 시간이다. 바로 뒤에 같은 사람이 이어 말한 구간들이어야 한다.
pub fn run(doc: &mut Doc, spans: &[Range<u64>]) {
    for at in 1..doc.tokens.len() {
        let [last, next] = [&doc.tokens[at - 1], &doc.tokens[at]];
        if last.piece() == next.piece() || next.lead != Break::None || last.tail != "." || !last.ends() || last.quoted {
            continue;
        }
        let (Some(before), Some(after)) = (spans.get(last.piece()), spans.get(next.piece())) else { continue };
        let silence = after.start.saturating_sub(before.end);
        if silence <= LONGEST_MS && goes_on(doc, at, silence) {
            doc.tokens[at - 1].set_tail("", Kind::Notation);
        }
    }
}

/// `at`의 앞말로 끝난 구간의 문장이 `at`에서 이어지는지 여부.
fn goes_on(doc: &Doc, at: usize, silence: u64) -> bool {
    let next = &doc.tokens[at];
    let sentence = &doc.tokens[doc.sentence_start(at - 1)..at];
    let Some((last, before)) = sentence.split_last() else { return false };
    // "3시에"처럼 수로 시작해도 된다.
    if !last.core.ends_with(is_hangul) || next.among(&OPENERS) {
        return false;
    }
    // "갔어요, 어제 시장에."는 앞에서 문장이 끝났다.
    if before.iter().any(finishes) {
        return false;
    }
    let alone = before.iter().all(|token| token.key.is_empty());
    if LEADS.contains(&&*last.key) {
        return !alone || !last.among(&ANSWERS);
    }
    // 이어지는 말도 접속하는 말로 시작하면 앞의 말을 그만두고 새로 시작한 것이다.
    let restarts = next.among(&CONNECTIVES);
    let asks = doc.tokens[doc.sentence_end(at) - 1].asks();
    if supposes(&last.key) {
        return !restarts;
    }
    if links(&last.key) {
        // 뒤가 물음이거나 "어,"로 뜸을 들이며 시작했으면 다른 이야기일 때가 많다. 뜸 들인 말은 이미 빠졌다.
        let turns = asks || !next.opens_piece();
        return (!alone || last.key.ends_with("는데")) && !restarts && !turns && silence <= SOON_MS;
    }
    // "그건 제가.", "이쪽으로.", "담당은 팀장님이."는 짧은 대답일 수 있다.
    let short = before.iter().filter(|token| !token.key.is_empty()).count() < 2;
    !restarts && (describes(&last.key) || ends_with_josa(&last.key, alone, short) && !(short && asks))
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
    polite || past() || ["니다", "죠", "줘", "줄래", "봐"].iter().any(|end| key.ends_with(end))
}

/// "하면", "오시면"처럼 뒤에 말이 이어져야 하는 가정인지 여부. "왔으면"은 바라는 말로 끝난 것일 수 있다.
fn supposes(key: &str) -> bool {
    let Some(stem) = key.strip_suffix("면은").or_else(|| key.strip_suffix('면')) else { return false };
    let wish = stem
        .strip_suffix('으')
        .and_then(|stem| stem.chars().last())
        .is_some_and(|c| (c as u32).wrapping_sub('가' as u32) % 28 == 20);
    // "화면", "도면"은 명사다.
    let noun = lexicon::contains(key) && !["하면", "되면", "가면", "오면", "보면"].contains(&key);
    !stem.is_empty() && !wish && !noun
}

/// 뒤에 명사가 와야 하는 말인지 여부. "진행하는", "새로운"
fn describes(key: &str) -> bool {
    let made = || {
        DESCRIBES
            .iter()
            .filter_map(|end| key.strip_suffix(end))
            .any(|noun| noun.chars().nth(1).is_some() && lexicon::contains(noun))
    };
    DESCRIBING.iter().any(|end| key.ends_with(end))
        || !lexicon::contains(key) && (made() || key.strip_suffix('던').is_some_and(|stem| !stem.is_empty()))
        // 받침 뒤에는 조사 "는"이 오지 않는다. "있는", "먹는"
        || key.strip_suffix('는').and_then(|stem| stem.chars().last()).is_some_and(closed)
        || ["하는", "되는", "가는", "오는", "보는", "나오는", "들어가는", "그런", "이런"].contains(&key)
}

fn closed(c: char) -> bool {
    is_hangul(c) && !(c as u32 - '가' as u32).is_multiple_of(28)
}

fn links(key: &str) -> bool {
    let linked = LINKS.iter().any(|end| key.ends_with(end) && key.len() > end.len());
    let past = ["고", "는데", "지만", "으면", "으니까"].iter().any(|end| {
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
    !lexicon::contains(key) && split_josa(key).1.is_empty() && (linked || past || joins || contracted())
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
    // "많이", "휴가", "가을"의 끝은 조사가 아니다.
    if lexicon::contains(key) {
        return false;
    }
    let long = stem.chars().nth(1).is_some();
    let known =
        || lexicon::contains(stem) || fragment::NOUNS.contains(&stem) || PLACES.contains(&stem) || lexicon_tail(stem);
    match josa {
        "을" | "를" | "에서" | "에는" | "에서는" | "에게" | "에게는" | "한테" | "한테는" | "께서" | "으로는" => {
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
        let refined = refine_record(&pieces, Around { before: None, spans: &spans }, Rules::ALL);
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
        ] {
            assert_eq!(joined(texts, 500), texts.join(" "));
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
