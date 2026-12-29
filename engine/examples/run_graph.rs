//! context binary 하나를 실행하고 출력을 파일로 쓴다. 변환한 그래프를 HTP 시뮬레이터나 기기에서 시험할 때 쓴다.
//!
//! ```text
//! run_graph [-n <runs>] <context binary>[:<graph>] <output directory> <input>=<file>...
//! ```
//!
//! 입력과 출력의 파일에는 float32 값이 그래프의 순서대로 들어 있다. 정수인 값도 float32로 적는다.

#[cfg(qnn)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{collections::HashMap, env, fs, path::Path};

    use verbatim_engine::npu;

    let arguments: Vec<String> = env::args().skip(1).collect();
    let (runs, arguments) = match arguments.as_slice() {
        [flag, runs, rest @ ..] if flag == "-n" => (runs.parse()?, rest),
        all => (1, all),
    };
    let [binary, out, inputs @ ..] = arguments else {
        return Err(
            "usage: run_graph [-n <runs>] <context binary>[:<graph>] <output directory> <input>=<file>...".into()
        );
    };
    let inputs: HashMap<&str, &str> = inputs.iter().filter_map(|input| input.split_once('=')).collect();
    let read = |name: &str| {
        let path = inputs.get(name).ok_or_else(|| format!("no file for the input {name}"))?;
        let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(bytes.as_chunks().0.iter().copied().map(f32::from_le_bytes).collect())
    };
    let (binary, name) = binary.split_once(':').map_or((binary.as_str(), None), |(path, name)| (path, Some(name)));
    println!("{}", npu::init(&env::current_dir()?)?.name);
    let (outputs, mut times) = npu::run_graph(Path::new(binary), name, read, runs)?;
    let first = times.first().copied().unwrap_or_default();
    times.sort();
    let median = times.get(times.len() / 2).copied().unwrap_or_default();
    println!(
        "first {:.2} ms, median of {} {:.2} ms",
        first.as_secs_f64() * 1e3,
        times.len(),
        median.as_secs_f64() * 1e3
    );
    fs::create_dir_all(out)?;
    for (name, values) in outputs {
        let bytes: Vec<u8> = values.iter().flat_map(|value| value.to_le_bytes()).collect();
        fs::write(Path::new(out).join(format!("{name}.raw")), bytes)?;
    }
    Ok(())
}

#[cfg(not(qnn))]
fn main() {
    eprintln!("this build has no NPU support");
}
