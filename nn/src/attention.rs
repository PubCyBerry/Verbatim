//! attention과 위치를 나타내는 회전. 모델들이 함께 쓴다.

use crate::kernels::vec;

/// head 하나의 크기의 한도.
pub(crate) const MAX_HEAD_WIDTH: usize = 512;

/// query 하나로 key마다의 비율을 구하고 value를 그 비율로 더한다. `keys`와 `values`는 `[위치][head_width]`고, 비율을 구하기 전에
/// 점수에 `scale`을 곱한다.
pub(crate) fn attend(query: &[f32], keys: &[u16], values: &[u16], scale: f32, weights: &mut [f32], out: &mut [f32]) {
    vec::dots_f16(query, keys, weights);
    vec::softmax(weights, scale);
    vec::weighted_sum_f16(weights, values, out);
}

/// 위치를 회전으로 나타내는 방법. 층의 종류마다 다를 수 있다.
#[derive(Clone, Debug)]
pub struct Rope {
    /// 위치가 하나 늘 때 좌표 쌍마다 도는 각.
    steps: Vec<f32>,
}

impl Rope {
    pub fn new(theta: f32, head_width: usize) -> Self {
        let power = |index: usize| f64::from((2 * index) as f32 / head_width as f32);
        let step = |index: usize| 1.0 / f64::from(theta).powf(power(index)) as f32;
        Self { steps: (0..head_width / 2).map(step).collect() }
    }

    /// 쌍마다 도는 각을 `factors`로 나눈다.
    pub fn slowed(mut self, factors: &[f32]) -> Self {
        self.steps.iter_mut().zip(factors).for_each(|(step, factor)| *step /= factor);
        self
    }

    /// 위치마다의 회전. `[위치][head_width / 2]`의 (cos, sin)이다.
    ///
    /// 모델을 학습한 코드처럼 각은 f32로, cos와 sin은 f64로 구한다.
    pub(crate) fn turns(&self, positions: usize) -> Vec<(f32, f32)> {
        let angle = |position: usize, step: &f32| f64::from(position as f32 * step);
        (0..positions)
            .flat_map(|position| self.steps.iter().map(move |step| angle(position, step)))
            .map(|angle| (angle.cos() as f32, angle.sin() as f32))
            .collect()
    }
}

/// `x`의 앞 절반과 뒤 절반을 좌표로 보고 회전한다.
pub(crate) fn turn(x: &mut [f32], turns: &[(f32, f32)]) {
    let (a, b) = x.split_at_mut(turns.len());
    for ((a, b), (cos, sin)) in a.iter_mut().zip(b).zip(turns) {
        (*a, *b) = (*a * cos - *b * sin, *b * cos + *a * sin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_pairs_turn() {
        let turns = Rope::new(10_000.0, 8).slowed(&[1.0, 1.0, 1e30, 1e30]).turns(4);
        let mut x = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        turn(&mut x, &turns[3 * 4..]);
        assert_eq!((x[2], x[3], x[6], x[7]), (3.0, 4.0, 7.0, 8.0));
        let (sin, cos) = 3f32.sin_cos();
        assert!((x[0] - (cos - 5.0 * sin)).abs() < 1e-5 && (x[4] - (5.0 * cos + sin)).abs() < 1e-5);
        assert_eq!(Rope::new(10_000.0, 8).turns(4)[3 * 4..][..2], turns[3 * 4..][..2]);
    }
}
