//! encoder의 중간 출력을 읽는 두 head. 단어 타임스탬프에 쓴다.

use std::sync::Arc;

use super::config::{Config, SUBSAMPLING};
use crate::{
    Result,
    gguf::Gguf,
    kernels::{Matrix, Pool, Shared, Source, Worker, vec},
};

/// 층 하나: 정규화, 간격을 둔 convolution, GELU, 1x1 convolution.
struct Block {
    scale: Vec<f32>,
    shift: Vec<f32>,
    conv: Dense,
    dilation: usize,
    point: Dense,
}

/// bias가 있는 행렬곱.
struct Dense {
    weight: Matrix,
    bias: Vec<f32>,
}

/// 프레임마다 글자 조각의 점수를 내는 head.
///
/// 이미 아는 글을 음성에 맞추는 데만 쓴다. 이 모델에서는 한 분류가 모든 프레임에서 가장 높아, 가장 높은 분류를 이어도 글이
/// 되지 않는다. 정렬에는 글에 나온 분류와 blank의 점수만 필요하므로 그 행만 파일에서 읽어 계산한다.
pub struct Ctc {
    gguf: Arc<Gguf>,
    width: usize,
    classes: usize,
}

/// mel 프레임마다 단어가 시작하거나 끝나는 점수를 내는 head.
pub struct Boundary {
    width: usize,
    mels: usize,
    encoder: Dense,
    /// encoder 프레임 하나에 들어 있는 mel 프레임의 자리마다 더하는 값. `[8][width]`
    places: Vec<f32>,
    mel: Dense,
    blocks: Vec<Block>,
    out: Dense,
    eps: f32,
}

/// convolution이 한 번에 읽는 프레임 수. 두 convolution이 같다.
const KERNEL: usize = 5;

impl Dense {
    fn load(gguf: &Gguf, pool: &mut Pool, name: &str, cols: usize, rows: usize) -> Result<Self> {
        let weight = gguf.source(&format!("{name}.weight"), &[cols, rows])?;
        Self::new(gguf, pool, name, cols, rows, weight)
    }

    /// convolution을 이어진 프레임 [`KERNEL`]개에 곱하는 행렬로 바꾼다.
    fn load_conv(gguf: &Gguf, pool: &mut Pool, name: &str, inputs: usize, rows: usize) -> Result<Self> {
        let weight = gguf.floats(&format!("{name}.weight"), &[KERNEL, inputs, rows])?;
        let mut turned = Vec::with_capacity(weight.len());
        for row in weight.chunks_exact(KERNEL * inputs) {
            for tap in 0..KERNEL {
                turned.extend(row[tap..].iter().step_by(KERNEL));
            }
        }
        Self::new(gguf, pool, name, KERNEL * inputs, rows, Source::F32(&turned))
    }

    fn new(gguf: &Gguf, pool: &mut Pool, name: &str, cols: usize, rows: usize, weight: Source) -> Result<Self> {
        Ok(Self {
            weight: gguf.pack(pool, format!("{name}.weight"), cols, &[(rows, weight)])?,
            bias: gguf.floats(&format!("{name}.bias"), &[rows])?.to_vec(),
        })
    }

    /// # Safety
    /// [`Matrix::mul`]과 같다. 돌아온 뒤 barrier를 거쳐야 `out`을 읽을 수 있다.
    unsafe fn run(&self, worker: &Worker, x: Shared<f32>, n: usize, out: Shared<f32>, scratch: Shared<u8>) {
        let rows = self.weight.rows();
        // SAFETY: 부르는 쪽이 지킨다. 행마다 쓰는 범위는 겹치지 않는다.
        unsafe {
            self.weight.mul(worker, x, n, out, scratch);
            for row in worker.chunks(n, 8).flatten() {
                vec::add(&self.bias, out.get_mut(row * rows..(row + 1) * rows));
            }
        }
    }
}

impl Ctc {
    /// 읽는 층의 번호. 이 층의 출력을 넣는다.
    pub fn layer(gguf: &Gguf) -> Result<usize> {
        gguf.size("stt.cohere_v2.ts.ctc.layer")
    }

    pub fn load(gguf: &Arc<Gguf>, config: &Config) -> Result<Self> {
        let classes = gguf.size("stt.cohere_v2.ts.ctc.n_classes")?;
        if gguf.size("stt.cohere_v2.ctc.blank_id")? + 1 != classes {
            return Err("the blank class of the CTC head is not the last one".into());
        }
        let ctc = Self { gguf: gguf.clone(), width: config.encoder.width, classes };
        ctc.weights()?;
        Ok(ctc)
    }

    fn weights(&self) -> Result<(&[f32], &[f32])> {
        let weight = self.gguf.floats("ts.ctc.weight", &[self.width, self.classes])?;
        Ok((weight, self.gguf.floats("ts.ctc.bias", &[self.classes])?))
    }

    /// encoder 중간 출력(`[프레임][width]`)에서 `labels`와 blank의 점수를 구한다. 결과는 `[프레임][labels.len() + 1]`이고
    /// 마지막이 blank다.
    pub fn run(&self, pool: &mut Pool, hidden: &[f32], labels: &[usize]) -> Result<Vec<f32>> {
        let (weight, bias) = self.weights()?;
        let classes: Vec<usize> = labels.iter().copied().chain([self.classes - 1]).collect();
        let mut out = vec![0.0; hidden.len() / self.width * classes.len()];
        let shared = Shared::new(&mut out);
        pool.run(&|worker| {
            for index in worker.chunks(hidden.len() / self.width, 4).flatten() {
                let frame = &hidden[index * self.width..][..self.width];
                // SAFETY: 프레임마다 쓰는 범위가 겹치지 않는다.
                let out = unsafe { shared.get_mut(index * classes.len()..(index + 1) * classes.len()) };
                for (out, &class) in out.iter_mut().zip(&classes) {
                    *out = vec::dot(frame, &weight[class * self.width..][..self.width]) + bias[class];
                }
            }
        });
        Ok(out)
    }
}

impl Boundary {
    /// 읽는 층의 번호.
    pub fn layer(gguf: &Gguf) -> Result<usize> {
        gguf.size("stt.cohere_v2.ts.boundary.layer")
    }

    pub fn load(gguf: &Gguf, config: &Config, pool: &mut Pool) -> Result<Self> {
        let key = |name: &str| format!("stt.cohere_v2.ts.boundary.{name}");
        if gguf.size(&key("kernel_size"))? != KERNEL || gguf.size(&key("mel_proj_kernel"))? != KERNEL {
            return Err("unsupported kernel size of the word boundary head".into());
        }
        let (width, mels) = (gguf.size(&key("hidden_size"))?, config.encoder.mels);
        let blocks = gguf.integers(&key("dilations"))?.into_iter().enumerate().map(|(index, dilation)| {
            let name = |part: &str| format!("ts.boundary.blocks.{index}.{part}");
            Ok(Block {
                scale: gguf.floats(&name("norm.weight"), &[width])?.to_vec(),
                shift: gguf.floats(&name("norm.bias"), &[width])?.to_vec(),
                conv: Dense::load_conv(gguf, pool, &name("conv"), width, width)?,
                dilation: usize::try_from(dilation)?,
                point: Dense::load(gguf, pool, &name("pw"), width, width)?,
            })
        });
        Ok(Self {
            blocks: blocks.collect::<Result<_>>()?,
            encoder: Dense::load(gguf, pool, "ts.boundary.enc_proj", config.encoder.width, width)?,
            places: gguf.floats("ts.boundary.subframe_emb", &[width, SUBSAMPLING])?.to_vec(),
            mel: Dense::load_conv(gguf, pool, "ts.boundary.mel_proj", mels, width)?,
            out: Dense::load(gguf, pool, "ts.boundary.classifier", width, 2)?,
            eps: gguf.f32(&key("group_norm_eps"))?,
            width,
            mels,
        })
    }

    /// 다시 놓은 가중치의 바이트 수.
    pub fn weights(&self) -> usize {
        let blocks = self.blocks.iter().flat_map(|block| [&block.conv, &block.point]);
        let all = blocks.chain([&self.encoder, &self.mel, &self.out]);
        all.map(|dense| dense.weight.bytes().len()).sum()
    }

    /// encoder 중간 출력(`[프레임][encoder width]`)과 mel(`[mel][stride]`)의 앞 `frames` 프레임으로 점수를 계산한다.
    pub fn run(&self, pool: &mut Pool, hidden: &mut [f32], mel: &[f32], scores: &mut [[f32; 2]]) {
        let (width, mels, frames) = (self.width, self.mels, mel.len() / self.mels);
        let encoded = frames.div_ceil(SUBSAMPLING);
        assert!(hidden.len() >= encoded * self.encoder.weight.cols() && scores.len() == frames);
        // 이 head는 단어 타임스탬프를 구할 때 한 번만 실행하므로 배열을 갖고 있지 않는다.
        let mut state = vec![0.0; frames * width];
        let mut hidden_out = vec![0.0; frames * width];
        let mut taps = vec![0.0; frames * KERNEL * width.max(mels)];
        // 프레임마다의 합. 마지막 자리에는 모든 프레임에서 구한 평균과 배율을 둔다.
        let mut sums = vec![[0.0f64; 2]; frames + 1];
        let scratch = [&self.encoder, &self.mel].map(|dense| dense.weight.scratch(frames));
        let mut scratch = vec![0; scratch[0].max(scratch[1]).max(self.blocks[0].conv.weight.scratch(frames))];

        let hidden = Shared::new(hidden);
        let (state, out) = (Shared::new(&mut state), Shared::new(&mut hidden_out));
        let (taps, sums) = (Shared::new(&mut taps), Shared::new(&mut sums));
        let scratch = Shared::new(&mut scratch);
        let shared_scores = Shared::new(scores.as_flattened_mut());
        let head = self;
        // SAFETY: 배열은 이 함수에서만 쓰고, 단계는 barrier로 나뉜다. 프레임마다 쓰는 범위는 겹치지 않는다.
        pool.run(&|worker| unsafe {
            let row = |frame: usize| frame * width..(frame + 1) * width;
            let each = || worker.chunks(frames, 16).flatten();

            head.encoder.run(worker, hidden, encoded, out, scratch);
            worker.barrier();
            for frame in each() {
                let to = state.get_mut(row(frame));
                to.copy_from_slice(out.get(row(frame / SUBSAMPLING)));
                vec::add(&head.places[row(frame % SUBSAMPLING)], to);
                let taps = taps.get_mut(frame * KERNEL * mels..(frame + 1) * KERNEL * mels);
                for (tap, out) in taps.chunks_exact_mut(mels).enumerate() {
                    match (frame + tap).checked_sub(KERNEL / 2).filter(|&from| from < frames) {
                        Some(from) => out.copy_from_slice(&mel[from * mels..(from + 1) * mels]),
                        None => out.fill(0.0),
                    }
                }
            }
            worker.barrier();
            head.mel.run(worker, taps, frames, out, scratch);
            worker.barrier();
            for frame in each() {
                vec::add(out.get(row(frame)), state.get_mut(row(frame)));
            }
            worker.barrier();

            for block in &head.blocks {
                // 모든 프레임의 평균과 분산으로 정규화한다. 더하는 순서가 스레드 수와 상관없게 프레임마다 합을 남긴다.
                for frame in each() {
                    let values = state.get(row(frame)).iter().map(|&value| f64::from(value));
                    sums.get_mut(frame..frame + 1)[0] = [values.clone().sum(), values.map(|value| value * value).sum()];
                }
                worker.barrier();
                for _ in worker.chunks(1, 1) {
                    let [sum, squares] =
                        sums.get(0..frames).iter().fold([0.0; 2], |[a, b], [sum, squares]| [a + sum, b + squares]);
                    let count = (frames * width) as f64;
                    let mean = sum / count;
                    let scale = 1.0 / (squares / count - mean * mean + f64::from(head.eps)).sqrt();
                    sums.get_mut(frames..frames + 1)[0] = [mean, scale];
                }
                worker.barrier();
                for frame in each() {
                    let [mean, scale] = sums.get(frames..frames + 1)[0].map(|value| value as f32);
                    let values = state.get(row(frame)).iter().zip(&block.scale).zip(&block.shift);
                    let to = out.get_mut(row(frame)).iter_mut();
                    to.zip(values).for_each(|(to, ((value, a), b))| *to = (value - mean) * scale * a + b);
                }
                worker.barrier();
                for frame in each() {
                    let taps = taps.get_mut(frame * KERNEL * width..(frame + 1) * KERNEL * width);
                    for (tap, to) in taps.chunks_exact_mut(width).enumerate() {
                        let from = (frame + tap * block.dilation).checked_sub(KERNEL / 2 * block.dilation);
                        match from.filter(|&from| from < frames) {
                            Some(from) => to.copy_from_slice(out.get(row(from))),
                            None => to.fill(0.0),
                        }
                    }
                }
                worker.barrier();
                block.conv.run(worker, taps, frames, out, scratch);
                worker.barrier();
                for frame in each() {
                    vec::gelu(out.get_mut(row(frame)));
                }
                worker.barrier();
                block.point.run(worker, out, frames, taps, scratch);
                worker.barrier();
                for frame in each() {
                    vec::add(taps.get(row(frame)), state.get_mut(row(frame)));
                }
                worker.barrier();
            }
            head.out.run(worker, state, frames, shared_scores, scratch);
        });
    }
}
