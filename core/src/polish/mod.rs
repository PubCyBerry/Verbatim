//! 언어 모델이 저절로 다듬은 글을 받아들일지 정한다.
//!
//! 사용자가 시키지 않은 고침이므로 묻지 않는다. 조금이라도 의심스러우면 전사한 글을 그대로 둔다. 받아들이는 것은 간투어, 되풀이,
//! 고쳐 말한 앞부분을 뺀 것과 띄어쓰기, 문장 부호, 숫자의 모양뿐이다. 줄은 규칙이 나눈 그대로 둔다.
//!
//! 두 글을 글자와 값의 줄로 바꿔, 전사한 글에서 낱말의 묶음을 빼면 다듬은 글이 되는지 본다. 새 낱말이나 달라진 낱말이 있으면 그런
//! 방법이 없다. 뺀 묶음은 모두 까닭이 있어야 한다.

mod change;
mod cue;
mod facts;
mod marks;
pub(crate) mod mend;
mod notation;
mod parts;
mod prompt;
mod scope;
mod slip;
mod spacing;
mod spare;
mod unlist;
mod wide;
mod worth;

use std::collections::HashMap;

use crate::{
    refine::{Rules, refine},
    rewrite::check::{distance, jamo},
};
pub(crate) use facts::relink;
#[cfg(test)]
pub(crate) use facts::same_letters;
pub use facts::{Kept, Unsure, accept, finished, weigh};
pub(crate) use marks::is_question;
pub use mend::mend;
pub use notation::{keep_open, keep_short, respell};
use parts::{Atom, Part, parts};
pub use prompt::{Tongue, opening, order};
pub use spacing::{respace, unspace};
use spare::Spare;
pub use unlist::{is_led_by_task, is_short_list, straddles, unlist};
pub use worth::{hangs, worth};

/// 다듬을 가장 긴 글의 낱말과 글자의 수. 말 한 번에 이보다 길게 이어지는 일은 드물고, 길면 확인에 시간이 걸린다.
const LONGEST: usize = 100;
const LONGEST_TEXT: usize = 1000;

fn is_long(text: &str) -> bool {
    text.split_whitespace().count() > LONGEST || text.chars().count() > LONGEST_TEXT
}

/// 받아들이지 않은 까닭. 얼마나 자주 나오는지 셀 때도 쓴다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Empty,
    /// 글이 [`LONGEST`]보다 길어 확인하지 않았다.
    TooLong,
    /// 비슷한 글자로 바꿨다. 맞춤법을 고쳤거나 잘못 들은 낱말을 고친 것이다.
    Spelled(String, String),
    /// 조사나 어미만 바꿨다.
    Ending(String, String),
    Changed(String, String),
    Added(String),
    Removed(String),
    /// 묻는 말이 아닌데 물음표를 붙였거나, 물음표를 뺐다.
    Question,
    /// `%`나 `-`처럼 뜻이 있는 부호나 이모지가 달라졌다.
    Symbol,
    /// 줄을 나누거나 이었거나, 줄 앞에 목록의 표시를 붙였다.
    Layout,
    /// "세 가지"라고 말했는데 항목의 수가 다르다.
    Count,
    /// 문장이 나뉘는 자리가 옮겨 갔다. "보냈거든요 어제. 확인해 보세요."와 "보냈거든요. 어제 확인해 보세요."
    Moved,
    /// 부정하는 말이 사라지거나 새로 생기거나, 걸려야 할 곳에 모두 걸리지 않는다.
    Negation(String),
    /// 때, 옮긴 말, 조건, 높임, 조사의 구실처럼 낱말에 붙은 뜻이 달라졌다. 달라진 뜻과 앞뒤의 낱말이다.
    Meaning(&'static str, String, String),
    /// 줄을 나누면서 끝말, 사람, 조건, 기한이 걸리는 자리가 달라졌다.
    Scope(&'static str),
    /// 마음을 바꾼 말에서 마지막에 정한 것만 남긴 답이 아니다.
    Mind,
}

/// 입력란에 둘 글. 다듬은 글을 믿을 수 없으면 전사한 글이다.
pub fn settle<'a>(said: &'a str, tidied: &'a str) -> &'a str {
    if check_wide(said, tidied).is_ok() { tidied } else { said }
}

/// 다듬은 글 `tidied`가 전사한 글 `said`에서 허락한 것만 고쳤는지 확인한다.
///
/// 규칙(`refine`)이 고치는 것은 이미 확인을 마친 것이므로, 규칙이 고친 글에서 더 고친 것도 받아들인다.
pub fn check(said: &str, tidied: &str) -> Result<(), Fault> {
    check_with(said, tidied, false)
}

/// [`check`]가 받아들이지 않는 답이라도, 군말을 더 뺐거나("그러니까", "좀"), 끝에서 되풀이한 말을 뺐거나, 마음을 바꾼 말에서 마지막에 정한
/// 것만 남겼으면 받아들인다.
pub fn check_wide(said: &str, tidied: &str) -> Result<(), Fault> {
    let first = check(said, tidied);
    let taken = first.is_ok()
        || check_with(said, tidied, true).is_ok()
        || without_echo(said).is_some_and(|said| check_with(&said, tidied, true).is_ok())
        || change::check(said.trim(), tidied.trim()).is_ok();
    if taken { Ok(()) } else { first }
}

/// 문장을 맺은 뒤에 앞에서 한 말을 한 번 더 한 것을 뺀 글. "3시에 하기로 했어요 3시에."
fn without_echo(said: &str) -> Option<String> {
    let parts = parts(said);
    (1..=3).rev().find_map(|len| {
        let at = parts.len().checked_sub(len).filter(|at| *at > len)?;
        let (before, last) = (&parts[at - 1], &parts[at..]);
        let start = parts[..at - 1].iter().rposition(|part| part.ends).map_or(0, |end| end + 1);
        let same = parts[start..at].windows(len).any(|said| said.iter().zip(last).all(|(a, b)| a.atoms == b.atoms));
        // "가요 가요"처럼 바로 이어 되풀이한 것은 힘주어 한 말이다.
        let apart = before.atoms != last[0].atoms
            && last.iter().any(|part| part.value.is_some() || !part.josa().is_empty() || len > 1);
        // "민지는 학교에 있고 지호는 집에 있어요 학교에."의 "학교에"는 바로 앞의 "집에"를 고쳐 말한 것일 수 있다.
        let role = |part: &Part| {
            (!part.josa().is_empty() || part.value.is_some()).then(|| (part.josa().to_owned(), part.value.is_some()))
        };
        let rival = last.iter().filter(|part| role(part).is_some()).any(|said| {
            parts[start..at]
                .iter()
                .rev()
                .find(|part| role(part) == role(said))
                .is_some_and(|near| near.atoms != said.atoms)
        });
        if rival {
            return None;
        }
        // "두 번 다시 안 갈 거야. 두 번 다시."처럼 문장을 맺고 되풀이한 것은 힘주어 한 말이다.
        let closed = !before.ends && (before.paused || crate::refine::words::may_end_clause(&before.key));
        (same && apart && closed && !last[len - 1].asks).then(|| {
            let end = said[before.end..last[0].start].trim_end().len();
            said[..before.end + end].trim_end_matches([',', ' ']).to_owned() + &said[last[len - 1].end..]
        })
    })
}

fn check_with(said: &str, tidied: &str, wide: bool) -> Result<(), Fault> {
    if is_long(said) || is_long(tidied) {
        return Err(Fault::TooLong);
    }
    let (said, tidied) = (said.trim_end(), tidied.trim_end());
    // 웹의 입력란에서는 줄바꿈이 Enter가 되어 글이 보내질 수 있다. 수만 세면 자리를 옮긴 것을 놓치므로 줄마다 견준다.
    let (old, new): (Vec<&str>, Vec<&str>) = (said.split('\n').collect(), tidied.split('\n').collect());
    if old.len() != new.len() || !old.iter().zip(&new).all(|(old, new)| marks::same_bullet(old, new)) {
        return Err(if tidied.trim().is_empty() { Fault::Empty } else { Fault::Layout });
    }
    if !marks::same_signs(said, tidied) {
        return Err(Fault::Symbol);
    }
    old.into_iter().zip(new).try_for_each(|(old, new)| check_line(old, new, wide))
}

fn check_line(said: &str, tidied: &str, wide: bool) -> Result<(), Fault> {
    let with = |text: &str, rules| refine(text, &[], None, rules).text;
    let notation = Rules { notation: true, ..Rules::NONE };
    let first = compare(said, tidied, wide);
    let noted = with(said, notation);
    let others = || {
        [
            (noted.clone(), tidied.to_owned()),
            (noted.clone(), with(tidied, notation)),
            (with(said, Rules { layout: false, ..Rules::ALL }), tidied.to_owned()),
            (with(said, Rules::ALL), tidied.to_owned()),
        ]
    };
    if first.is_ok() {
        return first;
    }
    // 규칙이 바꾼 것이 없으면 같은 두 글이다.
    let mut seen = vec![(said.to_owned(), tidied.to_owned())];
    for pair in others() {
        if !seen.contains(&pair) {
            if compare(&pair.0, &pair.1, wide).is_ok() {
                return Ok(());
            }
            seen.push(pair);
        }
    }
    first
}

/// 일본어와 중국어는 띄어 쓰지 않으므로 쉼표에서 나눈다. 전각 물음표도 같은 물음표로 본다.
fn split(text: &str) -> String {
    ['、', '。', '，'].iter().fold(text.replace('？', "?"), |text, c| text.replace(*c, &format!("{c} ")))
}

fn compare(said: &str, tidied: &str, wide: bool) -> Result<(), Fault> {
    let (said, tidied) = (&split(said), &split(tidied));
    let (old, new) = (parts(said), parts(tidied));
    if new.is_empty() {
        return if old.is_empty() { Ok(()) } else { Err(Fault::Empty) };
    }
    let target: Vec<&Atom> = new.iter().flat_map(|part| &part.atoms).collect();
    let mut spare = Spare::new(said, &old);
    spare.wide = wide;
    if !(Search { old: &old, target: &target, spare: &spare, seen: HashMap::new() }).fits(0, 0, None) {
        return Err(blame(&old, &new));
    }
    if !marks::same_symbols(said, tidied) {
        return Err(Fault::Symbol);
    }
    if moves_end(&old, &new) {
        return Err(Fault::Moved);
    }
    if marks::same_questions(said, tidied) { Ok(()) } else { Err(Fault::Question) }
}

/// 낱말은 그대로인데 문장의 끝이 옆으로 옮겨 갔는지 여부. 그러면 "어제"가 다른 문장의 말이 된다.
fn moves_end(old: &[Part], new: &[Part]) -> bool {
    let ends = |parts: &[Part]| {
        let mut at = 0;
        let ends = parts.iter().filter_map(|part| {
            at += part.atoms.len();
            part.ends.then_some(at)
        });
        (ends.collect::<Vec<_>>(), parts.iter().flat_map(|part| part.atoms.clone()).collect::<Vec<_>>())
    };
    let ((was, said), (now, tidied)) = (ends(old), ends(new));
    let near = |a: usize, b: usize| a.abs_diff(b) <= 8;
    said == tidied
        && now.iter().any(|end| !was.contains(end) && was.iter().any(|gone| !now.contains(gone) && near(*gone, *end)))
}

struct Search<'a> {
    old: &'a [Part<'a>],
    target: &'a [&'a Atom],
    spare: &'a Spare,
    /// (전사한 글의 낱말, 다듬은 글의 글자, 바로 앞을 뺐는지)마다의 결과.
    seen: HashMap<(usize, usize, Option<usize>), bool>,
}

impl Search<'_> {
    /// 전사한 글의 `at`번째 낱말부터가 다듬은 글의 `to`번째 글자부터와 맞는지 여부. `cut`은 바로 앞에서 뺀 묶음의 시작이다.
    fn fits(&mut self, at: usize, to: usize, cut: Option<usize>) -> bool {
        if let Some(known) = self.seen.get(&(at, to, cut)) {
            return *known;
        }
        let fits = self.look(at, to, cut);
        self.seen.insert((at, to, cut), fits);
        fits
    }

    fn look(&mut self, at: usize, to: usize, cut: Option<usize>) -> bool {
        let Some(part) = self.old.get(at) else { return to == self.target.len() };
        let rest = &self.target[to..];
        if let Some(len) = part.matches(rest)
            && self.fits(at + len.parts, to + len.atoms, None)
        {
            return true;
        }
        // "수정을 해야"를 "수정해야"로 적었다.
        if self.spare.wide
            && ["을", "를"].contains(&part.josa())
            && self.old.get(at + 1).is_some_and(|next| next.key.starts_with(['하', '해', '했']))
        {
            let noun: Vec<Atom> = part.stem().chars().map(Atom::Letter).collect();
            let same = rest.len() > noun.len() && noun.iter().zip(rest).all(|(a, b)| a == *b);
            if same && self.fits(at + 1, to + noun.len(), None) {
                return true;
            }
        }
        // "세 시에, 아니 네 시"를 "네 시에"로 적었다.
        if let Some(josa) = cut.and_then(|from| self.spare.inherited(self.old, from, at)) {
            let longer: Vec<Atom> = part.atoms.iter().cloned().chain(josa.chars().map(Atom::Letter)).collect();
            let same = rest.len() >= longer.len() && longer.iter().zip(rest).all(|(a, b)| a == *b);
            if same && self.fits(at + 1, to + longer.len(), None) {
                return true;
            }
        }
        // 이어진 묶음은 한 번에 뺀다.
        cut.is_none()
            && (at + 1..=self.old.len())
                .any(|end| self.spare.explains(self.old, at, end) && self.fits(end, to, Some(at)))
    }
}

/// 받아들이지 않은 까닭을 낱말을 견줘 짐작한다.
fn blame(old: &[Part], new: &[Part]) -> Fault {
    let same = |a: &Part, b: &Part| a.atoms == b.atoms;
    let head = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let (old, new) = (&old[head..], &new[head..]);
    let tail = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let (old, new) = (&old[..old.len() - tail], &new[..new.len() - tail]);
    let gone: Vec<&Part> = old.iter().filter(|a| !new.iter().any(|b| same(a, b))).collect();
    let come: Vec<&Part> = new.iter().filter(|b| !old.iter().any(|a| same(a, b))).collect();
    match (gone.first(), come.first()) {
        (Some(a), Some(b)) => {
            let (from, to) = (a.key.clone(), b.key.clone());
            let shared = from.chars().zip(to.chars()).take_while(|(a, b)| a == b).count();
            let (x, y) = (jamo(&from), jamo(&to));
            if shared > 0 && (a.stem() == b.stem() || shared + 1 >= from.chars().count().min(to.chars().count())) {
                Fault::Ending(from, to)
            } else if distance(&x, &y) * 3 <= x.len().max(y.len()) {
                Fault::Spelled(from, to)
            } else {
                Fault::Changed(from, to)
            }
        }
        (None, Some(b)) => Fault::Added(b.key.clone()),
        (Some(a), None) => Fault::Removed(a.key.clone()),
        // 같은 낱말의 수나 순서가 다르다.
        (None, None) => match (old.first(), new.first()) {
            (Some(a), _) if old.len() >= new.len() => Fault::Removed(a.key.clone()),
            (_, Some(b)) => Fault::Added(b.key.clone()),
            _ => Fault::Empty,
        },
    }
}

#[cfg(test)]
mod tests;
