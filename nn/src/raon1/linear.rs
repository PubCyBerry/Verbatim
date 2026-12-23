//! 선형 attention의 상태를 토큰 하나만큼 갱신하는 계산.
//!
//! head마다 `[value][key]` 행렬 하나를 상태로 둔다. 토큰이 오면 상태를 key의 자리마다 정한 비율로 줄이고, 그 key로 읽은
//! 값과 새 value의 차이를 더한다. 그래서 글이 길어도 상태의 크기는 그대로지만, 앞의 상태로 되돌릴 수는 없다.

/// 토큰 하나가 head 하나의 상태를 바꾸는 값. 세 배열과 숫자 하나를 이어 둔 것이다.
pub struct Update<'a> {
    pub key: &'a [f32],
    pub value: &'a [f32],
    /// 상태에 남는 비율.
    pub keep: &'a [f32],
    /// 차이를 더하는 비율.
    pub rate: f32,
}

impl<'a> Update<'a> {
    /// head의 크기가 `width`일 때 갱신 하나가 차지하는 값의 수.
    pub const fn size(width: usize) -> usize {
        3 * width + 1
    }

    pub fn of(values: &'a [f32], width: usize) -> Self {
        let (key, rest) = values.split_at(width);
        let (value, rest) = rest.split_at(width);
        let (keep, rate) = rest.split_at(width);
        Self { key, value, keep, rate: rate[0] }
    }

    /// 상태를 바꾼다.
    pub fn apply(&self, state: &mut [f32]) {
        for (row, value) in state.chunks_exact_mut(self.key.len()).zip(self.value) {
            self.change(row, *value);
        }
    }

    /// 상태를 바꾸고, 바뀐 상태를 `query`로 읽은 값을 `out`에 쓴다. 상태는 [`apply`](Self::apply)와 비트까지 같다.
    pub fn apply_and_read(&self, state: &mut [f32], query: &[f32], out: &mut [f32]) {
        for ((row, value), out) in state.chunks_exact_mut(self.key.len()).zip(self.value).zip(out) {
            self.change(row, *value);
            *out = crate::kernels::vec::dot(row, query);
        }
    }

    #[inline]
    fn change(&self, row: &mut [f32], value: f32) {
        let mut sums = [0f32; 16];
        let (rows, keeps, keys) = (row.as_chunks_mut::<16>(), self.keep.as_chunks::<16>(), self.key.as_chunks::<16>());
        for ((row, keep), key) in rows.0.iter_mut().zip(keeps.0).zip(keys.0) {
            for lane in 0..16 {
                row[lane] *= keep[lane];
                sums[lane] += row[lane] * key[lane];
            }
        }
        let mut found: f32 = sums.iter().sum();
        for ((row, keep), key) in rows.1.iter_mut().zip(keeps.1).zip(keys.1) {
            *row *= keep;
            found += *row * key;
        }
        crate::kernels::vec::axpy(self.rate * (value - found), self.key, row);
    }
}

/// `x`를 길이가 `scale`이 되도록 늘이거나 줄인다. 길이가 거의 0이면 그만큼만 늘인다.
pub fn set_length(x: &mut [f32], scale: f32) {
    let length = crate::kernels::vec::dot(x, x).sqrt().max(1e-6);
    let scale = scale / length;
    x.iter_mut().for_each(|x| *x *= scale);
}

/// `ln(sigmoid(x))`
pub fn log_sigmoid(x: f32) -> f32 {
    x.min(0.0) - (-x.abs()).exp().ln_1p()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_moves_the_state_towards_the_value() {
        let width = 20;
        let wave = |seed: f32| (0..width).map(|i| (i as f32 * seed).sin()).collect::<Vec<f32>>();
        let (mut key, value, query) = (wave(0.7), wave(0.3), wave(1.1));
        set_length(&mut key, 1.0);
        let keep = vec![0.9; width];
        let update = Update { key: &key, value: &value, keep: &keep, rate: 0.25 };
        let old: Vec<f32> = (0..width * width).map(|i| (i as f32 * 0.05).cos()).collect();
        let (mut state, mut same, mut out) = (old.clone(), old.clone(), vec![0.0; width]);
        update.apply_and_read(&mut state, &query, &mut out);
        update.apply(&mut same);
        assert_eq!(state, same);
        for row in 0..width {
            let kept: Vec<f32> = old[row * width..][..width].iter().map(|x| x * 0.9).collect();
            let miss = value[row] - kept.iter().zip(&key).map(|(a, b)| a * b).sum::<f32>();
            let mut read = 0.0;
            for at in 0..width {
                let expected = kept[at] + 0.25 * miss * key[at];
                assert!((state[row * width + at] - expected).abs() < 1e-5);
                read += expected * query[at];
            }
            assert!((out[row] - read).abs() < 1e-4);
        }
    }

    #[test]
    fn log_sigmoid_does_not_overflow() {
        assert!((log_sigmoid(0.0) + std::f32::consts::LN_2).abs() < 1e-6);
        assert_eq!(log_sigmoid(-200.0), -200.0);
        assert_eq!(log_sigmoid(200.0), 0.0);
    }
}
