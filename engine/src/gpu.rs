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
const SPARE: u64 = 2 << 30;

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

#[cfg(windows)]
pub(crate) fn load(id: &str, model: &Path, threads: usize) -> verbatim_nn::Result<External> {
    use verbatim_nn::{
        cohere::load_on_gpu,
        gguf::Gguf,
        gpu::{D3d12, adapters},
        kernels::Pool,
    };
    let adapter = adapters()?.into_iter().find(|adapter| adapter.id == id).ok_or("the chosen GPU is not there")?;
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
    fn a_choice_is_stored_as_text() {
        for key in ["auto", "cpu", "10de-2230-145910de"] {
            assert_eq!(Choice::from_key(key).key(), key);
        }
        assert_eq!(Choice::from_key(""), Choice::Auto);
    }
}
