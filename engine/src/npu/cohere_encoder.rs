//! Cohere Transcribe 2의 encoder와, 있으면 단어 경계 head.
//!
//! tools/npu가 GGUF에서 만든 context binary를 쓴다. encoder를 나누어 변환한 모델은 encoder_0.bin, encoder_1.bin
//! 순서로 파일이 여러 개다. 그래프가 받는 길이는 정해져 있어서, 그보다 짧은 음성은 뒤를 0으로 채우고 mask로 가린다.
//! 걸리는 시간은 음성이 아니라 그래프의 길이가 정한다. 그래서 파일에 길이가 다른 그래프가 여러 개 있으면 음성이 들어가는
//! 가장 짧은 것을 실행한다.

use std::{
    ffi::{c_int, c_void},
    path::Path,
    slice,
    sync::Mutex,
};

use verbatim_nn::cohere::{ExternalEncoder, Output};

use super::{
    code, layout,
    length::{self, Lengths},
    qnn::{Graph, Tensor},
};
use crate::{Result, error};

pub struct Encoder {
    /// 짧은 것부터.
    sizes: Vec<Sized>,
    /// 마지막으로 실행한 것.
    last: usize,
    n_mels: usize,
    d_decoder: usize,
    d_encoder: usize,
    /// mask에 넣는 1.
    ones: Vec<f32>,
}

/// 받는 길이가 같은 그래프.
struct Sized {
    /// encoder의 부분. 실행하는 순서다.
    parts: Vec<Graph>,
    /// 그래프가 받는 mel 프레임 수.
    mel_frames: usize,
    boundary: Option<Graph>,
}

/// 그래프마다 같아야 하는 크기: mel의 수, 출력의 폭 둘.
type Widths = [usize; 3];

impl Encoder {
    pub fn open(dir: &Path) -> Result<Self> {
        let mut files = Vec::new();
        loop {
            let path = dir.join(format!("encoder_{}.bin", files.len()));
            if !path.is_file() {
                break;
            }
            files.push(Graph::load_all(&path)?);
        }
        let mut files = files.into_iter();
        let first = files.next().ok_or_else(|| format!("no encoder_0.bin in {}", dir.display()))?;
        let mut chains: Vec<Vec<Graph>> = first.into_iter().map(|graph| vec![graph]).collect();
        for file in files {
            for mut graph in file {
                // 앞부분의 출력과 크기가 같은 것이 같은 길이의 다음 부분이다.
                let frames = graph.input("mask2")?.len();
                let same = |chain: &mut Vec<Graph>| chain[0].input("mask2").is_ok_and(|mask| mask.len() == frames);
                let chain =
                    chains.iter_mut().position(same).ok_or("the parts of the encoder have different lengths")?;
                chains[chain].push(graph);
            }
        }
        let mut sizes = Vec::new();
        let mut widths = None;
        for chain in chains {
            let (size, own) = Sized::new(chain)?;
            if *widths.get_or_insert(own) != own {
                return Err("the encoder graphs were built for different models".to_owned());
            }
            sizes.push(size);
        }
        sizes.sort_by_key(|size| size.mel_frames);
        let path = dir.join("boundary.bin");
        if path.is_file() {
            // 없어도 되는 파일이다. 열지 못하면 CPU가 계산한다.
            let graphs = Graph::load_all(&path);
            let graphs = graphs.inspect_err(|e| error!("verbatim-npu", "word boundary head: {e}")).unwrap_or_default();
            for graph in graphs {
                if let Some(size) = sizes.iter().position(|size| size.takes(&graph)) {
                    sizes[size].boundary = Some(graph);
                }
            }
        }
        let [n_mels, d_decoder, d_encoder] = widths.ok_or("encoder_0.bin has no graph")?;
        let ones = vec![1.0; 8 * sizes.last().map_or(0, |size| size.mel_frames.div_ceil(8))];
        Ok(Self { sizes, last: 0, n_mels, d_decoder, d_encoder, ones })
    }
}

impl Encoder {
    pub fn lengths(&self) -> Lengths {
        Lengths::new(self.sizes.iter().map(|size| size.mel_frames).collect())
    }
}

impl Sized {
    /// 부분끼리 이어지는지 확인하고 크기를 읽는다.
    fn new(mut parts: Vec<Graph>) -> Result<(Self, Widths)> {
        parts[0].input("mask0")?;
        parts[0].input("mask1")?;
        let mel = parts[0].input("mel")?;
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
        if frames != mel_frames.div_ceil(8) {
            return Err(format!("the encoder gives {frames} frames for {mel_frames} mel frames"));
        }
        let mut size = Self { parts, mel_frames, boundary: None };
        for part in 1..size.parts.len() {
            size.pass_on(part)?;
        }
        Ok((size, [n_mels, d_decoder, d_encoder]))
    }

    /// 단어 경계 head의 그래프가 이 encoder의 입력과 출력을 받는지 여부.
    fn takes(&self, graph: &Graph) -> bool {
        let dims = |tensors: &[Tensor], name: &str| tensors.iter().find(|t| t.name() == name).map(|t| t.dims.clone());
        let hidden = self.parts.iter().find_map(|part| dims(part.outputs(), "wbh_hidden"));
        let mel = dims(self.parts[0].inputs(), "mel");
        hidden.is_some() && dims(graph.inputs(), "wbh_hidden") == hidden && dims(graph.inputs(), "mel") == mel
    }

    /// 앞부분의 출력을 `part`번째 부분의 입력으로 옮긴다.
    fn pass_on(&mut self, part: usize) -> Result<()> {
        let (before, after) = self.parts.split_at_mut(part);
        after[0].input("hidden_in")?.copy_from(before[part - 1].output("hidden_out")?)
    }

    /// `mel`은 `[프레임][n_mels]`이고 `frames`는 그 프레임 수다.
    fn run(&mut self, mel: &[f32], frames: usize, ones: &[f32], heads: bool, out: &mut Output) -> Result<()> {
        self.parts[0].input("mel")?.set(mel);

        // stride가 2인 convolution(kernel 3, padding 1)을 지날 때마다 프레임이 절반이 된다.
        let mut valid = frames;
        for name in ["mask0", "mask1", "mask2"] {
            valid = valid.div_ceil(2);
            // mask0과 mask1은 첫 부분에만 있다.
            for mask in self.parts.iter_mut().filter_map(|p| p.input(name).ok()) {
                let ones = &ones[..valid.min(mask.len())];
                mask.set(ones);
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
        let lengths = self.sizes.iter().map(|size| size.mel_frames);
        let Some(fits) = length::shortest(lengths, frames) else { return Ok(false) };
        let hidden = if heads { frames.div_ceil(8) * self.d_encoder } else { 0 };
        let expected = [frames.div_ceil(8) * self.d_decoder, hidden];
        if [out.encoded.len(), out.ctc.len()] != expected {
            return Err("the encoder was built for another model".into());
        }
        self.last = fits;
        self.sizes[fits].run(mel, frames, &self.ones, heads, out)?;
        Ok(true)
    }

    fn boundary(&mut self, scores: &mut [[f32; 2]]) -> verbatim_nn::Result<bool> {
        let Sized { parts, boundary: Some(graph), .. } = &mut self.sizes[self.last] else { return Ok(false) };
        graph.input("mel")?.copy_from(parts[0].input("mel")?)?;
        graph.input("wbh_hidden")?.copy_from(output(parts, "wbh_hidden")?)?;
        let mask = graph.input("mask")?;
        let len = mask.len();
        if scores.is_empty() || scores.len() > self.ones.len().min(len) {
            return Ok(false);
        }
        mask.set(&self.ones[..scores.len()]);
        graph.input("scale")?.set(&[len as f32 / scores.len() as f32]);
        graph.run()?;
        graph.output("boundary")?.get(scores.as_flattened_mut());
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
