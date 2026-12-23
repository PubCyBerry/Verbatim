//! 다른 앱의 입력란에 말로 적는 음성 키보드.

use serde::{Deserialize, Serialize};

use crate::{
    state::{Engine, Segment, SegmentState, State},
    text,
};

/// 시스템에서 음성 키보드를 쓸 수 있는지 여부.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Setup {
    /// 이 운영체제에는 앱이 만드는 키보드가 없다.
    #[default]
    Unsupported,
    /// 시스템 설정에서 켜지 않았다.
    Off,
    /// 켰지만 지금 쓰는 키보드는 아니다.
    On,
    /// 지금 쓰는 키보드다.
    Chosen,
}

/// 키보드의 가운데에 보여 줄 것.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Face {
    /// 누르면 받아쓴다.
    Ready,
    /// `since`는 듣기 시작한 시각(epoch ms).
    Listening {
        since: u64,
    },
    Transcribing,
    /// 받아쓸 수 없는 이유. `fix`면 앱을 열어 해결할 수 있다.
    Blocked {
        reason: &'static str,
        fix: bool,
    },
}

impl Face {
    /// `allowed`는 앱에 녹음 권한이 있는지 여부.
    pub fn of(state: &State, allowed: bool) -> Self {
        let blocked = |reason, fix| Self::Blocked { reason, fix };
        let ours = state.typing();
        match &state.engine {
            _ if state.recording && ours => Self::Listening { since: state.recording_since },
            _ if state.recording => blocked("앱에서 받아쓰는 중입니다", false),
            _ if state.pending_finals > 0 && ours => Self::Transcribing,
            _ if !allowed => blocked("마이크 권한이 필요합니다", true),
            Engine::NoModel => blocked("받아쓰기 모델이 필요합니다", true),
            Engine::Failed(_) => blocked("모델을 열지 못했습니다", true),
            Engine::Loading { .. } => blocked("모델을 여는 중입니다", false),
            Engine::Ready(_) => Self::Ready,
        }
    }
}

/// 글을 적을 입력란.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Field {
    /// 글을 남기면 안 되는 입력란인지 여부. 비밀번호를 적거나 앱이 기록하지 말라고 한 곳이다.
    pub secret: bool,
    /// 검색어나 주소처럼 문장이 아닌 글을 적는 곳인지 여부.
    pub phrase: bool,
    /// 여러 줄을 적을 수 있는지 여부.
    pub lines: bool,
}

impl Field {
    /// Android의 `EditorInfo`에 있는 `inputType`과 `imeOptions`를 읽는다.
    pub fn from_editor(input_type: i32, ime_options: i32) -> Self {
        // InputType.TYPE_CLASS_*, TYPE_TEXT_VARIATION_*, TYPE_NUMBER_VARIATION_PASSWORD
        const CLASS: i32 = 0x0f;
        const VARIATION: i32 = 0xff0;
        const TEXT: i32 = 1;
        const NUMBER: i32 = 2;
        // 비밀번호, 보이는 비밀번호, 웹의 비밀번호.
        const PASSWORDS: [i32; 3] = [0x80, 0x90, 0xe0];
        // 주소(URI), 이메일, 목록을 거르는 말, 웹의 이메일.
        const ADDRESSES: [i32; 4] = [0x10, 0x20, 0xb0, 0xd0];
        const NUMBER_PASSWORD: i32 = 0x10;
        // InputType.TYPE_TEXT_FLAG_MULTI_LINE
        const MULTI_LINE: i32 = 0x2_0000;
        // EditorInfo.IME_MASK_ACTION, IME_ACTION_GO, IME_ACTION_SEARCH, IME_FLAG_NO_PERSONALIZED_LEARNING
        const ACTION: i32 = 0xff;
        const GO: i32 = 2;
        const SEARCH: i32 = 3;
        const NO_LEARNING: i32 = 0x0100_0000;

        let (class, variation) = (input_type & CLASS, input_type & VARIATION);
        let password = match class {
            TEXT => PASSWORDS.contains(&variation),
            NUMBER => variation == NUMBER_PASSWORD,
            _ => false,
        };
        let address = class == TEXT && ADDRESSES.contains(&variation);
        let short = class != TEXT || address || [GO, SEARCH].contains(&(ime_options & ACTION));
        let lines = class == TEXT && input_type & MULTI_LINE != 0;
        Self { secret: password || ime_options & NO_LEARNING != 0, phrase: password || short, lines }
    }
}

/// 입력란에 하는 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// 아직 바뀔 수 있는 글을 없애고 확정된 글을 넣는다.
    Commit(String),
    /// 아직 바뀔 수 있는 글을 이 글로 바꾼다.
    Compose(String),
}

/// 받아쓰기 한 번 동안 입력란에 넣는 글.
///
/// 확정된 글은 넣고 나면 고치지 않는다. 아직 바뀔 수 있는 글은 입력란이 밑줄을 그어 보여 주고, 다음 글이 오면 바꾼다.
#[derive(Debug, Default)]
pub struct Typing {
    /// 커서의 바로 앞에 있는 글자.
    before: Option<char>,
    /// 글의 끝에 마침표를 적지 않을지 여부.
    phrase: bool,
    /// 아직 넣지 않은 구간. 말한 순서대로.
    waiting: Vec<Waiting>,
    /// 마지막으로 넣은 구간의 번호.
    last: Option<i32>,
    /// 지금까지 넣은 확정된 글.
    typed: String,
    composed: String,
}

#[derive(Debug)]
struct Waiting {
    id: i32,
    text: String,
    done: bool,
}

impl Typing {
    /// `before`는 입력란에서 커서의 바로 앞에 있는 글자.
    pub fn new(before: Option<char>, field: Field) -> Self {
        Self { before, phrase: field.phrase, ..Self::default() }
    }

    /// 구간이 생겼거나 바뀌었다.
    pub fn update(&mut self, segment: &Segment) -> Vec<Edit> {
        if self.last.is_some_and(|last| segment.id <= last) {
            return Vec::new();
        }
        let unheard = matches!(segment.state, SegmentState::Empty | SegmentState::Failed);
        let text = if unheard { "" } else { segment.text.trim() };
        let waiting = Waiting { id: segment.id, text: text.to_owned(), done: !segment.pending() };
        match self.waiting.iter_mut().find(|w| w.id == segment.id) {
            Some(known) => *known = waiting,
            None => self.waiting.push(waiting),
        }
        self.flush()
    }

    /// 말소리가 아니어서 구간이 없어졌다.
    pub fn drop(&mut self, id: i32) -> Vec<Edit> {
        self.waiting.retain(|w| w.id != id);
        self.flush()
    }

    /// 이번에 말해서 넣은 확정된 글.
    pub fn typed(&self) -> &str {
        &self.typed
    }

    /// 앞에서부터 확정된 구간을 넣고, 나머지는 아직 바뀔 수 있는 글로 둔다.
    fn flush(&mut self) -> Vec<Edit> {
        let mut edits = Vec::new();
        let done = self.waiting.iter().take_while(|w| w.done).count();
        for Waiting { id, text, .. } in self.waiting.drain(..done).collect::<Vec<_>>() {
            self.last = Some(id);
            let text = self.spaced(&text);
            if let Some(last) = text.chars().last() {
                self.before = Some(last);
                self.composed.clear();
                self.typed += &text;
                edits.push(Edit::Commit(text));
            }
        }
        let rest = text::join(self.waiting.iter().map(|w| w.text.as_str()));
        let rest = self.spaced(&rest);
        if rest != self.composed {
            self.composed.clone_from(&rest);
            edits.push(Edit::Compose(rest));
        }
        edits
    }

    /// 앞의 글과 이어지도록 띄운 글.
    fn spaced(&self, text: &str) -> String {
        let text = if self.phrase { text.trim_end_matches(['.', '。']) } else { text };
        // 해시태그, 사용자 이름, 주소는 붙여 쓴다.
        let attached = |before| matches!(before, '#' | '@' | '/');
        match self.before {
            Some(before) if !attached(before) && text::needs_space(before, text) => format!(" {text}"),
            _ => text.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{record::Source, settings::Settings, state::Session};

    fn segment(id: i32, state: SegmentState, text: &str) -> Segment {
        Segment { id, state, text: text.to_owned(), ..Segment::default() }
    }

    fn compose(text: &str) -> Edit {
        Edit::Compose(text.to_owned())
    }

    fn commit(text: &str) -> Edit {
        Edit::Commit(text.to_owned())
    }

    use SegmentState::{Done, Empty, Listening, Queued};

    const SENTENCE: Field = Field { secret: false, phrase: false, lines: true };

    #[test]
    fn a_segment_is_composed_until_it_is_final() {
        let mut typing = Typing::new(None, SENTENCE);
        assert_eq!(typing.update(&segment(3, Listening, "")), []);
        assert_eq!(typing.update(&segment(3, Listening, "내일 세")), [compose("내일 세")]);
        // 같은 글이 다시 오면 입력란을 건드리지 않는다.
        assert_eq!(typing.update(&segment(3, Queued, "내일 세")), []);
        assert_eq!(typing.update(&segment(3, Done, "내일 세 시에 봐요.")), [commit("내일 세 시에 봐요.")]);
        // 확정된 뒤에 단어 타임스탬프와 화자가 붙어도 글은 그대로다.
        assert_eq!(typing.update(&segment(3, Done, "내일 세 시에 봐요.")), []);
        assert_eq!(typing.typed(), "내일 세 시에 봐요.");
    }

    #[test]
    fn segments_are_typed_in_the_order_they_were_spoken() {
        let mut typing = Typing::new(Some('요'), SENTENCE);
        typing.update(&segment(0, Queued, "하나"));
        assert_eq!(typing.update(&segment(1, Listening, "둘")), [compose(" 하나 둘")]);
        assert_eq!(typing.update(&segment(1, Done, "둘.")), [compose(" 하나 둘.")]);
        assert_eq!(typing.update(&segment(0, Done, "하나.")), [commit(" 하나."), commit(" 둘.")]);
    }

    #[test]
    fn unheard_segments_leave_nothing() {
        let mut typing = Typing::new(None, SENTENCE);
        typing.update(&segment(0, Listening, "음"));
        assert_eq!(typing.update(&segment(0, Empty, "")), [compose("")]);
        typing.update(&segment(1, Listening, "아"));
        assert_eq!(typing.drop(1), [compose("")]);
        assert_eq!(typing.update(&segment(2, Done, "네.")), [commit("네.")]);
    }

    #[test]
    fn text_is_spaced_like_the_text_before_it() {
        let typed = |before: char, text: &str| Typing::new(Some(before), SENTENCE).update(&segment(0, Done, text));
        assert_eq!(typed('.', "네."), [commit(" 네.")]);
        assert_eq!(typed(' ', "네."), [commit("네.")]);
        assert_eq!(typed('\n', "네."), [commit("네.")]);
        assert_eq!(typed('(', "네."), [commit("네.")]);
        assert_eq!(['#', '@', '/'].map(|before| typed(before, "여행")), std::array::from_fn(|_| [commit("여행")]));
        assert_eq!(typed('。', "はい。"), [commit("はい。")]);
    }

    #[test]
    fn a_search_word_has_no_full_stop() {
        let mut typing = Typing::new(None, Field { phrase: true, ..SENTENCE });
        assert_eq!(typing.update(&segment(0, Done, "강남역 맛집.")), [commit("강남역 맛집")]);
        assert_eq!(typing.update(&segment(1, Done, "주차 되나요?")), [commit(" 주차 되나요?")]);
    }

    #[test]
    fn a_field_tells_what_may_be_kept() {
        let field = |input_type, ime_options| {
            let Field { secret, phrase, .. } = Field::from_editor(input_type, ime_options);
            (secret, phrase)
        };
        // 여러 줄로 적는 메신저의 입력란.
        assert_eq!(field(0x2_4001, 0x4000_0004), (false, false));
        assert!(Field::from_editor(0x2_4001, 0x4000_0004).lines && !Field::from_editor(0x1, 0x6).lines);
        assert_eq!(field(0x1, 0x3), (false, true));
        assert_eq!(field(0x11, 0x2), (false, true));
        assert_eq!(field(0x81, 0x6), (true, true));
        assert_eq!(field(0x12, 0x6), (true, true));
        assert_eq!(field(0x1, 0x0100_0006), (true, false));
    }

    #[test]
    fn the_keyboard_says_why_it_cannot_listen() {
        let mut state = State::new(Settings::default());
        let reason = |state: &State, allowed| match Face::of(state, allowed) {
            Face::Blocked { reason, fix } => (reason, fix),
            face => panic!("{face:?}"),
        };
        assert_eq!(reason(&state, true), ("받아쓰기 모델이 필요합니다", true));
        assert_eq!(reason(&state, false), ("마이크 권한이 필요합니다", true));
        state.engine = Engine::Loading { model: crate::catalog::DEFAULT, checking: false };
        assert_eq!(reason(&state, true), ("모델을 여는 중입니다", false));
        state.recording = true;
        assert_eq!(reason(&state, true), ("앱에서 받아쓰는 중입니다", false));
        state.session = Some(Session { source: Source::Keyboard, ..Session::default() });
        assert_eq!(Face::of(&state, true), Face::Listening { since: 0 });
        (state.recording, state.pending_finals) = (false, 1);
        assert_eq!(Face::of(&state, true), Face::Transcribing);
    }
}
