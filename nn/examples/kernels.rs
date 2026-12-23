//! 커널의 속도를 잰다. 값은 되풀이해 잰 것의 중앙값이다.
//!
//! `kernels [스레드 수,...] [코어 지정: free | cluster | core]`
//! `kernels busy [스레드 수]`: 다른 일이 모든 코어를 차지할 때 이어지는 행렬곱의 시간을 본다.
//! `kernels idle`: 스레드 8개로 20 ms마다 짧은 일을 2초 동안 한다. `time`으로 쉬는 동안 쓴 CPU 시간을 본다.

use std::{hint::black_box, time::Instant};

use verbatim_nn::kernels::{
    Matrix, Pool, Rhs, Rows, Shape, Shared, Source, cpu, depthwise_conv1d, gemm, gemm_scratch, vec,
};

/// `work`를 `seconds`초 동안 되풀이하고 한 번에 걸린 시간의 중앙값을 돌려준다.
fn time(seconds: f64, mut work: impl FnMut()) -> f64 {
    work();
    let start = Instant::now();
    let mut times = Vec::new();
    while start.elapsed().as_secs_f64() < seconds || times.len() < 3 {
        let from = Instant::now();
        work();
        times.push(from.elapsed().as_secs_f64());
    }
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn wave(len: usize) -> Vec<f32> {
    (0..len).map(|i| (i as f32 * 0.37).sin()).collect()
}

/// 부르는 스레드가 있는 코어의 지금 클록(GHz). 앞의 결과를 쓰는 덧셈은 cycle마다 하나씩 실행된다.
fn clock() -> f64 {
    #[cfg(target_arch = "aarch64")]
    {
        // 계산 직후의 클록이 필요하므로 클록이 다시 오르기 전에 짧게 잰다.
        let taken = time(0.0, || {
            // SAFETY: 레지스터 두 개만 바꾼다.
            unsafe {
                std::arch::asm!(
                    "2:", ".rept 100", "add {x}, {x}, #1", ".endr", "subs {n}, {n}, #1", "b.ne 2b",
                    x = inout(reg) 0u64 => _, n = inout(reg) 1000u64 => _,
                )
            }
        });
        1e5 / taken * 1e-9
    }
    #[cfg(not(target_arch = "aarch64"))]
    f64::NAN
}

/// Snapdragon 8 Elite의 코어 번호: 0~5는 3.53 GHz, 6과 7은 4.47 GHz.
fn cores(how: &str) -> Vec<u64> {
    match how {
        "cluster" => (0..8).map(|i| if i < 2 { 0b1100_0000 } else { 0b0011_1111 }).collect(),
        "core" => (0..8).map(|i| 1 << (7 - i)).collect(),
        _ => Vec::new(),
    }
}

/// 코어 수의 0배, 1배, 2배의 바쁜 스레드가 있을 때 1024x1024 행렬곱 1000번의 시간을 잰다.
fn busy(threads: usize) {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let cores = std::thread::available_parallelism().map_or(8, usize::from);
    let mut pool = Pool::new(threads);
    let matrix = Matrix::pack(&mut pool, 1024, &[(1024, Source::F32(&wave(1024 * 1024)))]).unwrap();
    let (mut x, mut out, mut scratch) = (wave(1024), vec![0f32; 1024], vec![0u8; matrix.scratch(1)]);
    let (x, out, scratch) = (Shared::new(&mut x), Shared::new(&mut out), Shared::new(&mut scratch));
    for others in [0, cores, cores * 2] {
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..others {
                scope.spawn(|| {
                    let mut value = 1u64;
                    while !stop.load(Relaxed) {
                        value = black_box(value.wrapping_mul(3));
                    }
                });
            }
            let mut times: Vec<_> = (0..5)
                .map(|_| {
                    let start = Instant::now();
                    // SAFETY: 배열은 이 함수에서만 쓴다.
                    pool.run(&|worker| (0..1000).for_each(|_| unsafe { matrix.mul(worker, x, 1, out, scratch) }));
                    start.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            stop.store(true, Relaxed);
            times.sort_by(f64::total_cmp);
            println!("{threads} threads, {others} busy: median {:.0} ms, longest {:.0} ms", times[2], times[4]);
        });
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let threads = args.next().unwrap_or_else(|| "1,2,4,6,8".into());
    if threads == "busy" {
        let count = args.next().map_or(4, |n| n.parse().expect("thread count"));
        return busy(count);
    }
    if threads == "idle" {
        let mut pool = Pool::new(8);
        let mut times: Vec<_> = (0..100)
            .map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(20));
                let start = Instant::now();
                pool.run(&|worker| worker.barrier());
                start.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("waking 8 threads: median {:.0} us, longest {:.0} us", times[50], times[99]);
        return;
    }
    let threads: Vec<usize> = threads.split(',').map(|n| n.parse().expect("thread count")).collect();
    let how = args.next().unwrap_or_else(|| "free".into());
    println!("kernels: {}, cores: {how}", cpu().name);

    // 큰 행렬 여러 개를 차례로 곱한다. 전체가 cache보다 커서 메모리를 읽는 속도가 드러난다.
    let (rows, cols, count) = (1280, 5120, 40);
    let blocks = rows * cols / 32;
    let source: Vec<u8> = (0..blocks)
        .flat_map(|i| [0x00, 0x14].into_iter().chain((0..32).map(move |k| (i * 7 + k * 13) as u8)))
        .collect();
    let small: Vec<u8> = source[..1024 * 1024 / 32 * 34].to_vec();
    let mut loader = Pool::new(4);
    let large: Vec<Matrix> =
        (0..count).map(|_| Matrix::pack(&mut loader, cols, &[(rows, Source::Q8_0(&source))]).unwrap()).collect();
    let small = Matrix::pack(&mut loader, 1024, &[(1024, Source::Q8_0(&small))]).unwrap();
    let source: Vec<u8> = (0..rows * cols / 256)
        .flat_map(|i| [0x00, 0x14, 0x00, 0x18].into_iter().chain((0..140).map(move |k| (i * 7 + k * 13) as u8)))
        .collect();
    let four: Vec<Matrix> =
        (0..count).map(|_| Matrix::pack(&mut loader, cols, &[(rows, Source::Q4K(&source))]).unwrap()).collect();
    drop((loader, source));
    let bytes = large[0].bytes().len() as f64;

    let most = 256;
    let mut x = wave(most * cols);
    let mut out = vec![0f32; most * rows];
    let mut scratch = vec![0u8; large[0].scratch(most)];
    let memory: Vec<u64> = vec![1; 512 << 17];

    for &threads in &threads {
        let mut pool = Pool::with_cores(threads, &cores(&how));
        let (x, out, scratch) = (Shared::new(&mut x), Shared::new(&mut out), Shared::new(&mut scratch));

        let mut read = |len: usize, step: usize| {
            let taken = time(0.3, || {
                pool.run(&|worker| {
                    for range in worker.chunks(len, step) {
                        let sum = memory[range].as_chunks::<16>().0.iter().fold([0u64; 16], |mut sum, x| {
                            sum.iter_mut().zip(x).for_each(|(sum, x)| *sum ^= x);
                            sum
                        });
                        black_box(sum);
                    }
                })
            });
            len as f64 * 8e-9 / taken
        };
        let (read, cached_read) = (read(memory.len(), 1 << 17), read(1 << 17, 1 << 12));
        let barrier = time(0.1, || pool.run(&|worker| (0..1000).for_each(|_| worker.barrier())));
        let call = time(0.1, || pool.run(&|_| {}));
        println!(
            "\n{threads} threads at {:.2} GHz: read {read:.1} GB/s ({cached_read:.0} for 1 MB), barrier {:.0} ns, run {:.2} us",
            clock(),
            barrier * 1e6,
            call * 1e6
        );

        // SAFETY: 배열은 이 함수에서만 쓰고 한 번에 한 계산만 한다.
        let mut multiply = |matrices: &[Matrix], n: usize, seconds: f64| {
            time(seconds, || {
                pool.run(&|worker| {
                    matrices.iter().for_each(|matrix| unsafe { matrix.mul(worker, x, n, out, scratch) });
                });
            }) / matrices.len() as f64
        };
        let one = multiply(&large, 1, 0.5);
        let cached = multiply(std::slice::from_ref(&small), 1, 0.2);
        println!(
            "  one token: {:.1} GB/s from memory, {:.1} GB/s from cache ({:.1} us for 1024x1024)",
            bytes * 1e-9 / one,
            small.bytes().len() as f64 * 1e-9 / cached,
            cached * 1e6
        );
        for (name, matrices) in [("8-bit", &large), ("4-bit", &four)] {
            let times = [1, 4, 32].map(|n| multiply(matrices, n, 0.3) * 1e6);
            println!("  {name} 1280x5120: {:.0} us for 1 row, {:.0} for 4, {:.0} for 32", times[0], times[1], times[2]);
        }
        for n in [2, 4, 8, 32, 256] {
            let large = multiply(&large[..2], n, 0.3);
            let cached = multiply(std::slice::from_ref(&small), n, 0.2);
            let after = clock();
            let flops = |rows: usize, cols: usize, time: f64| (2 * rows * cols * n) as f64 * 1e-9 / time;
            println!(
                "  {n:3} rows: {:.0} GFLOPS (1280x5120), {:.0} GFLOPS (1024x1024) at {after:.2} GHz",
                flops(rows, cols, large),
                flops(1024, 1024, cached)
            );
        }

        let shape = Shape { m: 256, n: 256, depth: 256 };
        let (a, b) = (wave(256 * 256), wave(256 * 256));
        let (mut to, mut space) = (vec![0f32; 256 * 256], vec![0f32; gemm_scratch(shape)]);
        let (to, space) = (Shared::new(&mut to), Shared::new(&mut space));
        let rows_of = |data| Rows { data: Shared::read_only(data), step: 256 };
        let taken = time(0.2, || {
            // SAFETY: 위와 같다.
            pool.run(&|worker| unsafe { gemm(worker, shape, rows_of(&a), Rhs::Plain(rows_of(&b)), to, 256, space) });
        });
        println!("  gemm 256x256x256: {:.0} GFLOPS", 2.0 * 256f64.powi(3) * 1e-9 / taken);

        let (signal, kernel) = (wave(500 * 1280), wave(9 * 1280));
        let mut to = vec![0f32; signal.len()];
        let to = Shared::new(&mut to);
        let taken = time(0.2, || {
            // SAFETY: 위와 같다.
            pool.run(&|worker| unsafe { depthwise_conv1d(worker, Shared::read_only(&signal), &kernel, 1280, 4, to) });
        });
        println!("  depthwise 500x1280, kernel 9: {:.0} GFLOPS", 2.0 * 9.0 * signal.len() as f64 * 1e-9 / taken);
    }

    println!("\none thread at {:.2} GHz, 4096 values, ns per value", clock());
    let source: Vec<f32> = wave(4096).iter().map(|x| x * 5.0).collect();
    let mut values = source.clone();
    let mut measure = |name: &str, f: &dyn Fn(&mut [f32])| {
        let taken = time(0.1, || {
            for _ in 0..16 {
                values.copy_from_slice(&source);
                f(black_box(&mut values));
            }
        });
        println!("  {name}: {:.3} at {:.2} GHz", taken * 1e9 / 16.0 / 4096.0, clock());
    };
    measure("copy", &|_| {});
    measure("exp", &vec::exp);
    measure("sigmoid", &vec::sigmoid);
    measure("silu", &vec::silu);
    measure("tanh", &vec::tanh);
    measure("gelu", &vec::gelu);
    measure("gelu_tanh", &vec::gelu_tanh);
    measure("softmax", &|x| vec::softmax(x, 1.0));

    let (keys, query, weights) = (wave(1500 * 128), wave(128), wave(1500));
    let mut halves = vec![0u16; keys.len()];
    vec::narrow(&keys, &mut halves);
    let (mut scores, mut sums) = (vec![0f32; 1500], vec![0f32; 128]);
    let gflops = |time: f64| (2 * keys.len()) as f64 * 1e-9 / time;
    let each = [
        ("dots", time(0.1, || vec::dots(&query, &keys, &mut scores))),
        ("dots_f16", time(0.1, || vec::dots_f16(&query, &halves, &mut scores))),
        ("weighted_sum", time(0.1, || vec::weighted_sum(&weights, &keys, &mut sums))),
        ("weighted_sum_f16", time(0.1, || vec::weighted_sum_f16(&weights, &halves, &mut sums))),
    ];
    println!("\none thread, 1500 rows of 128");
    each.iter().for_each(|(name, time)| println!("  {name}: {:.0} GFLOPS", gflops(*time)));
}
