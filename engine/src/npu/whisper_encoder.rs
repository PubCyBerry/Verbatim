//! Whisper의 encoder.
//!
//! Qualcomm AI Hub가 배포하는 context binary를 그대로 쓴다. 이 그래프는 encoder의 출력이 아니라 decoder의
//! cross-attention이 쓰는 key와 value를 낸다.

use std::{
    ffi::{c_int, c_void},
    path::Path,
    slice,
    sync::Mutex,
};

use verbatim_nn::whisper::ExternalEncoder;

use super::{
    code, layout,
    qnn::{Graph, Tensor},
};
use crate::{Result, error};

pub struct Encoder {
    graph: Graph,
    /// `[n_mels, mel 프레임, n_layers, 출력 프레임, d_model]`. transcribe.cpp가 요청하는 크기와 같아야 한다.
    shape: [usize; 5],
    n_heads: usize,
    scratch: Vec<f32>,
}

impl Encoder {
    pub fn open(dir: &Path) -> Result<Self> {
        let mut graph = Graph::load(&dir.join("encoder.bin"))?;
        let unexpected = |what: &str, tensor: &Tensor| format!("unexpected {what} shape {:?}", tensor.dims);
        let mel = graph.input("input_features")?;
        let &[1, n_mels, mel_frames] = mel.dims.as_slice() else { return Err(unexpected("mel", mel)) };
        let keys = graph.output("k_cache_cross_0")?;
        let &[n_heads, 1, head_dim, frames] = keys.dims.as_slice() else { return Err(unexpected("key", keys)) };

        let mut n_layers = 0;
        while let Ok(keys) = graph.output(&format!("k_cache_cross_{n_layers}")) {
            if keys.dims != [n_heads, 1, head_dim, frames] {
                return Err(unexpected("key", keys));
            }
            let values = graph.output(&format!("v_cache_cross_{n_layers}"))?;
            if values.dims != [n_heads, 1, frames, head_dim] {
                return Err(unexpected("value", values));
            }
            n_layers += 1;
        }
        let d_model = n_heads * head_dim;
        Ok(Self {
            graph,
            shape: [n_mels, mel_frames, n_layers, frames, d_model],
            n_heads,
            scratch: vec![0.0; (n_mels * mel_frames).max(frames * d_model)],
        })
    }

    /// 그래프를 실행한다. `mel`은 `[mel 프레임][n_mels]`다.
    fn run_graph(&mut self, mel: &[f32]) -> Result<()> {
        let [n_mels, mel_frames, ..] = self.shape;
        layout::transpose(mel, &mut self.scratch, mel_frames, n_mels);
        self.graph.input("input_features")?.set(&self.scratch[..mel.len()]);
        self.graph.run()
    }

    /// `mel`은 `[mel 프레임][n_mels]`, `keys`와 `values`는 `[n_layers][출력 프레임][d_model]`.
    fn run(&mut self, mel: &[f32], keys: &mut [f32], values: &mut [f32]) -> Result<()> {
        let [_, _, _, frames, d_model] = self.shape;
        let head_dim = d_model / self.n_heads;
        self.run_graph(mel)?;
        let scratch = &mut self.scratch[..frames * d_model];
        let layers = keys.chunks_exact_mut(scratch.len()).zip(values.chunks_exact_mut(scratch.len()));
        for (layer, (keys, values)) in layers.enumerate() {
            self.graph.output(&format!("k_cache_cross_{layer}"))?.get(scratch);
            layout::whisper_keys(scratch, keys, self.n_heads, head_dim, frames);
            self.graph.output(&format!("v_cache_cross_{layer}"))?.get(scratch);
            layout::whisper_values(scratch, values, self.n_heads, head_dim, frames);
        }
        Ok(())
    }
}

impl ExternalEncoder for Encoder {
    fn encode(&mut self, mel: &[f32], keys: &mut [f32], values: &mut [f32]) -> verbatim_nn::Result<()> {
        let [n_mels, mel_frames, n_layers, frames, d_model] = self.shape;
        let len = n_layers * frames * d_model;
        if [mel.len(), keys.len(), values.len()] != [mel_frames * n_mels, len, len] {
            return Err("the encoder was built for another model".into());
        }
        self.run_graph(mel)?;
        let layer_len = frames * d_model;
        let layers = keys.chunks_exact_mut(layer_len).zip(values.chunks_exact_mut(layer_len));
        for (layer, (keys, values)) in layers.enumerate() {
            // key는 `[head][head_dim][프레임]`으로 나오므로 head마다 뒤집는다. value는 배치가 같다.
            let scratch = &mut self.scratch[..layer_len];
            self.graph.output(&format!("k_cache_cross_{layer}"))?.get(scratch);
            let head_len = layer_len / self.n_heads;
            for (from, to) in scratch.chunks_exact(head_len).zip(keys.chunks_exact_mut(head_len)) {
                layout::transpose(from, to, d_model / self.n_heads, frames);
            }
            self.graph.output(&format!("v_cache_cross_{layer}"))?.get(values);
        }
        Ok(())
    }
}

/// [`CrossKvFn`](crate::sys::CrossKvFn). transcribe.cpp로 실행한 결과와 비교할 때만 쓴다.
///
/// # Safety
/// `encoder`는 `Mutex<Encoder>`이고, 포인터는 transcribe.cpp가 약속한 크기만큼 유효해야 한다.
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn cross_kv(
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
    let shape = [n_mels, mel_frames, n_layers, frames, d_model].map(|n| n as usize);
    let output_len = shape[2] * shape[3] * shape[4];
    // SAFETY: 위의 조건을 transcribe.cpp가 지킨다.
    let (encoder, mel, keys, values) = unsafe {
        (
            &*encoder.cast::<Mutex<Encoder>>(),
            slice::from_raw_parts(mel, shape[0] * shape[1]),
            slice::from_raw_parts_mut(keys, output_len),
            slice::from_raw_parts_mut(values, output_len),
        )
    };
    let mut encoder = encoder.lock().unwrap();
    let result = if encoder.shape == shape {
        encoder.run(mel, keys, values)
    } else {
        Err(format!("the encoder was built for {:?}, not {shape:?}", encoder.shape))
    };
    match result {
        Ok(()) => code::DONE,
        Err(e) => {
            error!("verbatim-npu", "Whisper encoder: {e}");
            code::FAILED
        }
    }
}
