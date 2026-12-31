//! PC에서 음성 모델을 여는 시간과 전사 시간과 메모리를 잰다. Windows에서만 실행된다.
//!
//! ```text
//! pc <model.gguf> <folder for weights> <threads> [runs] [partial step in ms]
//! ```
//!
//! 앱에 넣은 26초 한국어 음성을 회차마다 모델을 다시 열어 전사한다. 다른 프로그램이 쓴 코어의 수를 함께 적어, PC가 바쁠 때
//! 잰 값을 가려낼 수 있게 한다.

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    windows::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("this example reads the memory and the load from Windows");
}

#[cfg(windows)]
mod windows {
    use std::{env, error::Error, ffi::c_void, mem, path::Path, time::Instant};

    use verbatim_core::{audio::SAMPLE_RATE, sample::Sample};
    use verbatim_engine::{
        asr::{Asr, AsrOptions, Placement},
        samples,
    };

    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        working_set: usize,
        others: [usize; 4],
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        fn GetProcessTimes(
            process: *mut c_void,
            made: *mut u64,
            ended: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
        fn K32GetProcessMemoryInfo(process: *mut c_void, out: *mut Memory, size: u32) -> i32;
    }

    fn memory() -> Memory {
        let mut memory = Memory::default();
        let size = mem::size_of::<Memory>() as u32;
        // SAFETY: `Memory`는 PROCESS_MEMORY_COUNTERS_EX와 배치가 같고 크기를 함께 넘긴다.
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, size) };
        memory
    }

    /// 지금까지 모든 프로그램이 쓴 CPU 시간과 이 프로그램이 쓴 CPU 시간(초).
    fn spent() -> (f64, f64) {
        let mut times = [0_u64; 7];
        let [idle, kernel, user, made, ended, own_kernel, own_user] = &mut times;
        // SAFETY: FILETIME은 100ns 단위의 64비트 값이고 받을 자리를 모두 넘긴다.
        unsafe {
            GetSystemTimes(idle, kernel, user);
            GetProcessTimes(GetCurrentProcess(), made, ended, own_kernel, own_user);
        }
        // 시스템의 kernel 시간에는 쉰 시간이 들어 있다.
        ((*kernel + *user - *idle) as f64 / 1e7, (*own_kernel + *own_user) as f64 / 1e7)
    }

    fn middle(mut values: Vec<f64>) -> f64 {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    }

    pub fn main() -> Result<(), Box<dyn Error>> {
        let arguments: Vec<String> = env::args().skip(1).collect();
        let [model, store, threads, rest @ ..] = arguments.as_slice() else {
            return Err("usage: pc <model.gguf> <folder for weights> <threads> [runs] [partial step in ms]".into());
        };
        let (model, store, threads) = (Path::new(model), Path::new(store), threads.parse()?);
        let runs = rest.first().map_or(Ok(3), |runs| runs.parse())?;
        let step = rest.get(1).map(|step| step.parse::<usize>()).transpose()?;
        let pcm = samples::pcm(Sample::Ko26);
        let seconds = pcm.len() as f64 / SAMPLE_RATE as f64;
        let ask = AsrOptions { language: Some("ko".to_owned()), clean: true, ..AsrOptions::default() };

        let first = Instant::now();
        let asr = Asr::open_stored(model, threads, Placement::Cpu, Some(store))?;
        if let Some(unsaved) = asr.unsaved() {
            println!("first open {:.0} ms", first.elapsed().as_secs_f64() * 1e3);
            unsaved.save().map_err(|e| e.to_string())?;
        }
        drop(asr);

        let (mut opens, mut totals, mut encoders, mut decoders, mut others) = (vec![], vec![], vec![], vec![], vec![]);
        let mut text = String::new();
        for _ in 0..runs {
            let (all, own) = spent();
            let started = Instant::now();
            let mut asr = Asr::open_stored(model, threads, Placement::Cpu, Some(store))?;
            opens.push(started.elapsed().as_secs_f64() * 1e3);
            let result = asr.transcribe(&pcm, &ask);
            let (all, own) = (spent().0 - all, spent().1 - own);
            others.push((all - own) / started.elapsed().as_secs_f64());
            totals.push(f64::from(result.wall_ms as f32));
            encoders.push(f64::from(result.encode_ms));
            decoders.push(f64::from(result.decode_ms));
            text = result.text;
        }
        let total = middle(totals.clone());
        let least = totals.iter().copied().fold(f64::MAX, f64::min);
        let after = memory();
        println!(
            "threads {threads}: open {:.0} ms, total {total:.0} ms (least {least:.0}), encoder {:.0}, decoder {:.0}, \
             RTFx {:.1}, working set {} MB, private {} MB, others used {:.1} cores",
            middle(opens),
            middle(encoders),
            middle(decoders),
            seconds * 1e3 / total,
            after.peak_working_set >> 20,
            after.private >> 20,
            middle(others),
        );
        println!("{text}");

        if let Some(step) = step {
            let mut asr = Asr::open_stored(model, threads, Placement::Cpu, Some(store))?;
            let step = step * SAMPLE_RATE / 1000;
            let times: Vec<f64> = (step..pcm.len())
                .step_by(step)
                .map(|end| f64::from(asr.transcribe(&pcm[..end], &ask).wall_ms as f32))
                .collect();
            let most = times.iter().copied().fold(0.0, f64::max);
            println!("partials: middle {:.0} ms, most {most:.0} ms, {} times", middle(times.clone()), times.len());
        }
        Ok(())
    }
}
