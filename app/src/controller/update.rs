//! 사용자가 앱 정보에서 시킨 업데이트. 진행과 결과는 [`State::update`](verbatim_core::state::State::update)에 적는다.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use verbatim_core::{
    download::{Reason, Watch},
    state::Transfer,
    update::{Release, Status, Trouble},
};
use verbatim_engine::error;

use super::{Controller, spawn};
use crate::{
    VERSION, platform,
    update::{self, Ended, Turn},
};

#[derive(Default)]
pub(super) struct Updating {
    /// 마지막으로 찾은 새 버전.
    found: Mutex<Option<Release>>,
    cancel: AtomicBool,
    /// 시스템이 설치하고 있는 수. 다시 누르면 앞의 것이 끝나기 전에 둘이 될 수 있다.
    installing: AtomicUsize,
    /// 설치를 허용해 달라고 시스템의 설정을 열었는지 여부. 허용하고 돌아오면 이어서 한다.
    asked: AtomicBool,
}

impl Updating {
    pub(super) fn is_broken(&self) -> bool {
        self.found.is_poisoned()
    }
}

/// 시스템이 설치하는 동안 갖고 있는 것. 어떻게 끝나든 없어지면 미룬 일을 다시 찾는다.
///
/// 미루게 한 제어부를 쥐고 있으므로, 설치를 기다리는 사이에 생긴 제어부의 수를 대신 줄이는 일이 없다.
pub struct Held(&'static Controller);

impl Drop for Held {
    fn drop(&mut self) {
        if self.0.updating.installing.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.look_for_work();
        }
    }
}

/// 파일을 받지 못한 까닭에서.
fn trouble(reason: Reason) -> Trouble {
    match reason {
        Reason::Space => Trouble::Space,
        Reason::Changed | Reason::Damaged => Trouble::Refused,
        Reason::Network | Reason::Metered | Reason::Server | Reason::Other => Trouble::Receive,
    }
}

impl Controller {
    fn show_update(&self, status: Status) {
        self.view.update(|s| s.update = status);
    }

    pub(super) fn check_update(&'static self) {
        spawn("verbatim-update", move || self.look_for_update());
    }

    /// 새 버전이 있는지 확인하고, 끝나면 돌아온다.
    pub fn look_for_update(&self) {
        self.show_update(Status::Asking);
        let Some(_turn) = Turn::take_over() else { return self.show_update(Status::Failed(Trouble::Ask)) };
        let status = match update::find(platform::get, VERSION, false) {
            Ok(Some(release)) => {
                let status = Status::Ready { version: release.version, bytes: release.bytes };
                *self.updating.found.lock().unwrap() = Some(release);
                status
            }
            Ok(None) => Status::Latest,
            Err(e) => {
                error!("Verbatim", "update: {e}");
                Status::Failed(Trouble::Ask)
            }
        };
        self.show_update(status);
    }

    /// 찾은 새 버전을 받아 설치한다. 설치를 마치면 시스템이 앱을 끝낸다.
    pub(super) fn update_app(&'static self) {
        let found = self.updating.found.lock().unwrap().clone();
        let prepared = || update::prepared(&self.dirs.files, VERSION).map(|kept| kept.release);
        let Some(release) = found.or_else(prepared) else { return self.check_update() };
        // 허용하지 않은 채 설치를 맡기면, 사용자가 허용하러 간 사이에 시스템이 그 설치를 취소한다.
        if !platform::may_install() {
            self.updating.asked.store(true, Ordering::Relaxed);
            return platform::ask_to_install();
        }
        // 시스템에 옮기는 몇 초 사이에 다시 눌렀으면 하던 것을 그대로 한다.
        if self.view.read(|s| s.update) == Status::Installing && Turn::take().is_none() {
            return;
        }
        self.updating.cancel.store(false, Ordering::Relaxed);
        self.show_update(Status::Receiving(Transfer { total_bytes: release.bytes, ..Transfer::default() }));
        spawn("verbatim-update", move || {
            let Some(turn) = Turn::take_over() else { return self.show_update(Status::Failed(Trouble::Receive)) };
            let report = |transfer| self.show_update(Status::Receiving(transfer));
            let watch = Watch { cancel: &self.updating.cancel, report: &report, metered: None };
            let path = match update::receive(platform::get, &self.dirs.files, &release, &watch) {
                Ok(path) => path,
                Err(_) if self.updating.cancel.load(Ordering::Relaxed) => {
                    return self.show_update(Status::Ready { version: release.version, bytes: release.bytes });
                }
                Err(e) => {
                    error!("Verbatim", "update: {e}");
                    return self.show_update(Status::Failed(trouble(Reason::of(&*e))));
                }
            };
            // 시스템의 답이 먼저 올 수 있으므로 맡기기 전에 적는다.
            self.show_update(Status::Installing);
            match update::install(turn, &path, &release, true, &AtomicBool::new(false)) {
                Ended::InUse => self.show_update(Status::Failed(Trouble::Busy)),
                Ended::Failed(trouble) => self.show_update(Status::Failed(trouble)),
                Ended::Canceled | Ended::Waits => self.show_update(Status::Prepared { version: release.version }),
                Ended::Replaced => {}
            }
        });
    }

    /// 앱이 다시 보인다. 시스템의 설정에서 허용하고 돌아왔으면 하던 업데이트를 이어서 한다.
    pub(super) fn go_on_updating(&'static self) {
        if self.updating.asked.swap(false, Ordering::Relaxed) && platform::may_install() {
            self.update_app();
        } else {
            self.show_prepared();
        }
    }

    /// 받아 두고 설치하지 못한 새 버전이 있으면 앱 정보에서 설치할 수 있게 한다. 하고 있는 일이 있으면 그대로 둔다.
    pub fn show_prepared(&self) {
        let Some(kept) = update::prepared(&self.dirs.files, VERSION).map(|kept| kept.release.version) else { return };
        let replaces = self.view.read(|s| match s.update {
            Status::Unknown | Status::Latest => true,
            // 더 새로운 것을 찾아 두었으면 그것을 설치한다.
            Status::Ready { version, .. } => version <= kept,
            _ => false,
        });
        if replaces {
            self.show_update(Status::Prepared { version: kept });
        }
    }

    pub(super) fn cancel_update(&self) {
        self.updating.cancel.store(true, Ordering::Relaxed);
    }

    /// 지금 프로세스가 끝나면 말한 것이나 하던 일을 잃는지 여부. 화자를 저절로 다시 나누다가 앱이 세 번 끝나면 그 기록은 더 나누지 않는다.
    pub fn would_lose_work(&self) -> bool {
        self.busy() || self.is_taken() || self.is_comparing() || self.view.read(|s| s.redividing.is_some())
    }

    /// 돌려준 것이 없어질 때까지, 저절로 하는 일을 새로 시작하지 않는다.
    pub fn hold_work(&'static self) -> Held {
        self.updating.installing.fetch_add(1, Ordering::SeqCst);
        Held(self)
    }

    /// 시스템이 이 앱을 설치하고 있는지 여부.
    pub(super) fn is_installing(&self) -> bool {
        self.updating.installing.load(Ordering::SeqCst) > 0
    }
}
