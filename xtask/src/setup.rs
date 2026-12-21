//! 빌드에 필요한 것을 준비한다. 이미 있는 것은 다시 받지 않는다.

use std::{fs, path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use verbatim_core::catalog::{self, Model};

use crate::{
    android::BUILD_TOOLS,
    net::{download, unzip},
    qairt,
    tool::{files, output, root, run},
    ui,
};

/// C++ 라이브러리와 header의 저장소. `third_party`의 같은 이름의 폴더에 받는다.
struct Source {
    name: &'static str,
    owner: &'static str,
    tag: &'static str,
    /// 검증한 commit. tag가 다른 commit으로 옮겨졌으면 빌드하지 않는다.
    commit: &'static str,
}

const TRANSCRIBE: Source = Source {
    name: "transcribe.cpp",
    owner: "handy-computer",
    tag: "v0.6.0",
    commit: "fcdf11ce393741db1bf7a84c9d3b6d74c6684866",
};

/// GPU 백엔드를 컴파일하는 데 쓰는 header. NDK에는 Vulkan C header만 있고 `vulkan.hpp`와 OpenCL header가 없다.
const HEADERS: [Source; 3] = [
    Source {
        name: "Vulkan-Headers",
        owner: "KhronosGroup",
        tag: "vulkan-sdk-1.4.370.0",
        commit: "ca4ece43971296ea761ab4d80425b2bdc142db71",
    },
    Source {
        name: "SPIRV-Headers",
        owner: "KhronosGroup",
        tag: "vulkan-sdk-1.4.370.0",
        commit: "fb1379425b16e58dcbdda7be0f8604a7f5cdce78",
    },
    Source {
        name: "OpenCL-Headers",
        owner: "KhronosGroup",
        tag: "v2026.05.29",
        commit: "6fe718c31a45fe25151362a72ef041c3a1047cbd",
    },
];

const TAURI_CLI: &str = "2.13.1";

/// `with_sdk`면 Android SDK도 `.toolchain/android-sdk`에 설치한다.
pub fn setup(with_sdk: bool) -> Result<()> {
    clone(&TRANSCRIBE)?;
    apply_patches()?;
    for source in &HEADERS {
        clone(source)?;
    }
    qairt::headers()?;
    libclang()?;
    tauri_cli()?;
    // 빌드한 화면이 없으면 app이 컴파일되지 않는다.
    ui::build()?;
    if with_sdk { android_sdk() } else { Ok(()) }
}

/// PC에서 시험하거나 기기로 복사할 모델을 `models`에 받는다.
pub fn model(id: &str) -> Result<()> {
    let known = || catalog::ALL.iter().chain([&catalog::DIARIZER]).map(|m| m.id).collect::<Vec<_>>().join(", ");
    let model = Model::by_id(id).with_context(|| format!("unknown model: {id}. Known models: {}", known()))?;
    let path = root().join("models").join(model.file_name);
    download(&model.url(), model.size_bytes, model.sha256, &path)?;
    println!("{}", path.display());
    Ok(())
}

fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    command
}

fn clone(source: &Source) -> Result<()> {
    let Source { name, owner, tag, commit } = source;
    let dir = root().join("third_party").join(name);
    if !dir.exists() {
        let url = format!("https://github.com/{owner}/{name}");
        let quiet = ["-c", "advice.detachedHead=false"];
        run(Command::new("git").args(quiet).args(["clone", "--depth", "1", "--branch", tag, &url]).arg(&dir))?;
    }
    let head = output(git(&dir).args(["rev-parse", "HEAD"]))?;
    ensure!(head.trim() == *commit, "{name} is not at the verified commit: {}", head.trim());
    println!("{name} {tag}: ready");
    Ok(())
}

/// `patches/transcribe.cpp`의 수정을 번호 순서로 적용한다.
fn apply_patches() -> Result<()> {
    let source = root().join("third_party").join(TRANSCRIBE.name);
    let patches = files(&root().join("patches").join(TRANSCRIBE.name))?;
    // 되돌릴 수 있는 마지막 patch까지 이미 적용돼 있다. 그 앞의 patch는 뒤의 patch에 가려 되돌릴 수 없을 수 있다.
    let applied = patches.iter().rposition(|patch| {
        let check = git(&source).args(["apply", "--reverse", "--check"]).arg(patch).output();
        check.is_ok_and(|check| check.status.success())
    });
    for patch in &patches[applied.map_or(0, |i| i + 1)..] {
        run(git(&source).arg("apply").arg(patch))?;
    }
    println!("{}: {} patches applied", TRANSCRIBE.name, patches.len());
    Ok(())
}

/// QNN header에서 Rust 정의를 만드는 데 쓰는 libclang. Windows가 아니면 운영체제의 패키지를 쓴다.
fn libclang() -> Result<()> {
    let dll = root().join(".toolchain/libclang/libclang.dll");
    if !cfg!(windows) || dll.exists() {
        return Ok(());
    }
    let package = root().join(".toolchain/dl/libclang.runtime.win-x64.21.1.8.nupkg");
    download(
        "https://api.nuget.org/v3-flatcontainer/libclang.runtime.win-x64/21.1.8/libclang.runtime.win-x64.21.1.8.nupkg",
        38_483_571,
        "1296aa72d506a3511e3f509f4966365133af9c935d301a63ec2242bd8c3180ce",
        &package,
    )?;
    let inside = Path::new("runtimes/win-x64/native/libclang.dll");
    ensure!(unzip(&package, |name| (name == inside).then(|| dll.clone()))? == 1, "no libclang.dll in the package");
    Ok(())
}

fn tauri_cli() -> Result<()> {
    let root = root().join(".toolchain/cargo");
    let installed = output(Command::new(root.join("bin/cargo-tauri")).args(["tauri", "--version"]));
    if !installed.is_ok_and(|version| version.trim().ends_with(&format!(" {TAURI_CLI}"))) {
        let install = ["install", "tauri-cli", "--locked", "--version", TAURI_CLI, "--root"];
        run(Command::new(env!("CARGO")).args(install).arg(&root))?;
    }
    println!("tauri-cli {TAURI_CLI}: ready");
    Ok(())
}

/// Android SDK를 설치한다. sdkmanager는 license에 동의하는지 묻지 않으므로, 설치하면 동의하는 것이다.
fn android_sdk() -> Result<()> {
    let build_tools = format!("build-tools;{BUILD_TOOLS}");
    let packages = ["platform-tools", "platforms;android-36", &build_tools, "ndk;28.2.13676358", "cmake;3.31.6"];
    ensure!(
        cfg!(windows),
        "--sdk works only on Windows. Install these in the SDK at ANDROID_HOME: {}",
        packages.join(" ")
    );
    let sdk = root().join(".toolchain/android-sdk");
    let tools = sdk.join("cmdline-tools/latest");
    if !tools.exists() {
        let archive = root().join(".toolchain/dl/cmdline-tools.zip");
        download(
            "https://dl.google.com/android/repository/commandlinetools-win-17093898_latest.zip",
            148_405_829,
            "38b020bc7228564ced7ca5657410569f2528e1a64d4987d9a3eb5ca19c2fdf4a",
            &archive,
        )?;
        unzip(&archive, |name| name.strip_prefix("cmdline-tools").ok().map(|path| tools.join(path)))?;
    }
    fs::create_dir_all(&sdk)?;
    run(Command::new(tools.join("bin/sdkmanager.bat")).arg(format!("--sdk_root={}", sdk.display())).args(packages))?;
    println!("Android SDK: {}", sdk.display());
    Ok(())
}
