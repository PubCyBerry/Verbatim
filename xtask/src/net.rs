//! 파일을 받고 압축을 푼다.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, ensure};
use ureq::{Agent, ResponseExt};
use verbatim_core::{
    download::{Watch, fetch, get, size},
    fmt::bytes,
    state::Transfer,
};
use zip::ZipArchive;

use crate::tool::sha256;

const ATTEMPTS: u32 = 4;

/// 파일을 받아 SHA-256을 확인하고 `path`에 둔다. 이미 받은 파일은 그대로 쓴다.
pub fn download(url: &str, size_bytes: u64, expected: &str, path: &Path) -> Result<()> {
    if size(path) == size_bytes {
        return Ok(());
    }
    let name = path.file_name().context("no file name")?.to_string_lossy();
    fs::create_dir_all(path.parent().context("no parent directory")?)?;
    let part = path.with_file_name(format!("{name}.part"));
    let report = |t: Transfer| {
        print!("\r{name}: {} / {}", bytes(t.done_bytes), bytes(t.total_bytes));
        let _ = io::stdout().flush();
    };
    let watch = Watch { cancel: &AtomicBool::new(false), report: &report, free_only: false };
    // 끊기면 받은 자리부터 이어 받는다.
    retry(|| fetch(get, url, 0, size_bytes, &part, &watch).map_err(|e| anyhow!(e)))?;
    println!("\r{name}: {}", bytes(size_bytes));
    let actual = sha256(&part)?;
    if actual != expected {
        fs::remove_file(&part)?;
    }
    ensure!(actual == expected, "unexpected SHA-256 of {name}: {actual}");
    fs::rename(part, path)?;
    Ok(())
}

/// 연결이 끊기거나 서버가 잠시 거절하면 기다렸다가 다시 한다.
fn retry<T>(mut run: impl FnMut() -> Result<T>) -> Result<T> {
    for attempt in 0..ATTEMPTS - 1 {
        if let Ok(value) = run() {
            return Ok(value);
        }
        thread::sleep(Duration::from_secs(1 << attempt));
    }
    run()
}

/// HTTP Range 요청으로 필요한 부분만 읽는 원격 파일. 읽은 블록은 메모리에 둔다.
pub struct RemoteFile {
    agent: Agent,
    url: String,
    size: u64,
    pos: u64,
    blocks: HashMap<u64, Vec<u8>>,
}

const BLOCK: u64 = 1 << 20;

impl RemoteFile {
    pub fn open(url: &str) -> Result<Self> {
        let agent = Agent::config_builder().timeout_per_read(Some(Duration::from_secs(120))).build().into();
        let mut file = Self { agent, url: url.to_owned(), size: 0, pos: 0, blocks: HashMap::new() };
        // 서버가 HEAD를 받지 않으므로 첫 바이트를 요청해 전체 크기와 redirect된 주소를 얻는다.
        let first = file.request(0, 0)?;
        let range = first.headers().get("Content-Range").context("the server did not tell the file size")?.to_str()?;
        file.size = range.rsplit('/').next().unwrap_or_default().parse().context("Content-Range")?;
        file.url = first.get_uri().to_string();
        Ok(file)
    }

    fn request(&self, first: u64, last: u64) -> Result<ureq::http::Response<ureq::Body>> {
        let response = retry(|| {
            let request = self.agent.get(&self.url).header("User-Agent", "curl/8");
            Ok(request.header("Range", format!("bytes={first}-{last}")).call()?)
        })?;
        ensure!(response.status() == 206, "the server does not support range requests ({})", response.status());
        Ok(response)
    }

    fn block(&mut self, index: u64) -> Result<&[u8]> {
        if !self.blocks.contains_key(&index) {
            let first = index * BLOCK;
            let last = (first + BLOCK).min(self.size) - 1;
            let block = self.request(first, last)?.into_body().read_to_vec()?;
            ensure!(block.len() as u64 == last - first + 1, "unexpected response size");
            self.blocks.insert(index, block);
        }
        Ok(&self.blocks[&index])
    }
}

impl Read for RemoteFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.size {
            return Ok(0);
        }
        let start = (self.pos % BLOCK) as usize;
        let block = &self.block(self.pos / BLOCK).map_err(io::Error::other)?[start..];
        let n = buffer.len().min(block.len());
        buffer[..n].copy_from_slice(&block[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for RemoteFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(offset) => self.pos.checked_add_signed(offset),
            SeekFrom::End(offset) => self.size.checked_add_signed(offset),
        };
        self.pos = pos.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

/// zip의 파일 가운데 `place`가 경로를 돌려주는 것만 그 경로에 풀고, 푼 파일의 수를 돌려준다.
pub fn unzip(archive: &Path, place: impl Fn(&Path) -> Option<PathBuf>) -> Result<usize> {
    let mut zip = ZipArchive::new(File::open(archive).with_context(|| archive.display().to_string())?)?;
    let mut count = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        // 폴더 밖을 가리키는 이름이면 None이다.
        let name = entry.enclosed_name().context("the archive has a path outside of it")?;
        let Some(path) = place(&name).filter(|_| entry.is_file()) else { continue };
        fs::create_dir_all(path.parent().context("no parent directory")?)?;
        io::copy(&mut entry, &mut File::create(&path).with_context(|| path.display().to_string())?)?;
        // 실행 권한은 zip의 Unix mode에 들어 있다.
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(mode))?;
        }
        count += 1;
    }
    Ok(count)
}
