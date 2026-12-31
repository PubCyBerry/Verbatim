//! PC의 GPU가 모델을 올바르게 실행하는지 확인한 결과.
//!
//! 결과는 모델, GPU, 드라이버의 버전이 모두 같을 때만 믿는다. 드라이버의 버전을 읽지 못하는 GPU는 앱을 켤 때마다 다시 확인한다.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use verbatim_core::catalog::Model;
use verbatim_engine::{error, gpu::Gpu};

use crate::prefs::{read, save};

const FILE: &str = "gpu-checks.json";

/// 받아쓰는 도중에 이만큼 실패한 GPU는 앱을 다시 켤 때까지 쓰지 않는다.
const MOST_LOSSES: u32 = 3;

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    /// 확인한 앱의 버전. 다른 버전의 결과는 버린다. 계산하는 코드가 바뀌었을 수 있다.
    app_version: String,
    /// GPU를 찾던 중 앱이 되풀이해 종료되어 찾지 않는지 여부.
    #[serde(default)]
    blind: bool,
    entries: Vec<Entry>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Entry {
    model: String,
    gpu: String,
    driver: String,
    /// 확인을 통과했는지 여부. 확인하지 않았으면 `None`.
    passed: Option<bool>,
    /// 이 GPU를 쓰던 중 앱이 되풀이해 종료되었는지 여부. 드라이버의 버전을 몰라도 다시 해 보지 않는다.
    #[serde(default)]
    crashed: bool,
    /// 이 GPU를 쓰지 못한다고 사용자에게 알렸는지 여부.
    told: bool,
    /// 앱을 켠 뒤 받아쓰는 도중에 실패한 횟수.
    #[serde(skip)]
    losses: u32,
}

pub struct GpuChecks {
    path: PathBuf,
    kept: Mutex<Kept>,
}

impl GpuChecks {
    pub fn open(dir: &Path, app_version: &str) -> Self {
        let path = dir.join(FILE);
        let kept = path.exists().then(|| read::<Kept>(&path)).flatten();
        let mut kept = kept.filter(|kept| kept.app_version == app_version).unwrap_or_default();
        app_version.clone_into(&mut kept.app_version);
        for entry in kept.entries.iter_mut().filter(|entry| entry.driver.is_empty()) {
            entry.passed = None;
        }
        Self { path, kept: Mutex::new(kept) }
    }

    pub fn passed(&self, model: Model, gpu: &Gpu) -> bool {
        self.entry(model, gpu).passed == Some(true)
    }

    /// 이 GPU로 이 모델을 열지 않아야 하는지 여부.
    pub fn failed(&self, model: Model, gpu: &Gpu) -> bool {
        let entry = self.entry(model, gpu);
        entry.crashed || entry.passed == Some(false) || entry.losses >= MOST_LOSSES
    }

    pub fn is_blind(&self) -> bool {
        self.kept.lock().unwrap().blind
    }

    /// 다음 버전의 앱을 켤 때까지 GPU를 찾지 않는다.
    pub fn go_blind(&self) {
        let mut kept = self.kept.lock().unwrap();
        kept.blind = true;
        self.save(&kept);
    }

    /// 이 드라이버나 다음 버전의 앱으로 바뀔 때까지 쓰지 않는다.
    pub fn note_crash(&self, model: Model, gpu: &Gpu) {
        self.change(model, gpu, |entry| entry.crashed = true);
    }

    /// 확인을 통과한 적이 있는 GPU로 다시 열었다. 나중에 쓰지 못하게 되면 그때 알린다.
    pub fn note_open(&self, model: Model, gpu: &Gpu) {
        if self.entry(model, gpu).told {
            self.change(model, gpu, |entry| entry.told = false);
        }
    }

    pub fn note(&self, model: Model, gpu: &Gpu, passed: bool) {
        self.change(model, gpu, |entry| {
            entry.passed = Some(passed);
            // 다시 쓸 수 있게 되었으므로, 나중에 또 쓰지 못하면 그때 알린다.
            entry.told &= !passed;
        });
    }

    /// 받아쓰는 도중에 실패했다. 다음에 열 때 다시 확인한다.
    pub fn lose(&self, model: Model, gpu: &Gpu) {
        self.change(model, gpu, |entry| {
            entry.passed = None;
            entry.losses += 1;
        });
    }

    /// 아직 알리지 않았으면 알린 것으로 적고 true를 돌려준다.
    pub fn first_notice(&self, model: Model, gpu: &Gpu) -> bool {
        let first = !self.entry(model, gpu).told;
        if first {
            self.change(model, gpu, |entry| entry.told = true);
        }
        first
    }

    pub fn is_broken(&self) -> bool {
        self.kept.is_poisoned()
    }

    fn entry(&self, model: Model, gpu: &Gpu) -> Entry {
        let kept = self.kept.lock().unwrap();
        kept.entries.iter().find(|entry| entry.is(model, gpu)).cloned().unwrap_or_default()
    }

    fn change(&self, model: Model, gpu: &Gpu, change: impl FnOnce(&mut Entry)) {
        let mut kept = self.kept.lock().unwrap();
        // 드라이버를 바꾸면 앞의 드라이버의 결과는 쓸 일이 없다.
        kept.entries.retain(|entry| entry.model != model.id || entry.gpu != gpu.id || entry.driver == gpu.driver);
        let at = kept.entries.iter().position(|entry| entry.is(model, gpu)).unwrap_or_else(|| {
            let (gpu, driver) = (gpu.id.clone(), gpu.driver.clone());
            kept.entries.push(Entry { model: model.id.to_owned(), gpu, driver, ..Entry::default() });
            kept.entries.len() - 1
        });
        change(&mut kept.entries[at]);
        self.save(&kept);
    }

    fn save(&self, kept: &Kept) {
        if let Err(e) = save(&self.path, kept) {
            error!("Verbatim", "could not note the GPU check: {e}");
        }
    }
}

impl Entry {
    fn is(&self, model: Model, gpu: &Gpu) -> bool {
        self.model == model.id && self.gpu == gpu.id && self.driver == gpu.driver
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;
    use verbatim_core::catalog;

    use super::*;

    const MODEL: Model = catalog::DEFAULT;

    fn gpu(driver: &str) -> Gpu {
        let (id, driver) = ("10de-2230".to_owned(), driver.to_owned());
        Gpu { name: "GPU".to_owned(), id, driver, integrated: false, memory: 24 << 30 }
    }

    #[test]
    fn a_result_is_trusted_only_with_the_same_model_gpu_and_driver() {
        let dir = tempdir().unwrap();
        let (old, new) = (gpu("31.0"), gpu("32.0"));
        GpuChecks::open(dir.path(), "1").note(MODEL, &old, false);
        let checks = GpuChecks::open(dir.path(), "1");
        assert!(checks.failed(MODEL, &old) && !checks.passed(MODEL, &old));
        let other = catalog::ALL.into_iter().find(|&model| model != MODEL).unwrap();
        assert!(!checks.failed(MODEL, &new) && !checks.failed(other, &old));
        assert!(!checks.failed(MODEL, &Gpu { id: "8086-a780".to_owned(), ..gpu("31.0") }));
        // 새 드라이버로 통과했다. 앞의 드라이버로 돌아가면 다시 확인한다.
        checks.note(MODEL, &new, true);
        let checks = GpuChecks::open(dir.path(), "1");
        assert!(checks.passed(MODEL, &new) && !checks.failed(MODEL, &old));
        assert!(!GpuChecks::open(dir.path(), "2").passed(MODEL, &new), "another version of the app");
    }

    #[test]
    fn a_gpu_without_a_driver_version_is_checked_at_every_start() {
        let dir = tempdir().unwrap();
        for passed in [true, false] {
            let checks = GpuChecks::open(dir.path(), "1");
            assert!(!checks.passed(MODEL, &gpu("")) && !checks.failed(MODEL, &gpu("")));
            checks.note(MODEL, &gpu(""), passed);
            assert_eq!((checks.passed(MODEL, &gpu("")), checks.failed(MODEL, &gpu(""))), (passed, !passed));
        }
    }

    #[test]
    fn a_gpu_that_ended_the_app_is_avoided_until_the_driver_or_the_app_changes() {
        for driver in ["31.0", ""] {
            let dir = tempdir().unwrap();
            GpuChecks::open(dir.path(), "1").note_crash(MODEL, &gpu(driver));
            let checks = GpuChecks::open(dir.path(), "1");
            assert!(checks.failed(MODEL, &gpu(driver)) && !checks.failed(MODEL, &gpu("32.0")), "{driver}");
            assert!(!GpuChecks::open(dir.path(), "2").failed(MODEL, &gpu(driver)));
        }
        let dir = tempdir().unwrap();
        assert!(!GpuChecks::open(dir.path(), "1").is_blind());
        GpuChecks::open(dir.path(), "1").go_blind();
        assert!(GpuChecks::open(dir.path(), "1").is_blind());
        assert!(!GpuChecks::open(dir.path(), "2").is_blind());
    }

    #[test]
    fn a_gpu_that_opened_again_is_told_about_when_it_fails_later() {
        let dir = tempdir().unwrap();
        let (checks, gpu) = (GpuChecks::open(dir.path(), "1"), gpu("31.0"));
        checks.note(MODEL, &gpu, true);
        assert!(checks.first_notice(MODEL, &gpu) && !checks.first_notice(MODEL, &gpu));
        checks.note_open(MODEL, &gpu);
        assert!(checks.first_notice(MODEL, &gpu));
    }

    #[test]
    fn a_failure_is_told_once_until_the_driver_changes() {
        for driver in ["31.0", ""] {
            let dir = tempdir().unwrap();
            let told = |driver: &str| {
                let checks = GpuChecks::open(dir.path(), "1");
                checks.note(MODEL, &gpu(driver), false);
                checks.first_notice(MODEL, &gpu(driver))
            };
            assert_eq!([told(driver), told(driver), told("32.0"), told("32.0")], [true, false, true, false]);
        }
    }

    #[test]
    fn a_gpu_that_keeps_failing_is_not_used_until_the_app_starts_again() {
        let dir = tempdir().unwrap();
        let (checks, gpu) = (GpuChecks::open(dir.path(), "1"), gpu("31.0"));
        for _ in 0..MOST_LOSSES {
            assert!(!checks.failed(MODEL, &gpu));
            checks.note(MODEL, &gpu, true);
            checks.lose(MODEL, &gpu);
            assert!(!checks.passed(MODEL, &gpu), "it is checked again");
        }
        assert!(checks.failed(MODEL, &gpu));
        assert!(!GpuChecks::open(dir.path(), "1").failed(MODEL, &gpu));
    }
}
