//! 모델 하나로 음성을 글로 바꾼다.

use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

use super::{Decoder, Encoder, Fbank, File, Token};
use crate::{
    Result,
    audio::{Vad, vad},
    cohere::chunk,
    generate::Stop,
    kernels::Pool,
    transcript::{Transcript, Word},
};

/// 침묵을 줄이고 토큰의 시각을 세는 단위. encoder의 출력 하나와 같은 40 ms다.
const FRAME: usize = 640;
/// 음성 뒤에 붙이는 침묵. 모델은 뒤를 조금 더 들어야 마지막 낱말을 적는다.
const TAIL: usize = 12_800;
/// 말소리로 보기 시작하는 확률과 말소리가 끝난 것으로 보는 확률.
const ON: f32 = 0.5;
const OFF: f32 = 0.35;
/// 모델은 소리가 난 뒤 이만큼의 프레임을 더 듣고 토큰을 낸다. Cohere Transcribe 2 Nano가 낸 시각과 견준 낱말 796개의 가운데값이다.
const DELAY: usize = 7;
/// 낱말의 마지막 토큰이 나온 뒤로 그 낱말이 이어진다고 보는 시간과, 낱말의 가장 짧은 길이.
const LAST_MS: usize = 160;
const LEAST_MS: usize = 10;
/// 함께 이어 가는 글의 수.
const BEAM: usize = 4;
/// 말소리가 이만큼은 있어야 빈 글을 다시 찾는다.
const HEARD: usize = 5;
/// 글로 적지 않는 토큰. 다른 언어의 모델에서는 말이 끝났음을 나타낸다. 한국어 모델에서는 큰따옴표이고, 원래 구현도 적지 않는다.
const SKIPPED: u32 = 12;

pub struct Session {
    pool: Pool,
    fbank: Fbank,
    vad: Vad,
    encoder: Encoder,
    decoder: Decoder,
    pieces: Vec<String>,
    language: String,
}

impl Session {
    /// `bytes`는 압축을 푼 모델 파일이다.
    pub fn new(bytes: Vec<u8>, threads: usize) -> Result<Self> {
        let file = File::parse(bytes)?;
        let mut pool = Pool::new(threads);
        let encoder = Encoder::load(&file, &mut pool, 0)?;
        let decoder = Decoder::load(&file, &mut pool, encoder.width())?;
        let language = file.setting("lang.0").ok_or("the model file has no language")?.to_owned();
        let pieces = file.pieces;
        Ok(Self { pool, fbank: Fbank::default(), vad: Vad::new(), encoder, decoder, pieces, language })
    }

    /// 모델이 받아쓰는 언어의 코드.
    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn set_threads(&mut self, threads: usize) {
        if threads != self.pool.threads() {
            self.pool = Pool::new(threads);
        }
    }

    /// 계산에 쓰는 메모리를 돌려준다.
    pub fn trim(&mut self) {
        self.encoder.trim();
    }

    /// 다시 놓은 가중치의 바이트 수.
    pub fn size(&self) -> usize {
        self.encoder.size() + self.decoder.size()
    }

    pub fn transcribe(&mut self, pcm: &[f32], stop: &AtomicBool) -> Result<Transcript> {
        let mut out = Transcript::default();
        let mut texts = Vec::new();
        let mut spoken = 0;
        for range in chunk::split(pcm) {
            let started = Instant::now();
            let voiced = self.voiced(&pcm[range.clone()])?;
            let kept = kept(&voiced);
            let voiced = voiced.iter().filter(|voiced| **voiced).count();
            spoken += voiced;
            let mut heard: Vec<f32> = Vec::with_capacity(range.len() + TAIL);
            for frame in &kept {
                heard.extend_from_slice(
                    &pcm[range.start + frame * FRAME..range.end.min(range.start + (frame + 1) * FRAME)],
                );
            }
            heard.resize(heard.len() + TAIL, 0.0);
            let mel = self.fbank.compute(&heard);
            out.times.mel += started.elapsed();

            let started = Instant::now();
            let encoded = self.encoder.run(&mut self.pool, &mel, stop);
            out.times.encoder += started.elapsed();
            let started = Instant::now();
            let mut tokens = encoded.and_then(|encoded| self.decoder.beam(encoded, BEAM, stop));
            // 짧은 말이나 흐린 말에서는 아무것도 적지 않은 글의 확률이 가장 높을 때가 있다. 말소리가 있었으면 프레임마다 가장 나은
            // 토큰을 따라간다. 그렇게 찾은 글에 한글이 없으면 "왜?"를 "TV."로 적은 것처럼 틀린 글이므로 비워 둔다. 영어로 한 말은
            // 처음의 방법으로도 로마자로 나온다.
            let is_empty = tokens.as_ref().is_some_and(Vec::is_empty);
            if is_empty && voiced >= HEARD {
                tokens = encoded.and_then(|encoded| self.decoder.greedy(encoded, stop));
                if let Some(found) = &mut tokens
                    && !is_likely(&text(&self.pieces, found), &self.language)
                {
                    found.clear();
                }
            }
            out.times.decoder += started.elapsed();
            let Some(tokens) = tokens else {
                debug_assert!(stop.load(Ordering::Relaxed));
                out.stop = Stop::Aborted;
                break;
            };
            out.tokens += tokens.len();
            out.encoded += heard.len();
            texts.push(text(&self.pieces, &tokens));
            out.words.extend(words(&self.pieces, &tokens, &kept, range));
        }
        texts.retain(|text| !text.is_empty());
        out.text = texts.join(" ");
        out.unwritten = out.text.is_empty() && spoken >= HEARD && out.stop == Stop::End;
        Ok(out)
    }

    /// 40 ms마다 말소리인지 여부.
    fn voiced(&mut self, pcm: &[f32]) -> Result<Vec<bool>> {
        self.vad.reset();
        let (mut speaking, mut out) = (false, vec![false; pcm.len().div_ceil(FRAME)]);
        let mut windows = Vec::with_capacity(pcm.len() / vad::FRAME);
        self.vad.feed(pcm, |probability| {
            speaking = probability > ON || speaking && probability > OFF;
            windows.push(speaking);
        })?;
        for (frame, out) in out.iter_mut().enumerate() {
            // 이 프레임이 끝날 때까지 다 들은 마지막 창의 판단을 쓴다.
            let done = ((frame + 1) * FRAME / vad::FRAME).min(windows.len());
            *out = done > 0 && windows[done - 1];
        }
        Ok(out)
    }
}

/// 모델에 들려줄 프레임. 처음의 침묵은 1초만, 1.6초보다 긴 침묵은 앞뒤 0.8초만 남긴다. 침묵이 길면 모델이 문장을 통째로 빠뜨린다.
fn kept(voiced: &[bool]) -> Vec<usize> {
    let mut out = Vec::with_capacity(voiced.len());
    let mut start = 0;
    for run in voiced.chunk_by(|a, b| a == b) {
        let end = start + run.len();
        let is_first = !voiced[..start].contains(&true);
        out.extend((start..end).filter(|&frame| {
            let (since, left) = (frame - start, end - frame);
            let keeps =
                if is_first && end < voiced.len() { left <= 25 } else { run.len() <= 40 || since < 20 || left <= 20 };
            run[0] || keeps
        }));
        start = end;
    }
    out
}

/// 낱말마다의 시각. 모델은 `kept`의 프레임만 이어서 들었으므로 원래 음성의 자리로 되돌린다. `range`는 음성에서 들은 부분의 샘플이다.
///
/// 모델은 낱말이 끝나는 때를 내지 않는다. 마지막 토큰에서 조금 뒤와 다음 낱말의 처음 가운데 이른 쪽으로 본다.
fn words(pieces: &[String], tokens: &[Token], kept: &[usize], range: Range<usize>) -> Vec<Word> {
    let (first, last) = (range.start / 16, range.end / 16);
    let place = |frame: usize| {
        let heard = kept.get(frame.saturating_sub(DELAY));
        heard.map_or(last, |frame| (first + frame * FRAME / 16).min(last))
    };
    let mut words: Vec<Word> = Vec::new();
    for token in tokens {
        let Some(piece) = written(pieces, token) else { continue };
        let at = place(token.frame);
        if piece.starts_with('▁') || words.is_empty() {
            words.push(Word { text: String::new(), start_ms: at, end_ms: at + LAST_MS });
        }
        let word = words.last_mut().expect("a word was just added");
        word.text.push_str(piece.trim_start_matches('▁'));
        // 문장 부호는 말이 끝나고 한참 뒤에 나오기도 한다.
        if piece.contains(char::is_alphanumeric) {
            word.end_ms = at + LAST_MS;
        }
    }
    words.retain(|word| !word.text.is_empty());
    // 한 프레임에서 여러 낱말이 나올 수 있다. 시작이 겹치지 않게 조금씩 뒤로 옮기고, 음성의 끝을 넘으면 앞으로 옮긴다.
    let mut least = first;
    for word in &mut words {
        word.start_ms = word.start_ms.max(least);
        least = word.start_ms + LEAST_MS;
        word.end_ms = word.end_ms.max(least);
    }
    let mut next = last;
    for word in words.iter_mut().rev() {
        word.start_ms = word.start_ms.min(next.saturating_sub(LEAST_MS));
        word.end_ms = word.end_ms.min(next);
        next = word.start_ms;
    }
    words
}

fn text(pieces: &[String], tokens: &[Token]) -> String {
    let text: String = tokens.iter().filter_map(|token| written(pieces, token)).collect();
    text.replace('▁', " ").trim().to_owned()
}

/// 토큰이 적는 글. 낱말의 첫 토큰은 `▁`로 시작한다. 글로 적지 않는 토큰이면 `None`이다.
fn written<'a>(pieces: &'a [String], token: &Token) -> Option<&'a str> {
    let piece = pieces.get(token.id as usize).filter(|_| token.id != SKIPPED)?;
    (!is_control(piece)).then_some(piece)
}

/// 다시 찾은 글이 `language`로 한 말일 수 있는지 여부. 한국어 모델에서는 한글이 있어야 한다.
fn is_likely(text: &str, language: &str) -> bool {
    language != "ko" || text.contains(|c| matches!(c, '가'..='힣'))
}

/// `<unk>`나 `<reserved23>`처럼 글이 아닌 토큰인지 여부.
fn is_control(piece: &str) -> bool {
    piece.len() > 2 && piece.starts_with('<') && piece.ends_with('>')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_silence_is_shortened() {
        let voiced = [vec![false; 50], vec![true; 10], vec![false; 60], vec![true; 5], vec![false; 30]].concat();
        let expected: Vec<usize> = (25..60).chain(60..80).chain(100..120).chain(120..155).collect();
        assert_eq!(kept(&voiced), expected);
        assert_eq!(kept(&[false; 30]), (0..30).collect::<Vec<_>>());
    }

    #[test]
    fn control_tokens_are_not_written() {
        let mut pieces: Vec<String> = vec![String::new(); SKIPPED as usize];
        pieces.extend(["\"", "▁안녕", "하세요", "<unk>", "<dup:ko:.>", "</s>", "▁<", "."].map(str::to_owned));
        let tokens: Vec<Token> = (0..pieces.len()).map(|id| Token { id: id as u32, frame: 0, score: 0.0 }).collect();
        assert_eq!(text(&pieces, &tokens), "안녕하세요 <.");
    }

    #[test]
    fn words_are_placed_in_the_speech_that_was_not_shortened() {
        let pieces = ["", "▁안", "녕", "▁", "하", "."].map(str::to_owned);
        let token = |id: u32, frame: usize| Token { id, frame: frame + DELAY, score: 0.0 };
        // 침묵을 줄여 셋째 프레임의 다음이 원래의 열한째 프레임이다.
        let kept = [0, 1, 2, 10, 11, 12];
        let placed = |tokens: &[Token], start: usize| {
            let words = words(&pieces, tokens, &kept, start..start + 13 * FRAME);
            words.into_iter().map(|word| (word.text, word.start_ms, word.end_ms)).collect::<Vec<_>>()
        };
        let word = |text: &str, start: usize, end: usize| (text.to_owned(), start, end);
        let tokens = [token(1, 0), token(2, 1), token(3, 3), token(4, 3), token(5, 5)];
        // 문장 부호는 낱말의 끝을 늦추지 않는다.
        assert_eq!(placed(&tokens, 16_000), [word("안녕", 1000, 1200), word("하.", 1400, 1520)]);
        assert_eq!(text(&pieces, &tokens), "안녕 하.");
        // 바로 이어 말하면 다음 낱말의 처음에서 끝난다.
        assert_eq!(placed(&[token(1, 0), token(1, 2)], 0), [word("안", 0, 80), word("안", 80, 240)]);
        // 한 프레임에서 나온 낱말과, 모델에 덧붙인 침묵에서 나와 음성의 끝으로 보는 낱말도 차례가 있다.
        let crowded = [token(1, 1), token(1, 1), token(1, 8), token(1, 9)];
        assert_eq!(
            placed(&crowded, 0),
            [word("안", 40, 50), word("안", 50, 200), word("안", 500, 510), word("안", 510, 520)]
        );
        // 소리를 듣고 늦게 내는 만큼 앞으로 옮기면 음성의 처음에 모이기도 한다.
        let early = [Token { id: 1, frame: 2, score: 0.0 }, Token { id: 1, frame: 5, score: 0.0 }];
        assert_eq!(placed(&early, 0), [word("안", 0, 10), word("안", 10, 160)]);
    }

    #[test]
    fn a_text_found_again_must_have_hangul() {
        assert!(is_likely("우산 챙겨.", "ko") && is_likely("OK 알겠어.", "ko"));
        assert!(!is_likely("TV.", "ko") && !is_likely("", "ko"));
        assert!(is_likely("Thank you.", "en"));
    }
}
