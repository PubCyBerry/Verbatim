//! 앱에서 받아 쓸 수 있는 모델 목록. TinyASR을 뺀 모델은 GGUF 파일이다.
//!
//! 전사 모델과 화자 구분 모델의 파일 출처는 <https://huggingface.co/handy-computer>이고 각 원본 모델의 변환본이다. 언어 모델은
//! 저장소가 모델마다 다르다.

use std::ops::Deref;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

use crate::{
    device::Device,
    rewrite::Writer,
    say::{self, models, terms},
};

const HF: &str = "https://huggingface.co";
const MIB: u64 = 1 << 20;

/// Snapdragon 8 Elite(Galaxy S25)의 NPU 세대. 기기의 NPU를 모를 때도 이것으로 본다.
pub const HEXAGON_V79: u32 = 79;

/// Snapdragon 8 Gen 3의 NPU 세대.
pub const HEXAGON_V75: u32 = 75;

/// 모델의 encoder를 NPU에서 실행하는 데 쓰는 파일. NPU의 세대마다 따로 컴파일된 QNN context binary이고, 다른 세대에서는 열리지 않는다.
#[derive(Debug, PartialEq, Eq)]
pub struct NpuSpec {
    /// 이 파일을 실행하는 Hexagon의 세대.
    pub hexagon: u32,
    /// 모델 폴더 아래에서 이 파일을 두는 폴더의 이름. 양자화 수준만 다른 모델은 같은 폴더를 쓴다.
    pub dir_name: &'static str,
    /// 폴더에 있어야 하는 파일. encoder를 여러 구간으로 나눴으면 첫 구간의 파일.
    pub file_name: &'static str,
    /// 앱이 받는 파일. 받는 순서대로이고 `file_name`이 마지막이다. 모두 있어야 쓴다. 비어 있으면 앱에서 받을 수 없다.
    pub download: &'static [NpuFile],
    /// encoder를 NPU가 실행하는 동안 나머지를 맡는 CPU 스레드 수의 상한. 스레드를 더 늘려도 빨라지지 않는 모델에만 있다.
    /// 근거는 docs/benchmarks/2026-12-23-s25-npu-cpu-threads.md에 있다.
    pub max_threads: Option<usize>,
}

impl NpuSpec {
    pub fn can_download(&self) -> bool {
        !self.download.is_empty()
    }

    /// 모두 받을 때 서버가 보내는 크기.
    pub fn transfer_bytes(&self) -> u64 {
        self.download.iter().map(NpuFile::transfer_bytes).sum()
    }

    /// 받은 것과 별도로, 압축을 푸는 동안 더 드는 공간.
    pub fn unpacked_bytes(&self) -> u64 {
        self.download.iter().filter(|file| file.zip.is_some()).map(|file| file.size_bytes).sum()
    }
}

/// 앱이 받는 NPU용 파일 하나.
#[derive(Debug, PartialEq, Eq)]
pub struct NpuFile {
    pub name: &'static str,
    pub url: &'static str,
    /// 기기에 두는 파일의 크기와 SHA-256. 압축돼 있으면 푼 것의 값이다.
    pub size_bytes: u64,
    pub sha256: &'static str,
    /// `url`이 zip이면 그 안에서 이 파일이 있는 곳.
    pub zip: Option<ZipEntry>,
}

impl NpuFile {
    pub fn transfer_bytes(&self) -> u64 {
        self.zip.as_ref().map_or(self.size_bytes, |zip| zip.compressed_bytes)
    }
}

/// zip 안에 deflate로 압축돼 들어 있는 파일의 범위. zip 전체가 아니라 이 범위만 받는다.
#[derive(Debug, PartialEq, Eq)]
pub struct ZipEntry {
    /// 압축된 데이터가 시작하는 위치.
    pub offset: u64,
    pub compressed_bytes: u64,
}

/// 언어 모델에만 있는 것.
#[derive(Debug)]
pub struct WriterSpec {
    /// 지시문의 종류.
    pub kind: Writer,
    /// 답하는 동안 메모리에 올라와 있어야 하는 가중치와 계산에 쓰는 메모리. Galaxy S25에서 잰 값을 썼다. 파일에서 조금씩만 읽는
    /// 부분은 넣지 않는다. 다시 놓아 저장하는 가중치의 크기보다 작지 않다.
    pub working_bytes: u64,
    /// 받은 파일로 만드는, 모델에 필요한 것이 모두 든 파일의 크기. 만들고 나면 받은 파일은 지운다.
    pub bundle_bytes: u64,
    /// 점수를 먼저 어림하려고 처음 열 때 만드는 파일의 크기. 만들지 않는 모델이면 0. 공간이 모자라면 만들지 않고, 답은 같지만
    /// `working_bytes`보다 메모리가 200 MB쯤 더 든다.
    pub rough_bytes: u64,
    pub license: License,
}

impl WriterSpec {
    /// 열기 전에 비어 있어야 하는 메모리. `bundled`는 [`bundle_bytes`](Self::bundle_bytes)의 파일로 여는지 여부다.
    ///
    /// 그 파일로 열면 가중치는 모두 파일에서 읽은 것이라, 시스템이 모자랄 때 버리고 다시 읽을 수 있다. 그래서 절반만 센다. 새로 차지하는
    /// 메모리는 Gemma 4가 60 MB, 가장 많은 Qwen3이 긴 글을 생각하며 고칠 때 190 MB였다(2026-12-28, Linux 서버). 받은 파일로 처음 열 때는
    /// 가중치를 메모리에 다시 놓으므로 모두 센다.
    pub fn needed_bytes(&self, bundled: bool) -> u64 {
        if bundled { self.working_bytes / 2 } else { self.working_bytes }
    }
}

/// 받기 전에 보여 주는 라이선스.
#[derive(Debug)]
pub struct License {
    pub name: &'static str,
    /// 사용자가 알아야 할 조건.
    pub terms: fn() -> &'static str,
    /// 전문이 있는 곳.
    pub url: &'static str,
}

/// 내려받을 수 있는 모델 파일 하나.
#[derive(Debug)]
pub struct ModelSpec {
    pub id: &'static str,
    /// 모델 이름. 양자화 수준은 `quant`에 따로 둔다.
    pub name: &'static str,
    /// 받아쓰는 언어를 붙인 이름. 한 언어만 받아쓰는 모델에만 있다.
    label: Option<fn() -> &'static str>,
    /// 파라미터 수.
    pub params: u64,
    /// 양자화 수준.
    pub quant: &'static str,
    /// 모델 파일이 있는 저장소. 소유자의 이름까지 적는다.
    repo: &'static str,
    /// 파일을 받는 commit. 저장소의 파일이 바뀌어도 크기와 SHA-256을 확인한 것을 받는다.
    revision: &'static str,
    pub file_name: &'static str,
    /// 저장소에 있는 경로가 `file_name`과 다르면 그 경로.
    remote_name: Option<&'static str>,
    pub size_bytes: u64,
    pub sha256: &'static str,
    /// 모델을 열고 내장 샘플(한국어 26초)을 전사하는 동안 앱 프로세스가 쓴 메모리의 최댓값(peak RSS).
    /// Android 15 x86_64 에뮬레이터에서 잰 값이다. 재지 않았으면 0.
    pub memory_bytes: u64,
    /// Cohere Transcribe 2 모델 카드에 실린 FLEURS 한국어 글자 오류율(%). 양자화하지 않은 원본 모델의 값이다. 다른 곳에서 잰
    /// 값은 나란히 견줄 수 없으므로 넣지 않는다. 그런 모델과, 전사 모델이 아닌 모델은 0.
    pub error_rate: f32,
    /// Galaxy S25에서 음성 1분을 전사하는 데 걸리는 시간(초). `nn/`으로 21.5초를 전사한 시간을 1분으로 바꾼 값이다
    /// (docs/benchmarks/2026-12-27-s25-speed-and-memory.md). `nn/`으로 재지 않았으면 `None`.
    pub seconds_per_minute: Option<Seconds>,
    /// 원본 모델의 저장소.
    card: &'static str,
    /// 단어마다 발화 시각을 직접 내는 모델인지 여부. 아닌 모델은 [`ALIGNER`]로 단어 시각을 구한다.
    pub word_timestamps: bool,
    /// 언어마다의 점수를 내는 모델인지 여부. 이런 모델은 후보 가운데서 점수로 고른다.
    pub language_scores: bool,
    /// 음성 파일의 구간을 묶어 전사할 때, 말하는 언어가 바뀐 곳에서 나눠 받아쓸지 여부. 1초마다 3초의 음성을 더 계산하므로 빠른 모델에서만
    /// 켠다.
    pub language_split: bool,
    /// 한국어 글에 한글로 적힌 영어를, 같은 음성을 영어로 한 번 더 받아써 바꿀지 여부. Cohere Transcribe 2 Nano도 할 수 있지만, 처음 보는
    /// 문장에서 바로잡은 것이 없어 켜지 않는다.
    pub hangul_english: bool,
    /// 음성 길이와 무관하게 전사 한 번에 같은 시간을 쓰는 모델인지 여부.
    /// Whisper는 음성을 30초 길이로 채워 encoder에 넣으므로 2초짜리 음성도 30초짜리와 같은 시간이 걸린다.
    pub fixed_cost: bool,
    /// encoder를 NPU에서 실행하는 파일. NPU의 세대마다 하나씩이고, 실행할 수 없는 모델이면 비어 있다.
    pub npus: &'static [NpuSpec],
    /// 언어 모델이면 그 정보.
    pub writer: Option<&'static WriterSpec>,
    /// 고를 때 알아야 할 것.
    pub note: Option<fn() -> &'static str>,
}

/// 실행 장치마다 걸린 시간(초).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seconds {
    pub cpu: f32,
    pub npu: f32,
}

impl Seconds {
    pub fn on(self, device: Device) -> f32 {
        match device {
            // GPU는 PC에만 있고, 이 값은 모두 휴대폰에서 쟀다.
            Device::Cpu | Device::Gpu => self.cpu,
            Device::Npu => self.npu,
        }
    }
}

impl ModelSpec {
    /// PC의 GPU에서 실행할 수 있는 모델인지 여부. 음성 모델은 Cohere Transcribe 2, 언어 모델은 Gemma 4만 된다.
    pub fn fits_gpu(&self) -> bool {
        match self.writer {
            Some(writer) => writer.kind == Writer::Gemma4,
            None => self.card.starts_with("CohereLabs/cohere-transcribe-2.0"),
        }
    }

    pub fn title(&self) -> String {
        format!("{} {}", self.label(), self.quant)
    }

    /// 화면에 보이는 이름.
    pub fn label(&self) -> &'static str {
        self.label.map_or(self.name, |label| label())
    }

    pub fn url(&self) -> String {
        let path = self.remote_name.unwrap_or(self.file_name);
        format!("{HF}/{}/resolve/{}/{path}", self.repo, self.revision)
    }

    /// 원본 모델의 모델 카드.
    pub fn card_url(&self) -> String {
        format!("{HF}/{}", self.card)
    }
}

/// 목록에 있는 모델 하나를 가리킨다. 직렬화하면 id가 된다.
#[derive(Clone, Copy, Debug)]
pub struct Model(&'static ModelSpec);

impl Model {
    /// 목록에 있는 모델을 종류와 상관없이 id로 찾는다.
    pub fn by_id(id: &str) -> Option<Self> {
        every().find(|model| model.id == id)
    }

    /// 전사 모델만 id로 찾는다.
    pub fn transcriber_by_id(id: &str) -> Option<Self> {
        ALL.into_iter().find(|model| model.id == id)
    }

    /// `sha256`의 32바이트.
    pub fn origin(&self) -> [u8; 32] {
        let digits = self.sha256.as_bytes().as_chunks::<2>().0;
        std::array::from_fn(|at| {
            digits[at].iter().fold(0, |byte, &digit| byte << 4 | (digit as char).to_digit(16).unwrap() as u8)
        })
    }

    /// 언어 모델만 id로 찾는다.
    pub fn writer_by_id(id: &str) -> Option<Self> {
        WRITERS.into_iter().find(|model| model.id == id)
    }

    pub fn is_diarizer(self) -> bool {
        self == DIARIZER
    }
}

impl Model {
    /// 이 세대의 NPU에서 encoder를 실행하는 파일.
    pub fn npu(self, hexagon: u32) -> Option<&'static NpuSpec> {
        self.0.npus.iter().find(|npu| npu.hexagon == hexagon)
    }
}

impl Deref for Model {
    type Target = ModelSpec;

    fn deref(&self) -> &ModelSpec {
        self.0
    }
}

impl PartialEq for Model {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Model {}

impl Serialize for Model {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.id)
    }
}

impl<'de> Deserialize<'de> for Model {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        Self::by_id(&id).ok_or_else(|| D::Error::custom(format!("unknown model '{id}'")))
    }
}

/// tools/npu로 변환해 올린 파일의 주소. 저장소의 파일이 바뀌어도 크기와 SHA-256을 확인한 것을 받도록 commit을 적는다.
macro_rules! converted {
    ($path:literal) => {
        concat!(
            "https://huggingface.co/taehunkim/verbatim-npu-encoders/resolve/",
            "69b3e2388f8ea40ab6c4acb98e87cfee2f15a2e4",
            "/sm8750-v79/",
            $path
        )
    };
}

/// [`converted`]와 같고 Snapdragon 8 Gen 3의 파일이다.
macro_rules! converted_v75 {
    ($path:literal) => {
        concat!(
            "https://huggingface.co/taehunkim/verbatim-npu-encoders/resolve/",
            "6c1edaa2ad155fcfdd1b5c43cc56b8a485847d6f",
            "/sm8650-v75/",
            $path
        )
    };
}

/// tools/npu가 만드는 파일. Q8_0과 Q4_K_M이 함께 쓴다.
static COHERE_NPU: [NpuSpec; 2] = [
    NpuSpec {
        hexagon: HEXAGON_V79,
        dir_name: "cohere-transcribe-2.0-npu",
        file_name: "encoder_0.bin",
        download: &[
            NpuFile {
                name: "encoder_1.bin",
                url: converted!("cohere-transcribe-2.0-npu/encoder_1.bin"),
                size_bytes: 1_363_886_080,
                sha256: "2e7b57acb78a0d0fab72b05a404a65ee6105ea8bcc2d9de396072d0fcaf79020",
                zip: None,
            },
            NpuFile {
                name: "encoder_2.bin",
                url: converted!("cohere-transcribe-2.0-npu/encoder_2.bin"),
                size_bytes: 1_366_753_280,
                sha256: "6fb21645d31d6e58b1886e15714b7cebb433232ad23749b6bd11d27e8a0d4c3e",
                zip: None,
            },
            NpuFile {
                name: "encoder_0.bin",
                url: converted!("cohere-transcribe-2.0-npu/encoder_0.bin"),
                size_bytes: 1_375_731_712,
                sha256: "1575eb8205e9b31aeae02ef4087ec803ba0d87b3b6c048570ba25820d355b633",
                zip: None,
            },
        ],
        max_threads: Some(4),
    },
    NpuSpec {
        hexagon: HEXAGON_V75,
        dir_name: "cohere-transcribe-2.0-npu-v75",
        file_name: "encoder_0.bin",
        download: &[],
        max_threads: Some(4),
    },
];
static COHERE_NANO_NPU: [NpuSpec; 2] = [
    NpuSpec {
        hexagon: HEXAGON_V79,
        dir_name: "cohere-transcribe-2.0-nano-npu",
        file_name: "encoder_0.bin",
        download: &[NpuFile {
            name: "encoder_0.bin",
            url: converted!("cohere-transcribe-2.0-nano-npu/encoder_0.bin"),
            size_bytes: 755_040_256,
            sha256: "514e1b54abce1520269d51f59e70a430563d2bbd4ad4d46ccf1aaacf9e86fcf7",
            zip: None,
        }],
        max_threads: Some(4),
    },
    NpuSpec {
        hexagon: HEXAGON_V75,
        dir_name: "cohere-transcribe-2.0-nano-npu-v75",
        file_name: "encoder_0.bin",
        download: &[NpuFile {
            name: "encoder_0.bin",
            url: converted_v75!("cohere-transcribe-2.0-nano-npu/encoder_0.bin"),
            size_bytes: 786_190_336,
            sha256: "27b42eb5c8971182791b55fe4bc278ad399bb0c6d5730b3dd063c5a6b13cf9c8",
            zip: None,
        }],
        max_threads: Some(4),
    },
];
static QWEN3_ASR_1_7B_NPU: [NpuSpec; 2] = [
    NpuSpec {
        hexagon: HEXAGON_V79,
        dir_name: "qwen3-asr-1.7b-npu",
        file_name: "encoder_0.bin",
        download: &[NpuFile {
            name: "encoder_0.bin",
            url: converted!("qwen3-asr-1.7b-npu/encoder_0.bin"),
            size_bytes: 660_172_800,
            sha256: "7221325749dfb2196285d2d0338229c05b91e72d8e346f8a67703e3d7b82b551",
            zip: None,
        }],
        max_threads: None,
    },
    NpuSpec {
        hexagon: HEXAGON_V75,
        dir_name: "qwen3-asr-1.7b-npu-v75",
        file_name: "encoder_0.bin",
        download: &[],
        max_threads: None,
    },
];
static QWEN3_ASR_0_6B_NPU: [NpuSpec; 2] = [
    NpuSpec {
        hexagon: HEXAGON_V79,
        dir_name: "qwen3-asr-0.6b-npu",
        file_name: "encoder_0.bin",
        download: &[NpuFile {
            name: "encoder_0.bin",
            url: converted!("qwen3-asr-0.6b-npu/encoder_0.bin"),
            size_bytes: 389_611_520,
            sha256: "b9c1896a76105fdd9abaf594419e169beb87466f6528cc3bc4c640f51c7b2013",
            zip: None,
        }],
        max_threads: None,
    },
    NpuSpec {
        hexagon: HEXAGON_V75,
        dir_name: "qwen3-asr-0.6b-npu-v75",
        file_name: "encoder_0.bin",
        download: &[],
        max_threads: None,
    },
];

/// Qualcomm AI Hub Models가 배포하는 Whisper large-v3-turbo의 Snapdragon 8 Elite용 변환본(release v0.70.0).
/// zip에는 encoder.bin과 decoder.bin이 있고 앱은 encoder.bin만 쓴다.
static WHISPER_NPU: [NpuSpec; 1] = [NpuSpec {
    hexagon: HEXAGON_V79,
    dir_name: "whisper-large-v3-turbo-npu",
    file_name: "encoder.bin",
    download: &[NpuFile {
        name: "encoder.bin",
        url: "https://qaihub-public-assets.s3.us-west-2.amazonaws.com/qai-hub-models/models/whisper_large_v3_turbo/\
                  releases/v0.70.0/whisper_large_v3_turbo-qnn_context_binary-float-qualcomm_snapdragon_8_elite_for_galaxy.zip",
        size_bytes: 1_752_711_168,
        sha256: "c6df518e16d605d8b53fa43616f7e0901bbc8b0a551d36d211039cdca914134f",
        zip: Some(ZipEntry { offset: 245, compressed_bytes: 1_603_810_851 }),
    }],
    max_threads: Some(4),
}];

static COHERE_Q8_0: ModelSpec = ModelSpec {
    id: "2b-q8_0",
    name: "Cohere Transcribe 2",
    label: None,
    params: 2_147_302_279,
    quant: "Q8_0",
    repo: "handy-computer/cohere-transcribe-2.0-gguf",
    revision: "c5ee570b152bafdede71a08da15a10526d889209",
    file_name: "cohere-transcribe-2.0-Q8_0.gguf",
    remote_name: None,
    size_bytes: 2_352_361_856,
    sha256: "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",
    memory_bytes: 2502 * MIB,
    error_rate: 2.28,
    seconds_per_minute: Some(Seconds { cpu: 3.6, npu: 3.5 }),
    card: "CohereLabs/cohere-transcribe-2.0",
    word_timestamps: true,
    language_scores: true,
    language_split: false,
    hangul_english: true,
    fixed_cost: false,
    npus: &COHERE_NPU,
    writer: None,
    note: None,
};

static COHERE_Q4_K_M: ModelSpec = ModelSpec {
    id: "2b-q4_k_m",
    name: "Cohere Transcribe 2",
    label: None,
    params: 2_147_302_279,
    quant: "Q4_K_M",
    repo: "handy-computer/cohere-transcribe-2.0-gguf",
    revision: "c5ee570b152bafdede71a08da15a10526d889209",
    file_name: "cohere-transcribe-2.0-Q4_K_M.gguf",
    remote_name: None,
    size_bytes: 1_404_711_296,
    sha256: "27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890",
    memory_bytes: 1596 * MIB,
    error_rate: 2.28,
    seconds_per_minute: None,
    card: "CohereLabs/cohere-transcribe-2.0",
    word_timestamps: true,
    language_scores: true,
    language_split: false,
    hangul_english: true,
    fixed_cost: false,
    npus: &COHERE_NPU,
    writer: None,
    note: None,
};

static COHERE_NANO_Q8_0: ModelSpec = ModelSpec {
    id: "nano-q8_0",
    name: "Cohere Transcribe 2 Nano",
    label: None,
    params: 456_018_823,
    quant: "Q8_0",
    repo: "handy-computer/cohere-transcribe-2.0-nano-gguf",
    revision: "e964315c3683c5c767418452ccce0819f455ac11",
    file_name: "cohere-transcribe-2.0-nano-Q8_0.gguf",
    remote_name: None,
    size_bytes: 527_797_280,
    sha256: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
    memory_bytes: 772 * MIB,
    error_rate: 2.67,
    seconds_per_minute: Some(Seconds { cpu: 1.0, npu: 0.7 }),
    card: "CohereLabs/cohere-transcribe-2.0-nano",
    word_timestamps: true,
    language_scores: true,
    language_split: true,
    hangul_english: false,
    fixed_cost: false,
    npus: &COHERE_NANO_NPU,
    writer: None,
    note: None,
};

static QWEN3_ASR_1_7B_Q8_0: ModelSpec = ModelSpec {
    id: "qwen3-asr-1.7b-q8_0",
    name: "Qwen3-ASR 1.7B",
    label: None,
    params: 2_038_078_608,
    quant: "Q8_0",
    repo: "handy-computer/Qwen3-ASR-1.7B-gguf",
    revision: "0e0a596e3959c3f3f2ab7d443a5b6f0f4a4bba6f",
    file_name: "Qwen3-ASR-1.7B-Q8_0.gguf",
    remote_name: None,
    size_bytes: 2_185_030_624,
    sha256: "9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7",
    memory_bytes: 2819 * MIB,
    error_rate: 2.67,
    seconds_per_minute: Some(Seconds { cpu: 10.5, npu: 10.3 }),
    card: "Qwen/Qwen3-ASR-1.7B",
    word_timestamps: false,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &QWEN3_ASR_1_7B_NPU,
    writer: None,
    note: None,
};

static QWEN3_ASR_1_7B_Q4_K_M: ModelSpec = ModelSpec {
    id: "qwen3-asr-1.7b-q4_k_m",
    name: "Qwen3-ASR 1.7B",
    label: None,
    params: 2_038_078_608,
    quant: "Q4_K_M",
    repo: "handy-computer/Qwen3-ASR-1.7B-gguf",
    revision: "0e0a596e3959c3f3f2ab7d443a5b6f0f4a4bba6f",
    file_name: "Qwen3-ASR-1.7B-Q4_K_M.gguf",
    remote_name: None,
    size_bytes: 1_319_830_496,
    sha256: "b7afe3674f653fa84f712ed2440353c6e7cf7f93697fef76b05a26538b24844e",
    memory_bytes: 2027 * MIB,
    error_rate: 2.67,
    seconds_per_minute: None,
    card: "Qwen/Qwen3-ASR-1.7B",
    word_timestamps: false,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &QWEN3_ASR_1_7B_NPU,
    writer: None,
    note: None,
};

static QWEN3_ASR_0_6B_Q8_0: ModelSpec = ModelSpec {
    id: "qwen3-asr-0.6b-q8_0",
    name: "Qwen3-ASR 0.6B",
    label: None,
    params: 782_452_240,
    quant: "Q8_0",
    repo: "handy-computer/Qwen3-ASR-0.6B-gguf",
    revision: "7e7c69a577fa2725dfedbe34b5e999336e30a19b",
    file_name: "Qwen3-ASR-0.6B-Q8_0.gguf",
    remote_name: None,
    size_bytes: 850_423_456,
    sha256: "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8",
    memory_bytes: 1543 * MIB,
    error_rate: 3.28,
    seconds_per_minute: Some(Seconds { cpu: 4.4, npu: 4.2 }),
    card: "Qwen/Qwen3-ASR-0.6B",
    word_timestamps: false,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &QWEN3_ASR_0_6B_NPU,
    writer: None,
    note: None,
};

static WHISPER_LARGE_V3_TURBO_Q8_0: ModelSpec = ModelSpec {
    id: "whisper-large-v3-turbo-q8_0",
    name: "Whisper large-v3-turbo",
    label: None,
    params: 808_904_208,
    quant: "Q8_0",
    repo: "handy-computer/whisper-large-v3-turbo-gguf",
    revision: "18ada752005f5fddef499256f9a458d0b37a203a",
    file_name: "whisper-large-v3-turbo-Q8_0.gguf",
    remote_name: None,
    size_bytes: 886_381_728,
    sha256: "257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220",
    memory_bytes: 1151 * MIB,
    // 모델 카드에 없어 whisper-large-v3의 값을 쓴다.
    error_rate: 2.69,
    seconds_per_minute: Some(Seconds { cpu: 12.1, npu: 2.0 }),
    card: "openai/whisper-large-v3-turbo",
    word_timestamps: false,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: true,
    npus: &WHISPER_NPU,
    writer: None,
    note: None,
};

/// 한국어만 받아쓴다. gzip으로 압축된 파일을 그대로 두고 열 때마다 메모리에서 푼다.
static TINYASR_KO: ModelSpec = ModelSpec {
    id: "tinyasr-ko",
    name: "TinyASR",
    label: Some(say::home::tiny_korean),
    params: 65_446_433,
    quant: "INT4",
    repo: "TelegramMessenger/TinyASR",
    revision: "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239",
    file_name: "tinyasr-ko.tzf.gz",
    remote_name: Some("models/ko.tzf.gz"),
    size_bytes: 37_771_646,
    sha256: "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0",
    memory_bytes: 0,
    error_rate: 0.0,
    seconds_per_minute: None,
    card: "TelegramMessenger/TinyASR",
    word_timestamps: true,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &[],
    writer: None,
    note: Some(say::home::tiny_note),
};

/// 영어만 받아쓴다. 파일에는 러시아어와 우크라이나어도 있지만 쓰지 않는다.
static TINYASR_EN: ModelSpec = ModelSpec {
    id: "tinyasr-en",
    name: "TinyASR",
    label: Some(say::home::tiny_english),
    params: 63_260_574,
    quant: "INT4",
    repo: "TelegramMessenger/TinyASR",
    revision: "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239",
    file_name: "tinyasr-en-ru-uk.tzf.gz",
    remote_name: Some("models/en-ru-uk.tzf.gz"),
    size_bytes: 33_400_935,
    sha256: "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53",
    memory_bytes: 0,
    error_rate: 0.0,
    seconds_per_minute: None,
    card: "TelegramMessenger/TinyASR",
    word_timestamps: true,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &[],
    writer: None,
    note: Some(say::home::tiny_english_note),
};

static NEMOTRON_3_DIARIZATION_Q8_0: ModelSpec = ModelSpec {
    id: "nemotron-3-diarization-q8_0",
    name: "Nemotron 3 Diarization",
    label: None,
    params: 99_259_800,
    quant: "Q8_0",
    repo: "handy-computer/Nemotron-3-Diarization-gguf",
    revision: "dfb4385f5adcd8a108821404b787dbf3835b4590",
    file_name: "Nemotron-3-Diarization-Q8_0.gguf",
    remote_name: None,
    size_bytes: 108_664_384,
    sha256: "8bb6dbb3de10c94f2b413e83e0219f6a7c4a86e3a9be3074e2b46e17b9770028",
    memory_bytes: 0,
    error_rate: 0.0,
    seconds_per_minute: None,
    card: "nvidia/Nemotron-3-Diarization",
    word_timestamps: false,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &[],
    writer: None,
    note: None,
};

static GEMMA4_E2B: ModelSpec = ModelSpec {
    id: "gemma-4-e2b-q4_0",
    name: "Gemma 4 E2B",
    label: None,
    params: 4_628_569_635,
    quant: "Q4_0",
    repo: "google/gemma-4-E2B-it-qat-q4_0-gguf",
    revision: "675cff42a74c774d6cb76f76d8eacb49b48c9b93",
    file_name: "gemma-4-E2B_q4_0-it.gguf",
    remote_name: None,
    size_bytes: 3_349_516_256,
    sha256: "fa401b55b07ee70a54c6dae3903c783a6e65064312529ea57175cb5f8dec6634",
    memory_bytes: 0,
    error_rate: 0.0,
    seconds_per_minute: None,
    card: "google/gemma-4-E2B-it",
    word_timestamps: false,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &[],
    writer: Some(&WriterSpec {
        kind: Writer::Gemma4,
        working_bytes: 1666 * MIB,
        bundle_bytes: 2_627_290_681,
        rough_bytes: 0,
        license: License {
            name: "Apache 2.0",
            terms: models::apache_terms,
            url: "https://ai.google.dev/gemma/docs/gemma_4_license",
        },
    }),
    note: None,
};

static LFM3_1_7B: ModelSpec = ModelSpec {
    id: "lfm3-1.7b-q4_0",
    name: "LFM3 1.7B",
    label: None,
    params: 1_728_801_600,
    quant: "Q4_0",
    repo: "LiquidAI/LFM3-1.7B-GGUF",
    revision: "cd0c74c575b5c416f3011b5b4c298077f26ca8c2",
    file_name: "LFM3-1.7B-QAD-Q4_0.gguf",
    remote_name: None,
    size_bytes: 1_049_615_680,
    sha256: "43a7d09a0e9cba91b63eb7052488b9564569bddfd65754d2e426465e572a7452",
    memory_bytes: 0,
    error_rate: 0.0,
    seconds_per_minute: None,
    card: "LiquidAI/LFM3-1.7B",
    word_timestamps: false,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &[],
    writer: Some(&WriterSpec {
        kind: Writer::Lfm3,
        working_bytes: 1194 * MIB,
        bundle_bytes: 1_113_122_695,
        rough_bytes: 0,
        license: License {
            name: "LFM Open License v1.0",
            terms: models::revenue_terms,
            url: "https://huggingface.co/LiquidAI/LFM3-1.7B/blob/main/LICENSE",
        },
    }),
    note: None,
};

static QWEN3_1_7B: ModelSpec = ModelSpec {
    id: "qwen3-1.7b-q4_k_m",
    name: "Qwen3 1.7B",
    label: None,
    params: 1_720_574_976,
    quant: "Q4_K_M",
    repo: "unsloth/Qwen3-1.7B-GGUF",
    revision: "d7f544eead698dbd1f15126ef60b45a1e1933222",
    file_name: "Qwen3-1.7B-Q4_K_M.gguf",
    remote_name: None,
    size_bytes: 1_107_409_472,
    sha256: "b139949c5bd74937ad8ed8c8cf3d9ffb1e99c866c823204dc42c0d91fa181897",
    memory_bytes: 0,
    error_rate: 0.0,
    seconds_per_minute: None,
    card: "Qwen/Qwen3-1.7B",
    word_timestamps: false,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &[],
    writer: Some(&WriterSpec {
        kind: Writer::Qwen3,
        working_bytes: 1339 * MIB,
        bundle_bytes: 1_346_333_534,
        rough_bytes: 0,
        license: License {
            name: "Apache 2.0",
            terms: models::apache_terms,
            url: "https://huggingface.co/Qwen/Qwen3-1.7B/blob/main/LICENSE",
        },
    }),
    note: None,
};

static RAON1_NANO: ModelSpec = ModelSpec {
    id: "raon-1-nano-q4_k_m",
    name: "Raon-1 nano",
    label: None,
    params: 3_130_811_440,
    quant: "Q4_K_M",
    repo: "KRAFTON/Raon-1-nano-gguf",
    revision: "680b8f82004a5de0a0726c8611739baeb20bea3a",
    file_name: "raon-1-nano-Q4_K_M.gguf",
    remote_name: None,
    size_bytes: 2_082_677_632,
    sha256: "90e9ea83613626457c1249bb85e8d8471dd8874e62b4fa707d40c96737d764b6",
    memory_bytes: 0,
    error_rate: 0.0,
    seconds_per_minute: None,
    card: "KRAFTON/Raon-1-nano",
    word_timestamps: false,
    language_scores: false,
    language_split: false,
    hangul_english: false,
    fixed_cost: false,
    npus: &[],
    writer: Some(&WriterSpec {
        kind: Writer::Raon1,
        working_bytes: 1182 * MIB,
        bundle_bytes: 2_305_225_582,
        rough_bytes: 225_541_312,
        license: License {
            name: "Apache 2.0",
            terms: models::apache_terms,
            url: "https://huggingface.co/KRAFTON/Raon-1-nano-gguf/blob/main/LICENSE",
        },
    }),
    note: None,
};

/// 전사 모델.
pub static ALL: [Model; 9] = [
    Model(&COHERE_NANO_Q8_0),
    Model(&COHERE_Q8_0),
    Model(&COHERE_Q4_K_M),
    Model(&QWEN3_ASR_1_7B_Q8_0),
    Model(&QWEN3_ASR_1_7B_Q4_K_M),
    Model(&QWEN3_ASR_0_6B_Q8_0),
    Model(&WHISPER_LARGE_V3_TURBO_Q8_0),
    Model(&TINYASR_KO),
    Model(&TINYASR_EN),
];

/// 처음 쓰는 모델. Galaxy S25에서 가장 빠르고 에너지를 가장 적게 쓰며, 정렬 모델로도 쓰는 가장 작은 모델이다.
pub const DEFAULT: Model = Model(&COHERE_NANO_Q8_0);

/// 말이 끝난 글을 확정하는 데 권하는 모델. 가장 정확한 둘 가운데 파일이 작은 것이다.
pub const ACCURATE: Model = Model(&COHERE_Q4_K_M);

/// 단어 타임스탬프를 직접 내지 못하는 모델의 전사 결과를 음성에 맞춰 정렬하는 모델.
/// Cohere Transcribe 2 계열 가운데 가장 작은 것을 쓴다.
pub const ALIGNER: Model = Model(&COHERE_NANO_Q8_0);

/// 화자 구분 모델. 전사 모델이 아니므로 [`ALL`]에는 넣지 않는다.
/// NVIDIA Nemotron 3 Diarization(OpenMDW License 1.1)의 변환본이다.
pub const DIARIZER: Model = Model(&NEMOTRON_3_DIARIZATION_Q8_0);

/// 말로 시킨 대로 글을 고치는 언어 모델. 엔진이 실행할 수 있는 것만 둔다.
pub static WRITERS: [Model; 4] = [DEFAULT_WRITER, Model(&LFM3_1_7B), Model(&QWEN3_1_7B), Model(&RAON1_NANO)];

/// 처음 권하는 언어 모델. 네 모델 가운데 지시를 가장 잘 따르고, 생각하지 않아도 되어 답이 빠르다.
pub const DEFAULT_WRITER: Model = Model(&GEMMA4_E2B);

/// 목록에 있는 모든 모델.
pub fn every() -> impl Iterator<Item = Model> {
    ALL.into_iter().chain([DIARIZER]).chain(WRITERS)
}

/// [`DIARIZER`]가 구분할 수 있는 화자 수.
pub const DIARIZER_MAX_SPEAKERS: usize = 8;

/// 받아쓰기 언어. `code`가 `None`이면 [`HEARD`](crate::language::HEARD) 가운데서 자동으로 정한다.
#[derive(Clone, Copy, Debug)]
pub struct Language {
    pub code: Option<&'static str>,
    /// 그 언어로 적은 이름. 저절로 정하는 것이면 비어 있다.
    name: &'static str,
}

impl Language {
    pub fn label(&self) -> &'static str {
        if self.code.is_none() { terms::korean_and_english() } else { self.name }
    }

    /// 좁은 자리에 적는 이름.
    pub fn short(&self) -> &'static str {
        if self.code.is_none() { terms::korean_and_english_short() } else { self.name }
    }
}

const fn language(code: &'static str, name: &'static str) -> Language {
    Language { code: Some(code), name }
}

/// 한 언어만 받아쓰는 TinyASR을 빼고, 목록에 있는 모델이 모두 지원하는 언어만 둔다.
pub static LANGUAGES: [Language; 15] = [
    Language { code: None, name: "" },
    language("ko", "한국어"),
    language("en", "English"),
    language("ja", "日本語"),
    language("zh", "中文"),
    language("es", "Español"),
    language("fr", "Français"),
    language("de", "Deutsch"),
    language("it", "Italiano"),
    language("pt", "Português"),
    language("nl", "Nederlands"),
    language("pl", "Polski"),
    language("el", "Ελληνικά"),
    language("vi", "Tiếng Việt"),
    language("ar", "العربية"),
];

pub fn spoken(code: Option<&str>) -> &'static Language {
    LANGUAGES.iter().find(|language| language.code == code).unwrap_or(&LANGUAGES[1])
}

pub fn language_label(code: Option<&str>) -> &'static str {
    spoken(code).label()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::say::Locale;

    #[test]
    fn only_models_with_language_scores_split_a_segment() {
        assert!(ALL.iter().all(|model| model.language_scores || !model.language_split));
        assert!(DEFAULT.language_split);
    }

    #[test]
    fn ids_and_files_are_unique() {
        let models: Vec<Model> = every().collect();
        let ids: HashSet<&str> = models.iter().map(|m| m.id).collect();
        let files: HashSet<&str> = models.iter().map(|m| m.file_name).collect();
        assert_eq!((ids.len(), files.len()), (models.len(), models.len()));
        assert!(models.iter().all(|m| m.sha256.len() == 64 && m.size_bytes > 0));
        // 이름으로 된 branch는 가리키는 파일이 바뀔 수 있다.
        let gemma = Model::writer_by_id("gemma-4-e2b-q4_0").unwrap().origin();
        assert_eq!((gemma[0], gemma[1], gemma[31]), (0xfa, 0x40, 0x34));
        let is_commit = |m: &Model| m.revision.len() == 40 && m.revision.bytes().all(|b| b.is_ascii_hexdigit());
        assert!(models.iter().all(is_commit));
    }

    #[test]
    fn a_model_is_serialized_as_its_id() {
        let json = serde_json::to_string(&ALIGNER).unwrap();
        assert_eq!(json, "\"nano-q8_0\"");
        assert_eq!(serde_json::from_str::<Model>(&json).unwrap(), ALIGNER);
        assert!(serde_json::from_str::<Model>("\"nope\"").is_err());
    }

    #[test]
    fn urls_point_to_the_converted_file_and_the_original_card() {
        let model = Model::by_id("2b-q8_0").unwrap();
        assert_eq!(
            model.url(),
            "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/\
             c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q8_0.gguf",
        );
        assert_eq!(model.card_url(), "https://huggingface.co/CohereLabs/cohere-transcribe-2.0");
        assert_eq!(
            Model::by_id("tinyasr-ko").unwrap().url(),
            "https://huggingface.co/TelegramMessenger/TinyASR/resolve/\
             0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models/ko.tzf.gz",
        );
        assert_eq!(
            DEFAULT_WRITER.url(),
            "https://huggingface.co/google/gemma-4-E2B-it-qat-q4_0-gguf/resolve/\
             675cff42a74c774d6cb76f76d8eacb49b48c9b93/gemma-4-E2B_q4_0-it.gguf",
        );
    }

    #[test]
    fn a_model_of_one_language_is_named_in_the_language_of_the_screen() {
        let model = Model::by_id("tinyasr-ko").unwrap();
        let titles = Locale::ALL.map(|locale| say::within(locale, || model.title()));
        assert_eq!(titles, ["TinyASR 한국어 INT4", "TinyASR Korean INT4", "TinyASR 韓国語 INT4", "TinyASR 韩语 INT4"]);
        assert_eq!(DEFAULT.label(), DEFAULT.name);
    }

    #[test]
    fn a_model_is_found_only_among_its_kind() {
        assert!(WRITERS.iter().all(|model| model.writer.is_some()));
        assert!(ALL.iter().all(|model| model.writer.is_none()));
        assert_eq!(Model::writer_by_id(DEFAULT_WRITER.id), Some(DEFAULT_WRITER));
        assert_eq!(Model::by_id(DEFAULT_WRITER.id), Some(DEFAULT_WRITER));
        assert_eq!(Model::transcriber_by_id(DEFAULT_WRITER.id), None);
        assert_eq!(Model::writer_by_id(DEFAULT.id), None);
    }

    #[test]
    fn npu_files_are_pinned_and_the_one_that_is_looked_for_comes_last() {
        for npu in ALL.iter().flat_map(|model| model.npus).filter(|npu| npu.can_download()) {
            assert_eq!(npu.download.last().unwrap().name, npu.file_name);
            for file in npu.download {
                assert!(file.sha256.len() == 64 && file.size_bytes > 0, "{}", file.url);
                if let Some((_, path)) = file.url.split_once("/resolve/") {
                    let (revision, path) = path.split_once('/').unwrap();
                    assert!(revision.len() == 40 && revision.bytes().all(|b| b.is_ascii_hexdigit()), "{}", file.url);
                    let soc = if npu.hexagon == HEXAGON_V75 { "sm8650-v75" } else { "sm8750-v79" };
                    let folder = npu.dir_name.trim_end_matches("-v75");
                    assert_eq!(path, format!("{soc}/{folder}/{}", file.name));
                }
            }
        }
    }

    #[test]
    fn each_generation_of_the_npu_has_its_own_folder() {
        let mut folders = std::collections::HashMap::new();
        for model in ALL {
            for npu in model.npus {
                assert_eq!(model.npu(npu.hexagon), Some(npu), "{} has two files for one generation", model.id);
                assert_eq!(*folders.entry(npu.dir_name).or_insert(npu.hexagon), npu.hexagon, "{}", npu.dir_name);
            }
            // Galaxy S25에서 쓰는 폴더는 이미 받은 파일이 있으므로 바꾸지 않는다.
            assert_eq!(model.npu(HEXAGON_V79).is_some(), !model.npus.is_empty(), "{}", model.id);
            assert!(model.npu(HEXAGON_V79).is_none_or(|npu| npu.dir_name.ends_with("-npu")), "{}", model.id);
            assert_eq!(model.npu(0), None);
        }
        assert!(Model::by_id("nano-q8_0").unwrap().npu(HEXAGON_V75).is_some());
    }

    #[test]
    fn models_that_differ_only_in_quantization_share_the_npu_encoder() {
        let npu = |id| Model::by_id(id).unwrap().npus;
        assert_eq!(npu("2b-q8_0"), npu("2b-q4_k_m"));
        assert_eq!(npu("qwen3-asr-1.7b-q8_0"), npu("qwen3-asr-1.7b-q4_k_m"));
        assert_ne!(npu("2b-q8_0"), npu("nano-q8_0"));
    }

    #[test]
    fn a_writer_that_is_read_from_its_file_needs_less_room() {
        for writer in WRITERS.map(|model| model.writer.unwrap()) {
            assert_eq!(writer.needed_bytes(false), writer.working_bytes);
            assert_eq!(writer.needed_bytes(true), writer.working_bytes / 2);
        }
    }

    #[test]
    fn an_unknown_language_shows_the_default() {
        assert_eq!(language_label(None), "자동(한국어와 영어)");
        assert_eq!(language_label(Some("en")), "English");
        assert_eq!(language_label(Some("xx")), "한국어");
    }
}
