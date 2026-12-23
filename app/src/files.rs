//! 기기에 있는 모델 파일.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use verbatim_core::{
    catalog::{Model, NpuSpec},
    download::{Failure, Reason, Result, Watch, fetch_patiently, size},
    inflate::{inflate_raw, sha256},
    state::FileState,
};
use verbatim_engine::{asr::Asr, error};

use crate::platform;

const BAD_CHECKSUM: &str = "the SHA-256 is wrong";

/// 다시 놓은 가중치를 두는 폴더의 확장자.
const PACKED: &str = "packed";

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
        files.clean_packed();
        files
    }

    /// 쓸 수 없게 된 가중치를 지운다. 앱을 업데이트해 형식이 바뀌었거나, 모델이 없거나, 쓰다가 앱이 끝난 것이다.
    fn clean_packed(&self) {
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension == PACKED) {
                Asr::clean(&path.with_extension(""), &path);
            }
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, model: Model) -> PathBuf {
        self.dir.join(model.file_name)
    }

    /// 엔진이 다시 놓은 가중치를 두는 폴더. 원본에서 다시 만들 수 있다.
    pub fn packed_dir(&self, model: Model) -> PathBuf {
        self.dir.join(format!("{}.{PACKED}", model.file_name))
    }

    fn part(&self, model: Model) -> PathBuf {
        self.dir.join(format!("{}.part", model.file_name))
    }

    pub fn installed(&self, model: Model) -> bool {
        size(&self.path(model)) == model.size_bytes
    }

    pub fn state(&self, model: Model) -> FileState {
        FileState {
            installed: self.installed(model),
            partial_bytes: size(&self.part(model)),
            packed_bytes: self.packed_bytes(model),
            transfer: None,
        }
    }

    fn packed_bytes(&self, model: Model) -> u64 {
        fs::read_dir(self.packed_dir(model)).into_iter().flatten().flatten().map(|entry| size(&entry.path())).sum()
    }

    pub fn delete(&self, model: Model) {
        let _ = fs::remove_file(self.path(model));
        let _ = fs::remove_file(self.part(model));
        self.delete_packed(model);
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
        fs::rename(&part, self.path(model))?;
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
        let unpacked = dir.join(format!("{}.tmp", npu.file_name));
        let unpack = || -> Result<()> {
            let output = File::create(&unpacked)?;
            let actual = inflate_raw(File::open(&part)?, output, source.size_bytes, || watch.keep_going())?;
            if actual != source.sha256 || size(&unpacked) != source.size_bytes {
                fs::remove_file(&part)?;
                return Err(Failure::new(Reason::Damaged, BAD_CHECKSUM).into());
            }
            fs::rename(&unpacked, dir.join(npu.file_name))?;
            fs::remove_file(&part)?;
            Ok(())
        };
        unpack().inspect_err(|_| {
            let _ = fs::remove_file(&unpacked);
        })
    }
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
    let mut buffer = vec![0; PART];
    for (i, cached) in platform::cached_parts(&file, len as usize, PART).into_iter().enumerate() {
        if !cached {
            let start = (i * PART) as u64;
            file.seek(SeekFrom::Start(start))?;
            file.read_exact(&mut buffer[..(len - start).min(PART as u64) as usize])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;
    use verbatim_core::catalog;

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
    fn a_file_of_any_length_can_be_preloaded() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("model");
        for len in [0, 10, 1 << 20, (1 << 20) + 1] {
            fs::write(&path, vec![1; len]).unwrap();
            preload(&path).unwrap();
        }
    }
}
