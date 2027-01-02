//! 답에 적을 수 있는 것을 정하는 규칙.

use super::Format;

/// 지금까지 적은 글에 무엇을 이어 적어도 되는지 정하는 규칙. 토큰의 경계는 글자나 낱말의 경계와 다르므로 UTF-8 바이트로 묻는다.
pub trait Rule {
    /// `bytes`를 이어 적어도 되는지 여부. 글자의 가운데에서 끝날 수 있다. 앞부분을 적을 수 없으면 전체도 적을 수 없어야 한다.
    fn fits(&self, bytes: &[u8]) -> bool;

    /// `bytes`를 적었다. [`fits`](Self::fits)가 참인 것만 넣는다.
    fn take(&mut self, bytes: &[u8]);

    /// 여기에서 글을 끝내도 되는지 여부.
    fn may_end(&self) -> bool;
}

/// 규칙이 허락하는 토큰 가운데 점수가 가장 높은 것을 고른다.
pub(super) struct Ruled<'a> {
    pub rule: &'a mut dyn Rule,
    pub format: &'a dyn Format,
    pub ends: &'a [u32],
}

impl Ruled<'_> {
    /// `best`는 점수가 가장 높은 토큰이다. 적을 수 있는 것이 없으면 `None`이다.
    pub fn pick(&mut self, best: u32, logits: &[f32]) -> Option<u32> {
        let token = if self.allows(best) { Some(best) } else { self.next_best(logits) };
        if let Some(token) = token.filter(|token| !self.ends.contains(token)) {
            self.rule.take(self.format.bytes(token));
        }
        token
    }

    fn allows(&self, token: u32) -> bool {
        if self.ends.contains(&token) {
            return self.rule.may_end();
        }
        // 바이트가 없는 것은 글이 아닌 제어 토큰이다.
        let bytes = self.format.bytes(token);
        !bytes.is_empty() && self.rule.fits(bytes)
    }

    fn next_best(&self, logits: &[f32]) -> Option<u32> {
        // 어휘는 몇십만 개이고 대부분은 첫 바이트부터 적을 수 없다.
        let starts: [bool; 256] = std::array::from_fn(|byte| self.rule.fits(&[byte as u8]));
        let mut best = None;
        for (token, &score) in (0..).zip(logits) {
            if best.is_some_and(|(top, _)| score <= top) {
                continue;
            }
            let starts = self.format.bytes(token).first().is_some_and(|&byte| starts[usize::from(byte)]);
            if (starts || self.ends.contains(&token)) && self.allows(token) {
                best = Some((score, token));
            }
        }
        best.map(|(_, token)| token)
    }
}
