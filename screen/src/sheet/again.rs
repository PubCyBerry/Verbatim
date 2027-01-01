//! 기록의 녹음을 다시 받아쓸지 묻는 패널의 내용. 받아 둔 음성 모델이 여럿이면 그 가운데 고른다.

use verbatim_core::{
    catalog::{self, Model},
    device::Device,
    fmt,
    haptic::Haptic,
    ipc::Command,
    say::{self, terms},
    state::State,
};

use super::Body;
use crate::{
    data::Data,
    item::{Act, Id, Item, Order},
    page::{Room, Window},
    stage::Time,
    widgets::{Button, CAPTION, Kind, LABEL, Stack, choice},
};

/// 모델의 전사 시간을 잰 Galaxy S25의 칩. [`State::npu`]에 이 글이 있다.
const MEASURED_ON: &str = "SoC 69";

/// 받아쓴 글을 어디에 둘지 적는 글.
fn place(record: u64, data: &Data) -> &'static str {
    if data.source(record).0.is_empty() { say::sheets::again_fills() } else { say::sheets::again_kept() }
}

pub struct Again {
    record: u64,
    /// 고른 모델. 아직 고르지 않았으면 [`usual`]이다.
    picked: Option<Model>,
}

impl Again {
    pub fn new(record: u64) -> Self {
        Self { record, picked: None }
    }

    /// 창을 연 동안 모델을 지웠으면 처음 값으로 돌아간다.
    fn chosen(&self, state: &State) -> Option<Model> {
        self.picked.filter(|&model| state.model(model).file.installed).or_else(|| usual(state))
    }
}

/// 녹음이 있고 받아 둔 음성 모델이 있는지 여부.
pub fn possible(record: u64, data: &Data) -> bool {
    data.tape_ms(record) > 0 && !models(&data.state).is_empty()
}

/// 어느 모델로 다시 받아쓸지 묻는다. 받아쓰고 있는 파일이 있으면 앱이 거절하므로 먼저 알린다.
pub fn ask(record: u64, data: &Data) -> Vec<Act> {
    vec![match data.state.importing {
        Some(_) => Act::Notice { text: say::sheets::already_writing().to_owned(), undo: None },
        None => Act::Show(Window::Again(record)),
    }]
}

/// 다시 받아쓸 수 있는 음성 모델. 받아 둔 것만 있다.
fn models(state: &State) -> Vec<Model> {
    catalog::ALL.into_iter().filter(|&model| state.model(model).file.installed).collect()
}

/// 처음에 골라 두는 모델. 말이 끝나면 다시 받아쓰는 모델이 있으면 그 모델이고, 없으면 지금 쓰는 모델이다.
fn usual(state: &State) -> Option<Model> {
    let models = models(state);
    let wanted = state.second_model().unwrap_or(state.settings.model);
    models.iter().copied().find(|&model| model == wanted).or(models.first().copied())
}

/// `length_ms`의 녹음을 받아쓰는 데 걸리는 시간의 어림. 시간을 잰 기기와 칩이 다르거나 재지 않은 모델이면 `None`.
pub fn about(state: &State, model: Model, length_ms: u64) -> Option<String> {
    state.npu.as_ref()?.split(", ").find(|part| *part == MEASURED_ON)?;
    // 앱은 지금 쓰는 모델이 아니면 CPU로 하나 더 연다.
    let device = state.ready().filter(|ready| ready.model == model).map_or(Device::Cpu, |ready| ready.device);
    let each = f64::from(model.seconds_per_minute?.on(device));
    let minutes = (length_ms as f64 / 60_000.0 * each / 60.0).ceil().max(1.0);
    Some(fmt::duration(minutes as u64 * 60_000))
}

/// 모델이 하나뿐일 때 적는 글.
fn note(record: u64, model: Model, length: u64, data: &Data) -> String {
    let (long, after) = (fmt::duration(length), place(record, data));
    match about(&data.state, model, length) {
        Some(time) => say::sheets::again_note_timed(model.label(), &long, &time, after),
        None => say::sheets::again_note(model.label(), &long, after),
    }
}

impl Body for Again {
    fn title(&self, data: &Data) -> String {
        let one = models(&data.state).len() < 2;
        if one { say::sheets::again_title() } else { say::sheets::again_by_which() }.to_owned()
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let (chosen, length) = (self.chosen(&data.state), data.tape_ms(self.record));
        let written = data.record.as_ref().filter(|record| record.id == self.record).and_then(|record| record.model);
        let (models, mut stack) = (models(&data.state), Stack::within(width));
        if let [model] = models[..] {
            stack.space(4.0, room);
            stack.words(Id::one("note"), &note(self.record, model, length, data), LABEL, room.colors.ink_2, room);
            return (stack.items, stack.y);
        }
        for (i, &model) in models.iter().enumerate() {
            let (id, act) = (Id("choice", i as u64), Act::Own("choose", i as u64));
            let mark = (written == Some(model)).then(|| say::sheets::used_here().to_owned());
            let facts: Vec<_> = about(&data.state, model, length)
                .map(|time| say::sheets::about(&time))
                .into_iter()
                .chain(mark)
                .collect();
            let place = (0.0, stack.y, width);
            let item = choice(
                id,
                &model.title(),
                &facts.join(", "),
                chosen == Some(model),
                i + 1 < models.len(),
                place,
                act,
                room,
            );
            stack.y += item.rect.h;
            stack.items.push(item);
        }
        stack.space(8.0, room);
        stack.words(Id::one("kept"), place(self.record, data), CAPTION, room.colors.ink_2, room);
        (stack.items, stack.y)
    }

    fn foot(&mut self, width: f32, room: &mut Room) -> Option<(Vec<Item>, f32)> {
        let start = Button::new(Id::one("again"), terms::transcribe_again(), Act::Own("again", 0)).kind(Kind::Primary);
        let height = start.height(width, room);
        Some((vec![start.place((0.0, 0.0), Some(width), room)], height))
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let (record, tick) = (self.record, Act::Do(Order::Feel(Haptic::Tick)));
        if name == "choose" {
            self.picked = models(&data.state).get(number as usize).copied();
            return vec![tick];
        }
        let Some(model) = self.chosen(&data.state) else { return vec![Act::Back] };
        vec![Act::Back, tick, Act::Do(Order::Ask(Command::TranscribeAgain { record, model }))]
    }
}
