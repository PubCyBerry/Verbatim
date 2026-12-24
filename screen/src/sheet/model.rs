//! 모델 하나를 다루는 패널의 내용과, 모델의 목록에서도 쓰는 값.

use verbatim_core::{
    catalog::{DIARIZER_MAX_SPEAKERS, Model, NpuSpec, PACKED_NAME, PACKED_NOTE, PART_NAME, PART_NOTE},
    device::Device,
    fmt,
    ipc::Command,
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

/// PC에서 모델의 encoder를 NPU용으로 변환해 기기에 넣는 방법을 적은 문서.
const NPU_GUIDE_URL: &str = "https://github.com/PubCyBerry/Verbatim/blob/main/tools/npu/README.md";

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
        None if model.is_diarizer() => state.settings.diarize,
        None => state.settings.model == model,
    };
    chosen && state.model(model).file.installed
}

/// 고를 때 비교하는 값.
pub fn specs(state: &State, model: Model) -> Vec<Fact> {
    let size = Fact::new("용량", state.storage_text(model));
    if let Some(writer) = model.writer {
        return vec![Fact::new("라이선스", writer.license.name), size];
    }
    if model.is_diarizer() {
        return vec![Fact::new("구분하는 화자", format!("{DIARIZER_MAX_SPEAKERS}명까지")), size];
    }
    let device = device_of(state, model);
    let seconds = model.seconds_per_minute.map(|seconds| format!("{:.1}초", seconds.on(device)));
    vec![
        Fact::new(format!("{} 전사 시간", device.label()), seconds.unwrap_or_else(|| "재지 않음".to_owned())),
        Fact::new("글자 오류율", format!("{:.2}%", model.error_rate)),
        size,
    ]
}

/// 파일을 받는 버튼에 적는 글. 받다 만 파일이 있으면 남은 크기를 적는다.
pub fn download_label(file: FileState, bytes: u64) -> String {
    match file.partial_bytes {
        0 => format!("받기 {}", fmt::bytes(bytes)),
        done => format!("이어 받기 {}", fmt::bytes(bytes.saturating_sub(done))),
    }
}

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
        let delete =
            |note| Row::new(6, "NPU용 encoder").detail(note).button("지우기", Act::Show(Window::DeleteNpu(model)));
        let stored = state.npu_file_note(model).map(delete);
        if state.npu.is_none() {
            return stored.into_iter().collect();
        }
        let NpuState { file, check, .. } = state.model(model).npu.clone().unwrap_or_default();
        let failure = check.and_then(|check| check.failure).filter(|_| file.installed);
        let failed = failure.map(|reason| {
            let row = Row::new(1, "NPU 결과 검증 실패").failed(reason);
            row.button("다시 검증", ask(Command::RecheckNpu(model)))
        });
        match stored {
            Some(stored) => failed.into_iter().chain([stored]).collect(),
            None => vec![self.missing_npu(file, npu)],
        }
    }

    /// NPU용 encoder가 없을 때 받거나 넣게 하는 줄.
    fn missing_npu(&self, file: FileState, npu: &NpuSpec) -> Row {
        let model = self.model;
        let row = Row::new(1, "NPU용 encoder");
        if let Some(transfer) = file.transfer {
            let row = row.below(transfer).button("취소", ask(Command::CancelNpuDownload(model)));
            return row.enabled(!transfer.verifying);
        }
        let row = row.detail("없어서 CPU로 실행합니다");
        match &npu.download {
            Some(source) => row.button(download_label(file, source.compressed_bytes), ask(Command::DownloadNpu(model))),
            None => row.button("넣는 방법", ask(Command::OpenUrl(NPU_GUIDE_URL.to_owned()))),
        }
    }

    fn actions(&mut self, file: FileState, used: bool, stack: &mut Stack, room: &mut Room) {
        let model = self.model;
        if let Some(transfer) = file.transfer {
            stack.items.extend(self.living.progress(2, transfer, (0.0, stack.y), stack.width, room));
            stack.y += Living::progress_height(transfer, stack.width, room);
            stack.space(16.0, room);
            let cancel = Button::new(Id::one("cancel"), "받기 취소", ask(Command::CancelDownload(model)));
            stack.button(cancel.enabled(!transfer.verifying), room);
        } else if file.installed {
            let name = if used { "사용 중" } else { "사용하기" };
            let choose = Button::new(Id::one("choose"), name, Act::Own("choose", 0)).kind(Kind::Primary);
            stack.button(choose.enabled(!used), room);
            stack.space(8.0, room);
            let delete = Button::new(Id::one("delete"), "지우기", Act::Show(Window::DeleteModel(model)));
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
        if let Some(note) = state.space_note(model) {
            stack.words(Id::one("space"), &note, CAPTION, room.colors.ink_2, room);
            stack.space(16.0, room);
        }
        let mut facts = vec![Fact::new("파라미터", fmt::params(model.params))];
        if model.memory_bytes > 0 {
            facts.push(Fact::new("메모리", fmt::bytes(model.memory_bytes)));
        }
        facts.push(Fact::new("Hugging Face", "모델 카드").opens(ask(Command::OpenUrl(model.card_url()))));
        stack.facts(1, facts, room);
        stack.space(16.0, room);
        let files = state.model(model);
        let rows = model.npu.map(|npu| self.npu_rows(state, npu)).unwrap_or_default();
        if !rows.is_empty() {
            stack.block(rows, &mut self.living, room);
            stack.space(16.0, room);
        }
        let spare = [
            (5, PART_NAME, PART_NOTE, state.part_bytes(model), Command::DeletePart(model)),
            (4, PACKED_NAME, PACKED_NOTE, state.spare_bytes(model), Command::DeletePacked(model)),
        ];
        for (number, name, note, bytes, command) in spare {
            let Some(bytes) = bytes else { continue };
            let row = Row::new(number, name).detail(note).button(format!("지우기 {}", fmt::bytes(bytes)), ask(command));
            stack.block(vec![row], &mut self.living, room);
            stack.space(16.0, room);
        }
        if let Some(writer) = model.writer {
            let thinks = Row::new(3, "답하기 전에 생각하기").detail(writer.thinking_note());
            stack.block(vec![thinks.switch(state.settings.thinks(model))], &mut self.living, room);
            stack.space(12.0, room);
            let license = &writer.license;
            stack.words(Id::one("terms"), license.terms, CAPTION, room.colors.ink_2, room);
            // 눌리는 곳이 보이는 글보다 위아래로 넓으므로 그만큼 떼어 놓는다.
            stack.space(12.0, room);
            let open = ask(Command::OpenUrl(license.url.to_owned()));
            stack.items.push(link(Id::one("license"), "라이선스 전문", (stack.left, stack.y), CAPTION, open, room));
            stack.y += room.metrics(CAPTION).line;
            stack.space(20.0, room);
        }
        self.actions(files.file, in_use(state, model), &mut stack, room);
        (stack.items, stack.y)
    }

    fn act(&mut self, name: &'static str, _: u64, data: &Data, _: Time) -> Vec<Act> {
        let model = self.model;
        if name != "choose" {
            let on = !data.state.settings.thinks(model);
            return flip(on, Command::Change(Change::Thinks(model, on)));
        }
        let change = match model.writer {
            Some(_) => Change::Writer(model),
            None if model.is_diarizer() => Change::Diarize(true),
            None => Change::Model(model),
        };
        vec![ask(Command::Change(change)), Act::Back]
    }
}
