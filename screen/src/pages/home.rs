//! 홈. 지난 7일의 사용량, 사용 중인 모델, 최근 기록을 보여 준다.

use std::rc::Rc;
use verbatim_core::tokens::{ICON_S, S1, S2, S3, S4, S5, TALL_BUTTON, TALL_ROW, TIGHT};

use verbatim_core::{
    catalog,
    device::Device,
    fmt,
    import::Step,
    ipc::Command,
    paint::{Color, Face, Icon, Pose, Rect, Style},
    record::{DAYS, Week},
    state::{Engine, State},
};

use super::history::{hold_record, open_record, record_row};
use crate::{
    data::Data,
    item::{Act, Enter, Id, Item, Look, Order, Press, Role},
    page::{Page, PageName, Plan, Room},
    sheet::model::download_label,
    stage::Time,
    widgets::{
        BODY, Bars, Button, CAPTION, Fact, Kind, LABEL, Living, NUMBER, Rolling, Row, Side, Stack, Words, spinner, tag,
        text,
    },
};

const HEAD: Face = Face::new(Style::Head);
const TITLE: Face = Face::new(Style::Title);

/// 홈에 보여 주는 최근 기록의 수.
const RECENT: usize = 5;

/// 줄의 번호.
const DIARIZER: u64 = 1;
const WELCOME: u64 = 2;
const FACTS: u64 = 3;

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
        let mut stack = Stack::new(room);
        let height = room.dp(TALL_BUTTON).max(room.metrics(HEAD).line);
        let at = (stack.left, stack.y + ((height - room.metrics(HEAD).line) / 2.0).round());
        stack.items.push(
            text(Id::one("heading"), "Verbatim", at, HEAD, room.colors.ink, room).node(Role::Heading, "Verbatim"),
        );
        let fresh = matches!(data.state.engine, Engine::NoModel);
        if !fresh {
            import(&data.state, height, &mut stack, room);
        }
        stack.y += height;
        if fresh {
            self.welcome(&data.state, &mut stack, room);
        } else {
            stack.space(20.0, room);
            if data.usage.is_empty() {
                invite(&mut stack, room);
            } else {
                self.usage(data, &mut stack, room);
            }
            stack.space(32.0, room);
            model(&data.state, &mut stack, room);
            self.diarizer(&data.state, &mut stack, room);
            unlisted(&data.state, &mut stack, room);
            recent(data, &mut stack, room);
        }
        Plan { name: "홈".to_owned(), ..stack.finish(room) }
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

        let (total, label) = (fmt::duration(week.audio_ms), "지난 7일 동안 받아쓴 시간");
        // 글자를 키우면 한 줄에 들어가는 크기로 줄인다.
        let faces =
            [Style::Display, Style::Title, Style::Head].map(|style| Face { even_digits: true, ..Face::new(style) });
        let fits = |face: &&Face| room.line(&total, **face).width <= stack.width;
        let face = *faces.iter().find(fits).unwrap_or(&faces[2]);
        let number = Rolling::show(&mut self.week, &total, face, room.colors.ink, room);
        let height = number.height();
        let item = number.place(Id::one("week"), (stack.left, stack.y));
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
        stack.items.push(bars.node(Role::Text, "지난 14일 동안 하루에 받아쓴 시간"));
        weekdays(today, stack, room);

        stack.space(24.0, room);
        let values = [
            ("받아쓴 글자", fmt::count(week.chars)),
            ("1분에 말한 글자", fmt::count(week.chars_per_minute())),
            ("평균 RTFx", fmt::speed(week.audio_ms, week.wall_ms)),
        ];
        let facts = values.into_iter().zip(&mut self.facts).map(|((label, value), shown)| {
            let rolling = Rolling::show(shown, &value, NUMBER, room.colors.ink, room);
            Fact::new(label, value).rolls(rolling)
        });
        let facts = facts.collect();
        stack.facts(FACTS, facts, room);
    }

    /// 화자 구분이 켜져 있는데 모델이 없으면 받게 한다.
    fn diarizer(&mut self, state: &State, stack: &mut Stack, room: &mut Room) {
        let (model, file) = (catalog::DIARIZER, state.model(catalog::DIARIZER).file);
        if !state.settings.diarize || file.installed {
            return;
        }
        let row = Row::new(DIARIZER, "화자 구분 모델이 필요합니다");
        let row = match file.transfer {
            Some(transfer) => row.progress(transfer),
            None => row.button(download_label(file, model.size_bytes), Act::Do(Order::Ask(Command::Download(model)))),
        };
        stack.group("", vec![row], &mut self.living, room);
    }

    /// 받은 모델이 없을 때 처음 쓸 모델을 받게 한다.
    fn welcome(&mut self, state: &State, stack: &mut Stack, room: &mut Room) {
        let model = catalog::DEFAULT;
        let file = state.model(model).file;
        let (ink, soft) = (room.colors.ink, room.colors.ink_2);
        stack.y += (room.height * 0.18).round();
        stack.words(Id("title", 0), "음성을 이 기기에서", TITLE, ink, room);
        stack.words(Id("title", 1), "글로 받아씁니다", TITLE, ink, room);
        stack.space(16.0, room);
        let text = format!("먼저 받아쓰기 모델 {}를 받습니다. 말한 내용은 기기 밖으로 나가지 않습니다.", model.name);
        stack.words(Id::one("why"), &text, BODY, soft, room);
        stack.space(40.0, room);
        if let Some(transfer) = file.transfer {
            let at = (stack.left, stack.y);
            stack.items.extend(self.living.progress(WELCOME, transfer, at, stack.width, room));
            stack.y += Living::progress_height(transfer, stack.width, room);
            stack.space(16.0, room);
            let stop = Act::Do(Order::Ask(Command::CancelDownload(model)));
            stack.button(Button::new(Id::one("cancel"), "받기 취소", stop).enabled(!transfer.verifying), room);
            return;
        }
        let bytes = model.size_bytes + if state.settings.diarize { catalog::DIARIZER.size_bytes } else { 0 };
        let get = Act::Do(Order::Ask(Command::Download(model)));
        stack.button(Button::new(Id::one("get"), download_label(file, bytes), get).kind(Kind::Primary), room);
        stack.space(8.0, room);
        let others = Button::new(Id::one("others"), "다른 모델 보기", Act::Open(PageName::Models));
        stack.button(others.kind(Kind::Plain), room);
    }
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
                Step::Copying => "가져오는 중".to_owned(),
                Step::Opening => "모델 여는 중".to_owned(),
                Step::Splitting => "화자 나누는 중".to_owned(),
                _ if file.dividing => format!("화자 나누는 중 {}%", file.percent()),
                Step::Writing | Step::Resting => format!("받아쓰는 중 {}%", file.percent()),
            };
            (name, Act::Own("file", file.record))
        }
        None => ("파일 받아쓰기".to_owned(), Act::Do(Order::Ask(Command::PickFile))),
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
    let top = stack.y + height + room.dp(S2);
    stack.items.push(button.place((stack.left, top), None, room));
    stack.y += room.dp(S2) + tall;
}

/// 기록을 남기지 않는 설정에서 방금 받아쓴 음성 파일. 목록에 없어 여기에서만 다시 연다.
fn unlisted(state: &State, stack: &mut Stack, room: &mut Room) {
    let Some(id) = state.unkept else { return };
    stack.space(32.0, room);
    stack.button(Button::new(Id::one("unkept"), "방금 받아쓴 파일 보기", Act::Own("file", id)), room);
}

/// 아직 받아쓴 것이 없을 때의 안내.
fn invite(stack: &mut Stack, room: &mut Room) {
    stack.words(Id("title", 0), "마이크를 누르고", TITLE, room.colors.ink, room);
    stack.words(Id("title", 1), "말해 보세요", TITLE, room.colors.ink, room);
}

/// 막대마다 요일. 글자가 커서 서로 닿으면 오늘부터 거꾸로 며칠씩 건너뛴다.
fn weekdays(today: i64, stack: &mut Stack, room: &mut Room) {
    let (column, step) = Bars::columns(stack.width, room);
    let names: Vec<_> =
        (0..DAYS as i64).map(|i| Words::single(weekday(today - DAYS as i64 + 1 + i), CAPTION, room)).collect();
    let widest = names.iter().map(Words::width).fold(0.0, f32::max);
    let every = ((widest / step).ceil() as usize).max(1);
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
fn weekday(day: i64) -> &'static str {
    ["일", "월", "화", "수", "목", "금", "토"][(day + 4).rem_euclid(7) as usize]
}

/// 사용 중인 모델과 그 모델의 측정값. 누르면 모델 목록이 열린다.
fn model(state: &State, stack: &mut Stack, room: &mut Room) {
    let colors = room.colors;
    let (kind, name, device, notes, note_color) = match &state.engine {
        Engine::Ready(ready) => {
            let mut notes = vec![format!("로드 {}", fmt::seconds(ready.load_ms))];
            if state.total_audio_ms > 0 {
                notes.push(format!("RTFx {}", fmt::speed(state.total_audio_ms, state.total_wall_ms)));
            }
            if state.memory_bytes > 0 {
                notes.push(format!("메모리 {}", fmt::bytes(state.memory_bytes)));
            }
            (0, ready.model.name, Some(ready.device), notes, colors.ink_2)
        }
        Engine::Loading { model, checking } => {
            let note = if *checking { "NPU 검증 중" } else { "여는 중" };
            (1, model.name, None, vec![note.to_owned()], colors.ink_2)
        }
        Engine::Failed(reason) => (2, "모델을 열지 못했습니다", None, vec![reason.clone()], colors.danger),
        Engine::NoModel => return,
    };
    let (pad_x, pad_y, gap, icon) = (room.dp(S4), room.dp(S3), room.dp(S2), room.dp(ICON_S));
    let inner = stack.width - pad_x * 2.0 - icon - room.dp(S2);
    let title = Words::new(name, if kind == 2 { BODY } else { HEAD }, inner, room);
    let badge = device.map(|device| tag(Id::one("device"), device.label(), device == Device::Npu, (0.0, 0.0), room));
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
            // 왼쪽을 가리키는 아이콘을 반 바퀴 돌린다.
            painter.icon(Icon::Left, (end + room.dp(S1) - icon / 2.0, middle), icon, 180.0, colors.ink_3);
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
    stack.space(32.0, room);
    let ink: Color = room.colors.ink;
    let title = text(Id::one("recent"), "최근 기록", (stack.left, stack.y), HEAD, ink, room);
    stack.y += title.rect.h + room.dp(S2);
    stack.items.push(title.node(Role::Heading, "최근 기록"));
    let count = data.records.len().min(RECENT);
    for (i, summary) in data.records[..count].iter().enumerate() {
        let row = record_row(summary, (stack.left, stack.y, stack.width), i + 1 < count, data, room);
        stack.y += row.rect.h;
        stack.items.push(row);
    }
}

#[cfg(test)]
mod tests;
