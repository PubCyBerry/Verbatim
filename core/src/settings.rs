//! 사용자가 바꾸는 설정.

use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    catalog::{self, Model},
    device::CPU_ID,
    vad::VadConfig,
};

pub const DEFAULT_VAD_THRESHOLD: f32 = 0.4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(deserialize_with = "model_or_default")]
    pub model: Model,
    /// 언어 코드. `None`이면 자동 감지.
    pub language: Option<String>,
    /// true면 clean 모드(간투어와 반복 제거), false면 verbatim 모드. 이 모드를 지원하는 모델에만 적용된다.
    pub clean: bool,
    /// 말하는 도중에 중간 결과를 보여 줄지 여부.
    pub partials: bool,
    /// 작은 입력을 자동으로 키울지 여부.
    pub auto_gain: bool,
    /// 마이크 두 개로 녹음해 합칠지 여부.
    pub stereo: bool,
    /// 확정된 구간에서 단어 타임스탬프도 구할지 여부.
    pub word_timestamps: bool,
    /// 확정된 구간에서 누가 말했는지도 구할지 여부. 화자 구분 모델이 기기에 있어야 동작한다.
    pub diarize: bool,
    /// 모델을 올릴 장치. [`CPU_ID`] 또는 [`ComputeDevice::id`](crate::device::ComputeDevice::id).
    pub device: String,
    /// CPU 스레드 수. 아직 정하지 않았으면 0이고 [`fit_threads`](Self::fit_threads)가 채운다.
    pub threads: usize,
    /// VAD의 음성 확률(0~1)이 이 값 이상이면 음성으로 본다.
    pub vad_threshold: f32,
    /// 이만큼 침묵이 이어지면 구간을 닫는다.
    pub min_silence_ms: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: catalog::DEFAULT,
            language: Some("ko".to_owned()),
            clean: true,
            partials: true,
            auto_gain: true,
            stereo: false,
            word_timestamps: true,
            diarize: false,
            device: CPU_ID.to_owned(),
            threads: 0,
            vad_threshold: DEFAULT_VAD_THRESHOLD,
            min_silence_ms: 600,
        }
    }
}

/// 설정 하나를 바꾸는 요청.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Model(Model),
    Language(Option<String>),
    Clean(bool),
    Partials(bool),
    AutoGain(bool),
    Stereo(bool),
    WordTimestamps(bool),
    Diarize(bool),
    Device(String),
    Threads(usize),
    VadThreshold(f32),
    MinSilenceMs(u32),
}

impl Settings {
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Model(v) => self.model = v,
            Change::Language(v) => self.language = v,
            Change::Clean(v) => self.clean = v,
            Change::Partials(v) => self.partials = v,
            Change::AutoGain(v) => self.auto_gain = v,
            Change::Stereo(v) => self.stereo = v,
            Change::WordTimestamps(v) => self.word_timestamps = v,
            Change::Diarize(v) => self.diarize = v,
            Change::Device(v) => self.device = v,
            Change::Threads(v) => self.threads = v,
            Change::VadThreshold(v) => self.vad_threshold = v,
            Change::MinSilenceMs(v) => self.min_silence_ms = v,
        }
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

    pub fn vad_config(&self) -> VadConfig {
        VadConfig {
            threshold: self.vad_threshold,
            neg_threshold: (self.vad_threshold - 0.15).max(0.05),
            min_silence_ms: self.min_silence_ms,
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
        let flag = |key: &str, default: bool| get(key).and_then(|v| v.parse().ok()).unwrap_or(default);
        let d = Self::default();
        let version: i32 = get("version").and_then(|v| v.parse().ok()).unwrap_or(1);
        // 0.1.0의 기본값 0.5가 그대로 저장돼 있으면 새 기본값으로 바꾼다. 직접 고른 다른 값은 그대로 둔다.
        let threshold = get("vad_threshold").and_then(|v| v.parse().ok()).filter(|&v: &f32| version >= 2 || v != 0.5);
        Self {
            model: get("model").and_then(Model::by_id).unwrap_or(d.model),
            language: get("language").map_or(d.language, |code| (code != "auto").then(|| code.to_owned())),
            clean: flag("clean", d.clean),
            partials: flag("partials", d.partials),
            auto_gain: flag("auto_gain", d.auto_gain),
            stereo: flag("stereo", d.stereo),
            word_timestamps: flag("word_timestamps", d.word_timestamps),
            diarize: flag("diarize", d.diarize),
            device: get("device").map_or(d.device, str::to_owned),
            threads: get("threads").and_then(|v| v.parse().ok()).unwrap_or(d.threads),
            vad_threshold: threshold.unwrap_or(d.vad_threshold),
            min_silence_ms: get("min_silence_ms").and_then(|v| v.parse().ok()).unwrap_or(d.min_silence_ms),
        }
    }
}

/// 목록에서 빠진 모델이 저장돼 있어도 나머지 설정은 읽는다.
fn model_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Model, D::Error> {
    let id = String::deserialize(deserializer)?;
    Ok(Model::by_id(&id).unwrap_or(catalog::DEFAULT))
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
    fn the_silence_threshold_follows_the_speech_threshold() {
        let config = |vad_threshold| Settings { vad_threshold, ..Settings::default() }.vad_config();
        assert!((config(0.4).neg_threshold - 0.25).abs() < 1e-6);
        assert_eq!(config(0.1).neg_threshold, 0.05);
    }

    #[test]
    fn settings_survive_a_round_trip_and_missing_or_unknown_fields() {
        let mut settings = Settings { threads: 6, language: None, ..Settings::default() };
        settings.apply(Change::Model(catalog::ALIGNER));
        settings.apply(Change::Device("npu:QNN".to_owned()));
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);

        let partial: Settings = serde_json::from_str(r#"{"model":"removed-model","clean":false,"new":1}"#).unwrap();
        assert_eq!(partial, Settings { clean: false, ..Settings::default() });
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
    <boolean name="diarize" value="true" />
    <int name="min_silence_ms" value="900" />
</map>"#;
        assert_eq!(
            Settings::from_shared_prefs(xml),
            Settings {
                model: Model::by_id("qwen3-asr-1.7b-q8_0").unwrap(),
                language: None,
                clean: false,
                diarize: true,
                device: "npu:QNN".to_owned(),
                threads: 8,
                vad_threshold: 0.5,
                min_silence_ms: 900,
                ..Settings::default()
            },
        );
        assert_eq!(Settings::from_shared_prefs("<map />"), Settings::default());
    }

    #[test]
    fn the_first_default_threshold_is_replaced() {
        let read =
            |value: &str| Settings::from_shared_prefs(&format!(r#"<float name="vad_threshold" value="{value}" />"#));
        assert_eq!(read("0.5").vad_threshold, DEFAULT_VAD_THRESHOLD);
        assert_eq!(read("0.3").vad_threshold, 0.3);
    }
}
