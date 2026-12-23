//! 앞선 전사에서 남겨 두는 것.
//!
//! 받아쓰기는 말하는 동안 같은 구간을 처음부터 여러 번 전사한다. 앞의 전사와 이어지는 음성이면 앞의 글이 좋은 초안이 된다.

use crate::generate::{Generated, Stop};

#[derive(Default)]
pub struct History {
    audio: Vec<f32>,
    /// 음성을 나눈 조각마다의 토큰.
    drafts: Vec<Vec<u32>>,
    /// 초안을 만들 때 쓴 prompt. 언어나 모드가 바뀌면 글도 달라진다.
    prompt: Vec<u32>,
}

impl History {
    /// 이번에 전사할 음성을 알린다. 앞의 음성과 이어지지 않으면 남겨 둔 것을 버리고 false를 돌려준다.
    pub fn follow(&mut self, audio: &[f32]) -> bool {
        let shared = self.audio.len().min(audio.len());
        let continues = shared > 0 && self.audio[..shared] == audio[..shared];
        if !continues {
            self.audio.clear();
            self.drafts.clear();
        }
        self.audio.truncate(audio.len());
        self.audio.extend_from_slice(&audio[self.audio.len()..]);
        continues
    }

    /// 앞에서 전사한 음성과 똑같은지 여부.
    pub fn is(&self, audio: &[f32]) -> bool {
        self.audio == audio
    }

    /// 이번에 쓰는 prompt를 알린다. 앞에서 쓴 것과 다르면 초안을 버린다.
    pub fn use_prompt(&mut self, prompt: &[u32]) {
        if self.prompt != prompt {
            self.drafts.clear();
            self.prompt = prompt.to_vec();
        }
    }

    /// `index`번째 조각의 초안. 없으면 비어 있다.
    pub fn draft(&self, index: usize) -> &[u32] {
        self.drafts.get(index).map_or(&[], |draft| draft)
    }

    pub fn keep(&mut self, index: usize, generated: &Generated) {
        self.drafts.resize(self.drafts.len().max(index + 1), Vec::new());
        let mut tokens = generated.tokens.clone();
        if generated.stop == Stop::Aborted {
            // 최종 결과가 중간 결과를 멈춘 때다. 만들던 글도 최종 결과의 좋은 초안이다.
            tokens.extend(self.drafts[index].iter().skip(tokens.len()));
        }
        self.drafts[index] = tokens;
    }

    /// 남겨 둔 음성의 바이트 수.
    pub fn memory(&self) -> usize {
        size_of_val(&self.audio[..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generated(tokens: &[u32], stop: Stop) -> Generated {
        Generated { tokens: tokens.to_vec(), stop, passes: 1 }
    }

    #[test]
    fn a_draft_is_used_only_for_the_same_audio_and_prompt() {
        let mut history = History::default();
        assert!(!history.follow(&[0.1, 0.2]));
        history.use_prompt(&[1]);
        history.keep(0, &generated(&[10, 11, 12], Stop::End));
        // 이어지는 음성과, 끝을 잘라 낸 음성.
        assert!(history.follow(&[0.1, 0.2, 0.3]));
        assert!(history.follow(&[0.1]));
        assert_eq!(history.draft(0), [10, 11, 12]);
        assert!(history.draft(1).is_empty());

        history.keep(0, &generated(&[10, 20], Stop::Aborted));
        assert_eq!(history.draft(0), [10, 20, 12]);
        history.use_prompt(&[2]);
        assert!(history.draft(0).is_empty());

        history.keep(0, &generated(&[10], Stop::End));
        assert!(!history.follow(&[0.5, 0.2]));
        assert!(history.draft(0).is_empty());
    }
}
