//! 모델 하나를 다루는 패널의 내용과, 모델의 목록에서도 쓰는 값.

use verbatim_core::{
    catalog::{DIARIZER_MAX_SPEAKERS, Model, NpuSpec},
    device::Device,
    fmt,
    ipc::Command,
    say::{self, terms},
    settings::Change,
    state::{FileState, NpuState, State},
};

use super::Body;
use crate::{
    data::Data,
    item::{Act, Id, Item, Order},
    page::{Room, Window},
    stage::Time,
    widgets::{Button, CAPTION, Fact, Kind, Living, Row, Stack, flip, link},
};

/// 이 모델을 열 때 쓰는 장치.
pub fn device_of(state: &State, model: Model) -> Device {
    match state.ready().filter(|ready| ready.model == model) {
        // 열려 있는 모델은 도중에 NPU가 실패해 CPU로 바뀌었을 수 있다.
        Some(ready) => ready.device,
        None if state.npu.is_some() && state.model(model).fits_npu() => Device::Npu,
        None => Device::Cpu,
    }
}

/// 지금 쓰는 모델인지 여부.
pub fn in_use(state: &State, model: Model) -> bool {
    let chosen = match model.writer {
        Some(_) => state.settings.writer == model,
        None if model.is_diarizer() => true,
        None => state.settings.model == model,
    };
    chosen && state.model(model).file.installed
}

/// 고를 때 비교하는 값.
pub fn specs(state: &State, model: Model) -> Vec<Fact> {
    let size = Fact::new(say::home::size(), state.storage_text(model));
    if model.writer.is_some() {
        return vec![size];
    }
    if model.is_diarizer() {
        return vec![Fact::new(say::home::told_apart(), say::home::up_to(DIARIZER_MAX_SPEAKERS)), size];
    }
    let device = device_of(state, model);
    let seconds = model.seconds_per_minute.map(|seconds| say::common::decimal_seconds(seconds.on(device).into()));
    let errors = (model.error_rate > 0.0).then(|| format!("{:.2}%", model.error_rate));
    let or_unknown = |value: Option<String>| value.unwrap_or_else(|| say::home::not_measured().to_owned());
    vec![
        Fact::new(say::home::time_on(device.label()), or_unknown(seconds)),
        Fact::new(say::home::error_rate(), or_unknown(errors)),
        size,
    ]
}

/// 파일을 받는 버튼에 적는 글. 받다 만 파일이 있으면 남은 크기를 적는다.
pub fn download_label(file: FileState, bytes: u64) -> String {
    match file.partial_bytes {
        0 => say::home::download_size(&fmt::bytes(bytes)),
        done => say::home::resume_size(&fmt::bytes(bytes.saturating_sub(done))),
    }
}

/// "확정할 때만 이 모델로"의 줄.
const SETTLE: u64 = 3;

fn ask(command: Command) -> Act {
    Act::Do(Order::Ask(command))
}

pub struct Detail {
    model: Model,
    living: Living,
}

impl Detail {
    pub fn new(model: Model) -> Self {
        Self { model, living: Living::default() }
    }

    /// 모델의 encoder를 NPU에서 실행하는 파일의 상태와 조작. NPU를 쓰지 않으면 기기에 있는 파일을 지우는 줄만 있다.
    fn npu_rows(&self, state: &State, npu: &NpuSpec) -> Vec<Row> {
        let model = self.model;
        let delete = |note| {
            Row::new(6, terms::npu_encoder()).detail(note).button(terms::delete(), Act::Show(Window::DeleteNpu(model)))
        };
        let stored = state.npu_file_note(model).map(delete);
        if state.npu.is_none() {
            return stored.into_iter().collect();
        }
        let NpuState { file, check, .. } = state.model(model).npu.clone().unwrap_or_default();
        let failure = check.and_then(|check| check.failure).filter(|_| file.installed);
        let failed = failure.map(|reason| {
            let row = Row::new(1, say::home::npu_failed()).failed(reason);
            row.button(say::home::check_again(), ask(Command::RecheckNpu(model)))
        });
        match stored {
            Some(stored) => failed.into_iter().chain([stored]).collect(),
            None => vec![self.missing_npu(file, npu)],
        }
    }

    /// NPU용 encoder가 없을 때 받게 하는 줄.
    fn missing_npu(&self, file: FileState, npu: &NpuSpec) -> Row {
        let model = self.model;
        let row = Row::new(1, terms::npu_encoder());
        if let Some(transfer) = file.transfer {
            let row = row.below(transfer).button(terms::cancel(), ask(Command::CancelNpuDownload(model)));
            return row.enabled(!transfer.verifying);
        }
        if !npu.can_download() {
            return row.detail(say::models::no_npu_file());
        }
        let row = row.detail(say::home::no_encoder());
        row.button(download_label(file, npu.transfer_bytes()), ask(Command::DownloadNpu(model)))
    }

    fn actions(&mut self, file: FileState, used: bool, stack: &mut Stack, room: &mut Room) {
        let model = self.model;
        if let Some(transfer) = file.transfer {
            stack.items.extend(self.living.progress(2, transfer, (0.0, stack.y), stack.width, room));
            stack.y += Living::progress_height(transfer, stack.width, room);
            stack.space(16.0, room);
            let cancel =
                Button::new(Id::one("cancel"), say::home::cancel_download(), ask(Command::CancelDownload(model)));
            stack.button(cancel.enabled(!transfer.verifying), room);
        } else if file.installed {
            // 화자 구분 모델은 받아 두면 늘 쓴다.
            if !model.is_diarizer() {
                let name = if used { terms::in_use() } else { say::home::use_model() };
                let choose = Button::new(Id::one("choose"), name, Act::Own("choose", 0)).kind(Kind::Primary);
                stack.button(choose.enabled(!used), room);
                stack.space(8.0, room);
            }
            let delete = Button::new(Id::one("delete"), terms::delete(), Act::Show(Window::DeleteModel(model)));
            stack.button(delete.kind(Kind::Plain), room);
        } else {
            let name = download_label(file, model.size_bytes);
            let download = Button::new(Id::one("download"), name, ask(Command::Download(model)));
            stack.button(download.kind(Kind::Primary), room);
        }
    }
}

impl Body for Detail {
    fn title(&self, _: &Data) -> String {
        self.model.title()
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let (model, state) = (self.model, &data.state);
        let mut stack = Stack::within(width);
        stack.space(16.0, room);
        stack.facts(0, specs(state, model), room);
        stack.space(16.0, room);
        if let Some(note) = model.note {
            stack.words(Id::one("note"), note(), CAPTION, room.colors.ink_2, room);
            stack.space(16.0, room);
        }
        if let Some(note) = state.file_note(model) {
            stack.words(Id::one("space"), &note, CAPTION, room.colors.ink_2, room);
            stack.space(16.0, room);
        }
        let mut facts = vec![Fact::new(say::home::parameters(), fmt::params(model.params))];
        if model.memory_bytes > 0 {
            facts.push(Fact::new(say::home::memory(), fmt::bytes(model.memory_bytes)));
        }
        facts.push(Fact::new("Hugging Face", say::home::model_card()).opens(ask(Command::OpenUrl(model.card_url()))));
        stack.facts(1, facts, room);
        stack.space(16.0, room);
        let files = state.model(model);
        let rows = state.npu_of(model).map(|npu| self.npu_rows(state, npu)).unwrap_or_default();
        if !rows.is_empty() {
            stack.block(rows, &mut self.living, room);
            stack.space(16.0, room);
        }
        let spare = [
            (
                5,
                say::models::part_name(),
                say::models::part_note(),
                state.part_bytes(model),
                Command::DeletePart(model),
            ),
            (
                4,
                say::models::packed_name(),
                say::models::packed_note(),
                state.spare_bytes(model),
                Command::DeletePacked(model),
            ),
        ];
        for (number, name, note, bytes, command) in spare {
            let Some(bytes) = bytes else { continue };
            let row =
                Row::new(number, name).detail(note).button(say::home::delete_size(&fmt::bytes(bytes)), ask(command));
            stack.block(vec![row], &mut self.living, room);
            stack.space(16.0, room);
        }
        if let Some(writer) = model.writer {
            let open = ask(Command::OpenUrl(writer.license.url.to_owned()));
            stack.items.push(link(
                Id::one("license"),
                say::settings::full_license(),
                (stack.left, stack.y),
                CAPTION,
                open,
                room,
            ));
            stack.y += room.metrics(CAPTION).line;
            stack.space(20.0, room);
        }
        if state.second_choices().contains(&model) {
            let on = state.second_model() == Some(model);
            let note = if on { state.second.note() } else { "" };
            let note = if note.is_empty() { say::home::settle_note() } else { note };
            let row = Row::new(SETTLE, say::home::settle_with()).detail(note).switch(on);
            stack.block(vec![row], &mut self.living, room);
            stack.space(16.0, room);
        }
        self.actions(files.file, in_use(state, model), &mut stack, room);
        (stack.items, stack.y)
    }

    fn act(&mut self, name: &'static str, _: u64, data: &Data, _: Time) -> Vec<Act> {
        let model = self.model;
        if name != "choose" {
            let on = data.state.second_model() != Some(model);
            return flip(on, Command::Change(Change::Second(on.then_some(model))));
        }
        let change = match model.writer {
            Some(_) => Change::Writer(model),
            None => Change::Model(model),
        };
        vec![ask(Command::Change(change)), Act::Back]
    }
}
