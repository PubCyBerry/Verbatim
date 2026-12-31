//! 모델을 실행하는 장치.

use serde::{Deserialize, Serialize};

/// 모델의 연산을 실행하는 장치.
///
/// NPU는 모델의 encoder만 실행하고 나머지는 CPU가 실행한다. NPU와 NPU용 encoder가 있으면 NPU를 쓰고, 없으면 CPU를 쓴다. GPU는 PC에만 있고
/// 모델 전체를 실행한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    Cpu,
    Npu,
    Gpu,
}

impl Device {
    pub const ALL: [Self; 3] = [Self::Cpu, Self::Npu, Self::Gpu];

    /// 자동 시험의 device 값으로 쓰는 이름.
    pub fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Npu => "npu",
            Self::Gpu => "gpu",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|device| device.key() == key)
    }

    /// 화면과 로그에 적는 이름.
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Npu => "NPU",
            Self::Gpu => "GPU",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_is_found_by_its_key() {
        assert!(Device::ALL.into_iter().all(|device| Device::from_key(device.key()) == Some(device)));
        assert_eq!(Device::from_key("vulkan"), None);
    }
}
