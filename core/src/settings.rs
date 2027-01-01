//! 사용자가 바꾸는 설정.

use std::collections::BTreeMap;

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{IntoDeserializer, value::Error},
};

use crate::{
    appearance::Appearance,
    catalog::{self, Model},
    ending::Ending,
    keys::{Gestures, Grip, Hangul},
    record::Keep,
    refine::Rules,
    say::Locale,
    shortcut::Keys,
    vad::VadConfig,
};

/// [`Settings::version`]의 지금 값.
const VERSION: u32 = 4;

pub const DEFAULT_VAD_THRESHOLD: f32 = 0.4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 저장한 형식의 번호. 번호가 없던 때에 저장한 설정은 0으로 읽는다.
    #[serde(default)]
    pub version: u32,
    #[serde(deserialize_with = "model_or_default")]
    pub model: Model,
    /// 말이 끝난 구간을 `model`보다 정확한 모델로 다시 받아써 확정할지 여부. 켜 두어도 그런 모델을 받아 두지 않았으면 `model`의 글로
    /// 확정한다. 쓸 모델은 [`State::second_model`](crate::state::State::second_model)이 고른다.
    pub settles: bool,
    /// 언어 코드. `None`이면 한국어와 영어 가운데서 자동으로 정한다.
    pub language: Option<String>,
    /// 자동 포맷을 쓸지 여부. 끄면 말한 그대로 적는다. 음성 키보드에서는 말이 끝난 뒤 언어 모델로도 정리하며, 할 수 있는지는
    /// [`State::tidies`](crate::state::State::tidies)로 본다. Cohere Transcribe 2는 전사할 때 모델의 clean 모드도 쓴다.
    pub clean: bool,
    /// 규칙으로 고칠 것. `clean`이 꺼져 있으면 쓰지 않는다.
    pub refine: Rules,
    /// PC에서 전사 모델을 실행할 장치. `auto`나 `cpu`이거나 GPU를 가리키는 이름이고, 비어 있으면 `auto`다. 휴대폰에서는 쓰지 않는다.
    pub device: String,
    /// PC에서 받아쓰기를 시작하는 단축키. `None`이면 그 PC에 맞는 처음 값([`State::usual_keys`](crate::state::State::usual_keys))을 쓴다.
    #[serde(deserialize_with = "keys_or_usual")]
    pub shortcut: Option<Keys>,
    /// PC에서 단축키를 누르고 있는 동안에만 들을지 여부.
    pub hold: bool,
    /// 기록을 이 기기에 두는 기간.
    #[serde(deserialize_with = "keep_or_default")]
    pub keep: Keep,
    /// 앱에서 말한 소리도 기록과 함께 저장할지 여부. `keep`이 [`Keep::Never`]이면 켜져 있어도 저장하지 않는다.
    pub tape: bool,
    /// 앱에서 받아쓰는 동안 말이 얼마나 없으면 녹음을 끝낼지 묻는지.
    #[serde(deserialize_with = "ending_or_default")]
    pub ending: Ending,
    /// 밝은 모드와 어두운 모드 가운데 쓸 것. 음성 키보드도 따른다.
    #[serde(deserialize_with = "appearance_or_default")]
    pub appearance: Appearance,
    /// 음성 키보드의 글자 판 위에 숫자 줄을 둘지 여부.
    pub number_row: bool,
    /// 넓은 화면을 세로로 들었을 때 음성 키보드의 자판을 둘로 나눌지 여부.
    pub split_tall: bool,
    /// 넓은 화면을 가로로 들었을 때 음성 키보드의 자판을 둘로 나눌지 여부.
    pub split_wide: bool,
    /// 음성 키보드의 위쪽 줄에 이모지 버튼을 둘지 여부.
    pub emojis: bool,
    /// 영문 자판에서 문장의 첫 글자를 저절로 대문자로 적을지 여부.
    pub capitals: bool,
    /// 띄어쓰기를 두 번 누르면 마침표를 적을지 여부.
    pub double_space: bool,
    /// 자동 완성 서비스의 제안(문자로 온 인증번호와 비밀번호 관리자의 계정)을 음성 키보드에 보일지 여부.
    pub offers: bool,
    /// 음성 키보드로 말한 글에서 문장 끝의 마침표와 느낌표를 뺄지 여부. 0.9.0까지는 마지막 마침표만 뺐다.
    pub drop_stop: bool,
    /// 음성 키보드로 받아쓴 낱말을 사용자가 자판으로 고치면 배워서 쓸지 여부.
    pub lessons: bool,
    /// 말로 시킨 대로 글을 고칠 때 쓰는 언어 모델. 기기에 없을 수 있다.
    #[serde(deserialize_with = "writer_or_default")]
    pub writer: Model,
    /// 음성 키보드에서 한글을 적는 자판.
    #[serde(deserialize_with = "hangul_or_default")]
    pub hangul: Hangul,
    /// 음성 키보드의 키를 밀거나 길게 누를 때의 동작과 진동.
    pub gestures: Gestures,
    /// 화면의 글을 적는 언어. `None`이면 휴대폰의 언어를 따른다.
    #[serde(deserialize_with = "locale_or_phone")]
    pub locale: Option<Locale>,
    /// 찍은 화면을 클립보드에 넣을지 여부. 음성 키보드를 골라 두고 사진을 볼 수 있게 허용해야 동작한다.
    pub screenshots: bool,

    // 앱이 정하는 값. 화면에서 고를 수 없고 자동 시험만 바꾼다. 저장하지 않으므로, 고를 수 있던 앱이 저장한 값은 읽지 않는다.
    /// 말하는 도중에 중간 결과를 보여 줄지 여부.
    #[serde(skip)]
    pub partials: bool,
    /// 확정된 구간에서 단어 타임스탬프도 구할지 여부.
    #[serde(skip)]
    pub word_timestamps: bool,
    /// 누가 말했는지 구할지 여부. 화자 구분 모델이 기기에 있어야 동작하고, 화자가 한 명이면 화면에 표시하지 않는다.
    #[serde(skip)]
    pub diarize: bool,
    /// CPU 스레드 수. 아직 정하지 않았으면 0이고 [`fit_threads`](Self::fit_threads)가 채운다.
    #[serde(skip)]
    pub threads: usize,
    /// VAD의 음성 확률(0~1)이 이 값 이상이면 음성으로 본다.
    #[serde(skip)]
    pub vad_threshold: f32,
    /// 확정할 때 쓸 모델. 정하지 않았으면 받아 둔 것 가운데 가장 정확한 것을 쓴다. 전에는 이것을 골라 저장했으므로
    /// [`upgrade`](Self::upgrade)에서 한 번 읽는다.
    #[serde(skip_serializing, deserialize_with = "model_or_none")]
    pub second: Option<Model>,
    /// 답하기 전에 생각할지 모델이 권하는 것과 다르게 정한 언어 모델. key는 모델의 id.
    #[serde(skip)]
    pub thinks: BTreeMap<String, bool>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            model: catalog::DEFAULT,
            settles: false,
            second: None,
            language: Some("ko".to_owned()),
            clean: true,
            refine: Rules::ALL,
            partials: true,
            word_timestamps: true,
            diarize: true,
            threads: 0,
            device: String::new(),
            shortcut: None,
            hold: false,
            vad_threshold: DEFAULT_VAD_THRESHOLD,
            keep: Keep::default(),
            tape: true,
            ending: Ending::default(),
            appearance: Appearance::default(),
            number_row: true,
            split_tall: false,
            split_wide: false,
            emojis: false,
            capitals: false,
            double_space: false,
            offers: true,
            drop_stop: true,
            lessons: true,
            writer: catalog::DEFAULT_WRITER,
            thinks: BTreeMap::new(),
            hangul: Hangul::default(),
            gestures: Gestures::default(),
            locale: None,
            screenshots: true,
        }
    }
}

/// 설정 하나를 바꾸는 요청.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Model(Model),
    Settles(bool),
    /// 확정할 때 쓸 모델을 정하고 켠다. `None`이면 끈다. 자동 시험에서만 쓴다.
    Second(Option<Model>),
    Language(Option<String>),
    Clean(bool),
    Refine(Rules),
    Partials(bool),
    WordTimestamps(bool),
    Diarize(bool),
    Threads(usize),
    Device(String),
    Shortcut(Keys),
    Hold(bool),
    VadThreshold(f32),
    Keep(Keep),
    Tape(bool),
    Ending(Ending),
    Appearance(Appearance),
    NumberRow(bool),
    /// 넓은 화면을 세로로 들었을 때와 가로로 들었을 때 자판을 나눌지 여부.
    Split([bool; 2]),
    Emojis(bool),
    Capitals(bool),
    DoubleSpace(bool),
    Offers(bool),
    DropStop(bool),
    Lessons(bool),
    Writer(Model),
    /// 이 언어 모델이 답하기 전에 생각할지 여부.
    Thinks(Model, bool),
    Hangul(Hangul),
    Gestures(Gestures),
    Locale(Option<Locale>),
    Screenshots(bool),
}

impl Settings {
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Model(v) => self.model = v,
            Change::Settles(v) => self.settles = v,
            Change::Second(v) => (self.second, self.settles) = (v, v.is_some()),
            Change::Language(v) => self.language = v,
            Change::Clean(v) => self.clean = v,
            Change::Refine(v) => self.refine = v,
            Change::Partials(v) => self.partials = v,
            Change::WordTimestamps(v) => self.word_timestamps = v,
            Change::Diarize(v) => self.diarize = v,
            Change::Threads(v) => self.threads = v,
            Change::Device(v) => self.device = v,
            Change::Shortcut(v) => self.shortcut = Some(v),
            Change::Hold(v) => self.hold = v,
            Change::VadThreshold(v) => self.vad_threshold = v,
            Change::Keep(v) => self.keep = v,
            Change::Tape(v) => self.tape = v,
            Change::Ending(v) => self.ending = v,
            Change::Appearance(v) => self.appearance = v,
            Change::NumberRow(v) => self.number_row = v,
            Change::Split(v) => [self.split_tall, self.split_wide] = v,
            Change::Emojis(v) => self.emojis = v,
            Change::Capitals(v) => self.capitals = v,
            Change::DoubleSpace(v) => self.double_space = v,
            Change::Offers(v) => self.offers = v,
            Change::DropStop(v) => self.drop_stop = v,
            Change::Lessons(v) => self.lessons = v,
            Change::Writer(v) => self.writer = v,
            Change::Thinks(model, v) => {
                self.thinks.insert(model.id.to_owned(), v);
            }
            Change::Hangul(v) => self.hangul = v,
            Change::Gestures(v) => self.gestures = v.fitted(),
            Change::Locale(v) => self.locale = v,
            Change::Screenshots(v) => self.screenshots = v,
        }
    }

    /// 이 언어 모델이 답하기 전에 생각하는지 여부. 자동 시험이 정하지 않았으면 모델이 권하는 값이다.
    pub fn thinks(&self, model: Model) -> bool {
        let chosen = self.thinks.get(model.id).copied();
        chosen.unwrap_or_else(|| model.writer.is_some_and(|writer| writer.kind.thinks()))
    }

    /// 예전에 저장한 설정을 지금의 기본값에 맞춘다.
    pub fn upgrade(mut self) -> Self {
        // 글자 판과 기호 판의 줄 수를 맞추면서 숫자 줄의 기본값을 켜짐으로 바꿨다. 그 앞의 앱은 다른 설정을 바꿀 때도 이 값을 함께
        // 저장했으므로, 저장된 값으로는 사용자가 껐는지 알 수 없다.
        if self.version < 2 {
            self.number_row = Self::default().number_row;
        }
        // 음성 판의 고리를 끌면 그쪽을 고른 것으로 저장하던 앱이 있어, 저장된 값으로는 사용자가 설정에서 골랐는지 알 수 없다.
        if self.version < 3 {
            self.gestures.grip = Grip::default();
        }
        // 확정할 모델을 직접 고르던 앱에서 고른 것이 있으면 켜 둔 것이다.
        if self.version < 4 {
            self.settles = self.second.is_some();
        }
        self.second = None;
        self.version = VERSION;
        self.gestures = self.gestures.fitted();
        self
    }

    /// 넓은 화면을 세로로 들었을 때와 가로로 들었을 때 자판을 나눌지 여부.
    pub fn splits(&self) -> [bool; 2] {
        [self.split_tall, self.split_wide]
    }

    /// 스레드 수를 코어 수에 맞춘다. 정하지 않았으면 코어 두 개를 오디오 입력과 화면 몫으로 남긴 값을 쓴다.
    /// Galaxy S25(Snapdragon 8 Elite, 8코어)에서는 6이 된다.
    pub fn fit_threads(&mut self, cores: usize) {
        self.threads = match self.threads {
            0 if cores <= 4 => cores,
            0 => (cores - 2).min(8),
            chosen => chosen.min(cores),
        }
        .max(1);
    }

    /// 글을 다듬을 때 고칠 것.
    pub fn rules(&self) -> Rules {
        if self.clean { self.refine } else { Rules::NONE }
    }

    pub fn vad_config(&self) -> VadConfig {
        VadConfig {
            threshold: self.vad_threshold,
            neg_threshold: (self.vad_threshold - 0.15).max(0.05),
            ..VadConfig::default()
        }
    }

    /// 로그에 적는 언어 코드.
    pub fn language_key(&self) -> &str {
        self.language.as_deref().unwrap_or("auto")
    }

    /// 0.6.1까지의 앱이 SharedPreferences 파일(`shared_prefs/settings.xml`)에 저장한 설정을 읽는다.
    pub fn from_shared_prefs(xml: &str) -> Self {
        let get = |key: &str| shared_pref(xml, key);
        let d = Self::default();
        Self {
            model: get("model").and_then(Model::transcriber_by_id).unwrap_or(d.model),
            language: get("language").map_or(d.language, |code| (code != "auto").then(|| code.to_owned())),
            clean: get("clean").and_then(|v| v.parse().ok()).unwrap_or(d.clean),
            ..Self::default()
        }
    }
}

/// 목록에서 빠진 모델이 저장돼 있어도 나머지 설정은 읽는다.
fn model_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Model, D::Error> {
    let id = String::deserialize(deserializer)?;
    Ok(Model::transcriber_by_id(&id).unwrap_or(catalog::DEFAULT))
}

/// 목록에서 빠진 모델이 저장돼 있으면 다시 받아쓰지 않는다.
pub fn model_or_none<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Model>, D::Error> {
    let id = Option::<String>::deserialize(deserializer)?;
    Ok(id.as_deref().and_then(Model::transcriber_by_id))
}

/// 모르는 키가 저장돼 있어도 나머지 설정은 읽는다.
fn keys_or_usual<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Keys>, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.as_deref().and_then(Keys::from_id))
}

/// 목록에서 빠진 언어 모델이 저장돼 있어도 나머지 설정은 읽는다.
fn writer_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Model, D::Error> {
    let id = String::deserialize(deserializer)?;
    Ok(Model::writer_by_id(&id).unwrap_or(catalog::DEFAULT_WRITER))
}

/// 모르는 기간이 저장돼 있어도 나머지 설정은 읽는다.
fn keep_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Keep, D::Error> {
    let name = String::deserialize(deserializer)?;
    Ok(Keep::deserialize(IntoDeserializer::<Error>::into_deserializer(name)).unwrap_or_default())
}

/// 다음 버전에서 저장한 모르는 값은 운영체제의 설정을 따른다.
fn appearance_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Appearance, D::Error> {
    let name = String::deserialize(deserializer)?;
    Ok(Appearance::deserialize(IntoDeserializer::<Error>::into_deserializer(name)).unwrap_or_default())
}

/// 모르는 값이 저장돼 있어도 나머지 설정은 읽는다. 0.11.0의 `pause`와 `ask`도 처음 값으로 읽는다.
fn ending_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Ending, D::Error> {
    let name = String::deserialize(deserializer)?;
    Ok(Ending::deserialize(IntoDeserializer::<Error>::into_deserializer(name)).unwrap_or_default())
}

/// 모르는 자판이 저장돼 있어도 나머지 설정은 읽는다.
fn hangul_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Hangul, D::Error> {
    let name = String::deserialize(deserializer)?;
    Ok(Hangul::deserialize(IntoDeserializer::<Error>::into_deserializer(name)).unwrap_or_default())
}

/// 모르는 언어가 저장돼 있으면 휴대폰의 언어를 따른다.
fn locale_or_phone<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Locale>, D::Error> {
    let name = Option::<String>::deserialize(deserializer)?;
    Ok(name.and_then(|name| Locale::deserialize(IntoDeserializer::<Error>::into_deserializer(name)).ok()))
}

/// `<string name="key">값</string>` 또는 `<int name="key" value="값" />`에서 값을 찾는다.
/// 앱이 저장한 값에는 XML에서 escape되는 글자가 없다.
fn shared_pref<'a>(xml: &'a str, key: &str) -> Option<&'a str> {
    let (_, element) = xml.split_once(&format!("name=\"{key}\""))?;
    let (head, text) = element.split_once('>')?;
    match head.split_once("value=\"") {
        Some((_, value)) => value.split('"').next(),
        None => text.split('<').next(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Grip, Pace, Switch};

    #[test]
    fn two_cores_are_left_free_by_default() {
        let threads = |chosen, cores| {
            let mut settings = Settings { threads: chosen, ..Settings::default() };
            settings.fit_threads(cores);
            settings.threads
        };
        assert_eq!(threads(0, 8), 6);
        assert_eq!(threads(0, 4), 4);
        assert_eq!(threads(0, 16), 8);
        assert_eq!(threads(0, 0), 1);
        // 직접 고른 값은 코어 수까지만 허용한다.
        assert_eq!(threads(8, 8), 8);
        assert_eq!(threads(12, 8), 8);
    }

    #[test]
    fn a_writer_thinks_as_its_maker_suggests() {
        let model = Model::writer_by_id("lfm3-1.7b-q4_0").unwrap();
        let mut settings = Settings::default();
        assert!(settings.thinks(model) && !settings.thinks(catalog::DEFAULT_WRITER));
        settings.apply(Change::Thinks(model, false));
        assert!(!settings.thinks(model));
        // 언어 모델과 전사 모델의 자리를 바꿔 적은 설정은 처음 값으로 읽는다.
        let read: Settings = serde_json::from_str(r#"{"writer":"nano-q8_0","model":"lfm3-1.7b-q4_0"}"#).unwrap();
        assert_eq!((read.writer, read.model), (catalog::DEFAULT_WRITER, catalog::DEFAULT));
    }

    /// 전에 확정할 모델을 골라 두었으면 켠 채로 옮기고, 그 뒤에는 켜고 끈 것을 지킨다.
    #[test]
    fn settling_is_kept_as_it_was_switched() {
        let read = |json: &str| serde_json::from_str::<Settings>(json).unwrap().upgrade();
        for (second, settles) in [("null", false), (r#""removed-model""#, false), (r#""2b-q8_0""#, true)] {
            let old = format!(r#"{{"version":3,"second":{second}}}"#);
            assert_eq!(read(&old), Settings { settles, ..Settings::default() }, "{old}");
        }
        assert_eq!(read(r#"{"version":3}"#), Settings { settles: false, ..Settings::default() });
        for on in [true, false] {
            let mut settings = Settings::default();
            settings.apply(Change::Settles(on));
            let json = serde_json::to_string(&settings).unwrap();
            assert_eq!(read(&json).settles, on);
            // 옛 값이 남아 있어도 다시 읽지 않는다.
            assert_eq!(read(&json.replacen('{', r#"{"second":"2b-q8_0","#, 1)).settles, on);
        }
    }

    #[test]
    fn the_silence_threshold_follows_the_speech_threshold() {
        let config = |vad_threshold| Settings { vad_threshold, ..Settings::default() }.vad_config();
        assert!((config(0.4).neg_threshold - 0.25).abs() < 1e-6);
        assert_eq!(config(0.1).neg_threshold, 0.05);
    }

    #[test]
    fn settings_survive_a_round_trip_and_missing_or_unknown_fields() {
        let mut settings = Settings { language: None, ..Settings::default() };
        settings.apply(Change::Model(catalog::ALIGNER));
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);

        let partial: Settings = serde_json::from_str(r#"{"model":"removed-model","clean":false,"new":1}"#).unwrap();
        assert_eq!(partial, Settings { version: 0, clean: false, ..Settings::default() });
        assert_eq!(partial.rules(), Rules::NONE);
        let partial: Settings = serde_json::from_str(r#"{"refine":{"layout":false}}"#).unwrap();
        assert_eq!(partial.rules(), Rules { layout: false, ..Rules::ALL });

        for (saved, ending) in [("pause", Ending::TwoMinutes), ("ask", Ending::Never), ("never", Ending::Never)] {
            let read: Settings = serde_json::from_str(&format!(r#"{{"ending":"{saved}"}}"#)).unwrap();
            assert_eq!(read.ending, ending, "{saved}");
        }
        for (saved, appearance) in [("dark", Appearance::Dark), ("sepia", Appearance::System)] {
            let read: Settings = serde_json::from_str(&format!(r#"{{"appearance":"{saved}"}}"#)).unwrap();
            assert_eq!(read.appearance, appearance, "{saved}");
        }

        let saved = r#"{"model":"nano-q8_0","language":"en","clean":false,"partials":false,"word_timestamps":false,
            "diarize":true,"threads":4,"device":"cpu","vad_threshold":0.5,"min_silence_ms":900,"keep":"week",
            "shortcut":"f9","hold":true}"#;
        let expected = Settings {
            version: 0,
            model: catalog::ALIGNER,
            settles: Settings::default().settles,
            second: None,
            language: Some("en".to_owned()),
            clean: false,
            refine: Rules::ALL,
            device: "cpu".to_owned(),
            shortcut: Some(Keys::Function(9)),
            hold: true,
            keep: Keep::Week,
            tape: true,
            ending: Ending::TwoMinutes,
            appearance: Appearance::System,
            number_row: true,
            split_tall: false,
            split_wide: false,
            emojis: false,
            capitals: false,
            double_space: false,
            offers: true,
            drop_stop: true,
            lessons: true,
            writer: catalog::DEFAULT_WRITER,
            hangul: Hangul::Qwerty,
            gestures: Gestures::default(),
            locale: None,
            screenshots: true,
            // 고를 수 있던 앱이 저장한 값은 읽지 않는다.
            partials: true,
            word_timestamps: true,
            diarize: true,
            threads: 0,
            vad_threshold: DEFAULT_VAD_THRESHOLD,
            thinks: BTreeMap::new(),
        };
        assert_eq!(serde_json::from_str::<Settings>(saved).unwrap(), expected);
        let unknown = saved.replace("week", "year").replace("f9", "f12");
        let usual = Settings { keep: Keep::Forever, shortcut: None, ..expected };
        assert_eq!(serde_json::from_str::<Settings>(&unknown).unwrap(), usual);
    }

    #[test]
    fn the_language_of_the_screen_follows_the_phone_until_it_is_chosen() {
        let read = |json: &str| serde_json::from_str::<Settings>(json).unwrap().locale;
        assert_eq!(read("{}"), None);
        let mut settings = Settings::default();
        for locale in Locale::ALL.map(Some).into_iter().chain([None]) {
            settings.apply(Change::Locale(locale));
            assert_eq!(read(&serde_json::to_string(&settings).unwrap()), locale);
        }
        // 이 앱이 모르는 언어.
        assert_eq!(read(r#"{"locale":"traditionalChinese"}"#), None);
    }

    #[test]
    fn typing_helps_start_turned_off_and_are_kept() {
        // 이 설정이 없던 앱에서 올라와도 꺼져 있다.
        let older = serde_json::from_str::<Settings>(r#"{"version":1,"number_row":true}"#).unwrap().upgrade();
        assert!(!older.capitals && !older.double_space);
        let mut settings = Settings::default();
        assert!(!settings.capitals && !settings.double_space);
        settings.apply(Change::Capitals(true));
        settings.apply(Change::DoubleSpace(true));
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
        assert!(settings.capitals && settings.double_space);
    }

    /// 0.9.0까지는 규칙으로 다듬기, 언어 모델로 다듬기, 확신할 수 없는 답 넣기를 따로 저장했다. 첫째 것만 이어받는다.
    #[test]
    fn auto_format_follows_only_the_first_of_the_old_switches() {
        for clean in [true, false] {
            for (tidy, doubtful) in [(true, true), (true, false), (false, true), (false, false)] {
                let saved = format!(
                    r#"{{"version":2,"language":"en","clean":{clean},"tidy":{tidy},"doubtful":{doubtful},"keep":"week"}}"#
                );
                let read = serde_json::from_str::<Settings>(&saved).unwrap().upgrade();
                let expected =
                    Settings { clean, language: Some("en".to_owned()), keep: Keep::Week, ..Settings::default() };
                assert_eq!(read, expected, "{saved}");
                let json = serde_json::to_string(&read).unwrap();
                assert!(!json.contains("tidy") && !json.contains("doubtful"), "{json}");
            }
        }
        // 값의 형식이 달라도 나머지를 읽는다.
        let odd = serde_json::from_str::<Settings>(r#"{"clean":false,"tidy":"on","doubtful":null}"#).unwrap();
        assert!(!odd.clean);
        assert!(Settings::default().clean);
    }

    #[test]
    fn the_gestures_are_kept_and_fitted() {
        let mut settings = Settings::default();
        let chosen = Gestures {
            slide: false,
            hold_ms: 250,
            erase: Pace::Slow,
            switch: Switch::Swipe,
            flick: true,
            grip: Grip::Left,
            height: 180,
            space: false,
            buzz: 0,
        };
        settings.apply(Change::Gestures(chosen));
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap().gestures, chosen);
        let odd = json.replace("slow", "faster").replace("250", "20");
        let odd = serde_json::from_str::<Settings>(&odd).unwrap().upgrade();
        assert_eq!(odd.gestures, Gestures { erase: Pace::Fast, hold_ms: 100, ..chosen });
        for switch in Switch::ALL {
            settings.apply(Change::Gestures(Gestures { switch, ..chosen }));
            let json = serde_json::to_string(&settings).unwrap();
            assert_eq!(serde_json::from_str::<Settings>(&json).unwrap().gestures.switch, switch);
        }
        let newer = json.replace("swipe", "shake");
        assert_eq!(serde_json::from_str::<Settings>(&newer).unwrap().gestures.switch, Switch::Both);
        // 이 설정이 없던 앱에서 올라오면 기본값이다.
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap().gestures, Gestures::default());
    }

    #[test]
    fn the_hangul_board_is_kept() {
        let mut settings = Settings::default();
        settings.apply(Change::Hangul(Hangul::Cheonjiin));
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
        let unknown = json.replace("cheonjiin", "naratgul");
        assert_eq!(serde_json::from_str::<Settings>(&unknown).unwrap(), Settings::default());
    }

    #[test]
    fn a_side_saved_by_dragging_the_ring_goes_back_to_auto_once() {
        let read = |json: &str| serde_json::from_str::<Settings>(json).unwrap().upgrade();
        let old = read(r#"{"version":2,"gestures":{"grip":"right","height":120,"buzz":5}}"#);
        assert_eq!(old.gestures, Gestures { height: 120, buzz: 5, ..Gestures::default() });
        let gestures = Gestures { grip: Grip::Left, ..Gestures::default() };
        let chosen = Settings { gestures, ..Settings::default() };
        assert_eq!(read(&serde_json::to_string(&chosen).unwrap()), chosen);
    }

    #[test]
    fn the_number_row_saved_by_an_older_app_is_turned_on_once() {
        let read = |json: &str| serde_json::from_str::<Settings>(json).unwrap().upgrade();
        assert_eq!(read(r#"{"version":1,"number_row":false}"#), Settings::default());
        let off = Settings { number_row: false, ..Settings::default() };
        assert_eq!(read(&serde_json::to_string(&off).unwrap()), off);
    }

    #[test]
    fn shared_preferences_of_the_previous_app_are_read() {
        let xml = r#"<?xml version='1.0' encoding='utf-8' standalone='yes' ?>
<map>
    <string name="model">qwen3-asr-1.7b-q8_0</string>
    <boolean name="clean" value="false" />
    <string name="language">auto</string>
    <float name="vad_threshold" value="0.5" />
    <string name="device">npu:QNN</string>
    <int name="version" value="2" />
    <int name="threads" value="8" />
    <boolean name="diarize" value="false" />
    <int name="min_silence_ms" value="900" />
</map>"#;
        assert_eq!(
            Settings::from_shared_prefs(xml),
            Settings {
                model: Model::by_id("qwen3-asr-1.7b-q8_0").unwrap(),
                language: None,
                clean: false,
                ..Settings::default()
            },
        );
        assert_eq!(Settings::from_shared_prefs("<map />"), Settings::default());
    }

    /// 화면에서 고를 수 없게 된 값은 어떤 모양으로 저장돼 있어도 나머지를 읽는 데 방해가 되지 않고, 다시 저장하지 않는다.
    #[test]
    fn what_the_app_decides_by_itself_is_neither_read_nor_kept() {
        let saved = r#"{"version":3,"clean":false,"partials":false,"word_timestamps":"no","diarize":false,"threads":2,
            "vad_threshold":null,"min_silence_ms":1500,"cheonjiin_left":true,"thinks":{"lfm3-1.7b-q4_0":false},
            "split_tall":true,"split_wide":false}"#;
        let read = serde_json::from_str::<Settings>(saved).unwrap().upgrade();
        assert_eq!(read, Settings { clean: false, split_tall: true, ..Settings::default() });
        assert_eq!(read.splits(), [true, false]);
        let json = serde_json::to_string(&read).unwrap();
        for name in
            ["partials", "word_timestamps", "diarize", "threads", "vad_threshold", "silence", "thinks", "second"]
        {
            assert!(!json.contains(name), "{name}: {json}");
        }
    }
}
