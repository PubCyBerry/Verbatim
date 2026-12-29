//! Cohere Transcribe 2와 Qwen3-ASR의 encoder를 Snapdragon NPU용 파일로 변환하고 검증한다.

mod boundary;
mod check;
mod cohere;
mod decoder;
mod encoder;
mod gguf;
mod graph;
mod qairt;
mod qwen;

use std::path::{Path, PathBuf};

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
        #[command(flatten)]
        instead: Instead,
        /// soc_model of the target. The default is Snapdragon 8 Elite (Galaxy S25)
        #[arg(long, default_value_t = 69)]
        soc_model: u32,
        /// Hexagon version of the target
        #[arg(long, default_value = "v79")]
        dsp_arch: String,
        /// Optimization level of the graphs. Qwen3-ASR for v75 did not finish in 20 minutes at 3
        #[arg(long, default_value_t = 3)]
        optimization: u32,
        #[command(flatten)]
        limit: Limit,
    },
    /// Export the encoder of a GGUF model to ONNX graphs only
    Export {
        #[command(flatten)]
        source: Source,
        #[command(flatten)]
        instead: Instead,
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
    /// Run the decoder graphs in fp32 on the tokens of a full transcribe.cpp dump, and compare the next tokens
    CheckDecoder {
        /// Directory written by export --decoder, or work/onnx of convert --decoder
        graphs: PathBuf,
        /// Dump directory of transcribe.cpp
        reference: PathBuf,
        /// Tokens of the prompt that the dump was made with (comma-separated)
        #[arg(long, value_delimiter = ',', required = true)]
        prompt: Vec<u32>,
        /// Write the inputs to this directory (<graph>/<name>.raw) instead of running the graphs
        #[arg(long, conflicts_with = "outputs")]
        inputs: Option<PathBuf>,
        /// Compare the outputs in this directory (<graph>/next.raw) instead of running the graphs
        #[arg(long)]
        outputs: Option<PathBuf>,
    },
    /// Run the word boundary head in fp32 on a full transcribe.cpp dump and compare the scores
    CheckBoundary {
        /// Directory written by export --boundary, or work/onnx of convert --boundary
        graphs: PathBuf,
        /// Dump directory of transcribe.cpp
        reference: PathBuf,
        /// Write the inputs of the shortest graph that fits to this directory (<name>.raw) instead of running it
        #[arg(long, conflicts_with = "outputs")]
        inputs: Option<PathBuf>,
        /// Compare the output in this directory (boundary.raw) instead of running the graphs
        #[arg(long)]
        outputs: Option<PathBuf>,
    },
    /// Write the inputs of the shortest graphs that fit to files (<name>.raw)
    Inputs { graphs: PathBuf, reference: PathBuf, out: PathBuf },
    /// Append the graphs of a context binary to a table, engine/assets/npu-graphs.txt for the app
    Describe {
        binary: PathBuf,
        table: PathBuf,
        #[command(flatten)]
        limit: Limit,
    },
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
    /// Longest audio that the graph takes, in seconds. Several lengths (comma-separated) make one graph each, and the
    /// graphs share their weights in one file. Only Cohere Transcribe 2 takes more than one
    #[arg(long, value_delimiter = ',', default_value = "30")]
    seconds: Vec<usize>,
    /// Number of graphs that share the blocks of the encoder. Only for Cohere Transcribe 2
    #[arg(long, default_value_t = 1)]
    parts: usize,
}

/// 인코더 대신 변환하는 부분.
#[derive(Args)]
#[group(multiple = false)]
struct Instead {
    /// Take the decoder of Cohere Transcribe 2 instead, for these numbers of tokens (comma-separated)
    #[arg(long, value_delimiter = ',')]
    decoder: Option<Vec<usize>>,
    /// Take the word boundary head of Cohere Transcribe 2 instead
    #[arg(long)]
    boundary: bool,
}

/// 컨테이너가 쓰는 자원의 한도.
#[derive(Args, Clone)]
struct Limit {
    /// Memory limit of the container, in GB
    #[arg(long, default_value_t = 20)]
    memory_gb: u32,
    /// Number of CPUs that the container may use. All of them by default
    #[arg(long)]
    cpus: Option<u32>,
}

impl Source {
    /// ONNX 그래프를 `dir`에 쓰고, 그래프를 나누어 담을 파일을 돌려준다. 그래프의 크기는 `result`에도 쓴다.
    fn export(
        &self,
        dir: &Path,
        result: Option<&Path>,
        instead: &Instead,
        f16_conv: bool,
    ) -> Result<Vec<qairt::Binary>> {
        let mut seconds = self.seconds.clone();
        seconds.sort_unstable_by(|a, b| b.cmp(a));
        seconds.dedup();
        if instead.boundary {
            let shape = boundary::export(&self.gguf, dir, &seconds)?;
            result.map_or(Ok(()), |result| shape.write(result))?;
            let graphs = shape.sizes.iter().map(boundary::Size::graph).collect();
            return Ok(vec![qairt::Binary { name: "boundary".to_owned(), graphs }]);
        }
        if let Some(slots) = &instead.decoder {
            let shape = decoder::export(&self.gguf, dir, seconds[0], slots)?;
            result.map_or(Ok(()), |result| shape.write(result))?;
            return Ok(vec![qairt::Binary { name: "decoder".to_owned(), graphs: shape.graphs() }]);
        }
        let shape = encoder::export(&self.gguf, dir, &seconds, self.parts, f16_conv)?;
        result.map_or(Ok(()), |result| shape.write(result))?;
        // 파일 하나에 encoder의 같은 부분을 길이마다 담는다. 그래프를 하나만 읽는 앱도 있으므로 긴 것이 앞에 온다.
        let sizes = shape.sizes();
        let part = |i: usize| qairt::Binary {
            name: format!("encoder_{i}"),
            graphs: sizes.iter().map(|shape| shape.graphs()[i].clone()).collect(),
        };
        Ok((0..sizes[0].graphs().len()).map(part).collect())
    }
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Convert { source, instead, soc_model, dsp_arch, optimization, limit } => {
            let export = |dir: &Path| source.export(dir, Some(&source.out), &instead, false);
            qairt::convert(&source.out, export, &qairt::Target { soc_model, dsp_arch, optimization }, &limit)
        }
        Command::Export { source, instead, f16_conv } => source.export(&source.out, None, &instead, f16_conv).map(drop),
        Command::Check { graphs, reference, outputs } => check::check(&graphs, &reference, outputs.as_deref()),
        Command::CheckDecoder { graphs, reference, prompt, inputs, outputs } => {
            check::check_decoder(&graphs, &reference, &prompt, inputs.as_deref(), outputs.as_deref())
        }
        Command::CheckBoundary { graphs, reference, inputs, outputs } => {
            check::check_boundary(&graphs, &reference, inputs.as_deref(), outputs.as_deref())
        }
        Command::Inputs { graphs, reference, out } => check::write_inputs(&graphs, &reference, &out),
        Command::Describe { binary, table, limit } => qairt::describe(&binary, &table, &limit),
        Command::F32 { gguf, out } => {
            println!("{} tensors converted to F32", gguf::Gguf::open(&gguf)?.write_f32(&out)?);
            Ok(())
        }
        Command::Simulate { limit, command } => qairt::simulate(&command, &limit),
    }
}
