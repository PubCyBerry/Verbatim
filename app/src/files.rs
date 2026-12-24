//! 기기에 있는 모델 파일.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use verbatim_core::{
    catalog::{self, Model, NpuSpec, ZipEntry},
    download::{Failure, Reason, Result, Watch, fetch_patiently, size},
    inflate::{inflate_raw, sha256},
    state::FileState,
};
use verbatim_engine::{asr::Asr, error, writer};

use crate::platform;

const BAD_CHECKSUM: &str = "the SHA-256 is wrong";

/// 다시 놓은 가중치를 두는 폴더의 확장자.
const PACKED: &str = "packed";
/// 언어 모델에 필요한 것이 모두 든 파일의 확장자.
const BUNDLE: &str = "bundle";

pub struct ModelFiles {
    /// 모델을 두는 폴더. `/sdcard/Android/data/dev.verbatim.demo/files/models`
    dir: PathBuf,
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
        for npu in catalog::ALL.iter().filter_map(|model| model.npu) {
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
            transfer: None,
        }
    }

    fn packed_bytes(&self, model: Model) -> u64 {
        folder_size(&self.packed_dir(model))
    }

    pub fn npu_bytes(&self, npu: &NpuSpec) -> u64 {
        folder_size(&self.npu_dir(npu))
    }

    pub fn delete(&self, model: Model) {
        let _ = fs::remove_file(self.received(model));
        let _ = fs::remove_file(self.bundle(model));
        let _ = fs::remove_file(self.part(model));
        self.delete_packed(model);
    }

    /// 받다 만 파일을 지운다.
    pub fn delete_part(&self, model: Model) {
        let _ = fs::remove_file(self.part(model));
        if !self.bundled(model) {
            let _ = fs::remove_file(self.bundle(model));
        }
        if let Some(npu) = model.npu {
            let _ = fs::remove_file(self.npu_part(npu));
        }
    }

    pub fn delete_packed(&self, model: Model) {
        let _ = fs::remove_dir_all(self.packed_dir(model));
    }

    /// NPU용 encoder를 두는 폴더. PC에서 변환한 파일도 여기에 복사한다.
    pub fn npu_dir(&self, npu: &NpuSpec) -> PathBuf {
        self.dir.join(npu.dir_name)
    }

    fn npu_part(&self, npu: &NpuSpec) -> PathBuf {
        self.npu_dir(npu).join(format!("{}.deflate.part", npu.file_name))
    }

    pub fn npu_installed(&self, npu: &NpuSpec) -> bool {
        let size = size(&self.npu_dir(npu).join(npu.file_name));
        match &npu.download {
            Some(source) => size == source.size_bytes,
            None => size > 0,
        }
    }

    pub fn npu_state(&self, npu: &NpuSpec) -> FileState {
        FileState {
            installed: self.npu_installed(npu),
            partial_bytes: size(&self.npu_part(npu)),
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
        if sha256(File::open(&part)?, || watch.keep_going())? != model.sha256 {
            fs::remove_file(&part)?;
            return Err(Failure::new(Reason::Damaged, BAD_CHECKSUM).into());
        }
        settle(&part, &self.received(model))?;
        Ok(())
    }

    /// NPU용 encoder를 내려받는다. zip 안의 압축된 범위만 받고, 다 받은 뒤에 압축을 풀면서 SHA-256을 확인한다.
    /// 중간에 끊기면 다음 호출에서 이어 받는다. 진행 상황의 크기는 압축된 크기다.
    pub fn download_npu(&self, npu: &NpuSpec, watch: &Watch) -> Result<()> {
        let source = npu.download.as_ref().ok_or("앱에서 받을 수 없는 파일입니다")?;
        let dir = self.npu_dir(npu);
        fs::create_dir_all(&dir)?;
        let part = self.npu_part(npu);
        fetch_patiently(platform::get, source.url, source.offset, source.compressed_bytes, &part, watch)?;
        watch.verifying(source.compressed_bytes);
        unpack(source, &part, &dir.join(npu.file_name), watch)
    }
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
fn unpack(source: &ZipEntry, part: &Path, path: &Path, watch: &Watch) -> Result<()> {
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
        files.delete(deleted);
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
        let npu = catalog::ALL.iter().filter_map(|model| model.npu).find(|npu| npu.download.is_some()).unwrap();
        let (folder, part) = (files.npu_dir(npu), files.npu_part(npu));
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
        let source = |sha256| ZipEntry {
            url: "",
            offset: 0,
            compressed_bytes: whole.len() as u64,
            size_bytes: content.len() as u64,
            sha256,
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
}
