//! QAIRT SDK의 변환 도구와 HTP 시뮬레이터를 Docker 컨테이너에서 실행한다. SDK의 도구는 Linux용만 있다.

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf, absolute},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use serde_json::json;

use crate::encoder::export;

/// 컨테이너 안에서 SDK를 연결하는 위치. Dockerfile의 QAIRT_SDK_ROOT와 같다.
const LIBRARIES: &str = "/qairt/lib/x86_64-linux-clang";

/// context binary를 실행할 SoC. 다른 SoC의 값은 QAIRT 문서의 "Supported Snapdragon Devices"에 있다.
pub struct Target {
    pub soc_model: u32,
    pub dsp_arch: String,
}

/// GGUF의 encoder를 context binary로 변환해 `out`에 둔다. 중간 파일은 `out`의 work에 남는다.
pub fn convert(gguf: &Path, out: &Path, seconds: usize, parts: usize, target: &Target, memory_gb: u32) -> Result<()> {
    let container = Container::new("convert", memory_gb)?;
    let work = out.join("work");
    println!("[1/3] GGUF -> ONNX");
    let shape = export(gguf, &work.join("onnx"), seconds, parts, false)?;
    let run = |arguments: &[&str]| container.run(&[(out, "/out")], arguments);
    for name in shape.graphs() {
        println!("[2/3] {name}: ONNX -> DLC (fp16)");
        let (onnx, dlc) = (format!("/out/work/onnx/{name}.onnx"), format!("/out/work/{name}.dlc"));
        run(&["qairt-converter", "-i", &onnx, "--output_path", &dlc, "--float_bitwidth", "16"])?;

        println!("[3/3] {name}: DLC -> context binary (soc_model {}, {})", target.soc_model, target.dsp_arch);
        let (htp, extensions) = (format!("{name}.htp.json"), format!("{name}.ext.json"));
        let settings = json!({
            "graphs": [{ "graph_names": [name], "vtcm_mb": 0, "O": 3 }],
            "devices": [{ "soc_model": target.soc_model, "dsp_arch": target.dsp_arch }],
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
            &dlc,
            "--binary_file",
            name,
            "--output_dir",
            "/out",
            "--config_file",
            &format!("/out/work/{extensions}"),
        ])?;
    }
    shape.write(out)?;
    for name in shape.graphs() {
        let path = out.join(format!("{name}.bin"));
        let size = fs::metadata(&path).with_context(|| path.display().to_string())?.len();
        println!("{}: {:.0} MB", path.display(), size as f64 / 1e6);
    }
    Ok(())
}

/// 저장소와 HTP 시뮬레이터를 연결한 컨테이너에서 명령을 실행한다. 빌드 결과는 Docker volume에 남는다.
pub fn simulate(command: &[String], memory_gb: u32) -> Result<()> {
    let container = Container::new("simulate", memory_gb)?;
    let volumes = [("verbatim-linux-target", "/repo/target"), ("verbatim-cargo-registry", "/root/.cargo/registry")];
    let mounts = [(root(), "/repo")].into_iter().chain(volumes.map(|(name, target)| (Path::new(name), target)));
    let command: Vec<&str> = command.iter().map(String::as_str).collect();
    container.run(&mounts.collect::<Vec<_>>(), &command)
}

/// Dockerfile의 단계 하나로 만든 컨테이너.
struct Container {
    image: String,
    sdk: PathBuf,
    memory_gb: u32,
}

impl Container {
    fn new(stage: &str, memory_gb: u32) -> Result<Self> {
        let versions = root().join(".toolchain/qnn/sdk/qairt");
        let sdk = fs::read_dir(versions).ok().and_then(|found| found.flatten().map(|entry| entry.path()).max());
        let sdk = sdk.context("no QAIRT SDK. Run cargo xtask qairt")?;
        let image = format!("verbatim-qairt:{stage}");
        let source = root().join("tools/npu");
        run(Command::new("docker").args(["build", "--quiet", "--target", stage, "--tag", &image]).arg(source))?;
        Ok(Self { image, sdk, memory_gb })
    }

    /// `mounts`는 폴더의 경로나 volume의 이름과 컨테이너 안의 위치다.
    fn run(&self, mounts: &[(&Path, &str)], arguments: &[&str]) -> Result<()> {
        let mut command = Command::new("docker");
        command.args(["run", "--rm", &format!("--memory={}g", self.memory_gb)]);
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
