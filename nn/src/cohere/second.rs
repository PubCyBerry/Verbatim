//! 이미 받아쓴 음성을 다른 언어로 한 번 더 받아쓰고, 두 글이 얼마나 그럴듯한지 견준다.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    Style, chunk,
    session::{Session, Written},
};
use crate::{
    Result,
    doubt::chance,
    draft::Previous,
    generate::{Limits, Model, SCORED, Stop, generate, leave_repeats},
    transcript::Times,
};

/// 다른 언어로 받아쓴 글.
#[derive(Clone, Debug, PartialEq)]
pub struct Second {
    pub text: String,
    /// 이 글의 로그 확률이 처음 글보다 높은 정도. 저마다의 언어로 잰다.
    pub gain: f32,
    /// 처음 글의 낱말마다, 그 낱말을 이루는 토큰의 로그 확률 가운데 가장 낮은 것.
    pub lowest: Vec<f32>,
}

impl Session {
    /// `first`로 받아쓴 음성을 언어 `to`로 다시 받아쓴다. `first`의 언어는 `from`이다.
    ///
    /// 언어의 점수가 `from`보다 `least`만큼도 가깝지 않으면 그 언어로 말하지 않은 것으로 보고 `None`이다. 그때는 글을 만들지 않으므로 빠르다.
    /// 음성이 encoder 한 번에 들어가지 않거나, 도중에 멈췄거나, 글을 끝맺지 못해도 `None`이다. 앞서 전사한 음성과 같으면 encoder를 다시
    /// 실행하지 않는다.
    pub fn again(
        &mut self,
        pcm: &[f32],
        first: &str,
        [from, to]: [&str; 2],
        style: Style,
        least: f32,
        stop: &AtomicBool,
    ) -> Result<Option<Second>> {
        if first.trim().is_empty() || chunk::split(pcm).len() > 1 {
            return Ok(None);
        }
        let prompts = [self.config.prompt(Some(from), style)?, self.config.prompt(Some(to), style)?];
        // 앞 구간과 함께 들은 글은 이 음성만 듣고 쓴 것과 다를 수 있어 상태를 되살리지 못한다.
        let same = self.history.is(pcm);
        self.continue_from(pcm);
        let (mut times, aborted) = (Times::default(), || stop.load(Ordering::Relaxed));
        if !self.encode(pcm, 0..pcm.len(), false, &mut times, stop)? {
            return Ok(None);
        }
        let written = self.written.take().filter(|_| same).map(|mut written| {
            let near = written.kept.take().map_or_else(|| self.near(&written), |(near, _)| near);
            (near, written.tokens)
        });
        self.decoder.start(&mut self.pools.many, &mut self.output.encoded)?;
        let shared = prompts[0].len() - 1;
        // 글의 토큰은 상태에 하나도 남지 않는다.
        self.written = written.map(|(near, tokens)| Written {
            start: (shared + 1, prompts[0][shared]),
            tokens,
            kept: Some((near, 0)),
        });
        let languages = prompts.each_ref().map(|prompt| ("", prompt[shared]));
        let scores = self.scores_of(&prompts[0], &languages);
        self.settle_decoder()?;
        if scores[1] - scores[0] <= least {
            return Ok(None);
        }
        let start = self.decoder.len();
        let Some(chances) = self.chances(prompts[0][shared], first, &aborted) else { return Ok(None) };
        let lowest = self.lowest(first, &chances);
        self.decoder.truncate(start);
        let limits = Limits { tokens: start + 1 + super::session::most_output(pcm.len()), stop_repeats: false };
        // 두 글은 같은 곳이 많다.
        let draft = self.tokenizer.encode(first);
        let mut draft = Previous::new(&draft);
        let (decoder, pools) = (&mut self.decoder, &mut self.pools);
        let mut written = generate(decoder, pools, &prompts[1][shared..], None, &mut draft, limits, &aborted);
        leave_repeats(decoder, pools, start + 1, limits, &mut written, &aborted);
        self.decoder.forget_near();
        if written.stop != Stop::End {
            return Ok(None);
        }
        let text = self.tokenizer.decode(&written.tokens);
        self.decoder.truncate(start);
        let Some(again) = self.chances(prompts[1][shared], &text, &aborted) else { return Ok(None) };
        self.decoder.forget_near();
        // CPU도 이어받지 못했으면 글과 점수가 모두 헛것이다.
        self.settle_decoder()?;
        let gain = again.iter().sum::<f32>() - chances.iter().sum::<f32>();
        Ok(Some(Second { text, gain, lowest }))
    }

    /// 언어의 토큰 `language` 뒤에 `text`를 쓰고 끝낼 때, 토큰마다의 로그 확률. 도중에 멈추면 `None`이다.
    fn chances(&mut self, language: u32, text: &str, aborted: &dyn Fn() -> bool) -> Option<Vec<f32>> {
        let wanted = [self.tokenizer.encode(text), vec![self.config.decoder.end]].concat();
        let fed = [&[language], &wanted[..wanted.len() - 1]].concat();
        let mut chances = Vec::with_capacity(wanted.len());
        for (fed, wanted) in fed.chunks(SCORED).zip(wanted.chunks(SCORED)) {
            if aborted() {
                return None;
            }
            self.decoder.advance(self.pools.of(fed.len()), fed, None, 0);
            chances.extend(wanted.iter().enumerate().map(|(at, &token)| chance(self.decoder.logits(at), token)));
        }
        Some(chances)
    }

    /// `text`를 빈칸으로 나눈 낱말마다 가장 낮은 로그 확률.
    fn lowest(&self, text: &str, chances: &[f32]) -> Vec<f32> {
        let tokens = self.tokenizer.encode(text);
        let mut lowest = vec![0.0; text.split_whitespace().count()];
        for (at, chance) in chances.iter().enumerate().take(tokens.len()) {
            // 여기까지의 토큰을 붙인 글의 낱말 수로 어느 낱말인지 안다.
            let word = self.tokenizer.decode(&tokens[..=at]).split_whitespace().count().max(1) - 1;
            if let Some(low) = lowest.get_mut(word) {
                *low = chance.min(*low);
            }
        }
        lowest
    }
}
