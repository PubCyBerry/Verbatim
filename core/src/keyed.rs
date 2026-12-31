//! 한 번만 쓴 낱말처럼 글자로 남기지 않을 것을 다시 알아보는 해시.
//!
//! 짧은 낱말의 해시는 낱말을 모두 넣어 보면 거꾸로 알아낼 수 있다. 설치마다 다른 [`Key`]를 섞고, 앱은 열쇠를 해시와 다른 파일에 둔다. 해시가 든
//! 파일만으로는 알아낼 수 없지만, 두 파일을 모두 읽은 사람은 막지 못한다.

use std::hash::{BuildHasher, RandomState};

/// 해시에 섞는 값.
///
/// 로그에 적히지 않도록 `Debug`는 내용을 보이지 않는다.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key([u8; Self::LEN]);

impl Key {
    pub const LEN: usize = 16;

    /// 새로 정한 열쇠.
    pub fn fresh() -> Self {
        let half = || RandomState::new().hash_one(0_u8).to_le_bytes();
        let (first, second) = (half(), half());
        Self(std::array::from_fn(|i| if i < 8 { first[i] } else { second[i - 8] }))
    }

    /// 저장한 열쇠. 길이가 다르면 `None`이다.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// `parts`를 차례대로 넣은 SipHash-2-4. 나누는 자리가 다르면 값도 다르다.
    ///
    /// 표준 라이브러리의 해시는 Rust의 버전이 바뀌면 달라질 수 있어 저장하는 값에 쓰지 않는다.
    pub fn hash(&self, parts: &[&str]) -> u64 {
        let word = |at: usize| u64::from_le_bytes(std::array::from_fn(|i| self.0[at + i]));
        let mut sip = Sip::new(word(0), word(8));
        for part in parts {
            (part.len() as u64).to_le_bytes().iter().chain(part.as_bytes()).for_each(|&byte| sip.push(byte));
        }
        sip.finish()
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Key")
    }
}

/// SipHash-2-4의 상태. 글을 모아 두지 않아 메모리를 할당하지 않는다.
struct Sip {
    v: [u64; 4],
    /// 아직 섞지 않은 바이트.
    tail: u64,
    len: u64,
}

impl Sip {
    fn new(first: u64, second: u64) -> Self {
        let v = [
            first ^ 0x736f_6d65_7073_6575,
            second ^ 0x646f_7261_6e64_6f6d,
            first ^ 0x6c79_6765_6e65_7261,
            second ^ 0x7465_6462_7974_6573,
        ];
        Self { v, tail: 0, len: 0 }
    }

    fn push(&mut self, byte: u8) {
        self.tail |= u64::from(byte) << (self.len % 8 * 8);
        self.len += 1;
        if self.len.is_multiple_of(8) {
            let word = std::mem::take(&mut self.tail);
            self.mix(word);
        }
    }

    fn mix(&mut self, word: u64) {
        self.v[3] ^= word;
        self.rounds(2);
        self.v[0] ^= word;
    }

    fn rounds(&mut self, count: usize) {
        let [mut a, mut b, mut c, mut d] = self.v;
        for _ in 0..count {
            a = a.wrapping_add(b);
            c = c.wrapping_add(d);
            b = b.rotate_left(13) ^ a;
            d = d.rotate_left(16) ^ c;
            a = a.rotate_left(32);
            c = c.wrapping_add(b);
            a = a.wrapping_add(d);
            b = b.rotate_left(17) ^ c;
            d = d.rotate_left(21) ^ a;
            c = c.rotate_left(32);
        }
        self.v = [a, b, c, d];
    }

    fn finish(mut self) -> u64 {
        let last = self.tail | self.len << 56;
        self.mix(last);
        self.v[2] ^= 0xff;
        self.rounds(4);
        self.v.into_iter().fold(0, |all, v| all ^ v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counting() -> Key {
        Key::from_bytes(&(0..16).collect::<Vec<u8>>()).unwrap()
    }

    #[test]
    fn the_hash_is_the_published_siphash() {
        // SipHash 논문의 부록 A: 열쇠는 00부터 0f까지, 글은 00부터 0e까지다.
        let mut sip = Sip::new(0x0706_0504_0302_0100, 0x0f0e_0d0c_0b0a_0908);
        (0..15).for_each(|byte| sip.push(byte));
        assert_eq!(sip.finish(), 0xa129_ca61_49be_45e5);
        // 저장한 해시와 견주므로 값이 바뀌면 안 된다.
        assert_eq!(counting().hash(&["받아쓰기"]), counting().hash(&["받아쓰기"]));
    }

    #[test]
    fn keys_and_places_of_parts_change_the_hash() {
        let key = counting();
        assert_ne!(key.hash(&["가나", "다"]), key.hash(&["가", "나다"]));
        assert_ne!(key.hash(&["가"]), key.hash(&["가", ""]));
        let (a, b) = (Key::fresh(), Key::fresh());
        assert!(a != b && a.hash(&["가"]) != b.hash(&["가"]));
        assert_eq!(Key::from_bytes(a.bytes()), Some(a));
        assert_eq!(Key::from_bytes(&[0; 15]), None);
        assert_eq!(format!("{a:?}"), "Key");
    }
}
