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

    /// 선택한 범위의 끝. 선택하지 않았으면 커서의 자리다.
    pub fn cursor(&self) -> i32 {
        self.at(self.selected.end)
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

/// 바꾼 뒤의 입력란.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Landed {
    /// 새 글이 그대로 들어갔다.
    Whole,
    /// 바뀐 것이 없다. 앱이 글을 받지 않았거나 아직 반영하지 않았다.
    Untouched,
    /// 앱이 글을 받지 않았거나 잘랐다. 이 범위를 원래의 글로 바꾸면 되돌아온다.
    Broken(Range<usize>),
    /// 앱이 글을 보내고 칸을 비웠다. 이 범위는 비운 칸에 들어간 새 글의 조각이다.
    Gone(Range<usize>),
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
        self.before.as_ref().is_none_or(|before| follows(&head, before)).then_some(from_start)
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
        if old.len() != new.len() {
            return vec![difference(&self.from, &self.to)];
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

    /// 바꾸기 전의 글 `before`의 `start`에서 바꾼 뒤, 다시 읽은 글 `after`를 견준다.
    pub fn landed(&self, start: usize, before: &Seen, after: &Seen) -> Landed {
        let (head, tail) = (&before.text[..start], &before.text[start + units(&self.from)..]);
        let around = after.offset == before.offset
            && after.text.len() >= head.len() + tail.len()
            && after.text.starts_with(head)
            && after.text.ends_with(tail);
        if !around {
            return Landed::Unknown;
        }
        if after.text == before.text {
            return Landed::Untouched;
        }
        let range = start..after.text.len() - tail.len();
        let to: Vec<u16> = self.to.encode_utf16().collect();
        match () {
            () if after.text[range.clone()] == to => Landed::Whole,
            () if head.is_empty() && tail.is_empty() && self.is_cleared(&after.text) => Landed::Gone(range),
            () => Landed::Broken(range),
        }
    }

    /// 바꾸는 사이에 앱이 칸을 비운 뒤의 글인지 여부. 비운 칸에는 바꿀 자리가 없어 그 뒤에 넣은 글만 차례로 이어져 있다.
    fn is_cleared(&self, after: &[u16]) -> bool {
        let texts: Vec<Vec<u16>> = self.edits().into_iter().map(|(_, text)| text.encode_utf16().collect()).collect();
        (0..=texts.len()).any(|sent| texts[sent..].concat() == after)
    }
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

/// `old`에서 달라지는 범위와, 그 자리에 넣을 글.
///
/// 줄바꿈만 넣지는 않는다. Chromium은 줄바꿈 하나를 Enter 키로 바꿔 보내므로 엔터로 보내는 칸에서는 글이 나간다.
fn difference(old: &str, new: &str) -> (Range<usize>, String) {
    let same = |(a, b): &(char, char)| a == b;
    let mut head: usize = old.chars().zip(new.chars()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
    let (rest, text) = (&old[head..], &new[head..]);
    let mut tail: usize = rest.chars().rev().zip(text.chars().rev()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
    let breaks = |text: &str| !text.is_empty() && text.chars().all(|c| c == '\n');
    // 바뀌지 않는 옆의 글자를 함께 넣는다. 앞의 글자가 없으면 뒤의 글자다.
    while breaks(&new[head..new.len() - tail])
        && let Some(c) = new[..head].chars().last()
    {
        head -= c.len_utf8();
    }
    while breaks(&new[head..new.len() - tail])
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
            assert_eq!(swap.landed(2, &before, &after), Landed::Whole);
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
                let landed = if rest == to { Landed::Whole } else { Landed::Gone(0..units(&rest)) };
                assert_eq!(swap.landed(0, &before, &after), landed, "{from:?} {to:?} {rest:?}");
            }
        }
        // 글자 수를 제한한 칸이 끝을 자른 것은 되돌린다.
        let longer = swap(Place::Behind, "목요일", "다음 주 금요일");
        let before = seen("목요일|");
        assert_eq!(longer.landed(0, &before, &run(&longer, &before, 5)), Landed::Broken(0..5));
    }

    #[test]
    fn a_text_the_app_cut_is_noticed() {
        let before = seen("회의는 |목요일| 세 시");
        let start = 4;
        let longer = swap(Place::Selected, "목요일", "다음 주 금요일");
        assert_eq!(longer.landed(start, &before, &run(&longer, &before, 100)), Landed::Whole);
        // 글자 수를 제한한 입력란이 끝을 잘랐다.
        let cut = run(&longer, &before, 12);
        let Landed::Broken(range) = longer.landed(start, &before, &cut) else { panic!("{cut:?}") };
        let mut restored = cut.text.clone();
        restored.splice(range, "목요일".encode_utf16());
        assert_eq!(restored, before.text);
        assert_eq!(longer.landed(start, &before, &seen("|전혀 다른 글")), Landed::Unknown);
        // 앱이 아직 반영하지 않았으면 되살릴 것이 없다. 원래의 글을 다시 넣으면 두 번 적힌다.
        assert_eq!(longer.landed(start, &before, &seen("회의는 목요일| 세 시")), Landed::Untouched);
        // 앱이 글을 지우기만 했다.
        assert_eq!(longer.landed(start, &before, &seen("회의는 | 세 시")), Landed::Broken(4..4));
    }
}
