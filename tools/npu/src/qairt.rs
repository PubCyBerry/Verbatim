//! QAIRT SDK의 변환 도구와 HTP 시뮬레이터를 Docker 컨테이너에서 실행한다. SDK의 도구는 Linux용만 있다.

use std::{
    ffi::OsString,
    fmt::Write as _,
    fs,
    io::Write as _,
    path::{Path, PathBuf, absolute},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use verbatim_core::fingerprint::fingerprint;

use crate::Limit;

/// 컨테이너 안에서 SDK를 연결하는 위치. Dockerfile의 QAIRT_SDK_ROOT와 같다.
const LIBRARIES: &str = "/qairt/lib/x86_64-linux-clang";

/// context binary를 실행할 SoC. 다른 SoC의 값은 QAIRT 문서의 "Supported Snapdragon Devices"에 있다.
pub struct Target {
    pub soc_model: u32,
    pub dsp_arch: String,
    /// 그래프를 최적화하는 수준. 높을수록 변환이 오래 걸린다.
    pub optimization: u32,
}

/// 파일 하나에 담는 그래프. 여러 그래프가 같은 가중치를 쓰면 한 벌만 담는다.
pub struct Binary {
    pub name: String,
    pub graphs: Vec<String>,
}

/// GGUF를 context binary로 변환해 `out`에 둔다. 중간 파일은 `out`의 work에 남는다.
///
/// `export`는 받은 폴더에 ONNX 그래프를 쓰고, 그래프를 나누어 담을 파일을 돌려준다.
pub fn convert(
    out: &Path,
    export: impl FnOnce(&Path) -> Result<Vec<Binary>>,
    target: &Target,
    limit: &Limit,
) -> Result<()> {
    let container = Container::new("convert", limit)?;
    let work = out.join("work");
    println!("[1/3] GGUF -> ONNX");
    let binaries = export(&work.join("onnx"))?;
    let run = |arguments: &[&str]| container.run(&[(out, "/out")], arguments);
    let dlc = |graph: &String| format!("/out/work/{graph}.dlc");
    for Binary { name, graphs } in &binaries {
        for graph in graphs {
            println!("[2/3] {graph}: ONNX -> DLC (fp16)");
            let onnx = format!("/out/work/onnx/{graph}.onnx");
            run(&["qairt-converter", "-i", &onnx, "--output_path", &dlc(graph), "--float_bitwidth", "16"])?;
        }

        println!("[3/3] {name}: DLC -> context binary (soc_model {}, {})", target.soc_model, target.dsp_arch);
        let (htp, extensions) = (format!("{name}.htp.json"), format!("{name}.ext.json"));
        let settings = json!({
            "graphs": [{ "graph_names": graphs, "vtcm_mb": 0, "O": target.optimization }],
            "devices": [{ "soc_model": target.soc_model, "dsp_arch": target.dsp_arch }],
            "context": { "weight_sharing_enabled": graphs.len() > 1 },
        });
        fs::write(work.join(&htp), settings.to_string())?;
        let settings = json!({ "backend_extensions": {
            "shared_library_path": format!("{LIBRARIES}/libQnnHtpNetRunExtensions.so"),
            "config_file_path": format!("/out/work/{htp}"),
        } });
        fs::write(work.join(&extensions), settings.to_string())?;
        run(&[
            "qnn-context-binary-generator",
            "--backend",
            &format!("{LIBRARIES}/libQnnHtp.so"),
            "--model",
            &format!("{LIBRARIES}/libQnnModelDlc.so"),
            "--dlc_path",
            &graphs.iter().map(dlc).collect::<Vec<_>>().join(","),
            "--binary_file",
            name,
            "--output_dir",
            "/out",
            "--config_file",
            &format!("/out/work/{extensions}"),
        ])?;
    }
    for Binary { name, .. } in &binaries {
        let path = out.join(format!("{name}.bin"));
        let size = fs::metadata(&path).with_context(|| path.display().to_string())?.len();
        println!("{}: {:.0} MB", path.display(), size as f64 / 1e6);
    }
    Ok(())
}

/// context binary의 구성을 `out`의 끝에 적는다. 앱은 engine/assets/npu-graphs.txt의 표로 파일을 연다.
pub fn describe(binary: &Path, out: &Path, limit: &Limit) -> Result<()> {
    // SAFETY: 읽는 동안 파일을 바꾸지 않는다.
    let map = unsafe { memmap2::Mmap::map(&fs::File::open(binary).with_context(|| binary.display().to_string())?) }?;
    let dir = absolute(binary)?.parent().context("the binary has no directory")?.to_owned();
    let name = binary.file_name().and_then(|name| name.to_str()).context("the file name is not UTF-8")?;
    let json = format!("{name}.info.json");
    let arguments = ["--context_binary", &format!("/in/{name}"), "--json_file", &format!("/in/{json}")];
    Container::new("convert", limit)?
        .run(&[(&dir, "/in")], &[&["qnn-context-binary-utility"], &arguments[..]].concat())?;
    let text = fs::read_to_string(dir.join(&json))?;
    fs::remove_file(dir.join(&json))?;
    let graphs = table(&serde_json::from_str(&text)?)?;
    let mut out = fs::OpenOptions::new().append(true).open(out).with_context(|| out.display().to_string())?;
    Ok(write!(out, "\nfile {} {:016x}\n{graphs}", map.len(), fingerprint(&map))?)
}

/// 그래프마다 이름 한 줄과, 입력과 출력마다 번호, 이름, 자료형, 크기를 적은 한 줄.
fn table(info: &Value) -> Result<String> {
    let list = |value: &Value| value.as_array().cloned().context("the description has an unexpected shape");
    let mut table = String::new();
    for graph in list(&info["info"]["graphs"])? {
        let graph = &graph["info"];
        writeln!(table, "graph {}", graph["graphName"].as_str().context("a graph has no name")?)?;
        for (word, key) in [("in", "graphInputs"), ("out", "graphOutputs")] {
            for tensor in list(&graph[key])? {
                let tensor = &tensor["info"];
                let kind = match tensor["dataType"].as_str() {
                    Some("QNN_DATATYPE_FLOAT_32") => "f32",
                    Some("QNN_DATATYPE_FLOAT_16") => "f16",
                    Some("QNN_DATATYPE_INT_32") => "i32",
                    other => bail!("unsupported data type: {other:?}"),
                };
                let (id, name) = (tensor["id"].as_u64(), tensor["name"].as_str());
                let (id, name) = id.zip(name).context("a tensor has no id or name")?;
                write!(table, "{word} {id} {name} {kind}")?;
                for dim in list(&tensor["dimensions"])? {
                    write!(table, " {dim}")?;
                }
                writeln!(table)?;
            }
        }
    }
    Ok(table)
}

/// 저장소와 HTP 시뮬레이터를 연결한 컨테이너에서 명령을 실행한다. 빌드 결과는 Docker volume에 남는다.
pub fn simulate(command: &[String], limit: &Limit) -> Result<()> {
    let container = Container::new("simulate", limit)?;
    let volumes = [("verbatim-linux-target", "/repo/target"), ("verbatim-cargo-registry", "/root/.cargo/registry")];
    let mounts = [(root(), "/repo")].into_iter().chain(volumes.map(|(name, target)| (Path::new(name), target)));
    let command: Vec<&str> = command.iter().map(String::as_str).collect();
    container.run(&mounts.collect::<Vec<_>>(), &command)
}

/// Dockerfile의 단계 하나로 만든 컨테이너.
struct Container {
    image: String,
    sdk: PathBuf,
    limit: Limit,
}

impl Container {
    fn new(stage: &str, limit: &Limit) -> Result<Self> {
        let versions = root().join(".toolchain/qnn/sdk/qairt");
        let sdk = fs::read_dir(versions).ok().and_then(|found| found.flatten().map(|entry| entry.path()).max());
        let sdk = sdk.context("no QAIRT SDK. Run cargo xtask qairt")?;
        let image = format!("verbatim-qairt:{stage}");
        let source = root().join("tools/npu");
        run(Command::new("docker").args(["build", "--quiet", "--target", stage, "--tag", &image]).arg(source))?;
        Ok(Self { image, sdk, limit: limit.clone() })
    }

    /// `mounts`는 폴더의 경로나 volume의 이름과 컨테이너 안의 위치다.
    fn run(&self, mounts: &[(&Path, &str)], arguments: &[&str]) -> Result<()> {
        let mut command = Command::new("docker");
        command.args(["run", "--rm", &format!("--memory={}g", self.limit.memory_gb)]);
        command.args(self.limit.cpus.map(|cpus| format!("--cpus={cpus}")));
        command.arg("--mount").arg(mount(&self.sdk, "/qairt,readonly")?);
        for (source, target) in mounts {
            command.arg("--mount").arg(mount(source, target)?);
        }
        run(command.arg(&self.image).args(arguments))
    }
}

/// `source`가 이름뿐이면 volume, 경로면 폴더다.
fn mount(source: &Path, target: &str) -> Result<OsString> {
    let volume = source.components().count() == 1 && !source.exists();
    let (kind, source) = if volume { ("volume", source.to_owned()) } else { ("bind", absolute(source)?) };
    let mut mount = OsString::from(format!("type={kind},source="));
    mount.push(source);
    mount.push(format!(",target={target}"));
    Ok(mount)
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("the crate is in the repository")
}

fn run(command: &mut Command) -> Result<()> {
    let status = command.status().context("cannot run docker")?;
    ensure!(status.success(), "docker failed ({status})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_becomes_lines_the_app_reads() {
        let tensor = |id: u32, name: &str, dims: &[u32]| json!({ "info": { "id": id, "name": name, "dataType": "QNN_DATATYPE_FLOAT_16", "dimensions": dims } });
        let graph = json!({ "info": {
            "graphName": "encoder_0_5s",
            "graphInputs": [tensor(7, "mel", &[1, 1, 501, 128])],
            "graphOutputs": [tensor(9, "enc_dec", &[1, 63, 1024])],
        } });
        let table = table(&json!({ "info": { "graphs": [graph] } })).unwrap();
        assert_eq!(table, "graph encoder_0_5s\nin 7 mel f16 1 1 501 128\nout 9 enc_dec f16 1 63 1024\n");
        assert!(super::table(&json!({})).is_err());
    }
}
