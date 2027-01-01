//! f32 행렬곱과 depthwise 합성곱. 모든 스레드가 같은 인자로 부른다.

use super::{
    Shared, Worker,
    cpu::{Cpu, cpu},
};

/// `gemm`의 커널이 한 번에 계산하는 출력의 크기.
pub(super) const MR: usize = 8;
pub(super) const NR: usize = 12;
/// 한 번에 곱하는 깊이. B의 panel 하나(`DEPTH * NR * 4`바이트)가 L1 cache에 들어간다.
pub(super) const DEPTH: usize = 512;

/// 행 우선 행렬의 일부. `step`은 행의 간격(원소 수)이다. 슬라이스는 조각 안에서만 만들 수 있으므로 [`Shared`]로 받는다.
#[derive(Clone, Copy)]
pub struct Rows<'a> {
    pub data: Shared<'a, f32>,
    pub step: usize,
}

/// `gemm`의 오른쪽 행렬.
#[derive(Clone, Copy)]
pub enum Rhs<'a> {
    /// `depth` × `n`: attention의 비율과 V를 곱할 때.
    Plain(Rows<'a>),
    /// `n` × `depth`: Q와 전치한 K를 곱할 때.
    Transposed(Rows<'a>),
}

/// 행렬곱의 크기: 출력은 `m` × `n`이고 `depth`개를 더한다.
#[derive(Clone, Copy)]
pub struct Shape {
    pub m: usize,
    pub n: usize,
    pub depth: usize,
}

/// [`gemm`]에 필요한 작업 공간의 f32 수.
pub fn gemm_scratch(shape: Shape) -> usize {
    (shape.m.next_multiple_of(MR) + shape.n.next_multiple_of(NR)) * shape.depth.min(DEPTH)
}

/// `out = a · b`. `a`는 `m` × `depth`, `out`은 `m` × `n`이고 `out`의 행 간격은 `out_step`이다.
///
/// # Safety
/// 부르는 동안 `a`와 `b`에 쓰거나 `out`과 `scratch`를 쓰는 다른 코드가 없어야 한다.
pub unsafe fn gemm(
    worker: &Worker,
    shape: Shape,
    a: Rows,
    b: Rhs,
    out: Shared<f32>,
    out_step: usize,
    scratch: Shared<f32>,
) {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { gemm_on(cpu(), worker, shape, a, b, out, out_step, scratch) };
}

/// # Safety
/// [`gemm`]과 같고, `cpu`가 이 기기에서 실행할 수 있는 것이어야 한다.
#[allow(clippy::too_many_arguments)]
unsafe fn gemm_on(
    cpu: &Cpu,
    worker: &Worker,
    shape: Shape,
    a: Rows,
    b: Rhs,
    out: Shared<f32>,
    out_step: usize,
    scratch: Shared<f32>,
) {
    let Shape { m, n, depth } = shape;
    assert!(a.step >= depth && out_step >= n);
    if depth == 0 {
        for row in worker.chunks(m, 1).flatten() {
            // SAFETY: 행마다 쓰는 자리가 다르다.
            unsafe { out.get_mut(row * out_step..row * out_step + n) }.fill(0.0);
        }
        worker.barrier();
        return;
    }
    let (groups, panels) = (m.div_ceil(MR), n.div_ceil(NR));
    for start in (0..depth).step_by(DEPTH) {
        let deep = DEPTH.min(depth - start);
        let (a_size, b_size) = (deep * MR, deep * NR);
        let b_start = groups * a_size;
        // A는 커널이 읽는 순서로 8행씩, B는 12열씩 옮겨 놓는다.
        for part in worker.chunks(groups + panels, 1).flatten() {
            if part < groups {
                // SAFETY: 묶음마다 자기 자리에만 쓴다.
                let to = unsafe { scratch.get_mut(part * a_size..(part + 1) * a_size) };
                to.fill(0.0);
                for (lane, row) in (part * MR..m.min((part + 1) * MR)).enumerate() {
                    let at = row * a.step + start;
                    // SAFETY: 부르는 동안 A에 쓰는 코드가 없다.
                    let from = unsafe { a.data.get(at..at + deep) };
                    to[lane..].iter_mut().step_by(MR).zip(from).for_each(|(to, from)| *to = *from);
                }
            } else {
                let panel = part - groups;
                // SAFETY: 위와 같다. B에 쓰는 코드도 없다.
                unsafe {
                    let to = scratch.get_mut(b_start + panel * b_size..b_start + (panel + 1) * b_size);
                    pack_b(b, start, panel * NR..n.min((panel + 1) * NR), to);
                }
            }
        }
        worker.barrier();

        // B의 panel 하나를 L1 cache에 두고 A의 여러 묶음과 곱한다.
        let down = groups.div_ceil(8);
        for piece in worker.chunks(down * panels, worker.step(down * panels)).flatten() {
            let (panel, rows) = (piece / down, piece % down * 8..groups.min((piece % down + 1) * 8));
            let width = NR.min(n - panel * NR);
            let b = scratch.at(b_start + panel * b_size, b_size).cast_const();
            for group in rows {
                let a = scratch.at(group * a_size, a_size).cast_const();
                let first = group * MR;
                // 커널은 출력에 더한다. 끝이 맞지 않는 자리도 같은 커널을 쓰도록 따로 계산해 옮긴다.
                let mut spare = [0f32; MR * NR];
                // SAFETY: A와 B는 위에서 커널의 크기로 채웠다.
                unsafe { (cpu.gemm)(deep, a, b, spare.as_mut_ptr(), NR * size_of::<f32>()) };
                for (row, spare) in (first..m.min(first + MR)).zip(spare.as_chunks::<NR>().0) {
                    let at = row * out_step + panel * NR;
                    // SAFETY: 조각마다 쓰는 행이나 열이 다르다.
                    let out = unsafe { out.get_mut(at..at + width) };
                    if start == 0 {
                        out.copy_from_slice(&spare[..width]);
                    } else {
                        out.iter_mut().zip(spare).for_each(|(out, value)| *out += value);
                    }
                }
            }
        }
        worker.barrier();
    }
}

/// B의 열 `columns`에서 깊이 `start`부터를 깊이마다 `NR`개씩 놓는다. 모자라는 열은 0이다.
///
/// # Safety
/// [`Shared::get`]으로 B를 읽을 수 있는 곳에서 불러야 한다.
unsafe fn pack_b(b: Rhs, start: usize, columns: std::ops::Range<usize>, out: &mut [f32]) {
    out.fill(0.0);
    let deep = out.len() / NR;
    match b {
        Rhs::Plain(b) => {
            for (k, out) in out.as_chunks_mut::<NR>().0.iter_mut().enumerate() {
                let at = (start + k) * b.step;
                // SAFETY: 부르는 쪽이 보장한다.
                let from = unsafe { b.data.get(at + columns.start..at + columns.end) };
                out[..from.len()].copy_from_slice(from);
            }
        }
        Rhs::Transposed(b) => {
            for (lane, column) in columns.enumerate() {
                let at = column * b.step + start;
                // SAFETY: 부르는 쪽이 보장한다.
                let from = unsafe { b.data.get(at..at + deep) };
                out[lane..].iter_mut().step_by(NR).zip(from).for_each(|(out, from)| *out = *from);
            }
        }
    }
}

/// 채널마다 따로 하는 1차원 합성곱. `x`와 `out`은 시점 × `channels`, `weights`는 kernel 길이 × `channels`다.
///
/// `x`의 앞에 0을 `left`개 시점만큼 붙인 것으로 계산하고, 뒤도 출력의 시점 수에 맞게 0으로 채운다. bias는 더하지
/// 않는다.
///
/// # Safety
/// 부르는 동안 `x`에 쓰거나 `out`을 쓰는 다른 코드가 없어야 한다.
pub unsafe fn depthwise_conv1d(
    worker: &Worker,
    x: Shared<f32>,
    weights: &[f32],
    channels: usize,
    left: usize,
    out: Shared<f32>,
) {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { depthwise_on(cpu(), worker, x, weights, channels, left, out) };
}

/// # Safety
/// [`depthwise_conv1d`]와 같고, `cpu`가 이 기기에서 실행할 수 있는 것이어야 한다.
unsafe fn depthwise_on(
    cpu: &Cpu,
    worker: &Worker,
    x: Shared<f32>,
    weights: &[f32],
    channels: usize,
    left: usize,
    out: Shared<f32>,
) {
    const WIDTH: usize = 32;
    let sizes = [x.len(), weights.len(), out.len()];
    assert!(sizes.iter().all(|size| size.is_multiple_of(channels)));
    let [times, length, steps] = sizes.map(|size| size / channels);
    for t in worker.chunks(steps, worker.step(steps)).flatten() {
        // SAFETY: 시점마다 쓰는 자리가 다르다.
        let out = unsafe { out.get_mut(t * channels..(t + 1) * channels) };
        // 입력이 있는 kernel 자리만 곱한다.
        let first = left.saturating_sub(t).min(length);
        let last = (times + left).saturating_sub(t).clamp(first, length);
        let count = last - first;
        if count == 0 {
            out.fill(0.0);
            continue;
        }
        for (index, out) in out.chunks_mut(WIDTH).enumerate() {
            let (channel, width) = (index * WIDTH, out.len());
            let at = (t + first - left) * channels + channel;
            // SAFETY: 부르는 동안 입력에 쓰는 코드가 없다.
            let x = unsafe { x.get(at..at + (count - 1) * channels + width) };
            let w = &weights[first * channels + channel..][..(count - 1) * channels + width];
            if width == WIDTH {
                let step = channels * size_of::<f32>();
                // SAFETY: 위에서 자른 범위만 읽고, 출력은 32개다.
                unsafe { (cpu.depthwise)(count, x.as_ptr(), step, w.as_ptr(), step, out.as_mut_ptr()) };
            } else {
                out.fill(0.0);
                for (x, w) in x.chunks(channels).zip(w.chunks(channels)) {
                    out.iter_mut().zip(x).zip(w).for_each(|((out, x), w)| *out = x.mul_add(*w, *out));
                }
            }
        }
    }
    worker.barrier();
}

#[cfg(test)]
mod tests {
    use super::{
        super::{Pool, cpu::available, vec::tests::Random},
        *,
    };

    fn random(count: usize, random: &mut Random) -> Vec<f32> {
        (0..count).map(|_| random.normal()).collect()
    }

    fn close(a: &[f32], b: &[f64]) {
        for (a, b) in a.iter().zip(b) {
            assert!((f64::from(*a) - b).abs() < 1e-3, "{a} {b}");
        }
    }

    #[test]
    fn gemm_matches_the_definition() {
        let mut seed = Random(6);
        for (m, n, depth) in [(1, 1, 1), (8, 12, 5), (7, 13, 3), (17, 30, 64), (3, 200, 700), (130, 25, 40), (2, 3, 0)]
        {
            let shape = Shape { m, n, depth };
            let (a_step, b_step, out_step) = (depth + 3, n.max(depth) + 1, n + 2);
            let a = random(m * a_step, &mut seed);
            let b = random(n.max(depth) * b_step, &mut seed);
            let lhs = Rows { data: Shared::read_only(&a), step: a_step };
            for transposed in [false, true] {
                let at = |k: usize, j: usize| if transposed { b[j * b_step + k] } else { b[k * b_step + j] };
                let rows = Rows { data: Shared::read_only(&b), step: b_step };
                let rhs = if transposed { Rhs::Transposed(rows) } else { Rhs::Plain(rows) };
                let mut results = Vec::new();
                for cpu in available() {
                    for threads in [1, 4] {
                        let mut out = vec![9f32; m * out_step];
                        let mut scratch = vec![f32::NAN; gemm_scratch(shape)];
                        let (shared, scratch) = (Shared::new(&mut out), Shared::new(&mut scratch));
                        // SAFETY: 배열은 이 호출에서만 쓴다.
                        Pool::new(threads)
                            .run(&|worker| unsafe { gemm_on(cpu, worker, shape, lhs, rhs, shared, out_step, scratch) });
                        results.push(out);
                    }
                }
                assert!(results.iter().all(|out| *out == results[0]));
                for (i, out) in results[0].chunks(out_step).enumerate() {
                    let exact: Vec<f64> = (0..n)
                        .map(|j| (0..depth).map(|k| f64::from(a[i * a_step + k]) * f64::from(at(k, j))).sum())
                        .collect();
                    close(&out[..n], &exact);
                    assert_eq!(out[n..], [9.0; 2]);
                }
            }
        }
    }

    #[test]
    fn depthwise_matches_the_definition() {
        let mut seed = Random(8);
        for (times, channels, length, left) in
            [(1, 1, 1, 0), (20, 40, 9, 4), (5, 64, 31, 15), (12, 33, 9, 8), (3, 32, 9, 0), (90, 96, 31, 15)]
        {
            let x = random(times * channels, &mut seed);
            let weights = random(length * channels, &mut seed);
            let mut exact = vec![0f64; times * channels];
            for (i, exact) in exact.iter_mut().enumerate() {
                let (t, c) = (i / channels, i % channels);
                for k in (0..length).filter(|k| (left..left + times).contains(&(t + k))) {
                    *exact += f64::from(x[(t + k - left) * channels + c]) * f64::from(weights[k * channels + c]);
                }
            }
            let results: Vec<_> = available()
                .into_iter()
                .map(|cpu| {
                    let mut out = vec![9f32; times * channels];
                    let shared = Shared::new(&mut out);
                    // SAFETY: 배열은 이 호출에서만 쓴다.
                    Pool::new(3).run(&|worker| unsafe {
                        depthwise_on(cpu, worker, Shared::read_only(&x), &weights, channels, left, shared)
                    });
                    out
                })
                .collect();
            close(&results[0], &exact);
            assert!(results.iter().all(|out| *out == results[0]));
        }
    }
}
