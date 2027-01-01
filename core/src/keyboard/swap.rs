//! 입력란에 있는 글의 일부를 바꾸는 방법.
//!
//! 지우기와 넣기를 따로 하면 안 된다. 글이 바뀔 때마다 스스로 글을 다시 넣는 앱에서는 지운 순간 입력란과의 연결이 바뀌어, 뒤에 보낸
//! 글이 버려진다. 바꿀 범위를 선택하고 새 글을 넣으면 글은 한 번만 바뀐다.

use std::ops::Range;

use super::BEFORE;

/// 고칠 글이 있는 곳.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// 커서의 바로 앞. 방금 받아썼거나 고친 글이다.
    Behind,
    /// 선택한 범위.
    Selected,
}

/// 한 번에 읽은 입력란의 글과 선택한 범위. 길이와 자리는 모두 UTF-16 단위다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    text: Vec<u16>,
    /// `text`가 입력란의 글에서 시작하는 자리. 앱은 긴 글의 일부만 알려 줄 수 있다.
    offset: usize,
    selected: Range<usize>,
}

impl Seen {
    /// Android의 `ExtractedText`를 읽는다. 자리가 맞지 않으면 `None`이다.
    pub fn new(text: &str, offset: i32, start: i32, end: i32) -> Option<Self> {
        let text: Vec<u16> = text.encode_utf16().collect();
        let [offset, start, end] = [offset, start, end].map(|at| usize::try_from(at).ok());
        let (start, end) = (start?.min(end?), start?.max(end?));
        (end <= text.len()).then_some(Self { text, offset: offset?, selected: start..end })
    }

    /// 알려 준 글.
    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    /// 선택한 범위의 끝. 선택하지 않았으면 커서의 자리다.
    pub fn cursor(&self) -> i32 {
        self.at(self.selected.end)
    }

    /// `expected`에서 고른 글과 같은 글이 같은 자리에서 골라졌는지 여부. 앱이 글의 일부만 알려 주면 겹치는 곳만 견준다.
    fn agrees(&self, expected: &Self) -> bool {
        let [start, end] = [expected.offset + expected.selected.start, expected.offset + expected.selected.end];
        let last = |seen: &Self| seen.offset + seen.text.len();
        // 겹치는 곳이 없으면 뒤집힌 범위가 된다.
        let both = self.offset.max(expected.offset)..last(self).min(last(expected)).min(end);
        let part = |seen: &Self| seen.text[both.start - seen.offset..both.end - seen.offset].to_vec();
        // 고른 글의 뒤는 앞서 넣은 글 때문에 줄바꿈의 수가 다를 수 있어 보지 않는다. 비운 칸에서도 처음과 끝은 고를 수 있다. 그 옆에 글이 있었으면 지금도 있어야 한다.
        let beside = (self.offset < start || expected.offset == start) && (last(self) > end || last(expected) == end);
        both.start <= both.end && self.selects([start, end]) && beside && part(self) == part(expected)
    }

    /// 입력란의 `[처음, 끝]`이 골라져 있는지 여부.
    ///
    /// 웹의 편집기는 줄의 맨 앞을 앞줄의 끝으로 알려 주기도 한다. 화면에서 다른 자리지만, 사이에 줄바꿈뿐이면 같은 자리로 본다.
    fn selects(&self, [start, end]: [usize; 2]) -> bool {
        if start != end && self.selected.is_empty() {
            // 고른 글은 줄바꿈만이 아니므로([`difference`]), 고르지 않은 것이다.
            return false;
        }
        let near = |at: usize, wanted: usize| {
            let (first, last) = (at.min(wanted), at.max(wanted));
            let between = first.checked_sub(self.offset).and_then(|first| self.text.get(first..last - self.offset));
            between.is_some_and(|between| between.iter().all(|unit| *unit == BREAK))
        };
        near(self.offset + self.selected.start, start) && near(self.offset + self.selected.end, end)
    }

    /// 커서가 `text`의 끝보다 그 줄바꿈의 수만큼까지 앞에 있으면, 그 끝의 자리.
    fn end_of(&self, text: &str) -> Option<i32> {
        let Range { start, end } = self.selected;
        let breaks = text.chars().filter(|c| *c == '\n').count();
        let ends = |at: &usize| {
            self.text.get(..*at).is_some_and(|head| ending(&String::from_utf16_lossy(head), text).is_some())
        };
        let at = (end..=end + breaks).find(ends)?;
        (start == end && at != end).then(|| self.at(at))
    }

    /// 읽은 글의 `at`까지 바꾼 글일 때, 그 뒤까지 알려 주었는지 여부. 커서가 앞에 있으면 앱이 거기까지만 알려 주어 뒤의 글이 더 있을 수 있다.
    fn reaches(&self, at: usize) -> bool {
        self.text.len() > at || self.selected.end >= at
    }

    /// 앞에 `head`가 있던 자리의 `from`을 `to`로 바꾼 뒤, 새 글의 처음이 보이지 않아도 커서 앞뒤에 보이는 글로 찾은 새 글의 끝.
    ///
    /// 커서는 그 끝이나 조금 앞에 있다. 줄바꿈을 더 세는 편집기는 넣은 글의 길이만큼만 커서를 옮기고, 끝의 글자가 같으면 그 앞까지만 바꾼다.
    /// 보이는 글이 바꾸기 전의 글로도 읽히면 알 수 없다.
    fn tail_of(&self, head: &[u16], [from, to]: [&str; 2], tail: &[u16]) -> Option<usize> {
        let Range { start, end } = self.selected;
        let [was, now] = [from, to].map(|text| [head, &text.encode_utf16().collect::<Vec<_>>()].concat());
        let ends = |at: &usize| {
            let (before, rest) = self.text.split_at(*at);
            ends_alike(before, &now) && !ends_alike(before, &was) && goes_on(rest, tail)
        };
        (start == end).then(|| (end..=self.text.len().min(end + units(to))).find(ends)).flatten()
    }

    /// 입력란에서의 자리.
    pub fn at(&self, at: usize) -> i32 {
        i32::try_from(self.offset + at).unwrap_or(i32::MAX)
    }
}

/// `from`을 `to`로 바꾸는 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swap {
    pub place: Place,
    pub from: String,
    pub to: String,
    /// `from`이 끝나야 하는 자리(UTF-16). 되돌릴 때 쓴다. 같은 글이 다른 자리에도 있을 수 있다.
    pub end: Option<i32>,
    /// `from`의 앞에 있어야 하는 글. [`BEFORE`]까지다. 읽지 못했으면 `None`.
    pub before: Option<String>,
}

/// 글을 바꿀 입력란.
pub trait Paper {
    type Error;
    /// 글과 고른 범위를 읽는다. 앱이 알려 주지 않으면 `None`이다.
    fn seen(&mut self) -> Result<Option<Seen>, Self::Error>;
    /// `[처음, 끝]`을 고른다. 둘이 같으면 커서를 그 자리에 둔다.
    fn select(&mut self, range: [i32; 2]) -> Result<(), Self::Error>;
    /// 고른 글을 `text`로 바꾼다.
    /// 바꾸는 글의 한 조각일 수 있으므로, 커서 앞의 마지막 글자로 기억하지 않는다.
    fn commit(&mut self, text: &str) -> Result<(), Self::Error>;
    /// 밑줄을 `[처음, 끝]`으로 옮긴다. 글은 그대로다.
    fn underline(&mut self, range: [i32; 2]) -> Result<(), Self::Error>;
    /// 여기부터 [`Self::end`]까지 한 일은 앱에 한 번에 보인다. 묶은 일을 끝날 때 몰아서 하는 앱이 있으므로 그 사이에는 읽지 않는다.
    fn begin(&mut self) -> Result<(), Self::Error>;
    fn end(&mut self) -> Result<(), Self::Error>;
}

/// [`Swap::put`]의 결과. 자리는 커서를 둔 곳이다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Put {
    /// 새 글이 들어간 것을 읽어서 확인했다. 글은 다시 읽은 것이고 줄바꿈의 수가 넣은 글과 다를 수 있다.
    Whole(i32, String),
    /// 들어갔는지 읽지 못했다. 바꿀 글이 골라진 채 남아 있을 수 있으므로, 입력란을 다시 읽을 수 있을 때 [`Left::settle`]로 마무리한다.
    Unsure(i32, Box<Left>),
    /// 바꿀 글이 제자리에 없어 바꾸지 않았다.
    Moved,
    /// 앱이 입력란을 알려 주지 않아 바꾸지 않았다.
    Unanswered,
    /// 앱이 새 글을 받지 않았다. 원래의 글이 있고 커서는 그 뒤에 있다.
    Refused,
    /// 새 글이 다 들어가지 않아 원래의 글로 되돌렸다. 글자 수를 제한하는 칸이다. 짧은 글이면 들어갈 수 있다.
    Cut,
    /// 바꾸는 사이에 앱이 칸을 비웠다. 글을 보냈을 수 있어 원래의 글을 다시 넣지 않았다.
    Gone,
}

/// 끝까지 확인하지 못한 채 두고 온 입력란.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    from: String,
    to: String,
    /// 바꿀 글이 시작하는 자리.
    start: i32,
    /// 고른 범위와, 그 범위에 글을 넣었으면 커서가 있을 자리. 연결이 어디에서 끊겼는지는 알 수 없으므로 모두 적는다.
    spots: Vec<[i32; 2]>,
    /// 바꿀 글의 앞과 뒤에 있던 글.
    head: Vec<u16>,
    tail: Vec<u16>,
    /// 처음에 있던 글. 새 글이 다 들어가지 않으면 이것으로 되돌린다.
    was: String,
    /// 나머지 줄을 이어 바꾸거나 되돌린 횟수.
    tries: u8,
}

/// 이어서 하는 가장 많은 횟수. 커서만 옮겨도 입력란을 다시 여는 앱에서 끝없이 되풀이하지 않게 한다.
const MOST_TRIES: u8 = 40;

impl Left {
    /// 앞에 있던 글이 그대로 있으면, 바꾸던 자리와 거기에서 시작하는 글. 다른 칸이면 `None`이다.
    fn place<'a>(&self, seen: &'a Seen) -> Option<(usize, &'a [u16])> {
        let start = usize::try_from(self.start).ok()?.checked_sub(seen.offset)?;
        let (head, there) = seen.text.split_at_checked(start)?;
        // 앱이 글의 일부만 알려 주면 읽은 만큼만 견준다.
        let same = head.iter().rev().zip(self.head.iter().rev()).all(|(a, b)| a == b);
        same.then_some((start, there))
    }

    /// 다시 읽은 입력란 `seen`에 맞춰, 두고 온 것을 마무리한다. 두고 온 커서나 선택이 그대로 있었는지와, 또 끊겼으면 남은 것을 돌려준다.
    ///
    /// 글이 모두 바뀌었거나 그대로면 커서를 그 끝에 둔다. 여러 줄 가운데 일부만 바뀌었으면 나머지를 바꾸고, 새 글이 잘렸으면 처음의 글로
    /// 되돌린다. 바꾸던 자리에 커서가 없으면 그 사이에 사용자가 손을 댄 것이므로 아무것도 하지 않는다.
    pub fn settle<P: Paper>(mut self, paper: &mut P, seen: &Seen) -> Result<(bool, Option<Self>), P::Error> {
        let Some((start, there)) = self.place(seen) else { return self.settle_by_tail(paper, seen) };
        let swap = |from: &str, to: &str, end: Option<i32>| Swap {
            place: Place::Behind,
            from: from.to_owned(),
            to: to.to_owned(),
            end,
            before: None,
        };
        let Some(found) = swap(&self.from, &self.to, None).found(there, &self.tail) else {
            return self.settle_by_tail(paper, seen);
        };
        let (length, to) = match found {
            // 이어서 하던 것이면 하나도 바뀌지 않은 글도 처음의 글이 아니다.
            There::Old(length) if self.tries > 0 => (length, Some(&self.to)),
            There::Whole(length) | There::Old(length) => (length, None),
            There::Half(length) => (length, Some(&self.to)),
            There::Cut(length, _) => (length, Some(&self.was)),
        };
        // 잘린 글을 넣은 뒤의 커서는 그 끝에 있다.
        let at_cut = matches!(found, There::Cut(_, at) if seen.selected == (start + at..start + at));
        if !at_cut
            && !self.spots.iter().any(|spot| seen.selects(spot.map(|at| usize::try_from(at).unwrap_or_default())))
        {
            return Ok((false, None));
        }
        let end = seen.at(start + length);
        if seen.selected != (start + length..start + length) {
            paper.select([end; 2])?;
            if !seen.reaches(start + length) {
                // 뒤의 글까지 읽고 다시 정한다.
                self.spots.push([end; 2]);
                let Some(again) = paper.seen()? else { return Ok((true, Some(self))) };
                let left = if again.cursor() == end { self.settle(paper, &again)?.1 } else { None };
                return Ok((true, left));
            }
            if !seen.selected.is_empty() && paper.seen()?.is_none() {
                // 푸는 사이에 또 끊겼으면 골라진 채 남아 있을 수 있다.
                return Ok((true, Some(self)));
            }
        }
        let Some(to) = to.filter(|_| self.tries < MOST_TRIES) else { return Ok((true, None)) };
        let now = String::from_utf16_lossy(&there[..length]);
        let mut put = swap(&now, to, Some(end)).put(paper)?;
        if matches!(put, Put::Cut | Put::Refused) && *to != self.was {
            // 나머지 줄이 들어가지 않으면 이미 바꾼 줄도 되돌린다.
            put = swap(&now, &self.was, None).put(paper)?;
        }
        let left = match put {
            Put::Unsure(_, left) => Some(Self { was: self.was, tries: self.tries + 1, ..*left }),
            // 시작하기 전에 또 끊겼다. 다음에 다시 한다.
            Put::Unanswered => {
                self.spots.push([end; 2]);
                Some(Self { tries: self.tries + 1, ..self })
            }
            _ => None,
        };
        Ok((true, left))
    }

    /// 앱이 글의 일부만 알려 주어 바꾸던 자리가 보이지 않으면, 커서 가까이에 보이는 새 글의 끝에 커서를 둔다.
    fn settle_by_tail<P: Paper>(mut self, paper: &mut P, seen: &Seen) -> Result<(bool, Option<Self>), P::Error> {
        let ours = self.spots.iter().any(|spot| seen.selects(spot.map(|at| usize::try_from(at).unwrap_or_default())));
        if ours && !seen.selected.is_empty() {
            // 바꾸려고 고른 채 끊겼다. 그대로 두면 다음에 넣는 글이 그것을 덮는다. 푼 뒤에 다시 읽어 정한다.
            paper.select([seen.cursor(); 2])?;
            self.tries += 1;
            let left = match paper.seen()? {
                Some(again) if again.selected.is_empty() => self.settle_by_tail(paper, &again)?.1,
                None if self.tries < MOST_TRIES => Some(self),
                _ => None,
            };
            return Ok((true, left));
        }
        // 되풀이되는 글이 잘리면 잘린 끝도 새 글의 끝과 같다.
        let ends =
            |at: &usize| ours && usize::try_from(seen.at(*at) - self.start).is_ok_and(|at| at >= units(&self.to));
        if let Some(at) = seen.tail_of(&self.head, [&self.from, &self.to], &self.tail).filter(ends) {
            if seen.selected.end != at {
                paper.select([seen.at(at); 2])?;
            }
            return Ok((true, None));
        }
        Ok(match self.take_out_cut(paper, seen)? {
            Some(done) => (done, None),
            None if self.tries < MOST_TRIES => (true, Some(Self { tries: self.tries + 1, ..self })),
            None => (true, None),
        })
    }

    /// 바꾸던 자리가 보이지 않아도 커서 앞의 글이 잘린 새 글이면, 그것을 골라 읽어 보고 처음의 글로 되돌린다. 되돌렸는지를 돌려준다.
    ///
    /// 앱이 답하지 않으면 `None`이다. 고른 채 남아 있을 수 있으므로 [`Self::settle`]로 마무리해야 한다.
    fn take_out_cut<P: Paper>(&mut self, paper: &mut P, seen: &Seen) -> Result<Option<bool>, P::Error> {
        let to: Vec<u16> = self.to.encode_utf16().collect();
        let before = &seen.text[..seen.selected.end];
        let cut = |size: usize| ends_alike(before, &[&self.head, &to[..size]].concat());
        if !seen.selected.is_empty() || !(ALIKE..to.len()).any(cut) {
            return Ok(Some(false));
        }
        // 고른 글이 새 글의 앞부분이고 바로 뒤에 원래 있던 글이 이어질 때만 되돌린다. 사용자가 새 글의 가운데로 커서를 옮겼을 수 있다.
        let chosen = [self.start, seen.cursor()];
        self.spots.extend([chosen, [chosen[1]; 2]]);
        paper.select(chosen)?;
        let Some(now) = paper.seen()? else { return Ok(None) };
        // 되풀이되는 글은 여러 곳에서 잘린 것처럼 보이므로, 길이는 고른 글을 보고 안다.
        let chosen_text = &now.text[now.selected.clone()];
        let part = |size| match_lines(&to[..size], chosen_text).is_some_and(|places| places[size] == chosen_text.len());
        let whole = now.at(now.selected.start) == chosen[0]
            && now.cursor() == chosen[1]
            && goes_on(&now.text[now.selected.end..], &self.tail)
            && (ALIKE..to.len()).any(part);
        if !whole {
            paper.select([chosen[1]; 2])?;
            return Ok(Some(false));
        }
        paper.commit(&self.was)?;
        if paper.seen()?.is_none() {
            // 넣기 직전에 끊겼으면 잘린 글이 골라진 채 남아 있다. 이제부터 할 일은 잘린 글을 처음의 글로 바꾸는 것이다.
            self.from = String::from_utf16_lossy(&now.text[now.selected]);
            self.to = self.was.clone();
            self.spots.push([self.start + i32::try_from(units(&self.was)).unwrap_or_default(); 2]);
            self.tries += 1;
            return Ok(None);
        }
        Ok(Some(true))
    }
}

/// [`ends_alike`]가 같은 글로 보는 데 필요한, 줄바꿈이 아닌 글의 길이(UTF-16).
const ALIKE: usize = 8;

/// 바꾸던 자리에 지금 있는 글. 길이는 읽은 글에서 센 것이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum There {
    /// 새 글.
    Whole(usize),
    /// 바꾸기 전의 글.
    Old(usize),
    /// 여러 줄 가운데 뒤의 몇 줄만 바뀐 글.
    Half(usize),
    /// 넣다가 잘린 글과, 넣은 것이 끝나는 자리.
    Cut(usize, usize),
}

impl There {
    fn length(self) -> usize {
        match self {
            Self::Whole(length) | Self::Old(length) | Self::Half(length) | Self::Cut(length, _) => length,
        }
    }
}

/// 바꾼 뒤의 입력란.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Landed {
    /// 새 글이 이 범위에 들어갔다.
    Whole(Range<usize>),
    /// 바뀐 것이 없다. 앱이 글을 받지 않았거나 아직 반영하지 않았다.
    Untouched,
    /// 앱이 글을 받지 않았거나 잘랐다. 이 범위를 원래의 글로 바꾸면 되돌아온다. 뒤의 것은 글이 다 들어가지 않은 것인지 여부다.
    Broken(Range<usize>, bool),
    /// 앱이 글을 보내고 칸을 비웠다. 이 범위는 비운 칸에 들어간 새 글의 조각이다.
    Gone(Range<usize>),
    /// 바꾼 글로 보이지만 앱이 여기까지만 알려 주어, 뒤의 글이 더 있는지 알 수 없다.
    Short(usize),
    /// 둘레의 글까지 바뀌어 어디를 고쳐야 할지 알 수 없다.
    Unknown,
}

impl Swap {
    /// `from`이 시작하는 자리. 그 글이 제자리에 없으면 `None`이다.
    pub fn locate(&self, seen: &Seen) -> Option<usize> {
        let from: Vec<u16> = self.from.encode_utf16().collect();
        let Range { start, end } = seen.selected;
        if self.end.is_some_and(|known| known != seen.at(end)) {
            return None;
        }
        let from_start = match self.place {
            // 선택한 글이 있으면 넣는 글이 그것을 덮는다.
            Place::Behind => (start == end && seen.text[..start].ends_with(&from)).then(|| start - from.len()),
            Place::Selected => (seen.text[start..end] == from).then_some(start),
        }?;
        // 듣는 동안 커서를 같은 낱말의 뒤로 옮겼을 수 있다.
        let head = String::from_utf16_lossy(&seen.text[from_start.saturating_sub(BEFORE)..from_start]);
        // 앱이 앞의 글을 그보다 짧게 알려 주면 읽은 만큼만 견준다. 읽은 것이 없으면 자리를 알 때만 믿는다.
        let short = seen.offset > 0 && from_start < BEFORE && (!head.is_empty() || self.end.is_some());
        let stands = |before: &String| follows(&head, before) || short && before.ends_with(&head);
        self.before.as_ref().is_none_or(stands).then_some(from_start)
    }

    /// 커서 앞의 글 `head`에 바꿀 글이 그대로 있는지 여부. `head`는 바꿀 글보다 [`BEFORE`]만큼 더 읽는다.
    pub fn stands(&self, head: &str) -> bool {
        let rest = head.strip_suffix(self.from.as_str());
        rest.is_some_and(|rest| self.before.as_ref().is_none_or(|before| follows(rest, before)))
    }

    /// 바꿀 범위와 새 글. 뒤에서부터 차례로 있다. 바뀌지 않는 앞뒤는 넣지 않아 서식을 남긴다.
    ///
    /// 웹의 편집기는 줄바꿈을 다시 넣으면 문단을 더 나누므로, 줄의 수가 같으면 줄마다 따로 바꾼다.
    pub fn edits(&self) -> Vec<(Range<usize>, String)> {
        let (old, new): (Vec<_>, Vec<_>) = (self.from.split('\n').collect(), self.to.split('\n').collect());
        // 줄바꿈을 둘로 읽어 주는 칸에서는 빈 줄이 읽혀 줄의 수가 우연히 같을 수 있다. 빈 줄의 자리까지 같아야 같은 줄끼리 짝이 맞는다.
        let paired = |(old, new): (&&str, &&str)| old.is_empty() == new.is_empty();
        if old.len() != new.len() || !old.iter().zip(&new).all(paired) {
            return vec![around_breaks(&self.from, &self.to)];
        }
        let mut at = 0;
        let mut edits = Vec::new();
        for (old, new) in old.into_iter().zip(new) {
            if old != new {
                let (range, text) = difference(old, new);
                edits.push((at + range.start..at + range.end, text));
            }
            at += units(old) + 1;
        }
        edits.reverse();
        edits
    }

    /// 입력란의 글을 바꾸고 커서를 그 뒤에 둔다. 새 글이 그대로 들어가지 않았으면 원래의 글로 되돌린다.
    ///
    /// 읽고 넣는 사이에 앱이 글을 보내거나 손가락이 커서를 옮길 수 있고, 고르라는 말을 듣지 않는 앱도 있다. 바꿀 글이 정말 골라졌는지 넣기
    /// 직전에 읽어서 본다.
    pub fn put<P: Paper>(&self, paper: &mut P) -> Result<Put, P::Error> {
        let Some(before) = paper.seen()? else { return Ok(Put::Unanswered) };
        match self.as_read(&before) {
            Some(swap) => swap.put_on(paper, before),
            None => self.put_on(paper, before),
        }
    }

    /// `from`이 줄바꿈의 수만 다르게 읽히면 읽은 모양으로 맞춘 것. 줄마다 문단으로 나누는 웹의 편집기는 줄바꿈 하나를 둘로 읽어 준다.
    fn as_read(&self, seen: &Seen) -> Option<Self> {
        let Range { start, end } = seen.selected;
        if self.place != Place::Behind || start != end || self.locate(seen).is_some() {
            return None;
        }
        let head = String::from_utf16_lossy(&seen.text[..start]);
        let from = ending(&head, &self.from).filter(|from| *from != self.from)?;
        // 줄의 수가 그대로면 줄마다 따로 바꾸게, 새 글의 줄바꿈도 읽은 만큼 둔다.
        let breaks = |text: &str| -> Vec<String> {
            text.split(|c| c != '\n').filter(|run| !run.is_empty()).map(str::to_owned).collect()
        };
        let lines: Vec<&str> = self.to.split('\n').filter(|line| !line.is_empty()).collect();
        let (read, wanted) = (breaks(from), breaks(&self.to));
        let to = if read.len() == wanted.len() && lines.len() == read.len() + usize::from(!self.to.starts_with('\n')) {
            let lead = self.to.starts_with('\n');
            let mut runs = read.into_iter();
            let first = if lead { runs.next().unwrap_or_default() } else { String::new() };
            lines.into_iter().fold(first, |text, line| text + line + &runs.next().unwrap_or_default())
        } else {
            self.to.clone()
        };
        Some(Self { from: from.to_owned(), to, ..self.clone() })
    }

    /// 읽은 입력란 `before`에서 바꾼다.
    fn put_on<P: Paper>(&self, paper: &mut P, before: Seen) -> Result<Put, P::Error> {
        let Some(start) = self.locate(&before) else { return Ok(Put::Moved) };
        let end = |text: &str| before.at(start + units(text));
        let mut expected = before.clone();
        let mut left = Left {
            from: self.from.clone(),
            to: self.to.clone(),
            start: before.at(start),
            // 아무것도 고르지 못한 채 끊겼으면 처음의 자리에 있다.
            spots: vec![[before.at(before.selected.start), before.cursor()]],
            head: before.text[..start].to_vec(),
            tail: before.text[start + units(&self.from)..].to_vec(),
            was: self.from.clone(),
            tries: 0,
        };
        // 바꿀 글을 고르지 못해 멈췄으면 그때 읽은 것.
        let mut halted = None;
        let mut untouched = true;
        let mut edits = self.edits().into_iter().peekable();
        while let Some((range, text)) = edits.next() {
            expected.selected = start + range.start..start + range.end;
            let chosen = [expected.selected.start, expected.selected.end].map(|at| expected.at(at));
            left.spots.extend([chosen, [expected.at(expected.selected.start + units(&text)); 2]]);
            paper.select(chosen)?;
            let seen = paper.seen()?;
            if !seen.as_ref().is_some_and(|seen| seen.agrees(&expected)) {
                if seen.is_none() {
                    // 앱이 멈췄다. 고르라는 말은 이미 보냈으므로 그대로 두면 뒤에 넣는 글이 고른 글을 덮는다. 앱은 받은 차례대로 하므로 커서를 글의
                    // 끝에 두라는 말을 이어 보낸다.
                    let end = expected.at(expected.text.len() - left.tail.len());
                    paper.select([end; 2])?;
                    left.spots.push([end; 2]);
                }
                halted = Some(seen);
                break;
            }
            paper.begin()?;
            paper.commit(&text)?;
            if edits.peek().is_none() {
                paper.select([end(&self.to); 2])?;
            }
            paper.end()?;
            untouched = false;
            expected.text.splice(expected.selected.clone(), text.encode_utf16());
        }
        let stopped = halted.is_some();
        // 글이 바뀔 때 앱이 입력란을 다시 열면 이 연결로는 읽지 못한다.
        let Some(after) = halted.map_or_else(|| paper.seen(), Ok)? else {
            return Ok(Put::Unsure(end(&self.to), Box::new(left)));
        };
        let mut after = after;
        // 앱이 입력란의 글을 모두 알려 주는지 여부. 커서를 옮겨도 읽은 글이 같으면 안다.
        let mut all = false;
        let mut landed = self.landed(start, &before, &after, all);
        // 글의 일부만 알려 주는 앱에서 커서가 옮겨졌으면 다른 곳을 읽은 것이다. 새 글의 끝으로 옮겨 다시 읽는다. 앱이 글을 잘랐으면 그 자리가
        // 없어 커서가 옮겨지지 않으므로, 다시 읽어도 잘린 글이다.
        let away = after.selected.clone();
        let back = [after.at(away.start), after.at(away.end)];
        let left_alone = back == [end(&self.to); 2];
        let mut returned = false;
        for _ in 0..2 {
            let at = match landed {
                Landed::Whole(_) => break,
                _ if stopped && untouched => break,
                Landed::Short(at) => after.at(at),
                _ => end(&self.to),
            };
            if after.selected.is_empty() && after.cursor() == at {
                break;
            }
            paper.select([at; 2])?;
            let Some(again) = paper.seen()? else { return Ok(Put::Unsure(end(&self.to), Box::new(left))) };
            all |= after.selected != again.selected && after.offset == again.offset && after.text == again.text;
            (landed, after) = (self.landed(start, &before, &again, all), again);
            returned = !left_alone && after.cursor() == at;
        }
        if !stopped
            && matches!(landed, Landed::Unknown | Landed::Short(_))
            && let Some(at) = after.tail_of(&left.head, [&self.from, &self.to], &left.tail)
            // 되풀이되는 글이 잘리면 잘린 끝도 새 글의 끝과 같다.
            && after.at(at) >= end(&self.to)
        {
            let actual = after.at(at);
            if returned {
                paper.select(back)?;
            } else if after.cursor() != actual {
                paper.select([actual; 2])?;
            }
            return Ok(Put::Whole(actual, self.to.clone()));
        }
        if !stopped && !returned && matches!(landed, Landed::Unknown | Landed::Short(_)) {
            match left.take_out_cut(paper, &after)? {
                Some(true) => return Ok(Put::Cut),
                Some(false) => {}
                None => return Ok(Put::Unsure(end(&self.to), Box::new(left))),
            }
        }
        returned &= matches!(landed, Landed::Whole(_) | Landed::Unknown | Landed::Short(_));
        if returned {
            // 사용자가 옮긴 커서는 그대로 둔다.
            paper.select(back)?;
        }
        let mut refused = Put::Refused;
        match landed {
            Landed::Whole(range) => {
                let actual = after.at(range.end);
                // 줄바꿈이 더 읽히는 칸에서는 커서를 둔 자리가 글의 끝이 아니다. 사용자가 옮긴 커서는 그대로 둔다.
                if !returned
                    && actual != end(&self.to)
                    && after.selected == (after.selected.end..after.selected.end)
                    && after.cursor() == end(&self.to)
                {
                    paper.select([actual; 2])?;
                }
                return Ok(Put::Whole(actual, String::from_utf16_lossy(&after.text[range])));
            }
            Landed::Unknown | Landed::Short(_) if stopped && untouched => return Ok(Put::Moved),
            Landed::Unknown | Landed::Short(_) => return Ok(Put::Unsure(end(&self.to), Box::new(left))),
            Landed::Untouched if stopped && after.selected == before.selected => {
                // 고르라는 말을 듣지 않는 앱이다. 늦게 듣는 앱이면 바꿀 글이 골라진 채 남으므로 처음에 골라져 있던 대로 돌려놓는다.
                paper.select([before.at(before.selected.start), before.cursor()])?;
                return Ok(Put::Refused);
            }
            // 사용자가 커서를 옮겼으면 그대로 둔다.
            Landed::Untouched if stopped => return Ok(Put::Moved),
            Landed::Untouched => {}
            // 아무것도 넣지 않았으면, 넣다가 잘린 글처럼 보여도 사용자나 앱이 고친 글이다.
            Landed::Broken(..) if stopped && untouched => return Ok(Put::Moved),
            Landed::Gone(range) if stopped && untouched && !range.is_empty() => return Ok(Put::Moved),
            Landed::Gone(range) => {
                if !range.is_empty() {
                    put_over(paper, &after, range, "")?;
                }
                return Ok(Put::Gone);
            }
            Landed::Broken(range, cut) => {
                // 달라진 곳만 바꾼다. 웹의 편집기는 읽은 줄바꿈을 다시 넣으면 문단을 더 나눈다.
                let now = String::from_utf16_lossy(&after.text[range.clone()]);
                let (part, text) = difference(&now, &self.from);
                let part = range.start + part.start..range.start + part.end;
                // 되돌리는 사이에 끊기면 고른 채 남는다.
                left.spots.push([after.at(part.start), after.at(part.end)]);
                if !put_over(paper, &after, part, &text)? {
                    return Ok(Put::Unsure(end(&self.to), Box::new(left)));
                }
                refused = if cut { Put::Cut } else { Put::Refused };
            }
        }
        paper.select([end(&self.from); 2])?;
        Ok(refused)
    }

    /// 바꾸기 전의 글 `before`의 `start`에서 바꾼 뒤, 다시 읽은 글 `after`를 견준다. `all`은 앱이 글을 모두 알려 주는 것을 아는지 여부다.
    fn landed(&self, start: usize, before: &Seen, after: &Seen, all: bool) -> Landed {
        let (head, tail) = (&before.text[..start], &before.text[start + units(&self.from)..]);
        let around = after.offset == before.offset
            && after.text.len() >= head.len() + tail.len()
            && after.text.starts_with(head)
            && after.text.ends_with(tail);
        if around && after.text == before.text {
            return Landed::Untouched;
        }
        let to: Vec<u16> = self.to.encode_utf16().collect();
        let whole = [head, &to, tail].concat();
        if after.offset == before.offset
            && let Some(places) = match_lines(&whole, &after.text)
            && after.text[places[whole.len()]..].iter().all(|unit| *unit == BREAK)
        {
            return Landed::Whole(places[start]..places[start + to.len()]);
        }
        if after.offset == 0 && self.is_cleared(&after.text) {
            return Landed::Gone(0..after.text.len());
        }
        // 줄바꿈을 버리거나 띄어쓰기로 바꾸는 칸이면 나머지 글자는 모두 있다.
        let bare = |text: &[u16]| String::from_utf16_lossy(text).split_whitespace().collect::<String>();
        // 커서가 옮겨지면 앱이 알려 주는 범위도 옮겨진다. 입력란에서의 자리로 맞춰 견준다.
        let (first, at) = (before.offset.max(after.offset), before.offset + start);
        if at >= after.offset
            && (at > first || head.is_empty())
            && let Some(there) = after.text.get(at - after.offset..)
            && after.text[first - after.offset..at - after.offset] == head[first - before.offset..]
        {
            let from = at - after.offset;
            match self.found(there, tail) {
                Some(found) if !all && !after.reaches(from + found.length()) => {
                    return Landed::Short(from + found.length());
                }
                Some(There::Whole(length)) => return Landed::Whole(from..from + length),
                Some(There::Old(_)) => return Landed::Untouched,
                Some(There::Half(length)) => return Landed::Broken(from..from + length, false),
                Some(There::Cut(length, _)) => {
                    let range = from..from + length;
                    let cut = bare(&after.text[range.clone()]) != bare(&to);
                    return Landed::Broken(range, cut);
                }
                None => {}
            }
        }
        let beside = !head.is_empty() || !tail.is_empty();
        if around && (beside || self.keeps(&after.text)) {
            let range = start..after.text.len() - tail.len();
            let cut = bare(&after.text[range.clone()]) != bare(&to);
            return Landed::Broken(range, cut);
        }
        Landed::Unknown
    }

    /// 바꾸던 자리에서 시작하는 글 `there`가 어디까지 바뀐 것인지 찾는다. `tail`은 바꿀 글의 뒤에 있던 글이다.
    fn found(&self, there: &[u16], tail: &[u16]) -> Option<There> {
        let places =
            |text: &[u16]| match_lines(text, there).filter(|places| goes_on(&there[places[text.len()]..], tail));
        let length = |text: &[u16]| places(text).map(|places| places[text.len()]);
        let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        if let Some(length) = length(&utf16(&self.to)) {
            return Some(There::Whole(length));
        }
        let mut text = utf16(&self.from);
        if let Some(length) = length(&text) {
            return Some(There::Old(length));
        }
        // 줄바꿈까지 들어가고 잘렸으면 뒤의 글의 줄바꿈과 이어진다. 그 수까지 견줘야 넣은 줄바꿈을 뒤의 글로 보지 않는다.
        let exact = |text: &[u16]| {
            let rest = there.strip_prefix(text).filter(|_| tail.starts_with(&[BREAK]))?;
            rest.starts_with(tail).then(|| (0..=text.len()).collect::<Vec<_>>())
        };
        let mut cut = None;
        // 뒤의 줄부터 바꾼다.
        for (range, new) in self.edits() {
            let new = utf16(&new);
            let short = |size: usize| [&text[..range.start], &new[..size], &text[range.end..]].concat();
            let find = |places: &dyn Fn(&[u16]) -> Option<Vec<usize>>| {
                (0..new.len()).rev().find_map(|size| {
                    let text = short(size);
                    places(&text).map(|places| There::Cut(places[text.len()], places[range.start + size]))
                })
            };
            cut = cut.or_else(|| find(&exact)).or_else(|| find(&places));
            text.splice(range, new);
            if let Some(length) = length(&text) {
                return Some(There::Half(length));
            }
        }
        cut
    }

    /// 바꾼 자리의 글 `after`에, 바꾸지 않은 앞이나 뒤의 글이 남아 있는지 여부. 모두 바꿨으면 알 수 없으므로 참이다.
    fn keeps(&self, after: &[u16]) -> bool {
        let from: Vec<u16> = self.from.encode_utf16().collect();
        let edits = self.edits();
        let head = edits.last().map_or(0, |(range, _)| range.start);
        let tail = edits.first().map_or(from.len(), |(range, _)| range.end);
        let (head, tail) = (&from[..head], &from[tail..]);
        head.is_empty() && tail.is_empty()
            || !head.is_empty() && after.starts_with(head)
            || !tail.is_empty() && after.ends_with(tail)
    }

    /// 바꾸는 사이에 앱이 칸을 비운 뒤의 글인지 여부. 비운 칸에는 바꿀 자리가 없어 그 뒤에 넣은 글만 차례로 이어져 있다.
    fn is_cleared(&self, after: &[u16]) -> bool {
        let texts: Vec<Vec<u16>> = self.edits().into_iter().map(|(_, text)| text.encode_utf16().collect()).collect();
        (0..=texts.len()).any(|sent| (sent..=texts.len()).any(|last| texts[sent..last].concat() == after))
    }
}

const BREAK: u16 = b'\n' as u16;

/// 바꾼 글의 뒤에서 읽은 `rest`가 바꾸기 전에 뒤에 있던 글 `tail`인지 여부. 앱이 글의 일부만 알려 주면 어느 쪽이든 먼저 끝날 수 있고, 끝에
/// 줄바꿈이 더 읽히는 앱도 있다.
fn goes_on(rest: &[u16], tail: &[u16]) -> bool {
    match rest.strip_prefix(tail) {
        Some(more) => !tail.is_empty() || more.iter().all(|unit| *unit == BREAK),
        None => !rest.is_empty() && tail.starts_with(rest),
    }
}

/// `seen`이 `text`로 시작하면, `text`의 자리마다 `seen`에서 맞는 자리. 마지막은 `text`가 끝나는 자리다.
///
/// 웹의 편집기는 줄을 문단으로 나누므로 줄바꿈 하나가 여럿으로 읽히거나 여럿이 하나로 읽힌다. 이어진 줄바꿈은 몇 개든 같다고 본다.
fn match_lines(text: &[u16], seen: &[u16]) -> Option<Vec<usize>> {
    let breaks = |units: &[u16]| units.iter().take_while(|unit| **unit == BREAK).count();
    let mut places = Vec::with_capacity(text.len() + 1);
    let mut at = 0;
    while places.len() < text.len() {
        let (rest, there) = (&text[places.len()..], &seen[at..]);
        let (wanted, found) = (breaks(rest), breaks(there));
        if wanted == 0 {
            if there.first() != rest.first() {
                return None;
            }
            places.push(at);
            at += 1;
            continue;
        }
        if found == 0 {
            return None;
        }
        places.extend((0..wanted).map(|i| at + i.min(found)));
        at += found;
    }
    places.push(at);
    Some(places)
}

/// `seen`과 `text`를 끝에서부터 견줘, 어느 한쪽이 끝날 때까지 같은지 여부. 이어진 줄바꿈은 몇 개든 같다고 본다. `text`의 처음까지 보이지
/// 않으면 [`ALIKE`]보다 짧은 글은 믿지 않는다.
fn ends_alike(seen: &[u16], text: &[u16]) -> bool {
    let breaks = |units: &[u16]| units.iter().rev().take_while(|unit| **unit == BREAK).count();
    let (mut seen, mut text, mut same) = (seen, text, 0);
    loop {
        let (Some((a, before_a)), Some((b, before_b))) = (seen.split_last(), text.split_last()) else {
            return text.is_empty() || same >= ALIKE;
        };
        if a != b {
            return false;
        }
        if *a == BREAK {
            (seen, text) = (&seen[..seen.len() - breaks(seen)], &text[..text.len() - breaks(text)]);
        } else {
            (seen, text, same) = (before_a, before_b, same + 1);
        }
    }
}

/// 커서 앞의 글 `head`가 `text`로 끝나면 그 부분. 줄바꿈의 수는 다를 수 있다.
pub fn ending<'a>(head: &'a str, text: &str) -> Option<&'a str> {
    let [back, wanted] = [head, text].map(|text| {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        units.reverse();
        units
    });
    let length = *match_lines(&wanted, &back)?.last()?;
    let mut rest = length;
    let at = head.char_indices().rev().find_map(|(at, c)| {
        rest = rest.checked_sub(c.len_utf16())?;
        (rest == 0).then_some(at)
    });
    Some(&head[at.unwrap_or(head.len())..])
}

/// 방금 넣은 `text`의 끝보다 커서가 앞에 있으면 그 끝으로 옮긴다.
///
/// 줄마다 문단으로 나누는 웹의 편집기는 줄바꿈을 더 세면서 커서는 넣은 글의 길이만큼만 옮긴다. 그대로 두면 다음 글이 마지막 글자의 앞에
/// 들어간다. 밑줄 친 글이 있는 동안에는 부르지 않는다. 커서를 옮기면 조합이 끝날 수 있다. 앱이 답하지 않았으면 `false`다.
pub fn reach_end<P: Paper>(paper: &mut P, text: &str) -> Result<bool, P::Error> {
    let Some(seen) = paper.seen()? else { return Ok(false) };
    if let Some(end) = seen.end_of(text) {
        paper.select([end; 2])?;
    }
    Ok(true)
}

/// 커서 바로 앞의 글이 `text`면 그 글을 고른다. 다른 글이거나 앱이 고르지 않으면 거짓을, 읽지 못했으면 `None`을 돌려준다.
///
/// 고른 뒤에 읽지 못한 것도 `None`이다. 앱이 멈춘 것이지 다른 글이 있는 것이 아니다. 거짓을 돌려주면 부르는 쪽이 지우고 나서 넣는데, 글이 바뀔 때마다
/// 입력란을 다시 여는 앱에서는 지운 뒤에 넣은 글이 버려진다.
///
/// `before`는 방금 읽은 커서 앞의 글이다. 자리를 읽으며 그 글이 그대로인지 다시 보고 고른 뒤에도 확인하므로, 앱이 글의 모양을 바꿨거나 그사이에
/// 커서가 옮겨졌으면 다른 글을 고르지 않는다.
pub fn pick_behind<P: Paper>(paper: &mut P, before: &str, text: &str) -> Result<Option<bool>, P::Error> {
    let Some(seen) = paper.seen()? else { return Ok(None) };
    let head = String::from_utf16_lossy(&seen.text[..seen.selected.end]);
    // 앱이 글의 일부만 알려 주면 겹치는 만큼만 견준다.
    let same = seen.selected.is_empty() && (head.ends_with(before) || before.ends_with(&head) && !head.is_empty());
    let Some(there) = ending(before, text).filter(|there| same && !there.is_empty()) else { return Ok(Some(false)) };
    let end = seen.cursor();
    let start = end - i32::try_from(units(there)).unwrap_or(end);
    paper.select([start, end])?;
    let picked = paper.seen()?.map(|now| [now.at(now.selected.start), now.at(now.selected.end)] == [start, end]);
    if picked != Some(true) {
        // 늦게 반영하는 앱이면 골라진 채 남는다.
        paper.select([end; 2])?;
    }
    Ok(picked)
}

/// 커서 바로 앞의 글이 `text`면 그 글에만 밑줄을 치고 `true`를 돌려준다. 읽지 못했거나 다른 글이면 아무것도 하지 않는다.
pub fn underline_behind<P: Paper>(paper: &mut P, text: &str) -> Result<bool, P::Error> {
    let Some(seen) = paper.seen()?.filter(|seen| seen.selected.is_empty()) else { return Ok(false) };
    let head = String::from_utf16_lossy(&seen.text[..seen.selected.end]);
    let Some(there) = ending(&head, text).filter(|there| !there.is_empty()) else { return Ok(false) };
    let end = seen.cursor();
    paper.underline([end - i32::try_from(units(there)).unwrap_or(end), end])?;
    Ok(true)
}

/// 방금 넣은 밑줄 친 글 `text`의 끝보다 커서가 앞에 있는 편집기에서는, 마지막 줄에만 밑줄을 두고 커서를 그 끝으로 옮긴다. 옮겼으면 `true`다.
///
/// 줄바꿈을 더 세는 편집기는 밑줄의 끝도 앞에 둔다. 그대로 두면 다음에 바꿀 때 끝 글자가 빠져 새 글의 뒤에 남는다.
pub fn underline_last_line<P: Paper>(paper: &mut P, text: &str) -> Result<bool, P::Error> {
    let last = text.rsplit('\n').next().unwrap_or_default().encode_utf16().count() as i32;
    let Some(end) = paper.seen()?.and_then(|seen| seen.end_of(text)).filter(|_| last > 0) else { return Ok(false) };
    paper.underline([end - last, end])?;
    paper.select([end; 2])?;
    Ok(true)
}

/// `seen`의 `range`를 `text`로 바꾼다. 그 글을 고르지 못했으면 바꾸지 않고 `false`를 돌려준다.
fn put_over<P: Paper>(paper: &mut P, seen: &Seen, range: Range<usize>, text: &str) -> Result<bool, P::Error> {
    let expected = Seen { selected: range, ..seen.clone() };
    // 손가락이 커서를 옮겼으면 한 번 더 고른다.
    for _ in 0..2 {
        paper.select([expected.at(expected.selected.start), expected.at(expected.selected.end)])?;
        if paper.seen()?.is_some_and(|now| now.agrees(&expected)) {
            return paper.commit(text).map(|()| true);
        }
    }
    // 늦게 반영하는 앱이면 골라진 채 남는다.
    paper.select([expected.cursor(); 2])?;
    Ok(false)
}

/// 커서 앞에서 읽은 글 `head`가 전에 읽은 글 `before`와 같은 자리의 것인지 여부. 둘 다 [`BEFORE`] 안팎까지 읽은 것이다.
///
/// 앞의 글이 그보다 짧으면 입력란의 처음부터 읽은 것이므로 같아야 한다. 같은 낱말이 다른 자리에도 있을 수 있다.
pub fn follows(head: &str, before: &str) -> bool {
    // 반쪽만 읽은 이모지. 그 앞에 글이 더 있다.
    let [cut_head, cut_before] = [head, before].map(|text| text.trim_start_matches('\u{fffd}'));
    let more = units(before) >= BEFORE || cut_before != before;
    head == before || more && !cut_before.is_empty() && cut_head.ends_with(cut_before)
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// [`difference`]와 같지만, 이어진 줄바꿈의 가운데에서 나누지 않는다. 줄바꿈 하나를 둘로 읽어 주는 칸에 하나만 남기면 줄 사이가 달라진다.
fn around_breaks(from: &str, to: &str) -> (Range<usize>, String) {
    let (range, _) = difference(from, to);
    let [from, to] = [from, to].map(|text| text.encode_utf16().collect::<Vec<_>>());
    let inside = |at: usize| at > 0 && from[at - 1] == BREAK && from.get(at) == Some(&BREAK);
    let (mut start, mut end) = (range.start, range.end);
    while inside(start) {
        start -= 1;
    }
    while inside(end) {
        end += 1;
    }
    (start..end, String::from_utf16_lossy(&to[start..to.len() - (from.len() - end)]))
}

/// `old`에서 달라지는 범위와, 그 자리에 넣을 글.
///
/// 줄바꿈만 넣지는 않는다. Chromium은 줄바꿈 하나를 Enter 키로 바꿔 보내므로 엔터로 보내는 칸에서는 글이 나간다.
fn difference(old: &str, new: &str) -> (Range<usize>, String) {
    let same = |(a, b): &(char, char)| a == b;
    let mut head: usize = old.chars().zip(new.chars()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
    let (rest, text) = (&old[head..], &new[head..]);
    let mut tail: usize = rest.chars().rev().zip(text.chars().rev()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
    let breaks = |text: &str| !text.is_empty() && text.chars().all(|c| c == '\n');
    // 바뀌지 않는 옆의 글자를 함께 넣는다. 앞의 글자가 없으면 뒤의 글자다. 줄바꿈만 고르지도 않는다. 줄의 맨 앞을 앞줄의 끝으로 알려 주는
    // 앱에서는 고르지 않은 것과 구별할 수 없다.
    let lone = |head: usize, tail: usize| breaks(&new[head..new.len() - tail]) || breaks(&old[head..old.len() - tail]);
    while lone(head, tail)
        && let Some(c) = new[..head].chars().last()
    {
        head -= c.len_utf8();
    }
    while lone(head, tail)
        && let Some(c) = new[new.len() - tail..].chars().next()
    {
        tail -= c.len_utf8();
    }
    let start = units(&old[..head]);
    (start..start + units(&old[head..old.len() - tail]), new[head..new.len() - tail].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swap(place: Place, from: &str, to: &str) -> Swap {
        Swap { place, from: from.to_owned(), to: to.to_owned(), end: None, before: None }
    }

    /// `|`로 선택한 범위를 나타낸 글. 하나면 커서다.
    fn seen(field: &str) -> Seen {
        let parts: Vec<&str> = field.split('|').collect();
        let start = units(parts[0]);
        let end = if parts.len() == 3 { start + units(parts[1]) } else { start };
        Seen::new(&parts.concat(), 0, start as i32, end as i32).unwrap()
    }

    /// 편집기가 하듯이 바꾼 글. `limit`은 입력란에 적을 수 있는 길이다.
    fn run(swap: &Swap, before: &Seen, limit: usize) -> Seen {
        let base = swap.locate(before).unwrap();
        let mut after = before.clone();
        for (range, text) in swap.edits() {
            let range = base + range.start..base + range.end;
            let room = limit.saturating_sub(after.text.len() - range.len());
            after.text.splice(range, text.encode_utf16().take(room));
        }
        after
    }

    #[test]
    fn only_the_text_in_its_place_is_swapped() {
        let behind = swap(Place::Behind, "목요일에", "금요일에");
        assert_eq!(behind.locate(&seen("네 😀 목요일에| 봐요")), Some(5));
        // 바로 뒤의 낱말을 선택했으면 넣는 글이 그 낱말을 덮는다.
        for field in ["목요일에| 봐요|", "목요일에 |봐요", "|목요일에", "|목요일에|"] {
            assert_eq!(behind.locate(&seen(field)), None, "{field}");
        }
        let selected = swap(Place::Selected, "목요일", "금요일");
        assert_eq!(selected.locate(&seen("금요일 휴가, |목요일| 회의")), Some(8));
        assert_eq!(selected.locate(&seen("목요일| 회의")), None);
        // 고친 자리가 아니면 같은 글이어도 되돌리지 않는다.
        let undo = Swap { end: Some(12), ..swap(Place::Behind, "금요일", "목요일") };
        assert_eq!(undo.locate(&seen("금요일 휴가, 금요일| 회의")), None);
        assert_eq!(undo.locate(&seen("금요일 휴가, 또 금요일|")), None);
        let undo = Swap { end: Some(11), ..undo };
        let fixing =
            Swap { before: Some("목요일 휴가, ".to_owned()), ..swap(Place::Behind, "목요일", "금요일") };
        assert_eq!(fixing.locate(&seen("목요일| 휴가, 목요일")), None);
        assert_eq!(fixing.locate(&seen("목요일 휴가, 목요일|")), Some(8));
        assert_eq!(undo.locate(&seen("금요일 휴가, 금요일| 회의")), Some(8));
        assert_eq!(undo.locate(&seen("금요일| 휴가, 금요일 회의")), None);
        assert_eq!(Seen::new("가", 0, 0, 2), None);
        assert_eq!(Seen::new("가", 0, -1, -1), None);
    }

    #[test]
    fn a_text_waiting_to_be_put_stands_only_in_its_place() {
        let waiting = Swap { before: Some("네. ".to_owned()), ..swap(Place::Behind, "목요일", "금요일") };
        assert!(waiting.stands("네. 목요일"));
        // 커서를 옮겼거나 다른 칸이다.
        for head in ["", "네. ", "네. 목요", "목요일", "아니요. 목요일", "네. 목요일 "] {
            assert!(!waiting.stands(head), "{head}");
        }
        assert!(swap(Place::Behind, "목요일", "금요일").stands("또 목요일"));
    }

    #[test]
    fn a_picture_cut_in_half_is_the_same_place() {
        // 읽은 길이의 경계에 걸린 이모지는 반쪽만 온다. 읽는 방법마다 다른 글자로 바뀐다.
        let field = format!("나😀{}목요일|", "가".repeat(BEFORE - 1));
        let cut = |marks: &str| Some(format!("{marks}{}", "가".repeat(BEFORE - 1)));
        for before in [cut("\u{fffd}"), cut("\u{fffd}\u{fffd}\u{fffd}")] {
            let fixing = Swap { before, ..swap(Place::Behind, "목요일", "금요일") };
            assert_eq!(fixing.locate(&seen(&field)), Some(BEFORE + 2));
            assert_eq!(fixing.locate(&seen("가가목요일|")), None);
        }
        assert!(!follows("\u{fffd}가", "나"));
    }

    #[test]
    fn what_stays_is_not_written_again() {
        let edits = |from, to| swap(Place::Selected, from, to).edits();
        assert_eq!(edits("내일 목요일에 봐요", "내일 금요일에 봐요"), [(3..4, "금".to_owned())]);
        assert_eq!(edits("내일 봐요", "봐요"), [(0..3, String::new())]);
        assert_eq!(edits("", "내일"), [(0..0, "내일".to_owned())]);
        // 문단은 따로 바꾼다. 뒤에서부터 바꿔야 앞의 자리가 밀리지 않는다.
        let paragraphs = edits("목요일\n\n그대로\n목요일", "금요일\n\n그대로\n금요일");
        assert_eq!(paragraphs, [(9..10, "금".to_owned()), (0..1, "금".to_owned())]);
    }

    /// 고치기 전과 고친 뒤의 글. 되돌릴 때는 거꾸로 바꾼다.
    const LINES: [(&str, &str); 9] = [
        ("문장. 문장.", "문장.\n문장."),
        ("가 나 다", "가\n나\n다"),
        ("가 나", "가\n\n나"),
        ("가", "가\n"),
        ("가", "\n가"),
        ("가\n나", "가\n\n나"),
        ("😀 나", "😀\n나"),
        ("살 것은 우유 빵", "살 것은\n- 우유\n- 빵"),
        ("첫째 청소 둘째 빨래", "1. 청소\n2. 빨래"),
    ];

    #[test]
    fn a_line_break_is_never_written_alone() {
        for (from, to) in LINES.into_iter().flat_map(|(from, to)| [(from, to), (to, from)]) {
            let swap = swap(Place::Behind, from, to);
            for (range, text) in swap.edits() {
                assert!(text.is_empty() || text.contains(|c| c != '\n'), "{from:?} {to:?}: {range:?} {text:?}");
            }
            let before = seen(&format!("앞 {from}|"));
            let after = run(&swap, &before, 100);
            assert_eq!(String::from_utf16(&after.text).unwrap(), format!("앞 {to}"));
            assert!(matches!(swap.landed(2, &before, &after, true), Landed::Whole(_)));
        }
        // 빈 칸에는 함께 넣을 글자가 없다.
        assert_eq!(swap(Place::Behind, "", "\n").edits(), [(0..0, "\n".to_owned())]);
    }

    #[test]
    fn a_text_that_was_sent_does_not_come_back() {
        // 글을 읽은 뒤 바꾸기 전에 앱이 칸을 비웠다. 자리가 없으므로 넣은 글만 차례로 들어간다.
        for (from, to) in LINES.into_iter().flat_map(|(from, to)| [(from, to), (to, from)]) {
            let (swap, before) = (swap(Place::Behind, from, to), seen(&format!("{from}|")));
            let edits = swap.edits();
            for sent in 0..=edits.len() {
                // 바꾸는 도중에 비웠으면 그 뒤에 넣은 것만 있다.
                let rest: String = edits[sent..].iter().map(|(_, text)| text.as_str()).collect();
                let after = seen(&format!("{rest}|"));
                // 모두 새 글이면 바꾼 것과 구별할 수 없다.
                let landed = if rest == to { Landed::Whole(0..units(to)) } else { Landed::Gone(0..units(&rest)) };
                assert_eq!(swap.landed(0, &before, &after, true), landed, "{from:?} {to:?} {rest:?}");
            }
        }
        // 글자 수를 제한한 칸이 끝을 자른 것은 되돌린다.
        let longer = swap(Place::Behind, "목요일", "다음 주 금요일");
        let before = seen("목요일|");
        assert_eq!(longer.landed(0, &before, &run(&longer, &before, 5), true), Landed::Broken(0..5, true));
    }

    #[test]
    fn the_chosen_text_is_compared_where_both_are_seen() {
        let part = |text: &str, offset, start, end| Seen::new(text, offset, start, end).unwrap();
        let expected = part("내일 봐요 네", 0, 3, 5);
        assert!(expected.agrees(&expected) && part("일 봐요 ", 1, 2, 4).agrees(&expected));
        for other in [
            part("내일 봐요 네", 0, 3, 4),
            part("내일 가요 네", 0, 3, 5),
            part("내일 봐요", 0, 3, 5),
            part("", 0, 0, 0),
            part("다른 글", 20, 0, 2),
        ] {
            assert!(!other.agrees(&expected), "{other:?}");
        }
    }

    /// WebView 124의 `contenteditable`에서 "가 나"를 두 줄로 바꾸고 읽은 글이다.
    #[test]
    fn breaks_a_web_page_reads_are_taken() {
        let split = swap(Place::Behind, "가 나", "가\n나");
        for (before, after, range) in [
            // 줄이 `div`, `p`, 감싼 것이 없는 글, 감싼 것이 없고 뒤에 다른 줄이 있는 글.
            ("가 나|\n", "가\n나|\n", 0..3),
            ("가 나|\n\n", "가\n\n|나\n\n", 0..4),
            ("가 나|", "가\n나|\n", 0..3),
            ("앞\n가 나|\n뒤", "앞\n가\n나|\n뒤\n", 2..5),
        ] {
            let before = seen(before);
            let start = split.locate(&before).unwrap();
            assert_eq!(split.landed(start, &before, &seen(after), true), Landed::Whole(range), "{after:?}");
        }
    }

    #[test]
    fn breaks_are_matched_however_many_are_read() {
        let find = |text: &str, seen: &str| {
            let [text, seen] = [text, seen].map(|text| text.encode_utf16().collect::<Vec<_>>());
            match_lines(&text, &seen)
        };
        assert_eq!(find("가\n나", "가\n\n나다"), Some(vec![0, 1, 3, 4]));
        assert_eq!(find("가\n\n나", "가\n나"), Some(vec![0, 1, 2, 2, 3]));
        assert_eq!(find("가\n", "가\n\n"), Some(vec![0, 1, 3]));
        for (text, seen) in [("가\n나", "가 나"), ("가나", "가\n나"), ("가나", "가"), ("가\n", "가")] {
            assert_eq!(find(text, seen), None, "{text:?} {seen:?}");
        }
        assert_eq!(ending("네.\n\n가\n\n😀", "가\n😀"), Some("가\n\n😀"));
        assert_eq!((ending("네.", ""), ending("네.\n나", "가\n나"), ending("", "가")), (Some(""), None, None));
    }

    #[test]
    fn a_text_the_app_cut_is_noticed() {
        let before = seen("회의는 |목요일| 세 시");
        let start = 4;
        let longer = swap(Place::Selected, "목요일", "다음 주 금요일");
        assert_eq!(longer.landed(start, &before, &run(&longer, &before, 100), true), Landed::Whole(4..12));
        // 글자 수를 제한한 입력란이 끝을 잘랐다.
        let cut = run(&longer, &before, 12);
        let Landed::Broken(range, _) = longer.landed(start, &before, &cut, true) else { panic!("{cut:?}") };
        let mut restored = cut.text.clone();
        restored.splice(range, "목요일".encode_utf16());
        assert_eq!(restored, before.text);
        assert_eq!(longer.landed(start, &before, &seen("|전혀 다른 글"), true), Landed::Unknown);
        // 앱이 아직 반영하지 않았으면 되살릴 것이 없다. 원래의 글을 다시 넣으면 두 번 적힌다.
        assert_eq!(longer.landed(start, &before, &seen("회의는 목요일| 세 시"), true), Landed::Untouched);
        // 앱이 글을 지우기만 했다.
        assert_eq!(longer.landed(start, &before, &seen("회의는 | 세 시"), true), Landed::Broken(4..4, true));
    }
}
