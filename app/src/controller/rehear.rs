//! 음성 키보드로 방금 한 말을 다른 언어로 다시 받아쓰기.
//!
//! 그러려면 소리가 있어야 하므로 이번에 한 말의 소리를 메모리에만 잠깐 둔다. 파일로 적지 않고, 다시 받아쓸 수 없게 되면 바로 지운다.

use std::sync::Arc;

use verbatim_core::{
    audio::SAMPLE_RATE,
    fix, language,
    pack::Piece,
    record::Source,
    say,
    state::{Segment, SegmentState},
};
use verbatim_engine::{
    asr::{Abort, AsrOptions, Transcript},
    before, info,
};

use super::{
    Controller,
    import::{LONG, Past},
    session::Owner,
    spawn,
};

/// 두는 소리의 가장 긴 길이(샘플). 이보다 길게 말하면 모두 지우고, 그 받아쓰기는 다시 받아쓰지 않는다. 메모리를 11.5 MB까지 쓴다.
const MOST: usize = 180 * SAMPLE_RATE;

/// 구간 하나의 소리.
#[derive(Clone)]
struct Take {
    id: i32,
    /// 마이크를 켠 뒤 들은 소리에서 첫 샘플의 자리. 얼마나 쉬었다가 이어 말했는지는 이것으로 안다. 모아 둔 말을 한꺼번에 받아쓰면 구간이 열린
    /// 시각은 몰려 있다.
    start: u64,
    pcm: Arc<Vec<f32>>,
}

/// 이번에 음성 키보드로 한 말의 소리.
#[derive(Default)]
pub(super) struct Echo {
    /// 말한 순서대로.
    pieces: Vec<Take>,
    /// 열렸지만 아직 전사가 끝나지 않은 구간의 번호와 자리.
    begun: Vec<(i32, u64)>,
    /// 소리를 더 받는지 여부. 입력란을 떠난 뒤에 끝난 구간의 소리는 두지 않는다.
    open: bool,
}

impl Echo {
    /// 새로 말하기 시작했다.
    pub fn start(&mut self) {
        *self = Self { open: true, ..Self::default() };
    }

    /// 구간 `id`가 `start`에서 열렸다.
    pub fn begin(&mut self, id: i32, start: u64) {
        if self.open {
            self.begun.push((id, start));
        }
    }

    pub fn push(&mut self, id: i32, pcm: &[f32]) {
        let start = self.begun.iter().find(|(begun, _)| *begun == id).map(|&(_, start)| start);
        self.begun.retain(|(begun, _)| *begun > id);
        let Some(start) = start.filter(|_| self.open) else { return };
        let length: usize = self.pieces.iter().map(|take| take.pcm.len()).sum();
        if length + pcm.len() > MOST {
            *self = Self::default();
            return;
        }
        self.pieces.push(Take { id, start, pcm: Arc::new(pcm.to_vec()) });
    }

    /// 지금까지 한 말의 소리를 지운다. 이어서 하는 말의 소리는 받는다.
    pub fn clear(&mut self) {
        self.pieces = Vec::new();
    }

    /// 번호가 `first`부터인 구간의 소리. `said`의 구간 가운데 소리가 없는 것이 있으면 `None`이다.
    fn from(&self, first: i32, said: &[Segment]) -> Option<Vec<Take>> {
        let has = |id: i32| self.pieces.iter().any(|take| take.id == id);
        let whole = said.iter().filter(|s| s.id >= first).all(|s| has(s.id));
        let pieces: Vec<_> = self.pieces.iter().filter(|take| take.id >= first).cloned().collect();
        (whole && !pieces.is_empty()).then_some(pieces)
    }
}

/// 말한 순서대로 다시 받아쓴다. 처음 받아쓸 때처럼 오래 쉬지 않고 이어 말한 앞의 구간을 함께 듣는다. 따로 들으면 짧은 구간이 더 틀린다. `hear`가
/// `None`을 돌려주면 그만둔다.
fn hear_all(
    takes: &[Take],
    options: &AsrOptions,
    mut hear: impl FnMut(&[f32], &AsrOptions) -> Option<Transcript>,
) -> Option<Vec<Transcript>> {
    let (mut past, mut end) = (Past::default(), None);
    let one = |take: &Take| {
        let (start, pcm) = (take.start, take.pcm.to_vec());
        let piece = Piece { start, end: start + pcm.len() as u64, follows: end == Some(start), pcm };
        end = Some(piece.end);
        let language = options.language.clone().or_else(|| past.language(&piece, piece.pcm.len()).map(str::to_owned));
        let sure = piece.pcm.len() >= LONG || language.is_some();
        let before = past.before.of(past.near(&piece)).to_vec();
        let result = hear(&piece.pcm, &AsrOptions { language, before, ..options.clone() })?;
        past.add(&piece, &result, sure);
        Some(result)
    };
    takes.iter().map(one).collect()
}

impl Controller {
    /// 이번에 한 말의 소리를 지우고, 다시 받아쓰는 중이면 그만둔다. `ends`면 뒤에 끝나는 구간의 소리도 두지 않는다.
    pub fn forget_spoken(&self, ends: bool) {
        self.stop_rehearing();
        let mut echo = self.echo.lock().unwrap();
        echo.clear();
        echo.open &= !ends;
    }

    pub fn stop_rehearing(&self) {
        if let Some(abort) = self.rehearing.lock().unwrap().take() {
            abort.set(true);
        }
    }

    /// 음성 키보드로 한 말에서 번호가 `first`부터인 구간을 지금 설정의 언어로 다시 받아쓴다. 시작했으면 true.
    ///
    /// 다 받아쓴 구간들을 `answer`에 넘긴다. 하나라도 받아쓰지 못했거나 [`stop_rehearing`](Self::stop_rehearing)으로 그만두었으면 `None`을 넘긴다.
    /// 기록과 화면은 [`put_typed`](Self::put_typed)를 불러야 바뀐다.
    pub fn rehear(&'static self, first: i32, answer: impl FnOnce(Option<Vec<Segment>>) + Send + 'static) -> bool {
        let said = self.view.typed();
        let Some(pieces) = self.echo.lock().unwrap().from(first, &said) else { return false };
        self.stop_rehearing();
        let abort = Abort::default();
        *self.rehearing.lock().unwrap() = Some(abort.clone());
        self.yield_import();
        // 말하는 속도를 따라갈 필요가 없으므로 CPU가 느려도 앞의 말을 다 함께 듣는다.
        let options = self.options(self.view.settings(), true);
        let options = AsrOptions { retry: true, joined: before::USUAL, affordable: usize::MAX, ..options };
        spawn("verbatim-rehear", move || {
            let count = pieces.len();
            let results = hear_all(&pieces, &options, |pcm, options| {
                let result = self.run_import(None, &abort, pcm, options).filter(|_| !abort.is_set())?;
                result.failure().is_none().then_some(result)
            });
            let write = |(take, result): (&Take, Transcript)| {
                let old = said.iter().find(|segment| segment.id == take.id)?;
                Some(self.reheard(old, result, options.language.clone()))
            };
            let segments =
                results.and_then(|results| pieces.iter().zip(results).map(write).collect::<Option<Vec<_>>>());
            info!("Verbatim", "heard again: segments={count} done={}", segments.is_some());
            self.wake();
            answer(segments);
        });
        true
    }

    /// 구간 `old`를 `asked`로 다시 받아쓴 것.
    fn reheard(&self, old: &Segment, result: Transcript, asked: Option<String>) -> Segment {
        let note = result.truncated().then(|| say::app::cut_short().to_owned());
        let (audio_ms, wall_ms) = (result.audio_ms, result.wall_ms);
        let (heard, swaps) = (result.text.clone(), self.wanted_english(&result.text, result.swaps));
        let (said, words, fixes) = self.correct_listed(result.text, result.words, result.listed);
        let language = language::of_segment(asked, result.language, &said);
        let owner = Owner { record: 0, source: Source::Keyboard, speakers: 0, language };
        let refined = self.refine(&said, &words, &owner);
        let state = if refined.text.is_empty() { SegmentState::Empty } else { SegmentState::Done };
        let (id, started_at, at_ms) = (old.id, old.started_at, old.at_ms);
        let mut segment = Segment {
            id,
            started_at,
            at_ms,
            state,
            note,
            audio_ms,
            wall_ms,
            language: owner.language,
            text: said,
            words,
            ..Segment::default()
        };
        fix::mark(&mut segment, fixes);
        super::recording::swap_english(&mut segment, &heard, &swaps);
        segment.set_refined(refined);
        segment
    }

    /// 음성 키보드로 한 말의 구간을 `segments`로 바꾼다. 기록에도 남는다.
    pub fn put_typed(&self, segments: Vec<Segment>) {
        for segment in segments {
            self.edit(segment.id, |s| *s = segment);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(ids: &[i32]) -> Vec<Segment> {
        ids.iter().map(|&id| Segment { id, ..Segment::default() }).collect()
    }

    #[test]
    fn only_the_whole_of_what_was_said_is_heard_again() {
        let mut echo = Echo::default();
        echo.begin(1, 0);
        echo.push(1, &[0.0; 10]);
        assert!(echo.from(1, &said(&[1])).is_none(), "nobody is speaking");
        echo.start();
        (2..=3).for_each(|id| echo.begin(id, 0));
        echo.push(2, &[0.0; 10]);
        echo.push(3, &[0.0; 20]);
        let ids = |first, all: &[i32]| echo.from(first, &said(all)).map(|p| p.iter().map(|take| take.id).collect());
        assert_eq!(ids(2, &[2, 3]), Some(vec![2, 3]));
        assert_eq!(ids(3, &[2, 3]), Some(vec![3]));
        assert_eq!(ids(2, &[2, 3, 4]), None::<Vec<i32>>, "one part is missing");
    }

    #[test]
    fn a_long_speech_is_not_kept() {
        let mut echo = Echo::default();
        echo.start();
        (1..=3).for_each(|id| echo.begin(id, 0));
        echo.push(1, &vec![0.0; MOST]);
        assert!(echo.from(1, &said(&[1])).is_some());
        echo.push(2, &[0.0]);
        assert!(echo.pieces.is_empty());
        echo.push(3, &[0.0]);
        assert!(echo.pieces.is_empty(), "the beginning is gone, so the rest is of no use");
    }

    /// 초로 적은 자리와 길이.
    fn take(id: i32, start: usize, length: usize) -> Take {
        Take { id, start: (start * SAMPLE_RATE) as u64, pcm: Arc::new(vec![0.0; length * SAMPLE_RATE]) }
    }

    /// 구간마다 함께 들은 앞 구간의 번째와 넘긴 언어.
    fn heard(takes: &[Take], asked: Option<&str>, said: &[&str]) -> Vec<(Vec<i32>, Option<String>)> {
        let (mut heard, mut said) = (Vec::new(), said.iter());
        let options = AsrOptions { language: asked.map(str::to_owned), ..AsrOptions::default() };
        let results = hear_all(takes, &options, |_, options| {
            heard.push((options.before.iter().map(|spoken| spoken.id).collect(), options.language.clone()));
            let mut result = Transcript::written(said.next()?, 1_000, 10);
            result.language = Some(asked.unwrap_or("ko").to_owned());
            Some(result)
        });
        assert_eq!(results.map(|results| results.len()), Some(takes.len()));
        heard
    }

    #[test]
    fn what_was_said_without_a_long_rest_is_heard_together() {
        // 셋째는 1초, 넷째는 4초를 쉬고 말했다.
        let takes = [take(5, 0, 2), take(6, 2, 2), take(7, 5, 2), take(8, 11, 2)];
        let heard = heard(&takes, Some("ko"), &["하나", "둘", "셋", "넷"]);
        let before: Vec<_> = heard.iter().map(|(before, _)| before.as_slice()).collect();
        assert_eq!(before, [&[][..], &[0], &[0, 1], &[]]);
        assert!(heard.iter().all(|(_, language)| language.as_deref() == Some("ko")));
    }

    #[test]
    fn a_part_cut_from_a_long_speech_keeps_its_language() {
        let takes = [take(5, 0, 6), take(6, 6, 2), take(7, 9, 2)];
        let heard = heard(&takes, None, &["하나", "둘", "셋"]);
        let languages: Vec<_> = heard.iter().map(|(_, language)| language.as_deref()).collect();
        assert_eq!(languages, [None, Some("ko"), None]);
    }

    #[test]
    fn it_stops_when_one_part_cannot_be_heard() {
        let takes = [take(5, 0, 2), take(6, 2, 2), take(7, 5, 2)];
        let mut count = 0;
        let results = hear_all(&takes, &AsrOptions::default(), |_, _| {
            count += 1;
            (count < 2).then(|| Transcript::written("하나", 1_000, 10))
        });
        assert!(results.is_none() && count == 2);
    }
}
