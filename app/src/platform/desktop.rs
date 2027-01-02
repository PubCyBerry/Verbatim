//! PC에서 창 없이 제어부를 시험할 때 쓰는 대체 구현. 마이크와 배터리는 없다.
//!
//! intent extra 대신 명령줄 인자로 자동 시험을 실행한다. 모델은 저장소의 `models` 폴더에서 읽는다.
//!
//! ```text
//! cargo run -p verbatim-app -- autotest=ko-10s model=nano-q8_0
//! ```

use std::{
    env,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

pub use verbatim_core::download::get;
use verbatim_core::{
    appearance::Appearance,
    audio::{WavError, decode_wav, samples_to_ms},
    autotest::{Extra, Extras},
    ending::Reason,
    haptic::Haptic,
    keyboard::Setup,
    update::{Package, Release},
    work::Work,
};

#[cfg(windows)]
use verbatim_core::{autotest::Script, sample::Sample};

#[cfg(windows)]
use super::windows::Trial;

use super::{Battery, BatteryStatus, Dirs, Heard, Outgoing, Permission};
use crate::{
    audio::Playback,
    controller,
    driver::Exit,
    sound::{Ended, SoundError, SoundSource, Step},
};

/// 16 kHz 16-bit WAV만 읽는다.
pub fn open_sound(mut file: File) -> Result<Box<dyn SoundSource>, SoundError> {
    struct Wav {
        length_ms: u64,
        pcm: Vec<f32>,
    }
    impl SoundSource for Wav {
        fn length_ms(&self) -> Option<u64> {
            Some(self.length_ms)
        }

        fn read(&mut self, out: &mut Vec<f32>) -> Step {
            out.append(&mut self.pcm);
            Step::Done(Ended::Whole)
        }
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| SoundError::Io(e.to_string()))?;
    match decode_wav(&bytes) {
        Ok(pcm) if pcm.is_empty() => Err(SoundError::NoTrack),
        Ok(pcm) => Ok(Box::new(Wav { length_ms: samples_to_ms(pcm.len()), pcm })),
        Err(WavError::NotWav) => Err(SoundError::NotSound),
        Err(WavError::NoData | WavError::NoChannels) => Err(SoundError::NoTrack),
        Err(e) => Err(SoundError::NoDecoder(e.to_string())),
    }
}

pub fn dirs() -> Dirs {
    #[cfg(windows)]
    if !is_test() {
        return super::windows::dirs();
    }
    let root = PathBuf::from("target/app-data");
    let files = root.join("files");
    fs::create_dir_all(&files).expect("the target folder is writable");
    Dirs { files, external: root.clone(), models: "models".into(), native_libs: root }
}

pub fn is_metered() -> bool {
    false
}

pub fn storage_ready() -> bool {
    true
}

#[cfg(all(windows, not(test)))]
pub use verbatim_win::language::tags as language_tags;

/// 사용자의 언어 목록. 시험은 어느 PC에서나 한국어로 견준다.
#[cfg(any(not(windows), test))]
pub fn language_tags() -> Vec<String> {
    vec!["ko-KR".to_owned()]
}

pub fn cores() -> usize {
    thread::available_parallelism().map_or(1, usize::from)
}

/// 명령줄에 적은 자동 시험을 실행하고, 끝나면 돌아온다. 화면을 보는 것처럼 실행한다. 적은 것이 없으면 Windows에서는 앱을 켠다.
pub fn run() {
    #[cfg(windows)]
    if !is_test() {
        return super::windows::run(None);
    }
    // 마이크 대신 시험용 음성을 넣어 앱을 켠다: `type=ko-10s`. `opens=5`면 모델을 5초 늦게 열고, `tidy=찾을 글=>바꿀 글`이면 언어 모델 대신
    // 그렇게 답한다. `tidyMs`는 답하는 데 걸리는 시간이다. `window=1`이면 단축키를 고르는 창을 연다.
    #[cfg(windows)]
    {
        let given = extras(env::args().skip(1));
        let text = |key: &str| match given.get(key) {
            Some(Extra::Text(text)) => Some(text.as_str()),
            _ => None,
        };
        let number = |key: &str| match given.get(key) {
            Some(Extra::Int(number)) => Some(*number),
            _ => None,
        };
        if let Some(sample) = text("type").and_then(Sample::from_key) {
            let opens = Duration::from_secs(number("opens").and_then(|sec| u64::try_from(sec).ok()).unwrap_or(0));
            let tidy = text("tidy").map(|changes| Script::new(changes, number("tidyMs").unwrap_or(500)));
            return super::windows::run(Some(Trial { sample, opens, tidy, window: number("window").is_some() }));
        }
    }
    let controller = controller();
    controller.set_visible(true);
    // 음성 모델을 연 뒤에 시작해야 언어 모델이 어디에서 실행될지 정해져 있다.
    controller.settle_unless(|| false);
    controller.run_autotest(&extras(env::args().skip(1)));
    controller.autotests.wait_until_idle();
    // 받은 언어 모델을 작은 파일로 바꾸던 것을 마저 한다. 도중에 끝내면 다음에 처음부터 다시 바꾼다.
    while controller.is_readying() {
        thread::sleep(Duration::from_millis(100));
    }
}

/// 자동 시험으로 실행했는지 여부. 자료를 저장소의 `target` 폴더에 둔다.
#[cfg(windows)]
fn is_test() -> bool {
    cfg!(test) || env::args().len() > 1
}

/// `이름=값` 형식의 인자.
fn extras(arguments: impl Iterator<Item = String>) -> Extras {
    let value = |text: &str| match text.parse() {
        Ok(v) => Extra::Bool(v),
        Err(_) => match (text.parse(), text.parse()) {
            (Ok(v), _) => Extra::Int(v),
            (_, Ok(v)) => Extra::Float(v),
            _ => Extra::Text(text.to_owned()),
        },
    };
    arguments.filter_map(|a| a.split_once('=').map(|(key, text)| (key.to_owned(), value(text)))).collect()
}

pub fn last_exit(_pid: u32) -> Option<Exit> {
    None
}

pub fn keyboard_setup() -> Setup {
    Setup::Unsupported
}

pub fn set_up_keyboard() {}

pub fn open_autofill() {}

pub fn autofill_name() -> Option<String> {
    None
}

pub fn set_appearance(_appearance: Appearance) {}

pub fn play_on_keyboard(_playback: Playback) {}

pub fn wait_until_drawn() {}

pub fn keep_screen_on(_on: bool) {}

pub fn open_url(_url: String) {
    #[cfg(windows)]
    if let Err(e) = verbatim_win::page::open(&_url) {
        verbatim_engine::error!("Verbatim", "the page cannot be opened: {e}");
    }
}

// PC에서는 새 버전이 있는지만 확인하고, 받는 페이지를 연다.

pub fn inspect(_path: &Path) -> Result<Package, String> {
    Err("a PC does not install an APK".to_owned())
}

pub fn installed() -> Result<Package, String> {
    Err("a PC does not install an APK".to_owned())
}

pub fn copy_for_install(_path: &Path, _release: &Release) -> Result<i32, String> {
    Err("a PC does not install an APK".to_owned())
}

pub fn commit_install(_session: i32, _release: &Release, _by_user: bool) -> Result<(), String> {
    Err("a PC does not install an APK".to_owned())
}

pub fn abandon(_session: i32) {}

pub fn follow_locale() {}

pub fn schedule_updates(_on: bool) {}

pub fn may_install() -> bool {
    true
}

pub fn ask_to_install() {}

pub fn is_awake() -> bool {
    true
}

pub fn feel(_haptic: Haptic) {}

pub fn try_buzz(_level: u8) {}

pub fn set_work(_work: Work) {}

pub fn tell_received(_text: &str) {}

pub fn allowed(_permission: Permission) -> bool {
    true
}

pub fn ask_for(_permissions: Vec<Permission>) {}

pub fn step_aside() {}

pub fn on_denied(_permission: Permission, tell: impl FnOnce(bool) + Send + 'static) {
    tell(false);
}

pub fn open_app_settings() {}

pub fn skip_screenshots() {}

/// 소리는 내지 않고 시간만 흐르게 한다. 제어부를 시험할 때 쓴다.
pub struct Player {
    length_ms: u64,
    at_ms: u64,
    since: Option<Instant>,
}

impl Player {
    /// 16 kHz 16-bit WAV의 길이를 파일의 크기로 안다.
    pub fn open(path: &Path) -> Result<Self, String> {
        const HEADER: u64 = 44;
        const BYTES_PER_MS: u64 = 32;
        let bytes = fs::metadata(path).map_err(|e| e.to_string())?.len();
        let length = bytes.checked_sub(HEADER).ok_or("it is not a recording")?;
        Ok(Self { length_ms: length / BYTES_PER_MS, at_ms: 0, since: None })
    }

    pub fn length_ms(&self) -> Result<u64, String> {
        Ok(self.length_ms)
    }

    pub fn play(&mut self, at_ms: u64) -> Result<bool, String> {
        (self.at_ms, self.since) = (at_ms, Some(Instant::now()));
        Ok(true)
    }

    pub fn pause(&mut self) -> Result<u64, String> {
        let past = self.since.take().map_or(0, |since| since.elapsed().as_millis() as u64);
        self.at_ms = (self.at_ms + past).min(self.length_ms);
        Ok(self.at_ms)
    }

    pub fn now(&mut self) -> Result<Heard, String> {
        let past = self.since.map_or(0, |since| since.elapsed().as_millis() as u64);
        let at = self.at_ms + past;
        Ok(if at < self.length_ms { Heard::At(at) } else { Heard::Ended })
    }
}

pub fn pick_file() {}

pub fn nudge() {}

pub fn pause_work(_reason: Reason) {}

/// PC에는 가속도계가 없다.
pub struct Motion;

pub fn watch_motion(_tell: impl Fn(Instant, f32) + Send + 'static) -> Option<Motion> {
    None
}

pub fn send(_outgoing: Outgoing) {}

/// 다른 앱이 내준 파일. PC에는 파일 고르기가 없다.
#[cfg_attr(not(test), expect(dead_code, reason = "nothing picks a file on a PC"))]
pub struct Picked {
    pub file: File,
    pub name: Option<String>,
    pub bytes: Option<u64>,
}

impl Picked {
    pub fn is_whole(&self) -> bool {
        true
    }
}

/// PC에서는 파일만 읽으므로 기다릴 것이 없다.
pub fn wait_readable(_file: &File, _most: Duration) -> bool {
    true
}

pub fn free_bytes(_path: &Path) -> u64 {
    u64::MAX
}

/// 파일을 `part`바이트씩 나눈 부분마다 page cache에 올라와 있는지 여부. PC에서는 알아보지 않고 모두 읽게 한다.
pub fn cached_parts(_file: &File, len: usize, part: usize) -> Vec<bool> {
    vec![false; len.div_ceil(part)]
}

/// 처음 부른 때부터 흐른 시간(ms).
pub fn uptime_ms() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as i64
}

pub fn battery() -> Battery {
    Battery::default()
}

/// PC는 늘 충전하는 것으로 본다.
pub fn battery_status() -> BatteryStatus {
    BatteryStatus { plugged: true, ..BatteryStatus::default() }
}

pub fn thermal_status() -> i32 {
    -1
}

#[cfg(windows)]
pub use super::windows::Microphone;

#[cfg(not(windows))]
pub struct Microphone;

#[cfg(not(windows))]
impl Microphone {
    pub fn open() -> Result<Self, String> {
        Err(verbatim_core::say::app::no_desktop_microphone().to_owned())
    }
}

#[cfg(not(windows))]
impl crate::audio::AudioSource for Microphone {
    fn next(&mut self, _chunks: usize) -> Result<Option<Vec<f32>>, String> {
        Ok(None)
    }
}
