//! 값을 바꾸라는 지시에서 딸린 값까지 맞게 바꿨는지 본다.
//!
//! 바꿀 수 있는 것은 지시가 가리킨 값과, 그 값으로 계산되는 값이다. "다섯 상자에 3만 원씩 15만 원"의 상자를 여섯으로 늘리면 15만 원은
//! 18만 원이 되어야 하고, 배송 날짜는 그대로여야 한다.

use super::facts::{Fact, Value, Word};
use crate::refine::words::may_end_clause;

/// 원래 글의 값 셋 사이에 있던 관계. 뒤의 것이 앞의 둘로 정해진다.
#[derive(Clone, Copy, Debug)]
enum Relation {
    Product,
    Sum,
    /// 시작하는 시각, 걸리는 시간, 끝나는 시각.
    Clock,
    /// 시작하는 요일, 날의 수, 끝나는 요일. 값은 첫날을 세는지에 따른 차이다.
    Week(i64),
}

const WEEK: [&str; 7] = ["월요일", "화요일", "수요일", "목요일", "금요일", "토요일", "일요일"];

impl Relation {
    const ALL: [Self; 5] = [Self::Product, Self::Sum, Self::Clock, Self::Week(0), Self::Week(-1)];

    fn holds(self, a: &Value, b: &Value, c: &Value) -> bool {
        let day = |value: &Value| match value {
            Value::Day(day) => WEEK.iter().position(|name| name == day).map(|at| at as i64),
            _ => None,
        };
        match (self, a, b, c) {
            (
                Self::Product,
                Value::Number { value: a, unit: u },
                Value::Number { value: b, unit: v },
                Value::Number { value: c, unit: w },
            ) => u != v && v == w && *a > 1000 && a.checked_mul(*b).is_some_and(|all| all == c * 1000),
            (
                Self::Sum,
                Value::Number { value: a, unit: u },
                Value::Number { value: b, unit: v },
                Value::Number { value: c, unit: w },
            ) => u == v && v == w && a + b == *c && *a > 0 && *b > 0,
            (
                Self::Clock,
                Value::Time { minutes: a, .. },
                Value::Number { value: b, unit },
                Value::Time { minutes: c, .. },
            ) => unit == "초" && *b > 0 && (a + b / 60_000 - c).rem_euclid(720) == 0,
            (Self::Week(gap), _, Value::Number { value, unit }, _)
                if ["일", "일간", "날짜"].contains(&unit.as_str()) =>
            {
                day(a).zip(day(c)).is_some_and(|(a, c)| (a + value / 1000 + gap - c).rem_euclid(7) == 0)
            }
            _ => false,
        }
    }
}

/// 지시와 글에서 견줄 것.
pub struct Change<'a> {
    pub order: &'a [Word<'a>],
    pub old: &'a [Word<'a>],
    pub before: &'a [Fact],
    pub after: &'a [Fact],
    /// 지시에서 말한 값.
    pub named: &'a [Value],
}

/// 지시한 때 `new`로 바꾼 것이 `was`가 맞는지 여부. "9시를 11시로"에는 9시가 바뀌어야 하고, "모레를 글피로"의 모레가 글에 없으면 알 수 없다.
pub fn is_sure(named: &[Value], was: &Value, new: &Value) -> bool {
    let kind = super::check::kind;
    let mut others = named.iter().filter(|value| !is_told(value, new) && kind(value) == kind(new)).peekable();
    let when = matches!(new, Value::Day(_) | Value::Time { .. });
    !when || others.peek().is_none() || others.any(|value| is_told(value, was))
}

/// 지시에서 말한 `told`가 답의 `new`인지 여부. "10시로"라고 하면 오전 10시일 수도 있다.
fn is_told(told: &Value, new: &Value) -> bool {
    match (told, new) {
        (Value::Time { minutes: a, half: false }, Value::Time { minutes: b, .. }) => (a - b) % 720 == 0,
        _ => told == new,
    }
}

impl Change<'_> {
    /// 지시가 무엇을 바꾸라고 가리킨 말. "생일 당일로"처럼 바꾼 뒤를 말한 것은 아니다.
    fn objects(&self) -> Vec<String> {
        const NOT: [&str; 17] = [
            "바꿔", "바꾸", "고쳐", "고치", "맞춰", "맞추", "맞게", "라고", "금액", "숫자", "시간", "날짜", "말고",
            "하고", "하루", "거랑", "전체",
        ];
        // "수도 맞춰"의 "수"는 "수업"이 아니다.
        const WHOLE: [&str; 6] = ["수", "해", "줘", "걸", "것", "거"];
        let goal = |word: &Word| word.josa() == "로" || word.josa() == "으로";
        let words = self.order.iter().enumerate().filter(|(at, word)| {
            let next = self.order.get(at + 1);
            !goal(word)
                && !(word.josa().is_empty() && next.is_some_and(goal))
                && !NOT.iter().any(|name| word.core.starts_with(name))
                && !WHOLE.contains(&word.stem())
        });
        words.map(|(_, word)| super::check::root(word.stem())).filter(|root| root.chars().count() > 1).collect()
    }

    /// 지시가 값도 맞추라고 했고 `fact`가 금액인지 여부.
    fn is_price(&self, fact: &Fact) -> bool {
        const PRICE: [&str; 9] = ["금액", "가격", "값", "요금", "비용", "총액", "합계", "돈", "얼마"];
        let asked = self.order.iter().any(|word| PRICE.iter().any(|name| word.core.starts_with(name)));
        asked && matches!(&fact.value, Value::Number { unit, .. } if unit == "원")
    }

    /// 지시가 가리킨 말에 붙은 값인지 여부.
    fn touched(&self, objects: &[String], fact: &Fact) -> bool {
        let is = |word: &Word| {
            objects.contains(&super::check::root(word.stem())) || objects.contains(&super::check::root(&word.core))
        };
        let ends = |word: &Word| word.paused || word.raw.ends_with(['.', '!', '?']) || may_end_clause(&word.core);
        let valued = |at: usize| self.before.iter().find(|fact| fact.from == at);
        let inside = |at: usize| self.before.iter().any(|fact| (fact.from..fact.to).contains(&at));
        if let Some(at) = fact.from.checked_sub(1)
            && !inside(at)
            && !self.old[at].paused
            && !self.old[at].raw.ends_with(['.', '!', '?'])
            && is(&self.old[at])
        {
            return true;
        }
        if ends(&self.old[fact.to - 1]) {
            return false;
        }
        // 때는 뒤의 움직임까지 걸리고, 수는 바로 뒤의 것에만 걸린다.
        let when = matches!(fact.value, Value::Day(_) | Value::Time { .. })
            || matches!(&fact.value, Value::Number { unit, .. } if ["월", "일", "일간", "날짜", "초"].contains(&unit.as_str()));
        let (mut at, mut seen) = (fact.to, false);
        // 이어진 값의 가운데인지 여부. "5월 1일에"
        let mut linked = true;
        while let Some(word) = self.old.get(at) {
            if let Some(next) = valued(at) {
                // "하루 전인 5월 1일에"의 "하루"
                let apart = self.old[at - 1].core.starts_with(['전', '뒤', '후']);
                if seen && !apart && !linked {
                    return false;
                }
                (at, linked) = (next.to, true);
                continue;
            }
            if is(word) {
                return true;
            }
            if ends(word) || !when && !word.josa().is_empty() {
                return false;
            }
            (at, seen, linked) = (at + 1, true, false);
        }
        false
    }

    /// 지시대로 바꾼 값과 거기에 딸린 값만 달라졌으면 바뀐 값마다 (답의 몇 번째 값, 원래 값). 아니면 `None`. `same`은 두 값이 같은지, `moved`는 지시한 만큼 옮긴 것인지 알려 준다.
    pub fn is_right(
        &self,
        same: &dyn Fn(&Fact, &Fact) -> bool,
        moved: &dyn Fn(&Value, &Value) -> bool,
    ) -> Option<Vec<(usize, Value)>> {
        let objects = self.objects();
        // 같은 값이 여러 번 나올 수 있으므로 글에서의 순서가 가까운 것끼리 하나씩 짝짓는다.
        let mut free = vec![true; self.after.len()];
        let mut pairs: Vec<Option<usize>> = vec![None; self.before.len()];
        for (at, pair) in pairs.iter_mut().enumerate() {
            let fits = (0..self.after.len()).filter(|&to| free[to] && same(&self.before[at], &self.after[to]));
            *pair = fits.min_by_key(|to| to.abs_diff(at));
            if let Some(to) = *pair {
                free[to] = false;
            }
        }
        let kept: Vec<bool> = self
            .before
            .iter()
            .zip(&pairs)
            .map(|(a, pair)| pair.is_some() || self.after.iter().any(|b| same(a, b)))
            .collect();
        // 지시대로 옮긴 값을 먼저 짝짓고, 남은 것은 글에 없던 값과 짝짓는다.
        let told =
            |a: &Fact, b: &Fact| self.named.iter().any(|value| is_told(value, &b.value)) || moved(&a.value, &b.value);
        let fresh = |b: &Fact| !self.before.iter().any(|a| same(a, b));
        for first in [true, false] {
            for at in (0..pairs.len()).filter(|&at| !kept[at]) {
                let a = &self.before[at];
                let fits = |b: &Fact| {
                    super::check::kind(&a.value) == super::check::kind(&b.value)
                        && if first { told(a, b) } else { fresh(b) }
                };
                if pairs[at].is_none() {
                    pairs[at] = (0..self.after.len()).find(|&to| free[to] && fits(&self.after[to]));
                    if let Some(to) = pairs[at] {
                        free[to] = false;
                    }
                }
            }
        }
        // 짝이 없는 새 값은 앞에 나온 값을 되풀이한 것이어야 한다.
        if (0..self.after.len()).any(|to| free[to] && !self.before.iter().any(|a| same(a, &self.after[to]))) {
            return None;
        }
        let now: Vec<Option<&Value>> = (0..self.before.len())
            .map(|at| if kept[at] { Some(&self.before[at].value) } else { pairs[at].map(|to| &self.after[to].value) })
            .collect();
        let count = self.before.len();
        let changed = |at: usize| now[at] != Some(&self.before[at].value);
        if !(0..count).any(changed) {
            return None;
        }
        let mut derived = vec![false; count];
        for (a, b, c) in (0..count).flat_map(|a| (0..count).flat_map(move |b| (0..count).map(move |c| (a, b, c)))) {
            if a == b || b == c || a == c || !(changed(a) || changed(b) || changed(c)) {
                continue;
            }
            let value = |at: usize| &self.before[at].value;
            for relation in Relation::ALL.into_iter().filter(|relation| relation.holds(value(a), value(b), value(c))) {
                match (now[a], now[b], now[c], relation) {
                    (Some(x), Some(y), Some(z), _) if relation.holds(x, y, z) => derived[c] |= changed(a) || changed(b),
                    // 더하던 것 하나를 뺐으면 합은 남은 것과 같다.
                    (Some(left), None, None, Relation::Sum) | (None, Some(left), None, Relation::Sum) => {
                        derived[c] |= self.after.iter().filter(|fact| fact.value == *left).count() > 0;
                    }
                    (Some(left), None, Some(all), Relation::Sum) | (None, Some(left), Some(all), Relation::Sum)
                        if left == all =>
                    {
                        derived[c] = true;
                    }
                    // 딸린 값이 맞지 않는다.
                    (Some(_), Some(_), Some(_), _) | (_, _, Some(_), Relation::Sum) => return None,
                    _ => {}
                }
            }
        }
        // "의자 12개를 네 줄로"를 다섯 줄로 바꾸면 의자는 15개다.
        let ratio = |at: usize| {
            let number = |value: &Value| match value {
                Value::Number { value, .. } if *value > 0 => Some(*value),
                _ => None,
            };
            let all = number(&self.before[at].value).zip(now[at].and_then(number));
            all.is_some_and(|(old, new)| {
                (0..count).any(|other| {
                    let part = number(&self.before[other].value).zip(now[other].and_then(number));
                    other != at
                        && changed(other)
                        && part.is_some_and(|(a, b)| a > 1000 && old % a == 0 && old / a > 1 && old / a * b == new)
                })
            })
        };
        // "5시로 바꿔 줘"는 값 하나를 바꾸라는 말이다. 둘을 모두 5시로 바꿨으면 지시가 둘 다 가리켰어야 한다.
        let alone = |new: &Value| (0..count).filter(|&at| changed(at) && now[at] == Some(new)).count() == 1;
        let sure = |was: &Value, new: &Value| is_sure(self.named, was, new);
        let right = (0..count).filter(|&at| changed(at)).all(|at| {
            let fact = &self.before[at];
            derived[at]
                || match now[at] {
                    None => self.touched(&objects, fact),
                    Some(new) => {
                        self.named.iter().any(|value| is_told(value, new))
                            && sure(&fact.value, new)
                            && (alone(new) || self.touched(&objects, fact))
                            || self.touched(&objects, fact) && moved(&fact.value, new)
                            || (self.touched(&objects, fact) || self.is_price(fact)) && ratio(at)
                    }
                }
        });
        right.then(|| {
            let turned = (0..count).filter(|&at| changed(at));
            turned.filter_map(|at| Some((pairs[at]?, self.before[at].value.clone()))).collect()
        })
    }
}
