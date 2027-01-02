//! Windows에서 다른 앱의 칸에 말로 글을 적는다.
//!
//! 단축키를 누르면 음성 키보드와 같은 길로 듣고, 나온 글을 [`Page`]에서 완성해 [`Typist`]가 정한 만큼 칸에 적는다. 칸을 읽고 적는 일은
//! 답이 늦을 수 있어 글쇠를 받는 스레드가 아니라 여기의 스레드 하나에서 모두 한다.

use std::{
    fs, mem,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::Ordering,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use verbatim_core::{
    autotest::Script,
    bubble::{Press, Show},
    catalog::{self, Model},
    fmt,
    ghost::Place,
    ipc::{Command, Event},
    keyboard::{Field, marks::Marks, tidying::Answer},
    page::{Ask, Page},
    paint::{Color, Letters},
    record::Source,
    sample::Sample,
    say,
    settings::Change,
    shortcut::{Act, Keys, Way},
    state::{Engine, State},
    typist::{self, Step, Typist},
    update::{RELEASES, Status},
};
use verbatim_engine::{error, info, samples};
use verbatim_win::{
    aim::Aim,
    clip,
    field::{Failed, Reader},
    float,
    input::{self, Break},
    mic,
    process::{self, Only},
    startup,
    tone::{self, Tone},
    tray::{self, Item, Row},
    watch::{Seen, Watch, usual_keys},
};

mod ghost;
mod pane;

use ghost::{Ghost, Line};
use pane::Pane;

use verbatim_screen::PageName;
use verbatim_win_screen::{FieldFont, Fonts, Host, Window, family};

use super::Dirs;
use crate::{
    audio::{AudioSource, Playback},
    controller,
    controller::{Controller, Devices},
    panics,
};

/// 칸에서 읽어 둘, 말하기 전부터 있던 글의 길이(글자).
const CONTEXT: usize = 200;
/// 말이 이만큼 없으면 스스로 끝낸다. 켜 둔 것을 잊어도 마이크가 계속 켜져 있지 않게 한다.
const QUIET: Duration = Duration::from_secs(60);
/// 끝내려고 두 번 누른 것을 새로 말하려는 것으로 보지 않는 시간.
const TWICE: Duration = Duration::from_millis(700);
/// 알림을 보이는 시간.
const NOTICE: Duration = Duration::from_secs(4);
/// 정리한 글을 되돌리는 버튼을 보이는 시간. 바뀐 글을 한 번 읽어 볼 만큼이다.
const UNDO: Duration = Duration::from_secs(5);
/// 말이 끝나고 이만큼 지나면 그래픽 메모리를 내놓는다. 이어서 말하면 내놓지 않는다.
const YIELD_AFTER: Duration = Duration::from_secs(10);
/// 겹쳐 그린 글의 자리를 다시 보는 간격(ms).
const FOLLOW: u64 = 120;
/// 겹쳐 그리고 있던 글의 자리를 찾지 못했을 때 이어서 다시 보는 수.
const LOOKS: u8 = 8;
/// 겹쳐 그린 글의 옅기.
const PALE: f32 = 0.42;
/// 단축키를 떼기를 기다리는 시간.
const LET_GO: Duration = Duration::from_secs(2);
/// 앱이 답하지 않아 이미 적은 글을 바꾸지 못하면 다시 해 보는 간격과 수.
const RETRY: u64 = 300;
const TRIES: u8 = 6;
/// 전사와 정리를 기다리는 가장 긴 시간. 넘으면 지금까지의 글로 끝낸다.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// 끝내기를 눌렀을 때 마지막 말의 전사를 기다리는 시간.
const LAST_WORDS: Duration = Duration::from_secs(10);

pub fn dirs() -> Dirs {
    let root = process::local_folder().unwrap_or_else(|| "target/app-data".into()).join("Verbatim");
    let files = root.join("files");
    let models = root.join("models");
    for folder in [&files, &models] {
        fs::create_dir_all(folder).expect("the folder of this user is writable");
    }
    crate::files::delete_retired(&models);
    Dirs { files, external: root.clone(), models, native_libs: root }
}

/// 사람 대신 시험이 앱을 쓸 때 정하는 것.
pub struct Trial {
    /// 마이크 대신 넣는 소리.
    pub sample: Sample,
    /// 모델을 이만큼 늦게 연다.
    pub opens: Duration,
    /// 언어 모델 대신 하는 답.
    pub tidy: Option<Script>,
    /// 단축키를 고르는 창을 연다.
    pub window: bool,
}

/// 앱을 켠다. 이미 켜져 있으면 바로 돌아온다. 기록을 쓰는 프로세스는 하나여야 한다.
pub fn run(trial: Option<Trial>) {
    let Some(_only) = Only::take() else { return };
    // 글을 적는 스레드만 끝나면 마이크가 켜진 채 단축키도 듣지 않는다. 앱이 끝나면 모두 풀린다.
    panics::end_the_app();
    if let Some(trial) = &trial {
        controller::open_later(trial.opens);
    }
    let controller = controller();
    let sample = trial.as_ref().map(|trial| trial.sample);
    let opens = trial.as_ref().is_some_and(|trial| trial.window);
    controller.script_tidier(trial.and_then(|trial| trial.tidy));
    // 폴더를 옮긴 뒤 켜면 다음 로그인에도 켜지게 고친다. 켜 두지 않았으면 아무 일도 하지 않는다.
    if let Err(e) = startup::follow() {
        error!("Verbatim", "the path to start at login cannot be updated: {e}");
    }
    choose_installed(controller);
    controller.finish_readying();
    let taste = Taste::open(controller.dirs.files.join("windows.json"));
    controller.view.update(|state| state.usual_keys = usual_keys());
    let (tell, told) = mpsc::channel();
    // 듣는 동안이 아니어도 연결해 두어, 말하기 전에 모델을 열어 둔다.
    let to = tell.clone();
    controller.set_keyboard(Some(Box::new(move |event| {
        if matches!(event, Event::State(_) | Event::Segment(_) | Event::Dropped(_) | Event::Level(_) | Event::Notice(_))
        {
            _ = to.send(Told::Event(event));
        }
    })));
    if opens || get_model(controller).is_some() {
        _ = tell.send(Told::Open);
    } else if !startup::is_on() {
        // 로그인할 때마다 켜지면 매번 알리지 않는다.
        tray::tell(&say::desk::ready(&controller.view.read(State::shortcut).0.name()));
    }
    let last = Arc::new(Mutex::new(String::new()));
    let taste = Arc::new(Mutex::new(taste));
    let (said, to, kept) = (Arc::clone(&last), tell.clone(), Arc::clone(&taste));
    let clicks = tell.clone();
    let desk = thread::spawn(move || {
        let pane = Pane::open(move |press| _ = clicks.send(Told::Pressed(press)));
        // 칸은 읽는 것을 만든 스레드에서만 읽을 수 있다.
        match Reader::new() {
            Ok(reader) => {
                Desk {
                    watch: None,
                    keys: (usual_keys(), Way::Press),
                    picking: false,
                    window: None,
                    reader,
                    tell: to,
                    started: Instant::now(),
                    talk: None,
                    looked: Instant::now(),
                    last: said,
                    sample,
                    taste: kept,
                    pane,
                    ghost: Ghost::open(),
                    fonts: family().and_then(|family| Fonts::new(family, 1.0)).ok(),
                    left: String::new(),
                    undo: None,
                    until: None,
                    models: Models::default(),
                    // 앱을 켤 때 미리 올린 것도 말하지 않으면 내놓는다.
                    yields: Some(Instant::now() + YIELD_AFTER),
                }
                .serve(&told);
            }
            Err(e) => error!("Verbatim", "the text of other apps cannot be read: {e}"),
        }
    });
    let (shown, tasted) = (Arc::clone(&last), Arc::clone(&taste));
    let to = tell.clone();
    let rows = move || {
        let said = !shown.lock().unwrap().is_empty();
        let row = |text: &str, enabled, choice| Item::Row(Row { text: text.into(), enabled, checked: false, choice });
        let check = |text: &str, checked, choice| Item::Row(Row { checked, ..Row::new(text, choice) });
        let (hears, readying) = (controller.is_typing(), controller.is_readying());
        let (sounds, ghost) = {
            let taste = tasted.lock().unwrap();
            (taste.sounds, taste.ghost)
        };
        let (keys, way) = controller.view.read(State::shortcut);
        let mut rows = vec![
            match hears {
                true => row(&format!("{}\t{}", say::desk::stop_dictation(), keys.name()), true, Choice::Finish),
                false => row(&format!("{}\t{}", say::home::start_dictation(), keys.name()), false, Choice::None),
            },
            row(say::desk::shortcut(), true, Choice::Shortcut),
            Item::Gap,
            row(say::desk::copy_last(), said, Choice::Copy),
            Item::Gap,
            check(say::desk::sounds(), sounds, Choice::Sounds),
            check(say::desk::ghost(), ghost, Choice::Ghost),
            check(say::terms::auto_format(), controller.view.settings().clean, Choice::Clean),
            check("Windows 시작 시 자동 실행", startup::is_on(), Choice::Startup),
            Item::Gap,
            Item::Group(say::terms::speech_recognition().into(), controller.view.read(model_rows)),
            Item::Group(say::home::language_models().into(), controller.view.read(|s| writer_rows(s, readying))),
            Item::Group(say::terms::device().into(), device_rows(&controller.devices())),
            Item::Gap,
            controller.view.read(|s| update_row(s.update)),
            row(say::desk::exit(), true, Choice::Quit),
        ];
        if way == Way::Press {
            rows.insert(3, row(&format!("{}\t{}+V", say::desk::type_again(), keys.name()), false, Choice::None));
        }
        if let Some(get) = get_model(controller) {
            rows.insert(0, Item::Row(get));
        }
        rows
    };
    let asks = tell.clone();
    let chose = move |choice| {
        match choice {
            Choice::None => {}
            Choice::Shortcut => _ = asks.send(Told::Open),
            Choice::Copy => {
                if let Err(e) = clip::copy(&last.lock().unwrap()) {
                    error!("Verbatim", "the last text cannot be copied: {e}");
                }
            }
            Choice::Get(model) => {
                if model.writer.is_none() {
                    _ = asks.send(Told::Want(model));
                }
                controller.act(Command::Download(model));
            }
            Choice::Stop(model) => controller.act(Command::CancelDownload(model)),
            Choice::Model(model) if model.writer.is_some() => controller.change([Change::Writer(model)]),
            Choice::Model(model) => _ = asks.send(Told::Want(model)),
            Choice::Finish => controller.stop_typing(),
            Choice::Device(device) => controller.change([Change::Device(device)]),
            Choice::Sounds => {
                let mut taste = taste.lock().unwrap();
                taste.sounds = !taste.sounds;
                taste.save();
            }
            Choice::Clean => controller.change([Change::Clean(!controller.view.settings().clean)]),
            Choice::Ghost => {
                let mut taste = taste.lock().unwrap();
                taste.ghost = !taste.ghost;
                taste.save();
            }
            Choice::Startup => {
                if let Err(e) = startup::set(!startup::is_on()) {
                    error!("Verbatim", "starting at login cannot be changed: {e}");
                    tray::tell("자동 실행 설정을 변경하지 못했습니다");
                }
            }
            Choice::Update => {
                if matches!(controller.view.read(|s| s.update), Status::Ready { .. }) {
                    super::open_url(RELEASES.to_owned());
                } else {
                    thread::spawn(move || {
                        controller.look_for_update();
                        tray::tell(&update_news(controller.view.read(|s| s.update)));
                    });
                }
            }
            Choice::Quit => return false,
        }
        true
    };
    if let Err(e) = tray::serve("Verbatim", rows, chose) {
        error!("Verbatim", "the tray icon cannot be shown: {e}");
    }
    // 말하고 있었으면 지금까지 한 말을 기록에 남기고 끝낸다.
    controller.stop_typing();
    let end = Instant::now() + LAST_WORDS;
    while controller.busy() && Instant::now() < end {
        thread::sleep(Duration::from_millis(20));
    }
    controller.set_keyboard(None);
    _ = to.send(Told::Quit);
    _ = desk.join();
}

/// 업데이트를 확인하는 줄. 새 버전을 찾았으면 받는 페이지를 연다.
fn update_row(status: Status) -> Item<Choice> {
    let text = match status {
        Status::Asking => say::settings::checking_update().to_owned(),
        Status::Ready { version, .. } => say::desk::get_update(&version.to_string()),
        _ => say::settings::check_update().to_owned(),
    };
    Item::Row(Row { enabled: !status.busy(), ..Row::new(&text, Choice::Update) })
}

/// 확인한 결과. 메뉴는 고르면 닫히므로 아이콘 옆에 알린다.
fn update_news(status: Status) -> String {
    match status {
        Status::Ready { version, .. } => say::app::update_needs_you(&version.to_string()),
        Status::Failed(_) => say::settings::update_not_checked().to_owned(),
        _ => say::settings::latest_version().to_owned(),
    }
}

/// 트레이 메뉴에서 고른 것.
enum Choice {
    /// 단축키를 알려 주기만 하는 줄. 메뉴를 누르면 쓰던 칸을 떠나므로 여기에서 시작하지 않는다.
    None,
    /// 단축키를 고르는 창을 연다.
    Shortcut,
    Copy,
    /// 새 버전이 있는지 확인하거나, 받는 페이지를 연다.
    Update,
    /// 음성 모델을 받는다.
    Get(Model),
    /// 받던 것을 멈춘다. 다시 받으면 이어서 받는다.
    Stop(Model),
    /// 받아 둔 음성 모델로 받아쓴다.
    Model(Model),
    Finish,
    /// 전사 모델을 실행할 장치를 고른다.
    Device(String),
    Sounds,
    Ghost,
    /// 간투어를 빼고, 언어 모델이 있으면 말이 끝난 뒤 글 전체를 정리할지 바꾼다.
    Clean,
    /// 로그인할 때 켤지 바꾼다.
    Startup,
    Quit,
}

/// 바꿀 음성 모델을 정하는 데 쓰는 것. 마지막에 고른 것이 이긴다.
#[derive(Default)]
struct Models {
    /// 메뉴에서 마지막에 고른 모델. 받아 두었으면 바로, 아니면 다 받은 때 그것으로 바꾼다.
    wanted: Option<Model>,
    /// 마지막으로 열린 음성 모델. 다른 모델을 열지 못하면 여기로 돌아간다. 그대로 두면 앱을 다시 켜도 받아쓰지 못한다.
    worked: Option<Model>,
}

#[derive(Debug, PartialEq)]
enum Turn {
    To(Model),
    Back(Model),
}

impl Models {
    fn follow(&mut self, state: &State) -> Option<Turn> {
        let has = |model: &mut Model| state.model(*model).file.installed;
        let failed = matches!(state.engine, Engine::Failed(_));
        if let Engine::Ready(ready) = &state.engine {
            self.worked = Some(ready.model);
        }
        if let Some(model) = self.wanted.take_if(has) {
            // 바꾼 직후에는 앞의 모델이 실패한 상태가 남아 있다. 새 모델이 실패한 것으로 보지 않게 돌아갈 곳을 잊는다.
            self.worked.take_if(|_| failed);
            return Some(Turn::To(model));
        }
        self.worked.take_if(|model| failed && *model != state.settings.model && has(model)).map(Turn::Back)
    }
}

/// 음성 모델을 고르거나 받는 줄. 받지 않은 것은 GPU에서도 실행할 수 있는 모델만 보인다.
fn model_rows(state: &State) -> Vec<Row<Choice>> {
    let shown = catalog::ALL.into_iter().filter(|&model| model.fits_gpu() || state.model(model).file.installed);
    shown.map(|model| model_row(state, model, state.settings.model)).collect()
}

/// 말이 끝난 뒤 정리하는 언어 모델을 고르거나 받는 줄. 받지 않은 것은 처음 값인 모델만 보인다.
///
/// `readying`이면 처음 쓰기 전의 준비를 하고 있다. 그동안 한 말은 정리하지 않는다.
fn writer_rows(state: &State, readying: bool) -> Vec<Row<Choice>> {
    let offered = |model: &Model| *model == catalog::DEFAULT_WRITER || state.model(*model).file.installed;
    let shown = catalog::WRITERS.into_iter().filter(offered);
    let row = |model| {
        let row = model_row(state, model, state.settings.writer);
        let text =
            if row.checked && readying { format!("{}\t{}", row.text, say::desk::getting_ready()) } else { row.text };
        Row { text, ..row }
    };
    shown.map(row).collect()
}

/// 받아 둔 모델이면 고르는 줄, 아니면 받거나 멈추는 줄.
fn model_row(state: &State, model: Model, chosen: Model) -> Row<Choice> {
    let (file, name) = (state.model(model).file, model.label());
    match file.transfer {
        Some(transfer) => Row::new(
            &format!("{name}\t{}", say::desk::click_to_stop(&transfer.percent().to_string())),
            Choice::Stop(model),
        ),
        None if file.installed => Row { checked: model == chosen, ..Row::new(name, Choice::Model(model)) },
        None => Row::new(
            &format!("{name}\t{}", say::desk::click_to_download(&fmt::bytes(model.size_bytes))),
            Choice::Get(model),
        ),
    }
}

/// 실행 장치를 고르는 줄. 고른 줄의 옆에는, 그것과 다른 장치로 실행하고 있으면 그 이름을 적는다.
fn device_rows(devices: &Devices) -> Vec<Row<Choice>> {
    let known =
        [("auto", say::desk::any_device()), ("cpu", "CPU")].map(|(key, name)| (key.to_owned(), name.to_owned()));
    let mut all: Vec<(String, String)> = known.into_iter().collect();
    all.extend(devices.gpus.iter().map(|gpu| (gpu.id.clone(), gpu.name.clone())));
    if all.iter().all(|(key, _)| *key != devices.chosen) {
        // 외장 GPU를 뽑았을 수 있다. 다시 꽂으면 쓰도록 고른 값은 그대로 둔다.
        all.push((devices.chosen.clone(), say::desk::lost_gpu().to_owned()));
    }
    let rows = all.into_iter().map(|(key, name)| {
        let checked = key == devices.chosen;
        let other = devices.running.as_ref().filter(|running| checked && **running != name);
        let text = other.map_or_else(|| name.clone(), |running| format!("{name}\t{running}"));
        Row { text, enabled: true, checked, choice: Choice::Device(key) }
    });
    rows.collect()
}

/// Windows에서만 쓰는 설정.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Taste {
    /// 듣기 시작하고 끝낼 때 소리를 낼지 여부.
    sounds: bool,
    /// 굳지 않은 글을 커서 뒤에 겹쳐 그릴지 여부. 아니면 작은 창에 보인다.
    ghost: bool,
    #[serde(skip)]
    path: PathBuf,
}

impl Default for Taste {
    fn default() -> Self {
        Self { sounds: true, ghost: true, path: PathBuf::new() }
    }
}

impl Taste {
    /// 읽지 못하면 처음 값으로 한다.
    fn open(path: PathBuf) -> Self {
        let read = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self { path, ..read.unwrap_or_default() }
    }

    fn save(&self) {
        let text = serde_json::to_vec(self).expect("the settings are plain values");
        if let Err(e) = fs::write(&self.path, text) {
            error!("Verbatim", "the settings cannot be saved: {e}");
        }
    }

    fn play(&self, tone: Tone) {
        if self.sounds {
            tone::play(tone);
        }
    }
}

/// 음성 모델이 하나도 없으면 받는 줄이나 받고 있는 정도. 있으면 메뉴에 보이지 않는다.
fn get_model(controller: &Controller) -> Option<Row<Choice>> {
    let file = controller.view.read(|s| {
        let none = catalog::ALL.into_iter().all(|model| !s.model(model).file.installed);
        none.then(|| s.model(catalog::DEFAULT).file)
    })?;
    let (text, enabled) = match file.transfer {
        Some(transfer) => (format!("{}\t{}%", say::desk::downloading_model(), transfer.percent()), false),
        None => (format!("{}\t{}", say::desk::download_model(), fmt::bytes(catalog::DEFAULT.size_bytes)), true),
    };
    Some(Row { text, enabled, checked: false, choice: Choice::Get(catalog::DEFAULT) })
}

/// 고른 모델이 없으면 받아 둔 모델 가운데 하나를 고른다.
fn choose_installed(controller: &'static Controller) {
    let installed = controller.view.read(|s| {
        let has = |model: Model| s.model(model).file.installed;
        if has(s.settings.model) { None } else { catalog::ALL.into_iter().find(|&model| has(model)) }
    });
    if let Some(model) = installed {
        controller.change([Change::Model(model)]);
    }
}

enum Told {
    /// 메뉴에서 고른 음성 모델. 아직 받지 않은 것일 수 있다.
    Want(Model),
    Pressed(Press),
    /// 단축키를 고르는 창을 연다.
    Open,
    Closed,
    /// 창에서 키를 고르기 시작했다.
    Pick,
    /// 고른 키. 그만두었으면 `None`이다.
    Picked(Option<Keys>),
    Seen(Seen),
    Event(Event),
    Answer(u64, Answer),
    Quit,
}

/// 단축키를 고르는 창이 부탁하는 것을 넘긴다.
struct Asks(Sender<Told>);

impl Host for Asks {
    fn ask(&self, command: Command) {
        _ = match command {
            Command::PickShortcut => self.0.send(Told::Pick),
            Command::PickedShortcut(keys) => self.0.send(Told::Picked(keys)),
            command => return controller().act(command),
        };
    }

    fn copy(&self, text: String) {
        if let Err(e) = clip::copy(&text) {
            error!("Verbatim", "the text cannot be copied: {e}");
        }
    }

    fn closed(&self) {
        _ = self.0.send(Told::Closed);
    }
}

/// 한 번 말하는 것.
struct Talk {
    /// 말하기 전부터 커서 앞에 있던 글.
    before: String,
    /// 칸 위에 겹쳐 그린 글.
    ghost: Option<Line>,
    /// 겹쳐 그리지 못한 까닭.
    unseen: Option<&'static str>,
    /// 말하기 시작한 칸.
    aim: Aim,
    /// 다 받아쓴 뒤 마지막 글을 적으려고 다시 해 본 수.
    tries: u8,
    page: Page,
    typist: Typist,
    /// 듣기 시작한 것을 보았는지 여부. 시작하기 전에 보낸 상태가 늦게 올 수 있다.
    heard: bool,
    /// 마지막으로 말소리를 들은 때.
    voiced: Instant,
    /// 마이크를 끈 때.
    closed: Option<Instant>,
    /// 시작할 때의 창에 줄바꿈을 넣는 방법.
    line_break: Break,
    /// 언어 모델에 맡긴 물음.
    question: Option<u64>,
    /// 관리자 권한으로 연 앱처럼 글쇠를 받지 않는 앱인지 여부.
    refused: bool,
}

/// 정리한 글을 정리하기 전의 글로 되돌리는 데 쓰는 것.
struct Undo {
    aim: Aim,
    /// 칸에 적은 글을 안다.
    typist: Typist,
    line_break: Break,
    /// 정리하기 전의 글.
    said: String,
}

struct Desk {
    /// 키를 고르는 동안에는 없다.
    watch: Option<Watch>,
    /// 지켜보는 단축키와 듣는 방법.
    keys: (Keys, Way),
    picking: bool,
    window: Option<Window>,
    reader: Reader,
    tell: Sender<Told>,
    started: Instant,
    talk: Option<Talk>,
    /// 마지막으로 [`Desk::follow`]를 끝낸 때.
    looked: Instant,
    /// 마지막에 말한 글.
    last: Arc<Mutex<String>>,
    sample: Option<Sample>,
    taste: Arc<Mutex<Taste>>,
    pane: Pane,
    ghost: Ghost,
    /// 겹쳐 그릴 글의 폭을 재는 것. 없으면 언제나 작은 창에 보인다.
    fonts: Option<Fonts>,
    /// 칸에 적지 못해 작은 창에 남긴 글.
    left: String,
    /// 방금 정리한 글. 되돌리는 버튼이 보이는 동안만 있다.
    undo: Option<Undo>,
    /// 작은 창의 알림이나 되돌리는 버튼을 치울 때.
    until: Option<Instant>,
    models: Models,
    /// 그래픽 메모리를 내놓을 때.
    yields: Option<Instant>,
}

impl Desk {
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn serve(&mut self, told: &Receiver<Told>) {
        self.follow_keys();
        loop {
            let until = self.until.map(|until| until.saturating_duration_since(Instant::now()).as_millis() as u64);
            let yields = self.yields.filter(|_| self.talk.is_none());
            let yields = yields.map(|at| at.saturating_duration_since(Instant::now()).as_millis() as u64);
            let told = match self.next_look().into_iter().chain(until).chain(yields).min() {
                Some(wait) => told.recv_timeout(Duration::from_millis(wait)),
                None => told.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match told {
                Ok(Told::Seen(seen)) => self.see(seen),
                Ok(Told::Pressed(press)) => self.press(press),
                Ok(Told::Open) => self.open_window(),
                Ok(Told::Closed) => {
                    self.window = None;
                    self.picked(None);
                }
                Ok(Told::Pick) => {
                    self.close();
                    (self.picking, self.watch) = (true, None);
                }
                Ok(Told::Picked(keys)) => self.picked(keys),
                Ok(Told::Want(model)) => {
                    self.models.wanted = Some(model);
                    self.follow_models(&controller().view.read(State::clone));
                }
                Ok(Told::Event(event)) => self.hear(event),
                Ok(Told::Answer(number, answer)) => {
                    if let Some(talk) = &mut self.talk {
                        talk.page.answer(number, answer);
                        self.follow(false);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if self.until.take_if(|until| *until <= Instant::now()).is_some() && self.talk.is_none() {
                        self.undo = None;
                        self.pane.show(Show::Nothing);
                    }
                    if self.talk.is_none() && self.yields.take_if(|at| *at <= Instant::now()).is_some() {
                        controller().yield_gpu();
                    }
                }
                Ok(Told::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            }
            // 듣는 동안에는 소리의 크기가 1초에 여러 번 와서 기다리는 시간이 끝나지 않는다. 무엇을 받았든 본다.
            if self.talk.as_ref().is_some_and(|talk| talk.voiced.elapsed() > QUIET) {
                self.close();
            }
            if self.talk.is_some() {
                self.yields = Some(Instant::now() + YIELD_AFTER);
            }
            if self.next_look() == Some(0) {
                self.follow(false);
            }
        }
    }

    /// 말하는 동안 [`Self::follow`]를 다시 부를 때까지 남은 시간(ms).
    fn next_look(&self) -> Option<u64> {
        let talk = self.talk.as_ref()?;
        // 듣는 동안에는 겹쳐 그릴 수 있게 되었는지, 끝난 뒤에는 너무 오래 걸리는지 본다. 겹쳐 그린 동안에는 칸을 넘기거나 창을
        // 옮기지 않았는지 자주 본다.
        let every = match (talk.ghost.is_some(), talk.closed.is_some()) {
            _ if talk.tries > 0 => RETRY,
            (true, _) => FOLLOW,
            (_, false) => RETRY,
            _ => 1000,
        };
        let look = every.saturating_sub(self.looked.elapsed().as_millis() as u64);
        let page = talk.page.next().map(|at| at.saturating_sub(self.now()));
        Some(page.map_or(look, |page| page.min(look)))
    }

    fn see(&mut self, seen: Seen) {
        match seen {
            Seen::Act(Act::Start) => self.start(),
            // 정리하는 동안에는 듣는 것이 끝났어도 끝내기로 온다. 누르고 있는 동안 듣는 방법에서는 뗀 것이므로 시작하지 않는다.
            Seen::Act(Act::Finish)
                if self.keys.1 == Way::Press && self.talk.as_ref().is_some_and(|talk| talk.closed.is_some()) =>
            {
                self.start()
            }
            Seen::Act(Act::Finish) => self.close(),
            Seen::Act(Act::Discard) => self.discard(),
            Seen::Act(Act::Again) => {
                let last = self.last.lock().unwrap().clone();
                // 단축키를 아직 누르고 있다. 떼기를 기다리는 동안 칸이 바뀔 수 있으므로 비밀번호 칸인지는 그 뒤에 본다.
                if !last.is_empty() && input::hands_off(LET_GO) && !self.reader.is_password() {
                    _ = input::write(&last, Break::of_front());
                }
            }
            Seen::Touched => {
                if let Some(talk) = &mut self.talk {
                    talk.typist.stop();
                    talk.ghost = None;
                    self.ghost.show(None);
                }
            }
        }
    }

    fn start(&mut self) {
        // 듣기 시작하는 동안 다시 누르면 끝내려고 누른 것도 시작으로 온다. 앞에 말한 것을 받아쓰고 있으면 끝날 때까지 새로 듣지 않는다.
        if self.talk.is_some() && !self.leave_tidying() {
            return self.close();
        }
        let Some(watch) = &self.watch else { return };
        let aim = Aim::take(watch.touched());
        if self.reader.is_password() {
            return self.stay_quiet();
        }
        let controller = controller();
        let drops_stop = controller.view.settings().drop_stop;
        let marks = if drops_stop { Marks::ENDS } else { Marks::default() };
        let line_break = Break::of_front();
        let field = Field { lines: line_break == Break::ShiftEnter, drops_stop, marks, ..Field::default() };
        controller.type_into(field);
        // 칸을 읽는 데 시간이 걸릴 수 있으므로 마이크부터 켠다. 그사이에 온 결과는 차례를 기다린다.
        let sample = self.sample.map(|sample| Playback::new(samples::pcm(sample), true));
        // 이메일을 적는 칸인지, 배우지 말라고 한 칸인지 알 수 없고 배운 낱말을 제안할 자판도 없으므로 낱말을 세지 않는다.
        let Some(first) = controller.listen_for_keyboard(true, false, sample) else {
            info!("Verbatim", "the dictation did not start");
            return self.stay_quiet();
        };
        self.listen(true);
        self.until = None;
        self.left.clear();
        self.undo = None;
        self.pane.show(Show::Listening(String::new()));
        tray::listen(true);
        self.taste.lock().unwrap().play(Tone::Start);
        let before = self.reader.context(CONTEXT);
        // 읽을 수 없는 칸에서는 이미 적은 글을 바꾸지 못한다. 정리하면 앞의 글이 달라져 뒤의 글도 이어 적지 못하므로 정리하지 않는다.
        let tidies = before.is_some() && controller.can_tidy();
        let before = before.unwrap_or_default();
        if tidies {
            // 말하는 동안 열어 두어야 끝난 뒤 바로 정리한다.
            controller.prepare_tidier();
        }
        let page = Page::new(&before, field, first, tidies);
        self.talk = Some(Talk {
            before,
            ghost: None,
            unseen: Some(""),
            aim,
            tries: 0,
            page,
            line_break,
            typist: Typist::default(),
            heard: false,
            voiced: Instant::now(),
            closed: None,
            question: None,
            refused: false,
        });
    }

    /// 듣는 동안에만 사용자가 손댄 것과 Esc를 본다.
    fn listen(&self, on: bool) {
        if let Some(watch) = &self.watch {
            watch.listen(on);
        }
    }

    /// 고른 단축키를 지켜본다. 고르는 동안에는 지켜보지 않는다. 등록한 키를 누르면 창에 오지 않는다.
    fn follow_keys(&mut self) {
        let wanted = controller().view.read(State::shortcut);
        if self.picking || (self.watch.is_some() && wanted == self.keys) {
            return;
        }
        self.watch = None;
        // 글쇠를 받는 스레드는 알리기만 한다. 늦으면 모든 앱의 입력이 늦어진다.
        let to = self.tell.clone();
        match Watch::start(wanted.0, wanted.1, move |seen| _ = to.send(Told::Seen(seen))) {
            Ok(watch) => (self.watch, self.keys) = (Some(watch), wanted),
            // 고른 키를 다른 앱이 먼저 등록했다. 단축키가 없으면 앱을 쓸 수 없으므로 쓰던 키로 돌아간다.
            Err(_) if wanted.0 != self.keys.0 => {
                tray::tell(&say::desk::other_keys(&wanted.0.name(), &self.keys.0.name()));
                controller().change([Change::Shortcut(self.keys.0)]);
            }
            Err(e) => error!("Verbatim", "the keys cannot be watched: {e}"),
        }
    }

    /// 창에서 키를 골랐거나 그만두었다.
    fn picked(&mut self, keys: Option<Keys>) {
        if let Some(keys) = keys {
            if keys == Keys::CtrlWin {
                // Win만 눌렀다 떼면 시작 메뉴가 열린다.
                _ = input::cover();
            }
            // 누르고 있는 키를 지켜보기 시작하면 떼는 것을 단축키로 안다.
            input::let_go(keys.code(), LET_GO);
            if keys.toggles() {
                // 고르면서 바뀐 켜짐을 되돌린다. 단축키로 쓰는 동안에는 켜고 끌 수 없다.
                _ = input::tap(keys.code());
            }
            controller().change([Change::Shortcut(keys)]);
        }
        self.picking = false;
        self.follow_keys();
    }

    /// 단축키를 고르는 창을 열거나 앞으로 가져온다.
    fn open_window(&mut self) {
        let window = self.window.get_or_insert_with(|| {
            let window = Window::open("Verbatim", PageName::Shortcut, Asks(self.tell.clone()));
            window.send(Event::State(Box::new(controller().view.read(State::clone))));
            window
        });
        window.show();
    }

    /// 듣지 않는다. 정리를 그만두고 온 것이면 작은 창에 정리하는 중이라고 남아 있다.
    fn stay_quiet(&self) {
        self.listen(false);
        self.pane.show(Show::Nothing);
    }

    /// 정리만 남았으면 그만두고 true. 말한 글은 이미 칸에 모두 적었다. 정리가 끝나기를 기다리게 하면 그동안 이어 말하지 못한다.
    fn leave_tidying(&mut self) -> bool {
        let Some(talk) = &self.talk else { return false };
        let (settled, open) = talk.page.text();
        let whole = format!("{settled}{open}");
        let rested = talk.closed.is_some_and(|closed| closed.elapsed() > TWICE);
        // 적지 못한 글이 있으면 정리가 끝난 뒤 작은 창에 남겨야 한다.
        if !rested || !talk.page.is_quiet() || talk.typist.typed() != whole {
            return false;
        }
        self.talk.take().iter_mut().for_each(stop_asking);
        *self.last.lock().unwrap() = whole.trim().to_owned();
        self.ghost.show(None);
        // 새로 말하는 동안 손댄 것만 본다.
        if let Some(watch) = &self.watch {
            watch.touched().store(false, Ordering::SeqCst);
        }
        info!("Verbatim", "the tidying was left for the next dictation");
        true
    }

    /// 다 말했다. 전사와 정리는 남아 있다.
    fn close(&mut self) {
        if self.talk.as_ref().is_some_and(|talk| talk.closed.is_none()) {
            controller().stop_typing();
        }
    }

    /// 글을 버리고, 칸에 적은 것도 지운다.
    fn discard(&mut self) {
        let Some(mut talk) = self.talk.take() else { return };
        self.listen(false);
        tray::listen(false);
        self.taste.lock().unwrap().play(Tone::End);
        stop_asking(&mut talk);
        controller().discard(Source::Keyboard);
        self.pane.show(Show::Nothing);
        self.ghost.show(None);
        self.write(&mut talk, |typist, field| typist.settle("", field));
    }

    fn follow_models(&mut self, state: &State) {
        match self.models.follow(state) {
            Some(Turn::To(model)) => controller().change([Change::Model(model)]),
            Some(Turn::Back(model)) => {
                tray::tell(say::desk::model_went_back());
                controller().change([Change::Model(model)]);
            }
            None => {}
        }
    }

    fn hear(&mut self, event: Event) {
        match &event {
            Event::State(state) => {
                if matches!(state.engine, Engine::Loading { .. }) {
                    // 새로 올린 것도 말하지 않으면 내놓는다.
                    self.yields = Some(Instant::now() + YIELD_AFTER);
                }
                self.follow_models(state);
                self.follow_keys();
                if let Some(window) = &self.window {
                    window.send(event.clone());
                }
            }
            Event::Level(level) => {
                if self.talk.is_some() {
                    self.pane.hear(*level);
                }
                if !level.voice {
                    return;
                }
            }
            // 말하는 동안에는 작은 창의 버튼을 가리지 않게 작업 표시줄에서 알린다.
            Event::Notice(text) if self.talk.is_some() => return tray::tell(text),
            Event::Notice(text) => return self.notify(text),
            _ => {}
        }
        let now = self.now();
        let Some(talk) = &mut self.talk else { return };
        let recognized = match event {
            Event::Segment(segment) => {
                talk.page.hear(&segment, now);
                true
            }
            Event::Level(_) => {
                talk.voiced = Instant::now();
                return;
            }
            Event::Dropped(id) => {
                talk.page.drop(id, now);
                false
            }
            // 마이크가 빠졌거나 오래 말이 없어 스스로 멈췄을 수도 있다.
            Event::State(state) if state.recording || state.held => {
                talk.heard = true;
                return;
            }
            Event::State(_) if talk.heard && talk.closed.is_none() => {
                talk.page.close();
                talk.closed = Some(Instant::now());
                self.pane.show(Show::Busy);
                tray::listen(false);
                self.taste.lock().unwrap().play(Tone::End);
                false
            }
            _ => return,
        };
        self.follow(recognized);
    }

    /// 글을 정리하고 칸에 옮긴다. `recognized`면 전사한 결과가 새로 나온 것이다.
    fn follow(&mut self, recognized: bool) {
        let now = self.now();
        let Some(mut talk) = self.talk.take() else { return };
        for ask in talk.page.tidy(now) {
            stop_asking(&mut talk);
            if let Ask::Tidy { number, text, language } = ask {
                let (asked, to) = (text.clone(), self.tell.clone());
                let lines = talk.line_break == Break::ShiftEnter;
                talk.question = controller().ask_tidier(&text, language.as_deref(), move |answer| {
                    let answer = answer.map_or(Answer::Missing, |answer| Answer::check(&asked, &answer, lines));
                    _ = to.send(Told::Answer(number, answer));
                });
                if talk.question.is_none() {
                    _ = self.tell.send(Told::Answer(number, Answer::Missing));
                }
            }
        }
        let (settled, open) = talk.page.text();
        let whole = format!("{settled}{open}");
        if talk.page.is_quiet() {
            self.write(&mut talk, |typist, field| typist.settle(&whole, field));
        } else if recognized {
            let (settled, open) = (settled.to_owned(), open.to_owned());
            self.write(&mut talk, |typist, field| typist.hear(&settled, &open, field));
        }
        self.haunt(&mut talk, &whole);
        if talk.closed.is_none() {
            let rest = if talk.ghost.is_some() { "" } else { talk.typist.rest(&whole) };
            self.pane.show(Show::Listening(rest.to_owned()));
        }
        let late = talk.closed.is_some_and(|closed| closed.elapsed() > LONGEST_WAIT);
        // 적어야 할 글과 적은 글이 다르면 앱이 답할 때까지 몇 번 더 해 본다.
        let owes = !talk.typist.is_stopped() && !talk.refused && talk.typist.typed() != whole;
        if talk.page.is_done() && owes && talk.tries < TRIES && !late {
            talk.tries += 1;
            self.talk = Some(talk);
        } else if talk.page.is_done() || late {
            stop_asking(&mut talk);
            if !whole.trim().is_empty() {
                *self.last.lock().unwrap() = whole.trim().to_owned();
            }
            let typed = !talk.typist.is_stopped() && !talk.refused;
            self.finish(talk, &whole);
            self.listen(false);
            info!("Verbatim", "dictated: typed={typed} late={late}");
        } else {
            self.talk = Some(talk);
        }
        self.looked = Instant::now();
    }

    /// 굳지 않은 글을 커서 뒤에 겹쳐 그린다. 맞게 그릴 수 없으면 지운다.
    fn haunt(&mut self, talk: &mut Talk, whole: &str) {
        let line = if talk.aim.holds() { self.line(talk, whole) } else { Err("another box") };
        // 어느 앱에서 왜 겹쳐 그리지 못하는지 알 수 있게 까닭만 적는다. 글은 적지 않는다.
        let why = line.as_ref().err().copied();
        if why != talk.unseen {
            info!("Verbatim", "text over the box: {}", why.unwrap_or("shown"));
            talk.unseen = why;
        }
        let line = line.ok();
        if line != talk.ghost {
            self.ghost.show(line.clone());
            talk.ghost = line;
        }
    }

    /// 지금까지 적은 글의 끝자리. 방금 적은 글이 칸에 나타나기 전이면 찾지 못하므로, 겹쳐 그리고 있었으면 깜박이지 않게 잠깐 기다린다.
    fn find(&self, talk: &Talk) -> Option<Place> {
        let typed = format!("{}{}", talk.before, talk.typist.typed());
        let looks = if talk.ghost.is_some() { LOOKS } else { 1 };
        for look in 0..looks {
            if look > 0 {
                thread::sleep(Duration::from_millis(15));
            }
            // 답이 늦은 앱을 기다리는 동안 다른 창으로 옮겼을 수 있다.
            if !talk.aim.holds() {
                return None;
            }
            if let Some(place) = self.reader.place(&typed) {
                return Some(place);
            }
        }
        None
    }

    fn line(&mut self, talk: &Talk, whole: &str) -> Result<Line, &'static str> {
        let tail = talk.typist.tail(whole).ok_or("the text does not go on")?;
        if tail.trim().is_empty() {
            // 마지막 글이 칸에 나타난 뒤에 지워야 비어 보이지 않는다.
            if talk.ghost.is_some() {
                self.find(talk);
            }
            return Err("nothing to show");
        }
        if !self.taste.lock().unwrap().ghost {
            return Err("turned off");
        }
        let place = self.find(talk);
        let fonts = self.fonts.as_mut().filter(|_| self.ghost.works()).ok_or("no window")?;
        let place = place.ok_or("no place")?;
        let density = float::density_at(place.left as i32, place.top as i32);
        let (family, size) = place.told(density).ok_or("no font name")?;
        let weight = place.font.weight.unwrap_or(400);
        let mut font = FieldFont { family: family.to_owned(), size, weight, italic: place.font.italic };
        let sample = fonts.extent(&Letters::from(place.sample.as_str()), &font).map_err(|_| "no font")?;
        font.size = place.fit(size, sample.width, sample.height).ok_or("another font")?;
        // 두 번 띄어 보이지 않게, 이미 있는 빈칸 뒤에서는 이어지는 글의 빈칸을 뺀다.
        let tail = if place.gap.is_empty() { tail } else { tail.trim_start() };
        let text = format!("{}{}", place.gap, tail.replace('\n', " "));
        let extent = fonts.extent(&Letters::from(text.as_str()), &font).map_err(|_| "no font")?;
        let [red, green, blue] = place.ink.unwrap_or([0x80; 3]);
        let ink = Color(u32::from_be_bytes([0xff, red, green, blue]));
        if !place.holds(extent.width) {
            return Err(if place.last { "no room" } else { "text after the caret" });
        }
        Ok(Line {
            text,
            left: place.edge,
            baseline: place.baseline(extent.height, extent.baseline),
            top: place.top,
            bottom: place.bottom,
            font,
            color: ink.fade(PALE),
        })
    }

    /// 다 적었으면 작은 창을 치우고, 적지 못한 글이 있으면 남긴다.
    fn finish(&mut self, talk: Talk, whole: &str) {
        self.ghost.show(None);
        // 말한 글은 모두 적었는데, 정리한 글로 바꾸기 전에 사용자가 손댔다.
        let arranged = talk.page.untidied().is_some_and(|said| talk.typist.typed() == said);
        let why = match (talk.refused, talk.typist.is_stopped()) {
            (true, _) => say::desk::app_refuses(),
            (_, true) if arranged => say::desk::not_cleaned_up(),
            (_, true) => say::desk::cursor_moved(),
            _ if talk.typist.typed() != whole => say::desk::app_silent(),
            _ => "",
        };
        let text = if talk.refused { whole.trim() } else { talk.typist.rest(whole).trim() };
        if why.is_empty()
            && let Some(said) = talk.page.untidied()
        {
            let Talk { aim, typist, line_break, .. } = talk;
            self.undo = Some(Undo { aim, typist, line_break, said });
            self.until = Some(Instant::now() + UNDO);
            return self.pane.show(Show::Undo);
        }
        if why.is_empty() || text.is_empty() {
            return self.pane.show(Show::Nothing);
        }
        self.leave(why, text, !arranged);
    }

    /// 글을 작은 창에 남긴다. 다음에 말할 때까지 둔다.
    fn leave(&mut self, why: &str, text: &str, puts: bool) {
        (self.undo, self.until) = (None, None);
        text.clone_into(&mut self.left);
        self.pane.show(Show::Left { why: why.into(), text: text.into(), puts });
    }

    /// 정리하기 전의 글로 되돌린다. 그사이 글을 쳤거나 창을 바꿨으면 칸은 그대로 두고, 그 글을 복사할 수 있게 남긴다.
    fn undo(&mut self) {
        let Some(Undo { aim, mut typist, line_break, said }) = self.undo.take() else { return };
        self.until = None;
        // 읽을 수 없으면 글을 골라 두었거나 다른 칸이다. 적으면 그 글이 지워질 수 있다.
        let before = self.reader.before(typist.typed()).filter(|_| aim.holds());
        let done = before.is_some_and(|before| {
            let step = typist.settle(&said, typist::Field::Before(&before));
            matches!(step, Step::Write { .. }) && self.reader.apply(&step, line_break, &aim).is_ok()
        });
        if !done {
            return self.leave(say::desk::undo_missed(), said.trim(), false);
        }
        said.trim().clone_into(&mut self.last.lock().unwrap());
        self.pane.show(Show::Nothing);
    }

    /// 잠깐 알린다.
    fn notify(&mut self, text: &str) {
        self.until = Some(Instant::now() + NOTICE);
        self.pane.show(Show::Told(text.into()));
    }

    /// 작은 창의 버튼을 눌렀다. 남긴 글은 한 번만 쓴다. 적는 동안 한 번 더 누른 것도 차례를 기다렸다가 온다.
    fn press(&mut self, press: Press) {
        match press {
            Press::Discard => return self.discard(),
            Press::Finish => return self.close(),
            Press::Undo => return self.undo(),
            Press::Put | Press::Copy | Press::Close => {}
        }
        let left = mem::take(&mut self.left);
        if left.is_empty() {
            return;
        }
        match press {
            Press::Put => {
                // 손을 떼기를 기다리는 동안 칸이 바뀔 수 있으므로 비밀번호 칸인지는 그 뒤에 본다.
                if !input::hands_off(LET_GO)
                    || self.reader.is_password()
                    || input::write(&left, Break::of_front()).is_err()
                {
                    return self.notify(say::desk::cannot_type_here());
                }
            }
            Press::Copy => {
                if let Err(e) = clip::copy(&left) {
                    error!("Verbatim", "the text cannot be copied: {e}");
                }
            }
            _ => {}
        }
        self.pane.show(Show::Nothing);
    }

    fn write(&self, talk: &mut Talk, decide: impl FnOnce(&mut Typist, typist::Field) -> Step) {
        if talk.typist.is_stopped() || talk.refused {
            return;
        }
        // 창이 바뀌었다는 알림은 이 스레드의 차례를 기다린다. 그 전에 다른 창의 글을 읽거나 적지 않는다.
        if !talk.aim.holds() {
            return talk.typist.stop();
        }
        let before = self.reader.before(talk.typist.typed());
        let field = before.as_deref().map_or(typist::Field::Unreadable, typist::Field::Before);
        let step = decide(&mut talk.typist, field);
        match self.reader.apply(&step, talk.line_break, &talk.aim) {
            Ok(()) => talk.typist.wrote(&step),
            Err(Failed::Refused) => talk.refused = true,
            // 적은 글로 기억하지 않았으므로 다음에 다시 적는다.
            Err(Failed::Held) => {}
            // 읽은 뒤에 칸이 바뀌었다.
            Err(Failed::Gone | Failed::Moved | Failed::Password) => talk.typist.stop(),
        }
    }
}

fn stop_asking(talk: &mut Talk) {
    if let Some(question) = talk.question.take() {
        controller().stop_writer(question);
    }
}

/// 마이크. 켠 스레드에서 읽는다.
pub struct Microphone(mic::Microphone);

impl Microphone {
    pub fn open() -> Result<Self, String> {
        mic::Microphone::open(None).map(Self).map_err(|trouble| tell(&trouble))
    }
}

impl AudioSource for Microphone {
    fn next(&mut self, chunks: usize) -> Result<Option<Vec<f32>>, String> {
        self.0.next(chunks).map(Some).map_err(|trouble| tell(&trouble))
    }
}

fn tell(trouble: &mic::Trouble) -> String {
    match trouble {
        mic::Trouble::Missing => say::desk::no_microphone().into(),
        mic::Trouble::Forbidden => say::desk::microphone_forbidden().into(),
        mic::Trouble::Busy => say::desk::microphone_busy().into(),
        mic::Trouble::Stopped => say::desk::microphone_quiet().into(),
        mic::Trouble::Other(code) => say::desk::microphone_failed(&code.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::settings::Settings;
    use verbatim_engine::gpu::Gpu;

    use super::*;

    #[test]
    fn a_model_that_is_not_there_is_received_and_not_chosen() {
        let state = State::new(Settings::default());
        let rows = model_rows(&state);
        assert!(rows.len() >= 2 && rows.iter().all(|row| !row.checked && matches!(row.choice, Choice::Get(_))));
        assert!(rows.iter().any(|row| row.text.starts_with(catalog::DEFAULT.label())));
        let [writer] = &writer_rows(&state, true)[..] else { panic!("more than one language model is offered") };
        assert!(!writer.checked && matches!(writer.choice, Choice::Get(model) if model == catalog::DEFAULT_WRITER));
    }

    #[test]
    fn a_received_model_is_chosen_for_its_own_work() {
        let mut state = State::new(Settings::default());
        for model in [catalog::DEFAULT, catalog::DEFAULT_WRITER] {
            state.model_mut(model).file.installed = true;
        }
        let chosen = |rows: Vec<Row<Choice>>| rows.into_iter().find(|row| row.checked).map(|row| row.choice);
        assert!(matches!(chosen(model_rows(&state)), Some(Choice::Model(model)) if model == catalog::DEFAULT));
        assert!(
            matches!(chosen(writer_rows(&state, false)), Some(Choice::Model(model)) if model == catalog::DEFAULT_WRITER)
        );
        let told = |readying| writer_rows(&state, readying)[0].text.ends_with("\t준비 중");
        assert_eq!([told(true), told(false)], [true, false]);
    }

    #[test]
    fn a_model_that_cannot_be_opened_gives_way_to_the_last_one_that_was() {
        let (good, bad) =
            (catalog::DEFAULT, catalog::ALL.into_iter().find(|&model| model != catalog::DEFAULT).unwrap());
        let mut state = State::new(Settings::default());
        state.model_mut(good).file.installed = true;
        let failed = || Engine::Failed("까닭".to_owned());
        let mut models = Models { wanted: Some(bad), worked: Some(good) };
        assert_eq!(models.follow(&state), None, "it is not received yet");
        state.model_mut(bad).file.installed = true;
        assert_eq!(models.follow(&state), Some(Turn::To(bad)));
        (state.settings.model, state.engine) = (bad, failed());
        assert_eq!(models.follow(&state), Some(Turn::Back(good)));
        // 돌아간 모델도 열리지 않으면 되풀이하지 않는다.
        assert_eq!(models.follow(&state), None);
        state.settings.model = good;
        assert_eq!(models.follow(&state), None);

        // 쓰던 모델을 다시 열지 못한 상태에서 다른 모델을 골랐다. 남아 있는 실패를 새 모델의 것으로 보지 않는다.
        let mut models = Models { wanted: Some(bad), worked: Some(good) };
        assert_eq!(models.follow(&state), Some(Turn::To(bad)));
        state.settings.model = bad;
        assert_eq!(models.follow(&state), None);
    }

    #[test]
    fn the_running_device_is_shown_when_it_is_not_the_chosen_one() {
        let gpu = |id: &str, name: &str| {
            let (id, name, driver) = (id.to_owned(), name.to_owned(), "1".to_owned());
            Gpu { id, name, driver, integrated: true, memory: 1 << 30 }
        };
        let texts = |chosen: &str, running: Option<&str>| {
            let gpus = vec![gpu("a", "내장"), gpu("b", "외장")];
            let devices = Devices { chosen: chosen.to_owned(), gpus, running: running.map(str::to_owned) };
            let rows = device_rows(&devices);
            assert_eq!(rows.iter().filter(|row| row.checked).count(), 1);
            rows.into_iter().map(|row| row.text).collect::<Vec<_>>()
        };
        assert_eq!(texts("auto", Some("외장")), ["자동\t외장", "CPU", "내장", "외장"]);
        assert_eq!(texts("a", Some("CPU")), ["자동", "CPU", "내장\tCPU", "외장"]);
        assert_eq!(texts("cpu", Some("CPU")), ["자동", "CPU", "내장", "외장"]);
        // 뽑아 둔 GPU를 골랐다.
        assert_eq!(texts("c", None)[4], "선택한 GPU(연결 안 됨)");
    }
}
