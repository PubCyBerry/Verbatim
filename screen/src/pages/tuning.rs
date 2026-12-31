//! 설정의 "고급".

use verbatim_core::tokens::S1;
use verbatim_core::{
    catalog::ALIGNER,
    fmt,
    haptic::Haptic,
    ipc::Command,
    keys::lexicon,
    say::{self, terms},
    settings::Change,
};

use crate::{
    data::Data,
    item::{Act, Drag, Id, Order},
    page::{Page, Plan, Room, Window},
    sheet::model::download_label,
    stage::Time,
    widgets::{CAPTION, Living, Row, Slid, Slider, Stack, flip, link},
};

const PARTIALS: u64 = 1;
const WORD_TIMES: u64 = 2;
const ALIGNER_ROW: u64 = 3;
const THRESHOLD: u64 = 4;
const SILENCE: u64 = 5;
const THREADS: u64 = 6;
const NPU: u64 = 7;

/// 음성 판정 임계값은 0.05 단위로 고른다.
const THRESHOLD_STEPS: f32 = 20.0;

#[derive(Default)]
pub struct Tuning {
    living: Living,
}

impl Page for Tuning {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let (state, settings, living) = (&data.state, &data.state.settings, &mut self.living);
        let ask = |command| Act::Do(Order::Ask(command));
        let mut stack = Stack::new(room);
        stack.back(terms::advanced(), room);

        let mut rows = vec![
            Row::new(PARTIALS, say::settings::partials())
                .detail(say::settings::partials_note())
                .switch(settings.partials),
            Row::new(WORD_TIMES, say::settings::word_times())
                .detail(say::settings::word_times_note())
                .switch(settings.word_timestamps),
        ];
        if state.needs_aligner() {
            let (row, file) = (Row::new(ALIGNER_ROW, say::settings::needs_aligner()), state.model(ALIGNER).file);
            rows.push(match file.transfer {
                Some(transfer) => {
                    let row = row.below(transfer).button(terms::cancel(), ask(Command::CancelDownload(ALIGNER)));
                    row.enabled(!transfer.verifying)
                }
                None => {
                    let name = download_label(file, ALIGNER.size_bytes);
                    row.detail(ALIGNER.title()).button(name, ask(Command::Download(ALIGNER)))
                }
            });
        }
        stack.group(say::settings::text(), rows, living, room);

        let threshold = Slider {
            value: (settings.vad_threshold * THRESHOLD_STEPS).round() as u32,
            min: 2,
            max: 18,
            step: 1,
            show: |steps| format!("{:.2}", steps as f32 / THRESHOLD_STEPS),
        };
        let silence = Slider {
            value: settings.min_silence_ms,
            min: 200,
            max: 1_500,
            step: 100,
            show: |ms| fmt::seconds(ms.into()),
        };
        let rows = vec![
            Row::new(THRESHOLD, say::settings::speech_threshold()).slider(threshold),
            Row::new(SILENCE, say::settings::closing_silence()).slider(silence),
        ];
        stack.group(say::settings::speech_detection(), rows, living, room);

        let threads = Slider {
            value: settings.threads as u32,
            min: 1,
            max: state.max_threads.max(2) as u32,
            step: 1,
            show: |threads| threads.to_string(),
        };
        let mut rows = vec![Row::new(THREADS, say::settings::cpu_threads()).slider(threads)];
        if state.npu_blocked {
            let row = Row::new(NPU, say::settings::npu_blocked()).detail(say::settings::npu_blocked_note());
            rows.push(row.button(say::settings::look_again(), ask(Command::UnblockNpu)));
        }
        stack.group(say::settings::performance(), rows, living, room);

        stack.space(24.0, room);
        // 묶음의 제목보다 조금 안쪽에서 시작한다.
        let inside = room.dp(S1);
        (stack.left, stack.width) = (stack.left + inside, stack.width - inside * 2.0);
        let color = room.colors.ink_3;
        let npu = state.npu.as_deref().unwrap_or(say::settings::no_npu());
        stack.words(Id::one("npu"), npu, CAPTION, color, room);
        stack.words(Id::one("lexicon"), lexicon::CREDIT, CAPTION, color, room);
        // 눌리는 곳이 보이는 글보다 위아래로 넓으므로 그만큼 떼어 놓는다.
        stack.space(12.0, room);
        let open = Act::Show(Window::License);
        stack.items.push(link(
            Id::one("license"),
            say::settings::full_license(),
            (stack.left, stack.y),
            CAPTION,
            open,
            room,
        ));
        stack.y += room.metrics(CAPTION).line;
        stack.space(12.0, room);
        stack.finish(room)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let settings = &data.state.settings;
        let (on, change): (bool, fn(bool) -> Change) = match number {
            PARTIALS => (settings.partials, Change::Partials),
            WORD_TIMES => (settings.word_timestamps, Change::WordTimestamps),
            _ => return Vec::new(),
        };
        flip(!on, Command::Change(change(!on)))
    }

    fn dragged(&mut self, id: Id, drag: Drag, _: &Data, now: Time) -> Vec<Act> {
        let Some((number, slid)) = self.living.drag(id, drag, now) else { return Vec::new() };
        match slid {
            Slid::Still => Vec::new(),
            Slid::Step(_) => vec![Act::Do(Order::Feel(Haptic::Tick))],
            Slid::Done(value) => choose(number, value),
        }
    }

    fn adjusted(&mut self, id: Id, up: bool, _: &Data) -> Vec<Act> {
        self.living.adjust(id, up).map_or_else(Vec::new, |(number, value)| choose(number, value))
    }
}

/// 슬라이더로 고른 값을 적용한다.
fn choose(number: u64, value: u32) -> Vec<Act> {
    let change = match number {
        THRESHOLD => Change::VadThreshold(value as f32 / THRESHOLD_STEPS),
        SILENCE => Change::MinSilenceMs(value),
        THREADS => Change::Threads(value as usize),
        _ => return Vec::new(),
    };
    vec![Act::Do(Order::Ask(Command::Change(change)))]
}
