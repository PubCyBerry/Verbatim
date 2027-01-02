//! Windows용 실행 파일을 빌드해 압축 파일 하나로 묶는다.

use std::{
    env,
    fs::{self, File},
    io::Write,
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{
    android::{cargo_home, mentioned},
    tool::{root, run, sha256},
};

const TARGET: &str = "x86_64-pc-windows-msvc";

/// 압축을 풀면 생기는 폴더.
const FOLDER: &str = "Verbatim";

/// 처음 켜는 방법. 압축 파일에 함께 넣는다.
const READ_ME: &str = include_str!("windows.txt");

/// Visual C++를 따로 설치해야 있는 라이브러리의 이름.
const RUNTIMES: [&str; 4] = ["vcruntime", "msvcp1", "api-ms-win-crt-", "ucrtbase"];

/// `target/windows/verbatim-<버전>-windows-x64.zip`을 만든다.
pub fn archive() -> Result<()> {
    ensure!(cfg!(windows), "the Windows app is built on Windows");
    let version = fs::read_to_string(root().join("version.txt"))?.trim().to_owned();
    let app = program("verbatim-app", &version)?;
    let license = fs::read(root().join("core/src/keys/lexicon/LICENSE-APACHE"))?;
    let font = fs::read(root().join("core/assets/pretendard/LICENSE"))?;
    // 메모장이 아닌 편집기에서도 줄이 나뉘게 한다.
    let read_me = READ_ME.replace("\r\n", "\n").replace('\n', "\r\n");

    let out = root().join("target/windows");
    fs::create_dir_all(&out)?;
    let path = out.join(format!("verbatim-{version}-windows-x64.zip"));
    let mut zip = ZipWriter::new(File::create(&path)?);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let parts: [(&str, &[u8]); 4] = [
        ("Verbatim.exe", &app),
        ("처음 읽어 주세요.txt", read_me.as_bytes()),
        ("licenses/Apache-2.0.txt", &license),
        ("licenses/Pretendard-OFL-1.1.txt", &font),
    ];
    for (name, content) in parts {
        zip.start_file(format!("{FOLDER}/{name}"), options.compression_level(Some(9)))?;
        zip.write_all(content)?;
    }
    zip.finish()?;
    println!("{}\nSHA-256 {}", path.display(), sha256(&path)?);
    Ok(())
}

/// 다른 PC의 GPU를 확인하는 `target/windows/verbatim-gpu-check.exe`를 만든다.
pub fn gpu_check() -> Result<()> {
    ensure!(cfg!(windows), "the check is built on Windows");
    let version = fs::read_to_string(root().join("version.txt"))?.trim().to_owned();
    let program = program("verbatim-gpu-check", &version)?;
    let out = root().join("target/windows");
    fs::create_dir_all(&out)?;
    let path = out.join("verbatim-gpu-check.exe");
    fs::write(&path, program)?;
    println!("{}\nSHA-256 {}", path.display(), sha256(&path)?);
    Ok(())
}

/// `package`의 같은 이름의 실행 파일. 아무 PC에서나 켜지고, 이 PC의 경로가 들어 있지 않다.
fn program(package: &str, version: &str) -> Result<Vec<u8>> {
    let hidden = [(cargo_home()?, "cargo"), (root().to_owned(), "verbatim")];
    let hidden = hidden.map(|(folder, name)| format!("--remap-path-prefix={}={name}", folder.display()));
    // C의 라이브러리를 실행 파일에 넣는다. 넣지 않으면 Visual C++의 것을 설치하지 않은 PC에서 켜지지 않는다.
    let flags: Vec<_> = hidden.into_iter().chain(["-Ctarget-feature=+crt-static".to_owned()]).collect();
    run(Command::new(env!("CARGO"))
        .args(["build", "--locked", "--release", "--package", package, "--bin", package])
        .args(["--target", TARGET])
        .env("VERBATIM_VERSION", version)
        // 옵션을 공백이 아니라 이 문자로 나누므로 경로에 공백이 있어도 된다.
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        // C로 쓴 의존성의 오류 메시지에도 소스의 경로가 들어간다. 컴파일러가 앞의 폴더를 지우고 적게 한다.
        .env("CL", format!("/d1trimfile:\"{}\"", cargo_home()?.display()))
        .current_dir(root()))?;
    let path = root().join("target").join(TARGET).join("release").join(package).with_extension("exe");
    let program = fs::read(&path).with_context(|| path.display().to_string())?;
    if let Some(name) = RUNTIMES.into_iter().find(|name| has(&program, name)) {
        bail!("{} needs {name}*.dll, which is not on every PC", path.display());
    }
    let folders = [env::home_dir().context("no home folder")?, root().to_owned()];
    if let Some(found) = mentioned(&program, &folders) {
        bail!("{} contains a path of this PC: {found}", path.display());
    }
    Ok(program)
}

fn has(content: &[u8], name: &str) -> bool {
    content.windows(name.len()).any(|part| part.eq_ignore_ascii_case(name.as_bytes()))
}
