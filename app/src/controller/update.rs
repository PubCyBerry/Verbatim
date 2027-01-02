//! 사용자가 앱 정보에서 시킨 업데이트. 진행과 결과는 [`State::update`](verbatim_core::state::State::update)에 적는다.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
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
    update::{self, Turn},
};

#[derive(Default)]
pub(super) struct Updating {
    /// 마지막으로 찾은 새 버전.
    found: Mutex<Option<Release>>,
    cancel: AtomicBool,
    /// 설치를 허용해 달라고 시스템의 설정을 열었는지 여부. 허용하고 돌아오면 이어서 한다.
    asked: AtomicBool,
}

impl Updating {
    pub(super) fn is_broken(&self) -> bool {
        self.found.is_poisoned()
    }
}

/// 설치를 맡긴 뒤 시스템이 알려 준 것.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfinished {
    /// 사용자가 설치하지 않기로 했다.
    Canceled,
    Failed,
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
        let Some(_turn) = Turn::take() else { return };
        self.show_update(Status::Asking);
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
        let Some(release) = self.updating.found.lock().unwrap().clone() else { return self.check_update() };
        // 허용하지 않은 채 설치를 맡기면, 사용자가 허용하러 간 사이에 시스템이 그 설치를 취소한다.
        if !platform::may_install() {
            self.updating.asked.store(true, Ordering::Relaxed);
            return platform::ask_to_install();
        }
        let Some(turn) = Turn::take() else { return };
        self.updating.cancel.store(false, Ordering::Relaxed);
        self.show_update(Status::Receiving(Transfer { total_bytes: release.bytes, ..Transfer::default() }));
        spawn("verbatim-update", move || {
            let _turn = turn;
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
            if self.would_lose_words() {
                return self.show_update(Status::Failed(Trouble::Busy));
            }
            // 시스템의 답이 먼저 올 수 있으므로 맡기기 전에 적는다.
            self.show_update(Status::Installing);
            if let Err(trouble) = update::install(&path, &release, true) {
                self.show_update(Status::Failed(trouble));
            }
        });
    }

    /// 앱이 다시 보인다. 시스템의 설정에서 허용하고 돌아왔으면 하던 업데이트를 이어서 한다.
    pub(super) fn go_on_updating(&'static self) {
        if self.updating.asked.swap(false, Ordering::Relaxed) && platform::may_install() {
            self.update_app();
        }
    }

    pub(super) fn cancel_update(&self) {
        self.updating.cancel.store(true, Ordering::Relaxed);
    }

    /// 지금 프로세스가 끝나면 말한 것이나 받아쓰던 글을 잃는지 여부.
    fn would_lose_words(&self) -> bool {
        self.busy() || self.is_taken() || self.is_comparing()
    }

    /// 설치를 맡긴 뒤 시스템이 알려 준 것을 화면에 적는다. 설치됐으면 프로세스가 끝나므로 부르지 않는다.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn update_ended(&self, ended: Unfinished) {
        let found = self.updating.found.lock().unwrap().as_ref().map(|found| (found.version, found.bytes));
        self.show_update(match (ended, found) {
            (Unfinished::Canceled, Some((version, bytes))) => Status::Ready { version, bytes },
            (Unfinished::Canceled, None) => Status::Unknown,
            (Unfinished::Failed, _) => Status::Failed(Trouble::Install),
        });
    }
}
