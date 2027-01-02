//! 목소리의 특징을 구하고, 아는 사람의 것과 견준다.
//!
//! 특징은 모델이 낸 숫자의 묶음이고, 같은 사람의 것끼리는 방향이 비슷하다. 길이는 뜻이 없으므로 1로 맞춰 둔다.

use std::sync::Mutex;

use verbatim_core::people::{Ears, Likeness, Voice, dot, mix};
use verbatim_nn::{gguf::Gguf, kernels::Pool, voice};

use crate::Result;

/// 저장한 특징이 어느 가중치로 구한 것인지 가리는 이름. 가중치를 바꾸면 이것도 바꿔야 앞의 특징과 견주지 않는다.
const NAME: &str = "campplus-cn-en-common-f16";

/// 스레드를 이보다 늘려도 빨라지지 않는다(Galaxy S25, 3초의 소리).
const MOST_THREADS: usize = 2;

/// 이보다 적게(ms) 들었으면 누구인지 정하지 않는다.
const LEAST_MS: u64 = 3_000;

/// 방향이 이만큼 비슷하면(cosine) 그 사람으로 본다. 말하는 동안에도 마친 뒤에도 같다.
const SAME: f32 = 0.70;

/// 이만큼 비슷하면 그 소리에서 배운다.
const SURE: f32 = 0.80;

/// 한 번 오래 말한 대화가 나머지를 덮지 않게, 대화 하나의 무게는 이만큼(ms)까지만 센다.
const MOST_MS: u64 = 120_000;

/// 16 kHz의 소리에서 특징을 구하는 함수.
type Extract = Box<dyn FnMut(&[f32]) -> Option<Vec<f32>> + Send>;

/// 열어 둔 목소리 모델.
pub struct VoiceModel {
    name: &'static str,
    /// 구간의 화자를 구하는 스레드와 녹음을 다시 듣는 스레드가 번갈아 쓴다.
    extract: Mutex<Extract>,
}

impl VoiceModel {
    pub fn open(threads: usize) -> Result<Self> {
        let mut pool = Pool::new(threads.min(MOST_THREADS));
        let model = Gguf::from_bytes(voice::WEIGHTS).and_then(|gguf| voice::Voice::load(&gguf, &mut pool));
        let mut model = model.map_err(|e| format!("voice model load failed: {e}"))?;
        Ok(Self::new(NAME, move |sound| model.of(&mut pool, sound).map(Vec::from)))
    }

    fn new(name: &'static str, extract: impl FnMut(&[f32]) -> Option<Vec<f32>> + Send + 'static) -> Self {
        Self { name, extract: Mutex::new(Box::new(extract)) }
    }
}

impl Ears for VoiceModel {
    fn model(&self) -> &str {
        self.name
    }

    fn hear(&self, sound: &[f32]) -> Option<Vec<f32>> {
        let traits = (self.extract.lock().unwrap())(sound)?;
        mix([(&traits[..], 1.0)].into_iter())
    }

    fn recognize(&self, voice: &Voice, ms: u64, known: &[(&str, Vec<&Voice>)]) -> Option<Likeness> {
        if ms < LEAST_MS {
            return None;
        }
        let scores = known.iter().map(|(_, all)| alike(voice, all)).enumerate();
        let (index, score) = scores.max_by(|(_, a), (_, b)| a.total_cmp(b))?;
        (score >= SAME).then_some(Likeness { index, score, sure: score >= SURE })
    }
}

/// `known`을 말한 길이만큼 무게를 두어 합친 것과 `voice`가 닮은 정도.
fn alike(voice: &Voice, known: &[&Voice]) -> f32 {
    let all = known.iter().map(|known| (&known.traits[..], known.ms.min(MOST_MS) as f32));
    mix(all).map_or(f32::MIN, |person| dot(&voice.traits, &person))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> VoiceModel {
        // 소리를 그대로 특징으로 쓴다.
        VoiceModel::new("plain", |sound| (!sound.is_empty()).then(|| sound.to_vec()))
    }

    /// `degrees`만큼 기울어진 방향.
    fn turned(degrees: f32) -> Vec<f32> {
        let (up, right) = degrees.to_radians().sin_cos();
        vec![right, up]
    }

    fn voice(degrees: f32, ms: u64) -> Voice {
        Voice { model: "plain".to_owned(), traits: turned(degrees), ms }
    }

    #[test]
    fn traits_keep_only_their_direction() {
        assert_eq!(model().hear(&[3.0, 4.0]), Some(vec![0.6, 0.8]));
        for sound in [&[][..], &[0.0, 0.0], &[f32::NAN, 1.0]] {
            assert_eq!(model().hear(sound), None, "{sound:?}");
        }
    }

    #[test]
    fn the_closest_person_is_recognized_only_when_close_enough() {
        let [seoyeon, junho] = [voice(0.0, 9_000), voice(90.0, 9_000)];
        let known = [("서연", vec![&seoyeon]), ("준호", vec![&junho])];
        let found = |degrees: f32, ms| {
            let who = model().recognize(&voice(degrees, ms), ms, &known);
            who.map(|who| (who.index, who.sure))
        };
        assert_eq!(found(10.0, LEAST_MS), Some((0, true)));
        assert_eq!(found(89.0, LEAST_MS), Some((1, true)));
        // 40도와 50도가 떨어졌다.
        assert_eq!(found(-40.0, LEAST_MS), Some((0, false)));
        assert_eq!(found(-50.0, LEAST_MS), None);
        assert_eq!(found(0.0, LEAST_MS - 1), None);
        assert_eq!(model().recognize(&voice(0.0, LEAST_MS), LEAST_MS, &[]), None);
    }

    #[test]
    fn talks_are_mixed_by_their_length_up_to_a_limit() {
        let score = |long_ms| {
            let (long, short) = (voice(0.0, long_ms), voice(60.0, MOST_MS));
            model().recognize(&voice(30.0, LEAST_MS), LEAST_MS, &[("서연", vec![&long, &short])]).unwrap().score
        };
        // 길이가 같으면 가운데다.
        assert!((score(MOST_MS) - 1.0).abs() < 1e-5);
        assert!(score(MOST_MS / 4) < 0.95);
        assert_eq!(score(MOST_MS * 50), score(MOST_MS));
    }

    /// 앱에 넣은 가중치로, 넣어 둔 샘플의 목소리를 견준다.
    #[test]
    fn the_same_voice_is_closer_than_another_one() {
        use crate::samples::pcm;
        use verbatim_core::sample::Sample;

        let model = VoiceModel::open(2).unwrap();
        // 4초씩 나눠 듣는다.
        let halves = |sample| {
            let pcm = pcm(sample);
            let pieces: Vec<_> = pcm.as_chunks::<64_000>().0.iter().map(|sound| model.hear(sound).unwrap()).collect();
            let (first, rest) = pieces.split_at(pieces.len() / 2);
            [first, rest].map(|half| mix(half.iter().map(|piece| (&piece[..], 1.0))).unwrap())
        };
        let (korean, english) = (halves(Sample::Ko26), halves(Sample::En26));
        let (same, other) =
            (dot(&korean[0], &korean[1]).min(dot(&english[0], &english[1])), dot(&korean[0], &english[0]));
        assert!(same > SAME && other < SAME, "{same} {other}");
        assert!(model.hear(&[0.0; 100]).is_none());
    }
}
