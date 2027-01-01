//! PC에 있는 GPU를 찾고 모델을 올린다. Windows에서만 된다.

use std::path::Path;

use verbatim_nn::cohere::External;

/// 모델을 실행할 수 있는 GPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gpu {
    /// 앱을 다시 켜도 같은 GPU를 가리키는 이름. 설정에 저장한다.
    pub id: String,
    /// 화면에 적는 이름.
    pub name: String,
    /// 드라이버의 버전. [`check::run`](crate::check::run)의 결과는 `id`와 이것이 같을 때만 믿는다.
    pub driver: String,
    /// CPU와 메모리를 함께 쓰는지 여부.
    pub integrated: bool,
    /// GPU에만 달린 메모리의 바이트 수.
    pub memory: u64,
}

/// 설정에서 고른 실행 장치.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice<'a> {
    /// 빠를 것으로 보이는 장치를 고른다.
    Auto,
    Cpu,
    /// 이 `id`의 GPU.
    Gpu(&'a str),
}

impl<'a> Choice<'a> {
    /// 설정에 저장한 글자. 비어 있으면 자동이다.
    pub fn from_key(key: &'a str) -> Self {
        match key {
            "" | "auto" => Self::Auto,
            "cpu" => Self::Cpu,
            id => Self::Gpu(id),
        }
    }

    pub fn key(self) -> &'a str {
        match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::Gpu(id) => id,
        }
    }

    /// 크기가 `model`바이트인 모델을 실행할 GPU. `None`이면 CPU에서 실행한다. 고른 GPU가 없어졌으면 CPU다.
    ///
    /// 자동은 메모리가 넉넉한 외장 GPU만 고른다. 내장 GPU가 CPU보다 빠른지는 재지 못했다.
    pub fn pick(self, gpus: &[Gpu], model: u64) -> Option<&Gpu> {
        match self {
            Self::Cpu => None,
            Self::Gpu(id) => gpus.iter().find(|gpu| gpu.id == id),
            Self::Auto => {
                let fits = |gpu: &&Gpu| !gpu.integrated && gpu.memory >= model.saturating_add(SPARE);
                gpus.iter().filter(fits).max_by_key(|gpu| gpu.memory)
            }
        }
    }
}

/// 자동으로 고를 때 모델 말고도 남아 있어야 하는 그래픽 메모리. 계산에 쓰는 것과 다른 프로그램의 몫이다.
pub const SPARE: u64 = 2 << 30;

/// Gemma 4 E2B가 쓰는 그래픽 메모리의 바이트 수. 층마다의 embedding은 파일에서 읽으므로 파일보다 작다. RTX A6000에서 잰 1.7 GB를 올림했다.
pub const WRITER_BYTES: u64 = 1_800_000_000;

/// 언어 모델도 GPU로 열지 여부. `room`은 [`room`]이 돌려준 값이고, 알 수 없으면 `None`이다.
///
/// 음성 모델을 올린 직후, 쉬기 전에 잰 값을 넘긴다. 음성 모델이 `trim`으로 내놓은 가중치는 사용량에서 빠지므로, 그 뒤에 재면 둘 다
/// 올릴 수 없는 GPU에서도 자리가 있는 것으로 나온다.
///
/// 음성 모델이 먼저다. 언어 모델은 자리가 남을 때만 올리고, 모자라거나 알 수 없으면 CPU로 연다.
pub fn fits_writer(room: Option<u64>) -> bool {
    room.is_some_and(|room| room >= WRITER_BYTES + SPARE)
}

/// 모델을 실행할 수 있는 GPU를 찾는다. GPU마다 장치를 열어 보므로 0.4초쯤 걸릴 수 있다.
#[cfg(windows)]
pub fn list() -> crate::Result<Vec<Gpu>> {
    let found = verbatim_nn::gpu::adapters().map_err(|e| e.to_string())?;
    let gpus = found.into_iter().map(|adapter| Gpu {
        id: adapter.id,
        name: adapter.name,
        driver: adapter.driver,
        integrated: adapter.integrated,
        memory: adapter.memory,
    });
    Ok(gpus.collect())
}

#[cfg(not(windows))]
pub fn list() -> crate::Result<Vec<Gpu>> {
    Ok(Vec::new())
}

/// 이 `id`의 GPU에 남은 그래픽 메모리의 바이트 수. 다른 프로그램이 쓰는 것을 뺀 값이다. 처음 부를 때는 1초 가까이 걸릴 수 있다.
///
/// 다른 프로그램이 쓰는 양을 알 수 없으면 오류다. Windows는 메모리가 모자라도 일반 메모리로 밀어내며 올리므로, 그때는 자동으로 고르지
/// 않는다.
///
/// 자동으로 고른 GPU에 이것이 모델의 크기와 [`SPARE`]를 더한 것보다 적으면 CPU로 여는 편이 낫다.
#[cfg(windows)]
pub fn room(id: &str) -> crate::Result<u64> {
    let room = verbatim_nn::gpu::room(id).map_err(|e| e.to_string())?;
    room.ok_or_else(|| "the chosen GPU is not there".to_owned())
}

#[cfg(not(windows))]
pub fn room(_id: &str) -> crate::Result<u64> {
    Err("GPUs are only used on Windows".to_owned())
}

#[cfg(windows)]
pub(crate) fn load(id: &str, model: &Path, threads: usize) -> verbatim_nn::Result<External> {
    use verbatim_nn::{
        cohere::load_on_gpu,
        gguf::Gguf,
        gpu::{D3d12, find},
        kernels::Pool,
    };
    let adapter = find(id)?.ok_or("the chosen GPU is not there")?;
    load_on_gpu(|| D3d12::new(&adapter), &Gguf::open(model)?, &mut Pool::new(threads))
}

#[cfg(not(windows))]
pub(crate) fn load(_id: &str, _model: &Path, _threads: usize) -> verbatim_nn::Result<External> {
    Err("GPUs are only used on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(id: &str, integrated: bool, gigabytes: u64) -> Gpu {
        let id = id.to_owned();
        Gpu { name: id.clone(), id, driver: String::new(), integrated, memory: gigabytes << 30 }
    }

    #[test]
    fn auto_picks_the_largest_discrete_gpu_that_fits() {
        let gpus = [gpu("in", true, 64), gpu("small", false, 4), gpu("large", false, 24), gpu("middle", false, 8)];
        let pick = |choice: Choice, model: u64| choice.pick(&gpus, model << 30).map(|gpu| gpu.id.clone());
        assert_eq!(pick(Choice::Auto, 2).as_deref(), Some("large"));
        assert_eq!(Choice::Auto.pick(&gpus[..2], 2 << 30).map(|gpu| &*gpu.id), Some("small"));
        // 메모리가 모자라거나 내장 GPU뿐이면 CPU다.
        assert_eq!(Choice::Auto.pick(&gpus[..2], 3 << 30), None);
        assert_eq!(Choice::Auto.pick(&gpus[..1], 1), None);
        assert_eq!(Choice::Auto.pick(&gpus, u64::MAX), None);
        // 손으로 고른 것은 그대로 쓰고, 없어졌으면 CPU다.
        assert_eq!(pick(Choice::Gpu("in"), 2).as_deref(), Some("in"));
        assert_eq!(pick(Choice::Gpu("gone"), 2), None);
        assert_eq!(pick(Choice::Cpu, 2), None);
    }

    #[test]
    fn the_writer_goes_to_the_gpu_only_when_there_is_room_after_the_speech_model() {
        // 그래픽 메모리에서 화면이 쓰는 0.7 GB와 음성 모델 2.6 GB를 뺀다.
        let left = |gigabytes: u64| (gigabytes << 30) - 3_300_000_000;
        assert!(fits_writer(Some(left(8))) && fits_writer(Some(left(24))));
        assert!(!fits_writer(Some(left(6))) && !fits_writer(None));
    }

    #[test]
    fn a_choice_is_stored_as_text() {
        for key in ["auto", "cpu", "10de-2230-145910de"] {
            assert_eq!(Choice::from_key(key).key(), key);
        }
        assert_eq!(Choice::from_key(""), Choice::Auto);
    }
}
