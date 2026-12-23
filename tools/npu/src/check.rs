//! encoder의 출력을 transcribe.cpp가 CPU에서 계산한 값과 비교한다.
//!
//! 기준값은 transcribe.cpp의 dump 기능으로 만든다.
//!
//! ```bash
//! TRANSCRIBE_DUMP_DIR=ref TRANSCRIBE_COHERE_V2_DUMP_LEVEL=light transcribe-cli -m model.gguf -l ko audio.wav
//! ```

use std::{fs, path::Path};

use anyhow::{Context, Result, anyhow};
use tract_onnx::{
    prelude::*,
    tract_core::plan::{SimpleState, eval},
    tract_hir::infer::Factoid,
};

use crate::{
    boundary, decoder,
    encoder::{Inputs, Shape},
};

/// transcribe.cpp가 encoder에 넣은 mel.
const MEL: &str = "enc.mel.in.f32";

const FP16_MAX: f32 = 65_504.0;

/// 출력하는 중간값의 수.
const TOP: usize = 6;

/// 중간값 하나의 가장 큰 절댓값.
struct Peak {
    value: f32,
    finite: bool,
    node: String,
}

/// 그래프를 fp32로 실행해 `reference`의 dump와 비교하고, 중간값이 모두 fp16의 범위 안에 있는지 확인한다.
///
/// 길이가 여러 가지면 음성이 들어가는 것을 모두 실행한다. `outputs`를 주면 그래프를 실행하지 않고 다른 곳에서 실행한
/// 가장 짧은 그래프의 출력을 거기서 읽는다.
pub fn check(graphs: &Path, reference: &Path, outputs: Option<&Path>) -> Result<()> {
    let mel = read(&reference.join(MEL))?;
    let mut sizes = fitting(Shape::read(graphs)?, &mel)?;
    if outputs.is_some() {
        sizes.drain(..sizes.len() - 1);
    }
    for shape in sizes {
        let (inputs, valid) = shape.inputs(&mel)?;
        println!("{} s graph, encoder frames of the audio: {valid}", shape.seconds());
        let actual = match outputs {
            Some(dir) => {
                let raw = |name: &str| dir.join(format!("{name}.raw"));
                let names = shape.outputs().into_iter().map(|o| o.name).filter(|name| raw(name).exists());
                names.map(|name| Ok((name.to_owned(), read(&raw(name))?))).collect::<Result<_>>()?
            }
            None => run_all(graphs, &shape, inputs)?,
        };
        for output in shape.outputs() {
            let Some(actual) = actual.get(output.name) else { continue };
            let expected = read(&reference.join(format!("{}.f32", output.dump)))?;
            compare(output.name, &actual[..valid * output.width], &expected[..valid * output.width]);
        }
    }
    Ok(())
}

/// 음성이 들어가는 길이의 그래프. 긴 것부터 있다.
fn fitting(shape: Shape, mel: &[f32]) -> Result<Vec<Shape>> {
    let mut error = None;
    let sizes: Vec<Shape> =
        shape.sizes().into_iter().filter(|shape| shape.inputs(mel).map_err(|e| error = Some(e)).is_ok()).collect();
    if sizes.is_empty() { Err(error.context("no graph")?) } else { Ok(sizes) }
}

/// 음성이 들어가는 가장 짧은 그래프의 입력을 `<이름>.raw`로 쓴다. 다른 곳에서 그래프를 실행할 때 쓴다.
pub fn write_inputs(graphs: &Path, reference: &Path, dir: &Path) -> Result<()> {
    let mel = read(&reference.join(MEL))?;
    let shape = fitting(Shape::read(graphs)?, &mel)?.pop().context("no graph")?;
    let (inputs, _) = shape.inputs(&mel)?;
    println!("{}", shape.graphs().join(", "));
    write_values(dir, inputs)
}

/// 그래프를 차례로 실행한다. 앞 그래프의 `hidden_out`이 다음 그래프의 `hidden_in`이다.
fn run_all(dir: &Path, shape: &Shape, mut inputs: Inputs) -> Result<Inputs> {
    let mut outputs = Inputs::new();
    let mut peaks = Vec::new();
    for graph in shape.graphs() {
        let peak = |node: String, values: &[f32]| {
            peaks.push(Peak::new(format!("{graph} {node}"), values));
        };
        outputs.extend(run(&dir.join(format!("{graph}.onnx")), &inputs, peak)?);
        inputs.extend(outputs.remove("hidden_out").map(|hidden| ("hidden_in".to_owned(), hidden)));
    }
    report(peaks);
    Ok(outputs)
}

impl Peak {
    fn new(node: String, values: &[f32]) -> Self {
        let value = values.iter().fold(0f32, |peak, v| peak.max(v.abs()));
        Self { value, finite: values.iter().all(|v| v.is_finite()), node }
    }
}

/// 절댓값이 가장 큰 중간값들과, fp16의 범위를 벗어난 중간값의 수를 출력한다.
fn report(mut peaks: Vec<Peak>) {
    peaks.sort_by(|a, b| b.value.total_cmp(&a.value));
    for Peak { value, node, .. } in peaks.iter().take(TOP) {
        println!("  {value:>10.2}  {node}");
    }
    let over = peaks.iter().filter(|peak| !peak.finite || peak.value > FP16_MAX).count();
    println!("{over} of {} intermediate values exceed fp16 ({FP16_MAX})", peaks.len());
}

/// 그래프 하나를 실행해 출력을 돌려준다. `inspect`는 노드가 계산한 값마다 부른다.
pub fn run(path: &Path, inputs: &Inputs, mut inspect: impl FnMut(String, &[f32])) -> Result<Inputs> {
    let model = tract_onnx::onnx().model_for_path(path)?;
    let mut values = tvec!();
    for &outlet in model.input_outlets()? {
        let name = &model.node(outlet.node).name;
        let given = inputs.get(name).with_context(|| format!("no value for the input {name}"))?;
        let shape = model
            .outlet_fact(outlet)?
            .shape
            .as_concrete_finite()?
            .with_context(|| format!("the shape of {name} is not fixed"))?;
        // 정수 입력도 f32로 받아 그래프의 자료형으로 바꾼다.
        let kind = model.outlet_fact(outlet)?.datum_type.concretize().context("an input has no type")?;
        values.push(Tensor::from_shape(&shape, given)?.cast_to_dt(kind)?.into_owned().into_tvalue());
    }
    let names: Vec<String> = model.output_outlets()?.iter().map(|o| model.node(o.node).name.clone()).collect();

    // 최적화하면 여러 노드가 하나로 합쳐져 중간값을 볼 수 없으므로 그대로 실행한다.
    let plan = model.into_typed()?.into_runnable()?;
    let outputs = SimpleState::new(&plan)?.run_plan_with_eval(values, |context, state, node, inputs| {
        let outputs = eval(context, state, node, inputs)?;
        for output in outputs.iter().filter(|output| output.datum_type() == f32::datum_type()) {
            inspect(format!("{} {}", node.op.name(), node.name), floats(output)?);
        }
        Ok::<_, TractError>(outputs)
    })?;
    let floats = |value: &TValue| anyhow::Ok(floats(&value.cast_to::<f32>()?.into_owned().into_tvalue())?.to_vec());
    names.into_iter().zip(&outputs).map(|(name, value)| Ok((name, floats(value)?))).collect()
}

fn floats(value: &TValue) -> TractResult<&[f32]> {
    value.to_plain_array_view::<f32>()?.to_slice().context("the values are not contiguous")
}

/// decoder의 그래프마다 dump의 토큰열을 한 번에 넣어 자리마다 다음 토큰이 transcribe.cpp와 같은지 확인한다.
///
/// 토큰열은 `prompt`에 decoder가 만든 토큰을 이은 것이고, dump 수준이 full일 때 나오는 점수에서 읽는다. `inputs`를 주면
/// 그래프를 실행하지 않고 입력을 `<이름>.raw`로 쓰고, `outputs`를 주면 다른 곳에서 실행한 출력을 거기서 읽는다.
pub fn check_decoder(
    graphs: &Path,
    reference: &Path,
    prompt: &[u32],
    inputs: Option<&Path>,
    outputs: Option<&Path>,
) -> Result<()> {
    let shape = decoder::Shape::read(graphs)?;
    let encoded = read(&reference.join("enc_dec_proj.out.f32"))?;
    let scores = read(&reference.join("dec.forced.logits_raw.f32"))?;
    let vocabulary = scores.len() / forced_rows(&reference.join("dec.forced.logits_raw.json"))?;
    let best = |row: &[f32]| row.iter().enumerate().fold(0, |best, (i, v)| if *v > row[best] { i } else { best });
    let expected: Vec<usize> = scores.chunks_exact(vocabulary).map(best).collect();
    let mut tokens: Vec<f32> = prompt.iter().map(|&token| token as f32).collect();
    tokens.extend(expected[prompt.len() - 1..expected.len() - 1].iter().map(|&token| token as f32));

    let mut peaks = Vec::new();
    let mut run = |name: &str, given: &Inputs| {
        run(&graphs.join(format!("{name}.onnx")), given, |node, values| {
            peaks.push(Peak::new(format!("{name} {node}"), values));
        })
    };
    let frames = shape.frame_inputs(&encoded)?;
    let cross = match (inputs, outputs) {
        (Some(dir), _) => {
            write_values(&dir.join(decoder::CROSS), frames)?;
            Inputs::new()
        }
        (None, Some(_)) => Inputs::new(),
        (None, None) => run(decoder::CROSS, &frames)?,
    };
    for (name, &slots) in shape.graphs().iter().skip(1).zip(&shape.slots) {
        let used = tokens.len().min(slots);
        let mut given = shape.inputs(slots, &tokens[..used], encoded.len() / shape.d_dec)?;
        if let Some(dir) = inputs {
            write_values(&dir.join(name), given)?;
            continue;
        }
        given.extend(cross.clone());
        let actual = match outputs {
            Some(dir) => read(&dir.join(name).join("next.raw"))?,
            None => run(name, &given)?.remove("next").context("the graph has no output named next")?,
        };
        let same = actual.iter().zip(&expected).take(used).filter(|(a, e)| **a as usize == **e).count();
        println!("{name}: {same} of {used} next tokens are the same");
    }
    if !peaks.is_empty() {
        report(peaks);
    }
    Ok(())
}

/// 단어의 시작과 끝을 찾는 head의 그래프를 음성이 들어가는 길이마다 실행해 비교한다.
///
/// `inputs`를 주면 실행하지 않고 가장 짧은 그래프의 입력을 `<이름>.raw`로 쓰고, `outputs`를 주면 다른 곳에서 실행한 그
/// 그래프의 출력을 거기서 읽는다.
pub fn check_boundary(graphs: &Path, reference: &Path, inputs: Option<&Path>, outputs: Option<&Path>) -> Result<()> {
    let shape = boundary::Shape::read(graphs)?;
    let mel = read(&reference.join(MEL))?;
    let columns = mel.len() / shape.n_mels;
    let expected = read(&reference.join("wbh.logits.f32"))?;
    let hidden = read(&reference.join(format!("enc.block.{}.out.f32", shape.layer)))?;
    let mut sizes: Vec<_> = shape.sizes.iter().filter(|size| columns <= size.mel_frames).collect();
    if inputs.is_some() || outputs.is_some() {
        sizes.drain(..sizes.len().saturating_sub(1));
    }
    for size in sizes {
        let mut turned = vec![0.0; size.mel_frames * shape.n_mels];
        mel.iter().enumerate().for_each(|(i, value)| turned[i % columns * shape.n_mels + i / columns] = *value);
        // 점수는 음성에 해당하는 mel frame에만 있다.
        let given = shape.inputs(size, turned, &hidden, expected.len() / 2);
        let name = size.graph();
        println!("{name}");
        if let Some(dir) = inputs {
            return write_values(dir, given);
        }
        let mut peaks = Vec::new();
        let actual = match outputs {
            Some(dir) => read(&dir.join("boundary.raw"))?,
            None => {
                run(&graphs.join(format!("{name}.onnx")), &given, |node, values| peaks.push(Peak::new(node, values)))?
                    .remove("boundary")
                    .context("the graph has no output named boundary")?
            }
        };
        compare("boundary", &actual[..expected.len()], &expected);
        if !peaks.is_empty() {
            report(peaks);
        }
    }
    Ok(())
}

/// dump의 설명에 적힌 행의 수.
fn forced_rows(path: &Path) -> Result<usize> {
    let text = fs::read_to_string(path).with_context(|| path.display().to_string())?;
    let description: serde_json::Value = serde_json::from_str(&text)?;
    description["shape"][0].as_u64().map(|rows| rows as usize).context("the dump has no shape")
}

fn write_values(dir: &Path, values: Inputs) -> Result<()> {
    fs::create_dir_all(dir)?;
    for (name, values) in values {
        fs::write(dir.join(format!("{name}.raw")), values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>())?;
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<f32>> {
    let bytes = fs::read(path).with_context(|| path.display().to_string())?;
    let (values, rest) = bytes.as_chunks();
    if !rest.is_empty() {
        return Err(anyhow!("{}: not a float32 file", path.display()));
    }
    Ok(values.iter().copied().map(f32::from_le_bytes).collect())
}

fn compare(name: &str, actual: &[f32], expected: &[f32]) {
    let peak = expected.iter().fold(0f32, |peak, v| peak.max(v.abs()));
    let error = actual.iter().zip(expected).fold(0f32, |error, (a, e)| error.max((a - e).abs()));
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| f64::from(*a) * f64::from(*b)).sum::<f64>();
    let cosine = dot(actual, expected) / (dot(actual, actual) * dot(expected, expected)).sqrt();
    println!(
        "{name}: max relative error {:.1e} (max |ref| {peak:.3}, max |diff| {error:.5}), cosine {cosine:.6}",
        error / peak
    );
}
