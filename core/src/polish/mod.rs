//! 언어 모델이 저절로 다듬은 글을 받아들일지 정한다.
//!
//! 사용자가 시키지 않은 고침이므로 묻지 않는다. 조금이라도 의심스러우면 전사한 글을 그대로 둔다. 받아들이는 것은 간투어, 되풀이,
//! 고쳐 말한 앞부분을 뺀 것과 띄어쓰기, 문장 부호, 숫자의 모양뿐이다. 줄은 규칙이 나눈 그대로 둔다.
//!
//! 두 글을 글자와 값의 줄로 바꿔, 전사한 글에서 낱말의 묶음을 빼면 다듬은 글이 되는지 본다. 새 낱말이나 달라진 낱말이 있으면 그런
//! 방법이 없다. 뺀 묶음은 모두 까닭이 있어야 한다.

mod facts;
mod marks;
pub(crate) mod mend;
mod parts;
mod prompt;
mod scope;
mod slip;
mod spare;
mod worth;

use std::collections::HashMap;

use crate::{
    refine::{Rules, refine},
    rewrite::check::{distance, jamo},
};
pub use facts::accept;
pub use mend::mend;
use parts::{Atom, Part, parts};
pub use prompt::{opening, order};
use spare::Spare;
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
    if check(said, tidied).is_ok() { tidied } else { said }
}

/// 다듬은 글 `tidied`가 전사한 글 `said`에서 허락한 것만 고쳤는지 확인한다.
///
/// 규칙(`refine`)이 고치는 것은 이미 확인을 마친 것이므로, 규칙이 고친 글에서 더 고친 것도 받아들인다.
pub fn check(said: &str, tidied: &str) -> Result<(), Fault> {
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
    old.into_iter().zip(new).try_for_each(|(old, new)| check_line(old, new))
}

fn check_line(said: &str, tidied: &str) -> Result<(), Fault> {
    let with = |text: &str, rules| refine(text, &[], None, rules).text;
    let notation = Rules { notation: true, ..Rules::NONE };
    let first = compare(said, tidied);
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
            if compare(&pair.0, &pair.1).is_ok() {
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

fn compare(said: &str, tidied: &str) -> Result<(), Fault> {
    let (said, tidied) = (&split(said), &split(tidied));
    let (old, new) = (parts(said), parts(tidied));
    if new.is_empty() {
        return if old.is_empty() { Ok(()) } else { Err(Fault::Empty) };
    }
    let target: Vec<&Atom> = new.iter().flat_map(|part| &part.atoms).collect();
    let spare = Spare::new(said, &old);
    if !(Search { old: &old, target: &target, spare: &spare, seen: HashMap::new() }).fits(0, 0, None) {
        return Err(blame(&old, &new));
    }
    if !marks::same_symbols(said, tidied) {
        return Err(Fault::Symbol);
    }
    if marks::same_questions(said, tidied) { Ok(()) } else { Err(Fault::Question) }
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
