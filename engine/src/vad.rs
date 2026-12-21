//! 음성 구간을 찾는 VAD 모델(Silero VAD).

use std::{
    path::Path,
    ptr::{self, NonNull},
    slice,
};

use crate::{
    Result, path_text,
    runtime::{check, init_struct},
    sys,
};

/// 앱에 넣은 모델 파일(GGUF). 런타임이 파일만 읽을 수 있으므로 앱이 저장소에 풀어 놓고 연다.
pub const MODEL: &[u8] = include_bytes!("../assets/silero-vad-v6.2-F32.gguf");
pub const MODEL_FILE: &str = "silero-vad-v6.2-F32.gguf";

/// 16 kHz mono 음성을 임의의 크기로 넣으면 프레임마다 음성 확률을 하나씩 낸다.
pub struct Vad {
    model: NonNull<sys::transcribe_model>,
    session: NonNull<sys::transcribe_vad_session>,
    frame_samples: usize,
}

// SAFETY: 세션은 한 번에 한 스레드에서만 쓰면 되고, 모든 호출이 &mut self를 거친다.
unsafe impl Send for Vad {}

impl Vad {
    pub fn open(path: &Path) -> Result<Self> {
        let model = open_model(path).map_err(|e| format!("VAD model load failed: {e}"))?;
        let mut info = init_struct(sys::transcribe_vad_info_init);
        let mut params = init_struct(sys::transcribe_vad_session_params_init);
        params.n_threads = 1;
        let mut session = ptr::null_mut();
        // SAFETY: model은 방금 연 모델이고 나머지 인자는 호출이 끝날 때까지 살아 있다.
        let opened = unsafe {
            check(sys::transcribe_vad_get_info(model.as_ptr(), &mut info))
                .and_then(|()| check(sys::transcribe_vad_session_init(model.as_ptr(), &params, &mut session)))
        };
        match (opened, NonNull::new(session)) {
            (Ok(()), Some(session)) => Ok(Self { model, session, frame_samples: info.frame_samples as usize }),
            (opened, _) => {
                // SAFETY: 세션을 만들지 못했으므로 모델을 쓰는 곳이 없다.
                unsafe { sys::transcribe_model_free(model.as_ptr()) };
                Err(format!("VAD session init failed: {}", opened.err().unwrap_or_default()))
            }
        }
    }

    /// 프레임 하나의 샘플 수.
    pub fn frame_samples(&self) -> usize {
        self.frame_samples
    }

    /// 이번 호출로 완성된 프레임들의 음성 확률. 완성되지 않은 프레임은 다음 호출과 이어진다.
    pub fn feed(&mut self, pcm: &[f32]) -> Result<Vec<f32>> {
        let session = self.session.as_ptr();
        let mut result = init_struct(sys::transcribe_vad_result_init);
        // SAFETY: pcm은 호출이 끝날 때까지 살아 있다. 확률의 배열은 다음 호출까지 유효하고 여기서 복사한다.
        unsafe {
            check(sys::transcribe_vad_stream_feed(session, pcm.as_ptr(), pcm.len() as i32))
                .and_then(|()| check(sys::transcribe_vad_get_result(session, &mut result)))
                .map_err(|e| format!("VAD failed: {e}"))?;
            let probs = sys::transcribe_vad_probs(session);
            if probs.is_null() || result.n_probs <= 0 {
                return Ok(Vec::new());
            }
            Ok(slice::from_raw_parts(probs, result.n_probs as usize).to_vec())
        }
    }

    /// 앞서 넣은 음성을 잊는다.
    pub fn reset(&mut self) {
        // SAFETY: 세션은 이 객체만 갖고 있다.
        unsafe { sys::transcribe_vad_stream_reset(self.session.as_ptr()) };
    }
}

impl Drop for Vad {
    fn drop(&mut self) {
        // SAFETY: 둘 다 이 객체만 갖고 있고, 세션을 먼저 닫는다.
        unsafe {
            sys::transcribe_vad_session_free(self.session.as_ptr());
            sys::transcribe_model_free(self.model.as_ptr());
        }
    }
}

/// 모델을 CPU에 올린다. 기본값(AUTO)을 쓰면 GPU가 선택될 수 있다.
pub(crate) fn open_model(path: &Path) -> Result<NonNull<sys::transcribe_model>> {
    let mut params = init_struct(sys::transcribe_model_load_params_init);
    params.backend = sys::transcribe_backend_request::TRANSCRIBE_BACKEND_CPU;
    let path = path_text(path)?;
    let mut model = ptr::null_mut();
    // SAFETY: 인자는 모두 호출이 끝날 때까지 살아 있다.
    check(unsafe { sys::transcribe_model_load_file(path.as_ptr(), &params, &mut model) })?;
    NonNull::new(model).ok_or_else(|| "no model returned".to_owned())
}
