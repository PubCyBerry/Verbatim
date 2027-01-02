//! 하던 말을 맺지 않고 같은 낱말부터 다시 말한 곳에서 앞의 토막을 뺀다. 언어 모델 없이 한다.

use std::ops::Range;

use super::tok::{Tok, read};
use crate::refine::words::is_hangul;

/// 말한 낱말 하나.
struct Word<'a> {
    raw: &'a str,
    letters: String,
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[rustfmt::skip]
const FILLERS: [&str; 55] = [
    "음", "어", "그", "뭐", "뭐지", "뭐냐", "이제", "막", "좀", "약간", "그러니까", "그니까", "근데", "그런데", "그냥", "사실", "아", "앗", "자", "저기", "있잖아", "있잖아요", "뭐랄까", "뭐랄까요",
    "그게", "이게", "이렇게", "그리고", "또", "그럼", "아무튼", "암튼", "그래가지고", "아이고", "아유", "뭔가", "인제", "뭐더라", "뭐냐면", "다만", "에이", "뭐였지", "뭐야", "그치", "그렇지", "그렇게", "oh", "um", "uh", "so", "well", "like", "okay", "hey", "just",
];

/// 뒤의 이름을 꾸미는 동사인지 여부. "산", "만든", "쓰던"
fn describes(tok: &Tok) -> bool {
    const OTHERS: [&str; 14] =
        ["안", "매일", "일단", "이번", "잠깐", "얼른", "한", "제일", "정말", "오늘", "내일", "원", "잔뜩", "전"];
    let last = tok.core.chars().last().filter(|c| is_hangul(*c));
    let ends = last.is_some_and(|c| matches!((c as u32 - 0xac00) % 28, 4 | 8));
    tok.value.is_none()
        && !tok.is(&OTHERS)
        && !tok.ends_in(&["면", "거든", "만"])
        && (ends && tok.josa().is_empty() || tok.ends_in(&["는", "던", "은"]) && !tok.is_verb())
}

#[rustfmt::skip]
const TITLES: [&str; 32] = [
    "씨", "님", "팀장", "대리", "부장", "과장", "차장", "사장", "선배", "후배", "엄마", "아빠", "언니", "오빠", "동생", "할머니", "할아버지", "이모", "삼촌", "고모", "친구", "아내", "남편", "선생", "부모", "인턴",
    "어머니", "아버지", "교수", "원장", "기사", "여보",
];

/// 사람을 부르는 말인지 여부.
fn is_title(word: &str) -> bool {
    TITLES.iter().any(|title| word.ends_with(title))
}

/// 일을 하는 사람을 가리키는 말인지 여부.
fn is_person(tok: &Tok) -> bool {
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

/// 문장을 맺은 말인지 여부.
fn closes(word: &Word) -> bool {
    const TAILS: [&str; 11] = ["겨", "워", "춰", "쳐", "져", "꺼", "써", "둬", "셔", "때", "파"];
    word.raw.ends_with(['.', '?', '!'])
        || word.letters.is_ascii()
        || read(word.raw).iter().all(|tok| {
            // "만나"의 "나"와 "나와"의 "와"는 조사가 아닐 수 있다.
            let looks = matches!(tok.josa(), "나" | "와") || tok.ends_in(&TAILS);
            tok.is_verb() || tok.is_surely_verb() || tok.level().is_some() || looks
        })
}

/// 문장의 처음인지 여부.
fn begins_at(words: &[Word], at: usize) -> bool {
    at == 0 || words[at - 1].raw.ends_with(['.', '?', '!'])
}

/// 말끝에 붙는 부호.
const MARKS: [char; 5] = [',', '.', '?', '!', '…'];

/// 뒤의 말로 이어지는 말끝.
const LINKS: [&str; 5] = ["면", "서", "는데", "니까", "려고"];

/// 부호를 떼고 보아도 문장을 맺은 말인지 여부. "먹었어."는 맺었고 "괜찮.", "하려고."는 맺지 않았다.
fn finished(word: &Word) -> bool {
    let bare = Word { raw: word.raw.trim_end_matches(MARKS), letters: word.letters.clone() };
    let links = LINKS.iter().any(|tail| word.letters.ends_with(tail));
    // "재밌"은 "재밌더라"를 말하다 만 것이다.
    let last = word.letters.chars().last().filter(|c| ('가'..='힣').contains(c));
    let broken = last.is_some_and(|c| (c as u32 - 0xac00) % 28 == 20);
    let ends = closes(&bare) || word.letters.ends_with(['혀', '켜', '려']);
    ends && !links && !broken && word.letters.chars().count() > 1
}

/// 같은 아이를 가리키는 말.
const KIDS: [&str; 4] = ["아이", "애", "애기", "아기"];

/// 조사만 다를 수 있는 같은 이름인지 여부.
fn alike(a: &Word, b: &Word) -> bool {
    let (one, other) = (read(a.raw), read(b.raw));
    let ([one], [other]) = (&one[..], &other[..]) else { return false };
    let named = |tok: &Tok| tok.value.is_none() && !tok.is_verb() && !tok.stem().is_empty();
    a.letters == b.letters
        || named(one)
            && named(other)
            && (one.stem() == other.stem() || KIDS.contains(&one.stem()) && KIDS.contains(&other.stem()))
}

/// 부호로 끊은 앞의 토막 `run`과, 같은 이름부터 다시 시작한 뒤의 문장.
struct Opening {
    /// 토막의 낱말. 군말은 뺀다.
    said: Vec<usize>,
    /// 뒤의 문장에 남은 낱말.
    later: Vec<usize>,
    marked: bool,
}

fn opening(words: &[Word], run: &Range<usize>) -> Option<Opening> {
    let filler = |at: usize| read(words[at].raw).iter().all(|tok| tok.is(&FILLERS));
    let said: Vec<usize> = run.clone().filter(|&at| !filler(at)).collect();
    let inner = (run.start..run.end - 1).any(|at| words[at].raw.ends_with(MARKS));
    let begins = (0..run.start).rev().find(|&at| !filler(at)).is_none_or(|at| words[at].raw.ends_with(MARKS));
    let one = |next: &Word| {
        let pair = (words[said[0]].letters.as_str(), next.letters.as_str());
        alike(&words[said[0]], next) || matches!(pair, ("제가", "저희가") | ("내가", "우리가"))
    };
    let again = said.len() == 1 && words.get(run.end).is_some_and(one);
    if run.end >= words.len() || said.is_empty() || said.len() > 6 || inner || !begins && !again {
        return None;
    }
    let end = (run.end..words.len()).find(|&at| begins_at(words, at + 1)).unwrap_or(words.len() - 1);
    let later: Vec<usize> = (run.end..=end.min(run.end + 8)).filter(|&at| !filler(at)).collect();
    // "동생이, 동생 친구가 왔어"의 뒤의 "동생"은 친구를 꾸민다.
    let bare = |at: usize| read(words[at].raw).iter().all(|tok| tok.josa().is_empty());
    if let [one, two, ..] = later[..]
        && !bare(said[0])
        && bare(one)
        && !bare(two)
        && !said.iter().any(|&at| alike(&words[at], &words[two]))
        // "청소기가 자꾸 청소기 전원이 자꾸"는 고쳐 말한 것이고, "친구가 결혼을, 친구 동생이 결혼을"은 사람이 다르다.
        && !(said.len() > 1
            && !read(words[said[0]].raw).iter().any(is_person)
            && later.iter().any(|&at| words[at].letters == words[said[said.len() - 1]].letters))
    {
        return None;
    }
    Some(Opening { said, later, marked: words[run.end - 1].raw.ends_with(MARKS) })
}

/// 하던 말을 맺지 않고 같은 낱말부터 다시 말한 곳에서 앞의 토막을 뺀 글. "문서를 첨부, 문서를 다시 첨부해서 보냅니다."
///
/// 모델의 답 없이 고치므로, 뺀 말이 뒤에 모두 있거나 같은 자리에서 바뀐 것이 분명할 때만 한다.
pub fn trim(text: &str) -> Option<String> {
    let mut trimmed = None;
    // 한 번에 하나씩 뺀다.
    for _ in 0..5 {
        let Some(next) = trim_once(trimmed.as_deref().unwrap_or(text)) else { break };
        trimmed = Some(next);
    }
    trimmed
}

fn trim_once(text: &str) -> Option<String> {
    if text.contains('\n') {
        return None;
    }
    let words: Vec<Word> = text.split_whitespace().map(|raw| Word { raw, letters: letters(raw) }).collect();
    if words.iter().any(|word| word.letters.is_empty()) {
        return None;
    }
    let run = (1..words.len()).find_map(|end| {
        let starts = (end.saturating_sub(6)..end).filter(|&at| at == 0 || words[at - 1].raw.ends_with(MARKS));
        // 입력란을 다루는 스레드에서 부르므로, 부호가 붙었고 같은 말이 다시 나온 곳만 자세히 본다.
        let marked = words[end - 1].raw.ends_with(MARKS);
        let near = &words[end..words.len().min(end + 4)];
        let again =
            |from: usize| words[from..end].iter().any(|word| near.iter().any(|next| next.letters == word.letters));
        starts.filter(|&from| marked && again(from)).map(|from| from..end).find(|run| is_abandoned(&words, run))
    })?;
    let at = |word: &Word| word.raw.as_ptr() as usize - text.as_ptr() as usize;
    let (from, to) = (at(&words[run.start]), at(&words[run.end]));
    let mut rest = text[to..].to_owned();
    if words[run.start].raw.starts_with(|c: char| c.is_ascii_uppercase())
        && rest.starts_with(|c: char| c.is_ascii_lowercase())
    {
        rest[..1].make_ascii_uppercase();
    }
    Some(format!("{}{rest}", &text[..from]))
}

/// 혼자서는 뜻이 없어 뒤의 말이 있어야 하는 부사.
#[rustfmt::skip]
const ADVERBS: [&str; 14] =
    ["너무", "자꾸", "아직", "다시", "빨리", "벌써", "이미", "많이", "계속", "진짜", "정말", "거의", "안", "못"];

const ASKS: [&str; 9] = ["어디", "어떻게", "왜", "언제", "누구", "누가", "뭐", "무슨", "얼마"];

/// 부호로 끊은 토막 `run`이 버린 말인지 여부.
///
/// 모델의 답도 알림도 없이 빼므로, 낱말이 도중에 끊겼거나 토막의 말이 바로 뒤에 모두 그대로 있을 때만 그렇다고 본다.
fn is_abandoned(words: &[Word], run: &Range<usize>) -> bool {
    let word = |at: usize| words[at].letters.as_str();
    let Some(Opening { said, later, marked }) = opening(words, run) else { return false };
    let (last, led) = (said[said.len() - 1], said.len() - 1);
    // "사과 하나, 사과 주스 하나"처럼 사이에 다른 말이 끼지 않고 처음부터 이어져야 한다.
    let along = later.len() > said.len() && said[..led].iter().zip(&later).all(|(a, b)| word(*a) == word(*b));
    if !marked || !along {
        return false;
    }
    if word(last).is_ascii() {
        // "I can. I can do it."의 "I can."은 온전한 대답이다.
        // "Do you want to?"와 "Take one,"도 온전한 말일 수 있다.
        const OPEN: [&str; 9] = ["the", "a", "an", "is", "are", "was", "there", "my", "your"];
        return led > 0
            && words[last].raw.ends_with(',')
            && OPEN.contains(&word(last))
            && word(last) == word(later[led]);
    }
    let toks = |at: usize| read(words[at].raw);
    let marks = |at: usize| toks(at).iter().any(|tok| !tok.josa().is_empty());
    if LINKS.iter().any(|tail| word(last).ends_with(tail)) || finished(&words[last]) || is_whole_verb(word(last)) {
        return false;
    }
    let near = || later[led..].iter().copied().take(3).enumerate();
    // "문서를 첨부, 문서를 다시 첨부해서", "비가 올. 비가 많이 오면"
    let root = |c: Option<char>| c.filter(|c| ('가'..='힣').contains(c)).map(|c| (c as u32 - 0xac00) / 28);
    let single = word(last).chars().count() == 1;
    let coda = word(last).chars().last().filter(|c| ('가'..='힣').contains(c)).map_or(0, |c| (c as u32 - 0xac00) % 28);
    // "재밌", "없", "괜찮"으로 끝나는 이름은 없다.
    let broken = matches!(coda, 6 | 18 | 20);
    let stands = led > 0 && said[..led].iter().any(|&at| marks(at) || toks(at).iter().any(|tok| tok.value.is_some()));
    let cut = (broken || stands)
        && near().any(|(_, at)| {
            let (now, begun) = (word(at), word(at).strip_prefix(word(last)));
            let acts = toks(at).iter().any(|tok| tok.is_verb() || tok.is_surely_verb() || tok.requests());
            // "일찍 가, 일찍 가야 자리 있어"
            let turns = toks(at).iter().any(Tok::supposes) || now.ends_with(['야', '도']) || now.ends_with("니까");
            let resumed =
                single && matches!(coda, 4 | 8) && root(now.chars().next()) == root(word(last).chars().next());
            !turns && begun.is_some_and(|rest| !rest.is_empty()) && acts || resumed && now != word(last) && !marks(at)
        });
    // "고양이가 밥을, 고양이가 어제부터 밥을 안 먹어"
    let same = near().any(|(gap, at)| {
        let before = at.checked_sub(1).map(toks).unwrap_or_default();
        // "우리 형이, 우리 작은 형이"의 "작은"은 다른 사람을 말한다.
        let plain = gap == 0
            || before
                .iter()
                .all(|tok| tok.value.is_some() || !tok.josa().is_empty() && !describes(tok) || tok.is(&ADVERBS));
        // "왜? 왜 안 와?"는 두 번 물은 것이다.
        let loose = led > 0 && (ADVERBS.contains(&word(last)) || ASKS.contains(&word(last)));
        // "조금만, 조금만 더 기다려 줘"처럼 낱말 하나를 되풀이한 것은 힘주어 말한 것일 수 있다.
        plain && word(at) == word(last) && (marks(last) && led > 0 || loose)
            || loose && ASKS.contains(&word(last)) && gap == 0 && word(at).starts_with(word(last))
    });
    cut || same
}

/// "가", "사"처럼 한 글자로 온전히 시키거나 말하는 동사인지 여부.
fn is_whole_verb(word: &str) -> bool {
    #[rustfmt::skip]
    const VERBS: [&str; 26] = [
        "가", "와", "사", "자", "봐", "해", "써", "줘", "꺼", "켜", "내", "타", "놔", "둬", "빼", "떠", "서", "펴", "쳐", "져", "깨", "나", "돼", "커", "매", "펴",
    ];
    VERBS.contains(&word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_start_is_dropped_without_the_model() {
        for (said, want) in [
            ("차가 없, 차가 없어서 못 가.", "차가 없어서 못 가."),
            ("비가 올. 비가 많이 오면 그냥 집에 있자.", "비가 많이 오면 그냥 집에 있자."),
            (
                "회의 끝났어. 강아지가 밥을, 강아지가 어제부터 밥을 안 먹어.",
                "회의 끝났어. 강아지가 어제부터 밥을 안 먹어.",
            ),
            ("Is there, is there any coffee left?", "Is there any coffee left?"),
            ("문서를 첨부, 문서를 다시 첨부해서 보냅니다.", "문서를 다시 첨부해서 보냅니다."),
            ("저는 괜찮. 저는 아무 때나 괜찮습니다.", "저는 아무 때나 괜찮습니다."),
            ("그 영화 재밌. 그 영화 생각보다 재밌더라.", "그 영화 생각보다 재밌더라."),
            ("어제 산, 어제 사 온 귤이 벌써 물렀어.", "어제 사 온 귤이 벌써 물렀어."),
        ] {
            assert_eq!(trim(said).as_deref(), Some(want), "{said}");
        }
        for said in [
            "사과, 사과 주스, 사과 식초 사 와.",
            "너 먼저 가. 너 먼저 가면 나는 버스 탈게.",
            "전화 줘. 전화 줘도 못 받을 수 있어.",
            "민수 와? 민수 와서 좀 도와 달라고 해.",
            "조금만, 조금만 더 기다려 줘.",
            "Take one, take one more for later.",
            "Do you want to? Do you want to go home?",
            "나는 우리는 다르다고 생각해.",
            "우리 팀, 우리 팀장님 다 오신대.",
            "문제는 돈. 문제는 시간도 없다는 거야.",
            "거실 창문이, 거실 문이 열려 있어.",
            "사과 하나, 사과 주스 하나 주세요.",
            "빨간 거 하나, 빨간 거 말고 파란 거 하나.",
            "일찍 가, 일찍 가야 자리 있어.",
            "민수가 먼저, 민수가 나중에 간대.",
            "우리 형이, 우리 작은 형이 데리러 갈 거야.",
            "내가 우리가 이길 거라고 했잖아.",
            "제가 저희가 내일까지 견적을 보내드릴게요.",
            "시간 돼, 시간 괜찮으시면 내일 잠깐 뵐 수 있을까요?",
            "왜? 왜 안 와?",
            "화장실 불이, 화장실 전등이 나갔는데 언제 고쳐 주실 수 있어요?",
            "화장실 불, 화장실 환풍기 꺼 줘.",
            "이 반은, 이 반에서 제일 시끄러워.",
            "불을 켜면, 불을 끄면 안 보여.",
            "고기 두 근, 고기 양념 사 와.",
            "딸기 우유, 딸기 맛 우유 사 와.",
            "저녁은 언제? 저녁은 뭐 먹어?",
            "이거 어때? 이거 살까?",
            "점심 먹었어. 점심 먹고 약도 먹었어.",
            "서류를 보냈어요. 서류를 확인해 주세요.",
            "내일 3시에, 내일 비 온대.",
            "집에 가면, 집에 도착하면 약 먹고 전화해.",
            "학교 앞에, 학교 뒤에 다 찾아봤어.",
            "거실 불이, 거실 창문이 다 고장 났어.",
            "문 열어. 문 빨리 열어.",
            "We need to pay rent, we have to buy milk.",
            "Did you eat? Did you take your pills?",
            "I can. I can do it.",
            "차가 막혀, 차가 너무 막혀.",
            "제가 저희 팀을 맡았어요.",
        ] {
            assert_eq!(trim(said), None, "{said}");
        }
    }
}
