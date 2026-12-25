//! 말한 글과 답의 낱말을 맞추고, 남은 것과 달라진 것에 까닭이 있는지 본다.

use std::ops::Range;

use super::{
    spare::{announces, describes, is_becoming, is_doing, is_order, is_person, is_thing, is_title, light},
    stem::{kin, starts_alike},
    tok::Tok,
};
use crate::{
    polish::{Fault, marks::is_question},
    refine::words::{has_hangul, is_hangul, same_josa},
    rewrite::facts::Value,
};

/// 맞춘 낱말. 띄어쓰기만 다르면 여러 낱말이 하나에 맞는다.
struct Pair {
    old: Range<usize>,
    new: Range<usize>,
}

/// 맞춘 결과와 거기에서 알 수 있는 것.
pub struct View<'a> {
    pub old: &'a [Tok],
    pub new: &'a [Tok],
    pairs: Vec<Pair>,
    /// 말한 낱말과 맞은 답의 낱말.
    pub to_new: Vec<Option<usize>>,
    pub to_old: Vec<Option<usize>>,
    /// 목록의 항목이 있는 줄.
    pub items: Vec<usize>,
    /// 끝의 금지나 취소가 앞에서 "-고"로 늘어놓은 일에 모두 걸리는 문장.
    pub banned: Option<Range<usize>>,
}

/// 답이 걸린 자리.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// 말한 글의 낱말.
    Old(usize),
    /// 답의 낱말.
    New(usize),
    /// 나눈 자리처럼 한 줄만 되돌려서는 풀리지 않는 것.
    Whole,
}

/// 걸린 것을 모으는 곳. `every`가 아니면 하나만 모은다.
struct Found {
    every: bool,
    list: Vec<(At, Fault)>,
}

impl Found {
    fn add(&mut self, at: At, fault: Fault) {
        self.list.push((at, fault));
    }

    fn enough(&self) -> bool {
        !self.every && !self.list.is_empty()
    }
}

pub fn judge(view: &View) -> Result<(), Fault> {
    let found = look(view, false);
    found.into_iter().next().map_or(Ok(()), |(_, fault)| Err(fault))
}

/// 걸린 자리를 모두 찾는다.
pub fn faults(view: &View) -> Vec<(At, Fault)> {
    look(view, true)
}

fn look(view: &View, every: bool) -> Vec<(At, Fault)> {
    let mut found = Found { every, list: Vec::new() };
    for check in [View::removed, View::added, View::changed, View::parted] {
        check(view, &mut found);
        if found.enough() {
            return found.list;
        }
    }
    if let Err(fault) = view.listed() {
        found.add(At::Whole, fault);
    }
    found.list
}

pub fn view<'a>(old: &'a [Tok], new: &'a [Tok]) -> View<'a> {
    let pairs = align(old, new);
    let (mut to_new, mut to_old) = (vec![None; old.len()], vec![None; new.len()]);
    for pair in &pairs {
        pair.old.clone().for_each(|i| to_new[i] = Some(pair.new.end - 1));
        pair.new.clone().for_each(|j| to_old[j] = Some(pair.old.end - 1));
    }
    let mut items: Vec<usize> = new.iter().filter(|tok| tok.item).map(|tok| tok.line).collect();
    items.dedup();
    View { old, new, pairs, to_new, to_old, items, banned: banned(old) }
}

fn value_same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Time { minutes: x, half: p }, Value::Time { minutes: y, half: q }) => {
            x == y || p != q && x % 720 == y % 720
        }
        (Value::Number { value: x, unit: p }, Value::Number { value: y, unit: q }) => {
            x == y && (p == q || p.is_empty() && ["ml", "g", "l", "kg", "mL"].contains(&q.as_str()))
        }
        _ => a == b,
    }
}

/// 부정하는 말의 갈래. "안"과 "않"은 같고 "못"과 "아니"는 다르다.
fn denial(tok: &Tok) -> u8 {
    match () {
        () if tok.starts_in(&["못"]) => 1,
        () if tok.starts_in(&["아니", "아닌", "아닙", "아님", "아녜"]) => 2,
        () if tok.core.is_ascii() => 3,
        () => 0,
    }
}

/// "줄어들다"와 "줄다", "늘어나다"와 "늘다"는 같은 말이다. 긴 것을 짧은 것으로 바꾼다.
fn shorter(word: &str) -> String {
    const PAIRS: [(&str, &str); 9] = [
        ("줄어들", "줄"),
        ("줄어든", "준"),
        ("줄어듦", "줆"),
        ("줄어듭", "줍"),
        ("늘어났", "늘었"),
        ("늘어난", "는"),
        ("늘어남", "늚"),
        ("늘어납", "늡"),
        ("늘어나", "늘"),
    ];
    let found = PAIRS.iter().find_map(|(long, short)| Some(format!("{short}{}", word.strip_prefix(long)?)));
    found.unwrap_or_else(|| word.to_owned())
}

/// 활용이나 조사만 다른 말인지 여부.
pub fn same(a: &Tok, b: &Tok) -> bool {
    // "20%"와 "20"
    if a.value.is_some()
        && a.raw.contains('%') != b.raw.contains('%')
        && !b.core.contains("퍼센트")
        && !a.core.contains("퍼센트")
    {
        return false;
    }
    if a.core == b.core {
        return true;
    }
    // 말을 맺는 "이상입니다"와, 탈이 났다는 "이상"
    if a.starts_in(&["이상입", "이상이"]) != b.starts_in(&["이상입", "이상이"]) {
        return false;
    }
    match (&a.value, &b.value) {
        (Some(a), Some(b)) => return value_same(a, b),
        (Some(_), None) | (None, Some(_)) => {
            let digits = |tok: &Tok| tok.core.contains(|c: char| c.is_ascii_digit());
            let split = |tok: &Tok| tok.core.contains(' ');
            return !digits(a) && !digits(b) && !split(a) && !split(b) && kin(&a.core, &b.core);
        }
        (None, None) => {}
    }
    match (a.denies(), b.denies()) {
        (true, true) => denial(a) == denial(b),
        (false, false) => {
            // "알려"와 "알려주기"
            let given =
                b.item && b.core.strip_suffix("주기").is_some_and(|stem| stem.chars().count() > 1 && a.core == stem);
            given || kin(&a.core, &b.core) || kin(&shorter(&a.core), &shorter(&b.core))
        }
        _ => false,
    }
}

/// 동사를 같은 뜻의 한자어로 맺은 것인지 여부. "바꾸고"와 "변경"
fn renamed(old: &Tok, new: &Tok) -> bool {
    #[rustfmt::skip]
    const NAMES: [(&str, &[&str]); 18] = [
        ("바꾸고", &["변경", "교체"]), ("되고", &["가능"]), ("나누고", &["분담", "분배"]), ("쓰고", &["사용", "작성"]), ("만들고", &["제작"]),
        ("보내고", &["발송", "전달"]), ("고치고", &["수정", "수리"]), ("정하고", &["결정"]), ("빼고", &["제외"]), ("넣고", &["추가"]),
        ("모으고", &["수집"]), ("미루고", &["연기"]), ("잡고", &["예약"]), ("늘고", &["증가"]), ("줄고", &["감소"]), ("사고", &["구매", "구입"]), ("열고", &["개최"]), ("먹고", &["식사"]),
    ];
    let name = new.core.trim_end_matches('함');
    old.value.is_none()
        && !old.denies()
        && NAMES.iter().any(|(verb, names)| names.contains(&name) && kin(&old.core, verb))
}

/// 띄어쓰기가 달라 여러 낱말이 하나가 된 것인지 여부. "장 보기"와 "장보기", "수정을 해야"와 "수정해야"
fn joined(parts: &[Tok], whole: &Tok) -> bool {
    let inner = |tok: &Tok| !tok.last && tok.closes();
    let Some((last, before)) = parts.split_last() else { return false };
    // "예약하려고 했는데"는 한 일이 아니다.
    let intends = |tok: &Tok| tok.ends_in(&["려고", "려다", "려다가"]);
    if !starts_alike(&parts[0].core, &whole.core) || parts.iter().any(intends) && !intends(whole) {
        return false;
    }
    if whole.value.is_some() || before.iter().any(inner) || parts.iter().any(|part| part.core.is_ascii()) {
        return false;
    }
    // "책으로 하자"와 "책으로"
    if !whole.item && whole.last && !whole.is_verb() && parts[0].stem() == whole.stem() && last.closes() {
        return false;
    }
    // 뒤의 낱말이 사라진 것을 이어 쓴 것으로 보지 않는다. "알려 드릴게요"와 "알려", "계란 와"와 "계란이랑"
    let kept = is_doing(last)
        || is_becoming(last)
        || parts.iter().map(|part| part.core.as_str()).collect::<String>() == whole.core;
    if !kept && kin(&before[0].core, &whole.core) {
        return false;
    }
    let tight = |text: &str| text.replace(' ', "");
    let plain: String = parts.iter().map(|part| tight(&part.core)).collect();
    let bare: String = before.iter().map(|part| tight(part.stem())).chain([tight(&last.core)]).collect();
    let whole = tight(&whole.core);
    plain == whole || kin(&plain, &whole) || kin(&bare, &whole)
}

/// 가장 많이 맞는 방법. 빼거나 더할 까닭이 있어 보이는 말은 남아도 덜 아깝다.
fn align(old: &[Tok], new: &[Tok]) -> Vec<Pair> {
    const SHAPES: [(usize, usize); 6] = [(1, 1), (2, 1), (1, 2), (3, 1), (1, 3), (4, 1)];
    /// 말한 낱말을 남기는 것과 답의 낱말을 남기는 것.
    const LEFT: [usize; 2] = [100, 101];
    let (rows, cols) = (old.len() + 1, new.len() + 1);
    let at = |i: usize, j: usize| i * cols + j;
    let mut best = vec![(0i32, LEFT[0]); rows * cols];
    for i in 0..rows {
        for j in 0..cols {
            if i == 0 && j == 0 {
                continue;
            }
            let cost = |tok: &Tok| if light(tok) { 0 } else { 3 };
            let mut top = (i32::MIN, 0);
            if i > 0 {
                top = top.max((best[at(i - 1, j)].0 - cost(&old[i - 1]), LEFT[0]));
            }
            if j > 0 {
                top = top.max((best[at(i, j - 1)].0 - cost(&new[j - 1]), LEFT[1]));
            }
            for (shape, (x, y)) in SHAPES.into_iter().enumerate() {
                if i < x || j < y {
                    continue;
                }
                let (a, b) = (&old[i - x..i], &new[j - y..j]);
                let gain = match (x, y) {
                    (1, 1) if a[0].core == b[0].core && same(&a[0], &b[0]) => 11,
                    (1, 1) if same(&a[0], &b[0]) => 9,
                    (1, 1) if renamed(&a[0], &b[0]) => 8,
                    (2, 1) if a[0].is(&["안", "못"]) && is_becoming(&a[1]) && b[0].starts_in(&["불가"]) => 17,
                    (2.., 1) if joined(a, &b[0]) => 9 * x as i32,
                    (1, 2..) if joined(b, &a[0]) => 9 * y as i32,
                    _ => continue,
                };
                let (before, how) = best[at(i - x, j - y)];
                // 이어서 맞는 것을 조금 낫게 본다.
                top = top.max((before + gain + i32::from(how < LEFT[0]), shape));
            }
            best[at(i, j)] = top;
        }
    }
    let (mut i, mut j, mut out) = (old.len(), new.len(), Vec::new());
    while i > 0 || j > 0 {
        let shape = best[at(i, j)].1;
        if shape == LEFT[0] {
            i -= 1;
        } else if shape == LEFT[1] {
            j -= 1;
        } else {
            let (x, y) = SHAPES[shape];
            out.push(Pair { old: i - x..i, new: j - y..j });
            (i, j) = (i - x, j - y);
        }
    }
    out.reverse();
    out
}

/// 끝에서 한꺼번에 금지하거나 취소한 문장. "만지고 찍고 먹으면 안 됩니다", "올리고 줄이는 건 다 안 하기로 했어요"
fn banned(old: &[Tok]) -> Option<Range<usize>> {
    (1..old.len()).find_map(|at| {
        let (tok, before) = (&old[at], &old[at - 1]);
        let forbids = before.supposes()
            && (tok.is(&["안"]) && old.get(at + 1).is_some_and(is_becoming)
                || tok.starts_in(&["안돼", "안되", "안됩", "안됨"]));
        let all =
            before.is(&["다", "모두", "전부"]) && at > 1 && (is_thing(&old[at - 2]) || old[at - 2].ends_in(&["고"]));
        let drops = all && (tok.denies() || tok.starts_in(&["취소", "미루", "미뤄", "보류", "빼", "그만"]));
        let range = sentence(old, at);
        let listed = old[range.start..at].iter().any(|tok| tok.ends_in(&["고"]) && !tok.denies());
        ((forbids || drops) && listed).then_some(range)
    })
}

/// 이 낱말이 있는 문장.
pub fn sentence(toks: &[Tok], at: usize) -> Range<usize> {
    let from = toks[..at].iter().rposition(Tok::closes).map_or(0, |end| end + 1);
    let to = (at..toks.len()).find(|&i| toks[i].closes()).map_or(toks.len(), |end| end + 1);
    from..to
}

impl View<'_> {
    pub fn is_list(&self) -> bool {
        !self.items.is_empty()
    }

    /// 첫 항목보다 앞에서 말한 것인지 여부.
    pub fn in_head(&self, at: usize) -> bool {
        let first = (0..self.new.len()).find(|&j| self.new[j].item && self.to_old[j].is_some());
        first.and_then(|j| self.to_old[j]).is_some_and(|first| at < first)
    }

    /// 말한 글에만 있는 말마다 까닭이 있는지 본다.
    fn removed(&self, found: &mut Found) {
        let old = self.old;
        let mut free: Vec<bool> = (0..old.len()).map(|i| self.to_new[i].is_some() || self.is_spare(i)).collect();
        self.free_phrases(&mut free);
        // 다른 항목은 "-기"로 맺었는데 한 항목에서만 동사가 빠진 것. "3. 자전거 바람"
        let deeds = self.new.iter().any(|tok| tok.item && tok.last && tok.is_verb() && tok.ends_in(&["기"]));
        for i in 1..old.len() {
            let ends =
                self.to_new[i - 1].is_some_and(|j| self.new[j].item && self.new[j].last && !self.new[j].is_verb());
            let deed = old[i].ends_in(&["고", "고요"]) && old[i].is_verb() && !light(&old[i]) && !is_becoming(&old[i]);
            if deeds
                && ends
                && deed
                && self.to_new[i].is_none()
                && self.new[self.to_new[i - 1].unwrap_or(0)].value.is_none()
            {
                free[i] = false;
            }
        }
        // "에이 동 앞으로 와"의 "에이"는 군말이 아니라 A를 적은 것이다.
        const NAMED: [&str; 14] =
            ["동", "반", "팀", "조", "관", "급", "형", "홀", "코스", "블록", "구역", "타입", "석", "등급"];
        for i in 0..old.len().saturating_sub(1) {
            let named = NAMED.contains(&old[i + 1].stem()) || NAMED.contains(&old[i + 1].core.as_str());
            if old[i].is(&["에이"]) && old[i].mark.is_none() && named && self.to_new[i].is_none() {
                found.add(At::Old(i), Fault::Removed(old[i].raw.clone()));
                if found.enough() {
                    return;
                }
            }
        }
        // "가지 말라고 했는데 또 갔어"를 "가지 말라고 했는데."에서 맺으면 한 일이 사라진다.
        for i in 1..old.len() {
            let verb = |tok: &Tok| tok.is_verb() || tok.is_surely_verb();
            let before = (0..i).rev().find_map(|i| self.to_new[i]);
            let stops = before.is_some_and(|j| {
                j + 1 == self.new.len() && self.new[j].ends_in(&["는데", "은데", "지만", "니까"]) && !self.new[j].item
            });
            if stops && old[i].closes() && verb(&old[i]) && old[i].past() && self.to_new[i].is_none() {
                found.add(At::Old(i), Fault::Removed(old[i].raw.clone()));
                if found.enough() {
                    return;
                }
            }
        }
        // 되풀이는 내용이 있는 말만 이어 놓고 본다.
        let content: Vec<usize> = (0..old.len()).filter(|&i| self.to_new[i].is_some() || !free[i]).collect();
        let mut at = 0;
        while at < content.len() {
            if free[content[at]] {
                at += 1;
                continue;
            }
            let limit = (at..content.len()).find(|&i| free[content[i]]).unwrap_or(content.len());
            let end = (at + 1..=limit).rev().find(|&end| self.repeats(&content, at..end));
            let Some(end) = end else {
                let tok = &old[content[at]];
                let word = tok.raw.clone();
                let fault = if tok.denies() { Fault::Negation(word) } else { Fault::Removed(word) };
                found.add(At::Old(content[at]), fault);
                if found.enough() {
                    return;
                }
                at += 1;
                continue;
            };
            at = end;
        }
    }

    /// 답에만 있는 말마다 까닭이 있는지 본다.
    fn added(&self, found: &mut Found) {
        for (at, tok) in self.new.iter().enumerate() {
            if tok.mark == Some('?')
                && self.to_old[at].is_none()
                && !self.old.iter().any(|tok| tok.mark == Some('?'))
                && !tok.is_verb()
            {
                found.add(At::New(at), Fault::Question);
            }
            let before = at.checked_sub(1).map(|i| &self.new[i]).filter(|before| before.line == tok.line);
            // "이사 준비로 마:"
            let cut = tok.last && (tok.is(&["안", "못"]) || tok.item && (tok.is(&["수"]) || tok.ends_in(&["기로"])))
                || tok.is(&["마"]) && !before.is_some_and(|before| before.ends_in(&["지"]));
            // 말하지 않은 되풀이. "전화 전화 주세요"
            let doubled = |toks: &[Tok]| toks.windows(2).any(|two| two[0].core == tok.core && two[1].core == tok.core);
            let cut = cut || before.is_some_and(|before| before.core == tok.core) && !doubled(self.old);
            if cut || self.to_old[at].is_none() && !self.is_filled(at) {
                let word = tok.raw.clone();
                found.add(At::New(at), if tok.denies() { Fault::Negation(word) } else { Fault::Added(word) });
                if found.enough() {
                    return;
                }
            }
        }
    }

    /// 맞춘 말의 뜻이 그대로인지 본다.
    fn changed(&self, found: &mut Found) {
        for pair in &self.pairs {
            if let Some(fault) = self.differs(pair) {
                found.add(At::New(pair.new.end - 1), fault);
                if found.enough() {
                    return;
                }
            }
        }
    }

    /// 목록이 아닌 줄이 말한 문장의 서술어 앞에서 끊겼는지 여부. "선물은 책으로 하자"와 "선물은 책으로"
    fn cut_short(&self, at: usize, new: &Tok) -> bool {
        let said = |tok: &Tok| tok.is_verb() || tok.is_surely_verb() || tok.level().is_some() || tok.requests();
        let end = sentence(self.old, at).end;
        !new.item
            && new.stops()
            && new.mark != Some(':')
            && has_hangul(&new.core)
            && !said(new)
            && !said(&self.old[at])
                        && !self.old[at].closes()
            // "기록 32분 아 다시 보니까"는 말을 끊고 새로 시작한 것이다.
                        && !self.old.get(at + 1).is_some_and(|tok| tok.is(&["아", "앗", "아니", "아니다", "잠깐만"]))
            && (at + 1..end).any(|i| self.to_new[i].is_none() && said(&self.old[i]))
    }

    fn differs(&self, pair: &Pair) -> Option<Fault> {
        // "머니까"를 "멀니까"로 틀리게 적은 것
        let misspelt = |tok: &Tok| {
            let stem = ["니까", "니까요"].iter().find_map(|tail| tok.core.strip_suffix(tail));
            stem.and_then(|stem| stem.chars().last()).is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 8)
        };
        let at = pair.old.end - 1;
        let (old, new) = (&self.old[at], &self.new[pair.new.end - 1]);
        let asks = new.mark == Some('?');
        if misspelt(new) && !misspelt(old) {
            return Some(Fault::Meaning("맞춤법", old.raw.clone(), new.raw.clone()));
        }
        if !new.item
            && let Some(what) = manner(old, new)
        {
            return Some(Fault::Meaning(what, old.raw.clone(), new.raw.clone()));
        }
        if self.cut_short(at, new) {
            return Some(Fault::Removed(self.old[sentence(self.old, at).end - 1].raw.clone()));
        }
        // "start a bit later, you know?"에서 끝의 군말이 빠진 것
        let end = &self.old[sentence(self.old, at).end - 1];
        if asks && end.mark == Some('?') {
            return None;
        }
        if old.mark == Some('?') && !asks {
            return Some(Fault::Question);
        }
        // "let's do Monday"는 묻는 말이 아니다.
        if asks && old.mark != Some('?') && self.old[sentence(self.old, at)].iter().any(|tok| tok.is(&["let's"])) {
            return Some(Fault::Question);
        }
        if asks && old.mark != Some('?') {
            let words = self.old[sentence(self.old, at).start..=at].iter();
            let words: Vec<_> = words.map(|tok| tok.raw.trim_end_matches(['.', '!'])).collect();
            let invites = old.ends_in(&["죠", "지요"]) || old.starts_in(&["어떠", "어때"]);
            let asked = old.ends_in(&["래요", "더라"])
                || old.mark.is_none() && invites
                || old.mark.is_none() && english_question(&self.old[at.saturating_sub(12)..=at]);
            if !asked && !is_question(&words.join(" ")) {
                return Some(Fault::Question);
            }
        }
        let what = if old.core == new.core && !new.item { None } else { self.meaning(at, old, new) };
        what.map(|what| Fault::Meaning(what, old.raw.clone(), new.raw.clone()))
    }

    /// 활용이나 조사가 달라지면서 바뀐 뜻.
    fn meaning(&self, at: usize, old: &Tok, new: &Tok) -> Option<&'static str> {
        if !role_kept(old, new) {
            return Some("구실");
        }
        // "하지 말라고 했는데 또 했어"의 "했어"가 "했는데."와 맞은 것
        let trails = |tok: &Tok| tok.ends_in(&["는데", "은데", "지만", "니까"]);
        if old.closes() && new.closes() && new.mark != Some(':') && old.is_verb() && trails(new) && !trails(old) {
            return Some("맺음말");
        }
        // "배포가 있어서요"는 형편을 말한 것이고 "배포하기"는 할 일이다.
        let there = self.old.get(at + 1).is_some_and(|next| next.starts_in(&["있", "없"]));
        if new.item && matches!(old.josa(), "이" | "가") && there && new.ends_in(&["하기", "함"]) {
            return Some("맺음말");
        }
        // "가도 돼"는 해도 되는 일이고 "가야 돼"는 해야 하는 일이다. "가면 돼"도 꼭 해야 한다는 말이 아니다.
        let fine = self.old.get(at + 1).is_some_and(|next| next.starts_in(&["되", "돼", "됩", "괜찮"]));
        let must = |tok: &Tok| tok.ends_in(&["야", "야만"]);
        let may = |tok: &Tok| ["도", "면"].into_iter().find(|end| tok.core.ends_with(end));
        if fine && (may(old).is_some() && must(new) || must(old) && may(new).is_some())
            || fine && may(old).is_some() && may(new).is_some() && may(old) != may(new)
        {
            return Some("허락");
        }
        // "책 들고 와"를 "책 들기"와 "오기"로 나누면 가져오라는 말이 사라진다.
        let alone = self.to_new[at].is_some_and(|j| j == 0 || self.new[j - 1].last || !self.new[j - 1].item);
        if new.is(&["가기", "오기"]) && new.item && new.last && alone && at > 0 && self.old[at - 1].ends_in(&["고"])
        {
            return Some("이어진 일");
        }
        // "할머니가 매일 할머니가 심은 상추를 드셔"를 "할머니 심은"으로 적으면 누가 심었는지 흐려진다.
        let twice = self.old[..at].iter().any(|tok| tok.stem() == old.stem() && tok.josa() == old.josa());
        let bare =
            matches!(old.josa(), "이" | "가" | "께서") && new.josa().is_empty() && !new.item && old.core != new.core;
        if bare && twice && self.old.get(at + 1).is_some_and(describes) {
            return Some("구실");
        }
        // "머리 감기고"를 "머리 감기"로 맺으면 스스로 감는 일이 된다.
        #[rustfmt::skip]
        const DONE_TO: [&str; 15] = [
            "감기고", "씻기고", "벗기고", "맡기고", "옮기고", "남기고", "숨기고", "웃기고", "안기고", "굶기고", "빗기고", "넘기고", "담기고", "챙기고", "튀기고",
        ];
        if DONE_TO.contains(&old.core.as_str()) && old.core.strip_suffix('고') == Some(new.core.as_str()) {
            return Some("맺음말");
        }
        // "아이는 두고 와"의 "아이"는 두고 올 대상이다.
        let topic = matches!(old.josa(), "은" | "는") && matches!(new.josa(), "이" | "가");
        let asked = self.old[sentence(self.old, at)].iter().any(|tok| tok.requests() || tok.is(&["가", "가자"]));
        if topic && asked && old.stem() == new.stem() {
            return Some("구실");
        }
        // "30분쯤"과 "30분"
        if old.value.is_some() && old.ends_in(&["쯤"]) && !new.ends_in(&["쯤", "정도"]) {
            return Some("어림");
        }
        // "중국어예요"와 "중국어"
        let bare = |rest: &str| ["이", "예", "입", "에요"].iter().any(|head| rest.starts_with(head));
        let named = old.core.strip_prefix(new.core.as_str()).is_some_and(bare);
        if let (Some(a), Some(b)) = (old.level(), new.level())
            && a != b
            && !named
        {
            return Some("높임");
        }

        // "견적 받아 두세요"의 "두"는 수로 읽힌다.
        if new.core == "둠" && old.is(&["두세요", "두십시오"]) {
            return Some("맺음말");
        }
        if old.value.is_some() || old.core.is_ascii() {
            return None;
        }
        // "-고"로 이은 일도 마지막 말이 지난 일이면 지난 일이다.
        let past = old.past() || self.ended(at).is_some_and(|end| self.old[end].past());
        let planned = at > 0 && self.old[at - 1].ends_in(&["기로"]);
        let to_do = new.ends_in(&["기"]) && !old.ends_in(&["기", "기로", "기는"]);
        let last = new.core.chars().last();
        let named = last.is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 16);
        let lost = old.past() && !new.past() && !named && !planned && !new.ends_in(&["고"]);
        // "청소하고 장 보는 것까지 다 했어"를 "- 청소"로, "세차하고 분리수거까지 끝냈어요"를 "- 세차하고"로 나눈 것
        let open = new.item
            && new.last
            && past
            && !old.past()
                        // "이번 여행에서 좋았던 건 바다랑 음식이랑 숙소였어"
            && !(old.ends_in(&["였어", "였어요", "였습니다"]) && self.old[..at].iter().any(|tok| tok.ends_in(&["던"])))
            && !old.ends_in(&["이고", "자고", "라고", "다고"])
            && (new.ends_in(&["고"]) || !new.is_verb() && !named);
        let titled = self.is_list() && self.in_head(at) && !new.item && !new.past();
        if is_thing(new) || titled && announces(old) || titled && old.ends_in(&["는데", "는데요"]) {
            return None;
        }
        if past && to_do && !planned || new.past() && !past || lost || open {
            return Some("때");
        }
        // "보내 드려"를 "보내 드림"으로 맺으면 이미 한 일로 읽힌다. "약 먹이는 법:"의 아래는 하는 법이어서 괜찮다.
        let manual = self
            .new
            .iter()
            .take_while(|tok| !tok.item)
            .any(|tok| tok.last && tok.ends_in(&["법", "순서", "때는", "때", "과정"]));
        // "쓺"과 "엶"의 받침은 "ㄻ"이다.
        let noted = named || last.is_some_and(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 10);
        if new.item && new.last && noted && !manual && old.core != new.core && !past && !planned && self.orders(at) {
            return Some("맺음말");
        }
        // "내가 물어볼게"와 "물어봐"는 하는 사람이 다르다.
        if old.promises() && !new.promises() && !named && new.closes() && new.level().is_some() && !new.ends_in(&["다"])
        {
            return Some("누가");
        }
        // "보내 줘"와 "보내 줄게"도 그렇다.
        if new.promises() && old.requests() {
            return Some("누가");
        }
        // "잘 지낸대"를 "잘 지냄"으로, "포함이래"를 "포함"으로, "읽히래"를 "읽히라고 함"으로
        let noun =
            ["이래", "이래요", "래", "래요"].iter().any(|tail| old.core.strip_suffix(tail) == Some(new.core.as_str()));
        let quoted = new.ends_in(&["라고", "다고", "자고"]);
        let told = self.is_list() && (named && old.ends_in(&["대", "대요"]) || noun) || quoted;
        if old.relays() != new.relays() && (old.closes() || new.closes()) && !told {
            return Some("옮긴 말");
        }
        let arrives = self.is_list() && old.starts_in(&["도착하면", "끝나면"]);
        let advises =
            arrives || self.old.get(at + 1).is_some_and(|tok| is_becoming(tok) || tok.starts_in(&["좋", "끝"]));
        let lost = old.supposes() && !new.supposes() && !advises && !(announces(old) && self.in_head(at));
        if lost || new.supposes() && !old.supposes() && self.banned.is_none() {
            return Some("조건");
        }
        None
    }

    /// 시킨 일인지 여부. "보내 드리고 … 챙겨 줘"의 "보내 드리고"도 그렇다.
    pub fn orders(&self, at: usize) -> bool {
        #[rustfmt::skip]
        const PLAIN: [&str; 24] = [
            "어", "아", "해", "워", "려", "와", "가", "줘", "꺼", "겨", "여", "켜", "내", "둬", "써", "춰", "쳐", "져",
            "꿔", "러", "타", "사", "봐", "놔",
        ];
        #[rustfmt::skip]
        const STATES: [&str; 36] = [
            "있", "없", "같", "좋", "많", "돼", "필요", "아니", "싫", "어려", "쉬워", "편해", "조용", "깨끗", "따뜻", "시원", "친절", "괜찮", "예뻐", "귀여", "멀어", "가까", "비싸", "커", "작", "넓", "좁", "무거", "가벼", "어두", "밝", "높", "낮", "추워", "더워", "매워",
        ];
        let old = self.old;
        let own = |i: usize| old[i].requests() || old[i].closes();
        let Some(end) = (at..old.len()).find(|&i| own(i)) else { return false };
        // 그 사이에 다른 서술어로 맺은 말이 있으면 다른 일이다.
        let linked = old[at..end]
            .iter()
            .all(|tok| !tok.is_verb() || tok.ends_in(&["고", "고요", "서", "다가", "면"]) || tok.josa().is_empty());
        let last = &old[end];
        // "햇빛이 잘 들어", "민재는 다 먹어"는 형편을 말한 것이다. "물이 끓는 동안"은 때를 말한 것이다.
        let states = |end: usize| {
            // "소변줄은 아직 가지고 계시고"의 "가지고"에서는 나뉘지 않는다.
            let parts = |i: &usize| {
                let goes_on = old[i + 1].starts_in(&["계", "있"]);
                old[*i].closes() || old[*i].is_verb() && old[*i].ends_in(&["고", "고요"]) && !goes_on
            };
            let from = (0..end).rev().find(parts);
            (from.map_or(0, |at| at + 1)..end).filter(|&i| !self.in_head(i)).any(|i| {
                !old[i].is_verb() && matches!(old[i].josa(), "이" | "가" | "은" | "는") && !old[i + 1].ends_in(&["는"])
            })
        };
        if at < end && states(at) {
            return false;
        }
        linked
            && !last.past()
            && (last.requests()
                || !states(end)
                    && matches!(last.josa(), "" | "와" | "가")
                    && last.ends_in(&PLAIN)
                    && !last.starts_in(&STATES))
    }

    /// "-고"로 이은 말이 걸리는 마지막 서술어. 정하거나 시킨 것이면 `None`.
    fn ended(&self, at: usize) -> Option<usize> {
        if !self.old[at].ends_in(&["고"]) || !self.old[at].is_verb() {
            return None;
        }
        let end = sentence(self.old, at).end - 1;
        let planned = end > 0 && self.old[end - 1].ends_in(&["기로"]) || is_thing(&self.old[end]);
        (end > at && !planned).then_some(end)
    }

    /// 문장이 나뉘는 자리가 옮겨 가지 않았는지 본다. "보냈거든요 어제. 확인해"와 "보냈거든요. 어제 확인해"
    fn parted(&self, found: &mut Found) {
        for pair in self.pairs.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let ends = |toks: &[Tok], range: Range<usize>| toks[range].iter().any(Tok::stops);
            let split = ends(self.new, a.new.end - 1..b.new.start) && !ends(self.old, a.old.end - 1..b.old.start);
            if !split || self.new[b.new.start].item || self.is_list() {
                continue;
            }
            // "먹었어 아까. 전화할게."의 "아까"는 앞의 문장에 든다.
            let late = self.old[b.old.end - 1].stops() && !self.new[b.new.end - 1].stops();
            let soon = |toks: &[Tok], from: usize| toks[from..].iter().take(2).any(Tok::stops);
            let late = late || soon(self.old, b.old.start) && !soon(self.new, b.new.start);
            let (end, now) = (&self.old[a.old.end - 1], &self.new[a.new.end - 1]);
            let bare = !end.is_verb() && end.value.is_none() && !end.core.is_ascii();
            let held = matches!(
                end.josa(),
                "을" | "를" | "이" | "가" | "에" | "에서" | "의" | "한테" | "으로" | "로" | "와" | "과"
            );
            if late || bare && !now.last && held {
                found.add(At::New(a.new.end - 1), Fault::Moved);
                found.add(At::New(b.new.start), Fault::Moved);
                if found.enough() {
                    return;
                }
            }
        }
    }

    /// 목록이면 항목을 나눈 자리와, 여러 항목에 걸리는 말을 본다.
    fn listed(&self) -> Result<(), Fault> {
        if !self.is_list() {
            return Ok(());
        }

        // 말머리도 없이 한 줄에 표시만 붙인 것
        if self.items.len() == 1 && !self.new.iter().any(|tok| !tok.item) {
            return Err(Fault::Layout);
        }
        let kinds = self.old.iter().filter_map(|tok| match &tok.value {
            Some(Value::Number { value, unit }) if unit == "가지" && *value > 1000 => Some(value / 1000),
            _ => None,
        });
        if let [count] = kinds.collect::<Vec<_>>()[..]
            && count > self.items.len() as i64
        {
            return Err(Fault::Count);
        }
        // 묻는 말 하나만 항목이 된 것
        let asks = |line: &usize| self.new.iter().any(|tok| tok.line == *line && tok.mark == Some('?'));
        let asked = self.items.iter().filter(|line| asks(line)).count();
        if asked > 0 && asked < self.items.len() {
            return Err(Fault::Layout);
        }
        self.told()?;
        // "3시까지:" 아래에 "4시에 회의하기"를 적은 것
        let first = self.items[0];
        let timed = |tok: &&Tok| matches!(tok.value, Some(Value::Time { .. }));
        let due = self.new.iter().rfind(|tok| tok.line < first).filter(|tok| timed(tok) && tok.ends_in(&["까지"]));
        if let Some(due) = due
            && let Some(other) = self.new.iter().filter(|tok| tok.item).find(timed)
        {
            return Err(Fault::Meaning("때", due.raw.clone(), other.raw.clone()));
        }
        // "don't share passwords, reuse old ones, or write them down"의 부정은 "or"로 이은 일에도 걸린다.
        let denied = self.old.iter().position(|tok| tok.core.is_ascii() && tok.denies());
        if let Some(from) = denied
            && self.old[from..sentence(self.old, from).end].iter().any(|tok| tok.is(&["or"]))
            && self.new.iter().filter(|tok| tok.item && tok.denies()).count() < self.items.len()
        {
            return Err(Fault::Negation(self.old[from].raw.clone()));
        }
        // "빵 중에 하나만", "감 중에 두 개 골라 줘"는 앞에서 늘어놓은 것 모두에서 고르는 말이다.
        let picks =
            (1..self.old.len()).find(|&i| self.old[i].is(&["중에", "중에서", "중"]) && !is_thing(&self.old[i - 1]));
        if let Some(at) = picks {
            let from = sentence(self.old, at).start;
            let lines =
                (from..at).filter_map(|i| self.to_new[i]).filter(|&j| self.new[j].item).map(|j| self.new[j].line);
            let lines: Vec<usize> = lines.collect();
            if lines.iter().any(|line| *line != lines[0]) {
                return Err(Fault::Layout);
            }
        }
        let mut spans: Vec<(Vec<&Tok>, Range<usize>)> = Vec::new();
        for &line in &self.items {
            let said = self.pairs.iter().filter(|pair| self.new[pair.new.start].line == line);
            let said: Vec<usize> = said.flat_map(|pair| pair.old.clone()).collect();
            // 말한 것이 하나도 없는 항목은 앞에서 걸렸거나 뜻이 없다.
            let (Some(&from), Some(&to)) = (said.iter().min(), said.iter().max()) else { return Err(Fault::Layout) };
            spans.push((self.new.iter().filter(|tok| tok.line == line).collect(), from..to + 1));
        }
        if let Some(banned) = &self.banned {
            let refuses = |tok: &&Tok| {
                tok.denies() || tok.starts_in(&["취소", "금지", "보류", "미루", "미룸", "빼", "뺌", "그만"])
            };
            if spans.iter().any(|(toks, range)| banned.contains(&range.start) && !toks.iter().any(refuses)) {
                return Err(Fault::Negation(self.old[banned.end - 1].raw.clone()));
            }
        }
        // "수요일에 치과 가고 머리 자르고 금요일에 여권 찾고"에서 머리를 언제 자르는지는 말하지 않았다.
        let half = |tok: &Tok| tok.starts_in(&["오전", "오후", "아침", "점심", "저녁", "밤"]);
        let day = |toks: &[&Tok]| {
            toks.iter()
                .find(|tok| !half(tok) && matches!(tok.value, Some(Value::Day(_))) && tok.josa() == "에")
                .map(|tok| tok.stem().to_owned())
        };
        for three in spans.windows(3) {
            let [(a, x), (b, _), (c, z)] = three else { continue };
            let apart = day(a).is_some() && day(b).is_none() && day(c).is_some() && day(a) != day(c);
            let timed = b.iter().any(|tok| matches!(tok.value, Some(Value::Day(_) | Value::Time { .. })));
            if apart && !timed && sentence(self.old, x.start) == sentence(self.old, z.start) {
                return Err(Fault::Meaning("때", a[0].raw.clone(), b[0].raw.clone()));
            }
        }
        self.decided(&spans)?;
        self.forbidden(&spans)?;
        spans.windows(2).try_for_each(|pair| self.divided(&pair[0], &pair[1]))
    }

    /// 머리글과 항목에서 누가 하는 일인지가 달라지지 않았는지 본다.
    fn told(&self) -> Result<(), Fault> {
        // "팀장님이 할 일은 초안 쓰고 번역 맡기래요"는 팀장님의 할 일이 아니다.
        let relays = |(i, tok): (usize, &Tok)| {
            let quoted = tok.ends_in(&["라고", "다고"]) && self.old.get(i + 1).is_some_and(is_doing);
            tok.relays() || quoted
        };
        let relayed = self.old.iter().enumerate().any(relays);
        let first = self.items[0];
        let head = self
            .new
            .iter()
            .find(|tok| tok.line < first && !tok.item && is_person(tok) && matches!(tok.josa(), "이" | "가" | "께서"));
        // "의사 선생님이 그러시는데:"는 옮긴 말임을 머리글에 적은 것이다.
        let quotes = |tok: &Tok| tok.starts_in(&["그러", "말씀", "말한", "얘기한", "하신"]);
        let quoted = self.new.iter().any(|tok| tok.line < first && quotes(tok));
        if let Some(person) = head.filter(|_| relayed && !quoted) {
            return Err(Fault::Meaning("옮긴 말", person.raw.clone(), self.new[self.new.len() - 1].raw.clone()));
        }
        // "할머니 내일 챙기실 거는 신분증이랑 약봉투예요."처럼 부르며 한 말에 높임이 하나도 남지 않은 것
        let called = &self.old[0];
        let dated = self.old.get(1).is_some_and(|tok| {
            matches!(tok.value, Some(Value::Day(_)))
                || tok.is(&["오늘", "이번", "이번에", "내일", "지금", "혹시", "저", "제가", "저희"])
        });
        let calls = called.josa().is_empty() && (called.mark == Some(',') || dated) && is_title(&called.core);
        let polite = |toks: &[Tok]| toks.iter().any(|tok| tok.level() == Some(true));
        if calls && polite(self.old) && !polite(self.new) {
            return Err(Fault::Meaning("높임", called.raw.clone(), self.new[self.new.len() - 1].raw.clone()));
        }
        // "민수: 장소 예약, 지은이는 다과 주문"
        for &line in &self.items {
            let mut people = self.new.iter().filter(|tok| tok.line == line && is_person(tok));
            if let (Some(label), Some(other)) = (people.next(), people.next())
                && label.mark == Some(':')
            {
                return Err(Fault::Meaning("사람", label.raw.clone(), other.raw.clone()));
            }
        }
        // 푸념이나 이야기를 목록으로 만든 것. "어제 진짜 재밌었어: / - 바다 감"
        let ends = self.new.iter().rfind(|tok| tok.line < first);
        let story =
            ends.is_some_and(|tok| tok.past() && tok.ends_in(&["어", "다", "어요", "습니다"]) && !announces(tok));
        let told = self.old.last().is_some_and(Tok::past);
        if story && told && self.old.iter().any(|tok| tok.ends_in(&["고"]) && tok.is_verb()) {
            return Err(Fault::Layout);
        }
        Ok(())
    }

    /// 거둔 것이 항목으로 남지 않았는지 본다. "화요일에 발표하고 아 화요일은 쉬는 날이네 수요일에 발표하고"의 두 발표
    fn decided(&self, spans: &[(Vec<&Tok>, Range<usize>)]) -> Result<(), Fault> {
        const TURNS: [&str; 6] = ["아", "앗", "아니", "아니다", "아냐", "잠깐만"];
        let rest =
            |toks: &[&Tok]| toks.iter().filter(|tok| tok.value.is_none()).map(|&tok| tok.clone()).collect::<Vec<_>>();
        for (i, (toks, range)) in spans.iter().enumerate() {
            for (others, then) in &spans[i + 1..] {
                let (a, b) = (rest(toks), rest(others));
                let twice = !a.is_empty() && a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| same(a, b));
                let valued = a.len() < toks.len() && b.len() < others.len();
                let turned =
                    (range.end..then.start.max(range.end)).any(|i| self.old[i].is(&TURNS) && self.to_new[i].is_none());
                // "민채한테 마감 맡기고 … 마감은 내가 할게"
                let dropped = (range.end..then.start.max(range.end))
                    .any(|i| self.old[i].is(&["근데", "그런데", "아"]) && self.to_new[i].is_none());
                let topic = |tok: &&&Tok| tok.value.is_none() && matches!(tok.josa(), "은" | "는");
                let again = others.iter().filter(topic).any(|new| {
                    toks.iter().any(|old| old.josa().is_empty() && !old.is_verb() && old.stem() == new.stem())
                });
                if twice && valued && turned || again && dropped {
                    return Err(Fault::Mind);
                }
            }
        }
        Ok(())
    }

    /// "don't forget the vet"처럼 부정이 아니라 잊지 말라는 말인지 여부.
    fn forgets(&self, tok: &Tok) -> bool {
        let at = |toks: &[Tok]| toks.windows(2).any(|pair| std::ptr::eq(&pair[0], tok) && pair[1].is(&["forget"]));
        at(self.old) || at(self.new)
    }

    /// 이어서 늘어놓은 일의 마지막에만 금지나 취소가 있으면, 앞의 일에도 걸리는지 알 수 없다. "물 마시고 화장하고 렌즈 끼지 마세요"
    fn forbidden(&self, spans: &[(Vec<&Tok>, Range<usize>)]) -> Result<(), Fault> {
        let refuses = |tok: &Tok| {
            tok.denies() && !self.forgets(tok)
                || tok.starts_in(&["취소", "금지", "보류", "미뤘", "미뤄", "삼가", "피하", "allowed", "없"])
                    && !tok.starts_in(&["없애"])
        };
        // "회의실 예약 취소하기"는 할 일이고, "여는 거 전부 취소됐어요"는 앞의 일까지 그만둔 것이다.
        let undoes = |toks: &[Tok], i: usize| {
            let all = |tok: &Tok| is_thing(tok) || tok.is(&["다", "모두", "전부"]);
            refuses(&toks[i]) && (!toks[i].starts_in(&["취소", "보류", "미뤘", "미뤄"]) || i > 0 && all(&toks[i - 1]))
        };
        let mut at = 0;
        while at < spans.len() {
            let within = sentence(self.old, spans[at].1.start);
            let run = spans[at..].iter().take_while(|(_, range)| within.contains(&range.start)).count().max(1);
            let run = &spans[at..at + run];
            at += run.len();
            let Some(((_, last), others)) = run.split_last().filter(|(_, others)| !others.is_empty()) else { continue };
            // "인쇄는 안 하기로"처럼 무엇을 안 하는지 따로 말했으면 앞의 일에는 걸리지 않는다.
            let end = &self.old[last.start..within.end.max(last.start + 1)];
            let own = end.iter().enumerate().any(|(i, tok)| {
                // "음료 마시는 거 금지"의 "마시는"은 무엇을 말한 것이 아니다.
                let modifies = end.get(i + 1).is_some_and(is_thing);
                let topic = matches!(tok.josa(), "이" | "가" | "은" | "는" | "도" | "에는" | "에서는");
                !is_thing(tok) && !tok.is_verb() && !modifies && topic
                    || tok.is(&["is", "will", "has", "does", "i", "we", "you", "it", "they"])
            });
            // 조건 안의 부정은 그 조건에만 걸린다. "손님이 안 오면"
            let supposed = |i: usize| end[i..].iter().take(3).any(Tok::supposes);
            let denied = (0..end.len()).any(|i| undoes(end, i) && !supposed(i));
            let others = others.iter().any(|(toks, _)| toks.iter().any(|tok| refuses(tok)));
            let chained = run[0].1.end <= self.old.len()
                && (self.old[run[0].1.end - 1].ends_in(&["고"]) || self.old[run[0].1.end - 1].core.is_ascii());
            let spread = run.iter().all(|(toks, _)| toks.iter().any(|tok| refuses(tok)));
            if denied && !own && !others && chained && !spread {
                return Err(Fault::Negation(end[end.len() - 1].raw.clone()));
            }
        }
        Ok(())
    }

    fn divided(&self, here: &(Vec<&Tok>, Range<usize>), next: &(Vec<&Tok>, Range<usize>)) -> Result<(), Fault> {
        let ((toks, range), (after, then)) = (here, next);
        // "확인하는 거 그리고"의 "거"는 앞의 항목에 든다.
        let skipped = (range.end..then.start)
            .take_while(|&i| self.to_new[i].is_none() && (is_thing(&self.old[i]) || self.old[i].is_verb()));
        let range = range.start..skipped.last().map_or(range.end, |i| i + 1);
        let end = &self.old[range.end - 1];
        if range.end > then.start {
            return Ok(());
        }
        // "보고서를 | 쓰기", "침낭 | 두 개"
        #[rustfmt::skip]
        const HELD: [&str; 14] = ["을", "를", "에서", "에게", "한테", "의", "에", "까지", "부터", "으로", "로", "은", "는", "보다"];
        // "4분 더 끓인 다음에"의 "끓인"
        let after_that =
            self.old.get(range.end).is_some_and(|tok| tok.is(&["다음에", "다음", "뒤에", "뒤", "후에", "후"]));
        // "평일은 9시까지 | 주말은"
        let topic = matches!(self.old[then.start].josa(), "은" | "는");
        let hours = end.ends_in(&["까지"]) && topic;
        let open = !after_that
            && !hours
            && !end.is_verb()
            && !end.ends_in(&["고", "고요"])
            && end.mark.is_none()
            && !end.closes();
        #[rustfmt::skip]
        const COUNTED: [&str; 34] = [
            "개", "병", "장", "명", "권", "마리", "봉지", "박스", "팩", "통", "잔", "단", "모", "포기", "대", "판", "상자", "자루", "켤레", "벌", "송이", "알", "줄", "kg", "g", "ml", "l", "근", "묶음",
            "캔", "컵", "숟갈", "킬로", "그램",
        ];
        let counted =
            matches!(&self.old[then.start].value, Some(Value::Number { unit, .. }) if COUNTED.contains(&unit.as_str()));
        let bare = end.value.is_none() && end.josa().is_empty() && then.start == range.end;
        // "길이 막힘 엘리베이터가 | 고장 남"처럼 앞에서 말이 끊겼는데 그 뒤에서 나눈 것
        let from = range.end.saturating_sub(5).max(range.start);
        let late = (from..range.end - 1).any(|i| {
            let tok = &self.old[i];
            tok.mark.is_some() || tok.last || tok.is_verb() && tok.ends_in(&["고", "고요"])
        });

        if open && late && bare_end(&self.old[range.end..then.start]) {
            return Err(Fault::Layout);
        }
        if open && (HELD.contains(&end.josa()) || counted && bare && !end.core.is_ascii()) {
            return Err(Fault::Layout);
        }
        // 앞의 사람, 조건, 기한은 이어서 말한 뒤의 일에도 걸린다.
        let together = sentence(self.old, range.start) == sentence(self.old, then.start);
        if !together || !(end.ends_in(&["고"]) || end.core.is_ascii()) {
            return Ok(());
        }
        let due = |tok: &Tok| tok.ends_in(&["까지"]) && matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }));
        let shared: [(&'static str, Holds); 3] = [
            ("사람", &|tok| is_person(tok) || tok.is(&["will"])),
            ("조건", &|tok| tok.supposes() && !tok.is(&["나면"]) && self.banned.is_none()),
            ("기한", &due),
        ];
        for (what, holds) in shared {
            // 다음 일에 제 임자가 있으면 앞의 사람이 걸리지 않는다. "선생님이 친절하고 반이 작고"
            let own = |tok: &&Tok| {
                matches!(tok.josa(), "이" | "가" | "은" | "는") && !tok.is_verb()
                    || tok.is(&["will", "is", "has", "needs", "should"])
            };
            let reasoned = after.iter().any(|tok| tok.ends_in(&["니까", "어서", "아서"]));
            let next_step = (range.end..then.start).any(|i| is_order(&self.old[i]));
            let timed = reasoned || next_step || matches!(after[0].value, Some(Value::Day(_) | Value::Time { .. }));
            let apart = after.iter().any(own) && (what != "조건" || !self.old[then.start].is_verb())
                || what == "조건" && timed
                || what == "기한"
                    && (!toks.iter().any(|tok| tok.is_verb())
                        || after.iter().any(|tok| matches!(tok.value, Some(Value::Day(_) | Value::Time { .. }))));
            if toks.iter().any(|tok| holds(tok)) && !apart && !after.iter().any(|tok| holds(tok)) {
                return Err(Fault::Meaning(what, end.raw.clone(), after[0].raw.clone()));
            }
        }
        Ok(())
    }
}

/// 목록이 아닌 글에서 맺음말의 높임이 달라지거나, 부탁이 메모가 된 것. "얼마예요?"와 "얼마야?", "우산 챙겨"와 "우산 챙기기"
fn manner(old: &Tok, new: &Tok) -> Option<&'static str> {
    if !old.closes() || !new.closes() || new.mark == Some(':') {
        return None;
    }
    // "중국어예요"와 "중국어"
    let rest = old.core.strip_prefix(new.core.as_str()).unwrap_or_default();
    if ["이", "예", "입", "에요"].iter().any(|head| rest.starts_with(head)) {
        return None;
    }
    if let (Some(a), Some(b)) = (old.level(), new.level())
        && a != b
    {
        return Some("높임");
    }
    let last = |tok: &Tok| tok.core.chars().last().filter(|c| is_hangul(*c)).map(|c| (c as u32 - 0xac00) % 28);
    let noted = |tok: &Tok| tok.ends_in(&["기"]) || last(tok) == Some(16);
    // "8시 30분에 출발하는"
    let hangs = |tok: &Tok| tok.ends_in(&["하는", "되는", "있는", "없는"]);
    (noted(new) && !noted(old) && old.value.is_none() || hangs(new) && !hangs(old)).then_some("맺음말")
}

/// 여러 항목에 걸리는 말인지 보는 함수.
type Holds<'a> = &'a dyn Fn(&Tok) -> bool;

/// 항목 사이에 말을 끊거나 늘어놓는 말이 없는지 여부.
fn bare_end(between: &[Tok]) -> bool {
    between.iter().all(|tok| tok.mark.is_none() && !tok.is(&["and", "or", "그리고", "then", "또"]))
}

/// 부호 없이 이어 적은 영어에서 끝의 말이 묻는 말인지 여부.
fn english_question(words: &[Tok]) -> bool {
    let asks = |pair: &[Tok]| {
        pair[0].is(&["can", "could", "would", "will", "do", "did", "are", "is", "should", "have"])
            && pair[1].is(&["you", "we", "i", "it", "they", "someone", "anyone"])
    };
    words.windows(2).any(asks) || words.iter().any(|tok| tok.is(&["what", "when", "where", "how", "who", "why"]))
}

/// 조사의 구실이 그대로인지 여부. "까지"가 "에"로 바뀌거나 "가"가 "를"로 바뀌면 뜻이 다르다.
fn role_kept(old: &Tok, new: &Tok) -> bool {
    let bare = |tok: &Tok| tok.value.is_none() && tok.is_verb();
    // "회색으로"를 "회색으에서"로 잘못 적은 것
    if new.stem().ends_with('으') && !old.stem().ends_with('으') && !new.is_verb() {
        return false;
    }
    // "계란 한 판만 사 와"의 "만"
    // "전원부터 켜고"는 차례를 말한 것이어서 단계로 적으면 "부터"가 빠져도 된다.
    if new.item && old.value.is_none() && old.josa() == "부터" {
        return true;
    }

    // "재무관리까지 네 개"
    let closing = new.item && old.value.is_none() && old.josa() == "까지" && new.josa().is_empty();
    if closing {
        return true;
    }

    if old.value.is_none() && old.stem() != new.stem() || bare(old) || bare(new) {
        return true;
    }
    let role = |tok: &Tok| match same_josa(tok.josa()) {
        "가" | "께서" => 1,
        "를" => 2,
        "에게" | "한테" | "께" | "에게는" | "한테는" => 3,
        "까지" | "까지는" | "까지도" => 4,
        "부터" | "에서부터" | "부터는" => 5,
        "에게서" | "한테서" => 6,
        "보다" => 7,
        "만" | "에만" | "밖에" | "까지만" => 8,
        "에서" | "에서는" | "에서도" => 9,
        "로" | "로는" | "로도" => 10,
        "에" | "에는" | "에도" => 11,
        _ => 0,
    };
    // 이름표로 적으면 "가", "를", "에", "로"는 빠져도 된다. "까지", "한테", "만"은 빠지면 뜻이 달라진다.
    let strong = |role: u8| (3..=8).contains(&role);
    let (a, b) = (role(old), role(new));
    a == b || (a == 0 || b == 0) && !strong(a) && !strong(b)
}
