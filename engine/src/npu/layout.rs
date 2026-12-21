//! NPU용 encoder와 transcribe.cpp가 쓰는 tensor 배치 사이의 변환.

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

/// Whisper의 cross-attention key. encoder는 `[heads][head_dim][frames]`로 내고
/// transcribe.cpp는 `[frames][heads * head_dim]`을 받는다.
pub fn whisper_keys(src: &[f32], dst: &mut [f32], heads: usize, head_dim: usize, frames: usize) {
    transpose(src, dst, heads * head_dim, frames);
}

/// Whisper의 cross-attention value. encoder는 `[heads][frames][head_dim]`으로 내고
/// transcribe.cpp는 key와 같은 배치를 받는다.
pub fn whisper_values(src: &[f32], dst: &mut [f32], heads: usize, head_dim: usize, frames: usize) {
    for (head, rows) in src.chunks_exact(frames * head_dim).take(heads).enumerate() {
        for (frame, row) in rows.chunks_exact(head_dim).enumerate() {
            let at = (frame * heads + head) * head_dim;
            dst[at..at + head_dim].copy_from_slice(row);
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

    #[test]
    fn keys_and_values_end_up_in_the_same_layout() {
        let (heads, head_dim, frames) = (3, 4, 5);
        // 값에 자리를 적어 둔다: head, 채널, 프레임.
        let label = |h: usize, i: usize, t: usize| (h * 10_000 + i * 100 + t) as f32;
        let mut keys = Vec::new();
        let mut values = Vec::new();
        for h in 0..heads {
            keys.extend((0..head_dim).flat_map(|i| (0..frames).map(move |t| label(h, i, t))));
            values.extend((0..frames).flat_map(|t| (0..head_dim).map(move |i| label(h, i, t))));
        }
        let mut from_keys = vec![0.0; keys.len()];
        let mut from_values = vec![0.0; values.len()];
        whisper_keys(&keys, &mut from_keys, heads, head_dim, frames);
        whisper_values(&values, &mut from_values, heads, head_dim, frames);
        assert_eq!(from_keys, from_values);
        // 프레임 2, head 1의 채널 3.
        assert_eq!(from_keys[2 * heads * head_dim + head_dim + 3], label(1, 3, 2));
    }
}
