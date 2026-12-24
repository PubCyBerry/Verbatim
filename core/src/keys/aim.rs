//! 글자 키의 경계를 눌렀을 때 어느 키를 누르려던 것인지 고른다.
//!
//! 두 가지를 배운다. 글쇠마다 손가락이 닿는 자리가 키의 가운데에서 얼마나 치우치는지와, 앞의 글쇠 다음에 어느 글쇠를 누르는지다.
//! 키의 안쪽을 누르면 배운 것과 상관없이 그 키다. 그래야 드문 글자도 겨눈 대로 적힌다.

use serde::{Deserialize, Serialize};

use super::{Board, Code, Key, Language, hangul};

/// 글쇠의 수. 두벌식과 QWERTY의 글자는 같은 자리에 있어 치우침을 함께 배운다.
const SLOTS: usize = 26;
/// 앞에 글자가 없을 때의 줄.
const START: usize = SLOTS;
const ROWS: usize = SLOTS + 1;

/// 키의 너비와 높이를 1로 보고, 가운데에서 이 거리 안을 누르면 그 키다.
const CORE: f32 = 0.3;
/// 손가락이 닿는 자리가 흩어지는 정도.
const SPREAD_X: f32 = 0.26;
const SPREAD_Y: f32 = 0.24;
/// 다음 글쇠의 가능성을 반영하는 정도. 1이면 배운 확률을 그대로 믿는다.
const TRUST: f32 = 0.7;
/// 배운 것이 적을 때 모든 글쇠가 같다고 보는 정도. 이 횟수만큼 고르게 눌렀다고 본다.
const PRIOR: f32 = 40.0;
/// 치우침의 한계와, 새로 배운 것이 차지하는 비율의 한계를 정하는 횟수.
const FARTHEST: f32 = 0.25;
const SLOWEST: u16 = 60;
/// 처음 몇 번의 치우침을 조금만 믿게 하는 횟수.
const DOUBT: u16 = 8;

/// 누른 글쇠와 그때의 자리. 바로 지우면 잘못 누른 것으로 보고 배우지 않는다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    slot: usize,
    x: f32,
    y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Bias {
    x: f32,
    y: f32,
    count: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Aim {
    biases: Vec<Bias>,
    /// 언어마다 앞의 글쇠와 다음 글쇠를 이어 누른 횟수.
    hangul: Vec<u16>,
    latin: Vec<u16>,
}

impl Default for Aim {
    fn default() -> Self {
        let pairs = vec![0; ROWS * SLOTS];
        Self { biases: vec![Bias::default(); SLOTS], hangul: pairs.clone(), latin: pairs }
    }
}

impl Aim {
    /// 저장된 것의 크기가 맞지 않으면 처음부터 배운다.
    pub fn fit(&mut self) {
        let size = |aim: &Self| (aim.biases.len(), aim.hangul.len(), aim.latin.len());
        if size(self) != size(&Self::default()) {
            *self = Self::default();
        }
    }

    /// 누른 키와, 글자를 적는 키면 배울 것. `guess`가 `false`면 자리만 본다.
    pub fn pick(
        &self,
        board: &Board,
        (x, y): (f32, f32),
        before: Option<char>,
        guess: bool,
    ) -> Option<(Key, Option<Sample>)> {
        let mut hit = board.at(x, y)?;
        let super::Layer::Letters(language) = board.layer else { return Some((*hit, None)) };
        if guess
            && before.and_then(last_slot).is_some()
            && let Some(letter) = under_digit(board, hit, (x, y))
        {
            hit = letter;
        }
        if slot(hit).is_none() {
            return Some((*hit, None));
        }
        let before = before.and_then(last_slot).unwrap_or(START);
        let off = |key: &Key| {
            let (cx, cy) = key.rect.center();
            ((x - cx) / key.rect.w, (y - cy) / key.rect.h)
        };
        let (dx, dy) = off(hit);
        let mut chosen = *hit;
        if guess && (dx.abs() > CORE || dy.abs() > CORE) {
            let row = self.row(language, before);
            let total = row.iter().map(|&n| f32::from(n)).sum::<f32>() + PRIOR;
            let mut best = f32::NEG_INFINITY;
            for key in board.keys() {
                let ((dx, dy), Some(slot)) = (off(key), slot(key)) else { continue };
                if dx.abs() > 1.0 || dy.abs() > 1.0 {
                    continue;
                }
                let bias = self.biases[slot];
                let trust = f32::from(bias.count) / f32::from(bias.count + DOUBT);
                let (zx, zy) = ((dx - bias.x * trust) / SPREAD_X, (dy - bias.y * trust) / SPREAD_Y);
                let likely = (f32::from(row[slot]) + PRIOR / SLOTS as f32) / total;
                let score = TRUST * likely.ln() - (zx * zx + zy * zy) / 2.0;
                if score > best {
                    (best, chosen) = (score, *key);
                }
            }
        }
        let (x, y) = off(&chosen);
        let sample = slot(&chosen).map(|slot| Sample { slot, x, y });
        Some((chosen, sample))
    }

    /// 사용자가 지우지 않은 글쇠에서 손가락의 치우침을 배운다.
    pub fn learn(&mut self, sample: Sample) {
        let bias = &mut self.biases[sample.slot];
        bias.count = (bias.count + 1).min(SLOWEST);
        let rate = 1.0 / f32::from(bias.count);
        bias.x = (bias.x + (sample.x - bias.x) * rate).clamp(-FARTHEST, FARTHEST);
        bias.y = (bias.y + (sample.y - bias.y) * rate).clamp(-FARTHEST, FARTHEST);
    }

    /// 글에서 배운 것을 지우고 손가락의 치우침만 남긴다.
    pub fn forget_text(&mut self) {
        *self = Self { biases: std::mem::take(&mut self.biases), ..Self::default() };
    }

    /// 글에서 이어지는 글쇠를 배운다.
    pub fn read(&mut self, text: &str) {
        let mut before = START;
        for c in text.chars() {
            let mut typed = false;
            hangul::strokes(c, |jamo| {
                if let Some(slot) = char_slot(jamo) {
                    self.follow(Language::Hangul, before, slot);
                    (before, typed) = (slot, true);
                }
            });
            if !typed {
                let slot = char_slot(c.to_ascii_lowercase());
                if let Some(slot) = slot {
                    self.follow(Language::Latin, before, slot);
                }
                before = slot.unwrap_or(START);
            }
        }
    }

    fn row(&self, language: Language, before: usize) -> &[u16] {
        let pairs = if language == Language::Hangul { &self.hangul } else { &self.latin };
        &pairs[before * SLOTS..][..SLOTS]
    }

    fn follow(&mut self, language: Language, before: usize, slot: usize) {
        let pairs = if language == Language::Hangul { &mut self.hangul } else { &mut self.latin };
        let row = &mut pairs[before * SLOTS..][..SLOTS];
        if row[slot] == u16::MAX {
            row.iter_mut().for_each(|n| *n /= 2);
        }
        row[slot] += 1;
    }
}

/// 숫자 키의 아래쪽 끝을 눌렀을 때 바로 아래에 있는 글자 키. 낱말을 적는 중에는 숫자보다 윗줄의 글자를 누르려던 때가 많다.
fn under_digit<'a>(board: &'a Board, hit: &Key, (x, y): (f32, f32)) -> Option<&'a Key> {
    let digit = matches!(hit.code, Code::Char(c) if c.is_ascii_digit());
    if !digit || (y - hit.rect.center().1) / hit.rect.h <= CORE {
        return None;
    }
    board.at(x, hit.rect.y + hit.rect.h * 1.5).filter(|key| slot(key).is_some())
}

fn slot(key: &Key) -> Option<usize> {
    if let Code::Char(c) = key.code { char_slot(c) } else { None }
}

fn char_slot(c: char) -> Option<usize> {
    let key = if c.is_ascii_lowercase() { c as u8 } else { hangul::latin(c)? };
    Some(usize::from(key.to_ascii_lowercase() - b'a'))
}

/// 글자를 적을 때 마지막에 누른 글쇠.
fn last_slot(c: char) -> Option<usize> {
    let mut last = c.to_ascii_lowercase();
    hangul::strokes(c, |jamo| last = jamo);
    char_slot(last)
}

#[cfg(test)]
mod tests {
    use super::{super::Kind, *};

    const TEXT: &str = "오늘 회의는 세 시에 시작합니다 자료는 어제 보낸 메일에 있으니 미리 읽어 주세요 저녁에는 비가 온다고 하니 \
        우산을 챙기는 게 좋겠습니다 내일 아침에 역 앞에서 만나서 같이 가면 될 것 같아요 늦을 것 같으면 바로 연락해 주세요 \
        지난주에 말한 책은 도서관에서 빌릴 수 있었고 생각보다 훨씬 재미있어서 주말 동안 다 읽었습니다";

    /// 정규분포를 따르는 난수. 시드가 같으면 늘 같다.
    struct Noise(u32);

    impl Noise {
        fn uniform(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            (self.0 >> 8) as f32 / (1 << 24) as f32
        }

        fn normal(&mut self) -> f32 {
            (0..12).map(|_| self.uniform()).sum::<f32>() - 6.0
        }
    }

    fn board() -> Board {
        Board::new(super::super::Layer::Letters(Language::Hangul), Kind::Text, false)
    }

    /// 글을 치면서 잘못 누른 글쇠의 비율. 손가락은 (`bias.0`, `bias.1`)만큼 치우쳐 닿는다.
    fn mistakes(aim: &mut Aim, bias: (f32, f32), guess: bool, noise: &mut Noise) -> f32 {
        let board = board();
        let (mut wrong, mut all) = (0, 0);
        for word in TEXT.split_whitespace() {
            let mut before = None;
            for c in word.chars() {
                hangul::strokes(c, |jamo| {
                    let base = ('ㄱ'..='ㅣ').find(|&j| hangul::doubled(j) == jamo && j != jamo).unwrap_or(jamo);
                    let key = *board.find(Code::Char(base)).unwrap();
                    let (x, y) = key.rect.center();
                    let point = (
                        x + (bias.0 + noise.normal() * SPREAD_X) * key.rect.w,
                        y + (bias.1 + noise.normal() * SPREAD_Y) * key.rect.h,
                    );
                    let (picked, sample) = aim.pick(&board, point, before, guess).unwrap();
                    all += 1;
                    if picked == key {
                        aim.learn(sample.unwrap());
                    } else {
                        wrong += 1;
                    }
                    before = Some(jamo);
                });
            }
            aim.read(word);
        }
        wrong as f32 / all as f32
    }

    #[test]
    fn learning_makes_fewer_mistakes() {
        for bias in [(0.0, 0.0), (0.12, 0.15), (-0.1, 0.1)] {
            let mut noise = Noise(7);
            let mut aim = Aim::default();
            let mut runs = |guess| (0..20).map(|_| mistakes(&mut aim, bias, guess, &mut noise)).sum::<f32>() / 20.0;
            let plain = runs(false);
            runs(true);
            let learned = runs(true);
            println!("bias {bias:?}: {:.2}% -> {:.2}%", plain * 100.0, learned * 100.0);
            assert!(learned < plain * 0.8, "{bias:?} {plain} {learned}");
        }
    }

    #[test]
    fn the_middle_of_a_key_is_always_that_key() {
        let board = board();
        let mut aim = Aim::default();
        for _ in 0..200 {
            aim.read(TEXT);
        }
        for key in board.keys() {
            let (x, y) = key.rect.center();
            for (dx, dy) in [(0.0, 0.0), (0.29, 0.29), (-0.29, 0.29), (0.29, -0.29), (-0.29, -0.29)] {
                let point = (x + dx * key.rect.w, y + dy * key.rect.h);
                for before in [None, Some('ㅎ'), Some('가')] {
                    assert_eq!(aim.pick(&board, point, before, true).unwrap().0, *key);
                }
            }
        }
    }

    #[test]
    fn the_low_edge_of_a_digit_is_the_letter_below_within_a_word() {
        let aim = Aim::default();
        for (language, before) in [(Language::Hangul, '가'), (Language::Hangul, 'ㅎ'), (Language::Latin, 'a')] {
            let board = Board::new(super::super::Layer::Letters(language), Kind::Text, true);
            for digit in board.keys().iter().filter(|key| matches!(key.code, Code::Char('0'..='9'))) {
                let (x, y) = digit.rect.center();
                let at = |dy: f32| (x, y + dy * digit.rect.h);
                let pick = |dy, before, guess| aim.pick(&board, at(dy), before, guess).unwrap();

                let (letter, sample) = pick(0.4, Some(before), true);
                assert!(slot(&letter).is_some() && sample.is_some(), "{digit:?} {letter:?}");
                assert_eq!((letter.rect.x, letter.rect.w), (digit.rect.x, digit.rect.w));
                // 키의 가운데와 위쪽은 낱말을 적는 중에도 숫자다.
                for dy in [-0.49, 0.0, 0.29] {
                    assert_eq!(pick(dy, Some(before), true), (*digit, None));
                }
                // 낱말의 처음, 숫자나 부호의 뒤, 자리만 보는 입력란에서는 숫자다.
                for (before, guess) in [(None, true), (Some(' '), true), (Some('1'), true), (Some('.'), true)]
                    .into_iter()
                    .chain([(Some(before), false)])
                {
                    assert_eq!(pick(0.49, before, guess), (*digit, None), "{before:?} {guess}");
                }
            }
        }
    }

    #[test]
    fn a_blank_memory_picks_the_nearest_key() {
        let (board, aim) = (board(), Aim::default());
        for i in 0..100 {
            for j in 0..75 {
                let point = (i as f32 / 100.0 + 0.003, j as f32 / 100.0 + 0.003);
                let (key, _) = aim.pick(&board, point, None, true).unwrap();
                let near = board.at(point.0, point.1).unwrap();
                // 줄마다 키가 반 칸씩 어긋나 있어 줄의 경계에서는 가운데가 더 가까운 다른 줄의 키일 수 있다.
                assert!(key == *near || key.rect.y != near.rect.y, "{point:?} {key:?} {near:?}");
            }
        }
    }

    #[test]
    fn a_memory_of_the_wrong_size_is_dropped() {
        let mut aim = Aim { latin: vec![1; 3], ..Aim::default() };
        aim.fit();
        assert_eq!(aim, Aim::default());
    }
}
