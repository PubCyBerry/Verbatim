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

/// 한 구간에서 언어가 바뀌는지 볼 때 [`LONG`]만큼의 창을 이만큼씩 옮긴다.
pub(super) const STEP: usize = 16_000;

/// 음성 `samples`개에 들어가는 창의 수.
pub(super) fn windows(samples: usize) -> usize {
    (samples + STEP).saturating_sub(LONG) / STEP
}

/// 먼저 보는 창의 간격. 창의 길이와 같아서 말을 빠짐없이 한 번씩 본다.
const EVERY: usize = LONG / STEP;
/// 늘 쓰는 언어가 이만큼 앞서지 않는 창은 뚜렷하지 않은 것으로 보고 그 옆의 창도 본다.
const CLEAR: f32 = 4.0;

/// 창 `count`개 가운데 먼저 볼 창. 끝에 남는 말이 없게 마지막 창도 본다.
pub(super) fn first_windows(count: usize) -> impl Iterator<Item = usize> {
    (0..count).filter(move |index| index % EVERY == 0 || index + 1 == count)
}

/// 먼저 본 창에서 점수의 합이 가장 큰 언어.
pub(super) fn usual(windows: &[&Vec<f32>]) -> usize {
    let lost = |language: usize| windows.iter().map(|scores| scores[language] - scores[highest(scores)]).sum();
    highest(&(0..windows.first().map_or(0, |scores| scores.len())).map(lost).collect::<Vec<f32>>())
}

/// 이 창에서 `usual`이 뚜렷하게 앞서는지 여부.
pub(super) fn is_clear(scores: &[f32], usual: usize) -> bool {
    scores.iter().enumerate().all(|(language, score)| language == usual || scores[usual] - score >= CLEAR)
}

/// 보지 않은 창을 가장 가까운 본 창과 같다고 보고 채운 것. 거리가 같으면 앞의 창이다.
pub(super) fn filled(windows: &[Option<Vec<f32>>]) -> Vec<&Vec<f32>> {
    let seen: Vec<_> = windows.iter().enumerate().filter_map(|(at, scores)| Some((at, scores.as_ref()?))).collect();
    let nearest = |index: usize| seen.iter().min_by_key(|(at, _)| at.abs_diff(index)).map(|(_, scores)| *scores);
    (0..windows.len()).filter_map(nearest).collect()
}

/// 언어를 한 번 바꿀 때 창마다의 점수를 더한 값이 이만큼 넘게 커져야 바뀐 것으로 본다. 소음과 외래어가 섞인 한 언어의 말 465개에서는
/// 가장 많이 커진 것이 19였다.
const CHANGE: f32 = 22.0;
/// 새 언어로 본 첫 창의 시작에서 언어가 바뀐 자리까지의 거리. 이은 음성에서 잰 것의 대부분이 이 안에 있다.
const BEFORE: usize = 16_000;
const AFTER: usize = 16_000 * 17 / 10;
/// 조용한 곳을 찾을 때 소리의 크기를 재는 길이와 옮기는 간격.
const QUIET: usize = 3_200;
const QUIET_STEP: usize = 800;

/// 창마다의 점수에서 점수의 합이 가장 큰 언어의 차례를 찾는다. (그 언어가 시작하는 창, 후보의 자리)이고, 언어가 바뀌지 않으면
/// 하나다.
pub(super) fn changes(windows: &[&Vec<f32>]) -> Vec<(usize, usize)> {
    let Some(first) = windows.first() else { return Vec::new() };
    let mut sums = (*first).clone();
    // 창마다, 언어마다 바로 앞 창의 언어.
    let mut before = Vec::new();
    for scores in &windows[1..] {
        let best = highest(&sums);
        let from: Vec<usize> = (0..sums.len())
            .map(|language| if sums[best] - CHANGE > sums[language] { best } else { language })
            .collect();
        let next = |(language, score): (usize, &f32)| {
            let changed = if from[language] == language { 0.0 } else { CHANGE };
            sums[from[language]] - changed + score
        };
        sums = scores.iter().enumerate().map(next).collect();
        before.push(from);
    }
    let mut language = highest(&sums);
    let mut out = vec![(0, language)];
    for (index, from) in before.iter().enumerate().rev() {
        if from[language] != language {
            out.last_mut().expect("it is never empty").0 = index + 1;
            language = from[language];
            out.push((0, language));
        }
    }
    out.reverse();
    out
}

/// 가장 높은 점수의 자리. 같으면 앞의 것이다.
fn highest(scores: &[f32]) -> usize {
    (1..scores.len()).fold(0, |best, at| if scores[at] > scores[best] { at } else { best })
}

/// 창 `window`부터 새 언어일 때 음성을 나눌 자리. `from` 뒤에서 가장 조용한 곳이다.
pub(super) fn boundary(pcm: &[f32], from: usize, window: usize) -> usize {
    let start = (window * STEP).saturating_sub(BEFORE).max(from);
    let end = (window * STEP + AFTER).min(pcm.len());
    let energy = |at: &usize| pcm[*at..at + QUIET].iter().map(|x| x * x).sum::<f32>();
    let places = (start..(end + 1).saturating_sub(QUIET)).step_by(QUIET_STEP);
    places.min_by(|a, b| energy(a).total_cmp(&energy(b))).map_or(start, |at| at + QUIET / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_windows_cover_all_the_speech() {
        assert_eq!(first_windows(9).collect::<Vec<_>>(), [0, 3, 6, 8]);
        assert_eq!(first_windows(7).collect::<Vec<_>>(), [0, 3, 6]);
        assert_eq!(first_windows(2).collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn a_window_that_was_not_seen_is_like_the_nearest_one() {
        let [a, b] = [vec![0.0, -9.0], vec![0.0, 9.0]];
        assert_eq!(usual(&[&a, &a, &b]), 0);
        assert!(is_clear(&a, 0) && !is_clear(&b, 0) && !is_clear(&[0.0, -3.0], 0));
        let windows = [Some(a.clone()), None, None, Some(b.clone()), None];
        assert_eq!(filled(&windows), [&a, &a, &b, &b, &b]);
        assert_eq!(filled(&[Some(a.clone()), None, Some(b.clone())]), [&a, &a, &b]);
    }

    #[test]
    fn a_language_changes_only_when_the_windows_agree() {
        let changes = |windows: &[Vec<f32>]| changes(&windows.iter().collect::<Vec<_>>());
        let windows = |leads: &[f32]| leads.iter().map(|lead| vec![0.0, *lead]).collect::<Vec<_>>();
        assert_eq!(changes(&[]), []);
        assert_eq!(changes(&windows(&[-9.0])), [(0, 0)]);
        // 첫 창이나 가운데의 창 하나가 다른 언어로 보여도 나누지 않는다.
        assert_eq!(changes(&windows(&[9.0, -9.0, -9.0, -9.0])), [(0, 0)]);
        assert_eq!(changes(&windows(&[-9.0, -9.0, 9.0, 9.0, -9.0, -9.0])), [(0, 0)]);
        assert_eq!(changes(&windows(&[-9.0, -9.0, -9.0, 9.0, 9.0])), [(0, 0)]);
        assert_eq!(changes(&windows(&[-9.0, -9.0, -9.0, 1.0, 9.0, 9.0, 9.0])), [(0, 0), (3, 1)]);
        let twice = [-9.0, -9.0, -9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0, -9.0, -9.0, -9.0];
        assert_eq!(changes(&windows(&twice)), [(0, 0), (3, 1), (9, 0)]);
    }

    #[test]
    fn speech_is_cut_at_the_quietest_place_near_the_change() {
        let mut pcm = vec![0.5; 10 * STEP];
        let quiet = |pcm: &mut [f32], at: usize| pcm[at..at + QUIET].fill(0.1);
        quiet(&mut pcm, 5 * STEP + QUIET_STEP);
        // 멀리 있는 더 조용한 곳은 보지 않는다.
        pcm[8 * STEP..9 * STEP].fill(0.0);
        assert_eq!(boundary(&pcm, 0, 5), 5 * STEP + QUIET_STEP + QUIET / 2);
        assert!(boundary(&pcm, 6 * STEP, 5) >= 6 * STEP);
        assert!(boundary(&pcm[..7 * STEP], 0, 7) <= 7 * STEP);
    }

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
