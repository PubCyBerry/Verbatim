//! 기기에 있는 모델 파일.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use verbatim_core::{
    catalog::{Model, NpuSpec},
    download::{Failure, Reason, Result, Watch, fetch, size},
    inflate::{inflate_raw, sha256},
    state::FileState,
};
use verbatim_engine::{error, vad};

use crate::platform;

const BAD_CHECKSUM: &str = "the SHA-256 is wrong";

pub struct ModelFiles {
    /// 모델을 두는 폴더. `/sdcard/Android/data/dev.verbatim.demo/files/models`
    dir: PathBuf,
}

impl ModelFiles {
    pub fn open(dir: PathBuf) -> Self {
        if let Err(e) = fs::create_dir_all(&dir) {
            error!("Verbatim", "could not create {}: {e}", dir.display());
        }
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, model: Model) -> PathBuf {
        self.dir.join(model.file_name)
    }

    fn part(&self, model: Model) -> PathBuf {
        self.dir.join(format!("{}.part", model.file_name))
    }

    pub fn installed(&self, model: Model) -> bool {
        size(&self.path(model)) == model.size_bytes
    }

    pub fn state(&self, model: Model) -> FileState {
        FileState { installed: self.installed(model), partial_bytes: size(&self.part(model)), transfer: None }
    }

    pub fn delete(&self, model: Model) {
        let _ = fs::remove_file(self.path(model));
        let _ = fs::remove_file(self.part(model));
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
        FileState { installed: self.npu_installed(npu), partial_bytes: size(&self.npu_part(npu)), transfer: None }
    }

    pub fn delete_npu(&self, npu: &NpuSpec) {
        let _ = fs::remove_dir_all(self.npu_dir(npu));
    }

    /// 모델을 내려받는다. 중간에 끊기면 다음 호출에서 이어 받는다.
    /// 끝나면 SHA-256을 확인하고, 다르면 받은 파일을 지운다.
    pub fn download(&self, model: Model, watch: &Watch) -> Result<()> {
        let part = self.part(model);
        fetch(platform::get, &model.url(), 0, model.size_bytes, &part, watch)?;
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
        fetch(platform::get, source.url, source.offset, source.compressed_bytes, &part, watch)?;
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

/// VAD 모델을 mmap할 수 있도록 앱 내부 저장소에 풀어 둔다. 이미 있으면 그대로 쓴다.
pub fn install_vad(dir: &Path) -> io::Result<PathBuf> {
    let path = dir.join(vad::MODEL_FILE);
    if size(&path) != vad::MODEL.len() as u64 {
        let new = path.with_extension("tmp");
        fs::write(&new, vad::MODEL)?;
        fs::rename(&new, &path)?;
    }
    Ok(path)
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

    use super::*;

    #[test]
    fn the_vad_model_is_unpacked_once() {
        let dir = tempdir().unwrap();
        let path = install_vad(dir.path()).unwrap();
        assert_eq!(size(&path), vad::MODEL.len() as u64);
        let written = fs::metadata(&path).unwrap().modified().unwrap();
        install_vad(dir.path()).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), written);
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
