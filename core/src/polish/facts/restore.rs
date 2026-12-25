//! 답의 한 줄이나 한 문장이 걸렸을 때, 그것만 말한 글로 되돌린다.
//!
//! 나누는 자리는 모델에게서 받고, 글은 확인된 것만 모델의 것을 쓴다. 답의 토막(항목은 한 줄, 그 밖에는 한 문장)을 말한 글의 이어진
//! 토막에 차례대로 맞추고, 걸린 토막을 말한 그대로 바꾼다. 말한 글을 빈틈없이 나누므로 빠지는 말이 없다. 바꾼 답은 처음부터 다시 본다.

use std::ops::Range;

use super::{
    align::{At, View, faults, view},
    spare::{is_doing, is_filler, is_person, is_thing, light, names_nth},
    tok::{self, Tok, read},
};
use crate::{
    refine::words::{is_hangul, split_josa},
    rewrite::facts::Value,
};

/// 답의 토막. 항목은 한 줄, 그 밖에는 한 문장이다.
struct Piece {
    /// 몇 번째 줄에 있는지. 답에 있던 빈 줄도 센다.
    line: usize,
    /// 줄 앞의 표시. "- "
    mark: String,
    text: String,
    kind: Kind,
    /// 말한 글로 되돌렸는지 여부.
    done: bool,
}

/// 토막의 낱말이 답에서 차지하는 자리.
struct Unit {
    toks: Range<usize>,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// 목록의 머리글.
    Head,
    Item,
    Sentence,
}

/// 걸린 토막을 말한 글로 되돌린 답. 나눈 자리가 틀렸거나 되돌릴 것이 전부이면 `None`이다.
///
/// 모두 답 `answer`와 견준 것이다. `asked`는 끝에서 한 부탁을 머리글로 옮긴 글이고, `kept`는 마음을 바꾼 말에서 마지막에 정한 것만 남긴
/// 글들이다. 답이 그 가운데 하나를 따랐으면 그 글로 견준다. `lines`는 걸린 것이 없어도 되돌릴 줄이다.
pub fn restore(whole: &View, asked: Option<&View>, kept: &[View], answer: &str, lines: &[usize]) -> Option<String> {
    let mut pieces = pieces(answer);
    // 토막이 하나뿐이면 되돌린 답은 말한 글과 같다.
    if pieces.len() < 2 {
        return None;
    }
    let new = whole.new;
    let units = units(&pieces, new)?;
    // 항목이 하나뿐인 목록은 나눈 것이 아니다.
    if units.iter().filter(|unit| unit.kind == Kind::Item).count() == 1 {
        return None;
    }
    // 부탁을 머리글로 옮긴 것은 이름만 늘어놓았을 때만 말이 된다.
    let named = |unit: &Unit| unit.kind != Kind::Item || !new[unit.toks.end - 1].is_verb();
    let asked = asked.filter(|_| units.iter().all(named));
    let mut forced: Vec<bool> = pieces.iter().map(|piece| lines.contains(&piece.line)).collect();
    // 걸린 토막이 가장 적은 글.
    let mut best: Option<(usize, &[Tok])> = None;
    let turned = kept.iter().map(|kept| (kept, changed(whole.old, kept.old)));
    for (view, changed) in [(whole, None)].into_iter().chain(asked.map(|asked| (asked, None))).chain(turned) {
        let Some((spans, bad)) = broken(view, &units, &forced) else { continue };
        let count = bad.iter().filter(|bad| **bad).count();
        if best.is_some_and(|(least, _)| least <= count) {
            continue;
        }
        // 거둔 말을 뺀 자리에 걸친 토막은 이 글로 되돌릴 수 없다.
        if !(0..units.len()).any(|i| bad[i] && meets(&spans[i], &changed)) {
            best = Some((count, view.old));
        }
    }
    let (_, base) = best?;
    for _ in 0..4 {
        let text = text(&pieces);
        let new = read(&text);
        let units = self::units(&pieces, &new)?;
        let view = view(base, &new);
        let (spans, bad) = broken(&view, &units, &forced)?;
        forced = Vec::new();
        if !bad.contains(&true) {
            // 거둔 말을 뺀 글로 되돌리면 "핫픽스 오늘."처럼 하는 일이 없는 문장이 남을 수 있다.
            let turned = !std::ptr::eq(base, whole.old);
            let stub = |piece: &Piece| {
                let ends = |tok: &Tok| tok.is_verb() || tok.is_surely_verb() || tok.level().is_some() || tok.requests();
                piece.done && piece.kind == Kind::Sentence && !read(&piece.text).last().is_some_and(ends)
            };
            if turned && pieces.iter().any(stub) {
                return None;
            }
            // 모두 되돌렸으면 말한 글과 다르지 않다. 목록은 나눈 것만으로도 쓸모가 있다.
            let listed = units.iter().any(|unit| unit.kind == Kind::Item);
            return (listed || pieces.iter().any(|piece| !piece.done)).then_some(text);
        }
        if pieces.iter().zip(&bad).any(|(piece, bad)| *bad && piece.done) {
            return None;
        }
        write(&view, &mut pieces, &units, &spans, &bad)?;
    }
    None
}

/// 답을 나눈 토막.
fn pieces(answer: &str) -> Vec<Piece> {
    let new = read(answer);
    let first = new.iter().find(|tok| tok.item).map(|tok| tok.line);
    let head = first.and_then(|first| new.iter().map(|tok| tok.line).filter(|line| *line < first).max());
    let marks: Vec<&str> = answer
        .lines()
        .map(|line| &line[..line.len() - tok::item(line).map_or_else(|| line.trim_start().len(), str::len)])
        .collect();
    let mut out: Vec<Piece> = Vec::new();
    let mut from = 0;
    for (at, tok) in new.iter().enumerate() {
        if !tok.last && (tok.item || !tok.stops()) {
            continue;
        }
        let kind = match () {
            () if tok.item => Kind::Item,
            () if Some(tok.line) == head && tok.mark == Some(':') => Kind::Head,
            () => Kind::Sentence,
        };
        let starts = out.last().is_none_or(|before| before.line != tok.line);
        let mark = if starts { marks[tok.line].to_owned() } else { String::new() };
        out.push(Piece { line: tok.line, mark, text: raw(&new[from..=at]), kind, done: false });
        from = at + 1;
    }
    out
}

fn text(pieces: &[Piece]) -> String {
    let mut out = String::new();
    let mut line = 0;
    for (at, piece) in pieces.iter().enumerate() {
        if at > 0 && piece.line == line {
            out.push(' ');
        }
        while line < piece.line {
            out.push('\n');
            line += 1;
        }
        out.push_str(&piece.mark);
        out.push_str(&piece.text);
    }
    out
}

/// 토막마다 답의 낱말 `new`에서 차지하는 자리.
fn units(pieces: &[Piece], new: &[Tok]) -> Option<Vec<Unit>> {
    let mut from = 0;
    let units = pieces.iter().map(|piece| {
        let mut left = piece.text.split_whitespace().count();
        let mut to = from;
        while left > 0 {
            left = left.checked_sub(new.get(to)?.raw.split_whitespace().count())?;
            to += 1;
        }
        let unit = Unit { toks: from..to, kind: piece.kind };
        from = to;
        Some(unit)
    });
    units.collect()
}

fn meets(a: &Range<usize>, b: &Option<Range<usize>>) -> bool {
    b.as_ref().is_some_and(|b| a.start < b.end.max(b.start + 1) && b.start < a.end)
}

/// `base`에서 `old`와 달라진 자리.
fn changed(old: &[Tok], base: &[Tok]) -> Option<Range<usize>> {
    let same = |(a, b): &(&Tok, &Tok)| a.raw == b.raw && a.core == b.core;
    let head = old.iter().zip(base).take_while(same).count();
    if head == old.len() && head == base.len() {
        return None;
    }
    let tail = old[head..].iter().rev().zip(base[head..].iter().rev()).take_while(same).count();
    Some(head..base.len() - tail)
}

/// 토막마다 말한 글의 자리와, 걸렸는지 여부. 되돌려도 풀리지 않는 것이 있으면 `None`이다.
fn broken(view: &View, units: &[Unit], forced: &[bool]) -> Option<(Vec<Range<usize>>, Vec<bool>)> {
    let mut faults = faults(view);
    // 걸린 토막을 되돌리면 풀릴 수 있으므로, 다른 것이 모두 풀린 뒤에 본다.
    if faults.iter().any(|(at, _)| *at != At::Whole) {
        faults.retain(|(at, _)| *at != At::Whole);
    }
    let lost = |range: Range<usize>| faults.iter().any(|(at, _)| matches!(at, At::Old(i) if range.contains(i)));
    let mut bad = vec![false; units.len()];
    bad.iter_mut().zip(forced).for_each(|(bad, forced)| *bad = *forced);
    if faults.is_empty() && !bad.contains(&true) {
        return Some((vec![0..0; units.len()], bad));
    }
    // 토막마다 맞춘 낱말의 처음과 끝.
    let mut ends: Vec<Option<(usize, usize)>> = vec![None; units.len()];
    for (at, unit) in units.iter().enumerate() {
        let said = (0..view.old.len()).filter(|&i| view.to_new[i].is_some_and(|j| unit.toks.contains(&j)));
        ends[at] = said.fold(None, |ends, i| Some((ends.map_or(i, |(first, _)| first), i)));
    }
    let mut spans = Vec::new();
    let mut from = 0;
    for at in 0..units.len() {
        let next = ends[at + 1..].iter().flatten().next();
        let to = match (ends[at], next) {
            (_, None) => view.old.len(),
            // 빠져도 되는 말만 있으면 어디에서 나누어도 같다.
            (Some((_, last)), Some(&(first, _))) => {
                boundary(view, last, first).or_else(|| (!lost(last + 1..first)).then_some(first))?
            }
            // 말한 것이 없는 머리글은 첫 항목까지의 말을 갖는다.
            (None, Some(&(first, _))) => first,
        };
        spans.push(from..to);
        from = to;
    }
    for (at, _) in &faults {
        let unit = match *at {
            At::Old(i) => spans.iter().position(|span| span.contains(&i)),
            At::New(j) => units.iter().position(|unit| unit.toks.contains(&j)),
            At::Whole => None,
        }?;
        // 되돌릴 말이 없는 토막은 지어낸 것이다.
        if spans[unit].is_empty() {
            return None;
        }
        bad[unit] = true;
    }
    // "현관 전등하고 안방 문손잡이예요"의 "안방"과 "문손잡이"를 다른 항목으로 나눈 것. 다른 곳은 "하고"나 "랑"으로 끊어 말했다.
    let item = |at: usize| units[at].kind == Kind::Item && units[at + 1].kind == Kind::Item;
    let cut = |at: usize| cuts(view.old, spans[at + 1].start);
    // 말한 것이 없는 마지막 항목의 자리는 글의 끝이라 나눌 곳이 없다.
    let within = |at: usize| (1..view.old.len()).contains(&spans[at + 1].start);
    let pairs: Vec<usize> = (0..units.len().saturating_sub(1)).filter(|&at| item(at) && within(at)).collect();
    if pairs.iter().any(|&at| cut(at) > 1) && pairs.iter().any(|&at| bad[at] && bad[at + 1] && cut(at) == 0) {
        return None;
    }
    Some((spans, bad))
}

/// 앞 토막의 마지막 말 `last`와 뒤 토막의 첫 말 `first` 사이에서 나눌 자리.
fn boundary(view: &View, last: usize, first: usize) -> Option<usize> {
    let old = view.old;
    let score = |at: usize| cuts(old, at);
    let top = (last + 1..=first).map(score).max()?;
    // 맺은 문장이 사이에 있으면 앞의 일에 덧붙인 말이다. "고구마는 아주 잘됐어 세 상자나 캤어 배추는"
    let led = (last + 1..first).find(|&at| leads(&old[at]) && score(at) == top);
    let at = led.or_else(|| (last + 1..=first).rev().find(|&at| score(at) == top))?;
    (top > 0 || last + 1 == first).then_some(at)
}

/// 말한 글이 `at`의 앞에서 얼마나 분명하게 끊기는지. 0이면 이어서 말한 것이다.
fn cuts(old: &[Tok], at: usize) -> u8 {
    let (end, next) = (&old[at - 1], &old[at]);
    match () {
        () if end.closes() => 4,
        () if end.mark.is_some() => 3,
        () if end.ends_in(&["고", "고요", "랑", "는데", "는데요", "인데", "인데요"]) || leads(next) => 2,
        // "기록 32분 | 아 다시 보니까"
        () if next.is(&["아", "앗", "아니", "아니다", "근데", "그런데", "잠깐만"]) => 2,
        // "정리하면 | 자료 조사는", "끓인 다음에 | 국간장으로", "한지우 | 2시 30분에 오태경"
        () if end.supposes() || end.is(&["다음에", "뒤에", "후에", "나서"]) => 2,
        () if matches!(next.value, Some(Value::Time { .. })) && next.josa() == "에" && !end.is_verb() => 2,
        () if matches!(end.josa(), "은" | "는") && !end.is_verb() || is_thing(end) => 1,
        // "수액 세트 22게이지 카테터"의 "22게이지"는 어느 이름의 것인지 알 수 없으므로, 수의 뒤에서 끊긴 것으로 보지 않는다.
        () => 0,
    }
}

/// 다음 일을 꺼내는 말인지 여부. 항목의 앞에서는 뜻이 없다.
fn leads(tok: &Tok) -> bool {
    #[rustfmt::skip]
        const WORDS: [&str; 18] = [ "plus",
        "그리고", "또", "그다음에", "그다음", "그다음엔", "그다음에는", "그담에", "다음으로", "마지막으로", "끝으로", "그러고", "then", "finally", "next", "lastly", "and", "일단",
    ];
    const NTH: [&str; 8] = ["첫 번째", "두 번째", "세 번째", "네 번째", "첫째", "둘째", "셋째", "넷째"];
    tok.is(&WORDS) || tok.starts_in(&NTH)
}

/// 걸린 토막을 말한 글로 바꿔 적는다.
fn write(view: &View, pieces: &mut Vec<Piece>, units: &[Unit], spans: &[Range<usize>], bad: &[bool]) -> Option<()> {
    let style = Style::of(view, units, bad);
    let mut below = None;
    let mut listed = false;
    for at in (0..units.len()).filter(|&at| bad[at]) {
        let unit = &units[at];
        pieces[at].done = true;
        // 마지막 항목의 뒤에서 모두에게 걸리게 한 말은 목록 아래에 적는다. "뒷문 잠그기 쓰레기 내놓기 이거 5개는 꼭 하고 가요"
        let ends = units.get(at + 1).is_none_or(|next| next.kind != Kind::Item);
        let predicate = shared(view, units, spans, at)?;
        if unit.kind == Kind::Item
            && ends
            && let Some(end) = predicate.or_else(|| tail(view, unit, &spans[at]))
        {
            let mine = spans[at].start..end;
            let after = (end..spans[at].end).any(|i| view.to_new[i].is_some());
            if after || !mine.clone().all(|i| view.to_new[i].is_some() || view.is_spare(i)) {
                pieces[at].text = said(view, unit, &mine, style)?;
            }
            let unit = Unit { toks: unit.toks.clone(), kind: Kind::Sentence };
            below = Some((at + 1, said(view, &unit, &(end..spans[at].end), style)?));
        } else if unit.kind == Kind::Item
            && ends
            && let Some(from) = dropped(view, unit, &spans[at])
        {
            pieces[at].text = said(view, unit, &(spans[at].start..from), style)?;
            let unit = Unit { toks: unit.toks.clone(), kind: Kind::Item };
            below = Some((at + 1, said(view, &unit, &(from..spans[at].end), style)?));
            listed = true;
        } else {
            pieces[at].text = said(view, unit, &spans[at], style)?;
        }
    }
    // "주문받으면"에서 끊긴 항목은 다음 항목과 잇는다. "주문받으면 주방에 전하기"
    if below.is_none() {
        for at in (0..pieces.len() - 1).rev() {
            let hangs = read(&pieces[at].text).last().is_some_and(Tok::supposes);
            if !(bad[at] && hangs && pieces[at].kind == Kind::Item && pieces[at + 1].kind == Kind::Item) {
                continue;
            }
            let next = pieces.remove(at + 1);
            pieces[at].text = format!("{} {}", pieces[at].text, next.text);
            pieces[at].done &= next.done;
            for later in at + 1..pieces.len() {
                pieces[later].line -= 1;
                if pieces[later].kind == Kind::Item && pieces[later].mark.trim().ends_with('.') {
                    pieces[later].mark = following(&pieces[later - 1].mark);
                }
            }
        }
    }
    // 이어서 항목이 하나만 남으면 나눈 것이 아니다.
    if pieces.iter().filter(|piece| piece.kind == Kind::Item).count() == 1 {
        return None;
    }
    if let Some((at, text)) = below {
        let line = pieces[at - 1].line + 1;
        pieces[at..].iter_mut().for_each(|piece| piece.line += 1);
        let kind = if listed { Kind::Item } else { Kind::Sentence };
        let mark = if listed { following(&pieces[at - 1].mark) } else { String::new() };
        pieces.insert(at, Piece { line, mark, text, kind, done: true });
    }
    Some(())
}

/// "신문 구독이랑 정수기 렌탈이랑 헬스장 끊어야 돼"의 "끊어야 돼"처럼, 이름만 늘어놓은 항목 모두에 걸리는 서술어의 처음. 항목 하나에
/// 되돌리면 뜻이 달라진다. 나눌 수 없으면 바깥의 `None`이다.
fn shared(view: &View, units: &[Unit], spans: &[Range<usize>], at: usize) -> Option<Option<usize>> {
    let old = view.old;
    let linked = |i: usize| {
        let end = spans[i].clone().rev().find(|&k| !light(&old[k]) && !leads(&old[k]));
        units[i].kind == Kind::Item
            && end.is_some_and(|end| {
                let tok = &old[end];
                let copula = tok.ends_in(&["고", "고요", "는데", "인데"]) && !tok.ends_in(&["하고"]);
                !tok.closes()
                    && !copula
                    && (!tok.is_verb() && !tok.is_surely_verb() || tok.ends_in(&["하고"]))
                    && !view.new[units[i].toks.end - 1].is_verb()
            })
    };
    let subject =
        |i: usize| spans[i].clone().any(|k| matches!(old[k].josa(), "이" | "가" | "은" | "는") && !old[k].is_verb());
    if at == 0 || units[at].kind != Kind::Item || !linked(at - 1) || subject(at - 1) {
        return Some(None);
    }
    let mine = |k: &usize| view.to_new[*k].is_some_and(|j| units[at].toks.contains(&j));
    let last = spans[at].clone().rev().find(mine)?;
    let acts = |tok: &Tok| {
        !leads(tok)
            && (tok.is(&["사"])
                || tok.ends_in(&["해야", "어야", "아야", "사야"])
                || tok.is_verb()
                || tok.is_surely_verb()
                || tok.denies())
    };
    // "안방 문손잡이예요", "연말 행사 건입니다"의 끝은 이름이다.
    let copula = |tok: &Tok| tok.ends_in(&["이에요", "예요", "입니다", "이야", "이죠", "이다"]);
    let acts = |tok: &Tok| acts(tok) && !copula(tok);
    // "배수아"처럼 답이 이름 그대로 적은 말은 끝이 "-아"여도 서술어가 아니다.
    let whole = |k: usize| view.to_new[k].is_some_and(|j| view.new[j].core == old[k].core);
    let Some(verb) = spans[at].clone().find(|&k| acts(&old[k]) && !whole(k)) else {
        return Some(None);
    };
    // "우유랑 계란이랑 식빵 사지 마"에서 "사지 마"를 아래 줄에 적으면 살 것으로 읽힌다.
    if spans[at].clone().any(|k| old[k].denies()) {
        return None;
    }
    // "우유 배달도 끊어야 돼"는 그 항목만의 말이다.
    if matches!(old[last].josa(), "도" | "만") || view.new[units[at].toks.end - 1].is_verb() {
        return Some(None);
    }
    let first = (0..at).rev().take_while(|&i| linked(i)).last().unwrap_or(at);
    let own = matches!(old[last].josa(), "은" | "는" | "이" | "가");
    if own || last > verb || (first..at).any(subject) {
        return None;
    }
    // "화장실 청소해 줘"의 "청소해", "5번 문제 다시 풀어 와"의 "다시"도 서술어에 든다.
    if last == verb {
        let adverbs = |k: &usize| old[*k].is(&["다시", "꼭", "같이", "좀", "빨리", "다", "모두", "전부"]);
        let start = (spans[at].start..verb).rev().take_while(adverbs).last().unwrap_or(verb);
        return if start > spans[at].start { Some(Some(start)) } else { None };
    }
    // "3시에 배수아 이렇게 와요"처럼 사이에 이름이 더 있으면 서술어만 떼어 낼 수 없다.
    let named = |k: usize| {
        !light(&old[k])
            && old[k].value.is_none()
            && !old[k].is(&["다시", "꼭", "같이", "좀", "빨리", "다", "모두", "전부"])
    };
    // "새우젓 그리고 쪽파가 있어야 돼"에서 모델이 빠뜨린 "쪽파"
    if let Some(at) = (last + 1..verb).find(|&k| leads(&old[k])).filter(|&at| (at..verb).any(named)) {
        return Some(Some(at));
    }
    if (last + 1..verb).any(named) {
        return Some(None);
    }
    // "양파 두 개 사 와"의 "두 개"는 항목에 든다.
    let counted = (last + 1..verb).rev().find(|&k| old[k].value.is_some());
    Some(Some(counted.unwrap_or(last) + 1))
}

/// 다음 항목의 표시. "- "와 "- ", "2. "와 "3. "
fn following(mark: &str) -> String {
    let number = mark.trim().strip_suffix('.').and_then(|number| number.parse::<usize>().ok());
    number.map_or_else(|| mark.to_owned(), |number| format!("{}. ", number + 1))
}

/// "간식 두 개 그리고 체온계예요"에서 모델이 빠뜨린 마지막 이름 "체온계예요"의 처음.
fn dropped(view: &View, unit: &Unit, span: &Range<usize>) -> Option<usize> {
    let old = view.old;
    let last = span.clone().rev().find(|&i| view.to_new[i].is_some_and(|j| unit.toks.contains(&j)))?;
    let from = (last + 1..span.end).find(|&i| leads(&old[i]))? + 1;
    let rest = from..span.end;
    let acts = |i: usize| {
        old[i].is_surely_verb() && !old[i].ends_in(&["입니다"])
            || old[i].denies()
            || old[i].requests()
            || is_thing(&old[i])
    };
    let named = rest.clone().any(|i| !light(&old[i]));
    let copula = old[span.end - 1].ends_in(&["이에요", "예요", "입니다", "이야", "야"]);
    (named && copula && !rest.clone().any(acts) && rest.len() < 5).then_some(from)
}

/// 항목이 다 끝난 뒤에 모든 항목을 가리키는 말이 이어지면 그 말의 처음.
fn tail(view: &View, unit: &Unit, span: &Range<usize>) -> Option<usize> {
    let mine = |i: &usize| view.to_new[*i].is_some_and(|j| unit.toks.contains(&j));
    let end = span.clone().rev().find(mine)? + 1;
    let whole = (span.start..end).all(|i| mine(&i) || view.is_spare(i));
    // "이 세 가지는 꼭 봐"
    let counted = view.old.get(end + 1).is_some_and(|tok| matches!(tok.value, Some(Value::Number { .. })));
    let sums = view.old.get(end).is_some_and(|tok| tok.is(&["이거", "이렇게", "이것들"]) || tok.is(&["이"]) && counted);
    (whole && sums && end < span.end).then_some(end)
}

fn raw(toks: &[Tok]) -> String {
    toks.iter().map(|tok| tok.raw.as_str()).collect::<Vec<_>>().join(" ")
}

/// 말한 토막 `span`을 토막의 갈래에 맞게 적은 글. 남는 내용이 없으면 `None`이다.
fn said(view: &View, unit: &Unit, span: &Range<usize>, style: Style) -> Option<String> {
    // 모델이 뺀 간투어는 되살리지 않는다.
    // 문장에서는 고쳐 말한다는 "아 맞다", "아니"도 남긴다.
    // "그 반은 다 찼네요"의 "그"는 앞에서 말한 반을 가리킨다.
    let points = |i: usize| {
        let next = view.old.get(i + 1).filter(|next| view.old[i].is(&["그"]) && matches!(next.josa(), "은" | "는"));
        next.is_some_and(|next| view.old[..i].iter().any(|tok| tok.stem() == next.stem()))
    };
    let turns = |tok: &Tok| unit.kind == Kind::Sentence && tok.is(&["아", "앗", "그냥", "근데", "그런데"]);
    let kept = |i: &usize| {
        let tok = &view.old[*i];
        view.to_new[*i].is_some() || !is_filler(tok) || turns(tok) || points(*i) || !view.is_spare(*i)
    };
    let mut toks: Vec<Tok> = span.clone().filter(kept).map(|i| view.old[i].clone()).collect();
    // "at three, no, drop off Mia"를 두 문장으로 나누면 "no"가 앞 문장의 끝에 붙어 하지 말라는 말로 읽힌다.
    let next = span.end < view.old.len();
    if next
        && toks.len() > 1
        && toks.last().is_some_and(|tok| tok.is(&["no", "wait", "sorry", "아니", "아니다"]) && !tok.closes())
    {
        return None;
    }
    if unit.kind == Kind::Sentence {
        let mut text = raw(&toks);
        let end = view.new[unit.toks.end - 1].mark.filter(|mark| ".!?".contains(*mark));
        if let Some(end) = end.filter(|_| !text.ends_with(['.', '?', '!'])) {
            text = text.trim_end_matches([',', ';', ':']).to_owned();
            text.push(if end == '?' { '.' } else { end });
        }
        let capital = view.new[unit.toks.start].raw.starts_with(|c: char| c.is_ascii_uppercase());
        if capital {
            text = capitalized(&text);
        }
        return Some(text);
    }
    if toks.iter().all(light) {
        return None;
    }
    // "화요일은 현장학습이구나", "우리 분반만인지 하여튼"처럼 이야기를 하다 만 말은 항목이 아니다.
    let trails = |tok: &Tok| {
        tok.ends_in(&["구나", "잖아", "잖아요", "는데", "하여튼"])
            || tok.closes() && tok.ends_in(&["네"]) && tok.is_verb()
    };
    // "아마 유나랑 지호랑 민재가 올 거야"의 "아마"는 한 항목에만 걸리지 않는다.
    if unit.kind == Kind::Item && (toks.last().is_some_and(trails) || toks.first().is_some_and(|tok| tok.is(&["아마"])))
    {
        return None;
    }
    let old = view.old;
    // "고객사 요청 사항은 로고 크기 줄이기랑:"처럼 모델이 빠뜨린 항목이 머리글에 붙은 것
    if unit.kind == Kind::Head {
        let matched = span.clone().rev().find(|&i| view.to_new[i].is_some_and(|j| unit.toks.contains(&j)));
        // "순서:"를 되돌린 "병원 뒤에:". 첫 항목에만 걸리는 말이라 머리글이 되면 모든 항목에 걸린다.
        if matched.is_none()
            && toks.last().is_some_and(|tok| matches!(tok.josa(), "에" | "에서" | "로" | "으로" | "을" | "를"))
        {
            return None;
        }
        let topic = matched.filter(|&i| matches!(old[i].josa(), "은" | "는") && !old[i].is_verb());
        let more =
            topic.is_some_and(|at| (at + 1..span.end).any(|i| !light(&old[i]) && !leads(&old[i]) && !old[i].is_verb()));
        if more || toks.last().is_some_and(|tok| tok.ends_in(&["이랑", "랑"])) {
            return None;
        }
    }
    // "Yesterday I:"나 "문의는 없고:"처럼 문장의 가운데에서 끊긴 머리글
    let cut = |tok: &Tok| {
        tok.ends_in(&["고"])
            || tok.is(&["i", "we", "you", "should", "is", "are", "the", "to", "please", "아마", "혹시", "만약"])
    };
    if unit.kind == Kind::Head && toks.last().is_some_and(cut) {
        return None;
    }
    let old = view.old;
    // 거둔 말이 든 토막은 되돌리면 거둔 것이 항목으로 남는다. "아 그리고"는 더한 말이다.
    let takes_back = |i: usize| {
        let next = |words: &[&str]| old.get(i + 1).is_some_and(|tok| tok.is(words));
        old[i].is(&["아니다", "아니야", "아냐", "취소", "정정", "잠깐만", "잠깐만요", "잠시만요", "잘못"])
            || old[i].is(&["아니"]) && i > span.start && old[i - 1].ends_in(&["고", "고요", "서"])
            || old[i].is(&["아", "앗"]) && !next(&["그리고", "또", "맞다", "참"])
            || old[i].is(&["다시"]) && old.get(i + 1).is_some_and(|tok| tok.starts_in(&["말씀드릴", "말할"]))
    };
    if span.clone().any(takes_back) {
        return None;
    }
    // "다른 하나는", "마지막 하나는"
    let counts = |tok: &Tok| tok.is(&["하나는"]);
    if toks.len() > 2 && toks[0].is(&["다른", "또", "마지막"]) && counts(&toks[1]) {
        toks.remove(0);
    }
    if unit.kind == Kind::Item && toks.len() > 1 && counts(&toks[0]) {
        toks.remove(0);
    }
    // "two our caching"의 "two"
    let opens = span.clone().find(kept);
    let numbered = opens.is_some_and(|i| old[i].is(&["one", "two", "three", "four"]) && view.to_new[i].is_none());
    if numbered && toks.len() > 1 && opens.is_some_and(|i| view.is_spare(i)) {
        toks.remove(0);
    }
    while toks.len() > 1
        && (view.counts_nth() || !names_nth(&toks[0], toks.get(1)))
        && (leads(&toks[0]) || unit.kind == Kind::Head && toks[0].is(&["ok", "okay", "so", "um", "well"]))
    {
        toks.remove(0);
    }
    let opens = |tok: &Tok| tok.is(&["하나", "하나는", "첫째", "첫째로", "우선", "먼저", "first"]);
    while unit.kind == Kind::Head && toks.len() > 1 && toks.last().is_some_and(opens) {
        toks.pop();
    }
    while toks.len() > 1 && toks.last().is_some_and(|tok| leads(tok) || tok.starts_in(&["이상입니", "이상이에"]))
    {
        toks.pop();
    }
    // "마대 40개 정도 하고요"
    if toks.len() > 2 && toks.last().is_some_and(is_doing) && toks[toks.len() - 2].is(&["정도"]) {
        toks.pop();
    }
    let last = toks.pop()?;
    // 두 문장이 든 줄은 나눈 자리가 맞지 않은 것이다.
    if toks.iter().any(Tok::closes) {
        return None;
    }
    // "계란이랑 식빵은"처럼 말하다 만 항목
    if unit.kind == Kind::Item
        && !last.is_verb()
        && matches!(last.josa(), "은" | "는" | "부터는" | "까지는" | "에는" | "에서는")
    {
        return None;
    }
    let word = last.raw.trim_end_matches([',', '.', ';', ':']);
    let word = match unit.kind {
        Kind::Head => {
            let (stem, josa) = split_josa(word);
            let topic = matches!(josa, "은" | "는" | "이" | "가") && !last.is_verb();
            format!("{}:", if topic { stem } else { word })
        }
        // "주문하고 싶다고 하시고"
        _ if is_doing(&last) && toks.last().is_some_and(|tok| tok.ends_in(&["다고", "라고", "자고"])) => {
            ending(word, &last, Style::State)
        }
        // "반지하는 말고"
        _ if last.core == "말고" && !toks.last().is_some_and(|tok| tok.ends_in(&["지"])) => word.to_owned(),
        _ if is_noun(&last.core) => {
            if acts(toks.last(), &last.core) {
                word.trim_end_matches('고').to_owned() + "기"
            } else {
                word.to_owned()
            }
        }
        _ => {
            // "골목 주차 문제가 제일 급하고요"는 하는 일이 아니다.
            let has = |josas: &[&str]| {
                toks.iter().any(|tok| !tok.is_verb() && !is_person(tok) && josas.contains(&tok.josa()))
            };
            let states =
                !last.starts_in(&["보"]) && has(&["이", "가"]) && !has(&["을", "를"]) && !toks.iter().any(is_person);
            // "넣고"가 시킨 일이면 "넣음"이 아니라 "넣기"다.
            let ordered = span.clone().rev().find(|&i| old[i].core == last.core).is_some_and(|i| view.orders(i));
            let style = if ordered && style == Style::State { Style::Deed } else { style };
            ending(word, &last, if states && !ordered { Style::State } else { style })
        }
    };
    let text = toks.iter().map(|tok| tok.raw.as_str()).chain([word.as_str()]).collect::<Vec<_>>().join(" ");
    let capital = view.new[unit.toks.start].raw.starts_with(|c: char| c.is_ascii_uppercase());
    Some(if capital { capitalized(&text) } else { text })
}

fn capitalized(text: &str) -> String {
    let first = text.chars().next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(text.chars().skip(1)).collect()
}

/// 다른 항목을 맺은 꼴.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    /// "먹기"
    Deed,
    /// "먹음"
    State,
    /// "우유"
    Name,
}

impl Style {
    fn of(view: &View, units: &[Unit], bad: &[bool]) -> Self {
        let ends = |only: bool| {
            let items = units.iter().zip(bad).filter(move |(unit, bad)| unit.kind == Kind::Item && (!only || !**bad));
            items.map(|(unit, _)| &view.new[unit.toks.end - 1]).collect::<Vec<_>>()
        };
        let mut ends_with = ends(true);
        if ends_with.is_empty() {
            ends_with = ends(false);
        }
        let count = |test: &dyn Fn(&Tok) -> bool| ends_with.iter().filter(|tok| test(tok)).count();
        let deeds = count(&|tok| tok.is_verb() && tok.ends_in(&["기"]));
        let states = count(&|tok| tok.is_verb() && final_of(&tok.core) == Some(16));
        match () {
            () if states > deeds => Self::State,
            () if deeds > 0 || count(&|tok| tok.is_verb()) > 0 => Self::Deed,
            () => Self::Name,
        }
    }
}

fn final_of(word: &str) -> Option<u32> {
    word.chars().last().filter(|c| is_hangul(*c)).map(|c| (c as u32 - 0xac00) % 28)
}

/// 다음 항목으로 이어지던 끝을 맺은 말. "사고"와 "사기", "우유랑"과 "우유"
fn ending(word: &str, tok: &Tok, style: Style) -> String {
    if !tok.is_verb() && !tok.is_surely_verb() || tok.value.is_some() {
        let tails: &[&str] = if tok.value.is_some() || matches!(tok.josa(), "까지" | "부터") {
            &["이고요", "이고", "고요", "고", "이랑", "랑", "하고"]
        } else {
            &["이랑", "랑", "이고요", "이고", "하고"]
        };
        let tails: Vec<&str> =
            if style == Style::Name { [tails, &["예요", "입니다"]].concat() } else { tails.to_vec() };
        let tail = tails.iter().find_map(|tail| word.strip_suffix(tail));
        return tail.filter(|stem| !stem.is_empty()).unwrap_or(word).to_owned();
    }
    // "방문하기야", "쓰는 거예요"
    let named = ["예요", "이에요", "야", "이야", "입니다"].iter().find_map(|tail| word.strip_suffix(tail));
    if let Some(named) =
        named.filter(|named| named.ends_with('기') && tok.is_surely_verb() || *named == "거" || named.ends_with("하기"))
    {
        return named.to_owned();
    }
    // "뛰지 말고"와 "드시지 마시고"
    if tok.core == "말고" {
        return "말기".to_owned();
    }
    // "고생했다고 하더라고", "먹이라고"
    if !tok.starts_in(&["모자라", "자라", "놀라"])
        && ["더라고", "다고", "라고", "자고"].iter().any(|tail| tok.core.trim_end_matches('요').ends_with(tail))
    {
        return word.to_owned();
    }
    let Some(stem) = word.strip_suffix("고요").or_else(|| word.strip_suffix('고')).filter(|stem| !stem.is_empty())
    else {
        return word.to_owned();
    };
    if is_thing(tok) {
        return stem.to_owned();
    }
    // "안방 문손잡이예요"
    if style == Style::Name
        && !tok.is_surely_verb()
        && let Some(name) =
            ["예요", "입니다"].iter().find_map(|tail| word.strip_suffix(tail)).filter(|name| !name.is_empty())
    {
        return name.to_owned();
    }
    // "3주이고", "학생이고"
    #[rustfmt::skip]
    const VERBS: [&str; 24] = [
        "높이", "줄이", "먹이", "움직이", "늘이", "붙이", "보이", "쌓이", "끓이", "죽이", "벌이", "모이", "기울이", "속이", "녹이", "들이", "절이", "덮이", "섞이", "꺾이", "깜빡이", "반짝이", "숙이", "놓이",
    ];
    if tok.ends_in(&["이고", "이고요"]) && !VERBS.iter().any(|verb| stem.ends_with(verb)) && stem.chars().count() > 1
    {
        return stem.trim_end_matches('이').to_owned();
    }
    if style == Style::Name
        && let Some(name) = stem.strip_suffix('하').filter(|name| !name.is_empty() && !name.ends_with(['아', '어']))
    {
        return name.to_owned();
    }
    // "해 주시고"는 "해 주기"로 적는다.
    let plain = stem.strip_suffix('시').filter(|plain| !plain.is_empty() && !["마", "모", "계"].contains(plain));
    // "넣으시고"의 "넣"
    let plain = plain.map(|plain| if plain == "모으" { plain } else { plain.strip_suffix('으').unwrap_or(plain) });
    let stem = plain.filter(|plain| !plain.is_empty()).unwrap_or(stem);
    // "예약해 주고"를 "예약해 줌"으로 적으면 이미 한 일이 된다.
    if stem == "주" {
        return "주기".to_owned();
    }
    if tok.past() || style == Style::State || describes(stem) { noun(stem) } else { format!("{stem}기") }
}

/// "-고"로 끝나는 명사일 수 있는 말인지 여부.
pub fn is_noun(word: &str) -> bool {
    const NOUNS: [&str; 14] = [
        "보고",
        "사고",
        "참고",
        "창고",
        "광고",
        "최고",
        "신고",
        "재고",
        "원고",
        "로고",
        "경고",
        "냉장고",
        "금고",
        "권고",
    ];
    NOUNS.contains(&word)
}

/// 앞의 낱말 `before`를 보면 "보고"나 "사고"가 동사인지 여부. "열렸나 보고", "감기약 사고"는 동사이고 "본부장님 보고", "교통 사고"는 명사다.
pub fn acts(before: Option<&Tok>, word: &str) -> bool {
    let Some(before) = before else { return false };
    let object = matches!(before.josa(), "을" | "를");
    match word {
        "보고" => {
            object || before.ends_in(&["나", "지", "아", "어", "해", "려", "여", "와", "까"]) && !before.is(&["지"])
        }
        "사고" => {
            object || !before.is(&["교통", "접촉", "안전", "추돌", "자동차", "차", "큰", "화재"]) && !before.is_verb()
        }
        _ => false,
    }
}

/// 하는 일이 아니라 어떤지를 말하는 말인지 여부. "많기"보다 "많음"이 맞다.
fn describes(stem: &str) -> bool {
    #[rustfmt::skip]
    const STEMS: [&str; 46] = [ "충분하", "모자라", "부족하", "넉넉하", "다르", "같", "급하", "심하", "비싸", "되", "좋아하", "싫어하",
        "많", "적", "크", "작", "좋", "나쁘", "싸", "높", "낮", "넓", "좁", "길", "짧", "무겁", "가볍", "멀", "가깝", "맵", "짜", "없", "있", "어렵", "쉽", "춥", "덥", "빠르", "느리", "아프", "예쁘", "괜찮", "필요하", "중요하", "편하", "부담되",
    ];
    STEMS.contains(&stem)
}

/// "크"와 "큼", "좋"과 "좋음", "맵"과 "매움"
fn noun(stem: &str) -> String {
    const REGULAR: [char; 8] = ['잡', '뽑', '씹', '접', '입', '집', '업', '좁'];
    let Some(last) = stem.chars().last().filter(|c| is_hangul(*c)) else { return format!("{stem}기") };
    // "줆"과 "늚"은 맞는 말이지만 거의 쓰지 않는다.
    match stem {
        "줄" => return "줄어듦".to_owned(),
        "늘" => return "늘어남".to_owned(),
        _ => {}
    }
    let head = &stem[..stem.len() - last.len_utf8()];
    let code = last as u32 - 0xac00;
    let with = |last: u32| char::from_u32(0xac00 + last).map_or(String::new(), |c| format!("{head}{c}"));
    match code % 28 {
        0 => with(code + 16),
        // "만들고"와 "만듦"
        8 => with(code + 2),
        17 if !REGULAR.contains(&last) => with(code - 17) + "움",
        _ => format!("{stem}음"),
    }
}
