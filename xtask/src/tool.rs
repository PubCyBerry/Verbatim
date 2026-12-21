//! 여러 명령이 함께 쓰는 도구.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use verbatim_core::inflate;

/// 저장소의 루트.
pub fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the crate is in the repository")
}

/// 실행하고 끝날 때까지 기다린다. 실패하면 오류로 본다.
pub fn run(command: &mut Command) -> Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command.status().with_context(|| format!("cannot run {name}"))?;
    ensure!(status.success(), "{name} failed ({status})");
    Ok(())
}

/// 실행하고 표준 출력을 돌려준다.
pub fn output(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.output().with_context(|| format!("cannot run {name}"))?;
    ensure!(output.status.success(), "{name} failed ({}): {}", output.status, String::from_utf8_lossy(&output.stderr));
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// 폴더 안의 모든 파일. 이름 순서로 정렬한다.
pub fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| dir.display().to_string())? {
        let path = entry?.path();
        if path.is_dir() { found.extend(files(&path)?) } else { found.push(path) }
    }
    found.sort();
    Ok(found)
}

/// 폴더의 파일을 다른 폴더에 같은 구조로 덮어쓴다.
pub fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    for file in files(from)? {
        let target = to.join(file.strip_prefix(from)?);
        fs::create_dir_all(target.parent().expect("the file is in a folder"))?;
        fs::copy(&file, &target).with_context(|| target.display().to_string())?;
    }
    Ok(())
}

/// 파일의 SHA-256.
pub fn sha256(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| path.display().to_string())?;
    Ok(inflate::sha256(file, || Ok(()))?)
}
