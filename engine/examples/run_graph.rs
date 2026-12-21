//! context binary 하나를 실행하고 출력을 파일로 쓴다. 변환한 encoder를 HTP 시뮬레이터에서 시험할 때 쓴다.
//!
//! ```text
//! run_graph <context binary> <output directory> <input>=<file>...
//! ```
//!
//! 입력과 출력의 파일에는 float32 값이 그래프의 순서대로 들어 있다.

#[cfg(qnn)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{collections::HashMap, env, fs, path::Path, time::Instant};

    use verbatim_engine::npu;

    let arguments: Vec<String> = env::args().skip(1).collect();
    let [binary, out, inputs @ ..] = arguments.as_slice() else {
        return Err("usage: run_graph <context binary> <output directory> <input>=<file>...".into());
    };
    let inputs: HashMap<&str, &str> = inputs.iter().filter_map(|input| input.split_once('=')).collect();
    let read = |name: &str| {
        let path = inputs.get(name).ok_or_else(|| format!("no file for the input {name}"))?;
        let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(bytes.as_chunks().0.iter().copied().map(f32::from_le_bytes).collect())
    };
    println!("{}", npu::init(Path::new("."))?.id);
    let started = Instant::now();
    let outputs = npu::run_graph(Path::new(binary), read)?;
    println!("{:.1} s", started.elapsed().as_secs_f64());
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
