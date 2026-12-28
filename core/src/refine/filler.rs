//! 간투어를 뺀다.

use super::{
    doc::{Doc, Token},
    edit::Kind,
    value::{is_sino, parts},
    words::{UNFINISHED, has_hangul, may_end_clause, split_josa},
};

/// 다른 뜻으로 거의 쓰이지 않는 간투어.
#[rustfmt::skip]
const ALWAYS: [&str; 13] = [
    "음", "으음", "음음", "어", "어어", "흠", "흐음", "um", "umm", "uh", "uhm", "erm", "mm",
];

/// "어"가 대답일 때 뒤에 오는 말.
#[rustfmt::skip]
const AFTER_YES: [&str; 12] = [
    "알았어", "그래", "맞아", "맞아요", "응", "그럼", "좋아", "고마워", "아니야", "왔어", "나야", "여보세요",
];

/// 앞뒤가 쉼표로 끊겼을 때만 간투어인 말.
const BETWEEN_COMMAS: [&str; 8] = ["알죠", "그죠", "그치", "있잖아", "있잖아요", "그니까", "그러니까", "긍까"];

/// 할 말을 찾을 때 하는 말. 문장의 끝에 있으면 물음이다.
const SEARCHING: [&str; 6] = ["뭐지", "뭐야", "뭐더라", "뭐였지", "뭐였더라", "뭐라더라"];

/// "음" 앞에 있으면 간투어가 아니라 소리의 높이임을 알려 주는 말인지 여부.
#[rustfmt::skip]
fn modifies_note(key: &str) -> bool {
    const BEFORE: [&str; 33] = [
        "첫", "한", "이", "그", "저", "마지막", "끝", "두", "세", "네", "몇", "온", "여러", "모든", "어떤", "각", "이런", "그런", "저런",
        "다음", "높은", "낮은", "같은", "다른", "짧은", "긴", "맑은", "고운", "정확한", "틀린", "나쁜", "양과", "도",
    ];
    BEFORE.contains(&key)
}

/// 바로 뒤의 명사를 꾸미는 말인지 여부. "어려운", "낸", "있는". "저는", "오늘은"의 "는", "은"은 조사이므로 표에 있는 말만 본다.
fn describes(key: &str) -> bool {
    const VERBS: [&str; 8] = ["있는", "없는", "맞는", "치는", "부르는", "내는", "들리는", "울리는"];
    key.ends_with(['운', '든', '던', '낸', '른', '린', '친', '한', '된', '긴', '쓴'])
        || VERBS.contains(&key)
        || key.ends_with("오는") && key.chars().count() > 2
}

/// 길이의 단위 옆에 오는 다른 단위나 단위를 설명하는 말인지 여부.
fn names_unit(token: &Token) -> bool {
    const UNITS: [&str; 11] = ["cm", "km", "mm", "um", "nm", "kg", "mg", "inch", "inches", "dd", "yyyy"];
    token.among(&UNITS) || ["단위", "두께", "규격"].iter().any(|word| token.key.starts_with(word))
}

/// 단위 앞의 수인지 여부. "5", "수백", "몇", "오"
fn is_count(token: &Token) -> bool {
    // "at 5, um, maybe 6"의 "um"은 간투어다.
    token.tail.is_empty()
        && (token.key.ends_with(|c: char| c.is_ascii_digit() || "몇십백천만".contains(c)) || is_sino_word(token))
}

fn is_sino_word(token: &Token) -> bool {
    !token.key.is_empty() && token.key.chars().all(is_sino)
}

/// 끊어 말한 "그"가 사람을 가리키는지 여부. 짝이 되는 사람이나 견주는 주제가 앞뒤에 있다.
fn names_him(tokens: &[Token], at: usize, previous: Option<&Token>) -> bool {
    let josa = |t: &Token| split_josa(&t.key).1.to_owned();
    let topic = |t: &Token| matches!(josa(t).as_str(), "은" | "는") || t.is("건");
    let next = &tokens[at + 1..tokens.len().min(at + 4)];
    let paired = next.first().is_some_and(|t| {
        t.among(&["그녀", "둘이", "둘", "둘은", "누가"]) || t.key.starts_with("하나뿐") || t.is("바로")
    });
    paired
        || previous.is_some_and(|t| matches!(josa(t).as_str(), "와" | "과"))
        || previous.is_some_and(topic) && next.iter().any(topic)
}

/// ", like," 뒤에 이런 말이 오면 예를 드는 "like"가 아니다.
#[rustfmt::skip]
const AFTER_LIKE: [&str; 27] = [
    "just", "i", "we", "you", "he", "she", "they", "it", "it's", "i'm", "we're", "really", "so", "not", "maybe",
    "totally", "to", "and", "but", "if", "when", "super", "very", "kind", "actually", "literally",
    "right",
];

/// 쉼표 뒤에서 새 절을 시작하는 말.
#[rustfmt::skip]
const NEW_CLAUSE: [&str; 33] = [
    "i", "we", "you", "he", "she", "they", "it", "it's", "i'm", "we're", "that's", "there", "there's", "but", "and",
    "so", "then", "just", "what", "how", "if", "when", "which", "who", "please", "let's",
    "my", "your", "our", "this", "can", "could", "would",
];

/// "음", "um"처럼 소리일 뿐인 간투어를 뺀다.
pub fn sounds(doc: &mut Doc) {
    sweep(doc, sound);
}

/// "뭐랄까", "you know"처럼 뜻이 있는 말로도 쓰는 간투어를 뺀다.
pub fn phrases(doc: &mut Doc) {
    sweep(doc, phrase);
}

fn sweep(doc: &mut Doc, filler: fn(&Doc, usize, usize) -> Option<usize>) {
    doc.sweep(|doc, at| {
        let mut end = at;
        while let Some(len) = filler(doc, at, end) {
            end += len;
        }
        if end == at {
            return at + 1;
        }
        remove(doc, at, end);
        at
    });
}

/// `at`에 있는 간투어의 토큰 수. `first`부터 `at` 앞까지는 간투어다.
fn sound(doc: &Doc, first: usize, at: usize) -> Option<usize> {
    let tokens = &doc.tokens;
    let token = tokens.get(at).filter(|t| !t.quoted)?;
    // 간투어 바로 뒤는 앞이 끊긴 것과 같다.
    let after_filler = at > first;
    let previous = first.checked_sub(1).map(|i| &tokens[i]);
    let next = tokens.get(at + 1);
    let fresh = after_filler || previous.is_none_or(|t| t.paused);
    let starts = |words: &[&str]| next.is_some_and(|t| words.iter().any(|word| t.key.starts_with(word)));
    let kept = match token.key.as_str() {
        // "음, 맛있다!"는 감탄이다.
        "음" if !after_filler && doc.starts_sentence(at) && exclaims(doc, at) => true,
        // "Um is a filler word."
        "um" | "uh" if next.is_some_and(|t| t.among(&["is", "was", "as", "isn't", "단위", "단위로"])) => true,
        // "높은 음 낮은 음"의 "음"은 소리의 높이다.
        "음" if !after_filler && previous.is_some_and(|t| t.tail.is_empty() && modifies_note(&t.key)) => true,
        // "반 음 내려서", "반 음 틀렸어요". "세 시 반 음 그때"의 "반"은 시각이고 "우리 반 음 올해"의 "반"은 학급이다.
        "음" if previous.is_some_and(|t| t.tail.is_empty() && t.is("반")) => {
            let before = first.checked_sub(2).map(|i| &tokens[i]);
            !before.is_some_and(|t| {
                t.key.ends_with('시')
                    || t.among(&["우리", "옆", "같은", "다른", "저희"])
                    || is_count(t)
                    || t.key.ends_with("학년")
            })
        }
        // "음 낮춰서 불러 주세요", "음 맞춰 볼게요"
        "음" if token.tail.is_empty()
            && !starts(&["올리브"])
            && starts(&[
                "낮", "높", "올려", "올리", "내리", "내려", "맞추", "맞춰", "간격", "길이", "이탈", "소거", "조절",
                "조율", "변화", "빼고", "떨어", "따라", "잡아",
            ]) =>
        {
            true
        }
        // "제일 어려운 음 불러 볼게요", "악보에 있는 음"
        "음" if !after_filler
            && previous.is_some_and(|t| t.tail.is_empty() && describes(&t.key))
            && (next.is_none_or(|t| t.is("내"))
                || starts(&[
                    "좋아", "불러", "부르", "연습", "읽", "맞", "찾", "쳐", "치", "적어", "적으", "다시", "들어",
                    "들려", "눌러", "잡", "틀", "기억",
                ])) =>
        {
            true
        }
        // "어 자로 끝나는 말", "모음 어 발음"
        "어" if token.tail.is_empty()
            && (starts(&["자로", "자를", "자가", "발음", "소리", "빼고", "대신", "모양"])
                || previous.is_some_and(|t| t.among(&["모음", "글자", "발음", "받침"]))) =>
        {
            true
        }
        // "어 어 하다가 놓쳤어요"
        "어" if previous.is_some_and(|t| t.is("다르고")) && starts(&["달라"]) => true,
        "어" if next.is_some_and(|t| t.is("어")) && tokens.get(at + 2).is_some_and(|t| t.key.starts_with('하')) => {
            true
        }
        "어" if previous.is_some_and(|t| t.is("아")) && next.is_some_and(|t| t.is("이")) => true,
        // "어어 하다가 넘어졌어요", "음음 하고 목을 풀었어요"
        "어어" | "음음" | "으음" if starts(&["하"]) && !starts(&["하지만"]) => true,
        // "어어, 조심해!"
        "어어" if exclaims(doc, at) => true,
        // "흠"은 흉이라는 명사이기도 하다. 끊어 말했고 앞의 말과 이어지지 않을 때만 간투어다. "흠 없는 제품", "얼룩, 흠, 긁힘"
        "흠" | "흐음" => {
            let ended = |t: &Token| {
                matches!(split_josa(&t.key).1, "은" | "는" | "에" | "에는")
                    || may_end_clause(&t.key)
                    || t.among(&["그건", "이건", "저건", "그게", "이게", "저게", "난", "전"])
            };
            let opens = after_filler || doc.starts_sentence(at);
            let apart = opens || previous.is_some_and(|t| t.paused && ended(t));
            // "흠 그건"의 뒤의 말은 명사 "흠"에 이어질 수 없다.
            let thinks = opens && starts(&["그건", "그게", "그거", "이건", "글쎄", "그럼", "그러"]);
            !(token.paused && apart || thinks)
        }
        // "맛없다 하고", "이래요"로 옮긴 남의 말에 있는 "어"는 그 사람의 말이다.
        "어" | "음" if !doc.starts_sentence(at) && retells(doc, at) => true,
        // "아 어 오 우"
        "어" | "음"
            if [previous, next].into_iter().flatten().any(|t| t.among(&["오", "우", "으", "도", "레", "솔"])) =>
        {
            true
        }
        // "어, 왜?", "어 왔니?"는 부르는 말에 답한 것이다.
        "어" if !after_filler
            && doc.starts_sentence(at)
            && (token.ends() || doc.tokens[doc.sentence_end(at) - 1].asks() && doc.sentence_end(at) - at <= 3) =>
        {
            true
        }
        // 물음 뒤의 "어"와 혼자 말한 "어"는 대답이다.
        "어" | "음" | "으음"
            if !after_filler && previous.is_none_or(Token::asks) && (token.ends() || next.is_none()) =>
        {
            true
        }
        "어" if !after_filler && previous.is_some_and(Token::asks) => true,
        // 사용자가 대답하는 말이거나 되묻는 말이다. "아 다르고 어 다르다"
        "어" | "음" => {
            token.asks()
                || next.is_some_and(|t| t.among(&AFTER_YES) && (fresh || t.paused))
                || next.is_some_and(|t| {
                    t.key.starts_with("다르") || t.key.starts_with('하') || t.among(&["이탈", "소거", "높이"])
                })
        }
        // "5 mm", "몇 mm", "수백 um", "cm, mm, km"는 단위다.
        "mm" | "um"
            if token.core.starts_with('M')
                || previous.is_some_and(|t| is_count(t) || names_unit(t))
                || next.is_some_and(names_unit) =>
        {
            true
        }
        "um" if previous.is_some_and(|t| t.among(&["say", "says", "said", "saying"])) => true,
        "mm" => !(fresh && token.paused),
        "uh" | "um" => next.is_some_and(|t| t.among(&["huh", "oh", "hum"])) || token.core.ends_with('M'),
        _ => false,
    };
    (token.among(&ALWAYS) && !kept).then_some(1)
}

fn retells(doc: &Doc, at: usize) -> bool {
    let end = doc.sentence_end(at).min(at + 10);
    doc.tokens[at..end].iter().any(|t| t.among(&["하고", "이러고", "이래요", "하면서", "이러면서"]))
}

fn exclaims(doc: &Doc, at: usize) -> bool {
    doc.tokens[doc.sentence_end(at) - 1].tail.contains('!')
}

/// [`sound`]와 같다.
fn phrase(doc: &Doc, first: usize, at: usize) -> Option<usize> {
    let tokens = &doc.tokens;
    let token = tokens.get(at).filter(|t| !t.quoted)?;
    let after_filler = at > first;
    let previous = first.checked_sub(1).map(|i| &tokens[i]);
    let next = tokens.get(at + 1);
    let fresh = after_filler || previous.is_none_or(|t| t.paused);
    let sentence_goes_on = next.is_some() && !token.ends();
    let mid = previous.is_some_and(|t| !t.ends()) || after_filler;
    let set_off = fresh && token.has_comma();
    // "그게 뭐랄까 하고", "엄마가 뭐라고 하나"는 문장의 서술어다.
    let asked = || previous.is_some_and(|t| matches!(split_josa(&t.key).1, "이" | "가") || t.among(&["이게", "그게"]));
    let quoted = |next: Option<&Token>| next.is_none_or(|t| t.key.starts_with(['하', '싶']));
    match token.key.as_str() {
        "뭐랄까" => return (sentence_goes_on && !quoted(next)).then_some(1),
        // "범인은 그, 아니면 그의 형이에요"의 "그"는 사람이다.
        "그" if next.is_some_and(|t| t.among(&["아니면", "또는", "혹은", "그리고", "하고"])) => {
            return None;
        }
        // "우승자는 그, 준우승자는 저예요", "나와 그, 둘이 갔어요"의 "그"는 사람이다. "가격은 그, 만 원이에요"와 다르다.
        "그" if token.has_comma() && names_him(tokens, at, previous) => return None,
        // 말을 찾느라 끊긴 "그"
        "그" if (token.has_comma() || token.tail.contains("..") || token.tail.contains('…')) && sentence_goes_on => {
            return Some(1);
        }
        "그" if next.is_some_and(|t| t.among(&SEARCHING) && !t.ends()) && !quoted(tokens.get(at + 2)) => {
            return Some(2);
        }
        "뭐더라" | "뭐였더라" if sentence_goes_on && fresh && !asked() && !quoted(next) => return Some(1),
        _ if token.among(&BETWEEN_COMMAS) => return (mid && set_off && sentence_goes_on).then_some(1),
        "you" | "i" => {
            let second = next.filter(|_| token.tail.is_empty())?;
            let phrase = token.is("you") && second.is("know") || token.is("i") && second.is("mean");
            let closed = second.has_comma() && tokens.len() > at + 2 || second.tail.starts_with('.') && mid;
            // "it's you know kind of hard"
            let cut_in = token.is("you") && previous.is_some_and(|t| t.among(&["it's", "is", "was"]));
            let corrects = second.is("mean") && may_correct(tokens, first, at + 2);
            return (phrase && !second.asks() && (fresh && closed || cut_in) && !corrects).then_some(2);
        }
        "like" => {
            let example = !after_filler && !next.is_some_and(|t| t.among(&AFTER_LIKE));
            let verb = previous.is_some_and(|t| t.is("like"));
            return (set_off && !example && !verb && sentence_goes_on).then_some(1);
        }
        _ => {}
    }
    None
}

/// `first` 앞의 말을 "I mean"으로 고친 것일 수 있는지 여부. `at`은 "I mean"의 다음이다.
///
/// 고친 말은 [`repair`](super::repair)가 먼저 바꾼다. 거기에서 어느 말을 고친 것인지 알지 못했으면 신호를 남겨야 뒤에서 고칠 수 있다.
fn may_correct(tokens: &[Token], first: usize, at: usize) -> bool {
    #[rustfmt::skip]
    const SUBJECTS: [&str; 24] = [
        "i", "you", "we", "they", "he", "she", "it", "who", "what", "how", "why", "there", "that's", "there's", "let's", "if", "when",
        "do", "did", "does", "can", "don't", "just", "come",
    ];
    // 아직 끝나지 않은 말이라 고칠 것이 없다. "it's, I mean, complicated"
    #[rustfmt::skip]
    const OPEN: [&str; 24] = [
        "is", "was", "are", "were", "am", "be", "it's", "that's", "he's", "she's", "they're", "we're", "you're", "i'm", "and", "but", "so",
        "because", "just", "really", "very", "like", "well", "then",
    ];
    let (Some(previous), Some(next)) = (first.checked_sub(1).map(|i| &tokens[i]), tokens.get(at)) else { return false };
    if previous.among(&OPEN) {
        return false;
    }
    let pronoun = next.key.split_once('\'').is_some_and(|(word, _)| SUBJECTS.contains(&word));
    if next.among(&SUBJECTS) || pronoun {
        // "I'll call Tom, I mean, I'll call Tim"은 같은 말로 다시 시작했다.
        let again = tokens.get(at + 1).is_some_and(|second| {
            tokens[..first].windows(2).rev().take(20).any(|pair| pair[0].key == next.key && pair[1].key == second.key)
        });
        // "They open early, I mean, they close early"는 같은 말로 끝난다.
        let last = tokens[at..].iter().find(|t| t.ends() || t.paused);
        return again || last.is_some_and(|last| last.key == previous.key);
    }
    // 문장을 새로 시작했으면 값이나 이름을 대는 것일 때만 고친 말일 수 있다. "Meet at three. I mean, four."
    let named = || next.among(&["the", "a", "an", "my", "at", "on", "in", "to", "for"]);
    !previous.ends() || !parts(tokens, at).is_empty() || named()
}

/// `at` 앞의 쉼표가 간투어 때문에 생긴 것이 아니라 항목을 나누는 것인지 여부. "call the bank, um, pick up the laundry, and email Sarah"
///
/// "we need, um, milk, eggs, and bread"의 쉼표는 항목을 나누지 않는다. 앞말이 항목의 끝인 것이 분명할 때만 참이다.
fn divides_items(tokens: &[Token], from: usize, at: usize) -> bool {
    #[rustfmt::skip]
    const OWNERS: [&str; 14] = ["the", "a", "an", "my", "your", "our", "his", "her", "their", "some", "this", "that", "these", "those"];
    #[rustfmt::skip]
    const TASKS: [&str; 44] = [
        "call", "pick", "email", "buy", "send", "book", "ask", "check", "clean", "write", "finish", "pay", "order", "schedule", "review",
        "update", "fix", "drop", "wash", "meet", "text", "return", "print", "submit", "reply", "prepare", "grab", "water", "walk", "feed",
        "cook", "read", "sign", "set", "confirm", "cancel", "renew", "invite", "test", "move", "upload", "download", "remind", "get",
    ];
    // 이 말 뒤의 동사는 새 항목이 아니다. "can you, um, call the bank, and"
    #[rustfmt::skip]
    const LEADS: [&str; 34] = [
        "i", "you", "we", "they", "he", "she", "it", "who", "to", "please", "can", "could", "will", "would", "should", "must", "may", "might",
        "shall", "don't", "didn't", "doesn't", "won't", "can't", "just", "also", "then", "and", "or", "let's", "never", "always", "gonna", "me",
    ];
    // 뒤에 목적어나 보어가 오는 말. "we need, um, milk, and eggs"
    #[rustfmt::skip]
    const TAKES: [&str; 34] = [
        "need", "needs", "want", "wants", "buy", "get", "gets", "got", "have", "has", "had", "bring", "take", "takes", "took", "like", "likes", "love",
        "make", "see", "find", "be", "been", "being", "am", "so", "very", "really", "not", "than", "about", "feel", "looks", "seems",
    ];
    let (Some(previous), Some(next)) = (tokens.get(at - 1), tokens.get(at)) else { return false };
    let end = (at..tokens.len()).find(|&i| tokens[i].ends()).map_or(tokens.len(), |i| i + 1);
    if has_hangul(&previous.key) {
        // "우유, 음, 계란, 빵 사 와", "우유, 계란, 음, 빵 사 와"
        let bare = |t: &Token| {
            has_hangul(&t.key)
                && split_josa(&t.key).1.is_empty()
                && !may_end_clause(&t.key)
                && !t.among(&UNFINISHED)
                && !t.among(&ALWAYS)
                && !["아니", "정정"].iter().any(|word| t.key.starts_with(word))
        };
        let before =
            at.checked_sub(2).filter(|&i| i >= from).is_some_and(|i| tokens[i].has_comma() && bare(&tokens[i]));
        let after = next.has_comma() && at + 1 < end && !tokens[at + 1].among(&ALWAYS) && bare(&tokens[at + 1]);
        return bare(previous) && bare(next) && (before || after);
    }
    // 뒤에 ", and"가 있거나 앞에 쉼표나 쌍점이 있어야 늘어놓은 것이다.
    let closes = (at..end.saturating_sub(1)).any(|i| tokens[i].has_comma() && tokens[i + 1].among(&["and", "or"]));
    let opened = (from..at - 1).any(|i| tokens[i].has_comma() || tokens[i].tail.contains(':'));
    let named = at.checked_sub(2).filter(|&i| i >= from).is_some_and(|i| tokens[i].among(&OWNERS));
    let task = next.among(&TASKS) && !previous.among(&LEADS) && !previous.among(&UNFINISHED);
    // "buy milk, um, eggs, and bread". "it looked, um, cold, and I left"는 새 절이 이어지므로 아니다.
    let single = next.has_comma()
        && tokens.get(at + 1).is_some_and(|t| t.among(&["and", "or"]))
        && tokens.get(at + 2).is_some_and(|t| !t.among(&NEW_CLAUSE))
        && !previous.among(&TAKES)
        && !previous.among(&LEADS)
        && !previous.among(&UNFINISHED)
        && !previous.key.ends_with("ed");
    // "the charger, um, the adapter, and the cable". "the shop, um, closes early, and"의 "the shop"은 주어다.
    let named = named && next.among(&OWNERS);
    closes && named || (closes || opened) && task || single
}

/// `at`부터 `end` 앞까지의 간투어를 빼고 남은 말의 부호와 대문자를 맞춘다.
pub fn remove(doc: &mut Doc, at: usize, end: usize) {
    let starts = doc.starts_sentence(at);
    let capital = doc.tokens[at].core.starts_with(|c: char| c.is_ascii_uppercase());
    let last = &doc.tokens[end - 1];
    let (tail, comma) = (last.tail.clone(), last.paused);
    let ends = last.ends();
    let means = last.is("mean");
    doc.cut(at..end, Kind::Filler);
    if starts {
        if let Some(next) = doc.tokens.get_mut(at).filter(|_| capital) {
            next.capitalize(Kind::Filler);
        }
        return;
    }
    // 아직 빼지 않은 "like"는 건너뛴다.
    let next = doc.tokens[at.min(doc.tokens.len())..].iter().find(|t| !t.is("like"));
    // "I mean"은 절 사이에 오므로 뒤의 "I'd", "we've"도 새 절을 연다. "he told me, um, he'd call"에서는 앞말에 이어진다.
    let shortened = |next: &Token| {
        let subjects = ["i", "we", "you", "he", "she", "they", "it", "that", "there"];
        next.key.split_once('\'').is_some_and(|(subject, _)| subjects.contains(&subject))
    };
    let opens = next.is_some_and(|next| next.among(&NEW_CLAUSE) || means && shortened(next));
    // "Hey, um, quick update"의 쉼표는 부르는 말 때문에 있다.
    let calls = doc.tokens[at - 1].among(&[
        "hey", "hi", "hello", "well", "okay", "ok", "yes", "yeah", "no", "so", "first", "second", "third", "finally",
    ]);
    let lists = divides_items(&doc.tokens, doc.sentence_start(at - 1), at);
    let previous = &mut doc.tokens[at - 1];
    if ends {
        // "봐요 음."의 마침표는 앞말의 것이다.
        previous.set_tail(tail, Kind::Filler);
    } else if comma
        && &*previous.tail == ","
        && !may_end_clause(&previous.key)
        && !calls
        && !lists
        && (!opens || previous.among(&UNFINISHED))
    {
        // "at, um, 7 am"의 쉼표는 간투어 때문에 생긴 것이다.
        previous.set_tail("", Kind::Filler);
    }
    previous.paused = true;
}
