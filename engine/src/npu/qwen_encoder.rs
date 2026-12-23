//! Qwen3-ASR의 encoder.
//!
//! tools/npu가 GGUF에서 만든 context binary(encoder_0.bin)를 쓴다. 그래프가 받는 길이는 정해져 있어서,
//! 그보다 짧은 음성은 뒤를 0으로 채우고 mask로 가린다.

use std::path::Path;

use verbatim_nn::{audio::mel::by_mel, qwen::ExternalEncoder};

use super::qnn::Graph;
use crate::Result;

pub struct Encoder {
    graph: Graph,
    n_mels: usize,
    /// 그래프가 받는 mel 프레임 수와 내는 token 수.
    mel_frames: usize,
    tokens: usize,
    width: usize,
    scratch: Vec<f32>,
}

impl Encoder {
    pub fn open(dir: &Path) -> Result<Self> {
        let mut graph = Graph::load(&dir.join("encoder_0.bin"))?;
        let mel = graph.input("mel")?;
        let &[1, 1, n_mels, mel_frames] = mel.dims.as_slice() else {
            return Err(format!("unexpected mel shape {:?}", mel.dims));
        };
        let out = graph.output("enc_out")?;
        let &[1, tokens, width] = out.dims.as_slice() else {
            return Err(format!("unexpected enc_out shape {:?}", out.dims));
        };
        if graph.input("mask")?.len() != tokens {
            return Err("the mask and the output have different lengths".to_owned());
        }
        Ok(Self { graph, n_mels, mel_frames, tokens, width, scratch: vec![0.0; n_mels * mel_frames] })
    }

    /// `mel`은 `[n_mels][mel_frames]`, `out`은 `[tokens][width]`.
    fn run(&mut self, mel: &[f32], mel_frames: usize, tokens: usize, out: &mut [f32]) -> Result<()> {
        // 배치는 같지만 그래프의 한 줄이 더 길다.
        self.scratch.fill(0.0);
        for (to, from) in self.scratch.chunks_exact_mut(self.mel_frames).zip(mel.chunks_exact(mel_frames)) {
            to[..mel_frames].copy_from_slice(from);
        }
        self.graph.input("mel")?.set(&self.scratch);
        self.scratch[..tokens].fill(1.0);
        self.graph.input("mask")?.set(&self.scratch[..tokens]);
        self.graph.run()?;
        self.graph.output("enc_out")?.get(out);
        Ok(())
    }
}

impl ExternalEncoder for Encoder {
    fn encode(&mut self, mel: &[f32], out: &mut [f32]) -> verbatim_nn::Result<bool> {
        let (frames, tokens) = (mel.len() / self.n_mels, out.len() / self.width);
        if frames > self.mel_frames || tokens > self.tokens {
            return Ok(false);
        }
        // 그래프는 mel마다 프레임이 이어진 입력을 받는다.
        let mut turned = Vec::new();
        by_mel(mel, self.n_mels, &mut turned);
        self.run(&turned, frames, tokens, out)?;
        Ok(true)
    }
}
