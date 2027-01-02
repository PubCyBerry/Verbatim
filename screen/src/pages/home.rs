//! 홈. 지난 7일의 사용량, 사용 중인 모델, 최근 기록을 보여 준다.

use std::rc::Rc;
use verbatim_core::tokens::{ICON_S, S1, S2, S3, S4, S5, TALL_BUTTON, TALL_ROW, TIGHT};

use verbatim_core::{
    catalog,
    device::Device,
    fmt,
    import::Step,
    ipc::Command,
    keyboard::Setup,
    paint::{Color, Face, Icon, Pose, Rect, Style},
    record::{DAYS, Week},
    say::{self, terms},
    state::{Engine, FileState, State},
};

use super::history::{hold_record, open_record, record_row};
use crate::{
    data::Data,
    item::{Act, Enter, Id, Item, Look, Order, Press, Role},
    page::{Page, PageName, Plan, Room},
    sheet::model::download_label,
    stage::Time,
    widgets::{
        BODY, Bars, Button, CAPTION, Fact, Kind, LABEL, Living, NUMBER, Rolling, Row, Side, Stack, Words, ending,
        spinner, tag, text,
    },
};

const HEAD: Face = Face::new(Style::Head);
const TITLE: Face = Face::new(Style::Title);

/// 홈에 적어도 이만큼은 보여 주는 최근 기록의 수. 자리가 남으면 더 보인다.
const RECENT: usize = 5;

/// 숫자가 칠해지기 전에 비는 폭(글자의 크기에 대한 비율). 큰 숫자에서는 눈에 띄어, 아래의 글과 왼쪽 끝이 같게 그만큼 당긴다.
const BEARING: f32 = 0.035;

/// 줄의 번호.
const WELCOME: u64 = 1;
const FACTS: u64 = 2;
const KEYBOARD: u64 = 3;
const WRITER: u64 = 4;

/// 처음 쓰는 사람에게 짚어 줄 것.
pub(crate) const GET: Id = Id::one("get");
pub(crate) const TURN_ON: Id = Id("row", KEYBOARD);
pub(crate) const TIDY: Id = Id("row", WRITER);

/// 지난번에 보여 준 값. 홈은 다른 페이지를 보는 동안에도 남아 있어, 돌아왔을 때 달라진 것만 움직인다.
/// 모델 카드의 바탕.
const BACK: Id = Id::one("model-back");

#[derive(Default)]
pub struct Home {
    week: Option<Rc<Rolling>>,
    facts: [Option<Rc<Rolling>>; 3],
    bars: Option<Rc<Bars>>,
    living: Living,
}

impl Page for Home {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let fresh = matches!(data.state.engine, Engine::NoModel);
        // 최근 기록이 없으면 넓힐 것이 없다.
        let wide = !fresh && !data.records.is_empty();
        let mut stack = if wide { Stack::wide(room) } else { Stack::new(room) };
        let height = room.dp(TALL_BUTTON).max(room.metrics(HEAD).line);
        let at = (stack.left, stack.y + ((height - room.metrics(HEAD).line) / 2.0).round());
        stack.items.push(
            text(Id::one("heading"), "Verbatim", at, HEAD, room.colors.ink, room).node(Role::Heading, "Verbatim"),
        );
        if !fresh {
            import(&data.state, height, &mut stack, room);
        }
        stack.y += height;
        if fresh {
            self.welcome(&data.state, &mut stack, room);
            self.missing(&data.state, &mut stack, room);
        } else {
            stack.space(20.0, room);
            // 가로로 넓으면 최근 기록을 오른쪽에 놓는다. 세로로 길면 아래에 놓아야 아래가 비지 않는다.
            let (left, whole, top) = (stack.left, stack.width, stack.y);
            let sides = !room.rail.is_empty() && wide;
            let halves = if sides { room.halves(whole) } else { None };
            stack.width = halves.map_or(whole, |(half, _)| half);
            if data.usage.is_empty() {
                invite(&mut stack, room);
            } else {
                self.usage(data, &mut stack, room);
            }
            stack.space(32.0, room);
            model(&data.state, &mut stack, room);
            self.missing(&data.state, &mut stack, room);
            unlisted(&data.state, &mut stack, room);
            let bottom = stack.y;
            if let Some((_, across)) = halves {
                // 제목을 옆의 큰 숫자와 같은 높이에 맞춘다.
                let number = room.metrics(Face::new(Style::Display)).line;
                (stack.left, stack.y) = (left + across, top + ((number - room.metrics(HEAD).line) / 2.0).round());
            } else {
                stack.space(32.0, room);
            }
            recent(data, &mut stack, room);
            stack.y = stack.y.max(bottom);
        }
        Plan { name: terms::home().to_owned(), ..stack.finish(room) }
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        match name {
            "record" => open_record(number, data),
            "held" => hold_record(number, data),
            "file" => open_file(number),
            _ => Vec::new(),
        }
    }
}

impl Home {
    /// 지난 7일 동안 받아쓴 시간과, 14일 동안 하루에 받아쓴 시간.
    fn usage(&mut self, data: &Data, stack: &mut Stack, room: &mut Room) {
        let day = |at| data.calendar.local(at).days;
        let today = day(data.calendar.now());
        let week = Week::of(&data.usage, today, day);

        let (total, label) = (fmt::duration(week.audio_ms), say::home::week());
        // 글자를 키우면 한 줄에 들어가는 크기로 줄인다.
        let faces =
            [Style::Display, Style::Title, Style::Head].map(|style| Face { even_digits: true, ..Face::new(style) });
        let fits = |face: &&Face| room.line(&total, **face).width <= stack.width;
        let face = *faces.iter().find(fits).unwrap_or(&faces[2]);
        let number = Rolling::show(&mut self.week, &total, face, room.colors.ink, room);
        let height = number.height();
        let left = stack.left - room.metrics(face).em * BEARING;
        let item = number.place(Id::one("week"), (left, stack.y));
        stack.items.push(item.node(Role::Text, format!("{label} {total}")));
        stack.y += height;
        stack.words(Id::one("week-label"), label, LABEL, room.colors.ink_2, room);
        unread(stack);

        stack.space(24.0, room);
        let most = week.days.iter().copied().max().unwrap_or(0).max(1);
        let parts = week.days.map(|ms| (ms as f64 / most as f64) as f32);
        let at = (stack.left, stack.y, stack.width);
        let bars = Bars::show(&mut self.bars, parts, Id::one("days"), at, room);
        stack.y += bars.rect.h + room.dp(S2);
        stack.items.push(bars.node(Role::Text, say::home::days()));
        weekdays(today, stack, room);

        stack.space(24.0, room);
        let values = [
            (say::home::letters(), fmt::count(week.chars)),
            (say::home::letters_per_minute(), fmt::count(week.chars_per_minute())),
            (say::home::average_rtfx(), fmt::speed(week.audio_ms, week.wall_ms)),
        ];
        let facts = values.into_iter().zip(&mut self.facts).map(|((label, value), shown)| {
            let rolling = Rolling::show(shown, &value, NUMBER, room.colors.ink, room);
            Fact::new(label, value).rolls(rolling)
        });
        let facts = facts.collect();
        stack.facts(FACTS, facts, room);
    }

    /// 더 쓰려면 할 일. 다 했으면 아무것도 두지 않는다.
    fn missing(&mut self, state: &State, stack: &mut Stack, room: &mut Room) {
        let mut rows = Vec::new();
        if matches!(state.keyboard, Setup::Off | Setup::On) {
            let set_up = Act::Do(Order::Ask(Command::SetUpKeyboard));
            rows.push(Row::new(KEYBOARD, say::home::turn_on_keyboard()).opens(set_up));
        }
        // 받아쓸 수 있게 된 뒤에 권한다.
        if let Some(model) = state.suggests_writer().filter(|_| !matches!(state.engine, Engine::NoModel)) {
            let file = state.model(model).file;
            let row = Row::new(WRITER, say::models::tidy_title());
            rows.push(match file.transfer {
                Some(transfer) => row.progress(transfer),
                None => {
                    row.button(download_label(file, model.size_bytes), Act::Do(Order::Ask(Command::Download(model))))
                }
            });
        }
        if !rows.is_empty() {
            stack.group("", rows, &mut self.living, room);
        }
    }

    /// 받은 모델이 없을 때 처음 쓸 모델을 받게 한다.
    fn welcome(&mut self, state: &State, stack: &mut Stack, room: &mut Room) {
        let model = catalog::DEFAULT;
        let file = state.model(model).file;
        let (ink, soft) = (room.colors.ink, room.colors.ink_2);
        stack.y += (room.height * 0.18).round();
        stack.words(Id("title", 0), say::home::welcome_top(), TITLE, ink, room);
        stack.words(Id("title", 1), say::home::welcome_bottom(), TITLE, ink, room);
        stack.space(16.0, room);
        let text = say::home::welcome_note(model.label());
        stack.words(Id::one("why"), &text, BODY, soft, room);
        stack.space(40.0, room);
        get_model(state, download_label, &mut self.living, stack, room);
        if file.transfer.is_none() {
            stack.space(8.0, room);
            let others = Button::new(Id::one("others"), say::home::other_models(), Act::Open(PageName::Models));
            stack.button(others.kind(Kind::Plain), room);
        }
    }
}

/// 처음 쓸 모델을 받는 버튼이나, 받고 있는 진행 상황. `label`은 받을 파일과 크기로 버튼의 글을 만든다.
pub(super) fn get_model(
    state: &State,
    label: fn(FileState, u64) -> String,
    living: &mut Living,
    stack: &mut Stack,
    room: &mut Room,
) {
    let model = catalog::DEFAULT;
    let file = state.model(model).file;
    if let Some(transfer) = file.transfer {
        let at = (stack.left, stack.y);
        stack.items.extend(living.progress(WELCOME, transfer, at, stack.width, room));
        stack.y += Living::progress_height(transfer, stack.width, room);
        stack.space(16.0, room);
        let stop = Act::Do(Order::Ask(Command::CancelDownload(model)));
        let stop = Button::new(Id::one("cancel"), say::home::cancel_download(), stop);
        return stack.button(stop.enabled(!transfer.verifying), room);
    }
    let bytes = model.size_bytes + if state.suggests_diarizer() { catalog::DIARIZER.size_bytes } else { 0 };
    let get = Act::Do(Order::Ask(Command::Download(model)));
    stack.button(Button::new(GET, label(file, bytes), get).kind(Kind::Primary), room);
}

/// 방금 놓은 것을 화면 낭독기가 따로 읽지 않게 한다. 바로 앞의 값이 함께 읽는다.
fn unread(stack: &mut Stack) {
    if let Some(item) = stack.items.last_mut() {
        item.node = None;
    }
}

/// 음성 파일의 기록을 연다. 받아쓰는 동안에는 목록에 없어 펼칠 줄이 없다.
pub(crate) fn open_file(id: u64) -> Vec<Act> {
    vec![Act::Do(Order::Ask(Command::OpenRecord(id))), Act::Open(PageName::Record(id))]
}

/// 제목의 오른쪽에 두는, 음성 파일을 골라 받아쓰는 버튼. 받아쓰는 동안에는 진행을 적고 그 기록을 연다. `height`는 제목의 높이다.
fn import(state: &State, height: f32, stack: &mut Stack, room: &mut Room) {
    let (name, act) = match &state.importing {
        Some(file) => {
            let name = match file.step {
                Step::Copying => say::home::copying().to_owned(),
                Step::Opening => say::home::opening_model().to_owned(),
                Step::Splitting => say::home::dividing().to_owned(),
                _ if file.dividing => say::home::dividing_at(file.percent()),
                Step::Writing | Step::Resting => say::home::writing_at(file.percent()),
            };
            (name, Act::Own("file", file.record))
        }
        None => (terms::transcribe_file().to_owned(), Act::Do(Order::Ask(Command::PickFile))),
    };
    let button = Button::new(Id::one("import"), name, act).small();
    let (wide, tall) = button.size(room);
    let title = stack.items.last().map_or(0.0, |item| item.rect.w);
    if title + room.dp(S4) + wide <= stack.width {
        let at = (stack.left + stack.width - wide, stack.y + (height - tall) / 2.0);
        stack.items.push(Item { glides: false, ..button.place(at, None, room) });
        return;
    }
    // 글자가 커서 옆에 들어가지 않으면 제목의 아래에 놓는다.
    let (wide, tall) = button.within(stack.width, room);
    let top = stack.y + height + room.dp(S2);
    stack.items.push(button.place((stack.left, top), Some(wide), room));
    stack.y += room.dp(S2) + tall;
}

/// 기록을 남기지 않는 설정에서 방금 받아쓴 음성 파일. 목록에 없어 여기에서만 다시 연다.
fn unlisted(state: &State, stack: &mut Stack, room: &mut Room) {
    let Some(id) = state.unkept else { return };
    stack.space(32.0, room);
    stack.button(Button::new(Id::one("unkept"), say::home::open_last_file(), Act::Own("file", id)), room);
}

/// 아직 받아쓴 것이 없을 때의 안내.
fn invite(stack: &mut Stack, room: &mut Room) {
    stack.words(Id("title", 0), say::home::invite_top(), TITLE, room.colors.ink, room);
    stack.words(Id("title", 1), say::home::invite_bottom(), TITLE, room.colors.ink, room);
}

/// 막대마다 요일. 글자가 커서 서로 닿으면 오늘부터 거꾸로 며칠씩 건너뛴다.
fn weekdays(today: i64, stack: &mut Stack, room: &mut Room) {
    let (column, step) = Bars::columns(stack.width, room);
    let names: Vec<_> =
        (0..DAYS as i64).map(|i| Words::single(&weekday(today - DAYS as i64 + 1 + i), CAPTION, room)).collect();
    let widest = names.iter().map(Words::width).fold(0.0, f32::max);
    // 끝의 글자는 안쪽으로 옮겨 그리므로 그만큼 더 띄운다.
    let moved = ((widest - column) / 2.0).max(0.0);
    let every = (((widest + moved) / step).ceil() as usize).max(1);
    let (height, color) = (room.metrics(CAPTION).line, room.colors.ink_3);
    let look = Look::paint(|painter| {
        for (i, name) in names.iter().enumerate().filter(|(i, _)| (DAYS - 1 - i).is_multiple_of(every)) {
            // 끝에 있는 글자가 내용의 폭을 넘지 않게 한다.
            let left = step * i as f32 + (column - name.width()) / 2.0;
            let left = left.clamp(0.0, (stack.width - name.width()).max(0.0));
            name.draw(painter, (left, 0.0), name.width(), Side::Start, color);
        }
    });
    stack.items.push(Item::new(Id::one("weekdays"), Rect::new(stack.left, stack.y, stack.width, height), look));
    stack.y += height;
}

/// 1970년 1월 1일부터 센 날의 번호로 구한 요일. 그날은 목요일이다.
fn weekday(day: i64) -> String {
    say::home::weekdays().chars().nth((day + 4).rem_euclid(7) as usize).into_iter().collect()
}

/// 사용 중인 모델과 그 모델의 측정값. 누르면 모델 목록이 열린다.
fn model(state: &State, stack: &mut Stack, room: &mut Room) {
    let colors = room.colors;
    let (kind, name, device, notes, note_color) = match &state.engine {
        Engine::Ready(ready) => {
            let mut notes = vec![say::home::loaded_in(&fmt::seconds(ready.load_ms))];
            if state.total_audio_ms > 0 {
                notes.push(format!("RTFx {}", fmt::speed(state.total_audio_ms, state.total_wall_ms)));
            }
            if state.memory_bytes > 0 {
                notes.push(say::home::memory_used(&fmt::bytes(state.memory_bytes)));
            }
            (0, ready.model.label(), Some(ready.device), notes, colors.ink_2)
        }
        Engine::Loading { model, checking } => {
            let note = if *checking { say::home::checking() } else { say::home::opening() };
            (1, model.label(), None, vec![note.to_owned()], colors.ink_2)
        }
        Engine::Failed(reason) => (2, say::home::model_failed(), None, vec![reason.clone()], colors.danger),
        Engine::NoModel => return,
    };
    let (pad_x, pad_y, gap, icon) = (room.dp(S4), room.dp(S3), room.dp(S2), room.dp(ICON_S));
    let inner = stack.width - pad_x * 2.0 - icon - room.dp(S2);
    let title = Words::new(name, if kind == 2 { BODY } else { HEAD }, inner, room);
    let badge = device.map(|device| tag(Id::one("device"), device.label(), device != Device::Cpu, (0.0, 0.0), room));
    // 이름의 옆에 들어가지 않으면 다음 줄에 놓는다.
    let mut under = title.height();
    let badge = badge.map(|badge| {
        let at = if title.width() + gap + badge.rect.w <= inner {
            (title.width() + gap, (title.height() - badge.rect.h) / 2.0)
        } else {
            let at = (0.0, under + room.dp(TIGHT));
            under += badge.rect.h + room.dp(S1);
            at
        };
        (badge.look, at)
    });
    let numbers = Face { even_digits: true, ..CAPTION };
    let (mut x, mut y, mut lines) = (0.0, under + room.dp(TIGHT), Vec::new());
    for note in &notes {
        let words = Words::new(note, numbers, inner, room);
        if x > 0.0 && x + words.width() > inner {
            (x, y) = (0.0, y + room.metrics(numbers).line);
        }
        let at = (x, y);
        x += words.width() + gap;
        lines.push((words, at));
    }
    let bottom = lines.last().map_or(under, |(words, at)| at.1 + words.height());
    let height = (bottom + pad_y * 2.0).max(room.dp(TALL_ROW));

    let rect = Rect::new(stack.left, stack.y, stack.width, height);
    let radius = room.dp(S5);
    let back = Look::paint(|painter| painter.fill(Rect::new(0.0, 0.0, rect.w, height), radius, colors.surface));
    stack.items.push(Item { enter: Enter::Fade, ..Item::new(BACK, rect, back) });
    let (top, middle, end) = ((height - bottom) / 2.0, height / 2.0, rect.w - pad_x);
    let look = Look::paint(|painter| {
        title.draw(painter, (pad_x, top), inner, Side::Start, colors.ink);
        if let Some((look, at)) = &badge {
            let pose = Pose { x: pad_x + at.0, y: top + at.1, ..Pose::default() };
            painter.posed(pose, None, &mut |painter| look.draw(Time::ZERO, painter));
        }
        for (words, at) in &lines {
            words.draw(painter, (pad_x + at.0, top + at.1), inner, Side::Start, note_color);
        }
        if kind != 1 {
            painter.icon(Icon::Right, (ending(Icon::Right, icon, end), middle), icon, 0.0, colors.ink_3);
        }
    });
    let device = device.map(|device| device.label().to_owned());
    let read: Vec<_> = [name.to_owned()].into_iter().chain(device).chain(notes).collect();
    // 여는 중이다가 다 열리면 다른 항목이 되어 서로 겹치며 바뀐다.
    let item = Item::new(Id("model", kind), rect, look).act(Act::Open(PageName::Models), Press::Wide);
    stack.items.push(Item { enter: Enter::Fade, ..item.node(Role::Button, read.join(", ")).on(BACK) });
    if kind == 1 {
        let at = (rect.x + end - icon, rect.y + ((height - icon) / 2.0).round());
        stack.items.push(Item { enter: Enter::Fade, ..spinner(Id::one("opening"), at, colors.ink_3, room).on(BACK) });
    }
    stack.y += height;
}

fn recent(data: &Data, stack: &mut Stack, room: &mut Room) {
    if data.records.is_empty() {
        return;
    }
    let ink: Color = room.colors.ink;
    stack.words(Id::one("recent"), say::home::recent(), HEAD, ink, room);
    stack.last_is_heading();
    stack.y += room.dp(S2);
    let end = Stack::bottom(room);
    let mut last = None;
    for (i, summary) in data.records.iter().enumerate() {
        let at = (stack.left, stack.y, stack.width);
        let row = record_row(summary, at, true, data, room);
        if i >= RECENT && at.1 + row.rect.h > end {
            break;
        }
        stack.y += row.rect.h;
        stack.items.push(row);
        last = Some((summary, at));
    }
    // 마지막 줄의 아래에는 선을 긋지 않는다.
    if let Some((summary, at)) = last {
        stack.items.pop();
        stack.items.push(record_row(summary, at, false, data, room));
    }
}

#[cfg(test)]
mod tests;
