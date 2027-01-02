//! 사용자가 낱말 하나를 고쳤을 때, 같은 말이 비슷한 소리로 잘못 적힌 곳을 글 전체에서 찾는다.
//!
//! 이름이나 용어는 나올 때마다 다르게 틀린다. 사전으로 저절로 고칠 때는 소리가 같은 것만 보지만, 여기에서는 사용자가 목록을 보고 고르므로 소리가
//! 조금 다른 말과 짧은 말, 흔한 말도 찾는다. 대신 같은 말로 볼 만한 것만 처음부터 골라 둔다.

use std::{collections::HashMap, ops::Range};

use serde::{Deserialize, Serialize};

use crate::{
    dictionary::{Entry, can_be_heard, ends_word, is_common},
    fix,
    refine::words::{attaches, fit_josa, same_josa, split_josa},
    sound::{self, Syllable},
    state::{Segment, SegmentState},
};

/// 골라 두지 않은 모양은 이만큼까지만 보여 준다. 소리가 가까운 것부터다.
const MOST_UNSURE: usize = 8;

/// 띄어 적힌 말은 이만큼 더 다른 것으로 본다.
const PARTED: u32 = 1;

/// 글자 하나가 다른 영문 줄임말의 거리.
const NEAR_LETTERS: u32 = 2;

/// 이보다 짧은 말은 소리가 비슷한 다른 말이 많아, 고친 낱말과 똑같이 적힌 것과 소리가 같은 것만 골라 둔다.
const SHORT: usize = 3;

/// 잘못 적힌 모양 하나와 그 모양이 나온 곳.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alike {
    /// 조사를 뺀 글. 조사가 아닌 말이 붙어 있으면 다른 낱말일 수 있으므로 그 말까지 적는다.
    pub form: String,
    /// 처음부터 골라 둘지 여부.
    pub likely: bool,
    /// 글의 차례대로.
    pub places: Vec<Place>,
}

/// 잘못 적힌 곳 하나. 위치는 UTF-8 바이트로 센다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// 받은 글 가운데 몇 번째인지.
    pub text: usize,
    /// 잘못 적힌 말. 조사는 넣지 않는다.
    pub range: Range<usize>,
    /// 뒤에 붙은 조사의 끝. 없으면 `range`의 끝과 같다.
    pub end: usize,
}

impl Place {
    /// 이 자리의 말을 `right`로 바꿀 때 [`Self::range`]의 처음부터 [`Self::end`]까지에 넣을 글. 조사는 받침에 맞춘다.
    pub fn fixed(&self, text: &str, right: &str) -> String {
        let tail = &text[self.range.end..self.end];
        format!("{right}{}", fit_josa(right, tail).unwrap_or_else(|| tail.to_owned()))
    }
}

/// 고친 낱말과, 기록에서 그 낱말이 잘못 적힌 모양들. 화면이 고를 것을 보여 준다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub record: u64,
    pub wrong: String,
    pub right: String,
    /// 고친 낱말을 사전에 넣었는지 여부.
    pub listed: bool,
    /// `wrong`을 사전의 "잘못 인식되는 표기"로 넣어도 되는지 여부.
    pub listable: bool,
    pub forms: Vec<Form>,
}

/// 목록의 한 줄.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Form {
    pub form: String,
    pub likely: bool,
    /// 사전의 "잘못 인식되는 표기"로 넣어도 되는지 여부.
    pub listable: bool,
    pub count: usize,
    /// 처음 나온 곳의 앞과 뒤에 있는 글.
    pub before: String,
    pub after: String,
}

/// 앞과 뒤에 보여 주는 글의 길이(글자).
const AROUND: usize = 12;

/// 기록 `record`의 구간들에서 `wrong`이 잘못 적힌 모양들. 사전에 있는 다른 단어는 사용자가 맞다고 한 말이므로 골라 두지 않는다.
pub fn offer(record: u64, segments: &[Segment], (wrong, right): (&str, &str), listed: bool, known: &[Entry]) -> Offer {
    let texts = texts(segments);
    let form = |alike: Alike| {
        let (before, after) = around(&texts, &alike.places[0]);
        Form {
            likely: alike.likely && !known.iter().any(|entry| same_letters(&entry.word, &alike.form)),
            listable: can_be_heard(known, right, &alike.form),
            count: alike.places.len(),
            form: alike.form.clone(),
            before,
            after,
        }
    };
    let forms = find(&texts, wrong, right).into_iter().map(form).collect();
    let listable = can_be_heard(known, right, wrong);
    Offer { record, wrong: wrong.to_owned(), right: right.to_owned(), listed, listable, forms }
}

/// `place`의 앞과 뒤에 있는 글.
pub(crate) fn around(texts: &[&str], place: &Place) -> (String, String) {
    let (before, after) = (&texts[place.text][..place.range.start], &texts[place.text][place.range.end..]);
    let from = before.char_indices().rev().take(AROUND).last().map_or(before.len(), |(at, _)| at);
    let line = |text: &str| text.chars().map(|c| if c == '\n' { ' ' } else { c }).collect::<String>();
    (line(&before[from..]), line(&after.chars().take(AROUND).collect::<String>()))
}

/// 구간들에서 `forms`의 모양으로 잘못 적힌 곳을 모두 `right`로 고친다. 바뀐 구간과 그 자리, 고친 곳의 수를 돌려준다.
pub fn replace(segments: &[Segment], wrong: &str, right: &str, forms: &[String]) -> (Vec<(usize, Segment)>, usize) {
    let texts = texts(segments);
    let chosen = find(&texts, wrong, right).into_iter().filter(|alike| forms.contains(&alike.form));
    put(segments, chosen.flat_map(|alike| alike.places).collect(), right)
}

/// `places`의 말을 모두 `right`로 고친다. 바뀐 구간과 그 자리, 고친 곳의 수를 돌려준다.
pub(crate) fn put(segments: &[Segment], mut places: Vec<Place>, right: &str) -> (Vec<(usize, Segment)>, usize) {
    let texts = texts(segments);
    // 앞을 고치면 뒤의 자리가 밀리므로 뒤에서부터 고친다.
    places.sort_by_key(|place| (place.text, std::cmp::Reverse(place.range.start)));
    let mut changed: Vec<(usize, Segment)> = Vec::new();
    let mut count = 0;
    for place in places {
        if changed.last().is_none_or(|(at, _)| *at != place.text) {
            changed.push((place.text, segments[place.text].clone()));
        }
        let Some((_, segment)) = changed.last_mut() else { continue };
        let fixed = place.fixed(texts[place.text], right);
        count += usize::from(fix::apply(segment, place.range.start..place.end, &fixed));
    }
    (changed, count)
}

/// 구간마다의 글. 확정되지 않은 구간은 비워 둔다.
pub(crate) fn texts(segments: &[Segment]) -> Vec<&str> {
    segments.iter().map(|segment| if segment.state == SegmentState::Done { &*segment.text } else { "" }).collect()
}

/// 한자어로 읽는 수의 자릿수. "1천만"처럼 숫자 뒤에도 붙는다.
const PLACES: &str = "십백천만억조";
/// 한자어로 읽는 수.
const DIGITS: &str = "일이삼사오육륙칠팔구영공";
/// 고유어로 읽는 수. 앞에서부터 찾으므로 긴 것을 먼저 둔다.
const NATIVE: [&str; 27] = [
    "하나",
    "다섯",
    "여섯",
    "일곱",
    "여덟",
    "아홉",
    "스물",
    "스무",
    "서른",
    "마흔",
    "예순",
    "일흔",
    "여든",
    "아흔",
    "한",
    "두",
    "세",
    "네",
    "석",
    "넉",
    "둘",
    "셋",
    "넷",
    "열",
    "쉰",
    "대여섯",
    "두세",
];
/// 수 뒤에 붙는 단위.
const UNITS: [&str; 43] = [
    "원",
    "달러",
    "엔",
    "유로",
    "시",
    "분",
    "초",
    "년",
    "월",
    "일",
    "주",
    "달",
    "개",
    "명",
    "인",
    "살",
    "세",
    "번",
    "회",
    "차",
    "층",
    "장",
    "권",
    "병",
    "잔",
    "마리",
    "건",
    "곳",
    "군데",
    "가지",
    "배",
    "점",
    "위",
    "도",
    "쪽",
    "평",
    "톤",
    "킬로",
    "미터",
    "리터",
    "프로",
    "퍼센트",
    "%",
];

/// 숫자 뒤에 로마자로 적는 단위.
const LATIN_UNITS: [&str; 16] =
    ["g", "kg", "mg", "t", "m", "km", "cm", "mm", "ml", "mL", "L", "GB", "MB", "TB", "KB", "kWh"];

/// `word`의 맨 앞에 있는 수와 그 나머지. 수가 없으면 앞의 것이 비어 있다. `word`에는 띄어 쓴 곳이 없어야 한다.
fn leading_number(word: &str) -> (&str, &str) {
    let figures = word.starts_with(|c: char| c.is_ascii_digit());
    let part = |c: char| match c {
        ',' | '.' => figures,
        _ => PLACES.contains(c) || if figures { c.is_ascii_digit() } else { DIGITS.contains(c) },
    };
    let mut end = word.find(|c| !part(c)).unwrap_or(word.len());
    if end == 0 {
        while let Some(next) = NATIVE.iter().find(|name| word[end..].starts_with(*name)) {
            end += next.len();
        }
    }
    word.split_at(end)
}

/// "삼천만", "세 시", "십이월"처럼 한글로 적은 값인지 여부. 수 뒤에 단위나 조사만 있어야 한다. "구성"과 "이사장"은 아니다.
fn is_spelled_number(word: &str) -> bool {
    let (number, _) = leading_number(word);
    // "삼일이에요"의 "일"과 "이"처럼 단위와 조사의 글자가 수와 같을 수 있어 짧은 수부터 모두 본다.
    let mut ends = number.char_indices().map(|(at, c)| at + c.len_utf8());
    ends.any(|end| ends_word(&word[end..]) || UNITS.iter().any(|unit| word[end..].starts_with(unit)))
}

/// 낱말이 아니라 금액, 시각, 날짜 같은 수를 고친 것인지 여부.
///
/// "4대보혐"을 "4대보험"으로 고친 것처럼 수가 그대로면 이름을 고친 것이다. "이천"과 "오만"은 이름이나 낱말일 수도 있으므로, 한글로 적은 것은 앞뒤가
/// 모두 수일 때만 그렇게 본다.
fn changes_number(old: &str, new: &str) -> bool {
    let [old, new] = [old, new].map(|text| text.split_whitespace().collect::<String>());
    // "제3공장"처럼 같은 말 뒤에 수가 있으면 그 수부터 본다. "S25"처럼 로마자 뒤에 있으면 이름이다.
    let figure = |text: &str| text.find(|c: char| c.is_ascii_digit());
    let (old, new) = match (figure(&old), figure(&new)) {
        (Some(a), Some(b)) if old[..a] == new[..b] && !old[..a].contains(|c: char| c.is_ascii_alphabetic()) => {
            (&old[a..], &new[b..])
        }
        _ => (&*old, &*new),
    };
    let figures = [old, new].iter().any(|text| text.starts_with(|c: char| c.is_ascii_digit()));
    if !figures {
        return is_spelled_number(old) && is_spelled_number(new);
    }
    let ((a, _), (b, rest)) = (leading_number(old), leading_number(new));
    // "30km"를 "30kg"으로 고친 것도 값이 달라진다. "5G"와 "3M"은 이름이다.
    let latin = rest.find(|c: char| !c.is_ascii_alphabetic()).map_or(rest, |at| &rest[..at]);
    a != b || rest.is_empty() || LATIN_UNITS.contains(&latin) || UNITS.iter().any(|unit| rest.starts_with(unit))
}

/// `text`의 `range`를 `new`로 고칠 때, 고치기 전과 뒤의 낱말. 낱말의 일부만 고쳤으면 낱말 전체로 넓히고, 같은 조사는 뺀다. 낱말 하나를 고친 것으로
/// 볼 수 없으면 `None`이다. 금액이나 시각을 고친 것도 그렇다. 같은 숫자가 다른 곳에서는 맞을 수 있다.
pub fn pair(text: &str, range: Range<usize>, new: &str) -> Option<(String, String)> {
    /// 이름 하나로 볼 수 있는 가장 많은 낱말.
    const MOST: usize = 4;
    let old = text.get(range.clone())?;
    let start = text[..range.start]
        .rfind(char::is_whitespace)
        .map_or(0, |at| at + text[at..].chars().next().map_or(0, char::len_utf8));
    let end = text[range.end..].find(char::is_whitespace).map_or(text.len(), |at| range.end + at);
    // 고른 글의 끝이 띄어 쓴 곳이면 옆의 낱말은 고친 말이 아니다.
    let start = if old.starts_with(char::is_whitespace) { range.start } else { start };
    let end = if old.ends_with(char::is_whitespace) { range.end } else { end };
    let (before, after) = (&text[start..range.start], &text[range.end..end]);
    let (old, new) = (&text[start..end], format!("{before}{new}{after}"));
    let (mut old, mut new): (Vec<&str>, Vec<&str>) =
        (old.split_whitespace().collect(), new.split_whitespace().collect());
    while old.last().is_some_and(|last| new.last() == Some(last)) {
        old.pop();
        new.pop();
    }
    let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let (old, new) = (old[same..].join(" "), new[same..].join(" "));
    let bare = |text: &str| text.trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
    let (old, new) = (bare(&old), bare(&new));
    let whole = |text: &str| !text.is_empty() && text.split(' ').count() <= MOST;
    if !whole(&old) || !whole(&new) || old == new || changes_number(&old, &new) {
        return None;
    }
    let ((stem, josa), (new_stem, new_josa)) = (split_josa(&old), split_josa(&new));
    let long = |stem: &str| stem.chars().nth(1).is_some();
    if long(stem) && long(new_stem) && stem != new_stem && same_josa(josa) == same_josa(new_josa) {
        // 추천 단어를 고르면 조사의 앞에 칸이 남는다. "제미나이 로"
        return Some((stem.to_owned(), new_stem.trim_end().to_owned()));
    }
    // 조사를 빼고 고친 것이다. "한빛나"를 "한빛라"로 고친 것처럼 낱말의 끝이 조사와 같을 수 있으므로, 조사를 뺀 쪽이 더 가까울 때만 그렇게 본다.
    let far = |old: &str| sound_of(old).zip(sound_of(&new)).map(|(a, b)| sound::distance(&a, &b));
    let dropped = !josa.is_empty()
        && long(stem)
        && stem != new
        && match (far(stem), far(&old)) {
            (Some(stem), Some(whole)) => stem < whole,
            _ => sound_of(&new).is_none() && sound_of(stem).is_some(),
        };
    Some(if dropped { (stem.to_owned(), new) } else { (old, new) })
}

/// 띄어쓰기로 나뉜 말에서 앞뒤의 부호를 뺀 것.
struct Piece<'a> {
    start: usize,
    text: &'a str,
    /// 앞의 말과 이어진 것으로 볼 수 있는지 여부. 사이에 부호나 줄바꿈이 있으면 아니다.
    joins: bool,
}

/// 찾은 자리와 소리가 다른 정도.
struct Found {
    place: Place,
    form: String,
    distance: u32,
    likely: bool,
}

/// 찾는 말.
struct Target<'a> {
    wrong: &'a str,
    right: &'a str,
    /// 한글로만 된 말이면 그 소리.
    wrong_sound: Option<Vec<Syllable>>,
    right_sound: Option<Vec<Syllable>>,
}

/// `texts`에서 `wrong`이나 `right`와 소리가 비슷한 말을 모양마다 묶어 돌려준다. 골라 둘 것이 앞에 오고, 그 안에서는 많이 나온 것부터다.
///
/// `right`로 바르게 적힌 곳은 넣지 않는다. 한글이 아닌 말은 `wrong`과 똑같이 적힌 것만 찾는다.
pub fn find(texts: &[&str], wrong: &str, right: &str) -> Vec<Alike> {
    let (wrong, right) = (wrong.trim(), right.trim());
    if wrong.is_empty() || right.is_empty() || wrong == right {
        return Vec::new();
    }
    let target = Target { wrong, right, wrong_sound: sound_of(wrong), right_sound: sound_of(right) };
    let mut groups: Vec<(Alike, u32)> = Vec::new();
    let mut known: HashMap<String, usize> = HashMap::new();
    for (at, text) in texts.iter().enumerate() {
        for Found { place, form, distance, likely } in target.search(at, text) {
            let index = *known.entry(form.clone()).or_insert_with(|| {
                groups.push((Alike { form, likely, places: Vec::new() }, distance));
                groups.len() - 1
            });
            let (group, nearest) = &mut groups[index];
            // 같은 모양도 뒤에 붙은 말에 따라 다른 낱말일 수 있다. 하나라도 아니면 골라 두지 않는다.
            group.likely &= likely;
            *nearest = distance.min(*nearest);
            group.places.push(place);
        }
    }
    let count = |group: &Alike| std::cmp::Reverse(group.places.len());
    let (mut sure, mut unsure): (Vec<_>, Vec<_>) = groups.into_iter().partition(|(group, _)| group.likely);
    unsure.sort_by_key(|(group, distance)| (*distance, count(group)));
    unsure.truncate(MOST_UNSURE);
    sure.sort_by_key(|(group, distance)| (count(group), *distance));
    sure.into_iter().chain(unsure).map(|(group, _)| group).collect()
}

/// 띄어쓰기를 뺀 소리. 한글이 아닌 글자가 있으면 `None`이다.
fn sound_of(text: &str) -> Option<Vec<Syllable>> {
    sound::read(text.chars().filter(|c| !c.is_whitespace()))
}

fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut end = 0;
    let mut at = 0;
    while let Some(found) = text[at..].find(char::is_alphanumeric) {
        let start = at + found;
        let stop = text[start..].find(|c: char| !c.is_alphanumeric()).map_or(text.len(), |length| start + length);
        let between = &text[end..start];
        let joins = !pieces.is_empty() && between.chars().all(|c| c == ' ');
        pieces.push(Piece { start, text: &text[start..stop], joins });
        (end, at) = (stop, stop);
    }
    pieces
}

/// 글자마다의 자리와, 글의 끝.
fn bounds(text: &str) -> impl Iterator<Item = usize> {
    text.char_indices().map(|(at, _)| at).chain([text.len()])
}

impl Target<'_> {
    /// `text`에서 찾은 자리. 서로 겹치지 않고 앞에서부터 차례로 있다.
    fn search(&self, at: usize, text: &str) -> Vec<Found> {
        let pieces = pieces(text);
        let mut found: Vec<Found> = Vec::new();
        for first in 0..pieces.len() {
            let mut last = first;
            loop {
                self.weigh(at, text, &pieces[first..=last], &mut found);
                // 한 낱말이 세 조각보다 많이 나뉘어 적히는 일은 드물다.
                last += 1;
                let more = pieces.get(last).is_some_and(|piece| piece.joins);
                if !more || last - first > 2 + self.gaps() {
                    break;
                }
            }
        }
        // 소리가 가까운 것부터 자리를 준다. 바르게 적힌 곳도 자리를 차지해, 그 일부가 다른 말로 잡히지 않는다.
        found.sort_by_key(|found| (found.distance, found.place.range.start, std::cmp::Reverse(found.place.range.end)));
        let mut kept: Vec<Found> = Vec::new();
        for found in found {
            let apart = |other: &Found| {
                found.place.end <= other.place.range.start || other.place.end <= found.place.range.start
            };
            if kept.iter().all(apart) {
                kept.push(found);
            }
        }
        // "김영수 부장님"으로 고칠 때 "김영수 부장입니다"의 "김영수 부장"은 맞는 말이다.
        kept.retain(|found| {
            let form = &text[found.place.range.clone()];
            let begins = if self.right_sound.is_some() {
                starts_alike(self.right, form)
            } else {
                same_letters(self.right, form)
            };
            !begins || same_letters(form, self.wrong) && !same_letters(form, self.right)
        });
        kept.sort_by_key(|found| found.place.range.start);
        kept
    }

    /// 고친 낱말에서 띄어 쓴 곳의 수.
    fn gaps(&self) -> usize {
        self.right.split_whitespace().count() - 1
    }

    /// `pieces`를 이은 말의 앞부분이 찾는 말인지 보고 `found`에 넣는다. 마지막 조각에서는 뒤에 붙은 조사를 뺀다.
    fn weigh(&self, at: usize, text: &str, pieces: &[Piece], found: &mut Vec<Found>) {
        let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else { return };
        for cut in bounds(last.text).skip(1) {
            let range = first.start..last.start + cut;
            let (form, rest) = (&text[range.clone()], &last.text[cut..]);
            let Some((distance, likely)) = self.judge(form, rest, pieces) else { continue };
            // 조사가 아닌 말이 이어지면 그 말은 바꾸지 않는다.
            let ends = attaches(form, rest, false);
            let end = if ends { range.end + rest.len() } else { range.end };
            let form = if ends { form.to_owned() } else { format!("{form}{rest}") };
            found.push(Found { place: Place { text: at, range, end }, form, distance, likely });
        }
    }

    /// 뒤에 `rest`가 붙은 `form`이 찾는 말로 볼 만하면, 소리가 다른 정도와 골라 둘지 여부.
    fn judge(&self, form: &str, rest: &str, pieces: &[Piece]) -> Option<(u32, bool)> {
        let ends = rest.is_empty() || attaches(form, rest, false);
        if same_letters(form, self.right) {
            // "ABCDE"의 "ABCD"는 바르게 적힌 것이 아니다.
            let whole = !rest.starts_with(|c: char| c.is_ascii_alphanumeric());
            return whole.then_some((0, false));
        }
        let same = same_letters(form, self.wrong);
        let heard = sound_of(form);
        let (Some(heard), Some(sound)) = (heard, self.right_sound.as_ref().or(self.wrong_sound.as_ref())) else {
            // 영문 줄임말은 소리 대신 글자로 본다. 한 글자만 달라도 다른 말일 수 있어 골라 두지 않는다.
            let near = !same && ends && pieces.len() == 1 && one_letter_apart(form, self.right);
            return if near { Some((NEAR_LETTERS, false)) } else { (same && ends).then_some((0, true)) };
        };
        let length = sound.len();
        if !same && heard.len().abs_diff(length) > 1 {
            return None;
        }
        let parted = (pieces.len() - 1).abs_diff(self.gaps()) as u32 * PARTED;
        let distance = sound::distance(&heard, sound) + parted;
        // 고치기 전의 모양과 비슷한 것도 같은 말을 잘못 들은 것일 수 있다.
        let beside = self.wrong_sound.as_ref().map(|wrong| sound::distance(&heard, wrong) + parted);
        let nearest = distance.min(beside.map_or(distance, |beside| beside + 1));
        let (most, sure) = limits(length);
        if !same && nearest > most {
            return None;
        }
        // 조사가 아닌 말이 이어지면 다른 낱말의 앞부분일 수 있다. 붙여 쓴 것이면 거의 같은 소리여야 한다.
        if !ends && (length < SHORT || nearest > sure / 2) {
            return None;
        }
        // 띄어 적힌 말은 앞뒤가 저마다 다른 낱말일 때가 많다.
        let common = || {
            let (stem, josa) = split_josa(form);
            is_common(&form.replace(' ', ""))
                // 목록에는 한 글자 낱말이 없다. "안에서"
                || !josa.is_empty() && (stem.chars().nth(1).is_none() || is_common(stem))
                || !rest.is_empty() && is_common(&format!("{form}{rest}"))
        };
        let loose = parted > 0 && pieces.iter().any(|piece| is_common(piece.text));
        // 방금 틀렸다고 고친 모양 그대로면, 짧지 않은 한 흔한 낱말이어도 같은 말이다.
        let likely =
            if same && length >= SHORT { ends } else { ends && !loose && (same || distance <= sure) && !common() };
        Some((if same { 0 } else { nearest }, likely))
    }
}

/// 음절이 `length`개인 말에서, 목록에 넣는 가장 먼 소리와 골라 두는 가장 먼 소리.
pub(crate) fn limits(length: usize) -> (u32, u32) {
    let length = length as u32;
    match length {
        0..=1 => (0, 0),
        2 => (2, 0),
        _ => (length * 2 + 1, length * 4 / 3),
    }
}

/// 띄어쓰기와 대소문자를 뺀 글자.
fn letters(text: &str) -> impl Iterator<Item = char> {
    text.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase)
}

/// 띄어쓰기와 대소문자만 다르거나 같은 말인지 여부.
fn same_letters(a: &str, b: &str) -> bool {
    letters(a).eq(letters(b))
}

/// `text`가 `start`로 시작하거나 같은지 여부. 띄어쓰기와 대소문자는 보지 않는다.
fn starts_alike(text: &str, start: &str) -> bool {
    let mut rest = letters(text);
    letters(start).all(|letter| rest.next() == Some(letter))
}

/// 로마자와 숫자로 된 말이 글자 하나만 바뀌거나 빠지거나 더해졌는지 여부. 둘 다 대문자가 들어 있어야 한다. "is", "it" 같은 외국어 낱말은
/// 줄임말이 아니다.
fn one_letter_apart(form: &str, right: &str) -> bool {
    let spelled =
        |text: &str| text.chars().all(|c| c.is_ascii_alphanumeric()) && text.chars().any(|c| c.is_ascii_uppercase());
    let (a, b) = (form.as_bytes(), right.as_bytes());
    if !spelled(form) || !spelled(right) || a.len() < 2 || b.len() < SHORT || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let same = |x: &u8, y: &u8| x.eq_ignore_ascii_case(y);
    let front = a.iter().zip(b).take_while(|(x, y)| same(x, y)).count();
    let most = a.len().min(b.len()) - front.min(a.len().min(b.len()));
    let back = a.iter().rev().zip(b.iter().rev()).take(most).take_while(|(x, y)| same(x, y)).count();
    a.len().max(b.len()) - front - back == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_fixed_only_where_it_was_chosen() {
        for (text, old, new) in [
            ("보증금은 1천만 원이에요. 월세는 1천만 원이 아니에요.", "1천만", "2천만"),
            ("가격은 35,000원이에요.", "35,000원이에요.", "45,000원이에요."),
            ("3시에 봐요. 3시요.", "3시에", "4시에"),
            ("약 30%예요.", "30%예요", "40%예요"),
            ("삼천 원이에요.", "삼천", "3천"),
            ("삼천 원이에요.", "삼천 원", "3,000원"),
            ("보증금은 삼천만 원이에요. 삼천만 원이요.", "삼천만", "이천만"),
            ("오만을 냈어요.", "오만을", "육만을"),
            ("세 시에 봐요. 세 시요.", "세 시에", "네 시에"),
            ("세 시에 봐요.", "세", "네"),
            ("열두 시예요.", "열두", "열한"),
            ("12월 3일에 봐요. 3일이요.", "12월 3일에", "12월 4일에"),
            ("12월 28일에 봐요.", "12월", "11월"),
            ("십이월 삼일이에요. 삼일이요.", "십이월 삼일", "십이월 사일"),
            ("십이월 삼일이에요.", "십이월", "십일월"),
            ("이십 프로예요.", "이십 프로", "삼십 프로"),
            ("다섯 명이 와요.", "다섯", "여섯"),
            ("제3공장이에요.", "제3공장", "제4공장"),
            ("2호선을 타요.", "2호선을", "3호선을"),
            ("30kg이에요. 30kg이요.", "30kg", "40kg"),
            ("1.5km를 걸어요.", "1.5km를", "2.5km를"),
            ("30km예요.", "30km", "30kg"),
            ("1천만 원이에요.", "1천만", "이천만"),
        ] {
            let start = text.find(old).unwrap();
            let pair = pair(text, start..start + old.len(), new);
            let found = pair.as_ref().map(|(wrong, right)| found(&[text], wrong, right));
            assert_eq!((pair, found), (None, None), "{text} {old} {new}");
        }
        // 숫자로 시작하는 이름과 숫자가 뒤에 있는 이름은 낱말이다.
        for (old, new) in [
            ("5C로", "5G로"),
            ("S24를", "S25를"),
            ("3N에서", "3M에서"),
            ("4대보혐을", "4대보험을"),
            ("2호신을", "2호선을"),
            ("이천에서", "인천에서"),
            ("인천에서", "이천에서"),
            ("요만한", "오만한"),
            ("구상을", "구성을"),
            ("사장님이", "차장님이"),
            ("이사장이", "김사장이"),
            ("일정울", "일정을"),
            ("한빛나", "한빛라"),
            ("세미냐", "세미나"),
            ("네이바", "네이버"),
        ] {
            let text = format!("{old} 그래요.");
            assert!(pair(&text, 0..old.len(), new).is_some(), "{old} {new}");
        }
    }

    /// 찾은 모양과 나온 횟수. 골라 둔 것 앞에는 `v`를 적는다.
    fn found(texts: &[&str], wrong: &str, right: &str) -> Vec<String> {
        let mark = |alike: &Alike| if alike.likely { "v" } else { " " };
        let found = find(texts, wrong, right);
        found.iter().map(|alike| format!("{} {} {}", mark(alike), alike.form, alike.places.len())).collect()
    }

    fn fixed(text: &str, wrong: &str, right: &str) -> String {
        let found = find(&[text], wrong, right).into_iter().filter(|alike| alike.likely);
        let mut places: Vec<Place> = found.flat_map(|alike| alike.places).collect();
        places.sort_by_key(|place| std::cmp::Reverse(place.range.start));
        let mut fixed = text.to_owned();
        for place in places {
            fixed.replace_range(place.range.start..place.end, &place.fixed(text, right));
        }
        fixed
    }

    #[test]
    fn every_way_the_word_was_misheard_is_found() {
        let texts = [
            "그 기한서는 내일 올릴게요. 기안소를 먼저 봐 주세요.",
            "기안서 양식이 바뀌었어요. 기안소에 도장이 없고 기한소도 비었어요.",
            "귀안서 말고 기안소만 있으면 돼요. 기한을 넘기지 마세요.",
        ];
        assert_eq!(
            found(&texts, "기한서", "기안서"),
            ["v 기안소 3", "v 기한서 1", "v 귀안서 1", "v 기한소 1", "  기한 1"]
        );
    }

    #[test]
    fn particles_follow_the_new_word() {
        assert_eq!(fixed("귀안은 내일이고 귀안을 내면", "귀안", "기안서"), "기안서는 내일이고 기안서를 내면");
        assert_eq!(fixed("누리마루로 갔다가 누리마를 봤어", "누리마", "누리관"), "누리마루로 갔다가 누리관을 봤어");
        assert_eq!(fixed("이팽이 좋아. 이팽으로 가자.", "이팽", "이펭제"), "이펭제가 좋아. 이펭제로 가자.");
    }

    #[test]
    fn a_word_written_apart_is_found() {
        assert_eq!(found(&["기 안소를 봐 주세요."], "기한서", "기안서"), ["v 기 안소 1"]);
        assert_eq!(found(&["누리 마로 가요. 누리마루는 넓어요."], "누리마로", "누리마루"), ["v 누리 마로 1"]);
        // 고친 말이 두 낱말이면 붙여 적힌 것도 찾는다.
        assert_eq!(
            found(&["한빛 광잔에서 봐. 한빛광잔이야."], "한빛 광잔", "한빛 광장"),
            ["v 한빛 광잔 1", "v 한빛광잔 1"]
        );
        // 부호나 줄을 넘어서는 잇지 않는다.
        assert!(found(&["기. 안소를", "기\n안소를"], "기한서", "기안서").is_empty());
    }

    #[test]
    fn common_and_short_words_are_shown_but_not_chosen() {
        assert_eq!(found(&["결제를 올렸고 결제는 카드로 했어."], "결제", "결재"), ["  결제 2"]);
        assert_eq!(found(&["다온이 왔어. 다운이랑 다옴이 갔어."], "다운", "다온"), ["v 다운 1", "  다옴 1"]);
    }

    fn segments(texts: &[&str]) -> Vec<Segment> {
        let segment = |(id, text): (usize, &&str)| Segment {
            id: id as i32,
            state: SegmentState::Done,
            text: (*text).to_owned(),
            ..Segment::default()
        };
        texts.iter().enumerate().map(segment).collect()
    }

    #[test]
    fn only_the_chosen_forms_are_replaced() {
        let mut segments = segments(&["기안소는 어디 있어? 기한소를 봐.", "내일 봐요.", "귀안서랑 기안소야."]);
        segments[2].state = SegmentState::Done;
        let offered = offer(7, &segments, ("기한서", "기안서"), false, &[]);
        let forms: Vec<_> = offered.forms.iter().map(|form| (form.form.as_str(), form.count, form.likely)).collect();
        assert_eq!(forms, [("기안소", 2, true), ("귀안서", 1, true), ("기한소", 1, true)]);
        assert_eq!((offered.forms[0].before.as_str(), offered.forms[0].after.as_str()), ("", "는 어디 있어? 기한소"));

        // 사전에 있는 단어는 맞는 말일 수 있다.
        let known = [Entry { word: "귀안서".to_owned(), heard: Vec::new() }];
        let offered = offer(7, &segments, ("기한서", "기안서"), false, &known);
        assert!(offered.forms.iter().all(|form| form.likely == (form.form != "귀안서")));

        let (changed, count) = replace(&segments, "기한서", "기안서", &["기안소".to_owned(), "귀안서".to_owned()]);
        assert_eq!(count, 3);
        let texts: Vec<_> = changed.iter().map(|(at, segment)| (*at, segment.text.as_str())).collect();
        assert_eq!(texts, [(0, "기안서는 어디 있어? 기한소를 봐."), (2, "기안서랑 기안서야.")]);
        for (at, segment) in &changed {
            assert_eq!(segment.said(), segments[*at].text);
        }
        assert_eq!(replace(&segments, "기한서", "기안서", &[]), (Vec::new(), 0));
        // 확정되지 않은 구간은 고치지 않는다.
        segments[0].state = SegmentState::Queued;
        assert_eq!(replace(&segments, "기한서", "기안서", &["기안소".to_owned()]).1, 1);
    }

    #[test]
    fn the_fixed_word_is_told_apart_from_what_is_around_it() {
        let pair = |text: &str, old: &str, new: &str| {
            let start = text.find(old).unwrap();
            super::pair(text, start..start + old.len(), new).map(|(old, new)| format!("{old}>{new}"))
        };
        let text = "그 기한서는 내일, 한빛 광잔에서 봐요.";
        for (old, new, expected) in [
            ("기한서", "기안서", Some("기한서>기안서")),
            ("한", "안", Some("기한서>기안서")),
            ("기한서는", "기안서는", Some("기한서>기안서")),
            ("기한서는", "품의안은", Some("기한서>품의안")),
            ("그 기한서는 내일,", "그 기안서는 내일,", Some("기한서>기안서")),
            ("한빛 광잔", "한빛 광장", Some("광잔>광장")),
            ("내일", "모레", Some("내일>모레")),
            ("기한서는", "기안서", Some("기한서>기안서")),
            ("기한서는", "Gianseo", Some("기한서>Gianseo")),
            ("그 ", "", None),
            ("그 기한서는 내일, 한빛 광잔에서 봐요.", "가 나 다 라 마", None),
        ] {
            assert_eq!(pair(text, old, new).as_deref(), expected, "{old} {new}");
        }
    }

    #[test]
    fn the_very_form_that_was_fixed_is_chosen_even_if_it_is_a_common_word() {
        // "고속도"와 "도로"처럼 목록에 있는 말이어도, 고친 모양 그대로면 같은 실수다.
        let common = "운동장";
        assert!(is_common(common));
        assert_eq!(found(&["운동장은 넓어. 운동장에서 봐."], common, "운봉장"), ["v 운동장 2"]);
        assert_eq!(found(&["결제가 늦었어."], "결제", "결재"), ["  결제 1"]);
    }

    #[test]
    fn a_common_word_with_its_particle_is_not_chosen() {
        let texts = ["집에서 봐. 지베사는 어디야?"];
        assert_eq!(found(&texts, "지베사", "지베서"), ["v 지베사 1", "  집에서 1"]);
    }

    #[test]
    fn the_beginning_of_the_right_word_is_not_a_mistake() {
        let texts = ["김영스 부장님이 왔어요. 저는 김영수 부장입니다. 김영서 부장님이죠?"];
        assert_eq!(found(&texts, "김영스 부장님", "김영수 부장님"), ["v 김영스 부장님 1", "v 김영서 부장님 1"]);
        // 짧게 적힌 것을 고쳤으면 그 모양을 찾는다.
        assert_eq!(found(&["도담에서 봐."], "도담", "도담동"), ["v 도담 1"]);
    }

    #[test]
    fn an_abbreviation_with_one_letter_wrong_is_shown() {
        let texts = ["ABXD를 켜. ABC도 켜. ABCDE랑 XYCD는 꺼. ABCD는 좋아. aback은 뭐야?"];
        assert_eq!(found(&texts, "AVCD", "ABCD"), ["  ABXD 1", "  ABC 1", "  ABCDE 1"]);
        assert_eq!(found(&["PQ를 켜고 PQS는 꺼. is it on?"], "PRR", "PQR"), ["  PQ 1", "  PQS 1"]);
    }

    #[test]
    fn a_title_stuck_to_the_name_is_found() {
        assert_eq!(found(&["김인사님이 오셨어요."], "김 의사님", "김 이사님"), ["v 김인사님 1"]);
    }

    #[test]
    fn the_end_of_a_name_is_not_taken_for_a_particle() {
        assert_eq!(pair("한빛나 왔어?", 0.."한빛나".len(), "한빛라"), Some(("한빛나".to_owned(), "한빛라".to_owned())));
    }

    #[test]
    fn words_that_only_look_a_little_alike_are_left_out() {
        assert!(found(&["기간이 길어서 기차를 탔고 귀가가 늦었어요."], "기한서", "기안서").is_empty());
        assert!(found(&["기안서를 냈고 기안서는 통과했어요."], "기한서", "기안서").is_empty());
        assert!(found(&["아무거나"], "기안서", "기안서").is_empty());
        assert!(found(&["아무거나"], "", "기안서").is_empty());
    }

    #[test]
    fn a_word_that_is_not_hangul_is_found_by_how_it_was_misheard() {
        let texts = ["버버팀으로 적었어. 버바팀이 좋아. verbatin은 뭐야? Verbatim 써 봐."];
        assert_eq!(found(&texts, "버버팀", "Verbatim"), ["v 버버팀 1", "v 버바팀 1"]);
        assert_eq!(found(&texts, "verbatin", "Verbatim"), ["v verbatin 1"]);
        assert_eq!(fixed("verbatin은 뭐야?", "verbatin", "Verbatim"), "Verbatim은 뭐야?");
    }

    #[test]
    fn places_never_overlap_and_point_at_the_form() {
        let texts = ["기한서기안소를 기한서기한소기한서", "기 한 소 기한소 서기 한서"];
        let mut places: Vec<_> = find(&texts, "기한서", "기안서")
            .into_iter()
            .flat_map(|a| a.places.into_iter().map(move |place| (a.form.clone(), place)))
            .collect();
        places.sort_by_key(|(_, place)| (place.text, place.range.start));
        assert!(!places.is_empty());
        for (form, place) in &places {
            assert!(form.starts_with(&texts[place.text][place.range.clone()]), "{form} {place:?}");
        }
        for pair in places.windows(2) {
            let [(_, a), (_, b)] = pair else { unreachable!() };
            assert!(a.text != b.text || a.end <= b.range.start, "{a:?} {b:?}");
        }
    }
}
