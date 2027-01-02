//! encoder의 그래프가 받는 음성의 길이.

/// mel 프레임 하나가 나타내는 샘플 수.
const HOP: usize = 160;

/// `frames`개 프레임이 들어가는 가장 짧은 그래프의 자리. `lengths`는 그래프가 받는 프레임 수이고 짧은 것부터 있다.
pub fn shortest(lengths: impl IntoIterator<Item = usize>, frames: usize) -> Option<usize> {
    lengths.into_iter().position(|length| frames <= length)
}

/// 길이가 다른 그래프와, 이번에 연 뒤로 실행한 적이 있는지 여부.
///
/// 그래프는 처음 실행할 때 드라이버 안에서 앱이 종료될 수 있다. 길이마다 다른 그래프이고 단어 경계 head도 따로 된
/// 그래프이므로 따로 센다.
#[derive(Debug)]
pub struct Lengths {
    /// 그래프가 받는 프레임 수. 짧은 것부터 있다. 음성의 길이와 상관없이 그래프 하나를 쓰는 모델은 `usize::MAX` 하나다.
    frames: Vec<usize>,
    /// 길이마다 단어 없이, 단어까지 구하는 전사를 처음 하는지 여부.
    fresh: Vec<[bool; 2]>,
}

impl Default for Lengths {
    fn default() -> Self {
        Self::new(vec![usize::MAX])
    }
}

impl Lengths {
    pub fn new(frames: Vec<usize>) -> Self {
        Self { fresh: vec![[true; 2]; frames.len()], frames }
    }

    pub fn count(&self) -> usize {
        self.frames.len()
    }

    /// 샘플 `samples`개가 들어가는 그래프의 자리. 모든 그래프보다 길면 `None`.
    pub fn of(&self, samples: usize) -> Option<usize> {
        shortest(self.frames.iter().copied(), samples / HOP)
    }

    /// 샘플 `part`개를 듣는 것이 `whole`개를 듣는 것보다 빠른지 여부. 같은 그래프를 쓰면 걸리는 시간이 같다.
    pub fn is_cheaper(&self, part: usize, whole: usize) -> bool {
        part < whole && (self.frames == [usize::MAX] || self.of(part) != self.of(whole))
    }

    /// `samples`개가 들어가는 그래프에 담을 수 있는 샘플 수. 모든 그래프보다 길면 `None`.
    pub fn room(&self, samples: usize) -> Option<usize> {
        self.of(samples).map(|at| (self.frames[at] - 1).saturating_mul(HOP))
    }

    /// 처음 실행하는 그래프가 있으면 그 일을 구별하는 번호.
    ///
    /// 가장 긴 그래프보다 긴 음성은 나누어 실행할 수 있어 어느 그래프를 쓸지 모르므로, 실행하지 않은 것이 남아 있으면 처음
    /// 실행하는 것으로 본다.
    pub fn first(&self, samples: usize, words: bool) -> Option<u32> {
        let at = self.of(samples);
        let fresh = |fresh: &[bool; 2]| fresh[usize::from(words)];
        let first = at.map_or_else(|| self.fresh.iter().any(fresh), |at| fresh(&self.fresh[at]));
        first.then(|| at.unwrap_or(self.count()) as u32 * 2 + u32::from(words))
    }

    /// `samples`개까지의 음성을 나눠서도 실행할 때 처음 실행할 수 있는 그래프의 번호. 어떤 길이로 나눌지는 모르므로 그 길이까지의
    /// 그래프를 모두 본다.
    pub fn first_of_parts(&self, samples: usize, words: bool) -> Option<u32> {
        let shorter =
            self.frames.iter().map(|frames| frames.saturating_mul(HOP)).take_while(|length| *length < samples);
        [samples].into_iter().chain(shorter).find_map(|length| self.first(length, words))
    }

    pub fn ran(&mut self, samples: usize, words: bool) {
        if let Some(at) = self.of(samples) {
            // 단어까지 구했으면 encoder도 실행한 것이다.
            self.fresh[at][0] = false;
            self.fresh[at][1] &= !words;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn growing_audio_moves_to_the_next_graph_only_when_it_no_longer_fits() {
        let choose = |frames| shortest([501, 1001, 2001, 3001], frames);
        assert_eq!([1, 500, 501].map(choose), [Some(0); 3]);
        assert_eq!([502, 1001].map(choose), [Some(1); 2]);
        assert_eq!([1002, 2002, 3001].map(choose), [Some(2), Some(3), Some(3)]);
        assert_eq!(choose(3002), None);
        // 그래프를 꽉 채운다.
        let lengths = Lengths::new(vec![501, 1001, 2001]);
        assert_eq!(
            [0, 80_000, 80_320, 320_400].map(|samples| lengths.room(samples)),
            [Some(80_000), Some(80_000), Some(160_000), None]
        );
        assert!(Lengths::default().room(1).is_some_and(|room| room > 1 << 40));
        // 그래프가 하나인 파일.
        assert_eq!([1, 3001, 3002].map(|frames| shortest([3001], frames)), [Some(0), Some(0), None]);
    }

    #[test]
    fn hearing_less_is_cheaper_only_in_a_shorter_graph() {
        let cheaper = |frames: &[usize]| {
            [3, 4, 8, 40].map(|seconds| Lengths::new(frames.to_vec()).is_cheaper(3 * 16_000, seconds * 16_000))
        };
        assert_eq!(cheaper(&[501, 1001, 2001]), [false, false, true, true]);
        // 그래프가 하나인 파일과, 그래프를 쓰지 않는 CPU.
        assert_eq!(cheaper(&[3001]), [false, false, false, true]);
        assert_eq!(cheaper(&[usize::MAX]), [false, true, true, true]);
    }

    #[test]
    fn parts_may_run_every_shorter_graph() {
        let mut lengths = Lengths::new(vec![500, 1000, 2000]);
        lengths.ran(900 * HOP, true);
        assert_eq!(lengths.first(900 * HOP, true), None);
        // 5초 그래프는 아직 실행하지 않았다.
        assert_eq!(lengths.first_of_parts(900 * HOP, true), Some(1));
        lengths.ran(300 * HOP, false);
        assert_eq!(lengths.first_of_parts(900 * HOP, false), None);
        assert_eq!(lengths.first_of_parts(900 * HOP, true), Some(1));
        assert_eq!(Lengths::default().first_of_parts(900 * HOP, false), Some(0));
    }

    #[test]
    fn each_graph_is_first_until_it_has_run() {
        let mut lengths = Lengths::new(vec![501, 1001]);
        let (short, long, longest) = (3 * 16_000, 8 * 16_000, 20 * 16_000);
        let mut numbers: Vec<_> = [short, long, longest]
            .into_iter()
            .flat_map(|samples| [false, true].map(|words| lengths.first(samples, words).unwrap()))
            .collect();
        numbers.dedup();
        assert_eq!(numbers.len(), 6);

        lengths.ran(short, false);
        assert_eq!(lengths.first(short, false), None);
        // 단어 경계 head는 아직 실행하지 않았다.
        assert!(lengths.first(short, true).is_some());
        assert!(lengths.first(longest, false).is_some());
        lengths.ran(longest, true);
        assert!(lengths.first(long, false).is_some());
        lengths.ran(long, true);
        assert_eq!([long, longest].map(|samples| lengths.first(samples, false)), [None; 2]);
        assert_eq!(lengths.first(long, true), None);

        let mut one = Lengths::default();
        assert!(one.first(longest, false).is_some());
        one.ran(short, false);
        assert_eq!(one.first(longest, false), None);
    }
}
