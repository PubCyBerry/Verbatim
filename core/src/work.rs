//! 화면이 꺼지거나 다른 앱으로 넘어가도 이어 가는 일.

use crate::state::{Segment, SegmentState, State, Transfer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// 마이크로 듣는 중.
    pub listening: bool,
    /// 들은 음성을 전사하거나 단어 타임스탬프와 화자를 구하는 중.
    pub transcribing: bool,
    /// 받고 있는 파일 전체의 진행률(%).
    pub receiving: Option<u8>,
}

impl Work {
    /// `segments`는 앱의 화면에 있는 구간. 음성 키보드가 하는 받아쓰기는 넣지 않는다. 키보드는 시스템이 실행해 두고, 가려지면 듣기를 멈춘다.
    pub fn of(state: &State, segments: &[Segment]) -> Self {
        let files = state.models.iter().flat_map(|m| [Some(m.file), m.npu.as_ref().map(|npu| npu.file)]).flatten();
        let transfers: Vec<Transfer> = files.filter_map(|file| file.transfer).collect();
        let sum = |bytes: fn(&Transfer) -> u64| transfers.iter().map(bytes).sum::<u64>();
        let percent = || (sum(|t| t.done_bytes) * 100 / sum(|t| t.total_bytes).max(1)).min(100) as u8;
        Self {
            listening: state.dictating() && !state.replaying,
            transcribing: state.transcribing()
                || (state.replaying && !state.typing())
                || segments.iter().any(|s| s.state == SegmentState::Queued || s.aligning || s.labeling),
            receiving: (!transfers.is_empty()).then(percent),
        }
    }

    pub fn idle(self) -> bool {
        self == Self::default()
    }

    /// 알림의 제목.
    pub fn title(self) -> String {
        match self {
            Self { listening: true, .. } => "듣는 중".to_owned(),
            Self { transcribing: true, .. } => "전사 중".to_owned(),
            _ => self.progress().unwrap_or_default(),
        }
    }

    /// 제목 아래에 적는 글.
    pub fn detail(self) -> Option<String> {
        self.progress().filter(|_| self.listening || self.transcribing)
    }

    fn progress(self) -> Option<String> {
        self.receiving.map(|percent| format!("모델 받는 중 {percent}%"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{record::Source, settings::Settings};

    #[test]
    fn an_app_that_only_shows_a_screen_has_no_work() {
        let state = State::new(Settings::default());
        assert!(Work::of(&state, &[Segment::default()]).idle());
    }

    #[test]
    fn work_goes_on_until_the_last_words_are_found() {
        let mut state = State::new(Settings::default());
        state.recording = true;
        assert_eq!(Work::of(&state, &[]).title(), "듣는 중");
        (state.recording, state.pending_finals) = (false, 1);
        assert_eq!(Work::of(&state, &[]).title(), "전사 중");
        state.pending_finals = 0;
        assert!(Work::of(&state, &[Segment { aligning: true, ..Segment::default() }]).transcribing);
        // 앱의 전사가 남아 있는데 음성 키보드로 말하기 시작했다.
        (state.by, state.recording, state.pending_finals) = (Source::Keyboard, true, 1);
        assert!(Work::of(&state, &[]).idle());
        assert!(Work::of(&state, &[Segment { state: SegmentState::Queued, ..Segment::default() }]).transcribing);
    }

    #[test]
    fn a_replayed_file_does_not_use_the_microphone() {
        let mut state = State::new(Settings::default());
        (state.recording, state.replaying) = (true, true);
        assert_eq!(Work::of(&state, &[]), Work { transcribing: true, ..Work::default() });
    }

    #[test]
    fn the_progress_covers_every_file() {
        let mut state = State::new(Settings::default());
        let transfer = |done_bytes, total_bytes| Some(Transfer { done_bytes, total_bytes, ..Transfer::default() });
        state.models[0].file.transfer = transfer(10, 100);
        state.models[1].file.transfer = transfer(200, 300);
        let work = Work::of(&state, &[]);
        assert_eq!((work.receiving, work.title(), work.detail()), (Some(52), "모델 받는 중 52%".to_owned(), None));
        let work = Work { listening: true, ..work };
        assert_eq!((work.title(), work.detail()), ("듣는 중".to_owned(), Some("모델 받는 중 52%".to_owned())));
        state.models[1].file.transfer = transfer(0, 0);
        state.models[0].file.transfer = None;
        assert_eq!(Work::of(&state, &[]).receiving, Some(0));
    }
}
