//! Whisper의 encoder.
//!
//! Qualcomm AI Hub가 배포하는 context binary를 그대로 쓴다. 이 그래프는 encoder의 출력이 아니라 decoder의
//! cross-attention이 쓰는 key와 value를 낸다.

use std::path::Path;

use verbatim_nn::whisper::ExternalEncoder;

use super::{
    layout,
    qnn::{Graph, Tensor},
};
use crate::Result;

pub struct Encoder {
    graph: Graph,
    /// `[n_mels, mel 프레임, n_layers, 출력 프레임, d_model]`.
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
}

impl ExternalEncoder for Encoder {
    fn encode(&mut self, mel: &[f32], keys: &mut [f32], values: &mut [f32]) -> verbatim_nn::Result<()> {
        let [n_mels, mel_frames, n_layers, frames, d_model] = self.shape;
        let len = n_layers * frames * d_model;
        if [mel.len(), keys.len(), values.len()] != [mel_frames * n_mels, len, len] {
            return Err("the encoder was built for another model".into());
        }
        layout::transpose(mel, &mut self.scratch, mel_frames, n_mels);
        self.graph.input("input_features")?.set(&self.scratch[..mel.len()]);
        self.graph.run()?;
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
