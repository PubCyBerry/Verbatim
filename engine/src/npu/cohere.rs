//! Cohere Transcribe 2의 encoder.
//!
//! tools/npu가 GGUF에서 만든 context binary를 쓴다. encoder를 나누어 변환한 모델은 encoder_0.bin, encoder_1.bin
//! 순서로 파일이 여러 개다. 그래프가 받는 길이는 정해져 있어서, 그보다 짧은 음성은 뒤를 0으로 채우고 mask로 가린다.

use std::{
    ffi::{c_int, c_void},
    path::Path,
    slice,
    sync::Mutex,
};

use super::{
    code, layout,
    qnn::{Graph, Tensor},
};
use crate::{Result, error};

pub struct Encoder {
    parts: Vec<Graph>,
    n_mels: usize,
    /// 그래프가 받는 mel 프레임 수와 내는 출력 프레임 수.
    mel_frames: usize,
    frames: usize,
    d_decoder: usize,
    d_encoder: usize,
    scratch: Vec<f32>,
}

/// 음성 하나의 출력. 모두 `[프레임][폭]`이고, 뒤의 둘은 단어 타임스탬프를 구할 때만 있다.
struct Outputs<'a> {
    decoder: &'a mut [f32],
    ctc: Option<&'a mut [f32]>,
    word_boundary: Option<&'a mut [f32]>,
}

impl Encoder {
    pub fn open(dir: &Path) -> Result<Self> {
        let mut parts = Vec::new();
        loop {
            let path = dir.join(format!("encoder_{}.bin", parts.len()));
            if !path.is_file() {
                break;
            }
            parts.push(Graph::load(&path)?);
        }
        let first = parts.first_mut().ok_or_else(|| format!("no encoder_0.bin in {}", dir.display()))?;
        first.input("mask0")?;
        first.input("mask1")?;
        let mel = first.input("mel")?;
        let &[1, 1, mel_frames, n_mels] = mel.dims.as_slice() else {
            return Err(format!("unexpected mel shape {:?}", mel.dims));
        };
        for part in &mut parts {
            part.input("mask2")?;
        }
        let [frames, d_decoder] = shape_of(&mut parts, "enc_dec")?;
        let [ctc_frames, d_encoder] = shape_of(&mut parts, "ctc_hidden")?;
        if ctc_frames != frames || shape_of(&mut parts, "wbh_hidden")? != [frames, d_encoder] {
            return Err("the encoder outputs have different shapes".to_owned());
        }
        let scratch = vec![0.0; mel_frames * n_mels];
        let mut encoder = Self { parts, n_mels, mel_frames, frames, d_decoder, d_encoder, scratch };
        // 이어지는 부분끼리 크기와 자료형이 맞는지 미리 확인한다.
        for part in 1..encoder.parts.len() {
            encoder.pass_on(part)?;
        }
        Ok(encoder)
    }

    /// 앞부분의 출력을 `part`번째 부분의 입력으로 옮긴다.
    fn pass_on(&mut self, part: usize) -> Result<()> {
        let (before, after) = self.parts.split_at_mut(part);
        after[0].input("hidden_in")?.copy_from(before[part - 1].output("hidden_out")?)
    }

    /// `mel`은 `[n_mels][mel_frames]`이고 앞의 `valid`개 프레임이 음성이다.
    fn run(&mut self, mel: &[f32], mel_frames: usize, valid: usize, outputs: Outputs) -> Result<()> {
        layout::transpose(mel, &mut self.scratch, self.n_mels, mel_frames);
        self.parts[0].input("mel")?.set(&self.scratch[..mel.len()]);

        // stride가 2인 convolution(kernel 3, padding 1)을 지날 때마다 프레임이 절반이 된다.
        let mut valid = valid;
        self.scratch[..valid].fill(1.0);
        for name in ["mask0", "mask1", "mask2"] {
            valid = valid.div_ceil(2);
            // mask0과 mask1은 첫 부분에만 있다.
            for mask in self.parts.iter_mut().filter_map(|p| p.input(name).ok()) {
                let ones = valid.min(mask.len());
                mask.set(&self.scratch[..ones]);
            }
        }

        for part in 0..self.parts.len() {
            if part > 0 {
                self.pass_on(part)?;
            }
            self.parts[part].run()?;
        }
        output(&mut self.parts, "enc_dec")?.get(outputs.decoder);
        if let Some(ctc) = outputs.ctc {
            output(&mut self.parts, "ctc_hidden")?.get(ctc);
        }
        if let Some(word_boundary) = outputs.word_boundary {
            output(&mut self.parts, "wbh_hidden")?.get(word_boundary);
        }
        Ok(())
    }
}

/// 나누어진 부분 가운데 이 출력을 내는 곳에서 찾는다.
fn output<'a>(parts: &'a mut [Graph], name: &str) -> Result<&'a mut Tensor> {
    parts.iter_mut().find_map(|p| p.output(name).ok()).ok_or_else(|| format!("no part of the encoder has {name}"))
}

/// `[1, 프레임, 폭]`인 출력의 프레임 수와 폭.
fn shape_of(parts: &mut [Graph], name: &str) -> Result<[usize; 2]> {
    let tensor = output(parts, name)?;
    let &[1, frames, width] = tensor.dims.as_slice() else {
        return Err(format!("unexpected {name} shape {:?}", tensor.dims));
    };
    Ok([frames, width])
}

/// [`CohereEncoderFn`](crate::sys::CohereEncoderFn).
///
/// # Safety
/// `encoder`는 `Mutex<Encoder>`이고, 포인터는 transcribe.cpp가 약속한 크기만큼 유효해야 한다.
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn encode(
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
    let (encoder, mel, outputs) = unsafe {
        let optional = |p: *mut f32| (!p.is_null()).then(|| slice::from_raw_parts_mut(p, frames * d_encoder));
        (
            &*encoder.cast::<Mutex<Encoder>>(),
            slice::from_raw_parts(mel, n_mels * mel_frames),
            Outputs {
                decoder: slice::from_raw_parts_mut(decoder, frames * d_decoder),
                ctc: optional(ctc),
                word_boundary: optional(word_boundary),
            },
        )
    };
    let mut encoder = encoder.lock().unwrap();
    let built_for = [encoder.n_mels, encoder.d_decoder, encoder.d_encoder];
    let result = if built_for != [n_mels, d_decoder, d_encoder] {
        Err(format!("the encoder was built for {built_for:?}, not {:?}", [n_mels, d_decoder, d_encoder]))
    } else if mel_frames > encoder.mel_frames || frames > encoder.frames {
        return code::TOO_LONG;
    } else {
        encoder.run(mel, mel_frames, valid, outputs)
    };
    match result {
        Ok(()) => code::DONE,
        Err(e) => {
            error!("verbatim-npu", "Cohere Transcribe 2 encoder: {e}");
            code::FAILED
        }
    }
}
