//! GPU와 CPU의 행렬곱을 견준다. 값은 되풀이해 잰 것의 중앙값이다.
//!
//! `gpu`: 이 PC에서 모델을 실행할 수 있는 GPU를 적는다.
//! `gpu <번호 | software> [CPU 스레드 수] [되풀이할 수] [행렬 수]`

#[cfg(windows)]
fn main() -> verbatim_nn::Result<()> {
    use std::time::Instant;

    use verbatim_nn::{
        gpu::{D3d12, Gpu, Inputs, Matrix, adapters},
        kernels::{self, Pool, Shared, Source, cpu},
    };

    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, or: usize| args.get(i).map_or(Ok(or), |text| text.parse());
    let found = adapters()?;
    let Some(which) = args.first() else {
        for (i, gpu) in found.iter().enumerate() {
            let kind = if gpu.integrated { "integrated" } else { "discrete" };
            println!("{i}: {} ({kind}, {} MiB)", gpu.name, gpu.memory >> 20);
        }
        return Ok(());
    };
    let mut gpu = match which.as_str() {
        "software" => D3d12::software()?,
        index => D3d12::new(found.get(index.parse::<usize>()?).ok_or("no such GPU")?)?,
    };
    let (threads, repeats, count) = (number(1, 8)?, number(2, 15)?.max(1), number(3, 24)?.max(1));
    let mut pool = Pool::new(threads);
    println!("{} ({} MiB free), CPU {} with {threads} threads", gpu.name(), gpu.room()? >> 20, cpu().name);

    let middle = |mut times: Vec<f64>| {
        times.sort_by(f64::total_cmp);
        times[times.len() / 2] * 1e3
    };
    // Cohere Transcribe 2의 encoder와 Gemma 4 E2B에서 가장 큰 행렬. 입력 325행은 음성 26초다.
    for (four, rows, cols, inputs) in [(false, 3840, 1280, [1, 32, 325]), (true, 12288, 1536, [1, 32, 512])] {
        let block = if four { 16 } else { 32 };
        let data: Vec<u8> = (0..rows * cols / 32)
            .flat_map(|i| [0x00, 0x14].into_iter().chain((0..block).map(move |k| (i * 7 + k * 13) as u8)))
            .collect();
        let sources = [(rows, if four { Source::Q4_0(&data) } else { Source::Q8_0(&data) })];
        let on_cpu =
            (0..count).map(|_| kernels::Matrix::pack(&mut pool, cols, &sources)).collect::<Result<Vec<_>, _>>()?;
        let start = Instant::now();
        let on_gpu =
            (0..count).map(|_| Matrix::load(&mut gpu, &mut pool, cols, &sources)).collect::<Result<Vec<_>, _>>()?;
        let bits = if four { 4 } else { 8 };
        println!(
            "\n{bits}-bit {cols} -> {rows}, {count} matrices loaded in {:.0} ms",
            start.elapsed().as_secs_f64() * 1e3
        );

        for n in inputs {
            let mut x: Vec<f32> = (0..n * cols).map(|i| (i as f32 * 0.37).sin()).collect();
            let bytes: Vec<u8> = x.iter().flat_map(|value| value.to_le_bytes()).collect();
            let mut expected = vec![0f32; n * rows];
            let mut scratch = vec![0u8; on_cpu[0].scratch(n)];
            let (from, out) = (gpu.buffer(bytes.len())?, gpu.buffer(n * rows * 4)?);
            let quantized = Inputs::new(&mut gpu, n * cols)?;
            let mut got = vec![0u8; n * rows * 4];
            let (mut cpu_times, mut gpu_times, mut round_trips) = (Vec::new(), Vec::new(), Vec::new());
            for _ in 0..repeats {
                let start = Instant::now();
                let (x, to, scratch) = (Shared::new(&mut x), Shared::new(&mut expected), Shared::new(&mut scratch));
                pool.run(&|worker| {
                    // SAFETY: 배열은 이 함수에서만 쓰고 한 번에 한 행렬만 곱한다.
                    on_cpu.iter().for_each(|matrix| unsafe { matrix.mul(worker, x, n, to, scratch) });
                });
                cpu_times.push(start.elapsed().as_secs_f64() / count as f64);

                // 입력을 한 번 올리고 행렬 여러 개를 이어서 곱한 뒤 끝나기를 기다린다.
                gpu.upload(&from, 0, &bytes)?;
                gpu.read(&from, 0, &mut [0; 4])?;
                let start = Instant::now();
                for matrix in &on_gpu {
                    matrix.quantize(&mut gpu, &from, n, &quantized)?;
                    matrix.mul(&mut gpu, &quantized, n, &out)?;
                }
                gpu.read(&out, 0, &mut [0; 4])?;
                gpu_times.push(start.elapsed().as_secs_f64() / count as f64);

                let start = Instant::now();
                gpu.upload(&from, 0, &bytes)?;
                on_gpu[0].quantize(&mut gpu, &from, n, &quantized)?;
                on_gpu[0].mul(&mut gpu, &quantized, n, &out)?;
                gpu.read(&out, 0, &mut got)?;
                round_trips.push(start.elapsed().as_secs_f64());
            }
            let largest = expected.iter().fold(0f32, |most, value| most.max(value.abs()));
            let error = expected.iter().zip(got.as_chunks().0).map(|(a, b)| (a - f32::from_le_bytes(*b)).abs());
            println!(
                "  {n:3} rows: CPU {:.3} ms, GPU {:.3} ms, one with transfers {:.3} ms, largest error {:.1e} of {largest:.2}",
                middle(cpu_times),
                middle(gpu_times),
                middle(round_trips),
                error.fold(0f32, f32::max),
            );
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    println!("GPUs are only used on Windows");
}
