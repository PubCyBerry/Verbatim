//! transcribe.cpp의 세션이 encoder의 출력을 NPU용 encoder에서 받게 한다.
//!
//! NPU용 encoder는 verbatim-nn의 `ExternalEncoder`로만 부르고, 배치가 다른 값은 여기서 옮긴다.

use std::{
    any::Any,
    ffi::{c_int, c_void},
    path::Path,
    slice,
    sync::{Arc, Mutex},
};

use verbatim_nn::{audio::mel::by_mel, cohere, qwen, whisper};

use super::{check, sys};
use crate::{Result, error, npu};

/// 세션에 연결한 encoder. 세션보다 오래 살아야 한다.
pub type Encoder = Arc<dyn Any + Send + Sync>;

type Shared<T> = Mutex<Box<T>>;

/// 콜백이 돌려주는 값.
const DONE: c_int = 0;
/// 음성이 그래프가 받는 길이보다 길다. transcribe.cpp가 CPU에서 encoder를 실행한다.
const TOO_LONG: c_int = 1;
const FAILED: c_int = -1;

/// Whisper의 attention head 하나의 폭. 모델의 크기와 상관없이 같다.
const WHISPER_HEAD: usize = 64;

/// `dir`에 있는 encoder를 열어 세션에 연결한다. `arch`는 transcribe.cpp가 알려 준 모델 구조다.
///
/// # Safety
/// `session`은 열려 있는 세션이어야 하고, 돌려받은 encoder를 세션보다 오래 갖고 있어야 한다.
pub unsafe fn attach(session: *mut sys::transcribe_session, arch: &str, dir: &Path) -> Result<Encoder> {
    // SAFETY: 등록하는 함수마다 받는 encoder의 형식이 맞고, encoder는 Arc 안에 있어 옮겨지지 않는다.
    unsafe {
        match arch {
            "whisper" => connect(npu::whisper_encoder(dir)?, |encoder| {
                sys::transcribe_whisper_set_cross_kv_source(session, Some(whisper_keys_and_values), encoder)
            }),
            "cohere_v2" => connect(npu::cohere_encoder(dir)?.0, |encoder| {
                sys::transcribe_cohere_v2_set_encoder(session, Some(encode_cohere), encoder)
            }),
            "qwen3_asr" => connect(npu::qwen_encoder(dir)?, |encoder| {
                sys::transcribe_qwen3_asr_set_encoder(session, Some(encode_qwen), encoder)
            }),
            _ => Err(format!("no NPU encoder for {arch}")),
        }
    }
}

/// 콜백은 encoder를 공유 참조로 받으므로 Mutex에 넣는다. 부르는 것은 세션을 쓰는 스레드 하나뿐이다.
fn connect<T: ?Sized + Send + 'static>(
    encoder: Box<T>,
    register: impl FnOnce(*mut c_void) -> sys::transcribe_status,
) -> Result<Encoder> {
    let encoder: Arc<Shared<T>> = Arc::new(Mutex::new(encoder));
    check(register(Arc::as_ptr(&encoder).cast_mut().cast()))?;
    Ok(encoder)
}

/// 실행한 결과를 콜백이 돌려줄 값으로 바꾼다.
fn code(result: verbatim_nn::Result<bool>) -> c_int {
    match result {
        Ok(true) => DONE,
        Ok(false) => TOO_LONG,
        Err(e) => {
            error!("verbatim-npu", "encoder: {e}");
            FAILED
        }
    }
}

/// [`CrossKvFn`](sys::CrossKvFn).
///
/// # Safety
/// `encoder`는 `Shared<dyn whisper::ExternalEncoder>`이고, 포인터는 transcribe.cpp가 약속한 크기만큼 유효해야 한다.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn whisper_keys_and_values(
    encoder: *mut c_void,
    mel: *const f32,
    n_mels: c_int,
    mel_frames: c_int,
    keys: *mut f32,
    values: *mut f32,
    n_layers: c_int,
    frames: c_int,
    d_model: c_int,
) -> c_int {
    let [n_mels, mel_frames, n_layers, frames, d_model] =
        [n_mels, mel_frames, n_layers, frames, d_model].map(|n| n as usize);
    let layer_len = frames * d_model;
    // SAFETY: 위의 조건을 transcribe.cpp가 지킨다.
    let (encoder, mel, outputs) = unsafe {
        (
            &*encoder.cast::<Shared<dyn whisper::ExternalEncoder>>(),
            slice::from_raw_parts(mel, n_mels * mel_frames),
            [keys, values].map(|to| slice::from_raw_parts_mut(to, n_layers * layer_len)),
        )
    };
    let [mut keys, mut values] = [(); 2].map(|()| vec![0.0; n_layers * layer_len]);
    let result = encoder.lock().unwrap().encode(mel, &mut keys, &mut values);
    if result.is_ok() {
        for (from, to) in [keys, values].iter().zip(outputs) {
            for (from, to) in from.chunks_exact(layer_len).zip(to.chunks_exact_mut(layer_len)) {
                join_heads(from, to, frames, WHISPER_HEAD);
            }
        }
    }
    code(result.map(|()| true))
}

/// `[head][프레임][head_width]`를 `[프레임][head][head_width]`로 옮긴다.
fn join_heads(from: &[f32], to: &mut [f32], frames: usize, head_width: usize) {
    let d_model = from.len() / frames;
    for (head, rows) in from.chunks_exact(frames * head_width).enumerate() {
        for (row, to) in rows.chunks_exact(head_width).zip(to.chunks_exact_mut(d_model)) {
            to[head * head_width..][..head_width].copy_from_slice(row);
        }
    }
}

/// [`CohereEncoderFn`](sys::CohereEncoderFn).
///
/// # Safety
/// `encoder`는 `Shared<dyn cohere::ExternalEncoder>`이고, 포인터는 transcribe.cpp가 약속한 크기만큼 유효해야 한다.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn encode_cohere(
    encoder: *mut c_void,
    mel: *const f32,
    n_mels: c_int,
    mel_frames: c_int,
    valid: c_int,
    frames: c_int,
    decoder: *mut f32,
    d_decoder: c_int,
    ctc: *mut f32,
    word_boundary: *mut f32,
    d_encoder: c_int,
) -> c_int {
    let [n_mels, mel_frames, valid, frames, d_decoder, d_encoder] =
        [n_mels, mel_frames, valid, frames, d_decoder, d_encoder].map(|n| n as usize);
    // SAFETY: 위의 조건을 transcribe.cpp가 지킨다. ctc와 word_boundary는 필요하지 않으면 null이다.
    let (encoder, mel, decoder, heads) = unsafe {
        let head = |p: *mut f32| (!p.is_null()).then(|| slice::from_raw_parts_mut(p, frames * d_encoder));
        (
            &*encoder.cast::<Shared<dyn cohere::ExternalEncoder>>(),
            slice::from_raw_parts(mel, n_mels * mel_frames),
            slice::from_raw_parts_mut(decoder, frames * d_decoder),
            [head(ctc), head(word_boundary)],
        )
    };
    let mut turned = Vec::new();
    by_mel(mel, mel_frames, &mut turned);
    let count = valid.div_ceil(8);
    let wanted = heads.iter().any(Option::is_some);
    let hidden = if wanted { count * d_encoder } else { 0 };
    let mut out =
        cohere::Output { encoded: vec![0.0; count * d_decoder], ctc: vec![0.0; hidden], boundary: vec![0.0; hidden] };
    // mel의 끝에는 음성이 없는 프레임이 하나 더 있다.
    let result = encoder.lock().unwrap().encode(&turned[..valid * n_mels], wanted, &mut out);
    if matches!(result, Ok(true)) {
        decoder[..out.encoded.len()].copy_from_slice(&out.encoded);
        for (to, from) in heads.into_iter().zip([&out.ctc, &out.boundary]) {
            if let Some(to) = to {
                to[..from.len()].copy_from_slice(from);
                to[from.len()..].fill(0.0);
            }
        }
    }
    code(result)
}

/// [`QwenEncoderFn`](sys::QwenEncoderFn).
///
/// # Safety
/// `encoder`는 `Shared<dyn qwen::ExternalEncoder>`이고, 포인터는 transcribe.cpp가 약속한 크기만큼 유효해야 한다.
unsafe extern "C" fn encode_qwen(
    encoder: *mut c_void,
    mel: *const f32,
    n_mels: c_int,
    mel_frames: c_int,
    tokens: c_int,
    out: *mut f32,
    width: c_int,
) -> c_int {
    let [n_mels, mel_frames, tokens, width] = [n_mels, mel_frames, tokens, width].map(|n| n as usize);
    // SAFETY: 위의 조건을 transcribe.cpp가 지킨다.
    let (encoder, mel, out) = unsafe {
        (
            &*encoder.cast::<Shared<dyn qwen::ExternalEncoder>>(),
            slice::from_raw_parts(mel, n_mels * mel_frames),
            slice::from_raw_parts_mut(out, tokens * width),
        )
    };
    let mut turned = Vec::new();
    by_mel(mel, mel_frames, &mut turned);
    code(encoder.lock().unwrap().encode(&turned, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 출력에 자리나 받은 mel의 값을 적는다.
    struct Fake;

    fn pointer<T: ?Sized>(encoder: &Shared<T>) -> *mut c_void {
        std::ptr::from_ref(encoder).cast_mut().cast()
    }

    impl whisper::ExternalEncoder for Fake {
        fn encode(&mut self, _mel: &[f32], keys: &mut [f32], values: &mut [f32]) -> verbatim_nn::Result<()> {
            (0..keys.len()).for_each(|at| (keys[at], values[at]) = (at as f32, -(at as f32)));
            Ok(())
        }
    }

    impl qwen::ExternalEncoder for Fake {
        fn encode(&mut self, mel: &[f32], out: &mut [f32]) -> verbatim_nn::Result<bool> {
            // 두 번째 프레임의 첫 mel과 첫 프레임의 두 번째 mel.
            (out[0], out[1]) = (mel[3], mel[1]);
            Ok(out.len() < 4)
        }
    }

    impl cohere::ExternalEncoder for Fake {
        fn encode(&mut self, mel: &[f32], heads: bool, out: &mut cohere::Output) -> verbatim_nn::Result<bool> {
            assert_eq!((mel.len(), heads), (3 * 9, true));
            out.encoded.fill(mel[3]);
            out.ctc.fill(1.0);
            out.boundary.fill(2.0);
            Ok(true)
        }
    }

    #[test]
    fn whisper_gets_the_heads_of_a_frame_side_by_side() {
        let encoder: Shared<dyn whisper::ExternalEncoder> = Mutex::new(Box::new(Fake));
        let (layers, frames, heads) = (2, 3, 2);
        let len = layers * frames * heads * WHISPER_HEAD;
        let (mel, mut keys, mut values) = ([0.0; 4], vec![0.0; len], vec![0.0; len]);
        let (n, d_model) = (|n: usize| n as c_int, heads * WHISPER_HEAD);
        // SAFETY: 배열의 크기가 넘긴 값과 맞는다.
        let result = unsafe {
            let (keys, values) = (keys.as_mut_ptr(), values.as_mut_ptr());
            let encoder = pointer(&encoder);
            whisper_keys_and_values(encoder, mel.as_ptr(), 2, 2, keys, values, n(layers), n(frames), n(d_model))
        };
        assert_eq!(result, DONE);
        // 층 1, 프레임 2, head 1의 다섯 번째 값.
        let from = ((heads + 1) * frames + 2) * WHISPER_HEAD + 5;
        let to = (frames + 2) * d_model + WHISPER_HEAD + 5;
        assert_eq!((keys[to], values[to]), (from as f32, -(from as f32)));
    }

    #[test]
    fn qwen_gets_the_mel_frame_by_frame_and_may_decline() {
        let encoder: Shared<dyn qwen::ExternalEncoder> = Mutex::new(Box::new(Fake));
        // mel 3개, 프레임 2개.
        let mel = [0.0, 1.0, 10.0, 11.0, 20.0, 21.0];
        let mut out = [0.0; 4];
        // SAFETY: 배열의 크기가 넘긴 값과 맞는다.
        let run = |tokens, out: &mut [f32; 4]| unsafe {
            encode_qwen(pointer(&encoder), mel.as_ptr(), 3, 2, tokens, out.as_mut_ptr(), 2)
        };
        assert_eq!((run(1, &mut out), &out[..2]), (DONE, &[1.0, 10.0][..]));
        assert_eq!(run(2, &mut out), TOO_LONG);
    }

    #[test]
    fn cohere_leaves_out_the_silent_frame_and_clears_the_rest() {
        let encoder: Shared<dyn cohere::ExternalEncoder> = Mutex::new(Box::new(Fake));
        // mel 3개, 음성이 있는 프레임 9개와 없는 프레임 1개. 출력은 프레임 3개 가운데 2개만 채운다.
        let mel: Vec<f32> = (0..30).map(|at| at as f32).collect();
        let (mut decoder, mut ctc, mut boundary) = ([-1.0; 3], [-1.0; 3], [-1.0; 3]);
        // SAFETY: 배열의 크기가 넘긴 값과 맞는다.
        let result = unsafe {
            let (encoder, mel) = (pointer(&encoder), mel.as_ptr());
            let (decoder, ctc, boundary) = (decoder.as_mut_ptr(), ctc.as_mut_ptr(), boundary.as_mut_ptr());
            encode_cohere(encoder, mel, 3, 10, 9, 3, decoder, 1, ctc, boundary, 1)
        };
        assert_eq!(result, DONE);
        assert_eq!((decoder[0], decoder[1]), (1.0, 1.0));
        assert_eq!((ctc, boundary), ([1.0, 1.0, 0.0], [2.0, 2.0, 0.0]));
    }
}
