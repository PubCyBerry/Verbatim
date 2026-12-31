//! 전사에 쓰는 decoder. crate 밖에서 실행하다가 실패하면 CPU가 이어받는다.

use std::sync::Arc;

use super::config::{Config, DECODER};
use crate::{
    Result,
    decoder::{Decoder, Near},
    generate::{Insert, Model, SCORED},
    gguf::Gguf,
    kernels::Pool,
    prefix::Saved,
    store,
};

/// GPU처럼 이 crate의 CPU 코드가 아닌 곳에서 실행하는 decoder. 오류를 돌려주면 그 뒤로는 부르지 않고 모두 CPU에서 한다.
pub trait ExternalDecoder: Send {
    /// encoder의 출력(`[프레임][decoder width]`)으로 새 전사를 시작한다.
    fn start(&mut self, encoded: &[f32]) -> Result<()>;

    /// 토큰을 이어서 넣고, `from`번째부터 토큰마다 그다음에 올 가능성이 가장 높은 토큰을 `best`에 더한다. `logits`에는
    /// [`Model::logits`]가 돌려줄 점수를 쓴다.
    fn advance(&mut self, tokens: &[u32], from: usize, best: &mut Vec<u32>, logits: &mut Vec<f32>) -> Result<()>;

    /// 상태에서 앞의 토큰 `len`개만 남긴다.
    fn truncate(&mut self, len: usize);

    /// 계산에 쓰는 메모리를 돌려준다. 상태도 비운다.
    fn trim(&mut self);
}

pub(super) struct Decoding {
    gguf: Arc<Gguf>,
    config: Config,
    external: Option<Box<dyn ExternalDecoder>>,
    /// `external`이 있으면 실패할 때까지 읽지 않는다.
    cpu: Option<Decoder>,
    /// `external`이 실패하면 CPU에 다시 넣을 음성과 토큰.
    encoded: Vec<f32>,
    tokens: Vec<u32>,
    best: Vec<u32>,
    logits: Vec<f32>,
    /// 고른 토큰 다음으로 가까웠던 것. [`Decoder::watch`]와 [`Decoder::near`]가 하는 일과 같다.
    watched: Vec<u32>,
    near: Vec<Near>,
    /// CPU용 decoder를 읽지 못한 까닭.
    error: Option<crate::Error>,
    /// 생긴 실패. 전사가 끝날 때 결과로 옮긴다.
    pub failures: Vec<String>,
}

impl Decoding {
    pub fn new(
        gguf: &Arc<Gguf>,
        config: &Config,
        external: Option<Box<dyn ExternalDecoder>>,
        watched: Vec<u32>,
        pool: &mut Pool,
    ) -> Result<Self> {
        let mut decoding = Self {
            gguf: gguf.clone(),
            config: config.clone(),
            external,
            cpu: None,
            encoded: Vec::new(),
            tokens: Vec::new(),
            best: Vec::new(),
            logits: Vec::new(),
            watched,
            near: Vec::new(),
            error: None,
            failures: Vec::new(),
        };
        if decoding.external.is_none() {
            decoding.load(pool)?;
        }
        Ok(decoding)
    }

    /// CPU용 decoder를 읽는다. 파일로 저장한 가중치가 있으면 그것으로 바꾼다.
    pub fn load(&mut self, pool: &mut Pool) -> Result<()> {
        let decoder = |pool: &mut Pool| Decoder::load(&self.gguf, &self.config.decoder, &DECODER, pool);
        let mut cpu = self.gguf.part(store::DECODER, pool, decoder)?;
        cpu.watch(self.watched.clone());
        self.cpu = Some(cpu);
        Ok(())
    }

    /// encoder의 출력으로 새 전사를 시작한다. 계산할 decoder가 없으면 오류다.
    pub fn start(&mut self, pool: &mut Pool, encoded: &mut [f32]) -> Result<()> {
        self.error = None;
        if let Some(external) = &mut self.external {
            self.tokens.clear();
            self.encoded.clear();
            self.encoded.extend_from_slice(encoded);
            if let Err(e) = external.start(encoded) {
                self.give_up(pool, &e);
            }
        } else {
            // 앞에서 메모리가 모자라 읽지 못했으면 다시 읽어 본다.
            if self.cpu.is_none() {
                self.load(pool)?;
            }
            if let Some(cpu) = &mut self.cpu {
                cpu.start(pool, encoded);
            }
        }
        self.check()
    }

    /// 상태의 `at`번째 토큰부터, 그다음 토큰을 고를 때 가까웠던 것.
    pub fn near(&self, at: usize) -> &[Near] {
        match &self.cpu {
            Some(cpu) => cpu.near(at),
            None => self.near.get(at..self.tokens.len()).unwrap_or_default(),
        }
    }

    /// 적어 둔 토큰을 지운다.
    pub fn forget_near(&mut self) {
        self.near = Vec::new();
        if let Some(cpu) = &mut self.cpu {
            cpu.forget_near();
        }
    }

    /// 이 crate의 CPU 코드가 아닌 곳에서 실행하는지 여부.
    pub fn has_external(&self) -> bool {
        self.external.is_some()
    }

    /// 다음 전사부터 CPU에서 실행한다.
    pub fn leave_external(&mut self) {
        self.external = None;
        (self.encoded, self.tokens) = (Vec::new(), Vec::new());
    }

    /// CPU가 이어받지 못했으면 오류를 돌려준다. 그때 나온 토큰은 쓰면 안 된다.
    pub fn check(&mut self) -> Result<()> {
        self.error.take().map_or(Ok(()), Err)
    }

    /// `external`을 버리고 CPU용 decoder를 같은 상태로 만든다.
    fn give_up(&mut self, pool: &mut Pool, error: &crate::Error) {
        self.failures.push(format!("external decoder: {error}"));
        self.external = None;
        let mut encoded = std::mem::take(&mut self.encoded);
        let tokens = std::mem::take(&mut self.tokens);
        if let Err(e) = self.load(pool) {
            self.error = Some(e);
        }
        if let Some(cpu) = &mut self.cpu {
            cpu.start(pool, &mut encoded);
            // 가까웠던 토큰의 기록도 다시 만들려면 모든 자리의 점수가 필요하다.
            cpu.advance(pool, &tokens, None, 0);
        }
    }
}

impl Model for Decoding {
    fn advance(&mut self, pool: &mut Pool, tokens: &[u32], insert: Option<Insert>, from: usize) -> &[u32] {
        self.best.clear();
        let mut done = 0;
        // 점수는 한 번에 `SCORED`개까지만 남으므로 나눠 넣고 그때마다 가까웠던 토큰을 적는다.
        while let Some(external) = self.external.as_mut().filter(|_| done < tokens.len()) {
            assert!(insert.is_none(), "the decoder only reads tokens");
            let part = &tokens[done..tokens.len().min(done + SCORED)];
            let from = from.saturating_sub(done).min(part.len());
            let found = self.best.len();
            if let Err(e) = external.advance(part, from, &mut self.best, &mut self.logits) {
                self.best.truncate(found);
                self.give_up(pool, &e);
                break;
            }
            let first = self.tokens.len() + from;
            self.tokens.extend_from_slice(part);
            self.near.resize(self.tokens.len(), Near::default());
            let scores = self.logits.chunks_exact(self.config.decoder.vocab);
            for ((near, scores), best) in self.near[first..].iter_mut().zip(scores).zip(&self.best[found..]) {
                *near = Near::new(scores, *best as usize, &self.watched);
            }
            done += part.len();
        }
        let (rest, from) = (&tokens[done..], from.saturating_sub(done));
        if self.external.is_some() {
            return &self.best;
        }
        match &mut self.cpu {
            Some(cpu) => {
                let found = cpu.advance(pool, rest, insert, from);
                if done == 0 {
                    return found;
                }
                self.best.extend_from_slice(found);
            }
            // CPU용 decoder도 읽지 못했으면 해독을 바로 끝낸다. 부르는 쪽은 `check`로 안다.
            None => {
                self.best.resize(self.best.len() + rest.len().saturating_sub(from), self.config.decoder.end);
                self.logits.clear();
                self.logits.resize(self.best.len() * self.config.decoder.vocab, 0.0);
            }
        }
        &self.best
    }

    fn truncate(&mut self, len: usize) -> usize {
        if let Some(external) = &mut self.external {
            external.truncate(len);
            self.tokens.truncate(len);
            return self.tokens.len();
        }
        self.cpu.as_mut().map_or(0, |cpu| cpu.truncate(len))
    }

    fn rewind(&self) -> usize {
        usize::MAX
    }

    fn len(&self) -> usize {
        match &self.cpu {
            Some(cpu) => cpu.len(),
            None => self.tokens.len(),
        }
    }

    fn max_tokens(&self) -> usize {
        self.config.decoder.max_tokens
    }

    fn end(&self) -> u32 {
        self.config.decoder.end
    }

    fn logits(&self, index: usize) -> &[f32] {
        let vocab = self.config.decoder.vocab;
        self.cpu.as_ref().map_or_else(|| &self.logits[index * vocab..][..vocab], |cpu| cpu.logits(index))
    }

    /// 음성 인식 모델은 상태를 저장하지 않는다.
    fn save_state(&self, _out: &mut Vec<u8>) {}

    fn load_state(&mut self, _len: usize, _saved: &mut Saved) -> Option<()> {
        None
    }

    fn trim(&mut self) {
        if let Some(external) = &mut self.external {
            external.trim();
        }
        if let Some(cpu) = &mut self.cpu {
            cpu.trim();
        }
        (self.encoded, self.tokens, self.logits) = (Vec::new(), Vec::new(), Vec::new());
        self.near = Vec::new();
    }

    fn memory(&self) -> Vec<(&'static str, usize)> {
        self.cpu.as_ref().map_or_else(Vec::new, Model::memory)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// `starts`번 시작하고 나서 실패하는 decoder.
    struct Lost {
        starts: usize,
    }

    impl ExternalDecoder for Lost {
        fn start(&mut self, _encoded: &[f32]) -> Result<()> {
            self.starts = self.starts.checked_sub(1).ok_or("the device is lost")?;
            Ok(())
        }

        fn advance(&mut self, _: &[u32], _: usize, _: &mut Vec<u32>, _: &mut Vec<f32>) -> Result<()> {
            Err("the device is lost".into())
        }

        fn truncate(&mut self, _len: usize) {}

        fn trim(&mut self) {}
    }

    /// 두 decoder를 모두 쓰지 못하면 빈 글이 아니라 오류가 된다. CPU용을 읽을 수 있게 되면 다시 쓴다.
    #[test]
    #[ignore = "needs model files"]
    fn having_no_decoder_is_an_error() {
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/cohere-transcribe-2.0-nano-Q8_0.gguf");
        let gguf = Arc::new(Gguf::open(&model).unwrap());
        let config = Config::load(&gguf).unwrap();
        // 파일과 크기가 달라 읽지 못한다.
        let mut wrong = config.clone();
        wrong.decoder.ff_width += 32;
        let mut pool = Pool::new(2);
        let mut encoded = vec![0.1; 4 * config.decoder.width];
        for starts in [0, 1] {
            let mut decoding =
                Decoding::new(&gguf, &wrong, Some(Box::new(Lost { starts })), Vec::new(), &mut pool).unwrap();
            let started = decoding.start(&mut pool, &mut encoded);
            assert_eq!(started.is_ok(), starts == 1);
            if starts == 1 {
                assert_eq!(decoding.advance(&mut pool, &[1, 2], None, 1), [config.decoder.end]);
                assert!(decoding.check().is_err());
            }
            assert_eq!(decoding.failures, ["external decoder: the device is lost"]);
            // 다음 전사도 조용히 끝나지 않는다.
            assert!(decoding.start(&mut pool, &mut encoded).is_err());
            decoding.config = config.clone();
            decoding.start(&mut pool, &mut encoded).unwrap();
            assert_eq!(decoding.advance(&mut pool, &[1, 2], None, 0).len(), 2);
            decoding.check().unwrap();
        }
    }
}
