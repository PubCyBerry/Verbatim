//! 글과 음성을 맞춰 단어마다 시작과 끝을 구한다.
//!
//! CTC head의 점수로 단어가 나오는 구간을 찾고, 단어 경계 head의 점수로 그 근처에서 경계를 고른다. 모델을 만든
//! 쪽의 `align_word_timestamps`와 같은 방법이다.

use super::config::SUBSAMPLING;
use crate::{
    Result,
    gguf::Gguf,
    text::{Tokenizer, unicode},
};

/// 경계를 CTC가 찾은 자리에서 이만큼(mel 프레임)까지만 옮긴다.
const WINDOW: usize = 48;
/// 한 단어의 가장 짧은 길이(mel 프레임).
const MIN_LENGTH: usize = 6;
/// 옮긴 거리(mel 프레임)마다 빼는 점수.
const PENALTY: f64 = 0.05;
/// 이보다 작은 점수는 갈 수 없는 자리를 뜻한다.
const UNREACHABLE: f64 = -1e18;

/// 시작과 끝이 있는 단어. 단위는 mel 프레임(10 ms)이다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

/// 글을 CTC head의 어휘로 바꾸는 표.
pub struct Labels {
    /// 토큰마다의 label. 빈 글이 되는 토큰은 -1, CTC의 어휘에 없는 토큰은 -2.
    of_token: Vec<i32>,
}

/// 단어와 그 단어의 label. label은 [`Targets::classes`]의 자리다.
struct Target {
    text: String,
    labels: Vec<usize>,
}

/// 음성에 맞출 글.
pub struct Targets {
    words: Vec<Target>,
    /// 글에 나온 CTC의 분류. 점수를 이 순서로 넣는다.
    pub classes: Vec<usize>,
}

impl Labels {
    pub fn load(gguf: &Gguf, tokenizer: &Tokenizer) -> Result<Self> {
        let of_token = gguf.integers("stt.cohere_v2.ctc.token_to_label")?;
        if of_token.len() != tokenizer.len() {
            return Err("the CTC labels do not match the vocabulary".into());
        }
        Ok(Self { of_token })
    }

    /// `lenient`가 false이면 CTC의 어휘에 없는 글자가 있을 때 `None`이다.
    pub fn targets(&self, tokenizer: &Tokenizer, text: &str, language: Option<&str>, lenient: bool) -> Option<Targets> {
        // 언어를 모르면 글자를 본다. 일본어와 중국어는 띄어쓰기가 없어 글 전체가 단어 하나가 된다.
        let language = language.unwrap_or(if unicode::is_chinese_or_japanese(text) { "ja" } else { "auto" });
        let mut words: Vec<Vec<u32>> = Vec::new();
        for id in tokenizer.encode(text) {
            let starts = unicode::is_unspaced(language) || tokenizer.piece(id).starts_with(Tokenizer::WORD_START);
            match words.last_mut() {
                Some(word) if !starts => word.push(id),
                _ => words.push(vec![id]),
            }
        }
        let mut targets = Targets { words: Vec::new(), classes: Vec::new() };
        for word in words {
            let text = tokenizer.join(word.into_iter());
            let mut labels = Vec::new();
            for id in tokenizer.encode(&unicode::normalize_ctc(&text, language)) {
                match self.of_token[id as usize] {
                    -2 if !lenient => return None,
                    label => {
                        let Ok(label) = usize::try_from(label) else { continue };
                        let known = targets.classes.iter().position(|&class| class == label);
                        labels.push(known.unwrap_or_else(|| {
                            targets.classes.push(label);
                            targets.classes.len() - 1
                        }));
                    }
                }
            }
            targets.words.push(Target { text, labels });
        }
        Some(targets)
    }
}

/// 정렬에 쓰는 점수.
pub struct Scores<'a> {
    /// CTC head의 점수 `[encoder 프레임][분류의 수 + 1]`. 분류의 순서는 [`Targets::classes`]이고 마지막이 blank다. 모든 경로가
    /// 프레임마다 점수 하나를 더하므로 확률로 바꾸지 않아도 고르는 경로가 같다.
    pub ctc: &'a [f32],
    /// 단어 경계 head의 출력. mel 프레임마다 (시작, 끝).
    pub boundary: &'a [[f32; 2]],
}

impl Targets {
    /// 단어마다 시작과 끝을 구한다. 정렬할 수 없으면 비어 있다.
    pub fn place(self, scores: &Scores) -> Vec<Word> {
        let classes = self.classes.len() + 1;
        place(self.words, classes, scores).unwrap_or_default()
    }
}

fn place(targets: Vec<Target>, classes: usize, scores: &Scores) -> Option<Vec<Word>> {
    let labels: Vec<usize> = targets.iter().flat_map(|word| word.labels.iter().copied()).collect();
    let frames = scores.boundary.len().div_ceil(SUBSAMPLING);
    let spans = forced_align(scores.ctc, classes, frames, &labels)?;
    let mut spans = spans.into_iter();
    let mut words = Vec::new();
    for target in targets.into_iter().filter(|target| !target.labels.is_empty()) {
        let mut own = spans.by_ref().take(target.labels.len());
        let (start, mut end) = own.next()?;
        if let Some((_, last)) = own.last() {
            end = last;
        }
        words.push(Word { text: target.text, start: start * SUBSAMPLING, end: end * SUBSAMPLING });
    }

    let log_sigmoid = |x: f32| f64::from(x.min(0.0) - (-x.abs()).exp().ln_1p());
    let side = |side: usize| {
        let mut side: Vec<f64> = scores.boundary.iter().map(|score| log_sigmoid(score[side])).collect();
        // 마지막 단어는 마지막 프레임 바로 다음에서 끝날 수 있다.
        side.extend(side.last().copied());
        side
    };
    place_boundaries(&side(0), &side(1), &mut words)?;
    Some(words)
}

/// CTC의 규칙에 맞는 가장 가능성 높은 경로에서 label마다 나오는 프레임의 범위.
fn forced_align(ctc: &[f32], classes: usize, frames: usize, labels: &[usize]) -> Option<Vec<(usize, usize)>> {
    let blank = classes - 1;
    let repeats = labels.windows(2).filter(|pair| pair[0] == pair[1]).count();
    if labels.is_empty() || frames < labels.len() + repeats || frames * classes > ctc.len() {
        return None;
    }
    // 상태 2i + 1은 i번째 label, 짝수는 그 사이의 blank다.
    let states = 2 * labels.len() + 1;
    let class = |state: usize| if state.is_multiple_of(2) { blank } else { labels[state / 2] };
    let mut previous = vec![f32::NEG_INFINITY; states];
    let mut current = previous.clone();
    let mut back = vec![0u8; frames * states];
    for (frame, back) in back.chunks_exact_mut(states).enumerate() {
        let row = &ctc[frame * classes..][..classes];
        // 남은 프레임으로 끝까지 갈 수 없는 상태와 아직 닿을 수 없는 상태는 보지 않는다.
        let first = states.saturating_sub(2 * (frames - frame));
        let last = (2 * frame + 2).min(states);
        current.fill(f32::NEG_INFINITY);
        for state in first..last {
            let mut best = if frame == 0 { 0.0 } else { previous[state] };
            if frame > 0 {
                let skips = !state.is_multiple_of(2) && state > 1 && labels[state / 2] != labels[state / 2 - 1];
                let one = if state > 0 { previous[state - 1] } else { f32::NEG_INFINITY };
                let two = if skips { previous[state - 2] } else { f32::NEG_INFINITY };
                if two > one && two > best {
                    (best, back[state]) = (two, 2);
                } else if one > best && one > two {
                    (best, back[state]) = (one, 1);
                }
            }
            current[state] = best + row[class(state)];
        }
        std::mem::swap(&mut previous, &mut current);
    }

    let mut state = if previous[states - 1] > previous[states - 2] { states - 1 } else { states - 2 };
    if previous[state] == f32::NEG_INFINITY {
        return None;
    }
    let mut spans = vec![(usize::MAX, 0); labels.len()];
    for frame in (0..frames).rev() {
        if !state.is_multiple_of(2) {
            let span = &mut spans[state / 2];
            *span = (frame, span.1.max(frame + 1));
        }
        state = state.checked_sub(usize::from(back[frame * states + state]))?;
    }
    Some(spans)
}

/// 단어의 시작과 끝을 경계 점수가 높은 자리로 옮긴다. 순서와 가장 짧은 길이를 지키는 조합 가운데 점수의 합이 가장
/// 높은 것을 고른다.
fn place_boundaries(starts: &[f64], ends: &[f64], words: &mut [Word]) -> Option<()> {
    struct Column {
        low: usize,
        /// 이 자리까지의 점수 가운데 가장 높은 값과 그 자리(`low`에서의 거리).
        best: Vec<(f64, usize)>,
        /// 자리마다 고른 앞 경계의 자리.
        back: Vec<usize>,
        values: Vec<f64>,
    }
    let mut columns: Vec<Column> = Vec::new();
    for index in 0..2 * words.len() {
        let word = &words[index / 2];
        let is_end = !index.is_multiple_of(2);
        let (anchor, scores) = if is_end { (word.end, ends) } else { (word.start, starts) };
        let (low, high) = (anchor.saturating_sub(WINDOW), (anchor + WINDOW).min(starts.len() - 1));
        if low > high {
            return None;
        }
        let gap = if is_end { MIN_LENGTH } else { 0 };
        let mut column = Column { low, best: Vec::new(), back: Vec::new(), values: Vec::new() };
        for (position, score) in scores.iter().enumerate().take(high + 1).skip(low) {
            let mut value = score - PENALTY * position.abs_diff(anchor) as f64;
            let mut back = 0;
            if let Some(previous) = columns.last() {
                let latest = position.checked_sub(gap + previous.low);
                let (best, from) =
                    latest.map_or((UNREACHABLE, 0), |latest| previous.best[latest.min(previous.best.len() - 1)]);
                value = if best > UNREACHABLE / 2.0 { value + best } else { UNREACHABLE };
                back = from;
            }
            let at = position - low;
            let best = match column.best.last() {
                Some(&best) if best.0 > value => best,
                _ => (value, at),
            };
            column.best.push(best);
            column.back.push(back);
            column.values.push(value);
        }
        if column.best.last()?.0 < UNREACHABLE / 2.0 {
            return None;
        }
        columns.push(column);
    }

    let mut at = match columns.last() {
        None => return Some(()),
        // 점수가 같으면 앞의 자리다.
        Some(column) => {
            (0..column.values.len()).rev().max_by(|&a, &b| column.values[a].total_cmp(&column.values[b]))?
        }
    };
    for (index, column) in columns.iter().enumerate().rev() {
        let word = &mut words[index / 2];
        *(if index.is_multiple_of(2) { &mut word.start } else { &mut word.end }) = column.low + at;
        at = column.back[at];
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_frames_of_each_label() {
        // 분류 a, b, blank. 프레임마다 가장 높은 분류: a a _ a b
        let rows = [[5., 0., 0.], [5., 0., 0.], [0., 0., 5.], [5., 0., 1.], [0., 5., 0.]];
        let ctc = rows.concat();
        assert_eq!(forced_align(&ctc, 3, 5, &[0, 0, 1]), Some(vec![(0, 2), (3, 4), (4, 5)]));
        assert_eq!(forced_align(&ctc, 3, 5, &[1]), Some(vec![(4, 5)]));
        // 되풀이된 label 사이에는 blank가 있어야 하므로 프레임이 모자란다.
        assert_eq!(forced_align(&ctc, 3, 5, &[0, 0, 0, 0]), None);
    }

    #[test]
    fn boundaries_move_to_high_scores_and_keep_the_order() {
        let mut starts = vec![-9.0; 101];
        let mut ends = starts.clone();
        (starts[12], ends[31], starts[31], ends[70]) = (0.0, 0.0, 0.0, 0.0);
        let word = |start, end| Word { text: String::new(), start, end };
        let mut words = [word(16, 24), word(40, 64)];
        place_boundaries(&starts, &ends, &mut words).unwrap();
        assert_eq!(words, [word(12, 31), word(31, 70)]);
    }
}
