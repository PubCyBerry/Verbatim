//! 층 사이를 잇는 네 줄의 값.
//!
//! 보통의 모델은 층의 출력을 한 줄에 더해 간다. 이 모델은 네 줄을 두고, 토큰마다 그 값으로 비율을 정해 네 줄을 섞어 층에
//! 넣고, 출력도 줄마다 다른 비율로 더한다.

use crate::{
    Result,
    gguf::{Gguf, Table},
    kernels::vec,
};

pub const STREAMS: usize = 4;
/// 토큰마다 정하는 비율의 수: 읽는 비율, 출력을 더하는 비율, 줄과 줄을 섞는 비율.
pub const RATIOS: usize = 2 * STREAMS + STREAMS * STREAMS;
/// 비율을 만드는 값의 수. 줄과 줄을 섞는 비율은 값 9개로 정해진다.
pub const SCORES: usize = 2 * STREAMS + (STREAMS - 1) * (STREAMS - 1);

/// 네 줄을 읽고 쓰는 비율을 정하는 가중치. attention과 feed-forward의 앞에 하나씩 있다.
pub struct Mixer {
    /// `[SCORES][STREAMS * width]`
    pub weights: Table,
    base: [f32; SCORES],
    /// 섞는 비율 16개가 `SCORES`개의 값에 따라 바뀌는 정도, 그 비율이 0 아래로 내려가지 않게 하는 한계, 기준값.
    slopes: [[f32; SCORES]; STREAMS * STREAMS],
    limits: [f32; STREAMS * STREAMS],
    center: [f32; STREAMS * STREAMS],
}

impl Mixer {
    /// `name`은 `blk.0.hc_attn`처럼 텐서 이름의 앞부분이다.
    pub fn load(gguf: &Gguf, name: &str, width: usize) -> Result<Self> {
        const CELLS: usize = STREAMS * STREAMS;
        let chart = gguf.floats(&format!("{name}_chart.weight"), &[CELLS * (SCORES + 2)])?;
        let (slopes, rest) = chart.split_at(CELLS * SCORES);
        let (limits, center) = rest.split_at(CELLS);
        let base = gguf.floats(&format!("{name}_base.weight"), &[SCORES])?;
        Ok(Self {
            weights: gguf.half_table(&format!("{name}_fn.weight"), &[STREAMS * width, SCORES])?,
            base: std::array::from_fn(|i| base[i]),
            slopes: std::array::from_fn(|cell| std::array::from_fn(|i| slopes[cell * SCORES + i])),
            limits: std::array::from_fn(|i| limits[i]),
            center: std::array::from_fn(|i| center[i]),
        })
    }

    /// 네 줄 `streams`와 `weights`의 곱 `scores`로 비율을 정한다. `scores`는 바꾼다.
    pub fn ratios(&self, streams: &[f32], eps: f32, scores: &mut [f32], out: &mut [f32]) {
        let scale = 1.0 / (vec::dot(streams, streams) / streams.len() as f32 + eps).sqrt();
        scores.iter_mut().zip(self.base).for_each(|(score, base)| *score = *score * scale + base);
        let (gates, cells) = out.split_at_mut(2 * STREAMS);
        gates.iter_mut().zip(&*scores).for_each(|(gate, score)| *gate = 1.0 / (1.0 + (-score).exp()));
        for (cell, slopes) in cells.iter_mut().zip(&self.slopes) {
            *cell = slopes.iter().zip(&*scores).map(|(slope, score)| slope * score).sum();
        }
        let over = cells.iter().zip(self.limits).fold(0f32, |over, (cell, limit)| over.max(*cell * limit));
        cells.iter_mut().zip(self.center).for_each(|(cell, center)| *cell = center + *cell / (1.0 + over));
    }
}

/// 층에 넣을 값: 네 줄을 읽는 비율로 더한 것.
pub fn read(ratios: &[f32], streams: &[f32], out: &mut [f32]) {
    vec::weighted_sum(&ratios[..STREAMS], streams, out);
}

/// 네 줄을 섞고 층의 출력 `added`를 더한다.
pub fn write(ratios: &[f32], added: &[f32], streams: &mut [f32]) {
    const PART: usize = 32;
    let width = added.len();
    let (gates, cells) = ratios[STREAMS..].split_at(STREAMS);
    for start in (0..width).step_by(PART) {
        let count = PART.min(width - start);
        let mut old = [[0f32; PART]; STREAMS];
        for (row, old) in old.iter_mut().enumerate() {
            old[..count].copy_from_slice(&streams[row * width + start..][..count]);
        }
        let mut more = [0f32; PART];
        more[..count].copy_from_slice(&added[start..start + count]);
        for (row, gate) in gates.iter().enumerate() {
            let mut new = more.map(|more| more * gate);
            // `cells`의 줄은 섞기 전의 줄이고 칸은 섞은 뒤의 줄이다.
            for (old, cells) in old.iter().zip(cells.as_chunks::<STREAMS>().0) {
                new.iter_mut().zip(old).for_each(|(new, old)| *new += cells[row] * old);
            }
            streams[row * width + start..][..count].copy_from_slice(&new[..count]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_follows_the_ratios() {
        let width = 37;
        let mut streams: Vec<f32> = (0..STREAMS * width).map(|i| (i as f32 * 0.37).sin()).collect();
        let added: Vec<f32> = (0..width).map(|i| (i as f32 * 0.11).cos()).collect();
        let ratios: Vec<f32> = (0..RATIOS).map(|i| i as f32 * 0.05 - 0.3).collect();
        let old = streams.clone();
        write(&ratios, &added, &mut streams);
        for to in 0..STREAMS {
            for at in 0..width {
                let mixed: f32 =
                    (0..STREAMS).map(|from| ratios[8 + from * STREAMS + to] * old[from * width + at]).sum();
                let expected = mixed + ratios[STREAMS + to] * added[at];
                assert!((streams[to * width + at] - expected).abs() < 1e-5);
            }
        }
    }
}
