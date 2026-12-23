//! 앞에서 전사한 글을 다음 전사의 초안으로 쓴다.

use crate::generate::Draft;

/// 초안이 어긋난 뒤에 처음 넣는 토큰 수. 다 맞으면 두 배씩 늘린다.
const RETRY: usize = 8;
/// 어긋난 뒤에 초안에서 같은 토큰을 찾는 범위.
const SEARCH: usize = 8;

pub struct Previous<'a> {
    tokens: &'a [u32],
    /// 다음에 넣을 자리.
    at: usize,
    /// 한 번에 넣는 토큰 수의 한도.
    ahead: usize,
}

impl<'a> Previous<'a> {
    pub fn new(tokens: &'a [u32]) -> Self {
        Self { tokens, at: 0, ahead: usize::MAX }
    }
}

impl Draft for Previous<'_> {
    fn next(&self) -> &[u32] {
        let rest = self.tokens.get(self.at..).unwrap_or_default();
        &rest[..rest.len().min(self.ahead)]
    }

    /// 가까운 곳에 같은 토큰이 있으면 그다음부터 잇는다. 없으면 토큰 하나가 바뀐 것으로 본다. 실제로는 끼어든 토큰이어서 한
    /// 칸을 더 갔을 수 있으므로 한 칸 앞에서부터 찾는다.
    fn follow(&mut self, accepted: usize, token: u32) {
        self.ahead = if accepted == self.next().len() { self.ahead.saturating_mul(2) } else { RETRY };
        self.at += accepted;
        let start = self.at.saturating_sub(1);
        let near = self.tokens.iter().skip(start).take(SEARCH).position(|&other| other == token);
        self.at = near.map_or(self.at + 1, |near| start + near + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_draft_continues_after_a_changed_an_added_and_a_missing_token() {
        let tokens = [10, 11, 12, 13, 14, 15];
        let follow = |truth: &[u32]| {
            let mut draft = Previous { tokens: &tokens, at: 2, ahead: usize::MAX };
            for &token in truth {
                if draft.next().first() == Some(&token) { draft.at += 1 } else { draft.follow(0, token) }
            }
            draft.next().to_vec()
        };
        assert_eq!(follow(&[99]), [13, 14, 15]);
        assert_eq!(follow(&[99, 12]), [13, 14, 15]);
        assert_eq!(follow(&[14]), [15]);
        assert_eq!(follow(&[1, 2, 3, 4, 5, 6]), [] as [u32; 0]);
    }
}
