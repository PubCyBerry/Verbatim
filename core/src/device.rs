//! 모델을 실행하는 장치.

use serde::{Deserialize, Serialize};

/// CPU를 가리키는 장치 식별자. CPU는 항상 쓸 수 있으므로 장치 목록에 넣지 않는다.
pub const CPU_ID: &str = "cpu";

/// 모델의 연산을 실행하는 백엔드.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Cpu,
    Vulkan,
    OpenCl,
    Npu,
}

impl Backend {
    /// GPU를 쓰는 백엔드.
    pub const GPUS: [Self; 2] = [Self::Vulkan, Self::OpenCl];

    /// 자동 시험의 device 값으로 쓰는 이름.
    pub fn key(self) -> &'static str {
        match self {
            Self::Cpu => CPU_ID,
            Self::Vulkan => "vulkan",
            Self::OpenCl => "opencl",
            Self::Npu => "npu",
        }
    }

    /// 화면에 적는 이름.
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Vulkan => "Vulkan",
            Self::OpenCl => "OpenCL",
            Self::Npu => "NPU",
        }
    }
}

/// 백엔드 이름을 쉼표로 이어 적는다.
pub fn labels<'a>(backends: impl IntoIterator<Item = &'a Backend>) -> String {
    backends.into_iter().map(|b| b.label()).collect::<Vec<_>>().join(", ")
}

/// 모델을 실행할 수 있는 GPU 장치나 NPU 하나.
///
/// GPU에는 모델 전체를 올린다. NPU는 모델의 encoder만 실행하고 나머지는 CPU가 실행한다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputeDevice {
    /// 설정에 저장하는 식별자. 런타임이 장치를 등록하는 순서가 바뀌어도 같은 장치를 가리킨다.
    pub id: String,
    pub backend: Backend,
    /// 백엔드가 붙인 장치 이름. 예: "Vulkan0", "GPUOpenCL", "QNN"
    pub name: String,
    /// 드라이버가 알려 준 장치 이름. 예: "Adreno (TM) 830", "Hexagon HTP v79"
    pub description: String,
    pub memory_bytes: u64,
}

impl ComputeDevice {
    /// 런타임에 등록된 장치. 앱이 쓰는 GPU 백엔드가 아니면 `None`.
    ///
    /// `kind`는 런타임이 분류한 종류다. Vulkan은 "vulkan"이지만 OpenCL은 "gpu"로만 알려 주므로 이름으로 가려낸다.
    pub fn gpu(kind: &str, name: &str, description: &str, memory_bytes: u64) -> Option<Self> {
        let backend = if name.contains("OpenCL") {
            Backend::OpenCl
        } else if kind == "vulkan" {
            Backend::Vulkan
        } else {
            return None;
        };
        Some(Self {
            id: format!("{kind}:{name}"),
            backend,
            name: name.to_owned(),
            description: description.to_owned(),
            memory_bytes,
        })
    }

    /// Qualcomm QNN으로 쓰는 NPU. `description`은 QNN이 알려 준 NPU 이름.
    pub fn npu(description: String) -> Self {
        Self { id: "npu:QNN".to_owned(), backend: Backend::Npu, name: "QNN".to_owned(), description, memory_bytes: 0 }
    }

    pub fn is_npu(&self) -> bool {
        self.backend == Backend::Npu
    }

    /// 화면에 적는 장치 이름. 예: "GPU (Vulkan)", "NPU (QNN)"
    pub fn title(&self) -> String {
        if self.is_npu() { format!("NPU ({})", self.name) } else { format!("GPU ({})", self.backend.label()) }
    }

    /// 식별자나 백엔드 이름이 `key`인지 여부.
    pub fn matches(&self, key: &str) -> bool {
        self.id == key || self.backend.key() == key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vulkan_device_is_titled_by_its_backend() {
        let device = ComputeDevice::gpu("vulkan", "Vulkan0", "Adreno (TM) 830", 17_126_031_360).unwrap();
        assert_eq!(device.id, "vulkan:Vulkan0");
        assert_eq!(device.backend, Backend::Vulkan);
        assert_eq!(device.title(), "GPU (Vulkan)");
        assert!(!device.is_npu());
    }

    #[test]
    fn an_opencl_device_is_recognised_by_its_name() {
        let device = ComputeDevice::gpu("gpu", "GPUOpenCL", "QUALCOMM Adreno(TM) 830", 0).unwrap();
        assert_eq!(device.id, "gpu:GPUOpenCL");
        assert_eq!(device.backend, Backend::OpenCl);
        assert_eq!(device.title(), "GPU (OpenCL)");
    }

    #[test]
    fn the_npu_is_a_device_outside_the_runtime_list() {
        let device = ComputeDevice::npu("Hexagon HTP v79".to_owned());
        assert_eq!(device.id, "npu:QNN");
        assert_eq!(device.title(), "NPU (QNN)");
        assert!(device.is_npu());
    }

    #[test]
    fn a_device_is_found_by_its_id_or_backend() {
        let device = ComputeDevice::gpu("gpu", "GPUOpenCL", "", 0).unwrap();
        assert!(device.matches("gpu:GPUOpenCL"));
        assert!(device.matches("opencl"));
        assert!(!device.matches("vulkan"));
    }

    #[test]
    fn other_kinds_are_skipped() {
        assert_eq!(ComputeDevice::gpu("cpu", "CPU", "CPU", 0), None);
        assert_eq!(ComputeDevice::gpu("metal", "Metal", "", 0), None);
    }

    #[test]
    fn labels_are_joined() {
        assert_eq!(labels(&Backend::GPUS), "Vulkan, OpenCL");
    }
}
