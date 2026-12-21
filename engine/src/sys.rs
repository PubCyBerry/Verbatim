//! transcribe.cpp의 C API. 정의는 transcribe.cpp가 배포하는 Rust 바인딩을 그대로 쓴다.

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unreachable_pub)]
#![allow(clippy::all)]

use std::ffi::{c_char, c_int, c_void};

include!("../../third_party/transcribe.cpp/bindings/rust/sys/src/transcribe_sys.rs");

pub type CrossKvFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    mel: *const f32,
    n_mels: c_int,
    n_frames: c_int,
    k: *mut f32,
    v: *mut f32,
    n_layers: c_int,
    n_enc_frames: c_int,
    d_model: c_int,
) -> c_int;

pub type CohereEncoderFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    mel: *const f32,
    n_mels: c_int,
    n_mel_frames: c_int,
    n_mel_valid: c_int,
    n_frames: c_int,
    enc_dec: *mut f32,
    d_dec: c_int,
    ctc_hidden: *mut f32,
    wbh_hidden: *mut f32,
    d_enc: c_int,
) -> c_int;

pub type QwenEncoderFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    mel: *const f32,
    n_mels: c_int,
    n_mel_frames: c_int,
    n_frames: c_int,
    enc_out: *mut f32,
    d_out: c_int,
) -> c_int;

// patches/transcribe.cpp가 더한 함수.
unsafe extern "C" {
    pub fn transcribe_cohere_v2_set_align_text(
        session: *mut transcribe_session,
        text: *const c_char,
    ) -> transcribe_status;
    pub fn transcribe_diarize_stream_sync(session: *mut transcribe_diarize_session) -> transcribe_status;
    pub fn transcribe_whisper_set_cross_kv_source(
        session: *mut transcribe_session,
        f: Option<CrossKvFn>,
        user_data: *mut c_void,
    ) -> transcribe_status;
    pub fn transcribe_cohere_v2_set_encoder(
        session: *mut transcribe_session,
        f: Option<CohereEncoderFn>,
        user_data: *mut c_void,
    ) -> transcribe_status;
    pub fn transcribe_qwen3_asr_set_encoder(
        session: *mut transcribe_session,
        f: Option<QwenEncoderFn>,
        user_data: *mut c_void,
    ) -> transcribe_status;
}
