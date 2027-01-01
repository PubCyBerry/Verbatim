//! 한 문장 안에서 바로 고쳐 말한 것. "서울역에서 아니 용산역에서 타면 돼", "딸기로 하고 잠깐만 초코로 해 줘"
//!
//! 고친 말은 거둔 말과 끝의 꼴이 같다. 신호의 앞뒤를 끝에서부터 맞추어, 같은 구실을 하는 말 하나만 다를 때 거둔 말을 뺀다. 거둔 말에만
//! 있던 다른 내용은 남기므로, 답이 그것까지 뺐으면 맞지 않는다.

use std::ops::Range;

use super::{
    align::{same, sentence},
    spare::is_filler,
    tok::Tok,
    turn::{Cue, adds, cue, is_item, rivals},
};
use crate::{refine::words::same_josa, rewrite::facts::Value};

/// 거둔 말을 뺀 글들.
pub fn mirrors(said: &[Tok]) -> Vec<Vec<Tok>> {
    let mut out = Vec::new();
    for at in 1..said.len() {
        if let Some((range, force)) = signal(said, at) {
            let mut starts = taken_back(said, range.start, range.end, force);
            starts.dedup();
            out.extend(starts.into_iter().map(|start| [&said[..start], &said[range.end..]].concat()));
        }
        if let Some(start) = instead(said, at) {
            out.push([&said[..start], &said[at + 1..]].concat());
        }
    }
    out
}

/// `at`에서 시작하는 고쳐 말한다는 신호. 바로 뒤의 간투어까지다.
fn signal(said: &[Tok], at: usize) -> Option<(Range<usize>, Cue)> {
    let means = said[at].is(&["i"]) && said.get(at + 1).is_some_and(|tok| tok.is(&["mean"]));
    // "버스 탈까 하다가 그냥 택시 탔어"
    let gave_up = said[at].is(&["하다가", "했다가", "했는데"]) && said[at - 1].ends_in(&["까"]);
    let (mut range, force) = match () {
        () if means => (at..at + 2, Cue::Strong),
        () if gave_up => (at..at + 1, Cue::Strong),
        () => cue(said, at)?,
    };
    if gave_up && let Some((more, _)) = cue(said, range.end) {
        range.end = more.end;
    }
    while said.get(range.end).is_some_and(is_filler) {
        range.end += 1;
    }
    (range.end < said.len()).then_some((range, force))
}

/// 거둔 말의 처음일 수 있는 자리들. 신호는 `from..to`에 있다.
fn taken_back(said: &[Tok], from: usize, to: usize, force: Cue) -> Vec<usize> {
    let left = sentence(said, from - 1).start;
    let right = sentence(said, to).end.min(to + 7);
    // 문장을 맺고 고친 말은 `turn`이 까닭까지 본다.
    if matches!(said[from - 1].mark, Some('.' | '!')) || matches!(said[to - 1].mark, Some('.' | '!')) {
        return Vec::new();
    }
    // 묻거나 고르는 말, 둘 다 하자는 말이 아니어야 한다. "세 시에 갈까, 아니 네 시에 갈까 고민이야", "아니 네 시 둘 다"
    let gave_up = said[from].is(&["하다가", "했다가", "했는데"]);
    let whole = sentence(said, to);
    let asks = said[left..whole.end].iter().any(|tok| tok.mark == Some('?'))
        || !gave_up && said[left..whole.end].iter().any(|tok| tok.ends_in(&["까"]) && !tok.ends_in(&["니까"]));
    let both = |tok: &Tok| tok.is(&["둘", "모두", "전부", "똑같이", "각각", "both", "of"]);
    // "비밀번호를 아니 이름을 아니"
    let knows = said[from].is(&["아니"]) && said[whole.end - 1].is(&["아니"]);
    // "오늘 죄송합니다 내일 다시 연락드릴게요"
    let sorry = said[from..to].iter().any(|tok| tok.starts_in(&["죄송", "미안"])) && said[from - 1].josa().is_empty();
    // "큰 상자 세 개만 더"의 "더"는 거둔 것에 더한다는 말이 아니다.
    let rest: Vec<Tok> = said[to..whole.end].iter().filter(|tok| !tok.is(&["더"])).cloned().collect();
    if asks || knows || adds(&rest) || said[to..whole.end].iter().any(both) {
        return Vec::new();
    }
    // "두 시 거 볼까 하다가 네 시 거 예매했어"의 "볼까"는 고친 말과 달라도 된다.
    let ends = [from - 1, from.saturating_sub(2).max(left)];
    let starts = &ends[..if gave_up { 2 } else { 1 }];
    let tries = starts.iter().flat_map(|&start| (to..right).map(move |end| (start, end)));
    let found = tries.filter_map(|(start, end)| {
        let (mut i, mut j) = (start, end);
        let mut alike = 0;
        while i > left && j > to && same(&said[i], &said[j]) {
            (i, j, alike) = (i - 1, j - 1, alike + 1);
        }
        let (old, new) = (&said[i], &said[j]);
        let role = |tok: &Tok| same_josa(tok.josa()).to_owned();
        let valued = old.value.is_some() && new.value.is_some();
        let differs = !is_vague(new) && !same(old, new);
        let fits = is_item(old)
            && is_item(new)
            && rivals(old, new)
            && (role(old) == role(new) || valued)
            && !matches!(old.josa(), "은" | "는" | "도");
        // "작은 상자 아니 큰 상자"처럼 같은 이름을 꾸미는 말만 다르다.
        let modifies = |tok: &Tok| {
            tok.mark.is_none() && !tok.denies() && tok.value.is_none() && !tok.ends_in(&["고", "서", "면", "까", "요"])
        };
        let named = alike > 0 && !said[i + 1].is_verb() && !said[i + 1].closes() && !said[i + 1].core.is_ascii();
        let fits = fits || named && modifies(old) && modifies(new);
        // "2권 아니 3권부터"
        let unit = |tok: &Tok| match &tok.value {
            Some(Value::Number { unit, .. }) => Some(unit.clone()),
            _ => None,
        };
        let fits =
            fits || alike == 0 && j == to && old.josa().is_empty() && unit(old).is_some() && unit(old) == unit(new);
        let fits = fits && differs;
        // 이름만 있으면 신호의 바로 뒤에 있거나 뒤의 말까지 같아야 한다.
        let before = i > left && j > to && same(&said[i - 1], &said[j - 1]);
        let near = !role(old).is_empty() || alike > 0 || j == to || before;
        // "아"는 다른 일이 떠올랐을 때도 쓴다. 같은 단위의 값을 바로 고쳤을 때만 본다.
        let clear = force >= Cue::Middle && (force == Cue::Strong || alike > 0) || valued && j == to && alike == 0;
        // 고친 말의 앞에 남은 것은 그 말을 꾸미는 말이어야 한다. "문 앞에", "저번 사진으로"
        let modifies = |tok: &Tok| tok.josa().is_empty() && !tok.is_verb() && tok.mark.is_none() && !tok.denies();
        if !fits || !near || !clear || sorry && whole.len() > 1 {
            return None;
        }
        // "발표는 내가 아니다 발표는 민호가"
        while i > left && j > to && same(&said[i - 1], &said[j - 1]) {
            (i, j) = (i - 1, j - 1);
        }
        said[to..j].iter().all(modifies).then_some(i)
    });
    found.collect()
}

/// 무엇으로 고쳤는지 알 수 없는 말. "아니 진짜 피곤해"
fn is_vague(tok: &Tok) -> bool {
    tok.is(&["이것", "이거", "그것", "그거", "저거", "진짜", "정말", "왜", "뭐", "너무", "다른", "더", "또", "도대체"])
}

/// "7시 말고 7시 반에"의 `at`이 "말고"이면, 빼도 되는 말의 처음.
fn instead(said: &[Tok], at: usize) -> Option<usize> {
    let next = said.get(at + 1)?;
    let old = &said[at - 1];
    let named = !old.is_verb() && !old.ends_in(&["지"]) && !old.closes() && !old.denies();
    if !said[at].is(&["말고"]) || said[at].closes() || !named || is_vague(next) || next.is_verb() {
        return None;
    }
    // 앞에서 이미 정한 것이면 그것도 옮겨야 한다.
    if said[..at - 1].iter().any(|tok| same(tok, old)) {
        return None;
    }
    // "커피 말고 녹차로"의 "커피 말고"는 고른 것을 분명히 한 말이다. 때나 수를 옮긴 것만 뺀다. "10시 말고 10시 30분에"
    let quoted = next.ends_in(&["라고", "라니까", "라고요"]);
    (!quoted && old.value.is_some() && next.value.is_some() && rivals(old, next)).then_some(at - 1)
}
