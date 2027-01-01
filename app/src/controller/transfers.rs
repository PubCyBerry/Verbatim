//! 모델 파일을 받고 지운다.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use verbatim_core::{
    catalog::{self, Model, NpuSpec},
    download::{Reason, Watch},
    fmt,
    ipc::{Event, Fetch, Notify},
    say::{self, common, terms},
    settings::Change,
    state::{Engine, FileState, State, Transfer, WordSource},
};
use verbatim_engine::error;

use super::{Controller, Job, spawn};
use crate::platform;

/// 파일을 받은 뒤에도 남아 있어야 하는 공간.
pub(super) const FREE_SPACE_MARGIN: u64 = 64 << 20;

/// 앱을 열어 첫 화면을 그린 뒤 이어 받기를 시작할 때까지의 시간.
const AFTER_OPENING: Duration = Duration::from_secs(2);

/// 이보다 크면 받는 동안 앱을 떠나기 쉬우므로, 다 받은 것을 알릴 수 있게 받기 시작할 때 알림 권한을 묻는다.
const LONG_BYTES: u64 = 1_000_000_000;

/// 받는 파일. NPU용 encoder는 양자화 수준만 다른 모델이 함께 쓴다.
#[derive(Clone, Copy)]
enum Item {
    Model(Model),
    Npu(&'static NpuSpec),
}

/// 받고 있는 파일을 멈추는 데 필요한 것.
#[derive(Default)]
pub(super) struct Moving {
    cancel: Arc<AtomicBool>,
    /// 전사 모델을 받을 때 함께 시작했는지 여부.
    joined: bool,
}

impl Moving {
    fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// `bytes`를 받으려면 더 비워야 하는 크기. 모자라지 않으면 `None`. 화면에는 반올림해 적으므로, 적힌 만큼 비우면 받을 수 있게
/// 올린다.
fn shortage(bytes: u64, free: u64) -> Option<u64> {
    let short = (bytes + FREE_SPACE_MARGIN).checked_sub(free).filter(|&short| short > 0)?;
    let unit = if short > 990_000_000 { 10_000_000 } else { 1_000_000 };
    Some(short.next_multiple_of(unit))
}

impl Item {
    /// [`Self::key`]로 찾는다. 앱을 업데이트해 없어진 파일이면 `None`.
    fn find(key: &str) -> Option<Self> {
        let npus = || catalog::every().flat_map(|model| model.npus).find(|npu| npu.dir_name == key);
        Model::by_id(key).map(Self::Model).or_else(|| npus().map(Self::Npu))
    }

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
                for entry in state.models.iter_mut().filter(|m| m.model.npus.contains(npu)) {
                    entry.npu.get_or_insert_default().file.transfer = transfer;
                }
            }
        }
    }
}

impl Controller {
    /// 모델마다 기기에 있는 파일과 NPU 확인 결과를 다시 읽는다. 받는 작업의 진행 상황은 그대로 둔다.
    pub(super) fn refresh_models(&self, state: &mut State) {
        let free = platform::free_bytes(self.files.dir()).saturating_sub(state.incoming_bytes());
        let converting = self.writer.converting.load(Ordering::Relaxed);
        let (hexagon, dropped) = (state.hexagon, self.prefs.dropped());
        for entry in &mut state.models {
            let transfer = entry.file.transfer;
            entry.file = FileState { transfer, ..self.files.state(entry.model) };
            entry.file.dropped = dropped.contains(entry.model.id);
            entry.file.suspect = self.prefs.writer_check(entry.model).is_some_and(|check| check.suspect);
            // 바꾸는 중이면 만들고 있는 파일이 이미 공간을 쓰고 있다.
            let waiting = !converting && self.files.received(entry.model).exists();
            if let Some(writer) = entry.model.writer.filter(|_| waiting) {
                entry.file.short_bytes = shortage(writer.bundle_bytes, free).unwrap_or(0);
            }
            if let (Some(npu), Some(state)) = (entry.model.npu(hexagon), &mut entry.npu) {
                let transfer = state.file.transfer;
                state.file = FileState { transfer, ..self.files.npu_state(npu) };
                state.stored_bytes = self.files.npu_bytes(npu);
                state.check = self.prefs.check(entry.model);
            }
        }
    }

    /// 모델을 받는다. 화자 구분은 처음부터 켜져 있으므로 전사 모델이면 거기에 필요한 모델도 이어서 받는다. 받아쓰기를 먼저 시작할 수 있게
    /// 전사 모델을 다 받은 뒤에 받는다. 모두 받을 공간이 없으면 하나도 받지 않는다. 이미 받았거나 받고 있는 것은 그대로 둔다.
    /// `free_only`는 [`Self::connection`]의 `answer`다.
    pub(super) fn download(&'static self, model: Model, free_only: Option<bool>) {
        if self.is_moving(model.id) {
            return;
        }
        let joined = Model::transcriber_by_id(model.id).is_some() && self.view.read(State::suggests_diarizer);
        let models = [Some(model), joined.then_some(catalog::DIARIZER)].into_iter().flatten();
        let wanted = models.filter(|&model| !self.is_moving(model.id) && !self.files.installed(model));
        let wanted: Vec<_> = wanted.map(|model| (model, self.files.state(model).partial_bytes)).collect();
        // 언어 모델은 다 받은 뒤에 작은 파일로 바꾸므로, 두 파일이 함께 있는 동안의 공간이 필요하다.
        let needed = |(model, done): &(Model, u64)| {
            model.size_bytes.saturating_sub(*done) + model.writer.map_or(0, |writer| writer.bundle_bytes)
        };
        if wanted.is_empty() || !self.has_space(wanted.iter().map(needed).sum()) {
            return;
        }
        let bytes = wanted.iter().map(|(model, done)| model.size_bytes.saturating_sub(*done)).sum();
        let Some(free_only) = self.connection(Fetch { model, npu: false, bytes }, free_only) else { return };
        self.drop_model(model, false);
        if bytes >= LONG_BYTES {
            self.ask_to_notify(Notify::Received);
        }
        // 뒤에 받을 것은 적어 두기만 한다. 앞의 것을 다 받으면 [`Self::start_waiting`]가 받는다.
        let (now, later) = wanted.split_first().expect("something is wanted");
        for (model, _) in later {
            let _transfers = self.transfers.lock().unwrap();
            self.prefs.change_downloads(|wanted| {
                wanted.insert(model.id.to_owned(), free_only);
            });
        }
        let &(first, done) = now;
        self.transfer(Item::Model(first), done, first.size_bytes, first != model, free_only);
    }

    /// 데이터 요금이 들지 않는 연결로만 받을지 여부. 사용자가 이미 답했으면 `answer`를 따른다. 묻지 않았고 지금 요금이 드는 연결이면
    /// 화면에서 묻게 하고 `None`을 돌려준다.
    fn connection(&self, fetch: Fetch, answer: Option<bool>) -> Option<bool> {
        if answer.is_none() && platform::is_metered() {
            self.view.answer(Event::CostsData(fetch));
            return None;
        }
        Some(answer.unwrap_or(true))
    }

    /// 받기로 했지만 받고 있지 않은 파일을 받는다. 앱이 끝났거나 연결이 오래 끊겨 받다 만 것과, 전사 모델 뒤로 미룬 화자 구분 모델이다.
    /// 사용자가 취소한 것은 받지 않는다. 파일을 읽으므로 기다리지 않는다.
    pub fn resume_downloads(&'static self) {
        spawn("verbatim-resume", move || {
            // 앱을 여는 동안에는 화면을 그리고 모델을 여는 일이 먼저다.
            platform::wait_until_drawn();
            thread::sleep(AFTER_OPENING);
            // 그사이에 앱을 떠났으면 받는 일을 이어 갈 서비스를 시작할 수 없다. 다음에 열 때 받는다.
            if self.view.visible() {
                self.start_waiting();
            }
        });
    }

    /// [`Self::resume_downloads`]가 받을 파일을 받기 시작한다.
    fn start_waiting(&'static self) {
        let wanted = self.prefs.downloads();
        let transcribes = |key: &String| Model::transcriber_by_id(key).is_some_and(|m| !self.files.installed(m));
        let waits = wanted.keys().any(transcribes);
        for (key, free_only) in wanted {
            let Some(item) = Item::find(&key) else {
                self.forget_download(&key);
                continue;
            };
            let joined = key == catalog::DIARIZER.id;
            if self.is_moving(&key) || joined && waits {
                continue;
            }
            let (state, total, more) = match item {
                Item::Model(model) => {
                    let more = model.writer.map_or(0, |writer| writer.bundle_bytes);
                    (self.files.state(model), model.size_bytes, more)
                }
                Item::Npu(npu) => (self.files.npu_state(npu), npu.transfer_bytes(), npu.unpacked_bytes()),
            };
            if state.installed {
                self.forget_download(&key);
                continue;
            }
            let done = state.partial_bytes;
            // 공간이 모자라면 두었다가 다음에 다시 본다. 누른 것이 아니므로 알리지 않는다.
            if shortage(total.saturating_sub(done) + more, self.spare_space()).is_none() {
                self.transfer(item, done, total, joined, free_only);
            }
        }
    }

    /// 받지 못한 `failed`가 전사 모델이면 그 뒤로 미룬 화자 구분 모델도 받지 않는다. 화자 구분 모델이나 다른 파일을 받지 못했으면 남겨
    /// 두었다가 이어 받는다. `moving`은 화자 구분 모델을 이미 받고 있는지 여부다.
    fn forget_follower(&self, failed: &str, moving: bool) {
        if Model::transcriber_by_id(failed).is_none() {
            return;
        }
        self.prefs.change_downloads(|wanted| {
            if !moving && !wanted.keys().any(|key| Model::transcriber_by_id(key).is_some()) {
                wanted.remove(catalog::DIARIZER.id);
            }
        });
    }

    fn forget_download(&self, key: &str) {
        let _transfers = self.transfers.lock().unwrap();
        self.prefs.forget_download(key);
    }

    pub(super) fn download_npu(&'static self, model: Model, free_only: Option<bool>) {
        let Some(npu) = self.npu_of(model) else { return };
        if !npu.can_download() || self.is_moving(npu.dir_name) {
            return;
        }
        let done = self.files.npu_state(npu).partial_bytes;
        let total = npu.transfer_bytes();
        // 압축된 파일은 다 받은 뒤에 풀기 때문에 두 파일이 함께 있는 동안의 공간이 필요하다.
        let bytes = total.saturating_sub(done);
        if !self.has_space(bytes + npu.unpacked_bytes()) {
            return;
        }
        let Some(free_only) = self.connection(Fetch { model, npu: true, bytes }, free_only) else { return };
        if bytes >= LONG_BYTES {
            self.ask_to_notify(Notify::Received);
        }
        self.transfer(Item::Npu(npu), done, total, false, free_only);
    }

    /// 모델을 받는 것을 멈춘다. 함께 시작한 화자 구분 모델도 멈추고, 받고 있는 다른 전사 모델이 있으면 그대로 둔다.
    pub(super) fn cancel_download(&self, model: Model) {
        let transfers = self.transfers.lock().unwrap();
        let Some(moving) = transfers.get(model.id) else { return };
        moving.stop();
        self.prefs.forget_download(model.id);
        let transcribes = |key: &str| Model::transcriber_by_id(key).is_some();
        if !transcribes(model.id) || transfers.iter().any(|(key, moving)| transcribes(key) && !moving.stopped()) {
            return;
        }
        match transfers.get(catalog::DIARIZER.id) {
            // 화자 구분 모델만 따로 받기 시작했다.
            Some(diarizer) if !diarizer.joined => {}
            diarizer => {
                diarizer.into_iter().for_each(Moving::stop);
                self.prefs.forget_download(catalog::DIARIZER.id);
            }
        }
    }

    pub(super) fn cancel_npu_download(&self, model: Model) {
        let transfers = self.transfers.lock().unwrap();
        let found = model.npus.iter().find_map(|npu| Some((npu.dir_name, transfers.get(npu.dir_name)?)));
        if let Some((key, moving)) = found {
            moving.stop();
            self.prefs.forget_download(key);
        }
    }

    /// 사용자가 시켜 받고 있는 파일을 모두 멈춘다. 받은 부분은 남겨 두고, 다시 누르면 이어 받는다.
    pub fn cancel_transfers(&self) {
        let transfers = self.transfers.lock().unwrap();
        transfers.values().for_each(Moving::stop);
        self.prefs.change_downloads(BTreeMap::clear);
    }

    /// 시스템이 더 받지 못하게 해서 모두 멈춘다. 앱을 다시 열면 저절로 이어 받는다.
    pub fn pause_transfers(&self) {
        self.transfers.lock().unwrap().values().for_each(Moving::stop);
    }

    fn is_moving(&self, key: &str) -> bool {
        self.transfers.lock().unwrap().contains_key(key)
    }

    /// 받고 있는 파일들과 함께 `bytes`를 더 받을 공간이 있는지 여부. 없으면 얼마나 비워야 하는지 알린다.
    fn has_space(&self, bytes: u64) -> bool {
        let short = shortage(bytes, self.spare_space());
        if let Some(short) = short {
            self.view.notice(say::app::free_up(&fmt::bytes(short)));
        }
        short.is_none()
    }

    /// 받고 있는 파일을 다 받은 뒤에도 남을 공간.
    pub(super) fn spare_space(&self) -> u64 {
        platform::free_bytes(self.files.dir()).saturating_sub(self.view.read(State::incoming_bytes))
    }

    pub(super) fn delete_part(&self, model: Model) {
        if !self.is_moving(model.id) && !model.npus.iter().any(|npu| self.is_moving(npu.dir_name)) {
            self.files.delete_part(model);
            self.forget_download(model.id);
            model.npus.iter().for_each(|npu| self.forget_download(npu.dir_name));
            self.view.update(|s| self.refresh_models(s));
        }
    }

    /// 파일을 받으면서 진행 상황을 화면에 알린다. 이미 받고 있는 파일이면 아무것도 하지 않는다. `joined`는 [`Moving::joined`]다.
    fn transfer(&'static self, item: Item, done_bytes: u64, total_bytes: u64, joined: bool, free_only: bool) {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut transfers = self.transfers.lock().unwrap();
            if transfers.contains_key(item.key()) {
                return;
            }
            transfers.insert(item.key(), Moving { cancel: cancel.clone(), joined });
            self.prefs.change_downloads(|wanted| {
                wanted.insert(item.key().to_owned(), free_only);
            });
        }
        let started = Transfer { done_bytes, total_bytes, ..Transfer::default() };
        self.view.update(|s| item.show(s, Some(started)));
        spawn("verbatim-download", move || {
            let report = |transfer| self.view.update(|s| item.show(s, Some(transfer)));
            let metered: Option<&dyn Fn() -> bool> = if free_only { Some(&platform::is_metered) } else { None };
            let watch = Watch { cancel: &cancel, report: &report, metered };
            let result = match item {
                Item::Model(model) => self.files.download(model, &watch),
                Item::Npu(npu) => self.files.download_npu(npu, &watch),
            };
            {
                let mut transfers = self.transfers.lock().unwrap();
                transfers.remove(item.key());
                // 멈추라고 한 것은 멈출 때 이미 정했다.
                let goes_on =
                    |e: &(dyn std::error::Error + 'static)| cancel.load(Ordering::Relaxed) || Reason::of(e).passes();
                if result.as_ref().map_or_else(|e| !goes_on(&**e), |()| true) {
                    self.prefs.forget_download(item.key());
                }
                if result.is_err() {
                    self.forget_follower(item.key(), transfers.contains_key(catalog::DIARIZER.id));
                }
            }
            if let Item::Npu(npu) = item {
                self.forget_checks(npu);
            }
            // 다음 것을 먼저 시작한다. 받는 것이 하나도 없는 순간이 있으면 서비스가 멈추고, 앱이 가려져 있으면 다시 시작할 수 없다.
            if result.is_ok() {
                self.start_waiting();
            }
            self.view.update(|s| {
                item.show(s, None);
                self.refresh_models(s);
            });
            match result {
                Ok(()) => {
                    self.on_received(item);
                    // 함께 받은 화자 구분 모델은 따로 알리지 않는다.
                    if !joined {
                        self.tell_received(item);
                    }
                }
                Err(_) if cancel.load(Ordering::Relaxed) => {}
                Err(e) => {
                    error!("Verbatim", "transfer of {} failed: {e}", item.key());
                    self.view.notice(Reason::of(&*e).text());
                }
            }
        });
    }

    fn tell_received(&self, item: Item) {
        let text = match item {
            Item::Model(model) => common::received(&model.title()),
            Item::Npu(_) => common::received(terms::npu_encoder()),
        };
        if !self.view.visible() {
            platform::tell_received(&text);
        }
        self.view.notice(text);
    }

    /// 방금 받은 파일을 기다리던 모델을 연다.
    fn on_received(&'static self, item: Item) {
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
                // 지시문을 처음 읽는 데 오래 걸리므로 첫 받아쓰기 전에 읽어 둔다.
                self.prepare_tidier();
            }
            Item::Model(model) => match self.view.read(|s| s.engine.clone()) {
                Engine::Ready(ready) => {
                    self.sync_second();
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
        self.view.read(|s| s.npu.is_some() && s.npu_of(s.settings.model) == Some(npu))
    }

    /// 모델의 파일을 지운다. 남았으면 알린다. 화면에는 받은 모델로 남아 있어 다시 지울 수 있다.
    pub(super) fn delete_file(&self, model: Model) {
        if let Err(e) = self.files.delete(model) {
            error!("Verbatim", "could not delete {}: {e}", model.id);
            self.view.notice(say::app::model_left());
        }
    }

    /// 사용자가 지웠는지를 적어 둔다.
    fn drop_model(&self, model: Model, dropped: bool) {
        self.prefs.note_dropped(model, dropped);
        self.view.update(|s| s.model_mut(model).file.dropped = dropped);
    }

    /// 열려 있는 파일은 닫은 뒤에 지운다.
    pub(super) fn delete(&'static self, model: Model) {
        self.drop_model(model, true);
        if model.writer.is_some() {
            return self.delete_writer(model);
        }
        if model.is_diarizer() {
            self.close_labeler();
            self.delete_file(model);
            return self.view.update(|s| self.refresh_models(s));
        }
        self.finish_second();
        // 이 모델만 쓰던 NPU용 파일은 남겨 두면 지울 곳을 찾기 어렵다.
        let npu = self.view.read(|s| s.npu_left_by(model)).map(|(npu, _)| npu);
        self.delete_and_reopen(self.transcribes_with(model), || {
            self.delete_file(model);
            if let Some(npu) = npu.filter(|npu| !self.is_moving(npu.dir_name)) {
                self.files.delete_npu(npu);
                self.forget_checks(npu);
            }
        });
        self.sync_second();
    }

    /// 다시 놓아 저장한 가중치만 지운다. 열려 있는 전사 모델은 다시 열면서 바로 다시 만들게 되므로 지우지 않는다.
    pub(super) fn delete_packed(&'static self, model: Model) {
        if model.writer.is_some() {
            self.close_writer();
            // 읽어 둔 지시문도 같은 폴더에 있다.
            self.prefs.forget_instruction(model);
        } else if self.transcribes_with(model) || self.view.read(|s| s.second_model()) == Some(model) {
            return self.view.notice(say::app::model_in_use());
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
        let Some(npu) = self.npu_of(model) else { return };
        self.delete_and_reopen(self.uses_npu(npu), || {
            self.files.delete_npu(npu);
            self.forget_checks(npu);
        });
    }

    /// 파일이 바뀌면 그 파일로 확인한 결과도 쓸 수 없다.
    fn forget_checks(&self, npu: &NpuSpec) {
        catalog::ALL
            .into_iter()
            .filter(|model| model.npus.contains(npu))
            .for_each(|model| self.prefs.remove_check(model));
    }

    /// 쓰고 있는 파일이면 하던 받아쓰기와 전사가 끝난 뒤에 지운다.
    fn delete_and_reopen(&'static self, in_use: bool, delete: impl FnOnce()) {
        if in_use {
            self.close_engine(self.wait_to_swap());
        }
        delete();
        self.view.update(|s| self.refresh_models(s));
        if in_use {
            self.open_engine(self.wait_to_swap());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::platform::Dirs;

    fn controller() -> (&'static Controller, TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let dirs = Dirs {
            files: folder("files"),
            external: folder("external"),
            models: folder("models"),
            native_libs: folder("libs"),
        };
        (Controller::start(dirs, "1.0.0"), dir)
    }

    #[test]
    fn canceling_stops_the_diarizer_that_started_together() {
        let (controller, _dir) = controller();
        let ([first, second, ..], diarizer) = (catalog::ALL, catalog::DIARIZER);
        // `moving`을 받는 도중에 `canceled`를 차례로 취소하면 멈추는 것.
        let stopped = |moving: &[Model], joined, canceled: &[Model]| {
            let started =
                |&model: &Model| (model.id, Moving { joined: joined && model == diarizer, ..Moving::default() });
            *controller.transfers.lock().unwrap() = moving.iter().map(started).collect();
            canceled.iter().for_each(|&model| controller.cancel_download(model));
            let transfers = controller.transfers.lock().unwrap();
            moving.iter().map(|model| transfers[model.id].stopped()).collect::<Vec<_>>()
        };
        assert_eq!(stopped(&[first, diarizer], true, &[first]), [true, true]);
        // 화자 구분 모델을 따로 받기 시작했거나, 받고 있는 다른 전사 모델에 필요하면 두고 받는다.
        assert_eq!(stopped(&[first, diarizer], false, &[first]), [true, false]);
        assert_eq!(stopped(&[first, second, diarizer], true, &[first]), [true, false, false]);
        assert_eq!(stopped(&[first, second, diarizer], true, &[first, second]), [true, true, true]);
        // 언어 모델과 화자 구분 모델은 저만 멈춘다.
        let writer = catalog::DEFAULT_WRITER;
        assert_eq!(stopped(&[writer, first, diarizer], true, &[writer]), [true, false, false]);
        assert_eq!(stopped(&[first, diarizer], true, &[diarizer]), [false, true]);
    }

    #[test]
    fn deleting_a_model_deletes_the_npu_file_only_it_used() {
        let (controller, _dir) = controller();
        let models = ["2b-q8_0", "2b-q4_k_m"].map(|id| Model::by_id(id).unwrap());
        for model in models {
            File::create(controller.files.path(model)).unwrap().set_len(model.size_bytes).unwrap();
        }
        let npu = controller.npu_of(models[0]).unwrap();
        let folder = controller.files.npu_dir(npu);
        std::fs::create_dir_all(&folder).unwrap();
        for file in npu.download {
            std::fs::write(folder.join(file.name), "encoder").unwrap();
        }
        controller.view.update(|s| controller.refresh_models(s));
        assert!(controller.files.npu_installed(npu));
        controller.delete(models[0]);
        assert!(controller.files.npu_installed(npu), "the other model uses it");
        controller.delete(models[1]);
        assert!(!folder.exists() && !controller.files.installed(models[1]));
    }

    /// 어느 모델이든 지우면 적어 두고, 직접 받으면 잊는다.
    #[test]
    fn a_deleted_model_is_not_suggested_until_it_is_asked_for() {
        let (controller, _dir) = controller();
        let suggests = || controller.view.read(State::suggests_diarizer);
        let dropped = |model| controller.view.read(|s| s.model(model).file.dropped);
        assert!(suggests());
        for model in [catalog::DIARIZER, catalog::ALL[1], catalog::WRITERS[0]] {
            File::create(controller.files.path(model)).unwrap().set_len(model.size_bytes).unwrap();
            controller.view.update(|s| controller.refresh_models(s));
            assert!(!dropped(model));
            controller.delete(model);
            controller.view.update(|s| controller.refresh_models(s));
            assert!(dropped(model) && !controller.files.installed(model), "{}", model.id);
        }
        assert!(!suggests());
        controller.drop_model(catalog::DIARIZER, false);
        controller.view.update(|s| controller.refresh_models(s));
        assert!(suggests() && dropped(catalog::ALL[1]));
    }

    #[test]
    fn a_model_on_the_device_is_not_received_again() {
        let (controller, _dir) = controller();
        for model in [catalog::ALIGNER, catalog::DIARIZER] {
            let file = File::create(controller.files.path(model)).unwrap();
            // 크기만 맞춘다. 내용은 쓰지 않으므로 저장 공간이 거의 들지 않는다.
            file.set_len(model.size_bytes).unwrap();
        }
        controller.download(catalog::ALIGNER, None);
        assert!(controller.transfers.lock().unwrap().is_empty());
    }

    #[test]
    fn only_a_download_the_user_did_not_stop_is_resumed() {
        let (controller, _dir) = controller();
        let ([first, second, ..], npu) = (catalog::ALL, &catalog::DEFAULT.npus[0]);
        let keys = [first.id, second.id, npu.dir_name];
        let start = || {
            let moving = |key| (key, Moving::default());
            *controller.transfers.lock().unwrap() = keys.into_iter().map(moving).collect();
            controller.prefs.change_downloads(|wanted| *wanted = keys.map(|key| (key.to_owned(), true)).into());
        };
        let left = || controller.prefs.downloads().into_keys().collect::<Vec<_>>();
        start();
        controller.cancel_download(first);
        controller.cancel_npu_download(catalog::DEFAULT);
        assert_eq!(left(), [second.id]);
        start();
        controller.cancel_transfers();
        assert!(left().is_empty());
        // 전사 모델 뒤로 미룬 화자 구분 모델도 함께 취소한다. 받고 있는 다른 전사 모델이 있으면 남긴다.
        let wait = |models: &[Model]| {
            *controller.transfers.lock().unwrap() = models.iter().map(|m| (m.id, Moving::default())).collect();
            let keys = models.iter().chain([&catalog::DIARIZER]).map(|m| (m.id.to_owned(), true));
            controller.prefs.change_downloads(|wanted| *wanted = keys.collect());
        };
        wait(&[first]);
        controller.cancel_download(first);
        assert!(left().is_empty());
        wait(&[first, second]);
        controller.cancel_download(first);
        assert_eq!(left().len(), 2);
        // 전사 모델을 받지 못하면 화자 구분 모델만 남아 혼자 받지 않는다. 이미 받고 있으면 둔다.
        // 화자 구분 모델 자신이나 언어 모델을 받지 못했을 때에도 둔다.
        let (voice, diarizer, writer) = (second.id, catalog::DIARIZER.id, catalog::DEFAULT_WRITER.id);
        for (failed, keys, moving, kept) in [
            (voice, vec![], false, 0),
            (voice, vec![], true, 1),
            (voice, vec![first.id], false, 2),
            (diarizer, vec![], false, 1),
            (writer, vec![], false, 1),
        ] {
            let keys = keys.into_iter().chain([catalog::DIARIZER.id]).map(|key| (key.to_owned(), true));
            controller.prefs.change_downloads(|wanted| *wanted = keys.collect());
            controller.forget_follower(failed, moving);
            assert_eq!(left().len(), kept);
        }
        // 시스템이 멈추게 한 것은 다음에 이어 받는다.
        start();
        controller.pause_transfers();
        assert_eq!(left().len(), keys.len());
        assert!(keys.iter().all(|key| Item::find(key).is_some_and(|item| item.key() == *key)));
        assert!(Item::find("gone").is_none());
    }

    #[test]
    fn freeing_what_the_notice_says_is_enough() {
        let needed = 3_349_516_256;
        assert_eq!(shortage(needed, needed + FREE_SPACE_MARGIN), None);
        assert_eq!(shortage(needed, needed + FREE_SPACE_MARGIN - 1), Some(1_000_000));
        assert_eq!(shortage(needed, 3_300_000_000), Some(117_000_000));
        for free in (0..needed).step_by(33_333_333) {
            let short = shortage(needed, free).unwrap();
            assert_eq!(shortage(needed, free + short), None);
            // 화면에 적은 글이 실제보다 작지 않다.
            let unit = if short >= 1_000_000_000 { 10_000_000 } else { 1_000_000 };
            assert!(short.is_multiple_of(unit), "{short}");
        }
    }
}
