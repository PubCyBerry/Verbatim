//! 설정의 "고급".

use verbatim_core::{catalog::ALIGNER, haptic::Haptic, ipc::Command, keys::lexicon, settings::Change};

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
const NEW_SCREEN: u64 = 8;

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
        stack.back("고급", room);

        let mut rows = vec![
            Row::new(PARTIALS, "말하는 동안 보여 주기")
                .detail("끄면 말이 끊길 때마다 한 번에 보여 줍니다")
                .switch(settings.partials),
            Row::new(WORD_TIMES, "단어 타임스탬프")
                .detail("글을 누르면 단어마다 말한 시각이 보입니다")
                .switch(settings.word_timestamps),
        ];
        if state.needs_aligner() {
            let (row, file) = (Row::new(ALIGNER_ROW, "지금 모델은 정렬 모델이 필요합니다"), state.model(ALIGNER).file);
            rows.push(match file.transfer {
                Some(transfer) => {
                    let row = row.below(transfer).button("취소", ask(Command::CancelDownload(ALIGNER)));
                    row.enabled(!transfer.verifying)
                }
                None => {
                    let name = download_label(file, ALIGNER.size_bytes);
                    row.detail(ALIGNER.title()).button(name, ask(Command::Download(ALIGNER)))
                }
            });
        }
        stack.group("글", rows, living, room);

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
            show: |ms| format!("{:.1}초", f64::from(ms) / 1000.0),
        };
        let rows = vec![
            Row::new(THRESHOLD, "음성 판정 임계값").slider(threshold),
            Row::new(SILENCE, "구간을 닫는 침묵 길이").slider(silence),
        ];
        stack.group("음성 판정", rows, living, room);

        let threads = Slider {
            value: settings.threads as u32,
            min: 1,
            max: state.max_threads.max(2) as u32,
            step: 1,
            show: |threads| threads.to_string(),
        };
        let mut rows = vec![Row::new(THREADS, "CPU 스레드 수").slider(threads)];
        if state.npu_blocked {
            let row = Row::new(NPU, "NPU를 쓰지 않는 중").detail("NPU를 찾던 중 앱이 종료된 적이 있습니다");
            rows.push(row.button("다시 찾기", ask(Command::UnblockNpu)));
        }
        stack.group("실행", rows, living, room);
        let row = Row::new(NEW_SCREEN, "새 화면 써 보기")
            .detail("움직임과 모양을 새로 만든 화면입니다. 기록 찾기, 사전에 적기, 화자 이름 붙이기는 아직 되지 않습니다. 바꾸면 앱이 닫힙니다");
        stack.group("", vec![row.switch(state.new_screen)], living, room);

        stack.space(24.0, room);
        // 묶음의 제목보다 조금 안쪽에서 시작한다.
        let inside = room.dp(4.0);
        (stack.left, stack.width) = (stack.left + inside, stack.width - inside * 2.0);
        let color = room.colors.ink_3;
        stack.words(Id::one("runtime"), &format!("transcribe.cpp {}", state.runtime_version), CAPTION, color, room);
        let npu = state.npu.as_deref().unwrap_or("이 기기에서 쓸 수 있는 NPU가 없습니다");
        stack.words(Id::one("npu"), npu, CAPTION, color, room);
        stack.words(Id::one("lexicon"), lexicon::CREDIT, CAPTION, color, room);
        // 눌리는 곳이 보이는 글보다 위아래로 넓으므로 그만큼 떼어 놓는다.
        stack.space(12.0, room);
        let open = Act::Show(Window::License);
        stack.items.push(link(Id::one("license"), "라이선스 전문", (stack.left, stack.y), CAPTION, open, room));
        stack.y += room.metrics(CAPTION).line;
        stack.space(12.0, room);
        stack.finish(room)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let settings = &data.state.settings;
        let (on, change): (bool, fn(bool) -> Change) = match number {
            PARTIALS => (settings.partials, Change::Partials),
            WORD_TIMES => (settings.word_timestamps, Change::WordTimestamps),
            NEW_SCREEN => return flip(!data.state.new_screen, Command::UseNewScreen(!data.state.new_screen)),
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
