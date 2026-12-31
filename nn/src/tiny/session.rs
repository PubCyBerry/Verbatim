//! 모델 하나로 음성을 글로 바꾼다.

use std::{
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
    transcript::Transcript,
};

/// 침묵을 줄이고 토큰의 시각을 세는 단위. encoder의 출력 하나와 같은 40 ms다.
const FRAME: usize = 640;
/// 음성 뒤에 붙이는 침묵. 모델은 뒤를 조금 더 들어야 마지막 낱말을 적는다.
const TAIL: usize = 12_800;
/// 말소리로 보기 시작하는 확률과 말소리가 끝난 것으로 보는 확률.
const ON: f32 = 0.5;
const OFF: f32 = 0.35;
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
        for range in chunk::split(pcm) {
            let started = Instant::now();
            let voiced = self.voiced(&pcm[range.clone()])?;
            let mut heard: Vec<f32> = Vec::with_capacity(range.len() + TAIL);
            for frame in kept(&voiced) {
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
            // 토큰을 따라간다.
            let is_empty = tokens.as_ref().is_some_and(Vec::is_empty);
            if is_empty && voiced.iter().filter(|voiced| **voiced).count() >= HEARD {
                tokens = encoded.and_then(|encoded| self.decoder.greedy(encoded, stop));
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
        }
        texts.retain(|text| !text.is_empty());
        out.text = texts.join(" ");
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

fn text(pieces: &[String], tokens: &[Token]) -> String {
    let written = tokens.iter().filter(|token| token.id != SKIPPED).filter_map(|token| pieces.get(token.id as usize));
    let text: String = written.map(String::as_str).filter(|piece| !is_control(piece)).collect();
    text.replace('▁', " ").trim().to_owned()
}

/// `<unk>`나 `<reserved23>`처럼 글이 아닌 토큰인지 여부.
fn is_control(piece: &str) -> bool {
    piece.len() > 2 && piece.starts_with('<') && piece.ends_with('>')
}

#[cfg(test)]
mod tests {
    use super::{SKIPPED, Token, kept, text};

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
}
