//! Qualcomm AI Runtime(QAIRT) SDK에서 필요한 부분을 받는다.
//!
//! SDK는 Qualcomm의 license를 따르는 비공개 소프트웨어라 저장소에 넣지 않는다. 내려받으면 그 license에 동의하는 것이다.

use std::{collections::BTreeMap, fs, io::Read, path::PathBuf};

use anyhow::{Context, Result, ensure};
use verbatim_core::inflate::sha256;
use zip::ZipArchive;

use crate::{
    net::{RemoteFile, download, unzip},
    tool::root,
};

/// 앱에 넣는 [`RUNTIME`]과 같은 판이어야 한다.
const VERSION: &str = "2.53.0.261127";
const ARCHIVE_BYTES: u64 = 3_122_799_471;
const ARCHIVE_SHA256: &str = "8984f54e1404afc04678dabb6cf4ee04d983143753061889da831f7ebadba580";
/// 정렬한 `상대 경로\0파일의 SHA-256\n` 줄 전체의 SHA-256.
const HEADERS_SHA256: &str = "fc90b12c41147fae16a97cd33407366110dd9191008f12149a32f7091b02ef9f";

/// 앱에 넣는 QNN 라이브러리. 앱은 실행 중에 dlopen으로 연다.
const RUNTIME: &str = "2.53.0";
const RUNTIME_BYTES: u64 = 84_395_958;
const RUNTIME_SHA256: &str = "19145be81c2a0d9d067a8b9570dbda29686946757f482337cff25fd8126bccb7";
/// QNN 라이브러리가 있는 ABI.
pub const RUNTIME_ABI: &str = "arm64-v8a";
/// NPU에 필요한 것. Stub과 Skel은 Hexagon의 세대마다 있다. v75는 Snapdragon 8 Gen 3, v79는 Snapdragon 8 Elite다.
const RUNTIME_PARTS: [&str; 6] = [
    "libQnnHtp.so",
    "libQnnHtpV75Skel.so",
    "libQnnHtpV75Stub.so",
    "libQnnHtpV79Skel.so",
    "libQnnHtpV79Stub.so",
    "libQnnSystem.so",
];

fn url() -> String {
    let base = "https://softwarecenter.qualcomm.com/api/download/software/sdks/Qualcomm_AI_Runtime_Community/All";
    format!("{base}/{VERSION}/v{VERSION}.zip")
}

/// 모델을 변환하는 도구와 HTP 시뮬레이터를 `.toolchain/qnn/sdk`에 둔다. 압축 파일의 크기는 약 3.1 GB다.
pub fn sdk() -> Result<()> {
    let dir = root().join(".toolchain/qnn");
    let sdk = dir.join("sdk/qairt").join(VERSION);
    let stamp = sdk.join(".verbatim-qairt-tools");
    if fs::read_to_string(&stamp).is_ok_and(|made| made == ARCHIVE_SHA256) {
        println!("QAIRT SDK {VERSION}: ready");
        return Ok(());
    }
    let archive = dir.join(format!("sdk-dl/v{VERSION}.zip"));
    download(&url(), ARCHIVE_BYTES, ARCHIVE_SHA256, &archive)?;
    let prefix = format!("qairt/{VERSION}");
    // 변환 도구, 그 도구가 쓰는 라이브러리와 Python 모듈, 시뮬레이터가 있는 부분만 푼다.
    let parts = ["bin", "lib/x86_64-linux-clang", "lib/python", "include/QNN", "LICENSE.pdf", "QNN_NOTICE.txt"];
    let count = unzip(&archive, |name| {
        let name = name.strip_prefix(&prefix).ok()?;
        parts.iter().any(|part| name.starts_with(part)).then(|| sdk.join(name))
    })?;
    fs::write(stamp, ARCHIVE_SHA256)?;
    println!("QAIRT SDK {VERSION}: {count} files in {}", sdk.display());
    Ok(())
}

/// NPU 실행 코드의 Rust 정의를 만드는 데 쓰는 QNN C API header를 `.toolchain/qnn/include/QNN`에 둔다.
///
/// SDK의 압축 파일은 약 3 GB이므로 그 안의 목록과 header만 읽는다.
pub fn headers() -> Result<()> {
    let dir = root().join(".toolchain/qnn/include/QNN");
    let stamp = dir.join(".verbatim-qnn-headers");
    let wanted = format!("{VERSION} {HEADERS_SHA256}\n");
    if fs::read_to_string(&stamp).is_ok_and(|made| made == wanted) {
        println!("QNN headers {VERSION}: ready");
        return Ok(());
    }

    let mut zip = ZipArchive::new(RemoteFile::open(&url())?)?;
    let prefix = format!("qairt/{VERSION}/include/QNN");
    let mut files = BTreeMap::new();
    for i in 0..zip.len() {
        // 압축 파일의 목록에 있는 내용만 본다. by_index는 파일이 있는 자리를 읽으므로 모든 파일에 쓰면 SDK를 다 받게 된다.
        let entry = zip.by_index_data(i)?;
        let name = entry.enclosed_name().context("the archive has a path outside of it")?;
        let Some(path) = name.strip_prefix(&prefix).ok().filter(|_| entry.is_file()) else { continue };
        let path = path.to_string_lossy().replace('\\', "/");
        let mut data = Vec::new();
        zip.by_index(i)?.read_to_end(&mut data)?;
        files.insert(path, data);
    }
    let mut manifest = String::new();
    for (path, data) in &files {
        manifest += &format!("{path}\0{}\n", sha256(&data[..], || Ok(()))?);
    }
    let actual = sha256(manifest.as_bytes(), || Ok(()))?;
    ensure!(actual == HEADERS_SHA256, "unexpected hash of the QNN headers {VERSION}: {actual}");

    let _ = fs::remove_dir_all(&dir);
    for (path, data) in &files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().context("no parent directory")?)?;
        fs::write(path, data)?;
    }
    fs::write(stamp, wanted)?;
    println!("QNN headers {VERSION}: {} files", files.len());
    Ok(())
}

/// 앱에 넣을 QNN 라이브러리를 Maven에서 받아 풀고 그 경로를 돌려준다.
pub fn runtime() -> Result<Vec<PathBuf>> {
    let name = format!("qnn-runtime-{RUNTIME}.aar");
    let archive = root().join(".toolchain/dl").join(&name);
    let url = format!("https://repo1.maven.org/maven2/com/qualcomm/qti/qnn-runtime/{RUNTIME}/{name}");
    download(&url, RUNTIME_BYTES, RUNTIME_SHA256, &archive)?;
    let dir = root().join("target/android/qnn").join(RUNTIME);
    let paths = RUNTIME_PARTS.map(|part| dir.join(part));
    if !paths.iter().all(|path| path.exists()) {
        let folder = format!("jni/{RUNTIME_ABI}");
        let count = unzip(&archive, |name| {
            let part = name.strip_prefix(&folder).ok()?;
            RUNTIME_PARTS.iter().any(|wanted| part.as_os_str() == *wanted).then(|| dir.join(part))
        })?;
        ensure!(count == RUNTIME_PARTS.len(), "{name} does not have the expected libraries");
    }
    Ok(paths.into())
}
