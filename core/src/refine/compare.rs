//! 글만 내는 언어 모델의 결과를 규칙의 결과와 같은 형식으로 바꾸고, 믿을 수 있는지 확인한다.

use super::edit::{Edit, Kind};

/// 띄어 쓴 낱말과 글에서의 자리.
pub struct Word<'a> {
    pub start: usize,
    pub end: usize,
    pub text: &'a str,
    pub key: String,
}

pub fn words(text: &str) -> Vec<Word<'_>> {
    let word = |part: &'_ str| {
        let start = part.as_ptr() as usize - text.as_ptr() as usize;
        (start, start + part.len())
    };
    let words = text.split_whitespace().map(|part| {
        let (start, end) = word(part);
        let core = part.trim_matches(|c: char| !c.is_alphanumeric());
        let key = core.chars().map(|c| if c == '’' { '\'' } else { c }).flat_map(char::to_lowercase).collect();
        Word { start, end, text: &text[start..end], key }
    });
    words.collect()
}

/// 견주는 두 글의 낱말 수를 곱한 값의 한도. 견주는 데 드는 메모리가 이 값에 비례한다.
///
/// 문장마다 나눠 견주므로 보통은 이 값의 천분의 일도 되지 않는다. 넘으면 앞뒤의 같은 부분만 짝짓는다.
const LONGEST: usize = 4_000_000;

/// 두 글에서 같은 낱말의 짝. 순서를 지키면서 가장 많이 짝짓는다.
pub fn pairs(old: &[Word], new: &[Word]) -> Vec<(usize, usize)> {
    let same = |a: &Word, b: &Word| a.key == b.key && (!a.key.is_empty() || a.text == b.text);
    let head = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let (rest_old, rest_new) = (&old[head..], &new[head..]);
    let tail = rest_old.iter().rev().zip(rest_new.iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let (middle_old, middle_new) = (&rest_old[..rest_old.len() - tail], &rest_new[..rest_new.len() - tail]);
    if middle_old.len() * middle_new.len() > LONGEST {
        let shift = new.len() - tail;
        return (0..head).map(|i| (i, i)).chain((0..tail).map(|k| (old.len() - tail + k, shift + k))).collect();
    }
    let width = middle_new.len() + 1;
    // best[i * width + j]는 middle_old[i..]와 middle_new[j..]에서 짝지을 수 있는 낱말의 수.
    let mut best = vec![0u32; (middle_old.len() + 1) * width];
    for i in (0..middle_old.len()).rev() {
        for j in (0..middle_new.len()).rev() {
            let skip = best[(i + 1) * width + j].max(best[i * width + j + 1]);
            let paired = same(&middle_old[i], &middle_new[j]).then(|| best[(i + 1) * width + j + 1] + 1);
            best[i * width + j] = skip.max(paired.unwrap_or(0));
        }
    }
    let mut pairs: Vec<_> = (0..head).map(|i| (i, i)).collect();
    let (mut i, mut j) = (0, 0);
    while i < middle_old.len() && j < middle_new.len() {
        // 되풀이한 말은 앞의 것을 뺀 것으로 보도록, 뒤에서도 짝지을 수 있으면 뒤로 미룬다.
        if best[(i + 1) * width + j] == best[i * width + j] {
            i += 1;
        } else if same(&middle_old[i], &middle_new[j]) {
            pairs.push((head + i, head + j));
            (i, j) = (i + 1, j + 1);
        } else {
            j += 1;
        }
    }
    let (from_old, from_new) = (old.len() - tail, new.len() - tail);
    pairs.extend((0..tail).map(|k| (from_old + k, from_new + k)));
    pairs
}

/// 두 글을 견주어 `source`를 `refined`로 바꾸는 고친 곳을 찾는다. [`apply`](super::apply)하면 `refined`가 된다.
///
/// 종류는 뺀 말과 새 말의 모양으로 짐작한다.
pub fn compare(source: &str, refined: &str) -> Vec<Edit> {
    let (old, new) = (words(source), words(refined));
    let mut edits: Vec<Edit> = Vec::new();
    let mut push = |start: usize, end: usize, kind: Kind, text: &str| {
        let before = &source[start..end];
        let same = |(a, b): &(char, char)| a == b;
        let front: usize = before.chars().zip(text.chars()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
        let (before, text) = (&before[front..], &text[front..]);
        let back: usize =
            before.chars().rev().zip(text.chars().rev()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
        let (start, end, text) = (start + front, end - back, &text[..text.len() - back]);
        if start == end && text.is_empty() {
            return;
        }
        match edits.last_mut().filter(|last| last.end == start && last.kind == kind) {
            Some(last) => (last.end, last.text) = (end, format!("{}{text}", last.text)),
            None => edits.push(Edit { start, end, kind, text: text.to_owned() }),
        }
    };
    // 짝지은 낱말 뒤부터 다음에 짝지은 낱말 앞까지가 바뀐 곳이다.
    let (mut i, mut j) = (0usize, 0usize);
    let end = (old.len(), new.len());
    for (next_old, next_new) in pairs(&old, &new).into_iter().chain([end]) {
        let from = i.checked_sub(1).map_or(0, |i| old[i].end);
        let from_new = j.checked_sub(1).map_or(0, |j| new[j].end);
        let to = old.get(next_old).map_or(source.len(), |word| word.start);
        let to_new = new.get(next_new).map_or(refined.len(), |word| word.start);
        let (cut, put) = (&old[i..next_old], &new[j..next_new]);
        match (cut, put) {
            ([], _) => push(from, to, kind_of_new(put), &refined[from_new..to_new]),
            ([first, ..], []) => {
                let kind = kind_of_cut(&old, i, next_old);
                let gap = &refined[from_new..to_new];
                // 줄바꿈으로 바뀐 공백은 뺀 말과 따로 적는다.
                let gap_kind = if gap.contains('\n') { Kind::Layout } else { kind };
                push(from, first.start, gap_kind, gap);
                push(first.start, to, kind, "");
            }
            ([first, ..], [first_new, ..]) => {
                push(from, first.start, Kind::Layout, &refined[from_new..first_new.start]);
                let kind = if cut.iter().any(|word| is_cue(&word.key)) { Kind::Repair } else { kind_of_new(put) };
                push(first.start, to, kind, &refined[first_new.start..to_new]);
            }
        }
        if let (Some(a), Some(b)) = (old.get(next_old), new.get(next_new)) {
            push(a.start, a.end, Kind::Notation, b.text);
        }
        (i, j) = (next_old + 1, next_new + 1);
    }
    edits
}

/// 스스로 고친 말 앞에서 하는 말.
pub fn is_cue(key: &str) -> bool {
    const CUES: [&str; 14] = [
        "아니",
        "아니다",
        "아니라",
        "아니고",
        "아니야",
        "맞다",
        "말고",
        "no",
        "wait",
        "actually",
        "sorry",
        "mean",
        "scratch",
        "rather",
    ];
    CUES.contains(&key) || key.starts_with("정정") || key.starts_with("취소") || key.starts_with("잠깐")
}

/// 빼도 되는 간투어. 뜻이 있는 쓰임도 있는 말까지 든다.
fn is_filler(key: &str) -> bool {
    const FILLERS: [&str; 46] = [
        "음",
        "으음",
        "어",
        "어어",
        "흠",
        "아",
        "그",
        "저",
        "저기",
        "이제",
        "뭐",
        "뭐지",
        "뭐야",
        "뭐랄까",
        "뭐더라",
        "막",
        "좀",
        "약간",
        "그니까",
        "그러니까",
        "근데",
        "그런데",
        "그냥",
        "자",
        "네",
        "있잖아",
        "있잖아요",
        "알죠",
        "um",
        "umm",
        "uh",
        "uhm",
        "er",
        "hmm",
        "like",
        "you",
        "know",
        "so",
        "well",
        "basically",
        "okay",
        "oh",
        "i",
        "mean",
        "right",
        "그래",
    ];
    key.is_empty() || FILLERS.contains(&key)
}

fn kind_of_cut(old: &[Word], from: usize, to: usize) -> Kind {
    let cut = &old[from..to];
    let again = |other: &[Word]| cut.len() == other.len() && cut.iter().zip(other).all(|(a, b)| a.key == b.key);
    let repeated = old.get(to..to + cut.len()).is_some_and(again)
        || from >= cut.len() && again(&old[from - cut.len()..from])
        || cut.len() == 1 && old.get(to).is_some_and(|next| next.key.starts_with(&cut[0].key));
    match () {
        () if cut.iter().all(|word| is_filler(&word.key)) => Kind::Filler,
        () if repeated => Kind::Repeat,
        () => Kind::Repair,
    }
}

fn kind_of_new(put: &[Word]) -> Kind {
    let marked = put.first().is_none_or(|word| word.text == "-" || is_order(word.text));
    if marked { Kind::Layout } else { Kind::Notation }
}

/// 목록의 번호인지 여부. "1."
pub fn is_order(text: &str) -> bool {
    text.strip_suffix('.').is_some_and(|n| !n.is_empty() && n.len() <= 2 && n.bytes().all(|b| b.is_ascii_digit()))
}

/// 언어 모델의 고침을 받아들이지 않는 까닭.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// 말하지 않은 숫자가 있거나 값이 다르다.
    Number(String),
    /// 말하지 않은 낱말이 있다.
    Word(String),
    /// 물음과 물음이 아닌 말이 바뀌었다.
    Mood,
    /// 빼도 되는 까닭이 없는 말이 빠졌다.
    Dropped(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refine::apply;

    fn kinds(source: &str, refined: &str) -> Vec<(Kind, String, String)> {
        let edits = compare(source, refined);
        assert_eq!(apply(source, &edits), refined);
        edits.into_iter().map(|e| (e.kind, source[e.start..e.end].to_owned(), e.text)).collect()
    }

    fn edit(kind: Kind, old: &str, new: &str) -> (Kind, String, String) {
        (kind, old.to_owned(), new.to_owned())
    }

    #[test]
    fn a_text_alone_becomes_a_list_of_edits() {
        assert_eq!(kinds("음, 내일 봐요.", "내일 봐요."), [edit(Kind::Filler, "음, ", "")]);
        assert_eq!(kinds("제가 제가 갈게요.", "제가 갈게요."), [edit(Kind::Repeat, "제가 ", "")]);
        assert_eq!(kinds("사과 아니 배 주세요.", "배 주세요."), [edit(Kind::Repair, "사과 아니 ", "")]);
        assert_eq!(
            kinds("세 시에 봐요 어", "3시에 봐요."),
            [edit(Kind::Notation, "세 ", "3"), edit(Kind::Notation, "", "."), edit(Kind::Filler, " 어", "")]
        );
        assert_eq!(
            kinds("살 것 우유 빵", "살 것\n- 우유\n- 빵"),
            [edit(Kind::Layout, "", "\n-"), edit(Kind::Layout, "", "\n-")]
        );
    }
}
