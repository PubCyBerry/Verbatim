//! 글을 낱말로 나누고, 앞의 글과 비교해 남는 낱말과 사라지는 낱말을 정한다.

use std::{borrow::Borrow, ops::Range};

use crate::{text::unspaced, wrap::joins};

/// 낱말과 그 뒤의 공백. 자동 포맷이 넣은 줄바꿈도 공백에 들어 있다. 이으면 원래 글이 된다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub text: String,
    /// 말한 그대로의 글에서, 자동 포맷이 뺀 말임을 줄을 그어 나타내는지 여부.
    pub struck: bool,
    /// 앱이 잘못 들은 낱말로 보고 바로잡은 말임을 옅은 색으로 나타내는지 여부.
    pub guessed: bool,
    /// 사전의 단어로 바꿀 수 있는 말임을 점선으로 나타내는지 여부.
    pub offered: bool,
}

impl Token {
    pub fn word(&self) -> &str {
        self.text.trim_end()
    }

    pub fn space(&self) -> &str {
        &self.text[self.word().len()..]
    }

    fn stem(&self) -> &str {
        stem(&self.text)
    }
}

/// 뒤에 붙은 문장 부호와 공백을 뺀 낱말.
pub fn stem(word: &str) -> &str {
    word.trim_end_matches(|c: char| !c.is_alphanumeric())
}

/// 띄어 쓰지 않는 언어는 글자마다 나눈다. `struck`은 뺀 말의 범위(바이트).
pub fn tokens(text: &str, struck: &[Range<usize>]) -> Vec<Token> {
    let mut tokens: Vec<Token> = Vec::new();
    let mut ended = true;
    for (at, c) in text.char_indices() {
        // 탁점이나 이체자 선택자처럼 앞 글자의 모양을 바꾸는 글자와, 앞 글자와 이어 그리는 글자는 떼지 않는다.
        let whole = |last: &&mut Token| last.space().is_empty() && (joins(c) || last.text.ends_with('\u{200d}'));
        if let Some(token) = tokens.last_mut().filter(|last| !c.is_whitespace() && whole(last)) {
            token.text.push(c);
            continue;
        }
        let within = struck.iter().any(|range| range.contains(&at));
        match tokens.last_mut().filter(|last| c.is_whitespace() || !ended && last.struck == within) {
            Some(token) => token.text.push(c),
            None => tokens.push(Token { text: c.to_string(), struck: within, guessed: false, offered: false }),
        }
        ended = c.is_whitespace() || unspaced(c);
    }
    tokens
}

pub fn concat(tokens: &[Token]) -> String {
    tokens.iter().map(|token| token.text.as_str()).collect()
}

/// 줄마다 나눈 것. 자동 포맷이 넣은 줄바꿈에서만 나뉜다.
pub fn lines<T: Borrow<Token>>(tokens: &[T]) -> impl Iterator<Item = &[T]> {
    tokens.split_inclusive(|token| Borrow::<Token>::borrow(token).space().contains('\n'))
}

/// 목록의 항목인지 여부. 자동 포맷은 항목 앞에 "1. "이나 "- "를 넣는다.
pub fn is_item<T: Borrow<Token>>(line: &[T]) -> bool {
    let [mark, _, ..] = line else { return false };
    let mark: &Token = mark.borrow();
    let number = mark.word().strip_suffix('.').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    !mark.space().is_empty() && (number || mark.word() == "-")
}

/// 새 글의 낱말마다, 그 자리에 남겨 둘 앞 글의 낱말. 없으면 새로 나타나는 낱말이다.
///
/// 순서를 지키면서 가장 많은 낱말을 남긴다. 확정될 때는 문장 부호가 붙거나 낱말이 길어지는 일이 많으므로, 앞부분이 같은
/// 낱말도 같은 낱말로 본다.
pub fn align(old: &[Token], new: &[Token]) -> Vec<Option<usize>> {
    let score = |a: &Token, b: &Token| {
        let (x, y) = (a.stem(), b.stem());
        match () {
            () if a.struck != b.struck => 0,
            () if x == y => 3,
            () if !x.is_empty() && !y.is_empty() && (x.starts_with(y) || y.starts_with(x)) => 2,
            () => 0,
        }
    };
    let head = old.iter().zip(new).take_while(|(a, b)| score(a, b) == 3).count();
    let (rest_old, rest_new) = (&old[head..], &new[head..]);
    // best[i][j]는 rest_old[i..]와 rest_new[j..]에서 얻을 수 있는 가장 높은 점수.
    let mut best = vec![vec![0; rest_new.len() + 1]; rest_old.len() + 1];
    for i in (0..rest_old.len()).rev() {
        for j in (0..rest_new.len()).rev() {
            let matched = match score(&rest_old[i], &rest_new[j]) {
                0 => 0,
                score => score + best[i + 1][j + 1],
            };
            best[i][j] = matched.max(best[i + 1][j]).max(best[i][j + 1]);
        }
    }
    let mut kept: Vec<Option<usize>> = (0..head).map(Some).collect();
    let mut i = 0;
    for j in 0..rest_new.len() {
        while i < rest_old.len() && best[i][j] == best[i + 1][j] {
            i += 1;
        }
        let matched = i < rest_old.len() && best[i][j] > best[i][j + 1];
        kept.push(matched.then_some(head + i));
        i += usize::from(matched);
    }
    kept
}

/// 없어지는 낱말이 사라지는 모습.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// 잘못 알아들었던 말. 흔적 없이 바꾼다.
    Plain,
    /// 자동 포맷이 뺀 말. 줄을 긋고 접는다.
    Struck,
    /// 이미 줄이 그어져 있던 말. 접기만 한다.
    Folded,
    /// 자동 포맷이 표기를 바꾼 말. 새 표기에 자리를 내준다.
    Swapped,
}

/// 앞 글의 낱말마다 사라지는 모습. 남는 낱말이면 `None`. `removed`는 자동 포맷이 뺀 낱말이고, 다듬은 글이 아니면 `None`.
pub fn exits(old: &[Token], new: &[Token], kept: &[Option<usize>], removed: Option<&[String]>) -> Vec<Option<Exit>> {
    let mut stays = vec![false; old.len()];
    kept.iter().flatten().for_each(|&i| stays[i] = true);
    let exit = |token: &Token| match removed {
        _ if token.struck => Exit::Folded,
        Some(removed) if removed.iter().any(|word| word == token.stem()) => Exit::Struck,
        _ => Exit::Plain,
    };
    let mut exits: Vec<_> = old.iter().zip(stays).map(|(token, stays)| (!stays).then(|| exit(token))).collect();
    if removed.is_none() {
        return exits;
    }
    // 새 낱말이 들어온 자리에서 없어진 낱말은 표기가 바뀐 것이다. 펼쳐지는 말은 들어온 것으로 보지 않는다.
    let (mut from, mut added) = (0, false);
    let end = (Some(old.len()), false);
    for (kept, struck) in kept.iter().copied().zip(new.iter().map(|token| token.struck)).chain([end]) {
        let Some(i) = kept else {
            added |= !struck;
            continue;
        };
        if added {
            let plain = exits[from..i].iter_mut().filter(|exit| **exit == Some(Exit::Plain));
            plain.for_each(|exit| *exit = Some(Exit::Swapped));
        }
        (from, added) = (i + 1, false);
    }
    exits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Vec<Token> {
        tokens(text, &[])
    }

    /// 새 글의 낱말 가운데 새로 나타나는 것은 대괄호로 묶어 적는다.
    fn shown(old: &str, new: &str) -> String {
        let (old, new) = (plain(old), plain(new));
        let word = |(token, kept): (&Token, Option<usize>)| match kept {
            Some(_) => token.word().to_owned(),
            None => format!("[{}]", token.word()),
        };
        new.iter().zip(align(&old, &new)).map(word).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn words_added_at_the_end_leave_the_rest_alone() {
        assert_eq!(shown("다음 주", "다음 주 발표 자료는"), "다음 주 [발표] [자료는]");
        assert_eq!(shown("", "다음 주"), "[다음] [주]");
    }

    #[test]
    fn a_word_that_got_longer_or_punctuated_stays() {
        assert_eq!(shown("자료는 보낼", "자료는 보낼게요. 그럼"), "자료는 보낼게요. [그럼]");
        assert_eq!(shown("만들고 금요일 오전에", "만들고, 금요일 오전에 같이"), "만들고, 금요일 오전에 [같이]");
        assert_eq!(shown("네, 네", "네. 네,"), "네. 네,");
    }

    #[test]
    fn only_the_corrected_word_changes() {
        assert_eq!(shown("다음 주 발표는 세 시", "다음 주 발표를 세 시"), "다음 주 [발표를] 세 시");
        assert_eq!(shown("하나 둘 셋", "하나 셋"), "하나 셋");
        assert_eq!(shown("오전에 같이 보면", "오전에 다 같이 한번 보면"), "오전에 [다] 같이 [한번] 보면");
        assert_eq!(shown("하나 둘", "셋 넷"), "[셋] [넷]");
    }

    #[test]
    fn repeated_words_are_not_counted_twice() {
        assert_eq!(shown("네 네", "네"), "네");
        assert_eq!(shown("네", "네 네"), "네 [네]");
    }

    #[test]
    fn tokens_join_back_into_the_text() {
        for text in ["안녕하세요.  반갑습니다", "今日は晴れ OK です。", "할 일\n1. 우유\n\n끝", ""]
        {
            assert_eq!(concat(&plain(text)), text);
        }
        let words = |text| plain(text).into_iter().map(|t| t.text).collect::<Vec<_>>();
        assert_eq!(words("今日は OK です"), ["今", "日", "は ", "OK ", "で", "す"]);
        assert_eq!(words("일\n1. 우유\n\n끝"), ["일\n", "1. ", "우유\n\n", "끝"]);
    }

    #[test]
    fn list_items_are_found_line_by_line() {
        let items = |text| lines(&plain(text)).map(is_item).collect::<Vec<_>>();
        assert_eq!(items("살 것\n1. 우유 두 개\n10. 달걀\n- 빵\n끝."), [false, true, true, true, false]);
        assert_eq!(items("1. "), [false]);
        assert_eq!(items("3.5 킬로"), [false]);
    }

    /// 앞 글에서 없어지는 낱말과 그 모습.
    fn gone(old: &[Token], new: &[Token], removed: &[&str]) -> Vec<(String, Exit)> {
        let removed: Vec<_> = removed.iter().map(|word| (*word).to_owned()).collect();
        let exits = exits(old, new, &align(old, new), Some(&removed));
        old.iter().zip(exits).filter_map(|(token, exit)| Some((token.word().to_owned(), exit?))).collect()
    }

    fn list(expected: &[(&str, Exit)]) -> Vec<(String, Exit)> {
        expected.iter().map(|(word, exit)| ((*word).to_owned(), *exit)).collect()
    }

    #[test]
    fn refined_words_leave_in_the_way_they_were_changed() {
        let gone = |old, new, removed: &[&str]| gone(&plain(old), &plain(new), removed);
        assert_eq!(gone("음, 내일 봐요", "내일 봐요.", &["음"]), list(&[("음,", Exit::Struck)]));
        assert_eq!(
            gone("내일 세 시 아니 네 시에 봐요", "내일 4시에 봐요", &["세", "시", "아니"]),
            list(&[
                ("세", Exit::Struck),
                ("시", Exit::Struck),
                ("아니", Exit::Struck),
                ("네", Exit::Swapped),
                ("시에", Exit::Swapped)
            ])
        );
        assert_eq!(gone("제가 제가 할게요", "제가 할게요", &["제가"]), list(&[("제가", Exit::Struck)]));
        assert_eq!(gone("모여서 봐요", "봐요", &[]), list(&[("모여서", Exit::Plain)]));
    }

    #[test]
    fn what_was_said_unfolds_and_folds_back() {
        let struck = 0.."제가 ".len();
        let said = tokens("제가 제가 네 시에 갈게요", std::slice::from_ref(&struck));
        let refined = plain("제가 4시에 갈게요");
        assert_eq!(said.iter().map(|t| t.struck).collect::<Vec<_>>(), [true, false, false, false, false]);
        // 줄을 그은 "제가"가 아니라 남아 있던 "제가"가 자리를 지킨다.
        assert_eq!(align(&refined, &said), [None, Some(0), None, None, Some(2)]);
        assert_eq!(gone(&refined, &said, &["제가"]), list(&[("4시에", Exit::Swapped)]));
        assert_eq!(
            gone(&said, &refined, &["제가"]),
            list(&[("제가", Exit::Folded), ("네", Exit::Swapped), ("시에", Exit::Swapped)])
        );
    }

    #[test]
    fn marks_stay_with_their_letters() {
        let words = |text: &str| tokens(text, &[]).iter().map(|token| token.text.clone()).collect::<Vec<_>>();
        assert_eq!(words("か\u{3099}き"), ["か\u{3099}", "き"]);
        assert_eq!(words("葛\u{e0100}城"), ["葛\u{e0100}", "城"]);
        assert_eq!(words("今👩\u{200d}👧"), ["今", "👩\u{200d}👧"]);
    }
}
