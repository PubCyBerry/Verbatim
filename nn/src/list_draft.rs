//! 원래 글을 목록으로 정리한 답의 초안.
//!
//! 이런 답의 낱말은 거의 원문에 있지만 줄이 바뀔 때마다 어긋난다. 줄바꿈과 줄의 머리가 끼어들고, "고치는 거랑"이 "고치기"가 되고,
//! 항목 사이를 잇는 말이 빠진다. 그래서 다음 토큰을 하나씩 짐작해 이어 붙인다. 짐작이 틀려도 답은 달라지지 않고 느려질 뿐이다.
//!
//! 원문에 이미 있는 줄바꿈과 쌍점은 원문을 따라간다. 목록이 시작하기 전에는 [`SourceDraft`](crate::refine::SourceDraft)처럼
//! 원문을 그대로 짐작한다.

use crate::{generate::Draft, pace::AHEAD, refine::Trail};

/// 줄의 모양을 만드는 토큰. 모두 토큰 하나여야 한다.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shapes {
    line: u32,
    dash: u32,
    colon: u32,
    period: u32,
    digits: [u32; 10],
}

impl Shapes {
    /// `encode`는 글을 토큰으로 바꾼다. 한 토큰이 아닌 것이 있으면 `None`이다.
    pub(crate) fn new(encode: impl Fn(&str) -> Vec<u32>) -> Option<Self> {
        let one = |text: &str| match encode(text)[..] {
            [token] => Some(token),
            _ => None,
        };
        let mut digits = [0; 10];
        for (digit, token) in digits.iter_mut().enumerate() {
            *token = one(&digit.to_string())?;
        }
        Some(Self { line: one("\n")?, dash: one("-")?, colon: one(":")?, period: one(".")?, digits })
    }
}

/// 항목을 잇는 낱말의 끝. 다음 낱말에서 항목이 시작할 수 있다.
const JOINTS: [&str; 24] = [
    "고", "고요", "랑", "하고", "과", "와", "며", "면", "서", "요", "죠", "다", "거", "데", "は", "と", "て", "で",
    "に", "の", "て、", "이랑", "니다", "이고",
];
/// 항목의 앞에서 빠지는 말.
const LINKS: [&str; 28] = [
    "그리고",
    "그다음에",
    "다음에",
    "그다음",
    "다음",
    "마지막에",
    "마지막으로",
    "먼저",
    "일단",
    "우선",
    "또",
    "이제",
    "그",
    "and",
    "then",
    "next",
    "finally",
    "first",
    "last",
    "the",
    "also",
    "お",
    "まず",
    "次に",
    "最後に",
    "第一",
    "それから",
    "あと",
];
/// 항목의 끝에서 빠지고 줄이 바뀌는 말.
const BREAKS: [&str; 8] = [",", "、", "이랑", "랑", "이고", "고요", "と", ", "];
/// 쌍점으로 바뀌는 말. "점심시간은 12시부터"가 "점심시간: 12시부터"가 된다.
const TOPICS: [&str; 3] = ["은", "는", "は"];
/// 순서가 있는 일임을 나타내는 말. 줄의 머리가 번호일 것으로 본다.
const ORDERS: [&str; 13] =
    ["먼저", "그다음", "다음에", "첫 번째", "첫째", "순서", "방법", "first", "then", "step", "まず", "次に", "最後に"];
const PUNCTUATION: [char; 8] = ['.', ',', '?', '!', '、', '。', ':', ';'];

/// 줄의 어디를 쓰고 있는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// 줄이 막 바뀌었다.
    Start,
    /// 번호를 쓰고 있다.
    Number,
    /// 줄의 머리를 다 썼다.
    Item,
    Body,
}

#[derive(Clone)]
struct State<'a> {
    trail: Trail<'a>,
    place: Place,
    /// 줄이 목록의 머리로 시작한 적이 있는지 여부.
    list: bool,
    /// 앞 줄의 번호. 번호가 없는 목록이면 `None`.
    number: Option<usize>,
    /// 원문의 토큰과, 목록에서 그 대신 쓸 토큰. 답이 원문을 따르면 지운다.
    instead: Vec<(u32, u32)>,
    last: Option<u32>,
    /// 원문에 없는 낱말을 방금 썼는지 여부.
    strayed: bool,
    /// 지금 항목과 앞 항목에 쌍점이 있는지 여부.
    colon: bool,
    colon_before: bool,
    /// 앞 항목이 마침표로 끝났는지 여부.
    period_before: bool,
}

pub(crate) struct ListDraft<'a> {
    shapes: Shapes,
    /// 원문에서 항목이 시작할 만한 자리.
    starts: Vec<usize>,
    /// 원문의 토큰이 띄어쓰기로 시작하는지 여부.
    spaced: Vec<bool>,
    ordered: bool,
    /// 원문이 이미 여러 줄인지 여부.
    lined: bool,
    state: State<'a>,
    next: Vec<u32>,
}

impl<'a> ListDraft<'a> {
    /// `bytes`는 토큰의 UTF-8 바이트를 돌려준다.
    pub(crate) fn new<'b>(
        source: &'a [u32],
        marks: &'a [bool],
        shapes: Shapes,
        bytes: impl Fn(u32) -> &'b [u8],
    ) -> Self {
        let words: Vec<_> = source.iter().map(|&token| String::from_utf8_lossy(bytes(token))).collect();
        let text = words.concat().to_lowercase();
        let mut instead = Vec::new();
        for (&token, word) in source.iter().zip(&words) {
            let word: &str = word;
            let to = if BREAKS.contains(&word) {
                shapes.line
            } else if TOPICS.contains(&word) {
                shapes.colon
            } else {
                continue;
            };
            if !instead.contains(&(token, to)) {
                instead.push((token, to));
            }
        }
        let mut draft = Self {
            shapes,
            starts: starts(&words),
            spaced: words.iter().map(|word| word.starts_with(' ')).collect(),
            ordered: ORDERS.iter().any(|order| text.contains(order)),
            lined: source.contains(&shapes.line),
            state: State {
                trail: Trail::new(source, marks),
                place: Place::Body,
                list: false,
                number: None,
                instead,
                last: None,
                strayed: false,
                colon: false,
                colon_before: false,
                period_before: false,
            },
            next: Vec::new(),
        };
        draft.look_ahead();
        draft
    }

    fn look_ahead(&mut self) {
        let mut state = self.state.clone();
        self.next.clear();
        while self.next.len() < AHEAD
            && let Some(token) = self.guess(&state)
        {
            self.next.push(token);
            self.take(&mut state, token);
        }
    }

    fn guess(&self, state: &State) -> Option<u32> {
        let Shapes { line, dash, colon, period, digits } = self.shapes;
        let (source, at) = (state.trail.source, state.trail.at);
        // 방금 나온 줄바꿈이나 쌍점이 원문의 것이면 그 뒤도 원문을 따른다. 이미 여러 줄인 글은 줄의 끝도 원문에 있다.
        let along = state.last.is_some() && at.checked_sub(1).map(|at| source[at]) == state.last;
        if along
            && (self.lined || state.place != Place::Body || state.last == Some(colon))
            && let Some(&token) = source.get(at)
        {
            return Some(token);
        }
        match state.place {
            Place::Start => {
                let number = state.number.or((!state.list && self.ordered).then_some(0));
                return number.map_or(Some(dash), |number| digits.get(number + 1).copied());
            }
            Place::Number => return Some(period),
            Place::Item => {
                let start = self.starts.iter().find(|&&start| start >= at).unwrap_or(&at);
                return source.get(*start).copied();
            }
            Place::Body => {}
        }
        if !state.list {
            return if state.last == Some(colon) { Some(line) } else { source.get(at).copied() };
        }
        if state.last == Some(colon)
            && let Some(value) = (at..source.len()).find(|&at| self.spaced[at])
        {
            return Some(source[value]);
        }
        if state.strayed {
            // 원문에 없는 어미가 나오면 항목이 끝난 때가 많다.
            let ends = if state.period_before { period } else { line };
            return Some(if state.colon_before && !state.colon { colon } else { ends });
        }
        if state.last == Some(period) {
            return Some(line);
        }
        let token = *source.get(at)?;
        let instead = state.instead.iter().find(|(from, _)| *from == token).map(|(_, to)| *to);
        Some(instead.filter(|&to| to != colon || !state.colon).unwrap_or(token))
    }

    /// 답에 `token`이 나왔다.
    fn take(&self, state: &mut State, token: u32) {
        let Shapes { line, dash, colon, period, digits } = self.shapes;
        let last = state.last.replace(token);
        if state.list && state.place == Place::Body {
            self.learn(state, last, token);
        }
        let digit = digits.iter().position(|&digit| digit == token);
        let head = match state.place {
            Place::Start => token == dash || digit.is_some(),
            Place::Number => token == period,
            Place::Item | Place::Body => false,
        };
        if (token == line || head) && state.trail.source.get(state.trail.at) == Some(&token) {
            state.trail.at += 1;
        }
        if token == line {
            state.period_before = state.list && last == Some(period);
            (state.colon_before, state.colon) = (state.colon, false);
            (state.place, state.strayed) = (Place::Start, false);
            return;
        }
        match (std::mem::replace(&mut state.place, Place::Body), digit) {
            (Place::Start, _) if token == dash => {
                (state.list, state.number, state.place) = (true, None, Place::Item);
                return;
            }
            (Place::Start, Some(digit)) => {
                (state.list, state.number, state.place) = (true, Some(digit), Place::Number);
                return;
            }
            (Place::Number, _) if token == period => {
                state.place = Place::Item;
                return;
            }
            (Place::Item, _) => {
                let (source, at) = (state.trail.source, state.trail.at);
                let start = self.starts.iter().copied().find(|&start| start >= at && source[start] == token);
                if let Some(start) = start.or_else(|| (at..source.len()).find(|&at| source[at] == token)) {
                    state.trail.jump(start, token);
                    state.strayed = false;
                    return;
                }
            }
            _ => {}
        }
        if let Some(found) = state.trail.take(token) {
            state.strayed = !found;
        }
        if state.list && (token == colon || token == period) {
            state.colon |= token == colon;
            state.strayed = false;
        }
    }

    /// 항목을 쓰는 동안 답이 원문의 어느 말을 바꾸는지 본다.
    fn learn(&self, state: &mut State, last: Option<u32>, token: u32) {
        let colon = self.shapes.colon;
        let (source, at) = (state.trail.source, state.trail.at);
        let Some(&expected) = source.get(at) else { return };
        if last == Some(colon) {
            // 쌍점 다음의 값은 조사를 건너뛴 자리에 있다.
            state.trail.at = (at..source.len()).find(|&at| source[at] == token).unwrap_or(at);
        } else if token == expected {
            let colon_now = state.colon;
            state.instead.retain(|&(from, to)| from != expected || (to == colon && colon_now));
        } else if token == colon && !state.colon && !state.trail.marks[expected as usize] {
            state.instead.retain(|(from, _)| *from != expected);
            state.instead.push((expected, colon));
        }
    }
}

impl Draft for ListDraft<'_> {
    fn next(&self) -> &[u32] {
        &self.next
    }

    fn follow(&mut self, accepted: usize, token: u32) {
        let mut state = self.state.clone();
        for &token in self.next[..accepted].iter().chain([&token]) {
            self.take(&mut state, token);
        }
        self.state = state;
        self.look_ahead();
    }
}

/// 원문에서 항목이 시작할 만한 자리: 앞 낱말이 잇는 말이나 부호로 끝나고, 자신은 앞에서 빠지는 말이 아닌 낱말의 첫 토큰.
fn starts(tokens: &[impl AsRef<str>]) -> Vec<usize> {
    let mut words: Vec<(usize, String)> = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let token = token.as_ref();
        match words.last_mut() {
            Some((_, word)) if !token.starts_with(' ') => word.push_str(token),
            _ => words.push((at, token.trim_start().to_owned())),
        }
    }
    let mut out = Vec::new();
    let mut open = false;
    for (at, word) in words {
        let core = word.trim().trim_matches(PUNCTUATION);
        let link = LINKS.contains(&core.to_lowercase().as_str());
        if open && !link {
            out.push(at);
        }
        let joint = word.trim_end().ends_with(PUNCTUATION) || JOINTS.iter().any(|joint| core.ends_with(joint));
        open = link || joint;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPES: Shapes = Shapes { line: 0, dash: 1, colon: 2, period: 3, digits: [4, 5, 6, 7, 8, 9, 10, 11, 12, 13] };

    /// 낱말마다 토큰 하나인 글. 0부터 13까지는 [`SHAPES`]이고, 띄어 쓴 낱말은 앞에 `_`를 적는다.
    struct Words(Vec<String>);

    impl Words {
        fn new() -> Self {
            Self("\n - : . 0 1 2 3 4 5 6 7 8 9 ,".split(' ').map(str::to_owned).collect())
        }

        fn encode(&mut self, text: &str) -> Vec<u32> {
            let words = text.split_inclusive('\n').flat_map(|line| {
                let line_end = line.ends_with('\n').then_some("\n");
                line.trim_end_matches('\n').split(' ').filter(|word| !word.is_empty()).chain(line_end)
            });
            words
                .map(|word| {
                    let word = word.replace('_', " ");
                    let known = self.0.iter().position(|other| *other == word);
                    known.unwrap_or_else(|| {
                        self.0.push(word);
                        self.0.len() - 1
                    }) as u32
                })
                .collect()
        }

        /// 원문이 `source`이고 답이 `target`일 때 짐작한 토큰을 다 넣으면 모델을 실행하는 횟수.
        fn passes(&mut self, source: &str, target: &str) -> usize {
            let (source, target) = (self.encode(source), self.encode(target));
            let marks: Vec<bool> = self.0.iter().map(|word| !word.contains(char::is_alphanumeric)).collect();
            let mut draft = ListDraft::new(&source, &marks, SHAPES, |token| self.0[token as usize].as_bytes());
            let (mut done, mut passes) = (0, 0);
            while done < target.len() {
                let accepted = draft.next().iter().zip(&target[done..]).take_while(|(a, b)| a == b).count();
                passes += 1;
                done += accepted;
                if let Some(&token) = target.get(done) {
                    draft.follow(accepted, token);
                    done += 1;
                }
            }
            passes
        }
    }

    #[test]
    fn a_list_is_mostly_guessed_from_the_source() {
        let mut words = Words::new();
        // 첫 줄의 끝, 그리고 어미가 바뀌는 곳마다 한 번씩이다.
        let source = "오늘 _할 _일은 _표 _고치 고 _그리고 _방 _예약 하고 _문 _닫 는 _거야 .";
        assert_eq!(words.passes(source, "오늘 _할 _일은 :\n- _표 _고치 기\n- _방 _예약 기\n- _문 _닫 기"), 5);
        // 쉼표로 이은 항목은 줄이 바뀔 것으로 본다. 첫 줄의 끝과 첫 항목에서만 어긋난다.
        let source = "살 _것은 _우유 , _빵 , _달걀 , _파";
        assert_eq!(words.passes(source, "살 _것은 :\n- _우유\n- _빵\n- _달걀\n- _파"), 3);
    }

    #[test]
    fn numbers_and_colons_follow_the_lines_before() {
        let mut words = Words::new();
        let source = "방법 은 _먼저 _표 _접 고 _그다음에 _줄 _서 고 _마지막에 _문 _닫 고";
        assert_eq!(words.passes(source, "방법 :\n1 . _표 _접 기\n2 . _줄 _서 기\n3 . _문 _닫 기"), 4);
        let source = "정리 하면 _점심 은 _열두 시 고요 _주차 는 _지하 고요 _회의 는 _이층";
        assert_eq!(words.passes(source, "정리 :\n- _점심 :  _열두 시\n- _주차 : _지하\n- _회의 : _이층"), 2);
    }

    #[test]
    fn lines_that_are_already_there_are_followed() {
        let mut words = Words::new();
        for source in [
            "살 _것 :\n- _우유\n- _빵 _두 _개\n- _달걀",
            "회의 : _세 시\n장소 : _이층\n준비물 : _공책",
            "참고 : _내일은 _쉽니다 . _문의 : _관리실",
        ] {
            assert_eq!(words.passes(source, source), 1 + words.encode(source).len() / 17, "{source}");
            // 한 낱말만 바꾸면 거기서만 어긋난다.
            let changed = source.replace("_우유", "_두유").replace("_세", "_네").replace("_내일은", "_모레는");
            assert!(words.passes(source, &changed) <= 4, "{source}");
        }
    }

    #[test]
    fn a_text_without_a_list_is_followed_like_before() {
        let mut words = Words::new();
        let source = "표 는 _내가 _고치 고 _방 은 _네가 _예약 해";
        assert_eq!(words.passes(source, source), 1);
        assert_eq!(words.passes(source, "표 는 _내가 _고치 고 , _방 은 _네가 _예약 해"), 2);
    }
}
