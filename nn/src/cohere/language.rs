//! 언어를 자동으로 정할 때 후보 가운데 하나를 고른다.
//!
//! prompt의 마지막 자리가 언어다. 그 앞까지 넣으면 decoder가 언어 토큰마다 점수를 낸다. 음성이 3초를 넘으면 이 점수가 거의
//! 틀리지 않지만, 짧거나 시끄러우면 소리가 비슷한 언어의 점수가 높게 나오기도 한다. 그래서 늘 쓰는 언어를 먼저 믿고, 다른 언어의
//! 점수가 뚜렷이 높을 때만 바꾼다.

/// 이보다 짧은 음성에서는 늘 쓰는 언어와 영어만 본다(16 kHz 샘플 수). 이보다 긴 음성에서 고른 언어는 믿을 수 있다.
pub const LONG: usize = 3 * 16_000;
/// 늘 쓰는 언어보다 점수(log 확률)가 이만큼 넘게 높아야 다른 언어로 본다. 3초가 넘는 영어와 일본어는 한국어보다 7 넘게 높고,
/// 소음이 섞여도 대부분 5 넘게 높다. 외국 이름으로 시작하는 한국어는 2쯤까지 다른 언어가 높게 나온다.
const LEAD: f32 = 4.0;
/// 이보다 짧은 음성은 늘 쓰는 언어로 본다. 말을 시작한 지 1초가 안 되면 한국어와 일본어도 영어의 점수가 8 넘게 높게 나와서,
/// 점수 차로는 가릴 수 없다.
const SHORT: usize = 16_000 * 3 / 2;
/// [`LONG`]보다 짧은 음성을 영어로 보는 데 필요한 차이.
const SHORT_LEAD: f32 = 6.0;

/// 고른 언어의 자리와, 나머지 가운데 가장 높은 것과의 점수 차. `languages`는 (코드, 점수)이고 첫째가 늘 쓰는 언어다. 하나뿐이거나
/// 음성이 너무 짧으면 차이는 없다.
pub(super) fn choose(languages: &[(&str, f32)], samples: usize) -> (usize, Option<f32>) {
    if samples < SHORT {
        return (0, None);
    }
    let long = samples >= LONG;
    let others = languages.iter().enumerate().skip(1).filter(|(_, (code, _))| long || *code == "en");
    let Some((best, (_, score))) = others.max_by(|a, b| a.1.1.total_cmp(&b.1.1)) else { return (0, None) };
    let lead = score - languages[0].1;
    if lead > if long { LEAD } else { SHORT_LEAD } { (best, Some(lead)) } else { (0, Some(-lead)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_language_needs_a_clear_lead() {
        let phone = |ko, en, ja| [("ko", ko), ("en", en), ("ja", ja)];
        assert_eq!(choose(&phone(-1.0, -9.0, -3.5), LONG), (0, Some(2.5)));
        assert_eq!(choose(&phone(-4.5, -9.0, -1.0), LONG), (0, Some(-3.5)));
        assert_eq!(choose(&phone(-5.5, -9.0, -1.0), LONG), (2, Some(4.5)));
        assert_eq!(choose(&phone(-9.0, -1.0, -3.0), LONG), (1, Some(8.0)));
    }

    #[test]
    fn a_short_sound_is_the_usual_language_or_english() {
        let phone = |ko, en, ja| [("ko", ko), ("ja", ja), ("en", en)];
        assert_eq!(choose(&phone(-9.0, -11.0, -0.5), LONG - 1), (0, Some(2.0)));
        assert_eq!(choose(&phone(-5.0, -2.5, -0.5), LONG - 1), (0, Some(-2.5)));
        assert_eq!(choose(&phone(-9.0, -2.5, -0.5), LONG - 1), (2, Some(6.5)));
        assert_eq!(choose(&phone(-9.0, -2.5, -0.5), SHORT), (2, Some(6.5)));
        assert_eq!(choose(&phone(-12.0, -0.1, -9.0), SHORT - 1), (0, None));
    }

    #[test]
    fn a_single_language_is_always_chosen() {
        assert_eq!(choose(&[("ko", -9.0)], LONG), (0, None));
        assert_eq!(choose(&[("ja", -9.0), ("ko", -1.0)], LONG - 1), (0, None));
    }
}
