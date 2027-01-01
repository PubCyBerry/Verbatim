//! 모든 프레임이 서로를 보는 multi-head attention. encoder가 함께 쓴다.

use super::{
    Shared, Worker,
    cpu::{Cpu, cpu},
    float::{DEPTH, MR, NR},
    vec,
};

/// head마다 나눠 놓인 값. head `h`, 프레임 `t`의 값은 `h * head + t * frame`에서 시작한다.
#[derive(Clone, Copy)]
pub struct Heads<'a> {
    pub data: Shared<'a, f32>,
    pub head: usize,
    pub frame: usize,
}

#[derive(Clone, Copy)]
pub struct Attention {
    pub heads: usize,
    /// query의 수. 결과도 이만큼이다.
    pub queries: usize,
    /// key와 value의 수.
    pub count: usize,
    pub width: usize,
}

impl Attention {
    fn keys(&self) -> usize {
        self.count.next_multiple_of(NR) * self.width
    }

    fn values(&self) -> usize {
        self.width.next_multiple_of(NR) * self.count
    }

    /// 스레드마다 쓰는 크기. query 8개의 점수, 그것을 커널의 순서로 놓은 것, query 8개와 결과다.
    fn own(&self) -> usize {
        MR * (self.count.next_multiple_of(NR) + self.count + self.width + self.width.next_multiple_of(NR))
    }

    pub fn scratch(&self, threads: usize) -> usize {
        self.heads * (self.keys() + self.values()) + threads * self.own()
    }
}

/// head마다 `softmax(queries * keys^T / sqrt(width)) * values`를 구한다. 모든 스레드가 같은 인자로 부르고, 돌아오면 모두 끝나 있다.
///
/// 점수를 모두 구한 뒤에 다음 계산으로 가지 않고, query 8개씩 끝까지 계산한다. 점수가 L1 cache에 남아 있고, 스레드를 head마다 여러 번
/// 맞추지 않아도 된다.
///
/// # Safety
/// 부르는 동안 세 입력에 쓰는 코드와, `out`과 `scratch`를 쓰는 다른 코드가 없어야 한다. `out`의 자리는 서로 겹치지 않아야 한다.
pub unsafe fn attention(
    worker: &Worker,
    shape: Attention,
    [queries, keys, values]: [Heads; 3],
    out: Heads,
    scratch: Shared<f32>,
) {
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { attention_on(cpu(), worker, shape, [queries, keys, values], out, scratch) };
}

unsafe fn attention_on(
    cpu: &Cpu,
    worker: &Worker,
    shape: Attention,
    [queries, keys, values]: [Heads; 3],
    out: Heads,
    scratch: Shared<f32>,
) {
    let Attention { heads, queries: rows, count, width } = shape;
    assert!(count > 0 && width > 0 && width <= DEPTH);
    let (key_panels, value_panels) = (count.div_ceil(NR), width.div_ceil(NR));
    let (panels, packed) = (key_panels + value_panels, shape.keys() + shape.values());
    for part in worker.chunks(heads * panels, worker.step(heads * panels)).flatten() {
        let (head, panel) = (part / panels, part % panels);
        let base = head * packed;
        // SAFETY: panel마다 자기 자리에만 쓰고, 입력에 쓰는 코드가 없다.
        unsafe {
            if panel < key_panels {
                let size = NR * width;
                let to = scratch.get_mut(base + panel * size..base + (panel + 1) * size);
                let rows = panel * NR..count.min((panel + 1) * NR);
                interleave::<NR>(to, rows.map(|t| row(keys, head, t, 0..width)));
            } else {
                let (panel, size) = (panel - key_panels, NR * count);
                let start = base + shape.keys() + panel * size;
                let to = scratch.get_mut(start..start + size);
                let columns = panel * NR..width.min((panel + 1) * NR);
                for (t, to) in to.as_chunks_mut::<NR>().0.iter_mut().enumerate() {
                    let from = row(values, head, t, columns.clone());
                    to[..from.len()].copy_from_slice(from);
                    to[from.len()..].fill(0.0);
                }
            }
        }
    }
    worker.barrier();

    let (groups, own) = (rows.div_ceil(MR), shape.own());
    let (score_step, out_step) = (key_panels * NR, value_panels * NR);
    let scale = 1.0 / (width as f32).sqrt();
    for part in worker.chunks(heads * groups, worker.step(heads * groups)).flatten() {
        let (head, group) = (part / groups, part % groups);
        let mine = group * MR..rows.min((group + 1) * MR);
        let base = head * packed;
        let start = heads * packed + worker.index * own;
        // SAFETY: 이 자리는 이 스레드만 쓴다.
        let own = unsafe { scratch.get_mut(start..start + own) };
        let (query, rest) = own.split_at_mut(MR * width);
        let (scores, rest) = rest.split_at_mut(MR * score_step);
        let (weights, sums) = rest.split_at_mut(MR * count);
        // SAFETY: query에 쓰는 코드가 없다.
        interleave::<MR>(query, mine.clone().map(|t| unsafe { row(queries, head, t, 0..width) }));
        scores.fill(0.0);
        for panel in 0..key_panels {
            let keys = scratch.at(base + panel * NR * width, NR * width).cast_const();
            let to = scores[panel * NR..].as_mut_ptr();
            // SAFETY: 커널은 깊이마다 query 8개와 key 12개를 읽고, 8행의 12열에 더한다.
            unsafe { (cpu.gemm)(width, query.as_ptr(), keys, to, score_step * size_of::<f32>()) };
        }
        for scores in scores.chunks_exact_mut(score_step).take(mine.len()) {
            vec::softmax_on(cpu, &mut scores[..count], scale);
        }
        interleave::<MR>(weights, scores.chunks_exact(score_step).take(mine.len()).map(|row| &row[..count]));

        sums.fill(0.0);
        for from in (0..count).step_by(DEPTH) {
            let deep = DEPTH.min(count - from);
            for panel in 0..value_panels {
                let at = base + shape.keys() + (panel * count + from) * NR;
                let values = scratch.at(at, deep * NR).cast_const();
                let to = sums[panel * NR..].as_mut_ptr();
                // SAFETY: 위와 같다. 커널은 `deep`개를 더한 다음 출력에 더한다.
                unsafe { (cpu.gemm)(deep, weights[from * MR..].as_ptr(), values, to, out_step * size_of::<f32>()) };
            }
        }
        for (t, sums) in mine.zip(sums.chunks_exact(out_step)) {
            let at = head * out.head + t * out.frame;
            // SAFETY: (head, 프레임)마다 쓰는 자리가 다르다.
            unsafe { out.data.get_mut(at..at + width) }.copy_from_slice(&sums[..width]);
        }
    }
    worker.barrier();
}

/// # Safety
/// 이 자리에 쓰는 코드가 없어야 한다.
unsafe fn row<'a>(heads: Heads<'a>, head: usize, frame: usize, columns: std::ops::Range<usize>) -> &'a [f32] {
    let at = head * heads.head + frame * heads.frame;
    // SAFETY: 부르는 쪽이 보장한다.
    unsafe { heads.data.get(at + columns.start..at + columns.end) }
}

/// 행 `N`개를 열마다 이어 놓는다. 모자라는 행은 0이다.
fn interleave<'a, const N: usize>(out: &mut [f32], rows: impl Iterator<Item = &'a [f32]>) {
    let out = out.as_chunks_mut::<N>().0;
    let mut filled = 0;
    for (lane, row) in rows.enumerate() {
        out.iter_mut().zip(row).for_each(|(out, x)| out[lane] = *x);
        filled = lane + 1;
    }
    if filled < N {
        out.iter_mut().for_each(|out| out[filled..].fill(0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{Pool, Rhs, Rows, Shape, cpu::available, gemm, gemm_scratch, vec::tests::Random},
        *,
    };

    /// 두 행렬곱과 softmax를 따로 부르는 방법.
    fn in_steps(shape: Attention, [queries, keys, values]: [&[f32]; 3]) -> Vec<f32> {
        let Attention { heads, queries: rows, count, width } = shape;
        let score = Shape { m: rows, n: count, depth: width };
        let mix = Shape { m: rows, n: width, depth: count };
        let (mut out, mut weights) = (vec![0.0; heads * rows * width], vec![0.0; rows * count]);
        let mut scratch = vec![0.0; gemm_scratch(score).max(gemm_scratch(mix))];
        for head in 0..heads {
            let part = |x: &[f32], count: usize| x[head * count * width..(head + 1) * count * width].to_vec();
            let (queries, keys, values) = (part(queries, rows), part(keys, count), part(values, count));
            let of = |data, step| Rows { data: Shared::read_only(data), step };
            let shared = Shared::new(&mut weights);
            let room = Shared::new(&mut scratch);
            // SAFETY: 배열은 이 호출에서만 쓴다.
            Pool::new(1).run(&|worker| unsafe {
                gemm(worker, score, of(&queries, width), Rhs::Transposed(of(&keys, width)), shared, count, room)
            });
            weights.chunks_mut(count).for_each(|row| vec::softmax(row, 1.0 / (width as f32).sqrt()));
            let to = Shared::new(&mut out[head * rows * width..(head + 1) * rows * width]);
            let room = Shared::new(&mut scratch);
            // SAFETY: 위와 같다.
            Pool::new(1).run(&|worker| unsafe {
                gemm(worker, mix, of(&weights, count), Rhs::Plain(of(&values, width)), to, width, room)
            });
        }
        out
    }

    #[test]
    fn it_gives_the_same_bits_as_doing_each_step_for_all_frames() {
        let mut seed = Random(11);
        for (heads, queries, count, width) in
            [(1, 1, 1, 1), (2, 7, 7, 8), (3, 9, 25, 20), (8, 40, 130, 64), (2, 684, 684, 64), (1, 3, 1500, 64)]
        {
            let shape = Attention { heads, queries, count, width };
            let mut random = |count: usize| (0..heads * count * width).map(|_| seed.normal()).collect::<Vec<f32>>();
            let (q, k, v) = (random(queries), random(count), random(count));
            let expected = in_steps(shape, [&q, &k, &v]);
            for cpu in available() {
                for threads in [1, 3] {
                    let mut out = vec![9f32; heads * queries * width];
                    let mut scratch = vec![f32::NAN; shape.scratch(threads)];
                    let of =
                        |data, count: usize| Heads { data: Shared::read_only(data), head: count * width, frame: width };
                    let to = Heads { data: Shared::new(&mut out), head: queries * width, frame: width };
                    let (scratch, inputs) =
                        (Shared::new(&mut scratch), [of(&q, queries), of(&k, count), of(&v, count)]);
                    // SAFETY: 배열은 이 호출에서만 쓴다.
                    Pool::new(threads).run(&|worker| unsafe { attention_on(cpu, worker, shape, inputs, to, scratch) });
                    assert!(out == expected, "{heads} {queries} {count} {width} on {} with {threads}", cpu.name);
                }
            }
        }
    }

    #[test]
    fn heads_may_lie_side_by_side() {
        let mut seed = Random(12);
        let (heads, count, width) = (4, 21, 16);
        let shape = Attention { heads, queries: count, count, width };
        // `[프레임][query, key, value][head][width]`
        let wide: Vec<f32> = (0..count * 3 * heads * width).map(|_| seed.normal()).collect();
        let apart = |part: usize| -> Vec<f32> {
            let at = |head: usize, frame: usize| (frame * 3 + part) * heads * width + head * width;
            let row = |head, frame| wide[at(head, frame)..][..width].to_vec();
            (0..heads).flat_map(|head| (0..count).flat_map(move |frame| row(head, frame))).collect()
        };
        let expected = in_steps(shape, [&apart(0), &apart(1), &apart(2)]);
        let mut out = vec![0f32; count * heads * width];
        let mut scratch = vec![0.0; shape.scratch(2)];
        let data = Shared::read_only(&wide);
        let step = heads * width;
        let (to, scratch) =
            (Heads { data: Shared::new(&mut out), head: width, frame: step }, Shared::new(&mut scratch));
        Pool::new(2).run(&|worker| {
            // SAFETY: 배열은 이 호출에서만 쓴다.
            unsafe {
                let part = |n: usize| Heads { data: data.part(n * step..wide.len()), head: width, frame: 3 * step };
                attention(worker, shape, [part(0), part(1), part(2)], to, scratch);
            }
        });
        for (frame, row) in out.chunks(step).enumerate() {
            for (head, row) in row.chunks(width).enumerate() {
                assert_eq!(row, &expected[(head * count + frame) * width..][..width]);
            }
        }
    }
}
