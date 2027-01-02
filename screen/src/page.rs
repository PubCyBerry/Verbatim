//! 페이지와 창이 지킬 약속.

use std::{collections::HashMap, ops::Range};
use verbatim_core::tokens::{COLUMN, LARGE, MEASURE, S5, S8};

use verbatim_core::{
    alike::Offer,
    catalog::Model,
    ipc::{Command, Event, Fetch, Notify},
    paint::{Colors, Face, Letters, Metrics, Rect, Ruler, Style},
    record::Keep,
    spellings::Spellings,
};

use crate::{
    cover::At,
    data::Data,
    item::{Act, Drag, Id, Item, Order},
    sheet::Spoken,
    stage::Time,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageName {
    Home,
    History,
    Dictionary,
    Settings,
    /// 음성 모델과 화자 구분 모델.
    Models,
    /// 언어 모델.
    Writers,
    /// 설정의 "앱 정보".
    About,
    /// 모델의 "내 목소리로 견주기".
    Compare,
    /// 설정의 "제스처 및 피드백".
    Gestures,
    /// 설정의 "레이아웃 및 입력".
    Typing,
    /// 설정의 "비밀번호 자동 완성".
    Autofill,
    /// 설정의 "화자". 목소리를 아는 사람의 목록이다.
    People,
    /// PC에서 단축키를 고르는 창. 이 페이지만 보이고 아래 막대가 없다.
    Shortcut,
    /// 받아쓰고 있거나 방금 받아쓴 글.
    Dictation,
    /// 목록에서 연 기록.
    Record(u64),
}

/// 기록에서 고칠 글. 구간에 보이는 글의 `range`에 `old`가 있다. 위치는 UTF-8 바이트다.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    pub record: u64,
    pub segment: i32,
    pub range: Range<usize>,
    pub old: String,
}

/// 페이지 위에 여는 창.
#[derive(Clone, Debug, PartialEq)]
pub enum Window {
    /// 구간과 화자의 번호는 기록마다 따로 세므로 기록의 번호와 함께 쓴다.
    Segment {
        record: u64,
        segment: i32,
    },
    SpeakerName {
        record: u64,
        speaker: i32,
    },
    /// 이 글이 누구의 말인지 바꾼다.
    Speaker {
        record: u64,
        place: Spoken,
    },
    /// 이 기록에 할 수 있는 일.
    More(u64),
    /// 목록에서 길게 누른 기록에 할 수 있는 일.
    Listed(u64),
    /// 이 기록의 녹음을 어느 모델로 다시 받아쓸지 묻는다.
    Again(u64),
    /// 고른 글을 고친다.
    Fix(Chosen),
    /// 같은 말이 여러 가지로 적힌 것 같은 묶음을 하나씩 묻는다.
    Same {
        record: u64,
        groups: Vec<Spellings>,
    },
    /// 비슷하게 잘못 적힌 곳을 골라 함께 고친다.
    Alike(Box<Offer>),
    /// 사전의 단어. `None`이면 새 단어.
    Word(Option<String>),
    /// 부르는 말이 이것인 자주 쓰는 글. `None`이면 새 글.
    Phrase(Option<String>),
    /// 목소리를 아는, 이 이름의 사람.
    Person(String),
    Language,
    /// 화면의 글을 적는 언어.
    Locale,
    /// 넓은 화면에서 자판을 나누는 때.
    Split,
    /// 기록을 남겨 둘 기간.
    Keep,
    /// 말이 얼마나 없으면 녹음을 끝낼지 묻는지.
    Ending,
    /// 밝은 모드와 어두운 모드 가운데 쓸 것.
    Appearance,
    /// 녹음을 끝낼지 묻는다.
    Ended,
    /// 이 기록의 뒷부분을 자를지 묻는다.
    Trim(u64),
    /// 이 기간으로 바꾸며 지난 기록을 지울지 묻는다.
    Shorten(Keep),
    /// 음성 키보드의 한글 자판.
    Hangul,
    /// 지우기를 누르고 있을 때의 빠르기.
    Pace,
    /// 한글과 영문을 바꾸는 방법.
    Switch,
    Model(Model),
    /// 받아쓴 글을 버릴지 묻는다.
    Discard,
    ClearRecords,
    ForgetWords,
    /// 데이터 요금이 드는 연결로 받을지, Wi-Fi를 기다릴지 묻는다.
    CostsData(Fetch),
    /// 알림을 허용해 달라고 왜 묻는지 보여 준다.
    AllowNotifications(Notify),
    /// 자판의 낱말 목록이 따르는 라이선스의 전문.
    License,
    DeleteModel(Model),
    /// 모델의 NPU용 encoder를 지울지 묻는다.
    DeleteNpu(Model),
}

/// 페이지나 창 하나. 화면은 하나를 연 동안 같은 값을 계속 쓰므로, 고른 것이나 적던 글은 여기에 둔다.
pub trait Page {
    /// 보이는 곳과 그 가까이에 놓일 항목을 뒤에 있는 것부터 적는다. 내용, 크기, 보이는 범위가 바뀔 때마다 불린다.
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan;

    /// [`Act::Own`]인 항목을 눌렀다. 돌려준 것은 화면이 차례로 한다.
    fn act(&mut self, _name: &'static str, _number: u64, _data: &Data, _now: Time) -> Vec<Act> {
        Vec::new()
    }

    /// `id`를 누르거나 길게 누르려고 한다. `at`은 항목의 왼쪽 위에서 잰 자리이고, 화면 낭독기로 눌렀으면 `None`이다. 이어서 그
    /// 일을 한다.
    fn touched(&mut self, _id: Id, _at: Option<(f32, f32)>) {}

    /// 닿는 순간 동작한 항목([`Item::at_once`])에서 손을 떼었다. `held`는 누르고 있던 시간이고, `canceled`면 시스템이 손가락을
    /// 가져갔다. 그사이에 항목이 없어졌거나 페이지가 바뀌었어도 부른다.
    fn released(&mut self, _id: Id, _held: Time, _canceled: bool, _data: &Data, _now: Time) -> Vec<Act> {
        Vec::new()
    }

    /// 크기가 바뀌어 글이 다시 나뉘어도 보던 글을 스스로 붙잡는지 여부. 아니면 맨 위에 보이던 항목을 화면이 붙잡는다.
    fn keeps_place(&self) -> bool {
        false
    }

    /// [`Plan::wake`]에 적은 때가 되었다.
    fn woke(&mut self, _data: &Data, _now: Time) -> Vec<Act> {
        Vec::new()
    }

    /// 기기의 뒤로 가기를 눌렀다. 찾기를 닫는 것처럼 여기에서 처리했으면 `true`.
    fn back(&mut self) -> bool {
        false
    }

    /// PC의 글쇠를 눌렀다. `code`는 Windows의 가상 키 번호이고 `ctrl`은 Ctrl이 눌려 있는지 여부다. 이 페이지가 쓰지 않는 글쇠이면 `None`.
    fn key(&mut self, _code: u16, _ctrl: bool, _data: &Data) -> Option<Vec<Act>> {
        None
    }

    /// 창이 닫힌다. 어떻게 닫든 앱에 시킬 일을 돌려준다.
    fn leaving(&self, _data: &Data) -> Option<Command> {
        None
    }

    /// 화면 낭독기로 막대의 값을 한 단계 올리거나(`up`) 내린다.
    fn adjusted(&mut self, _id: Id, _up: bool, _data: &Data) -> Vec<Act> {
        Vec::new()
    }

    /// 전체를 복사할 때의 글. 복사할 것이 없는 페이지면 `None`.
    fn whole_text(&self, _data: &Data) -> Option<String> {
        None
    }

    /// 고른 글이 있는 구간과 그 자리. 고칠 수 없으면 까닭이다. 글을 고칠 수 없는 페이지면 `None`이다.
    fn chosen(&self, _from: At, _to: At, _data: &Data) -> Option<Result<Chosen, &'static str>> {
        None
    }

    /// 글 고르기가 끝났다.
    fn deselected(&mut self) {}

    /// 위에 있던 페이지가 닫혀 다시 보인다. 가려진 동안 바뀐 것은 [`Self::changed`]로 알려 주지 않았으므로, 배치해 둔 것이 있으면
    /// 다시 배치해야 한다. 돌아와서 하는 일을 돌려준다.
    fn returned(&mut self) -> Vec<Act> {
        Vec::new()
    }

    /// `event`가 `data`에 반영되었다. 듣기가 끝나면 돌아가는 것처럼 내용이 바뀌면 하는 일을 돌려준다.
    fn changed(&mut self, _event: &Event, _data: &Data, _now: Time) -> Vec<Act> {
        Vec::new()
    }

    /// `field`의 글이 바뀌었다.
    fn typed(&mut self, _field: Id, _text: &str, _data: &Data) -> Vec<Act> {
        Vec::new()
    }

    /// 화면 키보드의 완료 버튼을 눌렀다.
    fn submitted(&mut self, _field: Id, _data: &Data) -> Vec<Act> {
        Vec::new()
    }

    /// `id`를 끌고 있다.
    fn dragged(&mut self, _id: Id, _drag: Drag, _data: &Data, _now: Time) -> Vec<Act> {
        Vec::new()
    }
}

/// 배치한 결과.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub items: Vec<Item>,
    /// 스크롤되는 내용 전체의 높이. 화면보다 길면 스크롤된다. 패널의 내용이 길 때도 패널의 위에 있는 빈 곳부터 센다.
    pub height: f32,
    /// 보던 글이 제자리에 남도록 바로 스크롤할 거리. `flow::Story::show`가 돌려준 값이다.
    pub scrolled: f32,
    /// 스크롤되는 내용이 보이는 화면의 자리. 이 밖은 그리지도 누르지도 않는다. 패널의 위로 글이 넘치지 않게 할 때 쓴다.
    pub clip: Option<Rect>,
    /// 이때가 되면 [`Page::woke`]를 부른다. 배치할 때마다 다시 적는다.
    pub wake: Option<Time>,
    /// 화면 낭독기가 읽는 페이지나 창의 이름.
    pub name: String,
}

/// 페이지를 배치할 자리와 재는 도구.
pub struct Room<'a> {
    pub width: f32,
    pub height: f32,
    /// 내용에서 화면의 맨 위에 보이는 자리.
    pub top: f32,
    /// 맨 끝을 보고 있는지 여부.
    pub at_end: bool,
    /// 상태 표시줄, 화면 모서리, 내비게이션 막대나 화면 키보드가 가리는 폭. 위, 오른쪽, 아래, 왼쪽 순서.
    pub insets: [f32; 4],
    /// 왼쪽에 붙은 막대의 왼쪽과 오른쪽 끝. `insets`의 왼쪽에 이미 들어 있고, 막대가 아래에 있으면 비어 있다.
    pub rail: Range<f32>,
    /// 나란히 놓인 다른 페이지. 넓은 화면에서 목록과 그 옆에 연 것이 서로를 안다. 거기에서 더 들어간 페이지에는 비어 있다.
    pub beside: Option<PageName>,
    /// 화면 키보드가 열려 있는지 여부.
    pub typing: bool,
    /// 이 페이지나 창에서 글을 적고 있는 칸. 그 칸의 글은 시스템의 입력란이 그린다.
    pub editing: Option<Id>,
    /// 1 dp의 px.
    pub density: f32,
    pub colors: Colors,
    /// 움직임을 줄이는 설정인지 여부.
    pub reduced: bool,
    pub now: Time,
    pub ruler: &'a mut dyn Ruler,
    /// [`Order::Measure`]로 맡겨 받은 폭.
    pub measured: &'a Measured,
    pub(crate) lines: &'a mut Lines,
    pub(crate) orders: &'a mut Vec<Order>,
}

/// 화면의 양옆에 비워 두는 폭(dp).
pub const MARGIN: f32 = S5;

/// 폭이 `width`(dp)인 화면에서 글자를 키울 수 있는 한도. 글자를 가장 크게 해도 맞는 360 dp보다 좁으면, 한 줄에 드는 글자가 그보다 줄지 않게 덜 키운다. 넓은 화면에서도 배치 시험이 보는 2.0배를 넘기지 않는다.
pub fn most_text(width: f32) -> f32 {
    (width / 180.0).clamp(1.0, 2.0)
}

/// 나란히 놓는 두 열의 사이(dp).
const BETWEEN: f32 = S8;

const PROSE: Face = Face::new(Style::Prose);

/// 다른 스레드에서 잰 글과 그 폭.
pub type Measured = HashMap<(Letters, Face), Vec<f32>>;

impl Room<'_> {
    /// 보이는 곳의 위아래로 더 적을 폭. 화면의 높이에 대한 비율이다.
    pub const NEAR: f32 = 0.5;

    /// `top`에서 시작하고 높이가 `height`인 것을 적어야 하는지 여부. 자리는 내용의 맨 위에서 잰다.
    pub fn is_near(&self, top: f32, height: f32) -> bool {
        let more = self.height * Self::NEAR;
        top + height >= self.top - more && top <= self.top + self.height + more
    }

    /// 디자인의 길이(dp)를 px로. 가장자리가 흐려지지 않게 정수로 맞춘다.
    pub fn dp(&self, dp: f32) -> f32 {
        (dp * self.density).round()
    }

    /// 태블릿처럼 큰 화면인지 여부.
    pub fn large(&self) -> bool {
        self.width.min(self.height) >= self.dp(LARGE)
    }

    /// 아래의 막대와 알림을 가운데에 놓을 자리의 왼쪽 끝과 폭. 막대가 아래에 있으면 옆에 목록이 있어도 화면의 가운데라, 탭을 바꿔도 막대가 움직이지 않는다.
    pub fn floor(&self) -> (f32, f32) {
        let left = if self.rail.is_empty() { self.rail.start } else { self.insets[3] };
        (left, self.width - self.insets[1] - left)
    }

    /// 폭이 `width`인 창을 가운데에 놓을 때의 왼쪽 끝. 왼쪽에 막대가 있으면 막대를 뺀 나머지의 가운데라, 뒤에 있는 내용과 가운데가 같다.
    pub fn centered(&self, width: f32) -> f32 {
        let from = if self.rail.is_empty() { 0.0 } else { self.rail.end };
        ((from + self.width - width) / 2.0).round()
    }

    /// 페이지의 내용이 놓이는 왼쪽 끝과 폭. 태블릿처럼 큰 화면에서는 읽기 좋은 폭으로 줄여 가운데에 둔다.
    pub fn column(&mut self) -> (f32, f32) {
        let (left, margin) = (self.insets[3], self.dp(MARGIN));
        let whole = self.width - left - self.insets[1] - margin * 2.0;
        // 전화기를 가로로 들었을 때는 줄이지 않는다. 높이가 낮아 한 줄이라도 더 보이는 편이 낫다.
        if !self.large() {
            return (left + margin, whole);
        }
        let width = whole.min(self.ems(MEASURE));
        (left + margin + ((whole - width) / 2.0).round(), width)
    }

    /// 두 열을 놓을 수 있는 페이지의 왼쪽 끝과 폭. 두 열이 들어가지 않으면 [`Self::column`]과 같다.
    pub fn columns(&mut self) -> (f32, f32) {
        let (left, margin) = (self.insets[3], self.dp(MARGIN));
        let whole = self.width - left - self.insets[1] - margin * 2.0;
        if !self.large() || self.halves(whole).is_none() {
            return self.column();
        }
        let width = whole.min(self.ems(MEASURE) * 2.0 + self.dp(BETWEEN));
        (left + margin + ((whole - width) / 2.0).round(), width)
    }

    /// `width`를 나눈 한 열의 폭과, 왼쪽 열에서 오른쪽 열까지의 거리. 두 열이 들어가지 않으면 `None`이다.
    pub fn halves(&mut self, width: f32) -> Option<(f32, f32)> {
        let between = self.dp(BETWEEN);
        let half = ((width - between) / 2.0).floor();
        (self.large() && half >= self.ems(COLUMN)).then_some((half, half + between))
    }

    /// 받아쓴 글의 글자 크기의 `times`배. 글자를 줄여도 보통 크기에서보다 좁아지지 않고, 키우면 한 줄의 글자 수를 지켜 넓어진다.
    fn ems(&mut self, times: f32) -> f32 {
        (self.metrics(PROSE).em.max(Style::Prose.value().size * self.density) * times).round()
    }

    /// 배치하다가 앱에 시킬 일이 생겼다.
    pub fn order(&mut self, order: Order) {
        self.orders.push(order);
    }

    pub fn metrics(&mut self, face: Face) -> Metrics {
        self.ruler.metrics(face)
    }

    /// 한 줄로 그릴 글. 같은 글은 다시 재지 않는다.
    pub fn line(&mut self, text: &str, face: Face) -> Line {
        self.lines.get(text, face, self.ruler)
    }
}

/// 잰 글 한 줄.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub letters: Letters,
    pub width: f32,
}

/// 잰 글을 기억해 둔 것.
#[derive(Default)]
pub(crate) struct Lines {
    fonts: Option<(u32, f32)>,
    known: HashMap<Face, HashMap<String, Line>>,
    count: usize,
}

impl Lines {
    /// 이보다 많으면 모두 잊는다. 한 화면에 보이는 글은 이보다 훨씬 적다.
    const MOST: usize = 2_000;

    fn get(&mut self, text: &str, face: Face, ruler: &mut dyn Ruler) -> Line {
        let Metrics { fonts, em, .. } = ruler.metrics(Face::new(verbatim_core::paint::Style::Body));
        if self.fonts != Some((fonts, em)) || self.count >= Self::MOST {
            (self.fonts, self.count) = (Some((fonts, em)), 0);
            self.known.clear();
        }
        let known = self.known.entry(face).or_default();
        if let Some(line) = known.get(text) {
            return line.clone();
        }
        let letters = Letters::from(text);
        let mut widths = Vec::new();
        ruler.widths(&letters, face, &mut widths);
        let line = Line { letters, width: widths.iter().sum() };
        known.insert(text.to_owned(), line.clone());
        self.count += 1;
        line
    }
}
