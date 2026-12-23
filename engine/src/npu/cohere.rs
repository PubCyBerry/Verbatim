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

use verbatim_nn::cohere::{ExternalEncoder, Output};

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
    /// mask에 넣는 1.
    ones: Vec<f32>,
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
        let ones = vec![1.0; mel_frames];
        let mut encoder = Self { parts, n_mels, mel_frames, frames, d_decoder, d_encoder, ones };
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

    /// `mel`은 `[프레임][n_mels]`다.
    fn run(&mut self, mel: &[f32], heads: bool, out: &mut Output) -> Result<()> {
        self.parts[0].input("mel")?.set(mel);

        // stride가 2인 convolution(kernel 3, padding 1)을 지날 때마다 프레임이 절반이 된다.
        let mut valid = mel.len() / self.n_mels;
        for name in ["mask0", "mask1", "mask2"] {
            valid = valid.div_ceil(2);
            // mask0과 mask1은 첫 부분에만 있다.
            for mask in self.parts.iter_mut().filter_map(|p| p.input(name).ok()) {
                let ones = valid.min(mask.len());
                mask.set(&self.ones[..ones]);
            }
        }

        for part in 0..self.parts.len() {
            if part > 0 {
                self.pass_on(part)?;
            }
            self.parts[part].run()?;
        }
        output(&mut self.parts, "enc_dec")?.get(&mut out.encoded);
        if heads {
            output(&mut self.parts, "ctc_hidden")?.get(&mut out.ctc);
            output(&mut self.parts, "wbh_hidden")?.get(&mut out.boundary);
        }
        Ok(())
    }
}

impl ExternalEncoder for Encoder {
    fn encode(&mut self, mel: &[f32], heads: bool, out: &mut Output) -> verbatim_nn::Result<bool> {
        let frames = mel.len() / self.n_mels;
        if frames > self.mel_frames || frames.div_ceil(8) > self.frames {
            return Ok(false);
        }
        let hidden = if heads { frames.div_ceil(8) * self.d_encoder } else { 0 };
        let expected = [frames.div_ceil(8) * self.d_decoder, hidden];
        if [out.encoded.len(), out.ctc.len()] != expected {
            return Err("the encoder was built for another model".into());
        }
        self.run(mel, heads, out)?;
        Ok(true)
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

/// [`CohereEncoderFn`](crate::sys::CohereEncoderFn). transcribe.cpp로 실행한 결과와 비교할 때만 쓴다.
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
    let (encoder, mel, decoder, heads) = unsafe {
        let head = |p: *mut f32| (!p.is_null()).then(|| slice::from_raw_parts_mut(p, frames * d_encoder));
        (
            &*encoder.cast::<Mutex<Encoder>>(),
            slice::from_raw_parts(mel, n_mels * mel_frames),
            slice::from_raw_parts_mut(decoder, frames * d_decoder),
            [head(ctc), head(word_boundary)],
        )
    };
    // mel의 끝에는 음성이 없는 프레임이 하나 더 있다.
    let mut turned = vec![0.0; mel.len()];
    layout::transpose(mel, &mut turned, n_mels, mel_frames);
    let count = valid.div_ceil(8);
    let wanted = heads.iter().any(Option::is_some);
    let hidden = if wanted { count * d_encoder } else { 0 };
    let mut out = Output { encoded: vec![0.0; count * d_decoder], ctc: vec![0.0; hidden], boundary: vec![0.0; hidden] };
    match encoder.lock().unwrap().encode(&turned[..valid * n_mels], wanted, &mut out) {
        Ok(true) => {
            decoder[..out.encoded.len()].copy_from_slice(&out.encoded);
            for (to, from) in heads.into_iter().zip([&out.ctc, &out.boundary]) {
                if let Some(to) = to {
                    to[..from.len()].copy_from_slice(from);
                    to[from.len()..].fill(0.0);
                }
            }
            code::DONE
        }
        Ok(false) => code::TOO_LONG,
        Err(e) => {
            error!("verbatim-npu", "Cohere Transcribe 2 encoder: {e}");
            code::FAILED
        }
    }
}
