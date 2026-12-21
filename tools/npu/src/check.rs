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
};

use crate::encoder::{Inputs, Shape};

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
/// `outputs`를 주면 그래프를 실행하지 않고 다른 곳에서 실행한 출력을 거기서 읽는다.
pub fn check(graphs: &Path, reference: &Path, outputs: Option<&Path>) -> Result<()> {
    let shape = Shape::read(graphs)?;
    let (inputs, valid) = shape.inputs(&read(&reference.join(MEL))?)?;
    println!("encoder frames of the audio: {valid}");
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
    Ok(())
}

/// 그래프의 입력을 `<이름>.raw`로 쓴다. 다른 곳에서 그래프를 실행할 때 쓴다.
pub fn write_inputs(graphs: &Path, reference: &Path, dir: &Path) -> Result<()> {
    let (inputs, _) = Shape::read(graphs)?.inputs(&read(&reference.join(MEL))?)?;
    fs::create_dir_all(dir)?;
    for (name, values) in inputs {
        fs::write(dir.join(format!("{name}.raw")), values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>())?;
    }
    Ok(())
}

/// 그래프를 차례로 실행한다. 앞 그래프의 `hidden_out`이 다음 그래프의 `hidden_in`이다.
fn run_all(dir: &Path, shape: &Shape, mut inputs: Inputs) -> Result<Inputs> {
    let mut outputs = Inputs::new();
    let mut peaks = Vec::new();
    for graph in shape.graphs() {
        let peak = |node: String, values: &[f32]| {
            let value = values.iter().fold(0f32, |peak, v| peak.max(v.abs()));
            peaks.push(Peak { value, finite: values.iter().all(|v| v.is_finite()), node: format!("{graph} {node}") });
        };
        outputs.extend(run(&dir.join(format!("{graph}.onnx")), &inputs, peak)?);
        inputs.extend(outputs.remove("hidden_out").map(|hidden| ("hidden_in".to_owned(), hidden)));
    }
    peaks.sort_by(|a, b| b.value.total_cmp(&a.value));
    for Peak { value, node, .. } in peaks.iter().take(TOP) {
        println!("  {value:>10.2}  {node}");
    }
    let over = peaks.iter().filter(|peak| !peak.finite || peak.value > FP16_MAX).count();
    println!("{over} of {} intermediate values exceed fp16 ({FP16_MAX})", peaks.len());
    Ok(outputs)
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
        values.push(Tensor::from_shape(&shape, given)?.into_tvalue());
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
    names.into_iter().zip(&outputs).map(|(name, value)| Ok((name, floats(value)?.to_vec()))).collect()
}

fn floats(value: &TValue) -> TractResult<&[f32]> {
    value.to_plain_array_view::<f32>()?.to_slice().context("the values are not contiguous")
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
