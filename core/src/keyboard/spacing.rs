//! 말한 글을 입력란의 앞뒤 글에 맞춘다.
//!
//! 모델은 말한 구간을 한 문장으로 보고 대문자로 시작해 마침표로 끝낸다. 이미 있는 글의 가운데에 말하면 앞뒤를 띄우고 문장의
//! 모양을 고쳐야 이어진다.

use super::BEFORE;
use crate::{
    refine::{ListItem, is_dashed, item_number, list_end},
    text::{self, unspaced},
};

/// 입력란에서 읽는, 커서 뒤의 글의 길이(UTF-16).
pub const AFTER: usize = 16;

/// 여러 줄을 적는 입력란에서 커서 앞을 읽는 길이(UTF-16). 목록의 마지막 두 항목이 들어갈 만큼이다.
pub const LIST: usize = 1024;

/// 커서의 앞뒤에 있는 글. 읽지 못한 쪽은 비어 있다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Around {
    pub before: String,
    pub after: String,
    /// 커서가 목록의 항목 끝이나 그 바로 아래의 빈 줄에 있으면 그 항목. `- `로 시작하는 목록은 앱이 넣은 것만 센다.
    pub item: Option<ListItem>,
    /// 입력란을 읽지 못해 마지막으로 넣은 글자만 아는지 여부.
    pub unread: bool,
    /// 읽지 못한 채로 두기로 했는지 여부. 모르는 것은 그대로이므로 [`Self::unread`]는 지우지 않는다.
    pub settled: bool,
}

impl From<Option<char>> for Around {
    fn from(before: Option<char>) -> Self {
        Self { before: before.map(String::from).unwrap_or_default(), unread: true, ..Self::default() }
    }
}

impl From<&str> for Around {
    fn from(before: &str) -> Self {
        Self::new(before.to_owned(), String::new())
    }
}

impl Around {
    /// 입력란에서 읽은 글. 앱이 넣은 `- ` 목록은 [`Listing::read`](super::listing::Listing::read)로 알아낸다.
    pub fn new(before: String, after: String) -> Self {
        // 빈 줄을 하나 두었으면 목록을 끝낸 것이고, 띄우거나 쉼표를 찍었으면 그 항목에 이어 적으려는 것이다.
        let line = before.strip_suffix('\n').unwrap_or(&before);
        let item = list_end(line).filter(|item| is_closed(line) && *item != ListItem::Dashed);
        let mut around = Self { before, after, item, unread: false, settled: false };
        around.item = around.item.filter(|_| around.is_at_end());
        around.trim();
        around
    }

    /// 커서가 줄의 끝에 있는지 여부. 뒤에 같은 줄의 글이 있으면 항목의 가운데다.
    pub(super) fn is_at_end(&self) -> bool {
        self.after.trim_start_matches([' ', '\u{a0}']).chars().next().is_none_or(|next| next == '\n')
    }

    /// 커서 앞에 손으로 친 글을 넣었다. 손으로 시작한 `- ` 목록은 세지 않는다.
    pub fn push_typed(&mut self, text: &str) {
        let item = self.item;
        self.push(text);
        self.item = match item {
            // 번호를 붙인 항목에 이어 친 글도 그 항목이다. 입력란을 다시 읽어도 그렇게 읽힌다.
            Some(ListItem::Numbered(_)) if !text.contains('\n') => item,
            _ => self.item.filter(|now| *now != ListItem::Dashed || item == Some(ListItem::Dashed)),
        };
    }

    /// 커서가 목록의 마지막 항목 바로 뒤에 있으면 그 항목. 번호를 붙인 항목에 손으로 쉼표나 띄어쓰기를 쳐서 이어 적으려는 것이면 `None`이다.
    pub fn last_item(&self) -> Option<ListItem> {
        let closed = is_closed(self.before.strip_suffix('\n').unwrap_or(&self.before));
        self.item.filter(|item| closed || *item == ListItem::Dashed)
    }

    /// 커서 앞에 글을 넣었다.
    pub fn push(&mut self, text: &str) {
        if !text.is_empty() {
            self.item = self.item_after(text);
        }
        self.before += text;
        self.trim();
    }

    /// 읽지 못해 짐작했던 커서 앞의 글이 `before`인 것을 알았다. 그 뒤에 넣은 글까지 읽은 것이다.
    pub(super) fn learn(&mut self, before: String) {
        (self.before, self.unread, self.settled) = (before, false, false);
        self.trim();
    }

    /// `text`를 넣은 뒤의 [`Self::item`].
    fn item_after(&self, text: &str) -> Option<ListItem> {
        let fresh = self.before.ends_with('\n');
        let (head, rest) = match text.split_once('\n') {
            _ if fresh => ("", text),
            Some((head, rest)) => (head, rest),
            // 항목의 끝에 문장 부호를 찍은 것은 그 항목이 끝난 것이다.
            None => return self.item.filter(|_| text.chars().all(|c| matches!(c, '.' | '?' | '!' | '~' | '…'))),
        };
        if rest.is_empty() {
            return self.item.filter(|_| head.trim().is_empty()).or_else(|| list_end(text));
        }
        // 이어서 다음 번호나 `- `를 붙였으면 목록이 이어진다.
        let next = |last, line: &str| match last {
            ListItem::Numbered(last) => item_number(line).filter(|number| *number == last + 1).map(ListItem::Numbered),
            ListItem::Dashed => is_dashed(line).then_some(ListItem::Dashed),
        };
        self.item.and_then(|item| rest.lines().try_fold(item, next)).or_else(|| list_end(text))
    }

    fn trim(&mut self) {
        // 앞의 글은 같은 줄의 따옴표를 셀 만큼만 있으면 된다.
        if let Some((cut, _)) = self.before.char_indices().rev().nth(BEFORE - 1) {
            self.before.drain(..cut);
        }
    }
}

/// 목록의 줄 `line`이 끝났는지 여부. 띄우거나 쉼표를 찍었으면 그 항목에 이어 적으려는 것이다.
fn is_closed(line: &str) -> bool {
    !line.ends_with(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | '-'))
}

/// 입력란에 적는 글의 띄어쓰기.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Prose,
    /// 이메일 주소. 띄우지 않는다.
    Email,
    /// 웹 주소. 주소의 구분 기호 뒤에서는 띄우지 않는다. 주소 대신 검색어를 적기도 하므로 낱말 사이는 띄운다.
    Url,
}

/// 앞뒤에 맞춘 글. `last`는 뒤에 이어지는 글이 커서 뒤의 글뿐이고 더 바뀌지 않는지 여부다. 그때만 뒤를 띄운다.
pub fn fit(text: &str, before: &str, after: &str, style: Style, last: bool) -> String {
    let marks = |c: char| !c.is_alphanumeric() && !c.is_whitespace() && !symbol(c);
    if text.chars().all(|c| matches!(c, '.' | '。')) {
        // 말소리가 아닌 것을 모델이 마침표로 적었다.
        return String::new();
    }
    let mut text = if text.chars().all(marks) { text } else { unstop(text, before, after) };
    let lower = lowered(text, before);
    if let Some(lower) = &lower {
        text = lower;
    }
    let lead = if gap(before, text, style) { " " } else { "" };
    // 앞의 글에서 연 따옴표를 뒤의 글이 닫을 수 있다.
    let trail = if last && gap(&format!("{before}{lead}{text}"), after, style) { " " } else { "" };
    format!("{lead}{text}{trail}")
}

/// 문장의 가운데에 넣는 글이면 끝의 마침표를 뺀다.
fn unstop<'a>(text: &'a str, before: &str, after: &str) -> &'a str {
    let line = after.split('\n').next().unwrap_or_default();
    let Some(next) = line.chars().find(|&c| !zero_width(c) && !c.is_whitespace()) else { return text };
    let short = text.strip_suffix(['.', '。']).filter(|short| !short.ends_with(['.', '。'])).unwrap_or(text);
    if closes(next) || next == '"' && open_quotes(before, '"') || !starts_sentence(before) { short } else { text }
}

/// 문장이 시작되는 자리인지 여부.
fn starts_sentence(before: &str) -> bool {
    let line = before.rsplit('\n').next().unwrap_or_default();
    let line = line.trim_end_matches(|c: char| c.is_whitespace() || zero_width(c));
    let line = line.trim_end_matches(['"', '\'', '”', '’', '」', '』', ')', '）']);
    line.is_empty() || line.ends_with(['.', '?', '!', '…', '。', '？', '！'])
}

/// 문장의 가운데에서 소문자로 적는 영어 낱말. 이름으로도 쓰는 낱말(Will, May, Mark)은 넣지 않는다.
const SMALL: [&str; 62] = [
    "a", "an", "the", "this", "that", "these", "those", "we", "you", "he", "she", "it", "they", "my", "your", "his",
    "her", "its", "our", "their", "and", "or", "but", "so", "if", "because", "when", "while", "then", "than", "as",
    "at", "by", "for", "from", "in", "into", "of", "on", "to", "with", "about", "is", "are", "was", "were", "be", "do",
    "does", "did", "have", "has", "had", "can", "could", "would", "should", "not", "what", "which", "who", "there",
];

/// 문장의 가운데이고 첫 낱말이 [`SMALL`]에 있으면 소문자로 시작하는 글.
fn lowered(text: &str, before: &str) -> Option<String> {
    let first = text.chars().next().filter(char::is_ascii_uppercase)?;
    let word = text.split(|c: char| !c.is_ascii_alphabetic()).next()?;
    let opened = before.chars().last().is_some_and(opens) || open_quotes(before, '"');
    if starts_sentence(before) || opened || word[1..].bytes().any(|c| c.is_ascii_uppercase()) {
        return None;
    }
    let small = word.to_ascii_lowercase();
    SMALL.contains(&small.as_str()).then(|| format!("{}{}", first.to_ascii_lowercase(), &text[1..]))
}

/// `left`와 `right`의 사이를 띄우는지 여부.
pub(super) fn gap(left: &str, right: &str, style: Style) -> bool {
    let mut lefts = left.chars().rev().filter(|&c| !zero_width(c));
    let mut rights = right.chars().filter(|&c| !zero_width(c));
    let (Some(l), Some(r)) = (lefts.next(), rights.next()) else { return false };
    if l.is_whitespace() || r.is_whitespace() || opens(l) || closes(r) {
        return false;
    }
    match style {
        Style::Email => return false,
        Style::Url if matches!(l, '.' | '-' | '_' | ':' | '=' | '?' | '&') => return false,
        _ => {}
    }
    // 해시태그, 사용자 이름, 주소, 금액은 붙여 쓴다.
    if matches!(l, '#' | '@' | '/' | '₩' | '￦' | '$' | '€' | '£' | '¥') {
        return false;
    }
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    if l == '-' && digit(lefts.next()) && digit(Some(r)) {
        return false;
    }
    // 곧은 따옴표는 여는 것과 닫는 것의 모양이 같다.
    if matches!(l, '"' | '\'') && open_quotes(left, l) || matches!(r, '"' | '\'') && open_quotes(left, r) {
        return false;
    }
    let foreign = |c: char| c.is_ascii_alphanumeric() || symbol(c);
    if unspaced(l) && foreign(r) || foreign(l) && unspaced(r) {
        return false;
    }
    let right: String = right.chars().filter(|&c| !zero_width(c)).take(1).collect();
    text::needs_space(l, &right)
}

/// 같은 줄의 `line` 끝까지 열린 채로 남은 `quote`가 있는지 여부. don't처럼 글자 사이에 있는 것은 세지 않는다.
fn open_quotes(line: &str, quote: char) -> bool {
    let line: Vec<char> = line.rsplit('\n').next().unwrap_or_default().chars().collect();
    let letter = |i: Option<usize>| i.and_then(|i| line.get(i)).is_some_and(|c| c.is_alphanumeric());
    let quotes = (0..line.len()).filter(|&i| line[i] == quote && !(letter(i.checked_sub(1)) && letter(Some(i + 1))));
    quotes.count() % 2 == 1
}

fn opens(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '<' | '“' | '‘' | '「' | '『' | '〈' | '《' | '【' | '（')
}

/// 앞의 글에 붙여 적는 문장 부호인지 여부.
fn closes(c: char) -> bool {
    matches!(c, '.' | ',' | '?' | '!' | '…' | ':' | ';' | '%' | '~')
        || matches!(c, ')' | ']' | '}' | '>' | '”' | '’' | '」' | '』' | '〉' | '》' | '】' | '）')
        || matches!(c, '。' | '、' | '，' | '？' | '！' | '：' | '；')
}

fn zero_width(c: char) -> bool {
    matches!(c, '\u{200B}' | '\u{FEFF}')
}

/// 이모지와 이모지를 잇는 글자인지 여부.
fn symbol(c: char) -> bool {
    matches!(c, '\u{2600}'..='\u{27BF}' | '\u{1F000}'..='\u{1FAFF}' | '\u{FE0F}' | '\u{200D}' | '\u{20E3}')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|`가 커서인 글에 말한 글을 확정해 넣은 결과.
    fn said(field: &str, text: &str, style: Style) -> String {
        let (before, after) = field.split_once('|').unwrap();
        format!("{before}{}{after}", fit(text, before, after, style, true))
    }

    fn check(cases: &[(&str, &str, &str)]) {
        for (field, text, wanted) in cases {
            assert_eq!(said(field, text, Style::Prose), *wanted, "{field} + {text}");
        }
    }

    #[test]
    fn speech_in_the_middle_of_a_sentence_joins_both_sides() {
        check(&[
            ("오늘 |회의해요", "오후에.", "오늘 오후에 회의해요"),
            ("오늘| 회의해요", "오후에.", "오늘 오후에 회의해요"),
            ("오늘|", "회의해요.", "오늘 회의해요."),
            ("회의|실", "작은.", "회의 작은 실"),
            ("오늘 |회의해요", "오후에?", "오늘 오후에? 회의해요"),
            ("(참고: |)", "내일.", "(참고: 내일)"),
            ("내일 |.", "봐요.", "내일 봐요."),
            ("그는 “|”라고", "네.", "그는 “네”라고"),
            ("그는 \"|\"라고", "네.", "그는 \"네\"라고"),
            // 문장이 시작되는 자리이면 한 문장을 말한 것이다.
            ("|회의해요", "네.", "네. 회의해요"),
            ("안녕하세요. |회의해요", "네.", "안녕하세요. 네. 회의해요"),
            ("첫 줄\n|둘째", "네.", "첫 줄\n네. 둘째"),
            ("오늘|\n둘째 줄", "회의해요.", "오늘 회의해요.\n둘째 줄"),
            ("오늘 |회의해요", "음...", "오늘 음... 회의해요"),
        ]);
        // 아직 바뀔 수 있는 글은 뒤를 띄우지 않는다.
        assert_eq!(fit("오후에.", "오늘 ", "회의해요", Style::Prose, false), "오후에");
    }

    #[test]
    fn brackets_and_quotes_hold_the_text() {
        check(&[
            ("「|", "네.", "「네."),
            ("『|", "네.", "『네."),
            ("〈|", "네.", "〈네."),
            ("《|", "네.", "《네."),
            ("【|", "네.", "【네."),
            ("（|", "네.", "（네."),
            ("그는 \"|", "네.", "그는 \"네."),
            ("그는 \"네\"|", "라고 했다.", "그는 \"네\" 라고 했다."),
            ("그는 '|", "네.", "그는 '네."),
            ("I don't|", "know.", "I don't know."),
            // 앞 줄에서 연 따옴표는 세지 않는다.
            ("\"네\n좋아\"|", "네.", "\"네\n좋아\"네."),
        ]);
    }

    #[test]
    fn addresses_are_not_spaced() {
        assert_eq!(said("minji|", "naver.com", Style::Email), "minjinaver.com");
        for before in ["example.", "my-", "a_", "https:", "?q=", "?", "a&"] {
            assert_eq!(said(&format!("{before}|"), "abc", Style::Url), format!("{before}abc"));
        }
        assert_eq!(said("강남역|", "맛집", Style::Url), "강남역 맛집");
    }

    #[test]
    fn small_english_words_are_lowered_inside_a_sentence() {
        check(&[
            ("I think|", "We should go.", "I think we should go."),
            ("Yes,|", "It's fine.", "Yes, it's fine."),
            ("Done.|", "We should go.", "Done. We should go."),
            ("|", "The end.", "The end."),
            ("first\n|", "The end.", "first\nThe end."),
            ("I met|", "Anna.", "I met Anna."),
            ("I met|", "Will.", "I met Will."),
            ("I like|", "IT.", "I like IT."),
            ("He said \"|", "We go.", "He said \"We go."),
        ]);
    }

    #[test]
    fn other_neighbours_decide_the_space() {
        check(&[
            ("오늘\u{200B}|", "회의해요.", "오늘\u{200B} 회의해요."),
            ("오늘 \u{FEFF}|", "회의해요.", "오늘 \u{FEFF}회의해요."),
            ("좋아요|", "!", "좋아요!"),
            ("좋아요|", ".", "좋아요"),
            ("좋아요|", "。", "좋아요"),
            ("₩|", "5000", "₩5000"),
            ("$|", "20", "$20"),
            ("010-|", "1234", "010-1234"),
            ("할 일 -|", "청소", "할 일 - 청소"),
            ("今日は|", "3時です。", "今日は3時です。"),
            ("楽しい😀|", "です。", "楽しい😀です。"),
            ("使用|", "Rust。", "使用Rust。"),
            ("좋아😀|", "네.", "좋아😀 네."),
        ]);
    }

    #[test]
    fn only_the_near_text_is_kept() {
        let mut around = Around::from("가".repeat(200).as_str());
        around.push("나다");
        assert!(around.before.chars().count() <= BEFORE && around.before.ends_with("가나다"));
    }
}
