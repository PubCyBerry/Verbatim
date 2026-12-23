//! NPU용 encoder와 CPU가 쓰는 tensor 배치 사이의 변환.

/// `src[rows][cols]`를 `dst[cols][rows]`로 옮긴다. 캐시에 들어가는 작은 구역으로 나누어 처리한다.
pub fn transpose(src: &[f32], dst: &mut [f32], rows: usize, cols: usize) {
    const BLOCK: usize = 32;
    let (src, dst) = (&src[..rows * cols], &mut dst[..rows * cols]);
    for r0 in (0..rows).step_by(BLOCK) {
        for c0 in (0..cols).step_by(BLOCK) {
            for r in r0..(r0 + BLOCK).min(rows) {
                for c in c0..(c0 + BLOCK).min(cols) {
                    dst[c * rows + r] = src[r * cols + c];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transpose_swaps_rows_and_columns_across_blocks() {
        let (rows, cols) = (70, 45);
        let src: Vec<f32> = (0..rows * cols).map(|i| i as f32).collect();
        let mut dst = vec![0.0; src.len()];
        transpose(&src, &mut dst, rows, cols);
        for r in 0..rows {
            for c in 0..cols {
                assert_eq!(dst[c * rows + r], src[r * cols + c]);
            }
        }
    }
}
