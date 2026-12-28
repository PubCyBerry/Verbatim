//! 앞에 나온 글을 옮겨 적을 때 쓰는 초안.
//!
//! 모델은 생각하면서 고칠 글을 그대로 옮겨 적고, 이미 적은 생각도 되풀이한다. 방금 쓴 두 토큰이 앞에서도 나왔으면 그 뒤에 이어진 토큰을 초안으로 쓴다.

use std::collections::HashMap;

use crate::generate::Draft;

pub(crate) struct Quote {
    /// 옮겨 적을 수 있는 글과, 그 뒤에 이어 쓴 토큰.
    said: Vec<u32>,
    /// 이어진 두 토큰마다 마지막으로 나온 곳의 바로 뒤. `said`의 끝에 있는 두 토큰은 뒤에 토큰이 올 때 넣는다.
    after: HashMap<[u32; 2], usize>,
    /// 초안이 시작하는 자리. 초안이 없으면 `said`의 끝이다.
    at: usize,
}

impl Quote {
    pub(crate) fn new(source: &[u32]) -> Self {
        let mut quote = Self { said: Vec::with_capacity(2 * source.len()), after: HashMap::new(), at: 0 };
        source.iter().for_each(|&token| quote.push(token));
        quote.at = quote.said.len();
        quote
    }

    fn push(&mut self, token: u32) {
        if let Some(&pair) = self.said.last_chunk() {
            self.after.insert(pair, self.said.len());
        }
        self.said.push(token);
    }
}

impl Draft for Quote {
    fn next(&self) -> &[u32] {
        &self.said[self.at..]
    }

    fn follow(&mut self, accepted: usize, token: u32) {
        let end = self.at + accepted;
        // 넣은 것이 모두 맞고 그다음도 맞았으면 옮겨 적던 곳에서 이어 간다.
        let goes_on = self.said.get(end) == Some(&token);
        for index in self.at..end {
            self.push(self.said[index]);
        }
        self.push(token);
        let found = || self.said.last_chunk().and_then(|pair| self.after.get(pair)).copied();
        self.at = if goes_on { end + 1 } else { found().unwrap_or(self.said.len()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quoted_text_is_guessed_after_two_tokens() {
        let mut quote = Quote::new(&[1, 2, 3, 4, 5, 6]);
        assert!(quote.next().is_empty());
        quote.follow(0, 9);
        quote.follow(0, 2);
        assert!(quote.next().is_empty(), "one token is not enough");
        quote.follow(0, 3);
        assert_eq!(quote.next()[..3], [4, 5, 6]);
        // 하나만 맞고 다른 말로 바꿔 적었다.
        quote.follow(1, 8);
        assert!(quote.next().is_empty());
        // 바꿔 적은 말도 다음에는 짐작한다.
        quote.follow(0, 3);
        quote.follow(0, 4);
        assert_eq!(quote.next()[..2], [8, 3]);
        // 초안의 앞부분만 넣었고 그다음 토큰도 맞았으면 이어 간다.
        quote.follow(0, 8);
        assert_eq!(quote.next()[..2], [3, 4]);
    }

    #[test]
    fn repeated_words_are_guessed_even_without_a_source() {
        let mut quote = Quote::new(&[]);
        assert!(quote.next().is_empty());
        for token in [1, 2, 1, 2] {
            quote.follow(0, token);
        }
        assert_eq!(quote.next(), [1, 2]);
        quote.follow(2, 1);
        assert_eq!(quote.said, [1, 2, 1, 2, 1, 2, 1]);
        assert_eq!(quote.next(), [2, 1]);
    }
}
