//! 받아쓰기 엔진.
//!
//! Cohere Transcribe 2는 verbatim-nn이, 나머지 모델은 transcribe.cpp가 실행한다. NPU를 쓰는 QNN도 감싸고, 그 위에서 마이크 입력을 구간으로 나누어 전사한다.
//! [`runtime::init`]을 가장 먼저 불러야 한다.

pub mod asr;
mod background;
pub mod check;
mod cpp;
pub mod diarizer;
pub mod followup;
pub mod log;
pub mod npu;
pub mod runtime;
pub mod samples;
pub mod session;
mod sys;
pub mod vad;
pub mod worker;

use std::{ffi::CString, path::Path};

/// 오류는 화면과 로그에 그대로 적는 글이다.
pub type Result<T> = std::result::Result<T, String>;

fn path_text(path: &Path) -> Result<CString> {
    let text = path.to_str().ok_or_else(|| format!("the path is not UTF-8: {}", path.display()))?;
    CString::new(text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod testing {
    use std::{env, fs, path::PathBuf, sync::LazyLock};

    use crate::vad;

    /// VAD 모델을 풀어 놓은 임시 파일.
    pub fn vad_model() -> PathBuf {
        static PATH: LazyLock<PathBuf> = LazyLock::new(|| {
            let path = env::temp_dir().join(format!("verbatim-test-{}-{}", std::process::id(), vad::MODEL_FILE));
            fs::write(&path, vad::MODEL).unwrap();
            path
        });
        PATH.clone()
    }
}
