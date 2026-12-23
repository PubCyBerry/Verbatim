//! 언어 모델이 한 고침이 허락한 것인지 확인한다.
//!
//! 모델은 고칠 곳을 고를 뿐 새 글을 쓰지 않는다. 그래서 틀린 것을 찾지 않고, 허락한 고침으로 모두 설명되는 글만 받아들인다.
//! 두 글에서 같은 낱말끼리 짝짓고 남은 곳은 다음 가운데 하나여야 한다.
//!
//! - 바꾸기: 값과 단위가 같은 숫자 표기, 띄어쓰기, 사전의 단어, 목록 항목을 맺는 어미
//! - 빼기: 간투어, 바로 이어 되풀이한 말, 신호가 있는 고친 말, 바로 뒤에 다시 시작한 말
//! - 넣기: 문장 부호, 줄바꿈, 목록의 표지, 조사

use super::{
    Piece, apply,
    compare::{Fault, Word, is_order, pairs, words},
    doc::Doc,
    notation,
    value::{digit, english_number, is_sino, native, ordinal, part, sino, small_number, starts_with_unit},
    words::{has_hangul, is_hangul, is_value_tail, may_end_clause, same_josa, split_josa},
};

/// 한 곳에서 한꺼번에 견주는 낱말의 수. 이보다 많이 바뀐 글은 받아들이지 않는다.
const LONGEST_GAP: usize = 80;

/// 숫자 하나로 바뀔 수 있는, 말한 낱말의 수와 다듬은 낱말의 수.
const SPAN: (usize, usize) = (11, 5);

/// 고치기 전의 말로 볼 수 있는 낱말의 수. 이보다 길면 고친 말이 아니라 다른 내용이다.
const LONGEST_REPAIR: usize = 6;

/// `source`를 `refined`로 바꾼 것이 모두 허락한 고침인지 확인한다. 하나라도 어긋나면 그 까닭을 돌려준다.
///
/// `names`는 사전의 단어다.
pub fn verify(source: &str, refined: &str, names: &[String]) -> Result<(), Fault> {
    let (old, new) = (words(source), words(refined));
    let check = Check { source, refined, old: &old, new: &new, names, polite: old.iter().any(|w| is_polite(&w.key)) };
    if questions(source) != questions(refined) && !check.may_ask() {
        return Err(Fault::Mood);
    }
    let mut kept = vec![true; old.len()];
    let (mut i, mut j) = (0, 0);
    // 부호가 달라 값이 달라진 숫자는 같은 낱말이 아니다. "200 dollars"와 "$200"은 바꾼 것으로 본다.
    let same = pairs(&old, &new).into_iter().filter(|&(i, j)| signs(old[i].text) == signs(new[j].text));
    for (next_old, next_new) in same.chain([(old.len(), new.len())]).collect::<Vec<_>>() {
        for at in check.gap(i..next_old, j..next_new)? {
            kept[at] = false;
        }
        (i, j) = (next_old + 1, next_new + 1);
    }
    check.cuts(&kept)
}

struct Check<'a> {
    source: &'a str,
    refined: &'a str,
    old: &'a [Word<'a>],
    new: &'a [Word<'a>],
    names: &'a [String],
    /// 존댓말로 말했는지 여부.
    polite: bool,
}

impl Check<'_> {
    /// 짝짓지 못한 곳을 허락한 바꾸기로 설명하고, 남은 말한 낱말의 번호를 돌려준다. 새 낱말이 남으면 받아들이지 않는다.
    fn gap(&self, old: std::ops::Range<usize>, new: std::ops::Range<usize>) -> Result<Vec<usize>, Fault> {
        let mut cut: Vec<usize> = old.filter(|&i| !self.old[i].key.is_empty()).collect();
        // "첫째"는 목록의 번호로 바뀔 수 있다.
        if let Some(mark) = new.clone().find(|&j| self.is_mark(j) && !self.new[j].text.is_empty()) {
            let order = self.new[mark].text.trim_end_matches('.').parse().ok();
            let leads = |i: usize| self.is_filler(i) || matches!(self.old[i].key.as_str(), "and" | "그리고");
            let at = (0..cut.len()).find(|&at| !leads(cut[at])).unwrap_or(0);
            if let Some((_, len)) = self.ordinal(&cut[at..]).filter(|(n, _)| order.is_none_or(|order: u64| order == *n))
            {
                // "그리고 셋째"의 "그리고"도 번호가 대신한다.
                cut.drain(..at + len);
            }
        }
        let put: Vec<usize> = new.filter(|&j| !self.is_mark(j)).collect();
        let Some(&first) = put.first() else { return Ok(cut) };
        if cut.len() > LONGEST_GAP || put.len() > LONGEST_GAP {
            return Err(Fault::Word(self.new[first].text.to_owned()));
        }
        // best[i][j]는 cut[i..]와 put[j..]를 맞출 때 빼야 하는 낱말의 가장 적은 수와, 그때 처음 할 일.
        let width = put.len() + 1;
        let mut best: Vec<Option<(usize, Step)>> = vec![None; (cut.len() + 1) * width];
        for i in (0..=cut.len()).rev() {
            for j in (0..=put.len()).rev() {
                let mut found = (i == cut.len() && j == put.len()).then_some((0, Step::Cut));
                let mut offer = |cost: usize, step: Step| {
                    if found.is_none_or(|(least, _)| cost < least) {
                        found = Some((cost, step));
                    }
                };
                if i < cut.len()
                    && let Some((cost, _)) = best[(i + 1) * width + j]
                {
                    offer(cost + 1, Step::Cut);
                }
                for n in 1..=SPAN.0.min(cut.len() - i) {
                    for m in 1..=SPAN.1.min(put.len() - j) {
                        if let Some((cost, _)) = best[(i + n) * width + j + m]
                            && self.swaps(&cut[i..i + n], &put[j..j + m])
                        {
                            offer(cost, Step::Swap(n, m));
                        }
                    }
                }
                best[i * width + j] = found;
            }
        }
        let (mut i, mut j, mut left) = (0, 0, Vec::new());
        while let Some((_, step)) = best[i * width + j].filter(|_| i < cut.len() || j < put.len()) {
            match step {
                Step::Cut => {
                    left.push(cut[i]);
                    i += 1;
                }
                Step::Swap(n, m) => (i, j) = (i + n, j + m),
            }
        }
        if i < cut.len() || j < put.len() {
            let text = put.iter().map(|&j| self.new[j].text).collect::<Vec<_>>().join(" ");
            let number = text.contains(|c: char| c.is_ascii_digit());
            return Err(if number { Fault::Number(text) } else { Fault::Word(text) });
        }
        Ok(left)
    }

    /// 말한 낱말들을 새 낱말들로 바꿔도 되는지 여부.
    fn swaps(&self, cut: &[usize], put: &[usize]) -> bool {
        let old: Vec<&Word> = cut.iter().map(|&i| &self.old[i]).collect();
        let new: Vec<&Word> = put.iter().map(|&j| &self.new[j]).collect();
        let joined = |words: &[&Word]| words.iter().map(|w| w.key.as_str()).collect::<String>();
        if joined(&old) == joined(&new) {
            return !splits(&old, &new);
        }
        if let ([a], [b]) = (&old[..], &new[..])
            && (self.inflects(&a.key, &b.key, put[0]) || gains_josa(&a.key, &b.key))
        {
            return true;
        }
        if let [b] = &new[..]
            && old.len() <= 3
            && self.names.iter().any(|name| b.text.contains(name.as_str()))
        {
            return true;
        }
        let digits = |word: &&Word| word.text.contains(|c: char| c.is_ascii_digit() || c == '@' || c == '.');
        if !new.iter().any(digits) {
            return false;
        }
        // "구만 원"의 "원"처럼 단위가 짝지어진 다음 낱말에 있거나, "육 대 사"의 "대"처럼 앞에 있을 수 있다.
        let (first, last) = (cut[0], cut[cut.len() - 1]);
        let (first_new, last_new) = (put[0], put[put.len() - 1]);
        let beside = |i: Option<usize>, j: Option<usize>| {
            let (old, new) = (i.and_then(|i| self.old.get(i)), j.and_then(|j| self.new.get(j)));
            old.zip(new).filter(|(a, b)| a.key == b.key).map_or("", |(a, _)| a.text)
        };
        let after = beside(Some(last + 1), Some(last_new + 1));
        let before = beside(first.checked_sub(1), first_new.checked_sub(1));
        let linked = matches!(before, "대" | "점" | "분의") || before.ends_with(['시', '간']);
        let before = if linked { before } else { "" };
        let text = |words: &[&Word], before: &str, after: &str| {
            let words = words.iter().map(|w| w.text);
            [before].into_iter().chain(words).chain([after]).collect::<Vec<_>>().join(" ").trim().to_owned()
        };
        let same = |before, after| {
            let (old, new) = (text(&old, before, after), text(&new, before, after));
            same_number(&old, &new) || compact(&by_rules(&old)) == compact(&new)
        };
        same("", "") || same(before, after) || same_address(&joined(&old), &joined(&new))
    }

    /// 순서를 나타내는 말의 순서와 낱말 수. "첫째", "두 번째로", "삼 번", "second"
    fn ordinal(&self, at: &[usize]) -> Option<(u64, usize)> {
        const WHOLE: [&str; 7] = ["첫째", "둘째", "셋째", "넷째", "다섯째", "여섯째", "일곱째"];
        const ENGLISH: [&str; 6] = ["first", "second", "third", "fourth", "fifth", "sixth"];
        let key = |n: usize| at.get(n).map_or("", |&i| self.old[i].key.as_str());
        let place = |list: &[&str], key: &str| list.iter().position(|name| *name == key).map(|n| n as u64 + 1);
        let bare = |key: &'_ str| key.trim_end_matches(['는', '은', '로']).to_owned();
        if let Some(n) = place(&WHOLE, &bare(key(0))).or_else(|| place(&ENGLISH, key(0))) {
            return Some((n, 1));
        }
        let number = |key: &str| match key {
            "첫" => Some(1),
            _ => native(key).filter(|(_, rest)| rest.is_empty()).map(|(n, _)| n).or_else(|| sino(key)),
        };
        if matches!(bare(key(1)).as_str(), "번째" | "번") {
            return number(key(0)).map(|n| (n, 2));
        }
        let numbered = key(0).strip_suffix("번").and_then(|n| n.parse().ok().or_else(|| number(n)));
        numbered.map(|n| (n, 1)).or_else(|| {
            let said =
                matches!(key(0), "step" | "number").then(|| small_number(key(1)).or_else(|| key(1).parse().ok()))?;
            said.map(|n| (n, 2))
        })
    }

    /// 목록 항목이나 문장을 맺는 어미만 다른지 여부. 어간과 시제, 높임이 같아야 한다. "씻고"와 "씻기"
    fn inflects(&self, old: &str, new: &str, at: usize) -> bool {
        let word = &self.new[at];
        let closes = self.refined[word.end..].trim_start_matches(' ').chars().next().is_none_or(|c| c == '\n');
        let ends = closes || word.text.ends_with(['.', '!']);
        if !ends || !has_hangul(new) {
            return false;
        }
        // "신분증이고"와 "신분증"
        let noun = ["이고", "이고요", "이며", "이랑", "랑", "하고"].iter().find_map(|end| old.strip_suffix(end));
        if noun == Some(new) && self.in_list(at) {
            return true;
        }
        let Some(stem) = ["고요", "구요", "고", "며"].iter().find_map(|end| old.strip_suffix(end)) else {
            return false;
        };
        let nominal = self.in_list(at) && (new == format!("{stem}기") || new == format!("{stem}음"));
        let plain = ["는다", "다", "어", "아"].iter().any(|end| new == format!("{stem}{end}"))
            || with_final(stem, 4).is_some_and(|stem| new == format!("{stem}다"));
        let polite = ["어요", "아요", "습니다"].iter().any(|end| new == format!("{stem}{end}"))
            || stem
                .strip_suffix('하')
                .is_some_and(|stem| new == format!("{stem}해요") || new == format!("{stem}합니다"));
        nominal || if self.polite { polite } else { plain }
    }

    /// 목록의 표지로 시작하는 줄에 있는지 여부.
    fn in_list(&self, at: usize) -> bool {
        let before = &self.refined[..self.new[at].start];
        let line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
        line.starts_with("- ") || line.split(' ').next().is_some_and(is_order)
    }

    /// 목록의 표지나 부호뿐인 낱말인지 여부.
    fn is_mark(&self, at: usize) -> bool {
        let word = &self.new[at];
        let line_start = at == 0 || self.refined[self.new[at - 1].end..word.start].contains('\n');
        word.key.is_empty() || line_start && is_order(word.text)
    }

    /// 물음표가 새로 붙거나 없어져도 되는지 여부. 받아쓴 글에 부호가 없던 물음이나, 물음을 고쳐 말한 때다.
    fn may_ask(&self) -> bool {
        let asks = |key: &str| {
            ["까", "까요", "니", "냐", "나요", "가요", "죠", "지", "래", "래요"].iter().any(|end| key.ends_with(end))
                || ASKING.contains(&key)
        };
        questions(self.refined) > questions(self.source) && self.old.iter().any(|word| asks(&word.key))
            || self.old.iter().any(|word| is_signal(&word.key))
    }

    /// 뺀 낱말들이 모두 빼도 되는 말인지 확인한다.
    fn cuts(&self, kept: &[bool]) -> Result<(), Fault> {
        let mut at = 0;
        while at < kept.len() {
            let end = (at..kept.len()).find(|&i| kept[i] && !self.old[i].key.is_empty()).unwrap_or(kept.len());
            if !kept[at] {
                // 끝에 붙은 부호뿐인 토큰은 뺀 것으로 보지 않는다.
                let end = (at..end).rev().find(|&i| !kept[i]).map_or(at, |i| i + 1);
                if !self.explained(at, end) {
                    let lost = &self.source[self.old[at].start..self.old[end - 1].end];
                    return Err(Fault::Dropped(lost.to_owned()));
                }
            }
            at = end.max(at + 1);
        }
        Ok(())
    }

    /// 뺀 자리를 다르게 잡아도 결과가 같으면 그 가운데 하나만 설명되면 된다. "수건은 어 수건은"에서는 "수건은 어"를 빼도 되고
    /// "어 수건은"을 빼도 된다.
    fn explained(&self, from: usize, to: usize) -> bool {
        let same = |a: usize, b: usize| self.old.get(b).is_some_and(|b| self.old[a].key == b.key);
        let left = (0..from).take_while(|k| same(from - 1 - k, to - 1 - k)).count();
        let right = (0..self.old.len() - to).take_while(|k| same(from + k, to + k)).count();
        (from - left..=from + right).any(|start| self.justified(start, start + to - from))
    }

    /// `from`부터 `to` 앞까지 뺀 것이 간투어, 되풀이, 고친 말, 다시 시작한 말로 설명되는지 여부.
    fn justified(&self, from: usize, to: usize) -> bool {
        if from >= to || self.old[from].key.is_empty() && self.justified(from + 1, to) {
            return true;
        }
        if self.is_filler(from) && self.justified(from + 1, to)
            || self.is_filler(to - 1) && self.justified(from, to - 1)
        {
            return true;
        }
        let again = |len: usize| {
            let (first, second) = (&self.old[from..from + len], self.old.get(from + len..from + 2 * len));
            second.is_some_and(|second| repeats(first, second))
        };
        if (1..=to - from).any(|len| again(len) && self.justified(from + len, to)) {
            return true;
        }
        // 앞에 남은 말을 되풀이했다.
        let before = |len: usize| from >= len && repeats(&self.old[from - len..from], &self.old[from..from + len]);
        if (1..=to - from).any(|len| before(len) && self.justified(from + len, to)) {
            return true;
        }
        // "we should, maybe we should"
        let hedge =
            matches!(self.old[from].key.as_str(), "maybe" | "perhaps") && from >= to - from - 1 && to - from > 2;
        if hedge && repeats(&self.old[from - (to - from - 1)..from], &self.old[from + 1..to]) {
            return true;
        }
        let signal = (from..to).rev().find(|&i| is_signal(&self.old[i].key));
        if let Some(signal) = signal {
            return self.justified(signal + 1, to) && self.repaired(from, signal, to);
        }
        self.resumed(from, to)
    }

    /// `from`부터 `signal` 앞까지의 말을 `to`부터 이어지는 말로 고쳤는지 여부.
    fn repaired(&self, from: usize, signal: usize, to: usize) -> bool {
        let content: Vec<usize> =
            (from..signal).filter(|&i| !self.is_filler(i) && !is_signal(&self.old[i].key)).collect();
        let (Some(&first), Some(&last)) = (content.first(), content.last()) else {
            // "아니"만 빼면 고치기 전의 말과 고친 말이 모두 남는다.
            return false;
        };
        let next: Vec<usize> = (to..self.old.len()).filter(|&i| !self.is_filler(i)).take(LONGEST_REPAIR + 2).collect();
        let Some(&next_first) = next.first() else { return false };
        if content.len() > LONGEST_REPAIR {
            return false;
        }
        // 같은 종류의 값
        let tokens = Doc::new(&[Piece { text: self.source, words: &[], language: None }]).tokens;
        let rank = |at: usize| part(&tokens, at).map(|part| part.rank);
        let ranks: Vec<_> = content.iter().filter_map(|&i| rank(i)).collect();
        if next.iter().filter_map(|&i| rank(i)).any(|rank| ranks.contains(&rank)) {
            return true;
        }
        // 같은 말이 다시 나오거나, 같은 조사나 어미로 같은 자리를 채운다.
        let key = |at: usize| self.old[at].key.as_str();
        let same_josa_after = |i: usize| {
            let josa = split_josa(key(i)).1;
            !josa.is_empty() && next.iter().any(|&n| same_josa(split_josa(key(n)).1) == same_josa(josa))
        };
        let same_ending = may_end_clause(key(last)) && next.iter().any(|&n| shares_ending(key(last), key(n)));
        let bare = content.len() == 1 && !may_end_clause(key(first)) && !may_end_clause(key(next_first));
        content.iter().any(|&i| next.iter().any(|&n| key(i) == key(n))) || same_josa_after(last) || same_ending || bare
    }

    /// 뺀 내용이 모두 바로 뒤에 다시 나오는지 여부. "저희가 이번에 저희가 이번 달에"
    fn resumed(&self, from: usize, to: usize) -> bool {
        let reach = (to + 2 * (to - from) + 2).min(self.old.len());
        let again = |i: usize| {
            let stem = split_josa(&self.old[i].key).0;
            self.old[to..reach].iter().any(|later| split_josa(&later.key).0 == stem)
        };
        (from..to).all(|i| self.is_filler(i) || again(i))
    }

    fn is_filler(&self, at: usize) -> bool {
        #[rustfmt::skip]
        const FILLERS: [&str; 45] = [
            "음", "으음", "음음", "어", "어어", "흠", "아", "에", "그", "저", "저기", "이제", "뭐", "뭐지", "뭐야", "뭐랄까", "뭐더라",
            "뭐냐", "막", "좀", "약간", "그니까", "그러니까", "긍까", "근데", "그냥", "있잖아", "있잖아요", "알죠", "um", "umm", "uh",
            "uhm", "er", "erm", "hmm", "mm", "like", "so", "well", "basically", "okay", "oh", "right", "yeah",
        ];
        let word = &self.old[at];
        let pair = |first: &str, second: &str| {
            let next = |i: usize, key: &str| self.old.get(i).is_some_and(|w| w.key == key);
            word.key == first && next(at + 1, second) || word.key == second && at > 0 && next(at - 1, first)
        };
        if pair("you", "know") || pair("i", "mean") {
            return true;
        }
        // "뭐 먹지?"의 "뭐"는 묻는 말이다.
        if word.key == "뭐" {
            let end = self.source[word.end..].find(['.', '?', '!']).map(|at| word.end + at);
            return !end.is_some_and(|end| self.source[end..].starts_with('?')) || word.text != "뭐";
        }
        word.key.is_empty() || FILLERS.contains(&word.key.as_str())
    }
}

#[derive(Clone, Copy)]
enum Step {
    /// 말한 낱말 하나를 뺀다.
    Cut,
    /// 말한 낱말과 새 낱말을 이만큼씩 바꾼다.
    Swap(usize, usize),
}

#[rustfmt::skip]
const ASKING: [&str; 16] = [
    "뭐", "뭘", "누구", "언제", "어디", "왜", "어떻게", "몇", "what", "who", "when", "where", "why", "how", "is", "do",
];

fn questions(text: &str) -> usize {
    text.matches(['?', '？']).count().min(1)
}

/// 낱말의 앞뒤에 붙어 값을 바꾸는 부호.
fn signs(text: &str) -> String {
    text.chars().filter(|c| matches!(c, '%' | '$' | '+' | '#' | '°' | '℃' | '€' | '£' | '₩')).collect()
}

/// 고쳤다는 신호인지 여부. "아니라", "아니고", "말고"는 앞뒤를 견주는 말이므로 넣지 않는다.
fn is_signal(key: &str) -> bool {
    #[rustfmt::skip]
    const SIGNALS: [&str; 21] = [
        "아니", "아니다", "아니야", "아니지", "맞다", "정정", "정정할게", "정정할게요", "정정합니다", "정정하겠습니다", "잠깐", "잠깐만",
        "죄송해요", "죄송합니다", "미안", "no", "wait", "actually", "sorry", "correction", "rather",
    ];
    SIGNALS.contains(&key)
}

/// 되풀이한 말인지 여부. 마지막 낱말에는 조사가 더 붙어도 된다.
fn repeats(first: &[Word], second: &[Word]) -> bool {
    let (Some((last, first)), Some((again, second))) = (first.split_last(), second.split_last()) else { return false };
    let longer = again.key.strip_prefix(last.key.as_str()).is_some_and(|josa| split_josa(&again.key).1 == josa);
    first.iter().zip(second).all(|(a, b)| a.key == b.key) && !last.key.is_empty() && (last.key == again.key || longer)
}

fn is_polite(key: &str) -> bool {
    key.ends_with('요') || key.ends_with("니다") || key.ends_with("니까")
}

/// 마지막 두 글자가 같은 어미인지 여부. "예약했어요"와 "취소했어요"
fn shares_ending(a: &str, b: &str) -> bool {
    let shared = a.chars().rev().zip(b.chars().rev()).take_while(|(a, b)| a == b).count();
    shared >= 2 && a != b
}

/// 받침이 없는 마지막 글자에 받침을 넣는다. "빼"와 ㄴ으로 "뺀"을 만든다.
fn with_final(stem: &str, last: u32) -> Option<String> {
    let c = stem.chars().last().filter(|&c| is_hangul(c) && (c as u32 - 0xac00).is_multiple_of(28))?;
    Some(format!("{}{}", &stem[..stem.len() - c.len_utf8()], char::from_u32(c as u32 + last)?))
}

/// 조사가 없던 명사에 조사를 붙였는지 여부.
fn gains_josa(old: &str, new: &str) -> bool {
    let added = new.strip_prefix(old).unwrap_or_default();
    let plain = ["은", "는", "이", "가", "을", "를", "에", "의", "로", "으로", "와", "과"].contains(&added);
    plain && split_josa(new) == (old, added) && split_josa(old).1.is_empty()
}

/// 낱말 하나를 뜻 없이 띄어 썼는지 여부. "깍두기"와 "깍 두기". 보조 용언은 띄어 써도 된다. "해줘"와 "해 줘"
fn splits(old: &[&Word], new: &[&Word]) -> bool {
    #[rustfmt::skip]
    const HELPERS: [char; 34] = [
        '주', '줘', '줄', '준', '봐', '보', '볼', '본', '봤', '놓', '놔', '놨', '두', '둬', '둘', '둔', '버', '있', '싶', '가', '오',
        '와', '왔', '낼', '내', '냈', '달', '드', '수', '것', '거', '때', '안', '게',
    ];
    let [.., last] = new else { return false };
    let number = new.iter().any(|word| word.text.contains(|c: char| c.is_ascii_digit()));
    old.len() < new.len() && has_hangul(&last.key) && !number && !last.key.starts_with(HELPERS)
}

/// 규칙이 고치는 표기로 적은 글.
fn by_rules(text: &str) -> String {
    let piece = Piece { text, words: &[], language: None };
    let mut doc = Doc::new(&[piece]);
    notation::run(&mut doc);
    let edits = doc.finish(&[piece]).pop().unwrap_or_default().edits;
    apply(text, &edits)
}

/// 띄어쓰기와 끝의 부호를 뺀 글.
fn compact(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_whitespace() && *c != ',').flat_map(char::to_lowercase).collect();
    text.trim_matches(|c: char| matches!(c, '.' | '?' | '!' | '"' | '\'')).to_owned()
}

/// "john dot smith at example dot com"과 "john.smith@example.com"처럼 말로 읽은 주소가 같은지 여부.
fn same_address(old: &str, new: &str) -> bool {
    let bare = |text: &str| text.replace(['.', '@', '_', '-', '/', ':'], "");
    let spoken =
        ["dot", "at", "underscore", "dash", "slash"].iter().fold(old.to_owned(), |text, word| text.replace(word, ""));
    let plain =
        ["dot", "at", "underscore", "dash", "slash"].iter().fold(bare(new), |text, word| text.replace(word, ""));
    new.contains('@') && spoken == plain && old.matches("dot").count() == new.matches('.').count()
}

/// 값과 단위, 그 뒤의 말이 모두 같은 숫자인지 여부.
fn same_number(old: &str, new: &str) -> bool {
    if !has_hangul(old) {
        return canonical_english(old) == canonical_english(new);
    }
    let (old, new) = (compact(old), compact(new));
    let wanted = canonical(&new);
    // "킬로"는 kg이나 km다. 줄여 말한 단위는 어느 것이든 될 수 있다.
    const SHORT: [(&str, &[&str]); 7] = [
        ("킬로", &["kg", "km", "kb"]),
        ("키로", &["kg", "km"]),
        ("센티", &["cm"]),
        ("밀리", &["mm", "ml"]),
        ("메가", &["mb"]),
        ("기가", &["gb"]),
        ("프로", &["%"]),
    ];
    let spelled = canonical(&old);
    let shortened = SHORT.iter().flat_map(|(name, units)| units.iter().map(move |unit| (name, unit)));
    let mut spellings = shortened.filter(|(name, _)| spelled.contains(**name)).map(|(name, unit)| {
        let next = spelled.split_once(*name).map_or("", |(_, rest)| rest);
        // "메가파스칼"의 "메가"는 줄인 단위가 아니다.
        if is_value_tail(next) { spelled.replace(name, unit) } else { spelled.clone() }
    });
    spelled == wanted || spellings.any(|text| text == wanted)
}

/// 숫자를 모두 아라비아 숫자로, 단위를 기호로 적은 글. 읽을 수 없는 말은 그대로 둔다.
fn canonical(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let counted = |rest: &str| starts_with_unit(rest) || COUNTED.iter().any(|name| rest.starts_with(name));
        let after_number = out.ends_with(|c: char| c.is_ascii_digit() || matches!(c, '대' | '.' | '의'));
        if c.is_ascii_digit() {
            let (value, len) = digits(rest);
            out += &value;
            rest = &rest[len..];
        } else if let Some((value, len)) = spoken(rest, |rest| counted(rest), after_number) {
            out += &value;
            rest = &rest[len..];
            // "삼 점 오"
            if rest.starts_with('점') && rest['점'.len_utf8()..].chars().next().is_some_and(|c| spelled(c).is_some())
            {
                out.push('.');
                rest = &rest['점'.len_utf8()..];
                let run: String = rest.chars().map_while(spelled).collect();
                // "점 오이에요"의 "이"는 조사다.
                let end = if run.len() > 1 && run.ends_with('2') && ends_with_copula(&rest[(run.len() - 1) * 3..]) {
                    run.len() - 1
                } else {
                    run.len()
                };
                out += &run[..end];
                rest = &rest[end * 3..];
            }
        } else if rest.starts_with('반') && (out.ends_with('시') || out.ends_with("시간")) {
            out += "30분";
            rest = &rest['반'.len_utf8()..];
        } else if let Some((name, symbol)) = UNIT_NAMES.iter().find(|(name, _)| rest.starts_with(name)) {
            out += symbol;
            rest = &rest[name.len()..];
        } else {
            // 번호의 붙임표와 끊어 읽은 말은 값이 아니다.
            if !(c == '-' && out.ends_with(|c: char| c.is_ascii_digit())) {
                out.push(c);
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// 기호로 적는 단위의 이름. 긴 이름이 앞에 있다.
#[rustfmt::skip]
const UNIT_NAMES: [(&str, &str); 16] = [
    ("기가바이트", "gb"), ("메가바이트", "mb"), ("테라바이트", "tb"), ("킬로바이트", "kb"), ("밀리미터", "mm"), ("센티미터", "cm"),
    ("킬로미터", "km"), ("킬로그램", "kg"), ("밀리리터", "ml"), ("퍼센트", "%"), ("미터", "m"), ("그램", "g"), ("리터", "l"),
    ("와트", "w"), ("플러스", "+"), ("다시", "-"),
];

/// 단위의 표에 없지만 수 뒤에 오는 말.
#[rustfmt::skip]
const COUNTED: [&str; 47] = [
    "번째", "째", "분의", "점", "등", "항", "조", "플러스", "군데", "세트", "판", "켤레", "자리", "부", "반", "인당", "인", "곳",
    "가지", "끼", "그릇", "박스", "상자", "채", "쌍", "숟갈", "컵", "단계", "차", "칸", "팀", "팩", "포기", "봉지", "달", "자", "건",
    "키로", "화", "행", "루", "블록", "편", "문장", "글자", "바퀴", "페이지",
];

/// 번호를 읽는 글자 하나의 숫자.
fn spelled(c: char) -> Option<char> {
    let value = if matches!(c, '공' | '영') { 0 } else { digit(c)? };
    char::from_digit(value as u32, 10)
}

fn ends_with_copula(rest: &str) -> bool {
    rest.starts_with('이') && rest.len() > 3 && is_value_tail(rest)
}

/// 숫자로 시작하는 글에서 "3만5천"까지 읽은 값과 길이. 소수와 번호는 적힌 그대로 읽는다.
fn digits(text: &str) -> (String, usize) {
    let plain = |text: &str| text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (mut total, mut at) = (0u64, 0);
    loop {
        let len = plain(&text[at..]);
        let scale: String = text[at + len..].chars().take_while(|c| "십백천만억".contains(*c)).collect();
        let (Ok(value), Some(place)) = (text[at..at + len].parse::<u64>(), sino(&scale)) else {
            if at == 0 {
                return (text[..len].to_owned(), len);
            }
            let last = text[at..at + len].parse::<u64>().unwrap_or(0);
            return ((total + last).to_string(), at + len);
        };
        total = total.saturating_add(value.saturating_mul(place));
        at += len + scale.len();
        if plain(&text[at..]) == 0 {
            return (total.to_string(), at);
        }
    }
}

/// 말로 읽은 수와 길이. 뒤에 세는 말이 없으면 수가 아닌 말일 수 있으므로 읽지 않는다.
fn spoken(text: &str, counted: impl Fn(&str) -> bool, after_number: bool) -> Option<(String, usize)> {
    let run: Vec<usize> =
        text.char_indices().take_while(|(_, c)| is_sino(*c)).map(|(at, c)| at + c.len_utf8()).collect();
    for &end in run.iter().rev() {
        let (number, rest) = text.split_at(end);
        let large = number.chars().count() >= 3 && number.contains(['십', '백', '천', '만', '억']);
        let fits = counted(rest) || large && is_value_tail(rest) || after_number && is_value_tail(rest);
        if let Some(value) = sino(number).filter(|_| fits) {
            return Some((value.to_string(), end));
        }
    }
    // 한 자리씩 읽은 번호. "이삼 초"는 어림수이므로 세 자리부터 본다.
    let digits: String = text.chars().map_while(spelled).collect();
    let copula = digits.ends_with('2') && digits.len() > 1 && ends_with_copula(&text[(digits.len() - 1) * 3..]);
    let digits = &digits[..digits.len() - usize::from(copula)];
    if digits.len() >= 3 || after_number && !digits.is_empty() {
        return Some((digits.to_owned(), digits.len() * 3));
    }
    let (value, rest) = native(text)?;
    counted(rest).then(|| (value.to_string(), text.len() - rest.len()))
}

/// 영어로 읽은 수를 숫자로 적은 글. "fifteen dollars"와 "$15"가 같아진다.
fn canonical_english(text: &str) -> String {
    let doc = Doc::new(&[Piece { text, words: &[], language: None }]);
    let tokens = &doc.tokens;
    let number = |at: usize| {
        let (mut value, mut len) = english_number(tokens, at).map(|(value, len)| (value.to_string(), len))?;
        // "three point five million"
        if tokens.get(at + len).is_some_and(|t| t.is("point"))
            && let Some(tenths) = tokens.get(at + len + 1).and_then(|t| small_number(&t.key)).filter(|&n| n < 10)
        {
            value = format!("{value}.{tenths}");
            len += 2;
        }
        Some((value, len))
    };
    // 한 자리씩 읽은 번호
    let digit = |key: &str| match key {
        "zero" | "oh" | "o" => Some(0),
        _ => small_number(key).filter(|&n| n < 10),
    };
    let spelled: Option<String> = tokens.iter().map(|t| digit(&t.key).map(|n| n.to_string())).collect();
    if let Some(digits) = spelled.filter(|digits| digits.len() > 2) {
        return digits;
    }
    let mut out = String::new();
    let mut at = 0;
    while at < tokens.len() {
        let token = &tokens[at];
        if token.is("half")
            && tokens.get(at + 1).is_some_and(|t| t.is("past"))
            && let Some((hour, len)) = (at + 2 < tokens.len()).then(|| number(at + 2)).flatten()
        {
            out += &format!("{hour}:30");
            at += 2 + len;
            continue;
        }
        // "thirty first"
        let tens = small_number(&token.key).filter(|n| n.is_multiple_of(10));
        let day = tokens.get(at + 1).and_then(|t| ordinal(&t.key)).filter(|&n| n < 10);
        let dated = tens.zip(day).map(|(tens, day)| ((tens + day).to_string(), 2));
        let (value, len) = match dated.or_else(|| number(at)) {
            Some(found) => found,
            // "March third"와 "March 3", "(408) 555-0142"와 한 자리씩 읽은 번호
            None => match ordinal(&token.key) {
                Some(day) => (day.to_string(), 1),
                None => (token.key.replace([',', '-'], ""), 1),
            },
        };
        at += len;
        let unit = tokens.get(at).filter(|_| value.starts_with(|c: char| c.is_ascii_digit())).map_or("", |t| &t.key);
        if token.head.contains('$') {
            out.push('$');
        }
        match unit {
            "dollars" | "bucks" => {
                out += &format!("${value}");
                at += 1;
            }
            "percent" => {
                out += &format!("{value}%");
                at += 1;
            }
            _ => out += &value,
        }
        if token.tail.contains('%') {
            out.push('%');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("permit_pairs.rs");

    #[test]
    fn nothing_but_permitted_changes_is_accepted() {
        let through: Vec<_> = WRONG.iter().filter(|(said, answer)| verify(said, answer, &[]).is_ok()).collect();
        assert!(through.is_empty(), "{through:#?}");
    }

    #[test]
    fn right_answers_are_accepted() {
        let refused: Vec<_> = RIGHT.iter().filter(|(said, answer)| verify(said, answer, &[]).is_err()).collect();
        // 새 낱말이 필요한 답은 말한 글에서 나왔는지 확인할 수 없으므로 받아들이지 않는다.
        assert!(refused.len() * 10 <= RIGHT.len(), "{refused:#?}");
    }

    #[test]
    fn a_word_from_the_dictionary_may_be_restored() {
        let names = ["Tauri".to_owned()];
        assert_eq!(verify("타우리로 만들었어요.", "Tauri로 만들었어요.", &names), Ok(()));
        assert!(verify("타우리로 만들었어요.", "Tauri로 만들었어요.", &[]).is_err());
    }
}
