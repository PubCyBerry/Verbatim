//! 기기에 있는 모델 파일.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use verbatim_core::{
    catalog::{self, Model, NpuFile, NpuSpec},
    download::{Failure, Get, Reason, Result, Watch, fetch_patiently, size},
    inflate::{inflate_raw, sha256},
    state::{FileState, Transfer},
};
use verbatim_engine::{asr::Asr, error, writer};

use crate::platform;

const BAD_CHECKSUM: &str = "the SHA-256 is wrong";

/// 지우지 못한 파일을 다시 지워 볼 때까지의 간격과 수. Windows는 열려 있는 파일을 지우지 못하고, GPU에 올린 모델은 닫은 뒤에도 0.4초쯤
/// 파일을 놓지 않는다.
const REMOVE_AGAIN: Duration = Duration::from_millis(200);
const PATIENCE: u32 = if cfg!(windows) { 15 } else { 0 };

/// 다시 놓은 가중치를 두는 폴더의 확장자.
const PACKED: &str = "packed";
/// 언어 모델에 필요한 것이 모두 든 파일의 확장자.
const BUNDLE: &str = "bundle";

pub struct ModelFiles {
    /// 모델을 두는 폴더. `/sdcard/Android/data/dev.verbatim.demo/files/models`
    dir: PathBuf,
}

/// 없는 파일은 지운 것으로 본다. 실패하면 `again`번까지 다시 해 본다.
fn remove(path: &Path, again: u32) -> io::Result<()> {
    let mut left = again;
    loop {
        match fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) if left > 0 => left -= 1,
            done => return done,
        }
        thread::sleep(REMOVE_AGAIN);
    }
}

impl ModelFiles {
    pub fn open(dir: PathBuf) -> Self {
        if let Err(e) = fs::create_dir_all(&dir) {
            error!("Verbatim", "could not create {}: {e}", dir.display());
        }
        let files = Self { dir };
        files.finish_bundles();
        files.clean_packed();
        files.clean_unpacked();
        files
    }

    /// 언어 모델의 파일을 바꾸다가 앱이 끝났으면 뒷정리를 한다. 다 만들지 못한 것은 지우고, 다 만들었으면 받은 파일을 지운다.
    fn finish_bundles(&self) {
        for model in catalog::WRITERS {
            let _ = fs::remove_file(writer::unfinished(&self.bundle(model)));
            if self.bundled(model) {
                let _ = fs::remove_file(self.received(model));
            }
        }
    }

    /// 쓸 수 없게 된 가중치를 지운다. 앱을 업데이트해 형식이 바뀌었거나, 모델이 없거나, 쓰다가 앱이 끝난 것이다.
    fn clean_packed(&self) {
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension == PACKED) {
                let writer = catalog::WRITERS.into_iter().find(|&model| self.packed_dir(model) == path);
                match writer.filter(|&model| self.installed(model)) {
                    Some(model) => writer::clean_prefixes(&model.origin(), &path),
                    None => Asr::clean(&path.with_extension(""), &path),
                }
            }
        }
    }

    /// NPU용 encoder의 압축을 풀다가 앱이 끝나 남은 파일을 지운다. 받은 것은 남아 있으므로 다시 풀 수 있다.
    fn clean_unpacked(&self) {
        for npu in catalog::ALL.iter().flat_map(|model| model.npus) {
            let _ = fs::remove_file(unpacking(&self.npu_dir(npu).join(npu.file_name)));
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 모델을 여는 파일. 받은 파일이거나, 언어 모델이면 그것으로 만든 파일이다.
    pub fn path(&self, model: Model) -> PathBuf {
        if self.bundled(model) { self.bundle(model) } else { self.received(model) }
    }

    /// 받은 그대로의 파일.
    pub fn received(&self, model: Model) -> PathBuf {
        self.dir.join(model.file_name)
    }

    /// 언어 모델에 필요한 것이 모두 든 파일. 이것이 있으면 받은 파일은 없어도 된다.
    pub fn bundle(&self, model: Model) -> PathBuf {
        self.received(model).with_added_extension(BUNDLE)
    }

    /// 만든 파일이 있고, 이 앱이 받는 것과 같은 파일로 만든 것인지 여부.
    pub fn bundled(&self, model: Model) -> bool {
        model.writer.is_some() && writer::origin(&self.bundle(model)).is_some_and(|origin| origin == model.origin())
    }

    /// 만들기를 마친 뒤에 받은 파일을 지운다. 만드는 사이에 모델을 지웠으면 만든 것도 지운다.
    pub fn drop_received(&self, model: Model) {
        let unwanted = if self.received(model).exists() { self.received(model) } else { self.bundle(model) };
        let _ = fs::remove_file(unwanted);
    }

    /// 엔진이 다시 놓은 가중치를 두는 폴더. 원본에서 다시 만들 수 있다.
    pub fn packed_dir(&self, model: Model) -> PathBuf {
        self.dir.join(format!("{}.{PACKED}", model.file_name))
    }

    fn part(&self, model: Model) -> PathBuf {
        self.dir.join(format!("{}.part", model.file_name))
    }

    pub fn installed(&self, model: Model) -> bool {
        self.bundled(model) || size(&self.received(model)) == model.size_bytes
    }

    pub fn state(&self, model: Model) -> FileState {
        let (bundled, bundle) = (self.bundled(model), size(&self.bundle(model)));
        FileState {
            installed: self.installed(model),
            own_bytes: size(&self.received(model)) + if bundled { bundle } else { 0 },
            stray_bytes: if bundled { 0 } else { bundle },
            partial_bytes: size(&self.part(model)),
            packed_bytes: self.packed_bytes(model),
            short_bytes: 0,
            suspect: false,
            dropped: false,
            transfer: None,
        }
    }

    fn packed_bytes(&self, model: Model) -> u64 {
        folder_size(&self.packed_dir(model))
    }

    pub fn npu_bytes(&self, npu: &NpuSpec) -> u64 {
        folder_size(&self.npu_dir(npu))
    }

    /// 파일이 남았으면 오류를 돌려준다. 모델을 닫은 뒤에 부른다.
    pub fn delete(&self, model: Model) -> io::Result<()> {
        let removed = [self.received(model), self.bundle(model), self.part(model)].map(|path| remove(&path, PATIENCE));
        self.delete_packed(model);
        removed.into_iter().collect()
    }

    /// 받다 만 파일을 지운다.
    pub fn delete_part(&self, model: Model) {
        let _ = fs::remove_file(self.part(model));
        if !self.bundled(model) {
            let _ = fs::remove_file(self.bundle(model));
        }
        for path in model.npus.iter().flat_map(|npu| self.npu_leftovers(npu)) {
            let _ = fs::remove_file(path);
        }
    }

    /// 다시 놓아 저장한 가중치를 page cache에 올린다. [`preload`]와 같은 까닭이다.
    pub fn preload_packed(&self, model: Model) -> io::Result<()> {
        for entry in fs::read_dir(self.packed_dir(model))? {
            preload(&entry?.path())?;
        }
        Ok(())
    }

    pub fn delete_packed(&self, model: Model) {
        let _ = fs::remove_dir_all(self.packed_dir(model));
    }

    /// NPU용 encoder를 두는 폴더. PC에서 변환한 파일도 여기에 복사한다.
    pub fn npu_dir(&self, npu: &NpuSpec) -> PathBuf {
        self.dir.join(npu.dir_name)
    }

    fn npu_part(&self, npu: &NpuSpec, file: &NpuFile) -> PathBuf {
        let kind = if file.zip.is_some() { "deflate.part" } else { "part" };
        self.npu_dir(npu).join(format!("{}.{kind}", file.name))
    }

    /// 받다 만 파일. 여러 개를 차례로 받는 모델은 먼저 다 받은 것도 아직 쓸 수 없으므로 함께 센다.
    fn npu_leftovers(&self, npu: &NpuSpec) -> Vec<PathBuf> {
        let installed = self.npu_installed(npu);
        // 크기가 다른 것은 앱이 받은 파일이 아니고, 받을 때도 처음부터 받는다.
        let received = |file: &&NpuFile| !installed && size(&self.npu_dir(npu).join(file.name)) == file.size_bytes;
        let done = npu.download.iter().filter(received).map(|file| self.npu_dir(npu).join(file.name));
        done.chain(npu.download.iter().map(|file| self.npu_part(npu, file))).collect()
    }

    /// 쓸 수 있는 NPU용 encoder가 있는지 여부. tools/npu로 만든 것은 앱이 받는 것과 크기가 달라도 쓴다.
    ///
    /// 여러 파일로 나눈 encoder는 모두 있어야 열린다.
    pub fn npu_installed(&self, npu: &NpuSpec) -> bool {
        let size = |name: &str| size(&self.npu_dir(npu).join(name));
        let fits = |file: &NpuFile| {
            let size = size(file.name);
            if file.zip.is_some() { size == file.size_bytes } else { size > 0 }
        };
        size(npu.file_name) > 0 && npu.download.iter().all(fits)
    }

    pub fn npu_state(&self, npu: &NpuSpec) -> FileState {
        FileState {
            installed: self.npu_installed(npu),
            partial_bytes: self.npu_leftovers(npu).iter().map(|path| size(path)).sum(),
            ..FileState::default()
        }
    }

    /// NPU용 파일을 구별하는 값. 앱이 받지 않고 직접 복사해 바꾼 것도 알아낸다.
    pub fn npu_stamp(&self, npu: &NpuSpec) -> String {
        let entries = fs::read_dir(self.npu_dir(npu)).into_iter().flatten().flatten();
        let mut files: Vec<_> = entries
            .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "bin"))
            .filter_map(|entry| {
                let meta = entry.metadata().ok()?;
                let time = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
                Some(format!("{} {} {time}", entry.file_name().to_str()?, meta.len()))
            })
            .collect();
        files.sort_unstable();
        files.join(", ")
    }

    pub fn delete_npu(&self, npu: &NpuSpec) {
        let _ = fs::remove_dir_all(self.npu_dir(npu));
    }

    /// 모델을 내려받는다. 연결이 끊기면 다시 이어지기를 기다리고, 그래도 끊긴 채면 다음 호출에서 이어 받는다.
    /// 끝나면 SHA-256을 확인하고, 다르면 받은 파일을 지운다.
    pub fn download(&self, model: Model, watch: &Watch) -> Result<()> {
        let part = self.part(model);
        fetch_patiently(platform::get, &model.url(), 0, model.size_bytes, &part, watch)?;
        watch.verifying(model.size_bytes);
        accept(&part, &self.received(model), model.sha256, watch)
    }

    /// NPU용 encoder를 내려받고 SHA-256을 확인한다. zip에 든 것은 압축된 범위만 받아 푼다. 중간에 끊기면 다음 호출에서 이어 받는다.
    /// 진행 상황의 크기는 모든 파일을 더한, 서버가 보내는 크기다.
    pub fn download_npu(&self, npu: &NpuSpec, watch: &Watch) -> Result<()> {
        self.receive_npu(platform::get, npu, watch)
    }

    fn receive_npu(&self, get: Get, npu: &NpuSpec, watch: &Watch) -> Result<()> {
        let dir = self.npu_dir(npu);
        fs::create_dir_all(&dir)?;
        let total_bytes = npu.transfer_bytes();
        let mut before = 0;
        for file in npu.download {
            let (path, part, bytes) = (dir.join(file.name), self.npu_part(npu, file), file.transfer_bytes());
            let report = |transfer: Transfer| {
                (watch.report)(Transfer { done_bytes: before + transfer.done_bytes, total_bytes, ..transfer });
            };
            let watch = Watch { report: &report, ..*watch };
            // 앞서 다 받은 파일은 확인을 마치고 이름을 바꾼 것이다.
            if size(&path) != file.size_bytes {
                let start = file.zip.as_ref().map_or(0, |zip| zip.offset);
                fetch_patiently(get, file.url, start, bytes, &part, &watch)?;
                watch.verifying(bytes);
                if file.zip.is_some() {
                    unpack(file, &part, &path, &watch)?;
                } else {
                    accept(&part, &path, file.sha256, &watch)?;
                }
            }
            before += bytes;
        }
        Ok(())
    }
}

/// 다 받은 파일 `part`의 SHA-256을 확인하고 `path`로 바꾼다. 다르면 지운다.
fn accept(part: &Path, path: &Path, expected: &str, watch: &Watch) -> Result<()> {
    if sha256(File::open(part)?, || watch.keep_going())? != expected {
        fs::remove_file(part)?;
        return Err(Failure::new(Reason::Damaged, BAD_CHECKSUM).into());
    }
    Ok(settle(part, path)?)
}

/// 폴더 바로 아래에 있는 파일의 크기를 더한 값.
fn folder_size(dir: &Path) -> u64 {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| size(&entry.path())).sum()
}

/// `path`에 둘 파일을 푸는 동안의 이름.
fn unpacking(path: &Path) -> PathBuf {
    path.with_added_extension("tmp")
}

/// 받은 파일 `part`를 풀어 `path`에 두고 지운다. 내용이 잘못되었으면 다음에 처음부터 받도록 `part`를 지운다.
fn unpack(source: &NpuFile, part: &Path, path: &Path, watch: &Watch) -> Result<()> {
    let unpacked = unpacking(path);
    let run = || -> Result<()> {
        let output = File::create(&unpacked)?;
        let digest = inflate_raw(File::open(part)?, output, source.size_bytes, || watch.keep_going());
        let fault = match digest {
            Ok(digest) if digest == source.sha256 && size(&unpacked) == source.size_bytes => None,
            Ok(_) => Some(BAD_CHECKSUM.to_owned()),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Some(e.to_string()),
            Err(e) => return Err(e.into()),
        };
        if let Some(fault) = fault {
            fs::remove_file(part)?;
            return Err(Failure::new(Reason::Damaged, fault).into());
        }
        settle(&unpacked, path)?;
        fs::remove_file(part)?;
        Ok(())
    };
    run().inspect_err(|_| {
        let _ = fs::remove_file(&unpacked);
    })
}

/// 다 만든 파일 `from`을 `to`로 바꾼다. 앱은 이름과 크기만 보고 받은 파일로 알기 때문에, 바꾼 직후에 전원이 꺼져도 내용이 빠지지
/// 않도록 저장 장치에 먼저 다 쓴다.
fn settle(from: &Path, to: &Path) -> io::Result<()> {
    File::options().write(true).open(from)?.sync_all()?;
    fs::rename(from, to)
}

/// 0.6.1까지의 앱이 내부 저장소에 풀어 둔 VAD 모델을 지운다.
pub fn remove_old_vad(dir: &Path) {
    let _ = fs::remove_file(dir.join("silero-vad-v6.2-F32.gguf"));
}

/// 파일을 운영체제의 page cache에 올린다. 이미 올라와 있는 부분은 읽지 않는다.
///
/// 가중치는 mmap으로 열려서 처음 쓰이는 순간에 저장소에서 읽힌다. 미리 읽어 두면 첫 발화가 느려지지 않는다.
pub fn preload(path: &Path) -> io::Result<()> {
    const PART: usize = 1 << 20;
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let cached = platform::cached_parts(&file, len as usize, PART);
    read_missing(&mut file, len, PART, &cached)
}

/// `part`씩 나눈 조각 가운데 `cached`가 아닌 것을 읽는다. 마지막 조각은 더 짧을 수 있다.
fn read_missing(file: &mut (impl Read + Seek), len: u64, part: usize, cached: &[bool]) -> io::Result<()> {
    let mut buffer = vec![0; part];
    for (i, _) in cached.iter().enumerate().filter(|(_, cached)| !**cached) {
        let start = (i * part) as u64;
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut buffer[..(len - start).min(part as u64) as usize])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use tempfile::tempdir;
    use verbatim_core::{catalog::ZipEntry, download::Answer};

    use super::*;

    #[test]
    fn packed_weights_are_deleted_with_their_model() {
        let dir = tempdir().unwrap();
        let files = ModelFiles::open(dir.path().to_owned());
        let [deleted, orphan, outdated] = [catalog::ALL[0], catalog::ALL[1], catalog::ALL[2]];
        for model in [deleted, orphan, outdated] {
            fs::write(files.path(model), "model").unwrap();
            fs::create_dir(files.packed_dir(model)).unwrap();
            fs::write(files.packed_dir(model).join("decoder.bin"), "old format").unwrap();
        }
        assert_eq!(files.state(outdated).packed_bytes, "old format".len() as u64);
        files.delete(deleted).unwrap();
        assert!(!files.packed_dir(deleted).exists() && files.packed_dir(orphan).exists());

        // 앱을 다시 시작하면 모델이 없는 것과 형식이 다른 것이 지워지고, 모델은 남는다.
        fs::remove_file(files.path(orphan)).unwrap();
        let files = ModelFiles::open(dir.path().to_owned());
        assert!(!files.packed_dir(orphan).exists() && !files.packed_dir(outdated).exists());
        assert!(files.path(outdated).exists());
    }

    #[test]
    fn a_file_left_while_unpacking_is_deleted_at_the_next_start() {
        let dir = tempdir().unwrap();
        let files = ModelFiles::open(dir.path().to_owned());
        let npu = catalog::ALL.iter().flat_map(|model| model.npus).find(|npu| npu.unpacked_bytes() > 0).unwrap();
        let (folder, part) = (files.npu_dir(npu), files.npu_part(npu, &npu.download[0]));
        fs::create_dir(&folder).unwrap();
        fs::write(&part, "received").unwrap();
        fs::write(folder.join(npu.file_name), "encoder").unwrap();
        fs::write(unpacking(&folder.join(npu.file_name)), "half").unwrap();
        assert_eq!(files.npu_bytes(npu), "receivedencoderhalf".len() as u64);
        let files = ModelFiles::open(dir.path().to_owned());
        assert_eq!(files.npu_bytes(npu), "receivedencoder".len() as u64);
        assert!(part.exists() && folder.join(npu.file_name).exists());
    }

    #[test]
    fn a_language_model_is_opened_from_its_bundle() {
        let dir = tempdir().unwrap();
        let model = catalog::DEFAULT_WRITER;
        let files = ModelFiles::open(dir.path().to_owned());
        let bundle = |origin: [u8; 32]| {
            let start = [&b"VERBMODL"[..], &[0; 16], &64u64.to_le_bytes(), &origin].concat();
            fs::write(files.bundle(model), start).unwrap();
        };
        // 0.8.0이 만든 가중치는 아직 바꾸지 않은 모델에서도 지워진다.
        fs::write(files.received(model), "gguf").unwrap();
        fs::create_dir(files.packed_dir(model)).unwrap();
        fs::write(files.packed_dir(model).join("decoder.bin"), "0.8.0").unwrap();
        let files = ModelFiles::open(dir.path().to_owned());
        assert!(files.received(model).exists() && !files.packed_dir(model).exists());
        fs::remove_file(files.received(model)).unwrap();

        // 다른 파일로 만든 것은 쓰지 않는다.
        bundle([0; 32]);
        assert!(!files.installed(model) && files.path(model) == files.received(model));
        // 지우지는 않고, 받다 만 파일과 함께 지울 수 있게 한다.
        let files = ModelFiles::open(dir.path().to_owned());
        assert_eq!((files.state(model).own_bytes, files.state(model).stray_bytes), (0, 64));
        files.delete_part(model);
        assert!(!files.bundle(model).exists());
        bundle(model.origin());
        assert!(files.installed(model) && files.path(model) == files.bundle(model));
        assert_eq!((files.state(model).own_bytes, files.state(model).stray_bytes), (64, 0));
        files.delete_part(model);
        assert!(files.installed(model));

        // 다 만든 뒤에 앱이 끝나 두 파일이 남았거나, 만들다가 끝나 조각이 남은 때.
        fs::write(files.received(model), "gguf").unwrap();
        fs::write(writer::unfinished(&files.bundle(model)), "half").unwrap();
        fs::create_dir(files.packed_dir(model)).unwrap();
        fs::write(files.packed_dir(model).join("decoder.bin"), "old format").unwrap();
        let files = ModelFiles::open(dir.path().to_owned());
        assert!(files.bundled(model) && fs::read_dir(dir.path()).unwrap().count() == 1);

        // 만드는 사이에 모델을 지웠으면 만든 것도 지운다.
        files.drop_received(model);
        assert!(!files.installed(model));
    }

    #[test]
    fn a_broken_archive_is_deleted_so_that_it_is_received_again() {
        // 압축하지 않은 deflate 블록 하나.
        let content = b"encoder";
        let mut whole = vec![1, 7, 0, 248, 255];
        whole.extend(content);
        let sha256: &'static str = String::leak(sha256(&content[..], || Ok(())).unwrap());
        let source = |sha256| NpuFile {
            name: "encoder.bin",
            url: "",
            size_bytes: content.len() as u64,
            sha256,
            zip: Some(ZipEntry { offset: 0, compressed_bytes: whole.len() as u64 }),
        };
        let dir = tempdir().unwrap();
        let (part, path) = (dir.path().join("encoder.bin.part"), dir.path().join("encoder.bin"));
        let run = |bytes: &[u8], sha256, cancel| {
            fs::write(&part, bytes).unwrap();
            let watch = Watch { cancel: &AtomicBool::new(cancel), report: &|_| {}, metered: None };
            let result = unpack(&source(sha256), &part, &path, &watch);
            // 풀다 만 파일은 언제나 남기지 않는다.
            assert_eq!(
                fs::read_dir(dir.path()).unwrap().count(),
                usize::from(part.exists()) + usize::from(path.exists())
            );
            result.map_err(|e| Reason::of(&*e))
        };
        // 블록의 길이가 맞지 않음, 도중에 끝남, 내용이 다름.
        for (bytes, sha256) in [(&[1, 7, 0, 0, 0][..], sha256), (&whole[..8], sha256), (&whole[..], "other")] {
            assert_eq!(run(bytes, sha256, false), Err(Reason::Damaged));
            assert!(!part.exists() && !path.exists());
        }
        // 취소했으면 받은 것을 남긴다.
        assert_eq!(run(&whole, sha256, true), Err(Reason::Other));
        assert!(part.exists() && !path.exists());
        assert_eq!(run(&whole, sha256, false), Ok(()));
        assert!(!part.exists());
        assert_eq!(fs::read(&path).unwrap(), content);
    }

    #[test]
    fn npu_files_are_received_in_turn_and_count_only_when_all_are_there() {
        const HEAD: &[u8] = b"head";
        const BODY: &[u8] = b"the encoder";
        static FAILS: AtomicBool = AtomicBool::new(true);
        let digest = |bytes: &'static [u8]| -> &'static str { String::leak(sha256(bytes, || Ok(())).unwrap()) };
        let file = |name, bytes: &'static [u8]| NpuFile {
            name,
            url: name,
            size_bytes: bytes.len() as u64,
            sha256: digest(bytes),
            zip: None,
        };
        let download = Vec::leak(vec![file("boundary.bin", HEAD), file("encoder_0.bin", BODY)]);
        let npu = NpuSpec {
            hexagon: catalog::HEXAGON_V79,
            dir_name: "npu",
            file_name: "encoder_0.bin",
            download,
            max_threads: None,
        };
        let get: Get = |request| {
            let (bytes, fails) = match request.url {
                "boundary.bin" => (HEAD, false),
                _ => (BODY, FAILS.load(std::sync::atomic::Ordering::Relaxed)),
            };
            let from = request.range.map(|range| range["bytes=".len()..].split_once('-').unwrap().0.parse().unwrap());
            let status = if fails { 500 } else { from.map_or(200, |_| 206) };
            Ok(Answer { status, whole: Some(bytes.len() as u64), body: Box::new(&bytes[from.unwrap_or(0)..]) })
        };
        let dir = tempdir().unwrap();
        let files = ModelFiles::open(dir.path().to_owned());
        let last = std::cell::Cell::new((0, 0));
        let report = |transfer: Transfer| last.set((transfer.done_bytes, transfer.total_bytes));
        let watch = Watch { cancel: &AtomicBool::new(false), report: &report, metered: None };

        // 첫 파일만 받고 끊기면 아직 쓸 수 없고, 받은 만큼은 남는다.
        assert!(files.receive_npu(get, &npu, &watch).is_err());
        assert_eq!((files.npu_installed(&npu), files.npu_state(&npu).partial_bytes), (false, 4));
        FAILS.store(false, std::sync::atomic::Ordering::Relaxed);
        // 이어 받은 내용이 다르면 지우고, 다음에 그 파일만 처음부터 받는다.
        let part = files.npu_part(&npu, &npu.download[1]);
        fs::write(&part, "XXX").unwrap();
        let error = files.receive_npu(get, &npu, &watch).unwrap_err();
        assert_eq!((Reason::of(&*error), part.exists(), files.npu_installed(&npu)), (Reason::Damaged, false, false));
        assert_eq!(files.npu_state(&npu).partial_bytes, 4);
        fs::write(&part, "the").unwrap();
        assert_eq!(files.npu_state(&npu).partial_bytes, 7);
        files.receive_npu(get, &npu, &watch).unwrap();
        assert_eq!((files.npu_installed(&npu), files.npu_state(&npu).partial_bytes), (true, 0));
        assert_eq!(last.get(), (15, 15));
        assert_eq!(fs::read(files.npu_dir(&npu).join("encoder_0.bin")).unwrap(), BODY);

        // 나눈 파일 가운데 하나가 없으면 쓰지 않고, 그것만 다시 받는다.
        fs::remove_file(files.npu_dir(&npu).join("boundary.bin")).unwrap();
        assert_eq!((files.npu_installed(&npu), files.npu_state(&npu).partial_bytes), (false, 11));
        files.receive_npu(get, &npu, &watch).unwrap();
        assert!(files.npu_installed(&npu));

        // PC에서 변환해 넣은 것은 크기가 달라도 쓴다.
        fs::write(files.npu_dir(&npu).join("encoder_0.bin"), "older").unwrap();
        assert!(files.npu_installed(&npu) && files.npu_state(&npu).partial_bytes == 0);
    }

    #[test]
    fn a_file_of_another_version_is_not_counted_as_received() {
        let dir = tempdir().unwrap();
        let files = ModelFiles::open(dir.path().to_owned());
        let model =
            catalog::ALL.into_iter().find(|model| model.npus.iter().any(|npu| npu.unpacked_bytes() > 0)).unwrap();
        let npu = &model.npus[0];
        let other = files.npu_dir(npu).join(npu.file_name);
        fs::create_dir(files.npu_dir(npu)).unwrap();
        fs::write(&other, "another version").unwrap();
        fs::write(files.npu_part(npu, &npu.download[0]), "part").unwrap();
        assert_eq!((files.npu_installed(npu), files.npu_state(npu).partial_bytes), (false, 4));
        files.delete_part(model);
        assert!(other.exists() && files.npu_state(npu).partial_bytes == 0);
    }

    #[test]
    fn a_file_of_any_length_can_be_preloaded() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("model");
        for len in [0, 10, 1 << 20, (1 << 20) + 1] {
            fs::write(&path, vec![1; len]).unwrap();
            preload(&path).unwrap();
        }
    }

    #[test]
    fn every_byte_that_is_not_in_memory_is_read_once() {
        /// 읽은 바이트를 센다.
        struct Counted(io::Cursor<Vec<u8>>, Vec<u32>);

        impl Read for Counted {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                let start = self.0.position() as usize;
                let read = self.0.read(out)?;
                self.1[start..start + read].iter_mut().for_each(|times| *times += 1);
                Ok(read)
            }
        }

        impl Seek for Counted {
            fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
                self.0.seek(to)
            }
        }

        const PART: usize = 4;
        for len in 0..=3 * PART {
            let parts = len.div_ceil(PART);
            for mask in 0..1 << parts {
                let cached: Vec<bool> = (0..parts).map(|part| mask >> part & 1 == 1).collect();
                let mut file = Counted(io::Cursor::new(vec![0; len]), vec![0; len]);
                read_missing(&mut file, len as u64, PART, &cached).unwrap();
                let expected: Vec<u32> = (0..len).map(|at| u32::from(!cached[at / PART])).collect();
                assert_eq!(file.1, expected, "{len} {cached:?}");
            }
        }
    }

    /// Windows는 열려 있는 파일을 지우지 못한다. 놓을 때까지 기다리고, 끝내 놓지 않으면 알려야 한다.
    #[test]
    fn a_file_in_use_is_removed_after_it_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model");
        remove(&path, 0).unwrap();
        fs::write(&path, b"weights").unwrap();
        // 지우는 것까지 막고 연다.
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            let file = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
            assert!(remove(&path, 0).is_err());
            file
        };
        #[cfg(not(windows))]
        let file = File::open(&path).unwrap();
        let closing = thread::spawn(move || {
            thread::sleep(REMOVE_AGAIN);
            drop(file);
        });
        remove(&path, 15).unwrap();
        closing.join().unwrap();
        assert!(!path.exists());
    }
}
