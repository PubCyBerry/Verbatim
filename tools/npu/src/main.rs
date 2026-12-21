//! Cohere Transcribe 2와 Qwen3-ASR의 encoder를 Snapdragon NPU용 파일로 변환하고 검증한다.

mod check;
mod cohere;
mod encoder;
mod gguf;
mod graph;
mod qairt;
mod qwen;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Args, Parser, Subcommand};

// 아래의 문서 주석은 --help의 출력이다.

/// Convert the encoders of Cohere Transcribe 2 and Qwen3-ASR for the Snapdragon NPU, and check the result
#[derive(Parser)]
#[command(bin_name = "cargo npu")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Convert the encoder of a GGUF model to QNN context binaries
    Convert {
        #[command(flatten)]
        source: Source,
        /// soc_model of the target. The default is Snapdragon 8 Elite (Galaxy S25)
        #[arg(long, default_value_t = 69)]
        soc_model: u32,
        /// Hexagon version of the target
        #[arg(long, default_value = "v79")]
        dsp_arch: String,
        #[command(flatten)]
        limit: Limit,
    },
    /// Export the encoder of a GGUF model to ONNX graphs only
    Export {
        #[command(flatten)]
        source: Source,
        /// Compute the convolutions of Qwen3-ASR in F16, as transcribe.cpp does. Only for comparison
        #[arg(long)]
        f16_conv: bool,
    },
    /// Run ONNX graphs in fp32, compare the outputs with a transcribe.cpp dump, and find values that exceed fp16
    Check {
        /// Directory written by export, or work/onnx of convert
        graphs: PathBuf,
        /// Dump directory of transcribe.cpp
        reference: PathBuf,
        /// Compare the outputs in this directory (<name>.raw) instead of running the graphs
        #[arg(long)]
        outputs: Option<PathBuf>,
    },
    /// Write the inputs of the graphs to files (<name>.raw)
    Inputs { graphs: PathBuf, reference: PathBuf, out: PathBuf },
    /// Copy a GGUF model with the Q8_0 weights of the encoder expanded to F32
    F32 { gguf: PathBuf, out: PathBuf },
    /// Run a command in the repository, in a container that has the HTP simulator
    Simulate {
        #[command(flatten)]
        limit: Limit,
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
}

#[derive(Args)]
struct Source {
    /// Model to convert (F32, F16 or Q8_0)
    gguf: PathBuf,
    /// Output directory
    out: PathBuf,
    /// Longest audio that the graph takes, in seconds
    #[arg(long, default_value_t = 30)]
    seconds: usize,
    /// Number of graphs that share the blocks of the encoder. Only for Cohere Transcribe 2
    #[arg(long, default_value_t = 1)]
    parts: usize,
}

#[derive(Args)]
struct Limit {
    /// Memory limit of the container, in GB
    #[arg(long, default_value_t = 20)]
    memory_gb: u32,
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Convert { source: Source { gguf, out, seconds, parts }, soc_model, dsp_arch, limit } => {
            qairt::convert(&gguf, &out, seconds, parts, &qairt::Target { soc_model, dsp_arch }, limit.memory_gb)
        }
        Command::Export { source: Source { gguf, out, seconds, parts }, f16_conv } => {
            encoder::export(&gguf, &out, seconds, parts, f16_conv).map(drop)
        }
        Command::Check { graphs, reference, outputs } => check::check(&graphs, &reference, outputs.as_deref()),
        Command::Inputs { graphs, reference, out } => check::write_inputs(&graphs, &reference, &out),
        Command::F32 { gguf, out } => {
            println!("{} tensors converted to F32", gguf::Gguf::open(&gguf)?.write_f32(&out)?);
            Ok(())
        }
        Command::Simulate { limit, command } => qairt::simulate(&command, limit.memory_gb),
    }
}
