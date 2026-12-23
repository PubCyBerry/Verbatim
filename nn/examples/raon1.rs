//! Raon-1 nano를 열고, 글을 읽고, 토큰을 하나씩 만드는 데 걸리는 시간을 잰다.
//!
//! ```text
//! raon1 <model.gguf> <threads> <읽을 토큰 수> <만들 토큰 수>
//! ```

use std::{env, path::Path, time::Instant};

use verbatim_nn::{
    Result,
    generate::Model,
    gguf::Gguf,
    kernels::Pool,
    raon1::{Config, Raon1},
};

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [path, threads, read, write] = &arguments[..] else {
        return Err("usage: raon1 <model.gguf> <threads> <tokens to read> <tokens to write>".into());
    };
    let (read, write): (usize, usize) = (read.parse()?, write.parse()?);
    let mut pool = Pool::new(threads.parse()?);
    let started = Instant::now();
    let gguf = Gguf::open(Path::new(path))?;
    let mut model = Raon1::load(&gguf, &Config::load(&gguf, read + write)?, &mut pool)?;
    gguf.release();
    println!("open: {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
    let tokens: Vec<u32> = (0..read as u32).map(|index| 1000 + index * 7919 % 90_000).collect();
    let started = Instant::now();
    let mut next = model.advance(&mut pool, &tokens, None, read - 1)[0];
    println!("read: {:.1} ms for each of {read} tokens", started.elapsed().as_secs_f64() * 1e3 / read as f64);
    let started = Instant::now();
    for _ in 0..write {
        next = model.advance(&mut pool, &[next], None, 0)[0];
    }
    println!("write: {:.1} ms for each of {write} tokens", started.elapsed().as_secs_f64() * 1e3 / write as f64);
    for (name, bytes) in model.memory() {
        println!("{name}: {:.1} MB", bytes as f64 / 1e6);
    }
    Ok(())
}
