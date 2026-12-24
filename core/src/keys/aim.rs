//! 글자 키의 경계를 눌렀을 때 어느 키를 누르려던 것인지 고른다.
//!
//! 두 가지를 배운다. 글쇠마다 손가락이 닿는 자리가 키의 가운데에서 얼마나 치우치는지와, 앞의 글쇠 다음에 어느 글쇠를 누르는지다.
//! 배운 것이 없을 때는 앱에 넣어 둔 [`first`]를 쓴다.
//! 키의 안쪽을 누르면 배운 것과 상관없이 그 키다. 그래야 드문 글자도 겨눈 대로 적힌다.

use serde::{Deserialize, Serialize};

use super::{Board, Code, Key, Language, first, hangul, lexicon};

/// 글쇠의 수. 두벌식과 QWERTY의 글자는 같은 자리에 있어 치우침을 함께 배운다.
pub const SLOTS: usize = 26;
/// 앞에 글자가 없을 때의 줄.
pub const START: usize = SLOTS;
pub const ROWS: usize = SLOTS + 1;

/// 키의 너비와 높이를 1로 보고, 가운데에서 이 거리 안을 누르면 그 키다.
const CORE: f32 = 0.3;
/// 손가락이 닿는 자리가 흩어지는 정도.
const SPREAD_X: f32 = 0.26;
const SPREAD_Y: f32 = 0.24;
/// 다음 글쇠의 가능성을 반영하는 정도. 1이면 배운 확률을 그대로 믿는다.
const TRUST: f32 = 0.7;
/// 배운 것이 적을 때 앱에 넣어 둔 확률을 믿는 정도. 이 횟수만큼 그 확률대로 눌렀다고 본다.
const PRIOR: f32 = 150.0;
/// 적는 중인 낱말의 글쇠가 이만큼 되면 앱에 든 낱말 목록에서 다음 글쇠를 찾아 `LISTED`만큼 섞는다. 더 짧으면 [`first`]와 다르지 않다.
const BEGUN: usize = 3;
const LISTED: f32 = 0.5;
/// 치우침의 한계와, 새로 배운 것이 차지하는 비율의 한계를 정하는 횟수.
const FARTHEST: f32 = 0.25;
const SLOWEST: u16 = 60;
/// 글쇠마다 배운 치우침이 적을 때 손 전체의 치우침을 믿는 정도. 이 횟수만큼 그 자리를 눌렀다고 본다.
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

    /// 누른 키와, 글자를 적는 키면 배울 것. `before`는 커서 앞의 글자 둘이고 마지막 글자가 먼저다. `typed`는 적는 중인 낱말의 글쇠다. `guess`가 `false`면 자리만 본다.
    pub fn pick(
        &self,
        board: &Board,
        (x, y): (f32, f32),
        before: [Option<char>; 2],
        typed: &[u8],
        guess: bool,
    ) -> Option<(Key, Option<Sample>)> {
        let mut hit = board.at(x, y)?;
        let super::Layer::Letters(language) = board.layer else { return Some((*hit, None)) };
        if guess
            && last_slots(language, before)[1] != START
            && let Some(letter) = under_digit(board, hit, (x, y))
        {
            hit = letter;
        }
        if slot(hit).is_none() {
            return Some((*hit, None));
        }
        let off = |key: &Key| {
            let (cx, cy) = key.rect.center();
            ((x - cx) / key.rect.w, (y - cy) / key.rect.h)
        };
        let (dx, dy) = off(hit);
        let mut chosen = *hit;
        if guess && (dx.abs() > CORE || dy.abs() > CORE) {
            let before = last_slots(language, before);
            let row = self.row(language, before[1]);
            let total = row.iter().map(|&n| f32::from(n)).sum::<f32>() + PRIOR;
            let hangul = |byte: &u8| byte & 0x80 != 0;
            let same = typed.last().is_some_and(|last| hangul(last) == (language == Language::Hangul));
            let listed = (typed.len() >= BEGUN && same).then(|| lexicon::following(typed)).flatten();
            let hand = self.hand();
            let mut best = f32::NEG_INFINITY;
            for key in board.keys() {
                let ((dx, dy), Some(slot)) = (off(key), slot(key)) else { continue };
                if dx.abs() > 1.0 || dy.abs() > 1.0 {
                    continue;
                }
                let (x, y) = self.bias(slot, hand);
                let (zx, zy) = ((dx - x) / SPREAD_X, (dy - y) / SPREAD_Y);
                // 배운 것은 바로 앞의 글쇠만 본다. 앱에 넣어 둔 것보다 그 글쇠를 얼마나 더 누르는지를, 앞의 글쇠 둘을 본 확률에 곱한다.
                let one = first::after_one(language, before[1], slot);
                let more = (f32::from(row[slot]) + PRIOR * one.exp()) / total;
                let likely = first::after_two(language, before, slot) + more.ln() - one;
                let likely = match &listed {
                    // 목록에 없는 낱말도 적을 수 있어야 한다.
                    Some(listed) => ((1.0 - LISTED) * likely.exp() + LISTED * listed[slot]).ln(),
                    None => likely,
                };
                let score = TRUST * likely - (zx * zx + zy * zy) / 2.0;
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

    /// 손 전체의 치우침. 글쇠마다 배운 것의 평균이다.
    fn hand(&self) -> (f32, f32) {
        let sum = self.biases.iter().fold((0.0, 0.0, f32::from(DOUBT)), |(x, y, all), bias| {
            let count = f32::from(bias.count);
            (x + bias.x * count, y + bias.y * count, all + count)
        });
        (sum.0 / sum.2, sum.1 / sum.2)
    }

    /// 글쇠 `slot`의 치우침. 적게 누른 글쇠는 손 전체의 치우침 `hand`에 가깝게 본다.
    fn bias(&self, slot: usize, hand: (f32, f32)) -> (f32, f32) {
        let bias = self.biases[slot];
        let (count, doubt) = (f32::from(bias.count), f32::from(DOUBT));
        let mix = |own: f32, hand: f32| (own * count + hand * doubt) / (count + doubt);
        (mix(bias.x, hand.0), mix(bias.y, hand.1))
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

/// 낱말의 글쇠에 쓰는 바이트가 있는 자리. 글자 키가 아니면 `None`이다.
pub fn byte_slot(byte: u8) -> Option<usize> {
    let key = (byte & 0x7f).to_ascii_lowercase();
    key.is_ascii_lowercase().then(|| usize::from(key - b'a'))
}

fn char_slot(c: char) -> Option<usize> {
    let key = if c.is_ascii_lowercase() { c as u8 } else { hangul::latin(c)? };
    Some(usize::from(key.to_ascii_lowercase() - b'a'))
}

/// 커서 앞의 글자 둘을 적을 때 마지막에 누른 글쇠 둘. 나중에 누른 것이 뒤에 있다. 다른 언어의 글자는 없는 것으로 본다.
fn last_slots(language: Language, before: [Option<char>; 2]) -> [usize; 2] {
    let mut slots = [START; 2];
    for c in before.into_iter().rev() {
        let mut typed = false;
        let mut push = |jamo| {
            if let Some(slot) = char_slot(jamo) {
                (slots, typed) = ([slots[1], slot], true);
            }
        };
        match c {
            Some(c) if language == Language::Hangul => {
                hangul::strokes(c, push);
            }
            Some(c) if c.is_ascii_alphabetic() => push(c.to_ascii_lowercase()),
            _ => {}
        }
        if !typed {
            slots = [START; 2];
        }
    }
    slots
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

    fn board(language: Language) -> Board {
        Board::new(super::super::Layer::Letters(language), Kind::Text, false)
    }

    /// 낱말마다 누를 키와, 그 키를 누르면 커서 앞에 남는 글자.
    fn words(language: Language, text: &str) -> Vec<Vec<(Key, char)>> {
        let board = board(language);
        let key = |c| *board.find(Code::Char(c)).unwrap();
        let word = |word: &str| {
            let mut keys = Vec::new();
            for c in word.chars() {
                match language {
                    Language::Hangul => {
                        hangul::strokes(c, |jamo| {
                            let base = ('ㄱ'..='ㅣ').find(|&j| hangul::doubled(j) == jamo && j != jamo).unwrap_or(jamo);
                            keys.push((key(base), jamo));
                        });
                    }
                    Language::Latin => {
                        let c = c.to_ascii_lowercase();
                        keys.extend(c.is_ascii_lowercase().then(|| (key(c), c)));
                    }
                }
            }
            keys
        };
        text.split_whitespace().map(word).filter(|word| !word.is_empty()).collect()
    }

    /// 글을 치면서 잘못 누른 글쇠의 비율. 손가락은 (`bias.0`, `bias.1`)만큼 치우쳐 닿는다.
    fn mistakes(
        aim: &mut Aim,
        language: Language,
        words: &[Vec<(Key, char)>],
        bias: (f32, f32),
        guess: bool,
        noise: &mut Noise,
    ) -> f32 {
        let board = board(language);
        let (mut wrong, mut all) = (0, 0);
        for word in words {
            let mut before = [None; 2];
            let mut typed = Vec::new();
            for &(key, c) in word {
                let (x, y) = key.rect.center();
                let point = (
                    x + (bias.0 + noise.normal() * SPREAD_X) * key.rect.w,
                    y + (bias.1 + noise.normal() * SPREAD_Y) * key.rect.h,
                );
                all += 1;
                // 자판의 위로 벗어나면 누른 키가 없다.
                match aim.pick(&board, point, before, &typed, guess) {
                    Some((picked, sample)) if picked == key => aim.learn(sample.unwrap()),
                    _ => wrong += 1,
                }
                before = [Some(c), before[0]];
                typed.push(hangul::latin(c).map_or(c as u8, |key| key | 0x80));
            }
            aim.read(&word.iter().map(|&(_, c)| c).collect::<String>());
        }
        wrong as f32 / all as f32
    }

    #[test]
    fn learning_makes_fewer_mistakes() {
        for bias in [(0.0, 0.0), (0.12, 0.15), (-0.1, 0.1)] {
            let mut noise = Noise(7);
            let mut aim = Aim::default();
            let words = words(Language::Hangul, TEXT);
            let mut runs = |guess| {
                (0..20).map(|_| mistakes(&mut aim, Language::Hangul, &words, bias, guess, &mut noise)).sum::<f32>()
                    / 20.0
            };
            let plain = runs(false);
            runs(true);
            let learned = runs(true);
            println!("bias {bias:?}: {:.2}% -> {:.2}%", plain * 100.0, learned * 100.0);
            assert!(learned < plain * 0.8, "{bias:?} {plain} {learned}");
        }
    }

    #[test]
    fn a_new_key_starts_from_the_hand() {
        let mut aim = Aim::default();
        assert_eq!(aim.bias(3, aim.hand()), (0.0, 0.0));
        for slot in [0, 1, 2] {
            (0..100).for_each(|_| aim.learn(Sample { slot, x: 0.1, y: 0.2 }));
        }
        (0..100).for_each(|_| aim.learn(Sample { slot: 4, x: -0.2, y: 0.0 }));
        let hand = aim.hand();
        assert!(hand.0 > 0.0 && hand.1 > 0.1, "{hand:?}");
        // 누른 적이 없는 글쇠는 손 전체를 따르고, 많이 누른 글쇠는 배운 자리를 따른다.
        assert_eq!(aim.bias(3, hand), hand);
        let (x, y) = aim.bias(4, hand);
        assert!(x < -0.15 && y < 0.05, "{x} {y}");
    }

    #[test]
    fn the_middle_of_a_key_is_always_that_key() {
        let board = board(Language::Hangul);
        let mut aim = Aim::default();
        for _ in 0..200 {
            aim.read(TEXT);
        }
        for key in board.keys() {
            let (x, y) = key.rect.center();
            for (dx, dy) in [(0.0, 0.0), (0.29, 0.29), (-0.29, 0.29), (0.29, -0.29), (-0.29, -0.29)] {
                let point = (x + dx * key.rect.w, y + dy * key.rect.h);
                for before in [[None; 2], [Some('ㅎ'), None], [Some('가'), Some('나')]] {
                    assert_eq!(aim.pick(&board, point, before, &[], true).unwrap().0, *key);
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
                let pick = |dy, before, guess| aim.pick(&board, at(dy), [before, None], &[], guess).unwrap();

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
    fn a_new_keyboard_already_makes_fewer_mistakes() {
        for bias in [(0.0, 0.0), (0.12, 0.15), (-0.1, 0.1)] {
            // 사람마다 처음 한 번 친 것을 모은다.
            let words = words(Language::Hangul, TEXT);
            let run = |guess| {
                let once =
                    |seed| mistakes(&mut Aim::default(), Language::Hangul, &words, bias, guess, &mut Noise(seed));
                (1..40).map(once).sum::<f32>() / 39.0
            };
            let (plain, first) = (run(false), run(true));
            println!("bias {bias:?}: {:.2}% -> {:.2}%", plain * 100.0, first * 100.0);
            assert!(first < plain * 0.75, "{bias:?} {plain} {first}");
        }
    }

    /// 파일의 글을 칠 때 틀리는 비율을 잰다. 앞의 절반은 배우는 데 쓰고, 뒤의 절반을 1,000타씩 나눠 새로 친다.
    ///
    /// ```text
    /// AIM_HANGUL=<글> AIM_LATIN=<글> cargo test --release -p verbatim-core --lib aim::tests::measure -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "글이 든 파일이 있어야 한다"]
    fn measure() {
        const STROKES: usize = 1000;
        let biases = [(0.0, 0.0), (0.12, 0.15), (-0.1, 0.1), (0.0, -0.12)];
        for (language, name) in [(Language::Hangul, "AIM_HANGUL"), (Language::Latin, "AIM_LATIN")] {
            let Ok(path) = std::env::var(name) else { continue };
            let words = words(language, &std::fs::read_to_string(path).unwrap());
            let (first, last) = words.split_at(words.len() / 2);
            let mut parts = vec![Vec::new()];
            for word in last {
                if parts.last().unwrap().iter().map(Vec::len).sum::<usize>() >= STROKES {
                    parts.push(Vec::new());
                }
                parts.last_mut().unwrap().push(word.clone());
            }
            // 1,000타가 되지 않는 끝은 버린다.
            parts.pop();
            for (name, guess, learned) in [("plain", false, false), ("new", true, false), ("learned", true, true)] {
                let rate = |bias| {
                    let mut aim = Aim::default();
                    if learned {
                        mistakes(&mut aim, language, first, bias, guess, &mut Noise(99));
                    }
                    let runs = (0..10 * parts.len()).map(|i| {
                        let mut noise = Noise(1 + 7919 * i as u32);
                        mistakes(&mut aim.clone(), language, &parts[i % parts.len()], bias, guess, &mut noise)
                    });
                    100.0 * runs.sum::<f32>() / (10 * parts.len()) as f32
                };
                let rates = biases.map(rate);
                println!("{language:?} {name}: {rates:.2?} average {:.2}%", rates.iter().sum::<f32>() / 4.0);
            }
        }
    }

    #[test]
    fn the_last_two_strokes_are_read() {
        let slots = |language, before: &str| {
            let mut last = before.chars().rev();
            let name = |slot| if slot == START { '-' } else { char::from(b'a' + slot as u8) };
            last_slots(language, [last.next(), last.next()]).map(name).iter().collect::<String>()
        };
        for (before, wanted) in [
            ("", "--"),
            ("ㄱ", "-r"),
            ("가", "rk"),
            ("간", "ks"),
            ("않", "sg"),
            ("가ㄴ", "ks"),
            ("가 ", "--"),
            (" ㄲ", "-r"),
        ] {
            assert_eq!(slots(Language::Hangul, before), wanted, "{before:?}");
        }
        for (before, wanted) in [("t", "-t"), ("Th", "th"), ("a h", "-h"), ("가h", "-h"), ("h.", "--")] {
            assert_eq!(slots(Language::Latin, before), wanted, "{before:?}");
        }
        assert_eq!(slots(Language::Hangul, "ab"), "--");
    }

    #[test]
    fn a_memory_of_the_wrong_size_is_dropped() {
        let mut aim = Aim { latin: vec![1; 3], ..Aim::default() };
        aim.fit();
        assert_eq!(aim, Aim::default());
    }
}
