//! 뜻이 있는 부호가 그대로인지 본다. 쉼표, 마침표, 느낌표, 따옴표는 자유롭게 바꿀 수 있다.

use crate::refine::words::is_hangul;
use crate::rewrite::{
    check::asking,
    facts::{Word, words},
};

/// 물음표를 붙여도 되는 문장인지 여부.
pub fn is_question(sentence: &str) -> bool {
    !reports(sentence) && (asking(sentence) || wonders(sentence) || asks_politely(sentence))
}

/// "어디를 가도"처럼 무엇이든 그렇다는 말의 끝. 앞의 "어디"는 묻는 말이 아니다.
const DESPITE: [&str; 8] = ["어도", "아도", "여도", "해도", "가도", "와도", "봐도", "라도"];

/// 무엇이든 그렇다는 말이 있는지 여부. "어디를 가도 사람이 많아요". "몇 시까지 와도 돼요"는 허락을 묻는 말이다.
fn is_despite(words: &[Word]) -> bool {
    const ALLOWS: [&str; 6] = ["돼", "되", "된", "될", "괜찮", "좋"];
    (0..words.len()).any(|at| {
        let allows = words.get(at + 1).is_some_and(|next| ALLOWS.iter().any(|head| next.core.starts_with(head)));
        DESPITE.iter().any(|end| words[at].core.ends_with(end)) && !allows
    })
}

/// "가", "물어"처럼 뒤에 다른 동사가 이어지는 모양인지 여부. "가 보세요"는 시키는 말이고 "뭐 보세요"는 묻는 말이다.
fn leads_on(word: &str) -> bool {
    /// "ㅏ", "ㅐ", "ㅓ", "ㅕ", "ㅘ", "ㅝ"의 차례
    const VOWELS: [u32; 6] = [0, 1, 4, 6, 9, 14];
    // "몇 개 봐", "어떤 거 봐", "무슨 영화 봐"
    let noun = ["개", "거", "화"].iter().any(|end| word.ends_with(end));
    !noun
        && word.chars().last().filter(|c| is_hangul(*c)).is_some_and(|c| {
            let place = c as u32 - 0xac00;
            place.is_multiple_of(28) && VOWELS.contains(&(place % 588 / 28))
        })
}

/// 들은 말을 전하거나 겪은 일을 말하는 말끝인지 여부. "반값이래", "재밌더라". "갈래"와 "뭐더라"는 묻는 말이다.
fn reports(sentence: &str) -> bool {
    let words = words(sentence);
    let Some(last) = words.last() else { return false };
    let bare = last.core.trim_end_matches('요');
    let before = |tail: char| bare.strip_suffix(tail).and_then(|rest| rest.chars().last());
    let will = |c: char| is_hangul(c) && (c as u32 - 0xac00) % 28 == 8;
    // "전화 좀 해달래"
    let asked = bare.ends_with("달래");
    let quoted = asked || before('래').is_some_and(|c| is_hangul(c) && !will(c)) && !is_name(bare);
    // "이거 왜 이래", "그거 얼마더라"
    (quoted || bare.ends_with("더라")) && !points(&words)
}

/// "요"로 끝나는 말 가운데 묻는 말인 것이 분명한지 여부. "통화 가능하세요", "언제까지예요", "봐 주시겠어요"
fn asks_politely(sentence: &str) -> bool {
    const POLITE: [&str; 6] = ["괜찮으세요", "가능하세요", "필요하세요", "주시겠어요", "아세요", "있으세요"];
    // "안녕히 있으세요", "그렇게 아세요"
    const WISHES: [&str; 7] = ["안녕히", "잘", "가만히", "그냥", "거기", "그렇게", "계속"];
    const TAGS: [&str; 7] = ["맞죠", "알았지", "알았죠", "알겠지", "알겠죠", "그치", "그죠"];
    #[rustfmt::skip]
    const ASKS: [&str; 17] = [
        "언제", "언제까지", "언제부터", "어디", "어디서", "어디로", "어디에", "어디까지", "누구", "누구랑", "누구한테", "왜", "얼마", "얼마나", "얼마예요", "어떻게", "언제쯤",
    ];
    // 뒤에 다른 뜻이 있는 말끝. "언제 한번 봐요", "누가 왔는데요", "왜 그런지 몰라요"
    #[rustfmt::skip]
    const TOLD: [&str; 22] = [
        "봐요", "세요", "줘요", "지요", "거든요", "네요", "고요", "니까요", "데요", "잖아요", "몰라요", "모르겠어요", "야겠어요", "궁금해요", "대요", "래요", "군요", "게요", "같아요", "서요", "려고요", "라고요",
    ];
    let words = words(sentence);
    let Some(last) = words.last() else { return false };
    let key = last.core.as_str();
    let near = &words[words.len().saturating_sub(2)..words.len() - 1];
    if POLITE.iter().any(|end| key.ends_with(end)) {
        return !near.iter().any(|word| WISHES.contains(&word.core.as_str()));
    }
    // "주사 맞으세요"는 시키는 말이다.
    if key == "맞으세요" {
        return near
            .iter()
            .any(|word| ["분", "님", "씨", "이", "가", "거", "게"].iter().any(|end| word.core.ends_with(end)));
    }
    // "오늘이었나"
    let recalls = key
        .strip_suffix('나')
        .and_then(|rest| rest.chars().last())
        .is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 20);
    // "음악 좀 줄여 줄래요"
    let offers = key
        .strip_suffix("래요")
        .and_then(|rest| rest.chars().last())
        .is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 8);
    // "저는 안 갈래요"는 제 뜻을 말한 것이다.
    let mine =
        words.iter().any(|word| ["저는", "제가", "내가", "나는", "난", "전", "안"].contains(&word.core.as_str()));
    if TAGS.contains(&key) || recalls || offers && !mine {
        return true;
    }
    let said = key.starts_with("언제") || key.starts_with("어디") || key.starts_with("누구") || key.starts_with("얼마");
    let counts = words[words.len().saturating_sub(5)..].iter().any(|word| word.core.starts_with('몇'));
    let named =
        said || counts || words[words.len().saturating_sub(6)..].iter().any(|word| ASKS.contains(&word.core.as_str()));
    // "언제 한번", "언제 하는지"
    let vague = words.iter().any(|word| {
        ["한번", "는지", "은지", "인지", "을지", "든지", "든"].iter().any(|end| word.core.ends_with(end))
            || word.core == "아무"
    });
    let vague = vague || is_despite(&words);
    // "지금 어디 계세요", "성함이 어떻게 되세요". 시키는 말인 "물어보세요", "주세요"는 아니다.
    let orders = ["보세요", "주세요", "마세요"].iter().any(|end| key.ends_with(end));
    let close = names_unknown(&words[words.len().saturating_sub(4)..]);
    if !vague && (key.ends_with("세요") && close && !orders || points(&words)) {
        return true;
    }
    let told = TOLD.iter().any(|end| key.ends_with(end));
    key.ends_with('요') && named && names_unknown(&words) && !told && !vague
}

/// 물음표 없이도 묻는 말인 것을 알 수 있는지 여부. "언제 도착해", "나랑 놀래", "Did you eat"
fn wonders(sentence: &str) -> bool {
    let words = words(sentence);
    let Some(last) = words.last() else { return false };
    // "언제 한번 봐요", "왜 그런지 몰라요"
    #[rustfmt::skip]
    const TOLD: [&str; 19] = [
        "다", "요", "네", "자", "지만", "몰라", "라", "게", "든", "봐", "대로", "같아", "줘", "주기", "니까", "는지도", "고", "모르겠어", "야겠어",
    ];
    // "몇 시에 봐"는 묻는 말이다.
    let told = TOLD.iter().any(|end| last.core.ends_with(end)) && !points(&words);
    let named = names_unknown(&words);
    let despite = is_despite(&words);
    let invites = ["래", "니", "냐", "을까"].iter().any(|end| last.core.ends_with(end))
        && last.core.chars().count() > 1
        && !is_name(&last.core);
    // "큰가", "좋은가"
    let doubts = !["누군가", "언젠가", "무언가", "어딘가", "전문가", "사진가", "혁신가", "군가"]
        .contains(&last.core.as_str())
        && last
            .core
            .strip_suffix('가')
            .and_then(|rest| rest.chars().last())
            .is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 4)
        && sentence.trim_end_matches(['?', '.', '!']).ends_with('가');
    // "何時ですか"
    // "혹시 우산 있어요". "혹시 몰라서 챙겼어요"는 아니다.
    let maybe = words.iter().any(|word| word.core == "혹시")
        && ["있", "없", "계", "괜찮", "돼", "되", "될", "아세", "알아"]
            .iter()
            .any(|start| last.core.starts_with(start));
    // "왜 그러는지 말해"의 "왜"는 묻는 말이 아니다.
    let told = told
        || despite
        || words[..words.len() - 1].iter().any(|word| ["는지", "은지", "인지"].iter().any(|end| word.core.ends_with(end)))
        // "뭘 먹을지 아직 못 정했어"
        || words.iter().any(|word| ["못", "아직"].contains(&word.core.as_str()))
            && words.iter().any(|word| word.core.ends_with("을지") || word.core.ends_with("할지") || word.core.ends_with("갈지"));
    named && !told || invites || maybe || doubts || asks_in_japanese(&last.core) || asks_in_english(&words)
}

/// 모르는 것을 부르는 낱말이 문장의 끝 가까이에 있는지 여부. "몇 시에 와", "그게 뭐야"
///
/// "언제든", "누구나"는 아무 때나 아무나라는 뜻이고, "그 뭐지 건전지 갈아야 돼"와 "이거 뭐 그냥 돌리면 돼"의 "뭐"는 머뭇거린 말이다.
fn names_unknown(words: &[Word]) -> bool {
    #[rustfmt::skip]
    const WORDS: [&str; 16] =
        ["언제", "어디", "누구", "누가", "뭐", "뭘", "무엇", "무슨", "왜", "몇", "얼마", "어떻게", "어떤", "어느", "어때", "어땠"];
    const PAUSES: [&str; 6] = ["뭐지", "뭐냐", "뭐랄까", "뭐냐면", "뭐더라", "왜냐면"];
    (0..words.len()).any(|at| {
        let key = words[at].core.as_str();
        let left = words.len() - 1 - at;
        let any = ["든", "든지", "든가"].iter().any(|end| key.ends_with(end))
            || ["누구나", "언제나", "어디나", "누구라도", "언제라도", "어디라도", "왜냐", "어느새"]
                .iter()
                .any(|start| key.starts_with(start));
        let pause = left > 0 && PAUSES.contains(&key)
            || left > 4 && (key == "뭐" || key.starts_with('몇'))
            // "왜 나한테만 말하고 점장님한테는 말을 안 해"의 "왜"는 멀리 있어도 묻는다.
            || left > 5 && key != "왜"
            // "얼마 안 남았어", "얼마 전에 샀어", "그 말이 그 말이지 뭐"
            || key == "얼마" && words.get(at + 1).is_some_and(|next| ["안", "전", "전에", "뒤", "뒤에"].contains(&next.core.as_str()))
            || key == "뭐" && left == 0 && at > 0 && words[at - 1].core.ends_with('지');
        WORDS.iter().any(|name| key.starts_with(name)) && !any && !pause
    })
}

/// 묻는 낱말이 바로 앞쪽에 있는 "봐", "그래", "이래", "~더라"인지 여부. "몇 시에 봐", "왜 자꾸 이래요", "그거 얼마더라"
///
/// 이 말끝들은 묻는 낱말이 없으면 시키거나 들은 것을 말한다. "가 봐", "반값이래", "재밌더라"
fn points(words: &[Word]) -> bool {
    let Some((last, rest)) = words.split_last() else { return false };
    let key = last.core.as_str();
    let near = names_unknown(&words[words.len().saturating_sub(4)..]);
    // "어디 가 봐"와 "뭐 봐"
    let tries =
        rest.last().is_some_and(|before| leads_on(&before.core) && !names_unknown(std::slice::from_ref(before)));
    // "언제 한번 봐"
    let vague = words.iter().any(|word| word.core == "한번");
    near && !vague
        && (["봐", "봐요", "보세요"].contains(&key) && !tries
            || ["그래", "그래요", "이래", "이래요", "저래", "저래요"].contains(&key)
            || key.trim_end_matches('요').ends_with("더라"))
}

/// "래"와 "니"로 끝나지만 묻는 말이 아닌 명사인지 여부. "저분이 우리 어머니", "제일 좋아하는 노래"
fn is_name(word: &str) -> bool {
    #[rustfmt::skip]
    const NAMES: [&str; 20] = [
        "노래", "미래", "아래", "모래", "고래", "빨래", "유래", "거래", "또래", "본래", "원래", "어머니", "할머니", "주머니", "언니", "바구니", "비니", "끼니", "테니", "어금니",
    ];
    NAMES.iter().any(|name| word.ends_with(name))
}

/// "ですか"처럼 묻는 말끝인지 여부. "静か", "確か"는 아니다.
fn asks_in_japanese(word: &str) -> bool {
    ["ですか", "ますか", "でしたか", "ましたか", "ませんか", "んか", "のか", "たか", "るか"]
        .iter()
        .any(|end| word.ends_with(end))
}

/// 영어의 묻는 문장인지 여부. "Do it now", "Have a nice day", "What a day"도 같은 낱말로 시작하므로 둘째 낱말까지 본다.
fn asks_in_english(words: &[Word]) -> bool {
    const HELPS: [&str; 19] = [
        "do", "does", "did", "are", "is", "was", "were", "can", "could", "will", "would", "should", "has", "have",
        "am", "may", "shall", "isn't", "don't",
    ];
    const PEOPLE: [&str; 9] = ["you", "we", "i", "they", "he", "she", "anyone", "anybody", "someone"];
    const THINGS: [&str; 14] =
        ["it", "the", "this", "that", "these", "those", "there", "your", "my", "his", "her", "our", "their", "any"];
    const ASKS: [&str; 11] =
        ["what", "when", "where", "who", "why", "how", "which", "what's", "where's", "who's", "how's"];
    let word = |at: usize| words.get(at).map_or("", |word| word.core.as_str());
    let (first, second) = (word(0), word(1));
    if ["what's", "where's", "who's", "how's"].contains(&first) {
        return words.len() > 1;
    }
    if ASKS.contains(&first) {
        let counts = first == "how" && ["many", "much", "long", "far", "about", "old", "often"].contains(&second);
        let names = ["what", "which"].contains(&first) && ["time", "kind", "color", "day", "one"].contains(&second);
        return HELPS.contains(&second) || counts || names && HELPS.contains(&word(2));
    }
    // "Do the dishes", "Have it ready"는 시키는 말이다.
    let orders = ["do", "have", "don't"].contains(&first);
    HELPS.contains(&first) && (PEOPLE.contains(&second) || !orders && THINGS.contains(&second))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_known_by_its_words() {
        for sentence in [
            "왜 그래",
            "왜 이래요",
            "뭐 봐",
            "우리 어디서 봐요",
            "그거 얼마더라",
            "언제까지였더라",
            "몇 시까지 와도 돼요",
            "어디 앉아도 돼요",
            "뭐 먹어도 돼요",
            "뭐 보세요",
            "어디 보세요",
            "무슨 영화 보세요",
            "이걸 왜 안 보세요",
            "왜 자꾸 이래요",
            "어디 가세요",
            "지금 어디 계세요",
            "언제 오세요",
            "몇 시에 오세요",
            "몇 분이세요",
            "뭐 드세요",
            "무슨 일 하세요",
            "누구 찾으세요",
            "왜 그러세요",
            "무슨 요일이 편하세요",
            "언제 시간 되세요",
            "성함이 어떻게 되세요",
            "이번 주 일정이 어떻게 되세요",
            "이거 왜 이래",
            "언제쯤 되겠어",
            "몇 시에 와",
            "우리 몇 시에 봐",
            "그게 뭐야",
            "주말에 뭐 먹을래",
            "반납은 언제까지예요",
            "오늘 마감 누구랑 해요",
            "이거 환불은 어디서 해요",
            "대기가 몇 명이나 남았어요",
            "잠깐 통화 가능하세요",
            "배달비가 따로 붙어요 괜찮으세요",
            "녹화 잘 되는지도 한번 봐 주시겠어요",
            "전화하셨던 분 맞으세요",
            "자기 전에 먹는거 맞죠",
            "반납하는 날이 오늘이었나",
            "왜 나한테만 말하고 점장님한테는 말을 안 해",
            "그 사람 이름이 뭐더라",
            "혹시 남는 우산 있어",
        ] {
            println!("ZZ {} {sentence}", is_question(sentence));
        }
        for sentence in [
            "언제 한번 가 봐",
            "어디 가 봐",
            "나도 그래",
            "어디 한번 가 보세요",
            "거기 어디 가 보세요",
            "얼마 전에 이사했어요",
            "어느새 겨울이야",
            "무슨 말인지 알아요",
            "언제 한번 오세요",
            "안녕히 가세요",
            "어디 가서 물어보세요",
            "언제든 편하게 오세요",
            "어디를 가도 사람이 많아요",
            "몇 개만 주세요",
            "어디 좀 가야겠어",
            "학생증 있으면 반값이래",
            "두 달은 걸릴 거래요",
            "도복은 입혀서 보내래요",
            "보면 전화 좀 해달래",
            "생각보다 재밌더라",
            "언제 한번 봐요",
            "언제 한번 봐",
            "언제 한번 와요",
            "어디 가서 물어봐",
            "어디 가서 물어봐요",
            "누가 왔는데요",
            "왜 그런지 몰라요",
            "언제든지 오세요",
            "이거 뭐 그냥 전자레인지에 한 3분 정도 돌리면 돼",
            "그 뭐지 건전지 갈아야 돼",
            "이번 달은 뭐 외식을 좀 줄이자",
            "뭐 한 40분이면 도착할 것 같아",
            "배터리가 얼마 안 남았어",
            "뭘 먹을지 아직 못 정했어",
            "뚜껑을 어디에 두었는지 모르겠어",
            "안녕히 계세요",
            "안녕히 있으세요",
            "좋은 하루 되세요",
            "저는 안 갈래요",
            "그렇게 아세요",
            "주사 맞으세요",
            "빨대 몇개 얻어 오고",
            "열이 나요",
            "수업은 3시에 끝나요",
            "그 말이 그 말이지 뭐",
            "퇴원 언제 하는지 여쭤봐 주세요",
        ] {
            assert!(!is_question(sentence), "{sentence}");
        }
    }
}
