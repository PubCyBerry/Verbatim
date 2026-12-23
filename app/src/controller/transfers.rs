//! 모델 파일을 받고 지운다.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use verbatim_core::{
    catalog::{self, Model, NpuSpec},
    download::{Reason, Watch},
    fmt,
    settings::Change,
    state::{Engine, FileState, State, Transfer, WordSource},
};
use verbatim_engine::error;

use super::{Controller, Job, spawn};
use crate::platform::{self, Permission};

/// 파일을 받은 뒤에도 남아 있어야 하는 공간.
const FREE_SPACE_MARGIN: u64 = 64 << 20;

/// 받는 파일. NPU용 encoder는 양자화 수준만 다른 모델이 함께 쓴다.
#[derive(Clone, Copy)]
enum Item {
    Model(Model),
    Npu(&'static NpuSpec),
}

impl Item {
    /// 같은 파일을 두 번 받지 않도록 구분하는 이름.
    fn key(self) -> &'static str {
        match self {
            Self::Model(model) => model.id,
            Self::Npu(npu) => npu.dir_name,
        }
    }

    fn show(self, state: &mut State, transfer: Option<Transfer>) {
        match self {
            Self::Model(model) => state.model_mut(model).file.transfer = transfer,
            Self::Npu(npu) => {
                for entry in state.models.iter_mut().filter(|m| m.model.npu == Some(npu)) {
                    entry.npu.get_or_insert_default().file.transfer = transfer;
                }
            }
        }
    }
}

impl Controller {
    /// 모델마다 기기에 있는 파일과 NPU 확인 결과를 다시 읽는다. 받는 작업의 진행 상황은 그대로 둔다.
    pub(super) fn refresh_models(&self, state: &mut State) {
        for entry in &mut state.models {
            let transfer = entry.file.transfer;
            entry.file = FileState { transfer, ..self.files.state(entry.model) };
            if let (Some(npu), Some(state)) = (entry.model.npu, &mut entry.npu) {
                let transfer = state.file.transfer;
                state.file = FileState { transfer, ..self.files.npu_state(npu) };
                state.check = self.prefs.check(entry.model);
            }
        }
    }

    pub(super) fn download(&'static self, model: Model) {
        let done = self.files.state(model).partial_bytes;
        if self.has_space(model.size_bytes.saturating_sub(done)) {
            self.transfer(Item::Model(model), done, model.size_bytes);
        }
    }

    pub(super) fn download_npu(&'static self, model: Model) {
        let Some(npu) = model.npu else { return };
        let Some(source) = &npu.download else { return };
        let done = self.files.npu_state(npu).partial_bytes;
        // 압축된 파일을 다 받은 뒤에 풀기 때문에 두 파일이 함께 있는 동안의 공간이 필요하다.
        if self.has_space(source.compressed_bytes.saturating_sub(done) + source.size_bytes) {
            self.transfer(Item::Npu(npu), done, source.compressed_bytes);
        }
    }

    pub(super) fn cancel_transfer(&self, key: &str) {
        if let Some(cancel) = self.transfers.lock().unwrap().get(key) {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// 받고 있는 파일을 모두 멈춘다. 받은 부분은 남겨 두고 다음에 이어 받는다.
    pub fn cancel_transfers(&self) {
        self.transfers.lock().unwrap().values().for_each(|cancel| cancel.store(true, Ordering::Relaxed));
    }

    fn has_space(&self, bytes: u64) -> bool {
        let enough = platform::free_bytes(self.files.dir()) >= bytes + FREE_SPACE_MARGIN;
        if !enough {
            self.view.notice(format!("저장 공간이 부족합니다. {}가 더 필요합니다", fmt::bytes(bytes)));
        }
        enough
    }

    /// 파일을 받으면서 진행 상황을 화면에 알린다. 이미 받고 있는 파일이면 아무것도 하지 않는다.
    fn transfer(&'static self, item: Item, done_bytes: u64, total_bytes: u64) {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut transfers = self.transfers.lock().unwrap();
            if transfers.contains_key(item.key()) {
                return;
            }
            transfers.insert(item.key(), cancel.clone());
        }
        if self.wants_notifications() {
            platform::ask_for(vec![Permission::Notifications]);
        }
        // 받기를 누를 때의 연결을 따른다. 요금이 드는 연결에서 눌렀으면 그것을 쓰겠다는 뜻이다.
        let free_only = !platform::is_metered();
        let started = Transfer { done_bytes, total_bytes, ..Transfer::default() };
        self.view.update(|s| item.show(s, Some(started)));
        spawn("verbatim-download", move || {
            let report = |transfer| self.view.update(|s| item.show(s, Some(transfer)));
            let watch = Watch { cancel: &cancel, report: &report, free_only };
            let result = match item {
                Item::Model(model) => self.files.download(model, &watch),
                Item::Npu(npu) => self.files.download_npu(npu, &watch),
            };
            self.transfers.lock().unwrap().remove(item.key());
            if let Item::Npu(npu) = item {
                self.forget_checks(npu);
            }
            self.view.update(|s| {
                item.show(s, None);
                self.refresh_models(s);
            });
            match result {
                Ok(()) => self.on_received(item),
                Err(_) if cancel.load(Ordering::Relaxed) => {}
                Err(e) => {
                    error!("Verbatim", "transfer of {} failed: {e}", item.key());
                    self.view.notice(Reason::of(&*e).text());
                }
            }
        });
    }

    /// 방금 받은 파일을 기다리던 모델을 연다.
    fn on_received(&self, item: Item) {
        match item {
            Item::Npu(npu) => {
                if self.uses_npu(npu) {
                    self.reload();
                }
            }
            Item::Model(model) if model.is_diarizer() => self.send(Job::Labeler { reopen: false }),
            Item::Model(model) if model.writer.is_some() => {
                // 고른 언어 모델이 기기에 없었다면 방금 받은 것을 쓴다.
                if self.view.read(|s| s.writer_model().is_none()) {
                    self.change([Change::Writer(model)]);
                }
            }
            Item::Model(model) => match self.view.read(|s| s.engine.clone()) {
                Engine::Ready(ready) => {
                    if model == catalog::ALIGNER && ready.words == WordSource::AlignerMissing {
                        self.reload();
                    }
                }
                Engine::Loading { .. } => {}
                // 쓸 수 있는 모델이 없던 상태였다면 방금 받은 모델을 바로 연다.
                Engine::NoModel | Engine::Failed(_) if self.view.settings().model == model => self.reload(),
                Engine::NoModel | Engine::Failed(_) => self.change([Change::Model(model)]),
            },
        }
    }

    /// 지금 고른 모델이 이 파일로 NPU를 쓰는지 여부.
    fn uses_npu(&self, npu: &NpuSpec) -> bool {
        self.view.read(|s| s.npu.is_some() && s.settings.model.npu == Some(npu))
    }

    /// 열려 있는 파일은 닫은 뒤에 지운다.
    pub(super) fn delete(&'static self, model: Model) {
        if model.writer.is_some() {
            return self.delete_writer(model);
        }
        if model.is_diarizer() {
            self.close_labeler();
            self.files.delete(model);
            return self.view.update(|s| self.refresh_models(s));
        }
        self.delete_and_reopen(self.transcribes_with(model), || self.files.delete(model));
    }

    /// 다시 놓아 저장한 가중치만 지운다. 열려 있는 전사 모델은 다시 열면서 바로 다시 만들게 되므로 지우지 않는다.
    pub(super) fn delete_packed(&self, model: Model) {
        if model.writer.is_some() {
            self.close_writer();
        } else if self.transcribes_with(model) {
            return self.view.notice("쓰고 있는 모델의 파일은 지울 수 없습니다");
        }
        self.files.delete_packed(model);
        self.view.update(|s| self.refresh_models(s));
    }

    /// 전사나 정렬에 이 모델을 쓰고 있는지 여부.
    fn transcribes_with(&self, model: Model) -> bool {
        let aligning = self.engine.read().unwrap().as_ref().is_some_and(|e| e.aligner.is_some());
        self.view.settings().model == model || (model == catalog::ALIGNER && aligning)
    }

    pub(super) fn delete_npu(&'static self, model: Model) {
        let Some(npu) = model.npu else { return };
        self.delete_and_reopen(self.uses_npu(npu), || {
            self.files.delete_npu(npu);
            self.forget_checks(npu);
        });
    }

    /// 파일이 바뀌면 그 파일로 확인한 결과도 쓸 수 없다.
    fn forget_checks(&self, npu: &NpuSpec) {
        catalog::ALL
            .into_iter()
            .filter(|model| model.npu == Some(npu))
            .for_each(|model| self.prefs.remove_check(model));
    }

    /// 쓰고 있는 파일이면 하던 받아쓰기와 전사가 끝난 뒤에 지운다.
    fn delete_and_reopen(&'static self, in_use: bool, delete: impl FnOnce()) {
        if in_use {
            self.close_engine(self.wait_for_dictation());
        }
        delete();
        self.view.update(|s| self.refresh_models(s));
        if in_use {
            self.open_engine(self.wait_for_dictation());
        }
    }
}
