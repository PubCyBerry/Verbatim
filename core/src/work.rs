//! 화면이 꺼지거나 다른 앱으로 넘어가도 이어 가는 일.

use crate::{
    ending::Question,
    import::Importing,
    say::{common, terms},
    state::{State, Transfer, Unheard, Wait},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// 마이크로 듣는 중.
    pub listening: bool,
    /// 듣는 중이지만 들리지 않는 까닭.
    pub unheard: Option<Unheard>,
    /// [`State::asks_end`].
    pub asks_end: Option<Question>,
    /// 들은 음성을 전사하거나 단어 타임스탬프와 화자를 구하는 중.
    pub transcribing: bool,
    /// 받아쓰고 있는 음성 파일의 진행률(%).
    pub file: Option<u8>,
    /// 받고 있는 모델 파일 전체의 진행률(%).
    pub receiving: Option<u8>,
    /// 받는 파일이 모두 연결을 기다리고 있으면 그 까닭.
    pub waiting: Option<Wait>,
}

impl Work {
    /// 음성 키보드가 하는 받아쓰기는 넣지 않는다. 키보드는 시스템이 실행해 두고, 가려지면 듣기를 멈춘다.
    pub fn of(state: &State) -> Self {
        let files = state.models.iter().flat_map(|m| [Some(m.file), m.npu.as_ref().map(|npu| npu.file)]).flatten();
        let transfers: Vec<Transfer> = files.filter_map(|file| file.transfer).collect();
        let sum = |bytes: fn(&Transfer) -> u64| transfers.iter().map(bytes).sum::<u64>();
        let percent = || (sum(|t| t.done_bytes) * 100 / sum(|t| t.total_bytes).max(1)).min(100) as u8;
        let listening = state.dictating() && !state.replaying;
        Self {
            listening,
            unheard: state.unheard.filter(|why| listening && *why != Unheard::Opening),
            asks_end: state.asks_end.filter(|_| listening),
            transcribing: state.finishing || (state.held && !state.typing()) || (state.replaying && !state.typing()),
            file: state.importing.as_ref().map(Importing::percent),
            receiving: (!transfers.is_empty()).then(percent),
            waiting: transfers.iter().map(|transfer| transfer.waiting).reduce(|a, b| a.and(b)).flatten(),
        }
    }

    pub fn idle(self) -> bool {
        self == Self::default()
    }

    /// 알림의 제목.
    pub fn title(self) -> String {
        match self {
            Self { asks_end: Some(_), .. } => common::ask_to_stop().to_owned(),
            Self { unheard: Some(why), .. } => why.text().to_owned(),
            Self { listening: true, .. } => terms::listening().to_owned(),
            Self { transcribing: true, .. } => common::transcribing().to_owned(),
            Self { file: Some(percent), .. } => common::transcribing_file(percent),
            _ => self.progress().unwrap_or_default(),
        }
    }

    /// 제목 아래에 적는 글.
    pub fn detail(self) -> Option<String> {
        self.progress().filter(|_| self.listening || self.transcribing || self.file.is_some())
    }

    fn progress(self) -> Option<String> {
        let doing = self.waiting.map_or_else(common::downloading_model, Wait::text);
        self.receiving.map(|percent| format!("{doing} {percent}%"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{record::Source, settings::Settings};

    #[test]
    fn an_app_that_only_shows_a_screen_has_no_work() {
        let state = State::new(Settings::default());
        assert!(Work::of(&state).idle());
    }

    #[test]
    fn the_notification_says_why_nothing_is_heard() {
        let mut state = State::new(Settings::default());
        (state.recording, state.unheard) = (true, Some(Unheard::Taken));
        let work = Work::of(&state);
        assert!(work.listening);
        assert_eq!(work.title(), "다른 앱에서 마이크 사용 중");
        // 마이크를 여는 짧은 동안에는 제목을 바꾸지 않는다.
        state.unheard = Some(Unheard::Opening);
        assert_eq!(Work::of(&state).title(), "듣는 중");
        state.unheard = None;
        assert_eq!(Work::of(&state).title(), "듣는 중");
        // 음성 키보드가 듣는 동안에는 알림이 없다.
        (state.by, state.unheard) = (Source::Keyboard, Some(Unheard::Taken));
        assert!(Work::of(&state).idle());
    }

    #[test]
    fn work_goes_on_until_the_last_words_are_found() {
        let mut state = State::new(Settings::default());
        state.recording = true;
        assert_eq!(Work::of(&state).title(), "듣는 중");
        (state.recording, state.finishing) = (false, true);
        assert_eq!(Work::of(&state).title(), "받아쓰는 중");
        // 음성 키보드로 말하기 시작해도 앱의 전사는 남아 있다.
        (state.by, state.recording) = (Source::Keyboard, true);
        assert_eq!(Work::of(&state), Work { transcribing: true, ..Work::default() });
        state.finishing = false;
        assert!(Work::of(&state).idle());
    }

    #[test]
    fn speaking_comes_before_the_file_in_the_title() {
        let mut state = State::new(Settings::default());
        state.importing = Some(Importing { done_ms: 34, total_ms: 100, ..Importing::default() });
        assert_eq!(Work::of(&state).title(), "파일 받아쓰는 중 34%");
        state.recording = true;
        assert_eq!(Work::of(&state).title(), "듣는 중");
    }

    #[test]
    fn a_replayed_file_does_not_use_the_microphone() {
        let mut state = State::new(Settings::default());
        (state.recording, state.replaying) = (true, true);
        assert_eq!(Work::of(&state), Work { transcribing: true, ..Work::default() });
    }

    #[test]
    fn the_progress_covers_every_file() {
        let mut state = State::new(Settings::default());
        let transfer = |done_bytes, total_bytes| Some(Transfer { done_bytes, total_bytes, ..Transfer::default() });
        state.models[0].file.transfer = transfer(10, 100);
        state.models[1].file.transfer = transfer(200, 300);
        let work = Work::of(&state);
        assert_eq!((work.receiving, work.title(), work.detail()), (Some(52), "모델 다운로드 중 52%".to_owned(), None));
        let work = Work { listening: true, ..work };
        assert_eq!((work.title(), work.detail()), ("듣는 중".to_owned(), Some("모델 다운로드 중 52%".to_owned())));
        // 하나라도 받고 있으면 받는 중이다.
        let wait = |state: &mut State, index: usize| {
            state.models[index].file.transfer.as_mut().unwrap().waiting = Some(Wait::Connection);
        };
        wait(&mut state, 0);
        assert_eq!(Work::of(&state).title(), "모델 다운로드 중 52%");
        wait(&mut state, 1);
        assert_eq!(Work::of(&state).title(), "연결 대기 중 52%");
        state.models[1].file.transfer = transfer(0, 0);
        state.models[0].file.transfer = None;
        assert_eq!(Work::of(&state).receiving, Some(0));
    }
}
