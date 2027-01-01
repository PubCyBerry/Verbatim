//! 기록의 글을 사용자가 직접 고치거나, 잘못 들은 낱말을 앱이 바로잡은 것. 자동 포맷이 고친 것과 따로 두어, 다시 다듬어도 남고 말한 그대로의 글로도 돌아갈 수 있다.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::{
    carry::carry,
    mishear::Offer,
    refine::{self, Edit, Kind},
    speaker::Word,
    state::{Said, Segment},
};

/// 글을 고친 쪽.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum By {
    #[default]
    User,
    /// 한글로 적힌 영어를 영어로 바꾼 것.
    English,
    /// 사전의 단어로도 들려서 그 단어로 바꾼 것.
    Listed,
    /// 이 판이 모르는, 앱이 바꾼 것. 더 새로운 앱이 저장했다. 모른다고 오류로 보면 그 구간을 읽지 못한다. 이름은 다시 저장할 때 그대로 적는다.
    Other(String),
}

impl From<String> for By {
    fn from(name: String) -> Self {
        match name.as_str() {
            "user" => Self::User,
            "english" => Self::English,
            "listed" => Self::Listed,
            _ => Self::Other(name),
        }
    }
}

impl From<By> for String {
    fn from(by: By) -> Self {
        match by {
            By::User => "user",
            By::English => "english",
            By::Listed => "listed",
            By::Other(name) => return name,
        }
        .to_owned()
    }
}

impl By {
    pub fn is_user(&self) -> bool {
        *self == Self::User
    }
}

/// 말한 그대로의 글의 `start`부터 `end` 앞까지를 `text`로 고쳤다. 위치는 UTF-8 바이트로 센다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fix {
    pub start: usize,
    pub end: usize,
    pub text: String,
    /// `start`에 자동 포맷이 끼워 넣은 글자도 고쳤는지 여부. "천만"을 "1천만"으로 적은 것의 "1"처럼 말한 글에는 자리가 없다.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub head: bool,
    /// `end`에 자동 포맷이 끼워 넣은 글자도 고쳤는지 여부.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tail: bool,
    #[serde(default, skip_serializing_if = "By::is_user")]
    pub by: By,
    /// 제안을 골라 바꾼 것이면 그 제안의 들은 말과 사전의 단어. 조사는 없다. 되돌리면 고를 때 센 바로 이 짝을 잊는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair: Option<(String, String)>,
}

/// 앱이 바로잡은 낱말.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guess {
    /// 보이는 글에서의 자리(바이트).
    pub range: Range<usize>,
    /// 음성 모델이 적은 말.
    pub said: String,
    /// [`Fix::pair`]
    pub pair: Option<(String, String)>,
}

impl Fix {
    /// 말한 그대로의 글의 `start`부터 `end` 앞까지를 바꾸는 것이 이 고침과 같은 곳을 바꾸는지 여부.
    fn meets(&self, start: usize, end: usize) -> bool {
        if start == end {
            let edge = start == self.start && self.head || start == self.end && self.tail;
            return edge || self.start < start && start < self.end;
        }
        start < self.end && self.start < end
    }
}

/// 자동 포맷이 고친 곳과 사용자가 고친 곳을 한 목록으로 합친다. 둘이 겹치면 사용자가 고친 것을 쓴다.
///
/// 사용자가 고친 뒤에 다시 다듬어 그 자리를 모두 품는 고침이 생겼으면, 그 말은 뺀 말이거나 다른 말로 바뀐 것이므로 자동 포맷을 따른다.
pub fn merge(edits: &[Edit], fixes: &[Fix]) -> Vec<Edit> {
    let holds = |edit: &Edit, fix: &Fix| {
        // 끼워 넣은 글자만 고친 것은 바로 옆의 말을 뺀 것과 겹치지 않는다.
        let beside = fix.start == fix.end && edit.text.is_empty() && !(edit.start < fix.start && fix.end < edit.end);
        edit.start <= fix.start && fix.end <= edit.end && edit.end - edit.start > fix.end - fix.start && !beside
    };
    let meets = |edit: &Edit, fix: &Fix| fix.meets(edit.start, edit.end);
    let fixes: Vec<&Fix> = fixes.iter().filter(|fix| !edits.iter().any(|edit| holds(edit, fix))).collect();
    let kept = edits.iter().filter(|edit| !fixes.iter().any(|fix| meets(edit, fix))).cloned();
    // 표기를 바꾼 것처럼 다룬다. 뺀 말이 아니므로 줄을 긋지 않는다.
    let fixed = |fix: &&Fix| Edit { start: fix.start, end: fix.end, kind: Kind::Notation, text: fix.text.clone() };
    let mut merged: Vec<Edit> = kept.chain(fixes.iter().map(fixed)).collect();
    merged.sort_by_key(|edit| (edit.start, edit.end));
    merged
}

/// 사용자가 고친 말을 말한 그대로의 글에 넣은 것과 그 단어 타임스탬프. 자동 포맷이 뺀 말은 남아 있다. 고친 곳이 없으면 `None`.
///
/// 한글로 적힌 영어를 바꾼 것은 넣지 않는다. 음성 모델이 다음 구간을 받아쓸 때 앞의 글로 쓰는 것이라, 모델이 적은 대로 둔다.
pub fn spoken(segment: &Segment) -> Option<(String, Vec<Word>)> {
    let said = segment.said.as_ref()?;
    let fixes: Vec<Fix> = said.fixes.iter().filter(|fix| fix.by != By::English).cloned().collect();
    if fixes.is_empty() {
        return None;
    }
    let edits = merge(&[], &fixes);
    Some((refine::apply(&said.text, &edits), refine::follow(&said.text, &said.words, &edits)))
}

/// 음성 모델이 적은 글 `heard`에서 빈칸으로 나눈 낱말의 자리마다 바꿀 말 `swaps`를, 아직 다듬지 않은 `segment`에 `by`가 고친 것으로 적는다.
///
/// `segment`의 글은 `heard`를 사전으로 고친 것일 수 있다. 사전이 바꾼 낱말은 사전을 따른다. 이 뒤에 [`Segment::set_refined`]를 부르면 보이는 글에
/// 나온다.
pub fn swap<'a>(segment: &mut Segment, heard: &str, swaps: impl IntoIterator<Item = (Range<usize>, &'a str)>, by: By) {
    let words: Vec<&str> = heard.split_whitespace().collect();
    let at = |word: &str| word.as_ptr() as usize - heard.as_ptr() as usize;
    let place = |(range, text): (Range<usize>, &str)| {
        let (first, last) = (words.get(range.start)?, words.get(range.end.checked_sub(1)?)?);
        Some((at(first)..at(last) + last.len(), text.to_owned()))
    };
    let swaps = swaps.into_iter().filter_map(place);
    let text = segment.said.as_ref().map_or(&segment.text, |said| &said.text);
    let mut fixes: Vec<Fix> = carry(heard, swaps, text)
        .into_iter()
        .map(|(range, text)| Fix {
            start: range.start,
            end: range.end,
            text,
            head: false,
            tail: false,
            by: by.clone(),
            pair: None,
        })
        .collect();
    fixes.sort_by_key(|fix| fix.start);
    fixes.dedup_by(|next, before| next.start < before.end);
    mark(segment, fixes);
}

/// 사전으로 다시 고친 `segment`에, 고치기 전의 `was`에서 바꿨던 낱말을 그대로 적는다. 사전이 바꾼 낱말은 사전을 따른다.
pub fn keep(segment: &mut Segment, was: &Said) {
    let text = segment.said();
    let spots = was.fixes.iter().map(|fix| (fix.start..fix.end, fix));
    let moved = |(word, fix): (Range<usize>, &Fix)| {
        // 옮긴 자리는 띄어쓰기로 나눈 낱말이어서 앞뒤의 부호도 품는다.
        let start = word.start + text[word].find(&was.text[fix.start..fix.end])?;
        Some(Fix { start, end: start + fix.end - fix.start, ..fix.clone() })
    };
    let fixes = carry(&was.text, spots, text).into_iter().filter_map(moved).collect();
    mark(segment, fixes);
}

/// 아직 다듬지 않은 `segment`의 글을 `fixes`로 고친 것으로 적는다. 이미 고친 것과 겹치면 먼저 적은 것을 따른다. 이 뒤에
/// [`Segment::set_refined`]를 부른다.
fn mark(segment: &mut Segment, mut fixes: Vec<Fix>) {
    let old = segment.said.as_ref().map_or(&[][..], |said| &said.fixes);
    fixes.retain(|fix| !old.iter().any(|old| old.meets(fix.start, fix.end)));
    if fixes.is_empty() {
        return;
    }
    let (text, words) = (&segment.text, &mut segment.words);
    let said = || Said { text: text.clone(), words: std::mem::take(words), ..Said::default() };
    let said = segment.said.get_or_insert_with(said);
    said.fixes.extend(fixes);
    said.fixes.sort_by_key(|fix| fix.start);
    segment.show_said();
}

/// 앱이 바로잡아 지금 보이는 낱말들. 사용자가 그 뒤에 고친 것은 빠진다.
pub fn guesses(segment: &Segment) -> Vec<Guess> {
    shown_fixes(segment).into_iter().filter(|(fix, _)| !fix.by.is_user()).map(|(_, guess)| guess).collect()
}

/// 고친 것 가운데 지금 글에 보이는 것과 그 자리.
fn shown_fixes(segment: &Segment) -> Vec<(&Fix, Guess)> {
    let Some(said) = segment.said.as_ref().filter(|said| !said.fixes.is_empty()) else { return Vec::new() };
    let mut shift = 0isize;
    let mut found = Vec::new();
    for edit in said.changes() {
        let start = edit.start.saturating_add_signed(shift);
        let range = start..start + edit.text.len();
        shift += edit.text.len() as isize - (edit.end - edit.start) as isize;
        let same = |fix: &&Fix| (fix.start, fix.end, &fix.text) == (edit.start, edit.end, &edit.text);
        if let Some(fix) = said.fixes.iter().find(same)
            && segment.text.get(range.clone()) == Some(edit.text.as_str())
        {
            let said = said.text[edit.start..edit.end].to_owned();
            found.push((fix, Guess { range, said, pair: fix.pair.clone() }));
        }
    }
    found
}

/// 보이는 글에서 `offer`로 바꿀 수 있는 자리와 거기에 넣을 글. 이미 고친 자리와, 말한 그대로 쓰기로 한 구간의 것은 뺀다.
fn places(segment: &Segment, offer: &Offer) -> Vec<(Range<usize>, String)> {
    if segment.said.as_ref().is_some_and(|said| said.kept) {
        return Vec::new();
    }
    let fixed = shown_fixes(segment);
    let mut places = offer.places(&segment.text);
    places.retain(|(range, _)| fixed.iter().all(|(_, fix)| apart(&fix.range, range)));
    places
}

fn apart(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.end <= b.start || b.end <= a.start
}

/// 보이는 글에서 사전의 단어로 바꿀 수 있는 말과 그 자리. 서로 겹치면 [`Segment::offers`]에서 앞에 있는 것을 쓴다.
pub fn offers(segment: &Segment) -> Vec<(Range<usize>, &Offer)> {
    let mut found: Vec<(Range<usize>, &Offer)> = Vec::new();
    for offer in &segment.offers {
        for (range, _) in places(segment, offer) {
            if found.iter().all(|(other, _)| apart(other, &range)) {
                found.push((range, offer));
            }
        }
    }
    found.sort_by_key(|(range, _)| range.start);
    found
}

/// `offer`의 말을 사전의 단어로 바꾼다. 앱이 바꾼 낱말처럼 보이고 되돌릴 수 있다. 바꾼 곳의 수를 돌려준다.
pub fn take(segment: &mut Segment, offer: &Offer) -> usize {
    // 뒤에서부터 바꿔야 앞의 자리가 그대로다.
    let places = places(segment, offer).into_iter().rev();
    let pair = || Some((offer.wrong.clone(), offer.right.clone()));
    places.filter(|(range, text)| change(segment, range.clone(), text, By::Listed, pair())).count()
}

/// 앱이 보이는 글의 `range`에 바로잡은 낱말을 음성 모델이 적은 말로 되돌린다. 그런 낱말이 없으면 `false`다.
pub fn reject(segment: &mut Segment, range: &Range<usize>) -> bool {
    let guess = shown_fixes(segment).into_iter().find(|(fix, guess)| !fix.by.is_user() && guess.range == *range);
    let Some(fix) = guess.map(|(fix, _)| fix.clone()) else { return false };
    let Some(said) = &mut segment.said else { return false };
    said.fixes.retain(|other| *other != fix);
    segment.show_said();
    forget_unchanged(segment);
    true
}

/// `segment`에 보이는 글의 `range`를 사용자가 `text`로 고친다. 범위가 비었거나 글자의 경계가 아니거나 달라지는 것이 없으면 `false`이고 아무것도 바꾸지 않는다.
pub fn apply(segment: &mut Segment, range: Range<usize>, text: &str) -> bool {
    apply_by(segment, range, text, By::User)
}

/// [`apply`]와 같고, `by`가 고친다.
pub fn apply_by(segment: &mut Segment, range: Range<usize>, text: &str, by: By) -> bool {
    change(segment, range, text, by, None)
}

fn change(segment: &mut Segment, range: Range<usize>, text: &str, by: By, pair: Option<(String, String)>) -> bool {
    let shown = segment.text.clone();
    if range.is_empty() || shown.get(range.clone()).is_none_or(|old| old == text) {
        return false;
    }
    let mut said = segment.said.take().unwrap_or_else(|| Said {
        text: shown.clone(),
        words: std::mem::take(&mut segment.words),
        ..Said::default()
    });
    if said.kept {
        // 말한 그대로 쓰기로 한 글을 고친다. 자동 포맷을 다시 넣지 않는다.
        (said.kept, said.plain) = (false, true);
        said.edits.clear();
        said.fixes.clear();
    }
    let place = Place::of(&said.changes(), &range);
    let taken = |old: &Fix| place.taken.iter().any(|e| (e.start, e.end, &e.text) == (old.start, old.end, &old.text));
    // 고친 글에 끼워 넣은 글자가 있던 자리. 앞에서 고친 말에 있던 것도 넣는다.
    let mut added: Vec<usize> = place.taken.iter().filter(|e| e.start == e.end).map(|e| e.start).collect();
    for old in said.fixes.iter().filter(|old| taken(old)) {
        added.extend(old.head.then_some(old.start));
        added.extend(old.tail.then_some(old.end));
    }
    let fix = Fix {
        start: place.said.start,
        end: place.said.end,
        head: added.contains(&place.said.start),
        tail: added.contains(&place.said.end),
        // 자동 포맷이나 앞에서 고친 말의 일부만 고쳤으면 그 말의 나머지도 넣는다.
        text: format!("{}{text}{}", &shown[place.shown.start..range.start], &shown[range.end..place.shown.end]),
        by,
        pair,
    };
    let inside = |old: &Fix| {
        if old.start == old.end { fix.start < old.start && old.start < fix.end } else { fix.meets(old.start, old.end) }
    };
    let kept: Vec<Fix> = said.fixes.iter().filter(|old| !taken(old) && !inside(old)).cloned().collect();
    said.fixes = kept;
    // 처음 말한 대로 되돌린 것이면 남길 것이 없다. 자동 포맷이 고친 말을 되돌린 것은 남긴다.
    let undoes = said.edits.iter().any(|edit| fix.meets(edit.start, edit.end));
    if undoes || said.text[fix.start..fix.end] != fix.text {
        said.fixes.push(fix);
        said.fixes.sort_by_key(|fix| (fix.start, fix.end));
    }
    segment.said = Some(said);
    segment.show_said();
    true
}

/// `before`를 `after`로 고친 것을 `now`에서 되돌린다. 고친 뒤에 사용자가 그 글을 또 바꿨으면 `None`이다.
///
/// 사용자가 고친 것만 견주고 되돌린다. 고친 뒤에 바뀐 화자, 단어의 시각, 자동 포맷이 고친 것은 `now`의 것을 그대로 둔다.
pub fn undo(now: &Segment, before: &Segment, after: &Segment) -> Option<Segment> {
    let by_hand = |segment: &Segment| {
        let said = segment.said.as_ref()?;
        Some((said.text.clone(), said.fixes.clone(), said.plain, said.kept))
    };
    if now.id != after.id || by_hand(now)? != by_hand(after)? {
        return None;
    }
    let mut segment = now.clone();
    let said = segment.said.as_mut()?;
    match &before.said {
        // 말한 그대로 쓰던 글을 고치면 자동 포맷이 고친 것을 지운다.
        Some(old) if old.kept => {
            *said = Said { words: std::mem::take(&mut said.words), ..old.clone() };
        }
        Some(old) => (said.fixes, said.plain) = (old.fixes.clone(), old.plain),
        None => (said.fixes, said.plain) = (Vec::new(), false),
    }
    segment.show_said();
    forget_unchanged(&mut segment);
    Some(segment)
}

/// 고친 곳이 없는 글은 말한 그대로의 글을 따로 두지 않는다.
fn forget_unchanged(segment: &mut Segment) {
    segment.said.take_if(|said| !said.kept && !said.plain && said.edits.is_empty() && said.fixes.is_empty());
}

/// 보이는 글의 한 곳과, 그곳이 말한 그대로의 글에서 있던 자리.
struct Place {
    shown: Range<usize>,
    said: Range<usize>,
    /// 보이는 글에서 걸친 바뀐 말.
    taken: Vec<Edit>,
}

impl Place {
    /// 보이는 글의 `range`가 있던 자리. 바뀐 말에 걸치면 그 말을 모두 품게 넓힌다.
    fn of(changes: &[Edit], range: &Range<usize>) -> Self {
        // 보이는 글에서의 위치에서 말한 그대로의 글에서의 위치를 뺀 것.
        let mut shift = 0isize;
        let (mut shown, mut said) = (range.clone(), None::<Range<usize>>);
        let mut before = 0;
        let mut taken = Vec::new();
        for change in changes {
            let start = change.start.saturating_add_signed(shift);
            let end = start + change.text.len();
            // 뺀 말은 보이는 글에서 자리가 없다. 고치는 말의 안쪽에 있을 때만 함께 바꾼다.
            let touches = start < range.end && range.start < end;
            let next = shift + change.text.len() as isize - (change.end - change.start) as isize;
            if touches {
                taken.push(change.clone());
                shown = shown.start.min(start)..shown.end.max(end);
                let from = said.as_ref().map_or_else(
                    || if start <= range.start { change.start } else { range.start.saturating_add_signed(-shift) },
                    |said| said.start,
                );
                said = Some(from..change.end);
            } else if end <= range.start {
                before = next;
            } else {
                break;
            }
            shift = next;
        }
        let said = match said {
            // 마지막으로 걸친 말보다 뒤까지 고쳤으면 그만큼 더한다.
            Some(said) if range.end == shown.end => {
                let last = range.end.saturating_add_signed(-shift);
                said.start..last.max(said.end)
            }
            Some(said) => said,
            None => range.start.saturating_add_signed(-before)..range.end.saturating_add_signed(-before),
        };
        Self { shown, said, taken }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        refine::{Rules, refine},
        speaker::{SpeakerTurn, Word},
    };

    /// 낱말마다 100 ms씩 말한 구간. 자동 포맷을 거쳤다.
    fn segment(said: &str) -> Segment {
        let word = |(i, text): (usize, &str)| {
            let start_ms = i as i64 * 100;
            Word { text: text.to_owned(), start_ms, end_ms: start_ms + 100 }
        };
        let words: Vec<Word> = said.split_whitespace().enumerate().map(word).collect();
        let mut segment = Segment { text: said.to_owned(), words: words.clone(), ..Segment::default() };
        segment.set_refined(refine(said, &words, Some("ko"), Rules::ALL));
        segment
    }

    fn fix(segment: &mut Segment, old: &str, new: &str) {
        let start = segment.text.find(old).unwrap_or_else(|| panic!("no {old} in {}", segment.text));
        assert!(apply(segment, start..start + old.len(), new));
    }

    #[test]
    fn undoing_a_fix_keeps_what_changed_around_it() {
        for said in ["음 기한서를 봤어요.", "기한서를 봤어요."] {
            for kept in [false, true] {
                let mut before = segment(said);
                before.use_said(kept);
                let mut after = before.clone();
                fix(&mut after, "기한서", "기안서");
                assert_eq!(undo(&after, &before, &after).as_ref(), Some(&before), "{said} {kept}");
                // 그 뒤에 화자와 단어의 시각이 바뀌었다.
                let mut now = after.clone();
                let turns = vec![SpeakerTurn { speaker: 2, start_ms: 0, end_ms: 400 }];
                now.hear(turns.clone());
                let mut words = segment(said).said.map_or_else(|| segment(said).words, |said| said.words);
                words.iter_mut().for_each(|word| word.end_ms += 5);
                now.set_words(words.clone());
                let undone = undo(&now, &before, &after).unwrap();
                assert_eq!((undone.text.as_str(), &undone.turns), (before.text.as_str(), &turns));
                assert!(undone.words.iter().all(|word| words.contains(word)) && !undone.words.is_empty());
                // 같은 글을 또 고쳤거나 말한 그대로로 바꿨으면 되돌리지 않는다.
                let mut again = after.clone();
                fix(&mut again, "봤어요", "읽었어요");
                assert_eq!(undo(&again, &before, &after), None);
                let mut raw = after.clone();
                raw.use_said(true);
                assert_eq!(undo(&raw, &before, &after), None);
            }
        }
    }

    #[test]
    fn a_guessed_word_is_known_and_can_be_put_back() {
        for said in ["음 저는 소티라서 그 소티라서 좋아요.", "저는 소티라서 좋아요."] {
            let before = segment(said);
            let mut one = before.clone();
            let start = one.text.find("소티라서").unwrap();
            assert!(apply_by(&mut one, start..start + 12, "소띠라서", By::Listed));
            let guess = |one: &Segment| {
                let found = guesses(one);
                found
                    .iter()
                    .map(|guess| (one.text[guess.range.clone()].to_owned(), guess.said.clone()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(guess(&one), [("소띠라서".to_owned(), "소티라서".to_owned())]);
            // 뒤에 다른 말을 고쳐도 남고, 다시 다듬어도 남는다.
            let mut later = one.clone();
            fix(&mut later, "좋아요", "아주 좋아요");
            later.set_refined(refine(said, &[], Some("ko"), Rules::ALL));
            assert_eq!(guess(&later).len(), 1);
            assert_eq!(later.said.as_ref().unwrap().fixes.len(), 2);
            // 말한 그대로의 글에는 바로잡은 것이 없다.
            later.use_said(true);
            assert_eq!((guesses(&later), later.text.as_str()), (Vec::new(), said));
            // 사용자가 그 낱말을 또 고치면 사용자가 고친 것이다.
            let mut again = one.clone();
            fix(&mut again, "소띠라서", "소피라서");
            assert_eq!(guesses(&again), []);
            assert!(!reject(&mut again, &(start..start + 12)));
            // 되돌리면 바로잡기 전과 같다.
            let kept = serde_json::to_string(&one).unwrap();
            assert_eq!(serde_json::from_str::<Segment>(&kept).unwrap(), one);
            assert!(!reject(&mut one, &(0..3)));
            assert!(reject(&mut one, &(start..start + 12)));
            assert_eq!(one, before);
        }
    }

    #[test]
    fn a_change_by_an_unknown_part_of_the_app_is_read_and_can_be_put_back() {
        let read = |by: &str| {
            let fix = format!(r#"{{"start":0,"end":1,"text":"b"{by}}}"#);
            let said = format!(r#"{{"text":"a c","words":[],"edits":[],"fixes":[{fix}]}}"#);
            serde_json::from_str::<Segment>(&format!(r#"{{"id":1,"text":"b c","said":{said}}}"#)).unwrap()
        };
        let by = |segment: &Segment| segment.said.as_ref().unwrap().fixes[0].by.clone();
        assert_eq!((by(&read("")), guesses(&read(""))), (By::User, Vec::new()));
        let mut newer = read(r#","by":"somethingNew""#);
        assert_eq!((by(&newer), guesses(&newer).len()), (By::Other("somethingNew".to_owned()), 1));
        assert!(reject(&mut newer, &(0..1)));
        assert_eq!(newer.text, "a c");
        // 다시 저장해도 이름이 남는다.
        let again = serde_json::to_string(&read(r#","by":"somethingNew""#)).unwrap();
        assert!(again.contains(r#""by":"somethingNew""#), "{again}");
        for known in [By::User, By::English, By::Listed] {
            let name = serde_json::to_string(&known).unwrap();
            assert_eq!(serde_json::from_str::<By>(&name).unwrap(), known, "{name}");
        }
    }

    #[test]
    fn an_offered_word_is_taken_only_when_it_is_asked_for() {
        let offer = |wrong: &str, right: &str| {
            let [wrong, right] = [wrong, right].map(str::to_owned);
            Offer { heard: wrong.clone(), text: right.clone(), wrong, right }
        };
        let (name, word) = (offer("김민수", "김민서"), offer("헥사곤", "Hexagon"));
        let mut one = segment("음 김민수가 헥사곤을 써요. 김민수는 세 시에 와요.");
        one.offers = vec![name.clone(), word.clone()];
        let shown = |one: &Segment| -> Vec<String> {
            offers(one).into_iter().map(|(range, _)| one.text[range].to_owned()).collect()
        };
        assert_eq!(one.text, "김민수가 헥사곤을 써요. 김민수는 3시에 와요.");
        assert_eq!(shown(&one), ["김민수가", "헥사곤을", "김민수는"]);
        assert_eq!((take(&mut one, &name), take(&mut one, &name)), (2, 0));
        assert_eq!(one.text, "김민서가 헥사곤을 써요. 김민서는 3시에 와요.");
        assert_eq!(shown(&one), ["헥사곤을"]);
        let changed: Vec<_> = guesses(&one).into_iter().map(|guess| guess.said).collect();
        assert_eq!(changed, ["김민수가", "김민수는"]);
        // 하나를 되돌리면 그곳에 다시 제안이 나온다.
        let range = guesses(&one).remove(0).range;
        assert!(reject(&mut one, &range));
        assert_eq!(shown(&one), ["김민수가", "헥사곤을"]);
        // 말한 그대로 쓰기로 했으면 보이지 않는다.
        one.use_said(true);
        assert!(shown(&one).is_empty());
        one.use_said(false);
        // 저장할 때 글에 없는 말은 남기지 않는다.
        assert_eq!(one.kept().offers.len(), 2);
        let gone =
            Segment { text: "헥사곤을 써요.".to_owned(), offers: one.offers.clone(), ..Segment::default() };
        assert_eq!(gone.kept().offers, [word]);
    }

    #[test]
    fn an_offer_is_left_out_only_where_it_meets_another_change() {
        let offer = |heard: &str, text: &str| {
            let [heard, text] = [heard, text].map(str::to_owned);
            Offer { heard: heard.clone(), text: text.clone(), wrong: heard, right: text }
        };
        let shown = |one: &Segment| -> Vec<(usize, String)> {
            offers(one).into_iter().map(|(range, offer)| (range.start, offer.text.clone())).collect()
        };
        // 같은 말이 또 있으면, 손으로 고친 곳이 아닌 곳은 그대로 물어본다.
        let mut one = segment("김민수가 와요. 김민수가 가요.");
        let second = one.text.rfind("김민수가").unwrap();
        one.offers = vec![offer("김민수가", "김민서가")];
        let first = "김민수가 와요".len();
        assert!(apply(&mut one, 0..first, "김민수가 왔어요"));
        assert_eq!(shown(&one), [(second + "왔어요".len() - "와요".len(), "김민서가".to_owned())]);
        // 겹치면 잘 들린 것 하나만 보이지만, 다른 것을 골라도 바꾼다.
        let text = "그 고들 배기김치가 좋아요.";
        let [two, short] = [offer("고들 배기김치가", "고들빼기김치가"), offer("배기김치가", "백이김치가")];
        for (all, seen) in [([&two, &short], "고들빼기김치가"), ([&short, &two], "백이김치가")] {
            let mut one = segment(text);
            one.offers = all.map(Clone::clone).to_vec();
            assert_eq!(shown(&one).into_iter().map(|(_, text)| text).collect::<Vec<_>>(), [seen]);
            assert_eq!((take(&mut one, &two), one.text.as_str()), (1, "그 고들빼기김치가 좋아요."));
            assert_eq!((shown(&one).len(), take(&mut one, &short)), (0, 0));
        }
    }

    #[test]
    fn swapped_words_follow_the_dictionary_and_can_be_put_back() {
        let heard = "음 유저 엑스피어런스가 다온텍 리뷰에 나와요.";
        // 사전이 "다온텍"을 이미 고쳤다.
        let said = "음 유저 엑스피어런스가 다온테크 리뷰에 나와요.";
        let mut one = Segment { text: said.to_owned(), ..Segment::default() };
        swap(&mut one, heard, [(1..3, "user experience가"), (3..4, "down tech"), (4..5, "review에")], By::English);
        one.set_refined(refine(said, &[], Some("ko"), Rules::ALL));
        assert_eq!(one.text, "user experience가 다온테크 review에 나와요.");
        let guess = guesses(&one).remove(0);
        assert_eq!(guess.said, "유저 엑스피어런스가");
        assert!(reject(&mut one, &guess.range));
        assert_eq!(one.text, "유저 엑스피어런스가 다온테크 review에 나와요.");
        // 바꿀 것이 없으면 그대로다.
        let mut plain = Segment { text: said.to_owned(), ..Segment::default() };
        swap(&mut plain, heard, [(9..12, "x")], By::English);
        assert_eq!(plain.said, None);
    }

    fn timed(segment: &Segment) -> Vec<String> {
        segment.words.iter().map(|word| format!("{}@{}-{}", word.text, word.start_ms, word.end_ms)).collect()
    }

    #[test]
    fn a_fixed_word_keeps_its_time_and_what_was_said() {
        let mut one = segment("그럼 기한서는 내일 올릴게요.");
        let before = one.clone();
        fix(&mut one, "기한서는", "기안서는");
        assert_eq!(one.text, "그럼 기안서는 내일 올릴게요.");
        assert_eq!(timed(&one), ["그럼@0-100", "기안서는@100-200", "내일@200-300", "올릴게요.@300-400"]);
        one.use_said(true);
        assert_eq!((&one.text, &one.words), (&before.text, &before.words));
        one.use_said(false);
        assert_eq!(one.text, "그럼 기안서는 내일 올릴게요.");
        // 말한 그대로 고치면 고친 적이 없는 것과 같다.
        fix(&mut one, "기안서는", "기한서는");
        assert!(one.said.as_ref().is_none_or(|said| said.fixes.is_empty()));
        assert_eq!((&one.text, &one.words), (&before.text, &before.words));
    }

    #[test]
    fn what_was_refined_around_it_stays() {
        let mut one = segment("음 기한서는 세 시 아니 네 시에 올려요.");
        assert_eq!(one.text, "기한서는 4시에 올려요.");
        fix(&mut one, "기한서는", "기안서는");
        assert_eq!(one.text, "기안서는 4시에 올려요.");
        // 자동 포맷이 바꾼 말의 일부만 고쳐도 나머지가 남는다.
        fix(&mut one, "4", "5");
        assert_eq!(one.text, "기안서는 5시에 올려요.");
        fix(&mut one, "안서", "획서");
        assert_eq!(one.text, "기획서는 5시에 올려요.");
        one.use_said(true);
        assert_eq!(one.text, "음 기한서는 세 시 아니 네 시에 올려요.");
        one.use_said(false);
        assert_eq!(one.text, "기획서는 5시에 올려요.");
    }

    #[test]
    fn it_survives_being_refined_again() {
        let said = "음 기한서는 네 시에 올려요.";
        let mut one = segment(said);
        fix(&mut one, "기한서", "기안서");
        let words = one.said.as_ref().unwrap().words.clone();
        one.set_refined(refine(said, &words, Some("ko"), Rules::NONE));
        assert_eq!(one.text, "음 기안서는 네 시에 올려요.");
        one.set_refined(refine(said, &words, Some("ko"), Rules::ALL));
        assert_eq!(one.text, "기안서는 4시에 올려요.");
        // 뒤에서 그 말을 통째로 뺐으면 뺀 것을 따른다.
        let whole = Edit { start: 0, end: said.len(), kind: Kind::Repair, text: String::new() };
        assert_eq!(merge(std::slice::from_ref(&whole), &one.said.as_ref().unwrap().fixes), [whole]);
    }

    #[test]
    fn what_was_kept_as_said_is_not_refined_again() {
        let mut one = segment("음 기한서는 네 시에 올려요.");
        one.use_said(true);
        fix(&mut one, "기한서", "기안서");
        assert_eq!(one.text, "음 기안서는 네 시에 올려요.");
        one.use_said(true);
        assert_eq!(one.text, "음 기한서는 네 시에 올려요.");
        one.use_said(false);
        assert_eq!(one.text, "음 기안서는 네 시에 올려요.");
    }

    #[test]
    fn a_place_that_is_not_in_the_text_is_refused() {
        let mut one = segment("기한서는 내일이에요.");
        let before = one.clone();
        for range in [1..3, 0..500, 500..501, 0..0, 0..9] {
            assert!(!apply(&mut one, range, "기한서"));
        }
        assert_eq!(one, before);
    }

    /// 어디를 어떤 차례로 고쳐도, 보이는 글은 그 자리를 그대로 바꾼 것이고 말한 그대로의 글은 남는다.
    #[test]
    fn fixing_an_amount_leaves_no_added_digit() {
        let mut one = segment("보증금은 천만 원이에요.");
        assert_eq!(one.text, "보증금은 1천만 원이에요.");
        fix(&mut one, "1천만", "2천만");
        assert_eq!(one.text, "보증금은 2천만 원이에요.");
        let again = |segment: &mut Segment| {
            let said = segment.said.clone().unwrap();
            segment.set_refined(refine(&said.text, &said.words, Some("ko"), Rules::ALL));
        };
        again(&mut one);
        assert_eq!(one.text, "보증금은 2천만 원이에요.");
        // 옆의 말을 고쳐도 끼워 넣은 글자와 앞에서 고친 것은 남는다.
        fix(&mut one, "원이에요", "원입니다");
        fix(&mut one, "보증금은", "전세금은");
        again(&mut one);
        assert_eq!(one.text, "전세금은 2천만 원입니다.");
        let mut digit = segment("보증금은 천만 원이에요.");
        fix(&mut digit, "1", "3");
        fix(&mut digit, "천만", "천오백만");
        again(&mut digit);
        assert_eq!(digit.text, "보증금은 3천오백만 원이에요.");
        digit.use_said(true);
        assert_eq!(digit.text, "보증금은 천만 원이에요.");
    }

    #[test]
    fn what_was_said_keeps_the_words_that_were_tidied_away() {
        let mut one = segment("음 보증금은 천만 원이에요.");
        assert_eq!(spoken(&one), None);
        assert!(!one.text.starts_with('음'));
        fix(&mut one, "보증금은", "전세금은");
        assert_eq!(spoken(&one).unwrap().0, "음 전세금은 천만 원이에요.");
    }

    #[test]
    fn any_place_can_be_fixed_in_any_order() {
        let mut seed = 7u32;
        let mut next = |most: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % most
        };
        let said = [
            include_str!("../tests/refine/ko.txt"),
            include_str!("../tests/refine/en.txt"),
            include_str!("../tests/refine/ko-unseen.txt"),
        ];
        let said: Vec<&str> =
            said.iter().flat_map(|text| text.lines()).filter_map(|line| line.strip_prefix("< ")).collect();
        assert!(said.len() > 100);
        for said in said {
            let fresh = segment(said);
            for turn in 0..20 {
                let mut one = fresh.clone();
                for _ in 0..5 {
                    let ends = one.text.char_indices().map(|(at, _)| at).chain([one.text.len()]);
                    // 반은 낱말의 경계에서만 고른다.
                    let edge = |&at: &usize| {
                        let (before, after) = one.text.split_at(at);
                        let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
                        turn % 2 == 0 || space(before.chars().next_back()) || space(after.chars().next())
                    };
                    let bounds: Vec<usize> = ends.filter(edge).collect();
                    let (a, b) = (bounds[next(bounds.len())], bounds[next(bounds.len())]);
                    let (range, text) = (a.min(b)..a.max(b), ["", "가", "나다 라", "x"][next(4)]);
                    let mut expected = one.text.clone();
                    expected.replace_range(range.clone(), text);
                    let before = one.clone();
                    if apply(&mut one, range.clone(), text) {
                        assert_eq!(one.text, expected, "{range:?} {text:?} in {before:?}");
                        let undone = undo(&one, &before, &one).unwrap();
                        assert_eq!((&undone.text, &undone.words), (&before.text, &before.words), "{range:?} {text:?}");
                    } else {
                        assert_eq!(one, before);
                    }
                }
                one.use_said(true);
                assert_eq!(one.text, said);
            }
        }
    }
}
