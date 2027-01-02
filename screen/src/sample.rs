//! 앱을 대신하는 것. 예시 자료를 보내고, 화면이 시키는 일을 기기 없이 흉내 낸다. 미리 보기와 시험이 쓰고, 앱에서는 쓰지 않으므로 빌드할 때
//! 빠진다.

use std::ops::Range;

use verbatim_core::{
    alike::{Form, Offer},
    catalog,
    check::DeviceCheck,
    compare::{Compare, Comparison, Stage},
    device::Device,
    dictionary::Entry,
    fix,
    guide::Step as Guide,
    import::{Importing, Origin, Step},
    ipc::{Command, Event, Fetch, Level, Notify},
    keyboard::Setup,
    lessons::Lesson,
    mishear,
    people::Known,
    phrases::Phrase,
    play::{Play, Playing},
    record::{Keep, Record, Source, Usage},
    refine,
    settings::Settings,
    speaker::{SpeakerTurn, Word},
    spellings::{Spelling, Spellings},
    state::{Engine, FileState, Ready, Segment, SegmentState, Session, State, Transfer},
    tidy::{self, Tidied},
};

use crate::{
    page::{Chosen, PageName, Window},
    sheet::Spoken,
};

const DAY: u64 = 86_400_000;

/// 구간의 화자와 글. 화자를 구분하지 않았으면 0이다.
type Lines<'a> = &'a [(i32, &'a str)];

/// 며칠 전의 기록인지, 어디에서 받아썼는지와 그 글.
const RECORDS: [(f64, Source, Lines<'static>); 7] = [
    (
        0.05,
        Source::App,
        &[
            (1, "음 이번 주말 캠펑은 토요일 아침 아홉 시에 출발할게요."),
            (2, "좋아요. 텐트랑 의자는 제가 가져갈게요."),
            (1, "그럼 저는 장을 볼게요. 고기랑 재소는 네 명이 먹을 만큼 살게요."),
            (3, "비가 올지도 모른대요. 우비도 챙기면 어떨까요?"),
            (2, "우비는 집에 많으니까 제가 넉넉히 넣어 갈게요."),
        ],
    ),
    (0.3, Source::Keyboard, &[(0, "지금 출발했어. 여섯 시 반쯤 도착할 것 같아.")]),
    (1.1, Source::App, &[(0, "장 볼 것. 우유 두 개, 달걀 한 판, 두부, 그리고 세탁 세제.")]),
    (
        2.2,
        Source::App,
        &[
            (0, "Let's move the review to Thursday at 3 p.m., and please send me the draft by Wednesday."),
            (0, "本日はお集まりいただきありがとうございます。今天的会议到此结束。"),
        ],
    ),
    (3.4, Source::App, &[(0, "مرحبا بكم في الاجتماع، سنبدأ بعد خمس دقائق.")]),
    (
        8.0,
        Source::App,
        &[
            (0, "발표는 세 부분으로 나눌게요. 첫째, 지금까지 한 일. 둘째, 잰 결과. 셋째, 다음에 할 일입니다."),
            (0, "받아쓴 글은 기기 안에만 저장하고 서버로 보내지 않습니다. 그래서 비행기 안에서도 쓸 수 있습니다."),
            (0, "모델은 처음 한 번만 받으면 됩니다. 와이파이에 연결한 뒤에 받는 것을 권합니다."),
        ],
    ),
    (400.0, Source::App, &[(0, "작년에 남긴 기록입니다.")]),
];

/// 받아쓰기를 시작하면 차례로 나오는 글.
const SPOKEN: [&str; 4] = [
    "음 안녕하세요, 지금 말하는 글이 화면에 바로 나옵니다.",
    "말을 이어서 하면 다음 구간이 되고, 앞에 받아쓴 글은 그 자리에 남아 있어요.",
    "약속은 내일 오후 세 시 아니 네 시로 할게요.",
    "여기까지 말하고 잠깐 쉬었다가 처음부터 다시 나옵니다.",
];

/// 말하는 동안 낱말 하나가 나오는 간격.
const WORD_MS: u64 = 280;

/// 모든 페이지의 이름과 제목. `record`는 열어 볼 기록이다.
pub fn pages(record: u64) -> [(&'static str, &'static str, PageName); 15] {
    [
        ("home", "홈", PageName::Home),
        ("history", "기록", PageName::History),
        ("dictionary", "사전", PageName::Dictionary),
        ("settings", "설정", PageName::Settings),
        ("models", "음성 모델", PageName::Models),
        ("writers", "언어 모델", PageName::Writers),
        ("about", "앱 정보", PageName::About),
        ("compare", "모델 비교", PageName::Compare),
        ("gestures", "제스처 및 피드백", PageName::Gestures),
        ("typing", "레이아웃 및 입력", PageName::Typing),
        ("autofill", "비밀번호 자동 완성", PageName::Autofill),
        ("people", "화자", PageName::People),
        ("shortcut", "단축키", PageName::Shortcut),
        ("dictation", "받아쓰기", PageName::Dictation),
        ("record", "기록 하나", PageName::Record(record)),
    ]
}

/// 페이지 위에 여는 창. `record`는 구간과 화자를 보여 줄 기록이다.
pub fn windows(record: u64) -> [(&'static str, &'static str, Window); 36] {
    [
        ("segment", "구간 자세히", Window::Segment { record, segment: 0 }),
        ("speaker", "화자 이름", Window::SpeakerName { record, speaker: 1 }),
        ("move", "화자 바꾸기", Window::Speaker { record, place: Spoken { segment: 1, run: 0, inside: false } }),
        ("more", "이 기록", Window::More(record)),
        ("listed", "이 기록(목록에서)", Window::Listed(record)),
        ("again", "녹음으로 다시 받아쓰기", Window::Again(record)),
        ("fix", "글 고치기", Window::Fix(Chosen { record, segment: 0, range: 0..3, old: "음".to_owned() })),
        ("same", "용어 통일", Window::Same { record, groups: same() }),
        ("alike", "비슷한 표기", Window::Alike(Box::new(alike(record)))),
        ("new-word", "새 단어", Window::Word(None)),
        ("word", "단어 편집", Window::Word(Some("Hexagon".to_owned()))),
        ("new-phrase", "새 자주 쓰는 글", Window::Phrase(None)),
        ("phrase", "단축어 편집", Window::Phrase(Some("집 주소".to_owned()))),
        ("person", "아는 화자", Window::Person("김서연".to_owned())),
        ("language", "인식 언어", Window::Language),
        ("locale", "앱 언어", Window::Locale),
        ("split", "분할 키보드", Window::Split),
        ("keep", "기록을 남겨 둘 기간", Window::Keep),
        ("ending", "무음 시 자동 종료", Window::Ending),
        ("appearance", "테마", Window::Appearance),
        ("ended", "녹음을 끝낼지 묻기", Window::Ended),
        ("trim", "뒷부분을 자를지 묻기", Window::Trim(record)),
        ("shorten", "지난 기록 지우기", Window::Shorten(Keep::Never)),
        ("hangul", "한글 키보드", Window::Hangul),
        ("pace", "백스페이스 키 속도", Window::Pace),
        ("switch", "언어 변경 방법", Window::Switch),
        ("model", "모델 자세히", Window::Model(catalog::DEFAULT)),
        ("writer", "언어 모델 자세히", Window::Model(catalog::DEFAULT_WRITER)),
        ("discard", "받아쓴 글 버리기", Window::Discard),
        ("clear", "기록 모두 지우기", Window::ClearRecords),
        ("forget", "추천 단어 초기화", Window::ForgetWords),
        ("costs-data", "모바일 데이터로 받을지 묻기", Window::CostsData(fetch())),
        ("allow-notifications", "알림 허용", Window::AllowNotifications(Notify::Hidden)),
        ("license", "라이선스 전문", Window::License),
        ("delete-model", "모델 지우기", Window::DeleteModel(catalog::DEFAULT)),
        ("delete-npu", "NPU용 encoder 지우기", Window::DeleteNpu(catalog::DEFAULT)),
    ]
}

/// 목소리를 아는 사람.
fn known(name: &str, talks: usize, ms: u64) -> Known {
    Known { name: name.to_owned(), talks, ms }
}

/// 모바일 데이터에서 받으려는 언어 모델.
fn fetch() -> Fetch {
    let model = catalog::DEFAULT_WRITER;
    Fetch { model, npu: false, bytes: model.size_bytes }
}

/// "기안서"가 잘못 적힌 모양들. 줄이 많고 이름이 긴 것도 있다.
fn alike(record: u64) -> Offer {
    let forms = [
        ("기안소", 12, "네, 같아요. ", "에 도장만 받으면"),
        ("귀안서", 3, "", " 말고 품의서를 먼저"),
        ("기한소", 2, "어제 올린 ", "는 어디 있어요"),
        ("기 안서", 1, "그 ", "를 다시 써서 낼게요"),
        ("키안서", 1, "새 ", " 양식이 나왔대요"),
        ("기암서", 1, "팀장님 ", "를 봤는데요"),
        ("기한", 4, "아니요. ", "을 넘기지만 마세요"),
        ("기안서류보관함에", 1, "어제 그 ", " 넣어 두었어요"),
        ("Pneumonoultramicroscopicsilico", 1, "그 ", "를 봐요"),
        ("기안", 2, "그 ", "을 누가 냈죠"),
    ];
    let form = |(at, (form, count, before, after)): (usize, (&str, usize, &str, &str))| Form {
        form: form.to_owned(),
        likely: at < 6,
        listable: !["기한", "기안"].contains(&form),
        count,
        before: before.to_owned(),
        after: after.to_owned(),
    };
    let forms = forms.into_iter().enumerate().map(form).collect();
    Offer { record, wrong: "기한서".to_owned(), right: "기안서".to_owned(), listed: true, listable: true, forms }
}

/// 같은 말이 여러 가지로 적힌 것 같은 묶음들.
fn same() -> Vec<Spellings> {
    let groups: [&[(&str, usize, &str, &str)]; 3] = [
        &[
            ("가운누리", 5, "다음 주에 ", "를 먼저 열고"),
            ("가온누리", 3, "그건 ", " 쪽에 물어볼게요"),
            ("가온우리", 2, "", " 화면은 거의 끝났어요"),
        ],
        &[("Pneumonoultramicroscopic", 12, "어제 말한 ", "을 다시 봐요"), ("꾸러미받스보관함", 1, "그 ", "에 넣어요")],
        &[("한지혜", 4, "", " 님이 맡기로 했어요"), ("한지해", 3, "", " 님은 내일 오세요")],
    ];
    let spelling = |&(form, count, before, after): &(&str, usize, &str, &str)| Spelling {
        form: form.to_owned(),
        count,
        words: vec![form.to_owned()],
        before: before.to_owned(),
        after: after.to_owned(),
    };
    let group = |forms: &[(&str, usize, &str, &str)]| Spellings {
        forms: forms.iter().map(spelling).collect(),
        count: forms.iter().map(|(_, count, ..)| count).sum(),
    };
    groups.map(group).to_vec()
}

/// 앱이 놓인 상황. 화면은 어느 것에서도 읽고 누를 수 있어야 한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    /// 모델을 열어 두었고 기록이 몇 개 있다. 음성 키보드와 언어 모델도 쓰고 있다.
    Usual,
    /// 기록, 화자, 사전의 단어가 많고 이름이 길다.
    Crowded,
    /// 앱을 처음 열어 받은 모델과 기록이 없다.
    Fresh,
    /// 처음 쓰는 사람에게 다음에 누를 것을 짚어 준다.
    Guided(Guide),
    /// 모델을 열어 NPU를 확인하는 중이고, 다른 모델을 받는 중이다.
    Opening,
    /// 음성 파일을 받아쓰고 있다. 두는 기간이 "저장 안 함"이다.
    Importing,
    /// 긴 녹음을 다시 받아썼다. 음성 모델을 모두 받아 두었다.
    Again,
    /// 기록의 화자를 녹음에서 다시 나누고 있다.
    Dividing,
    /// 말을 마친 기록의 화자를 앱이 저절로 다시 나누고 있다.
    Redividing,
    /// 모델을 열지 못했고 NPU를 막아 두었다. 화자 구분 모델은 받지 않았다.
    Failed,
}

impl Case {
    /// 이름과 제목.
    pub const ALL: [(&'static str, &'static str, Self); 13] = [
        ("usual", "보통", Self::Usual),
        ("crowded", "기록과 화자가 많음", Self::Crowded),
        ("fresh", "처음 엶", Self::Fresh),
        ("guided-model", "음성 모델 받기를 짚어 줌", Self::Guided(Guide::Model)),
        ("guided-microphone", "마이크를 짚어 줌", Self::Guided(Guide::Microphone)),
        ("guided-keyboard", "음성 키보드 켜기를 짚어 줌", Self::Guided(Guide::Keyboard)),
        ("guided-writer", "언어 모델 받기를 짚어 줌", Self::Guided(Guide::Writer)),
        ("opening", "모델 불러오는 중", Self::Opening),
        ("importing", "음성 파일을 받아쓰는 중", Self::Importing),
        ("again", "녹음을 다시 받아씀", Self::Again),
        ("dividing", "화자를 다시 나눔", Self::Dividing),
        ("redividing", "저절로 화자를 다시 나눔", Self::Redividing),
        ("failed", "모델 불러오기 실패", Self::Failed),
    ];
}

#[derive(Clone)]
pub struct App {
    state: State,
    /// 새것부터 차례로.
    records: Vec<Record>,
    deleted: Option<Record>,
    dictionary: Vec<Entry>,
    lessons: Vec<Lesson>,
    phrases: Vec<Phrase>,
    people: Vec<Known>,
    /// 마지막에 지운 사람.
    removed: Option<Known>,
    /// 지금 받아쓰고 있거나 방금 받아쓴 기록.
    current: Record,
    /// 받아쓰고 있는 음성 파일의 기록.
    reading: Record,
    /// 화자를 다시 나누기 시작한 때.
    dividing: u64,
}

impl App {
    pub fn new(case: Case, now: u64) -> Self {
        let mut state = State::new(Settings::default());
        (state.max_threads, state.keyboard, state.learned) = (8, Setup::On, true);
        state.npu = Some("Hexagon HTP v79, SoC 69".to_owned());
        state.settings.fit_threads(state.max_threads);
        state.engine = Engine::Ready(Ready {
            model: catalog::DEFAULT,
            description: "예시".to_owned(),
            device: Device::Npu,
            load_ms: 1_200,
            threads: state.settings.threads,
            supports_style: true,
        });
        let mut records = RECORDS.map(|(days, source, lines)| record(now - (days * DAY as f64) as u64, source, lines));
        tape(&mut records[0]);
        guess(&mut records[0], 0, "캠펑은", "캠핑은");
        guess(&mut records[0], 2, "재소는", "채소는");
        // 곳의 이름 "두물"이 사전에 있는데 "이번 주말 캠핑"으로 적힌 것이다.
        let [heard, text, wrong, right] = ["주말", "두물", "주말", "두물"].map(str::to_owned);
        records[0].segments[0].offers = vec![mishear::Offer { heard, text, wrong, right }];
        let entry = |word: &str, heard: &[&str]| Entry {
            word: word.to_owned(),
            heard: heard.iter().map(|&heard| heard.to_owned()).collect(),
        };
        let phrase = |call: &str, text: &str| Phrase { call: call.to_owned(), text: text.to_owned() };
        let greeting = "안녕하세요.\n문의해 주셔서 감사합니다.\n확인하고 다시 연락드리겠습니다.";
        let phrases = vec![phrase("집 주소", "가온시 나루로 12\n3층"), phrase("문의 인사", greeting)];
        let talks = [("김서연", 12, 185 * 60), ("박준호", 3, 42 * 60), ("이하늘", 1, 6 * 60), ("정다온", 1, 48)];
        let people = talks.map(|(name, talks, seconds)| known(name, talks, seconds * 1_000)).into();
        let dictionary = vec![entry("Hexagon", &["헥사곤"]), entry("Verbatim", &["버버팀"]), entry("받아쓰기", &[])];
        for model in [catalog::DEFAULT, catalog::DIARIZER] {
            state.model_mut(model).file.installed = true;
        }
        let mut app = Self {
            state,
            records: records.into(),
            deleted: None,
            dictionary,
            lessons: [("가운누리", "가온누리"), ("쿠버네티스", "Kubernetes"), ("안되요", "안돼요")]
                .map(|(wrong, right)| Lesson::new(wrong, right))
                .into(),
            phrases,
            people,
            removed: None,
            current: Record::default(),
            reading: Record::default(),
            dividing: 0,
        };
        match case {
            Case::Usual => {
                app.state.keyboard = Setup::Chosen;
                app.state.model_mut(catalog::DEFAULT_WRITER).file.installed = true;
            }
            Case::Crowded => app.crowd(now),
            Case::Guided(step @ (Guide::Microphone | Guide::Keyboard | Guide::Writer)) => {
                app.state.guide = true;
                app.state.hears = step != Guide::Microphone;
                app.state.keyboard = if step == Guide::Writer { Setup::Chosen } else { Setup::Off };
                catalog::WRITERS.iter().for_each(|&writer| app.state.model_mut(writer).file = FileState::default());
                (app.records, app.dictionary, app.lessons, app.phrases) = Default::default();
                app.people.clear();
            }
            Case::Fresh | Case::Guided(Guide::Model) => {
                let mut state = State::new(app.state.settings.clone());
                (state.max_threads, state.keyboard) = (app.state.max_threads, Setup::Off);
                state.guide = case != Case::Fresh;
                app = Self {
                    state,
                    records: Vec::new(),
                    dictionary: Vec::new(),
                    lessons: Vec::new(),
                    phrases: Vec::new(),
                    people: Vec::new(),
                    ..app
                };
            }
            Case::Opening => {
                app.state.engine = Engine::Loading { model: catalog::DEFAULT, checking: true };
                let transfer = |verifying| Transfer {
                    done_bytes: 1_234_567_890,
                    total_bytes: 2_345_678_901,
                    bytes_per_sec: 12_345_678,
                    verifying,
                    waiting: None,
                };
                let others = app.state.models.iter_mut().filter(|other| !other.file.installed);
                for (i, other) in others.enumerate() {
                    let file = FileState { transfer: (i < 2).then(|| transfer(i == 1)), ..FileState::default() };
                    other.file = FileState { partial_bytes: 1_234_567_890, ..file };
                    if let Some(npu) = &mut other.npu {
                        npu.file = file;
                    }
                }
            }
            Case::Importing => {
                let (id, _) = app.pick(now);
                app.import(id, 340);
                app.state.unkept = app.records.last().map(|record| record.id);
            }
            Case::Again => {
                catalog::ALL.into_iter().for_each(|model| app.state.model_mut(model).file.installed = true);
                let from = app.records[0].id;
                app.again(from, from + 1);
                app.finish_import(true);
                for record in &mut app.records[..2] {
                    (record.tape_ms, record.model) = (3_725_000, Some(catalog::DEFAULT));
                }
            }
            Case::Dividing => {
                let record = app.records[0].id;
                app.records[0].tape_ms = 3_725_000;
                app.dividing = now;
                app.state.importing = Some(Importing {
                    record,
                    step: Step::Writing,
                    total_ms: 3_725_000,
                    dividing: true,
                    ..Importing::default()
                });
            }
            Case::Redividing => {
                app.records[0].tape_ms = 1_500_000;
                app.state.redividing = Some(app.records[0].id);
            }
            Case::Failed => {
                let reason =
                    "모델 파일을 읽을 수 없습니다: tensor 'encoder.layers.31.self_attn.k_proj.weight' not found";
                app.state.engine = Engine::Failed(reason.to_owned());
                (app.state.npu, app.state.npu_blocked, app.state.keyboard) = (None, true, Setup::Off);
                for model in &mut app.state.models {
                    // 화자 구분은 켰는데 그 모델은 받지 않았다.
                    model.file.installed = model.model != catalog::DIARIZER;
                    if let Some(npu) = &mut model.npu {
                        npu.file.installed = true;
                        npu.check = Some(DeviceCheck::failed("실행 중 앱 종료"));
                    }
                }
            }
        }
        app
    }

    /// 기록과 단어를 늘리고, 가장 새로운 기록을 화자 여덟 명이 말한 긴 글로 바꾼다.
    fn crowd(&mut self, now: u64) {
        const NAMES: [&str; 4] = [
            "김수한무 거북이와 두루미",
            "Christopher Montgomery-Featherstonehaugh",
            "이",
            "마케팅본부 신규사업팀 박 책임",
        ];
        let said = RECORDS.iter().flat_map(|(_, _, lines)| lines.iter().map(|(_, text)| *text));
        let lines: Vec<(i32, &str)> =
            said.cycle().take(60).enumerate().map(|(i, text)| (i as i32 % 8 + 1, text)).collect();
        let mut first = record(now - 60_000, Source::App, &lines);
        // 뒤가 빠졌을 수 있는 구간은 가운데와 맨 끝에 있을 수 있다.
        for segment in [1, 59] {
            first.segments[segment].note = Some("결과가 중간에 끊김".to_owned());
        }
        // 도중에 멈춘 음성 파일의 기록이다.
        tape(&mut first);
        let done_ms = first.tape_ms / 3;
        let name = "아주 긴 이름의 파일 ".repeat(8) + ".m4a";
        first.file = Some(Origin { name, length_ms: first.tape_ms, done_ms, done: false, keep: true, again: None });
        first.names = NAMES.iter().enumerate().map(|(i, name)| (i as i32 + 1, (*name).to_owned())).collect();
        // 띄어쓰기가 없어 줄을 나눌 곳이 없는 글.
        let unbroken = "가나다라마바사아자차카타파하".repeat(8);
        let more = (1..60).map(|i| {
            let text = if i % 7 == 0 { &*unbroken } else { lines[i % lines.len()].1 };
            record(now - i as u64 * DAY / 3, if i % 3 == 0 { Source::Keyboard } else { Source::App }, &[(0, text)])
        });
        self.records = [first].into_iter().chain(more).collect();
        let entry = |i: usize| Entry {
            word: match i % 3 {
                0 => format!("단어{i}"),
                1 => format!("{}{i}", "아주긴고유명사".repeat(5)),
                _ => format!("Pneumonoultramicroscopicsilicovolcanoconiosis {i}"),
            },
            heard: (0..i % 6).map(|n| format!("다르게 적히는 말 {n}")).collect(),
        };
        self.dictionary = (0..60).map(entry).collect();
        let phrase = |i: usize| Phrase {
            call: format!("{}{i}", ["인사말", "아주 길게 적은 부르는 말 ", "Pneumonoultramicroscopic "][i % 3]),
            text: "여러 줄로 적은 긴 글입니다.\n".repeat(i + 1),
        };
        self.phrases.extend((0..12).map(phrase));
        let person = |i: usize| known(&format!("{} {i}", NAMES[i % 4]), i * 7, i as u64 * 50 * 60_000);
        self.people.extend((0..12).map(person));
        // 이름이 긴 것. 화면 언어마다 다른 모델을 고르지 않게 id로 견준다.
        self.state.settings.model = catalog::ALL.into_iter().max_by_key(|model| model.id.len()).unwrap();
        self.state.memory_bytes = 3_456_789_012;
    }

    /// 화면이 열렸을 때 앱이 보내는 것.
    pub fn start(&self) -> Vec<Event> {
        vec![
            self.state(),
            Event::Segments(self.current.segments.clone()),
            self.summaries(),
            self.usage(),
            Event::Dictionary(self.dictionary.clone()),
            Event::Lessons(self.lessons.clone()),
            Event::Phrases(self.phrases.clone()),
            Event::People(self.people.clone()),
        ]
    }

    /// 가장 새로운 기록의 번호. 음성 파일을 받아쓰고 있으면 그 기록이고, 기록이 없으면 0.
    pub fn newest(&self) -> u64 {
        let importing = self.state.importing.as_ref().map(|file| file.record);
        importing.or(self.records.first().map(|record| record.id)).unwrap_or(0)
    }

    /// 지금 상태. 시험에서 바꿔 보낸다.
    pub fn snapshot(&self) -> State {
        self.state.clone()
    }

    pub fn listening(&self) -> bool {
        self.state.recording
    }

    /// 화면이 시킨 일을 하고 앱이 보낼 것을 돌려준다. 흉내 내지 않는 일이면 비어 있다.
    pub fn ask(&mut self, command: Command, now: u64) -> Vec<Event> {
        match command {
            Command::Start { resume } => self.listen(resume, now),
            Command::Stop => self.stop(true),
            Command::Discard => self.stop(false),
            Command::Compare(request) => {
                self.state.comparison = match request {
                    Compare::Listen => Some(Comparison::new(now, self.transcribers())),
                    Compare::Done => Some(self.compared()),
                    Compare::Discard | Compare::Leave => None,
                };
                vec![self.state()]
            }
            Command::Change(change) => {
                self.state.settings.apply(change);
                // 고르지 않았을 때의 언어는 앱이 휴대폰에서 읽는다.
                self.state.locale = self.state.settings.locale.unwrap_or_default();
                vec![self.state()]
            }
            Command::OpenRecord(id) => {
                let mut records = self.records.iter().chain([&self.reading]);
                records.find(|record| record.id == id).map(opened).into_iter().collect()
            }
            Command::Play(play) => self.play(play, now),
            Command::PickFile => {
                let (_, events) = self.pick(now);
                events
            }
            Command::StopImport => self.stop_import(),
            Command::TranscribeAgain { record, .. } => {
                let events = self.again(record, now);
                self.import(now, 0);
                events
            }
            Command::DeleteRecord(id) => {
                if let Some(at) = self.records.iter().position(|record| record.id == id) {
                    self.deleted = Some(self.records.remove(at));
                }
                vec![self.summaries()]
            }
            Command::RestoreRecord => {
                self.records.extend(self.deleted.take());
                self.records.sort_by_key(|record| std::cmp::Reverse(record.id));
                vec![self.summaries()]
            }
            Command::ClearRecords => {
                self.records.clear();
                self.state.learned = false;
                vec![self.state(), self.summaries(), self.usage()]
            }
            Command::ForgetWords => {
                self.state.learned = false;
                vec![self.state()]
            }
            Command::ForgetLesson { wrong, right } => {
                self.lessons.retain(|lesson| lesson.wrong != wrong || lesson.right != right);
                vec![Event::Lessons(self.lessons.clone())]
            }
            Command::RestoreLesson(lesson) => {
                self.lessons.insert(0, lesson);
                vec![Event::Lessons(self.lessons.clone())]
            }
            Command::Search(text) => {
                let has = |record: &&Record| record.segments.iter().any(|segment| segment.text.contains(&text));
                vec![Event::Found(self.records.iter().filter(has).map(|record| record.id).collect())]
            }
            Command::MarkOwn { record, speaker } => self.move_speaker(record, |record| {
                record.own = speaker;
                true
            }),
            Command::NameSpeaker { record, speaker, name } => {
                let Some(record) = self.records.iter_mut().find(|known| known.id == record) else { return Vec::new() };
                record.names.retain(|(known, _)| *known != speaker);
                if !name.is_empty() {
                    record.names.push((speaker, name));
                }
                vec![opened(record)]
            }
            Command::MoveSpeaker { record, from, to, reach } => {
                self.move_speaker(record, |record| record.move_speaker(from, to, reach))
            }
            Command::UndoMoveSpeaker(record) => self.move_speaker(record, Record::undo_move),
            Command::TidyRecord(id) => {
                let Some(record) = self.records.iter_mut().find(|known| known.id == id) else { return Vec::new() };
                let Tidied { changed, places } =
                    tidy::tidy(&record.segments, &self.dictionary, self.state.settings.rules());
                changed.into_iter().for_each(|(index, segment)| record.segments[index] = segment);
                vec![opened(record), Event::Tidied { record: id, places }]
            }
            Command::UndoTidy(id) => {
                let Some(record) = self.records.iter_mut().find(|known| known.id == id) else { return Vec::new() };
                let undone = tidy::undo(&record.segments);
                let notice = Event::Notice(undone.notice());
                undone.changed.into_iter().for_each(|(index, segment)| record.segments[index] = segment);
                vec![opened(record), notice]
            }
            Command::DivideAgain(record) => {
                let total_ms = self.records.iter().find(|known| known.id == record).map_or(0, |known| known.tape_ms);
                let step = Step::Writing;
                self.dividing = now;
                self.state.importing =
                    Some(Importing { record, step, total_ms, dividing: true, ..Importing::default() });
                vec![self.state()]
            }
            Command::UndoDivide(id) => {
                let Some(record) = self.records.iter_mut().find(|known| known.id == id) else { return Vec::new() };
                record.undo_divide();
                vec![opened(record)]
            }
            Command::FindSpellings(record) => vec![Event::Spellings { record, groups: same() }],
            Command::FixSpellings { spellings, .. } => {
                vec![Event::SpellingsFixed(spellings.iter().map(|spelling| spelling.count).sum())]
            }
            Command::UseSaid { record, segment, said } => self.use_said(record, segment, said),
            Command::RejectGuess { record, segment, start, end, .. } => self.reject(record, segment, &(start..end)),
            Command::TakeOffer { record, offer } => self.take(record, &offer),
            Command::SaveWord { word, entry } => {
                self.dictionary.retain(|known| Some(&known.word) != word.as_ref() && known.word != entry.word);
                self.dictionary.push(entry);
                self.dictionary.sort_by(|a, b| a.word.cmp(&b.word));
                vec![Event::Dictionary(self.dictionary.clone())]
            }
            Command::DeleteWord(word) => {
                self.dictionary.retain(|known| known.word != word);
                vec![Event::Dictionary(self.dictionary.clone())]
            }
            Command::SavePhrase { call, phrase } => {
                self.phrases.retain(|known| Some(&known.call) != call.as_ref() && known.call != phrase.call);
                self.phrases.insert(0, phrase);
                vec![Event::Phrases(self.phrases.clone())]
            }
            Command::RenamePerson { old, new } => {
                self.people.iter_mut().filter(|known| known.name == old).for_each(|known| known.name.clone_from(&new));
                vec![Event::People(self.people.clone())]
            }
            Command::RemovePerson(name) => {
                self.removed = self.people.iter().find(|known| known.name == name).cloned();
                self.people.retain(|known| known.name != name);
                vec![Event::People(self.people.clone())]
            }
            Command::RestorePerson => {
                self.people.extend(self.removed.take());
                vec![Event::People(self.people.clone())]
            }
            Command::DeletePhrase(call) => {
                self.phrases.retain(|known| known.call != call);
                vec![Event::Phrases(self.phrases.clone())]
            }
            _ => Vec::new(),
        }
    }

    /// 듣는 동안 입력의 크기와 받아쓴 글을 보낸다.
    pub fn tick(&mut self, now: u64) -> Vec<Event> {
        if self.state.importing.as_ref().is_some_and(|file| file.dividing) {
            return self.divide(now);
        }
        if self.state.importing.is_some() {
            return self.write(now);
        }
        if !self.state.recording {
            return Vec::new();
        }
        let wave = (now as f64 / 90.0).sin() * (now as f64 / 370.0).cos();
        let mut events = vec![Event::Level(Level { db: -26.0 + 18.0 * wave as f32, voice: true })];
        let Some(segment) = self.current.segments.last_mut() else { return events };
        let line = SPOKEN[segment.id as usize % SPOKEN.len()];
        let spoken = (now.saturating_sub(segment.started_at) / WORD_MS) as usize;
        if spoken > line.split(' ').count() + 2 {
            let id = segment.id + 1;
            *segment = finished(segment.id, segment.started_at, 0, line);
            events.push(Event::Segment(Box::new(segment.clone())));
            self.current.segments.push(heard(id, now));
        } else {
            let text = line.split(' ').take(spoken).collect::<Vec<_>>().join(" ");
            if text != segment.text {
                segment.text = text;
                events.push(Event::Segment(Box::new(segment.clone())));
            }
        }
        events
    }

    /// 받은 음성 모델.
    fn transcribers(&self) -> Vec<catalog::Model> {
        catalog::ALL.into_iter().filter(|&model| self.state.model(model).file.installed).collect()
    }

    /// 모델마다 받아쓴 것. 네 번째는 들은 말이 없고, 다섯 번째는 받아쓰지 못했다.
    fn compared(&self) -> Comparison {
        let mut comparison = Comparison { listening: false, ..Comparison::new(0, self.transcribers()) };
        for (i, take) in comparison.takes.iter_mut().enumerate() {
            let text = if i == 3 { "" } else { SPOKEN[i % 2] };
            take.stage = match i {
                4 => Stage::Failed("모델 실행 실패".to_owned()),
                _ => Stage::Done { text: text.to_owned(), wall_ms: 1_300 * (i as u64 + 1) },
            };
        }
        comparison
    }

    fn listen(&mut self, resume: bool, now: u64) -> Vec<Event> {
        if !resume || self.current.id == 0 {
            self.current = Record { id: now, ..Record::default() };
        }
        self.records.retain(|record| record.id != self.current.id);
        let id = self.current.segments.last().map_or(0, |segment| segment.id + 1);
        self.current.segments.push(heard(id, now));
        self.state.session = Some(Session {
            record: self.current.id,
            source: Source::App,
            names: self.current.names.clone(),
            me: self.current.me(),
            tape_ms: self.current.tape_ms,
            ended: None,
        });
        (self.state.taping, self.state.playing) = (self.state.settings.tape, None);
        (self.state.recording, self.state.recording_since) = (true, now);
        vec![self.state(), Event::Segments(self.current.segments.clone())]
    }

    fn stop(&mut self, keep: bool) -> Vec<Event> {
        (self.state.recording, self.state.taping) = (false, false);
        // 말하다 만 구간은 그때까지의 글로 끝낸다.
        if let Some(last) = self.current.segments.pop()
            && !last.text.is_empty()
        {
            self.current.segments.push(finished(last.id, last.started_at, 0, &last.text));
        }
        if !keep {
            self.current = Record::default();
            self.state.session = None;
        } else if !self.current.segments.is_empty() {
            if self.state.settings.tape {
                tape(&mut self.current);
            }
            if let Some(session) = &mut self.state.session {
                session.tape_ms = self.current.tape_ms;
            }
            self.records.insert(0, self.current.clone());
        }
        vec![self.state(), Event::Segments(self.current.segments.clone()), self.summaries(), self.usage()]
    }

    fn play(&mut self, play: Play, now: u64) -> Vec<Event> {
        let length = |id: u64| {
            let records = self.records.iter().chain([&self.current]);
            records.filter(|record| record.id == id).map(|record| record.tape_ms).max().unwrap_or(0)
        };
        let paused = self.state.playing.map(|playing| Playing { at_ms: playing.at(now), since: None, ..playing });
        self.state.playing = match play {
            Play::From { record, at_ms } => {
                Some(Playing { record, at_ms, since: Some(now), length_ms: length(record) })
            }
            Play::Pause => paused,
            Play::Resume => paused.map(|playing| Playing { since: Some(now), ..playing }),
            Play::Stop => None,
        };
        vec![self.state()]
    }

    /// 고른 음성 파일을 받아쓰기 시작한다.
    fn pick(&mut self, now: u64) -> (u64, Vec<Event>) {
        let name = "주간 회의 녹음 12월 셋째 주.m4a".to_owned();
        let file = Origin { name: name.clone(), length_ms: 13_000, keep: true, ..Origin::default() };
        self.reading = Record { id: now, file: Some(file), ..Record::default() };
        let importing = Importing { record: now, name, total_ms: 13_000, ..Importing::default() };
        (self.state.importing, self.state.unkept) = (Some(importing), None);
        (now, vec![self.state()])
    }

    /// 기록 `from`의 녹음을 다시 받아쓰기 시작한다.
    fn again(&mut self, from: u64, id: u64) -> Vec<Event> {
        let file = Origin { length_ms: 13_000, keep: true, again: Some(from), ..Origin::default() };
        self.reading = Record { id, file: Some(file), ..Record::default() };
        self.state.importing = Some(Importing { record: id, total_ms: 13_000, ..Importing::default() });
        self.import(id, 1000);
        self.reading.segments.iter_mut().zip(turns(id)).for_each(|(segment, turns)| segment.turns = turns);
        vec![self.state()]
    }

    /// 파일을 `part`‰까지 받아쓴 것으로 둔다.
    fn import(&mut self, id: u64, part: u64) {
        let Some(file) = &mut self.state.importing else { return };
        (file.step, file.done_ms) = (Step::Writing, file.total_ms * part / 1000);
        let done = file.done_ms;
        let whole = record(id, Source::App, RECORDS[0].2);
        self.reading.segments = whole.segments.into_iter().filter(|segment| segment.started_at - id < done).collect();
        for segment in &mut self.reading.segments {
            // 화자는 다 받아쓴 뒤에 나눈다.
            (segment.at_ms, segment.turns) = (Some(segment.started_at - id), Vec::new());
        }
    }

    /// 2초 동안 가져오고 8초 동안 받아쓴 뒤 2초 동안 화자를 나눈다.
    fn write(&mut self, now: u64) -> Vec<Event> {
        let Some(id) = self.state.importing.as_ref().map(|file| file.record) else { return Vec::new() };
        match now.saturating_sub(id) {
            ..2_000 => return Vec::new(),
            past @ 2_000..10_000 => self.import(id, (past - 2_000) / 8),
            10_000..12_000 => {
                self.import(id, 1000);
                self.state.importing.iter_mut().for_each(|file| file.step = Step::Splitting);
            }
            _ => {
                self.reading.segments.iter_mut().zip(turns(id)).for_each(|(segment, turns)| segment.turns = turns);
                return self.finish_import(true);
            }
        }
        vec![self.state(), Event::Written { record: id, segments: self.reading.segments.clone() }]
    }

    /// 4초 동안 녹음을 다시 듣고, 둘로 나뉜 사람을 하나로 만든다.
    fn divide(&mut self, now: u64) -> Vec<Event> {
        let Some(file) = &mut self.state.importing else { return Vec::new() };
        let past = now.saturating_sub(self.dividing);
        if past < 4_000 {
            file.done_ms = file.total_ms * past / 4_000;
            return vec![self.state()];
        }
        let id = file.record;
        self.state.importing = None;
        let Some(record) = self.records.iter_mut().find(|known| known.id == id) else { return vec![self.state()] };
        let one = |turn: &SpeakerTurn| SpeakerTurn { speaker: turn.speaker.min(2), ..*turn };
        let found = record.segments.iter().map(|s| (s.id, s.heard().iter().map(one).collect())).collect();
        let people = record.divide(found);
        vec![opened(record), self.state(), Event::Divided { record: id, people }]
    }

    fn stop_import(&mut self) -> Vec<Event> {
        if self.state.importing.take_if(|file| file.dividing).is_some() {
            return vec![self.state()];
        }
        let split = self.state.importing.as_ref().is_some_and(|file| file.step == Step::Splitting);
        self.finish_import(split)
    }

    fn finish_import(&mut self, done: bool) -> Vec<Event> {
        let Some(file) = self.state.importing.take() else { return Vec::new() };
        let mut record = std::mem::take(&mut self.reading);
        if record.segments.is_empty() {
            return vec![self.state()];
        }
        tape(&mut record);
        record.file.iter_mut().for_each(|origin| (origin.done, origin.done_ms) = (done, file.done_ms));
        let opened = opened(&record);
        self.records.insert(0, record);
        vec![opened, self.state(), self.summaries()]
    }

    fn move_speaker(&mut self, id: u64, change: impl FnOnce(&mut Record) -> bool) -> Vec<Event> {
        let Some(record) = self.records.iter_mut().find(|known| known.id == id) else { return Vec::new() };
        if change(record) {
            vec![opened(record)]
        } else {
            vec![Event::Notice("그사이에 글이 바뀌어 화자를 바꾸지 못했습니다".to_owned())]
        }
    }

    fn use_said(&mut self, record: u64, segment: i32, said: bool) -> Vec<Event> {
        if record == self.current.id {
            let Some(found) = self.current.segments.iter_mut().find(|known| known.id == segment) else {
                return Vec::new();
            };
            found.use_said(said);
            return vec![Event::Segment(Box::new(found.clone()))];
        }
        let Some(record) = self.records.iter_mut().find(|known| known.id == record) else { return Vec::new() };
        record.segments.iter_mut().filter(|known| known.id == segment).for_each(|known| known.use_said(said));
        vec![opened(record)]
    }

    fn take(&mut self, record: u64, offer: &mishear::Offer) -> Vec<Event> {
        let Some(record) = self.records.iter_mut().find(|known| known.id == record) else { return Vec::new() };
        for known in &mut record.segments {
            fix::take(known, offer);
        }
        vec![opened(record), Event::Fixed { more: 0 }]
    }

    fn reject(&mut self, record: u64, segment: i32, range: &Range<usize>) -> Vec<Event> {
        let Some(record) = self.records.iter_mut().find(|known| known.id == record) else { return Vec::new() };
        for known in record.segments.iter_mut().filter(|known| known.id == segment) {
            fix::reject(known, range);
        }
        vec![opened(record), Event::Fixed { more: 0 }]
    }

    fn state(&self) -> Event {
        Event::State(Box::new(self.state.clone()))
    }

    fn summaries(&self) -> Event {
        Event::Records(self.records.iter().map(Record::summary).collect())
    }

    fn usage(&self) -> Event {
        let usage = self.records.iter().map(Record::summary);
        Event::Usage(
            usage.map(|s| Usage { at: s.id, audio_ms: s.audio_ms, wall_ms: s.wall_ms, chars: s.chars }).collect(),
        )
    }
}

fn opened(record: &Record) -> Event {
    Event::Record(Box::new(record.clone()))
}

fn record(id: u64, source: Source, lines: Lines) -> Record {
    let mut at = id;
    let segments = lines.iter().enumerate().map(|(i, (speaker, text))| {
        let segment = finished(i as i32, at, *speaker, text);
        at += segment.audio_ms + 800;
        segment
    });
    Record { id, source, segments: segments.collect(), ..Record::default() }
}

/// 받아쓰는 음성 파일에서 구간마다 누가 말했는지.
fn turns(id: u64) -> impl Iterator<Item = Vec<SpeakerTurn>> {
    record(id, Source::App, RECORDS[0].2).segments.into_iter().map(|segment| segment.turns)
}

/// 구간마다의 자리와 함께 소리를 저장한 것으로 둔다.
fn tape(record: &mut Record) {
    for segment in &mut record.segments {
        segment.at_ms = Some(segment.started_at - record.id);
        record.tape_ms = segment.started_at - record.id + segment.audio_ms;
    }
}

/// `at`번째 구간의 `said`를 앱이 `right`로 바로잡은 것으로 둔다.
fn guess(record: &mut Record, at: usize, said: &str, right: &str) {
    let segment = &mut record.segments[at];
    let start = segment.text.find(said).expect("the word is in the sample");
    fix::apply_by(segment, start..start + said.len(), right, fix::By::Listed);
}

/// 말하기 시작한 구간.
fn heard(id: i32, at: u64) -> Segment {
    Segment { id, started_at: at, state: SegmentState::Listening, ..Segment::default() }
}

/// 전사가 끝나 다듬은 구간.
fn finished(id: i32, at: u64, speaker: i32, text: &str) -> Segment {
    let word = |(i, word): (usize, &str)| {
        let start_ms = i as i64 * WORD_MS as i64;
        Word { text: word.to_owned(), start_ms, end_ms: start_ms + WORD_MS as i64 }
    };
    let words: Vec<Word> = text.split(' ').enumerate().map(word).collect();
    let audio_ms = words.len() as u64 * WORD_MS;
    let refined = refine::refine(text, &words, None, Settings::default().refine);
    let turn = SpeakerTurn { speaker, start_ms: 0, end_ms: audio_ms as i64 };
    let mut segment = Segment {
        id,
        started_at: at,
        state: SegmentState::Done,
        text: text.to_owned(),
        words,
        audio_ms,
        wall_ms: audio_ms / 12,
        turns: if speaker > 0 { vec![turn] } else { Vec::new() },
        ..Segment::default()
    };
    segment.set_refined(refined);
    segment
}
