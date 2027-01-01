//! 기록의 "더 보기"를 누르면 열리는 패널의 내용. 기록 하나를 통째로 바꾸는 일을 모아 둔다.

use verbatim_core::tokens::{HAIR, ICON_M, S3, TALL_ROW};
use verbatim_core::{
    catalog::DIARIZER,
    haptic::Haptic,
    ipc::Command,
    paint::{Icon, Rect},
    prose::{self, full_text},
    record::{Source, speaker_name},
    refine::Rules,
    say::{self, terms},
    send::Parcel,
    speaker::Cast,
    state::SegmentState,
    tidy,
};

use super::{Body, again};
use crate::{
    data::Data,
    item::{Act, Id, Item, Look, Order, Press, Role},
    page::{Room, Window},
    stage::Time,
    widgets::{BODY, CAPTION, OUT, Side, Stack, Words},
};

/// 뒷부분이 이보다 길면(ms) 자르기 전에 묻는다.
const LONG: u64 = 5 * 60_000;

/// 한 사람만 말한 것으로 나온 녹음이 이보다 길면(ms) 화자를 다시 나눠 볼 수 있게 한다.
const ALONE: u64 = 60_000;

pub struct More {
    record: u64,
    /// 기록을 열지 않고 목록에서 길게 눌렀는지 여부.
    listed: bool,
}

impl More {
    pub fn new(record: u64) -> Self {
        Self { record, listed: false }
    }

    pub fn listed(record: u64) -> Self {
        Self { record, listed: true }
    }
}

impl Body for More {
    fn title(&self, _: &Data) -> String {
        say::sheets::this_record().to_owned()
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let mut stack = Stack::within(width);
        let mut lines = Vec::new();
        // 음성 키보드의 글은 입력란에 이미 넣은 글과 같아야 하므로 다시 정리하지 않는다.
        let written = !data.source(self.record).0.is_empty();
        if !self.listed && written && data.kind(self.record) == Source::App {
            let note = if data.state.settings.rules() == Rules::NONE {
                say::sheets::tidy_by_dictionary()
            } else {
                say::sheets::tidy_by_both()
            };
            lines.push(("tidy", Icon::Tidy, terms::tidy_again(), note));
        }
        // 글을 보면서 할 일은 기록을 연 뒤에 한다.
        if !self.listed && written {
            lines.push(("same", Icon::Search, terms::find_same(), say::sheets::find_same_note()));
        }
        if !self.listed && tidy::can_undo(data.source(self.record).0) {
            lines.push(("untidy", Icon::Undo, say::sheets::untidy(), say::sheets::untidy_note()));
        }
        if !self.listed && again::possible(self.record, data) {
            let note = match written {
                true => say::sheets::transcribe_recording_note(),
                false => say::sheets::transcribe_recording_fills(),
            };
            lines.push(("again", Icon::Mic, say::sheets::transcribe_recording(), note));
        }
        if !self.listed && divides(self.record, data) {
            let note = say::sheets::divide_note();
            lines.push(("divide", Icon::People, terms::divide_again(), note));
        }
        if !self.listed && data.record.as_ref().is_some_and(|r| r.id == self.record && r.divided.is_some()) {
            let note = say::sheets::undivide_note();
            lines.push(("undivide", Icon::Undo, say::sheets::undivide(), note));
        }
        if !letter(self.record, data).is_empty() {
            if self.listed {
                lines.push(("copy", Icon::Copy, say::sheets::copy_text(), ""));
            }
            lines.push(("send-text", Icon::Share, say::sheets::share_text(), say::sheets::share_text_note()));
        }
        if data.tape_ms(self.record) > 0 {
            lines.push((
                "send-sound",
                Icon::Share,
                say::sheets::share_recording(),
                say::sheets::share_recording_note(),
            ));
        }
        if data.state.trimmed == Some(self.record) {
            lines.push(("untrim", Icon::Undo, say::sheets::untrim(), ""));
        }
        let cut = data.cut(self.record).map(|(from, long)| say::sheets::trim_note(&from, &long));
        if let Some(note) = &cut {
            lines.push(("trim", Icon::Recent, say::sheets::trim(), note));
        }
        lines.push(("delete", Icon::Trash, say::sheets::delete_record(), ""));
        let last = lines.len() - 1;
        for (i, (key, icon, name, note)) in lines.into_iter().enumerate() {
            line(key, icon, (name, note), i < last, &mut stack, room);
        }
        (stack.items, stack.y)
    }

    fn act(&mut self, name: &'static str, _: u64, data: &Data, _: Time) -> Vec<Act> {
        let record = self.record;
        match name {
            // 끝나면 앱이 몇 곳이 달라졌는지 알린다.
            "tidy" => {
                vec![Act::Do(Order::Feel(Haptic::Tick)), Act::Do(Order::Ask(Command::TidyRecord(record))), Act::Back]
            }
            // 찾으면 앱의 답을 받아 창을 연다.
            "same" => vec![Act::Do(Order::Ask(Command::FindSpellings(record))), Act::Back],
            "untidy" => {
                vec![Act::Do(Order::Feel(Haptic::Tick)), Act::Do(Order::Ask(Command::UndoTidy(record))), Act::Back]
            }
            // 오래 걸린다. 진행은 기록의 위에 보인다.
            "divide" if data.state.importing.is_some() => {
                let text = say::sheets::wait_for_file().to_owned();
                vec![Act::Back, Act::Notice { text, undo: None }]
            }
            "divide" => {
                vec![Act::Do(Order::Feel(Haptic::Tick)), Act::Do(Order::Ask(Command::DivideAgain(record))), Act::Back]
            }
            "undivide" => {
                vec![Act::Do(Order::Feel(Haptic::Tick)), Act::Do(Order::Ask(Command::UndoDivide(record))), Act::Back]
            }
            "again" => std::iter::once(Act::Back).chain(again::ask(record, data)).collect(),
            "copy" => {
                let (segments, names) = data.source(record);
                let text = full_text(segments, &Cast::of(segments), |speaker| speaker_name(names, speaker));
                vec![
                    Act::Do(Order::Copy(text)),
                    Act::Back,
                    Act::Notice { text: say::records::copied_all().to_owned(), undo: None },
                    Act::Do(Order::Feel(Haptic::Tick)),
                ]
            }
            "send-text" => {
                let parcel = Parcel::Text { name: data.heading(record).0, text: letter(record, data) };
                vec![Act::Do(Order::Ask(Command::Send(parcel))), Act::Back]
            }
            "send-sound" => {
                let parcel = Parcel::Sound { record, name: data.heading(record).0 };
                vec![Act::Do(Order::Ask(Command::Send(parcel))), Act::Back]
            }
            "untrim" => {
                vec![Act::Do(Order::Feel(Haptic::Tick)), Act::Do(Order::Ask(Command::UndoTrim(record))), Act::Back]
            }
            "trim" if data.cut_at(record).is_some_and(|(_, ms)| ms > LONG) => {
                vec![Act::Back, Act::Show(Window::Trim(record))]
            }
            // 자르면 앱의 답을 받아 알린다.
            "trim" => {
                vec![Act::Do(Order::Feel(Haptic::Tick)), Act::Do(Order::Ask(Command::TrimRecord(record))), Act::Back]
            }
            "delete" => {
                // 받아쓴 글이 하나도 없고 목록에도 없으면 되돌릴 것이 없다.
                let written = data.source(record).0.iter().any(|segment| segment.state == SegmentState::Done)
                    || data.records.iter().any(|summary| summary.id == record);
                let mut acts = vec![
                    Act::Back,
                    Act::Do(Order::Ask(Command::DeleteRecord(record))),
                    Act::Notice {
                        text: say::sheets::record_deleted().to_owned(),
                        undo: written.then_some(Command::RestoreRecord),
                    },
                    Act::Do(Order::Feel(Haptic::Discard)),
                ];
                // 목록에서 지우면 떠날 페이지가 없다.
                acts.extend((!self.listed).then_some(Act::Drop));
                acts
            }
            _ => Vec::new(),
        }
    }
}

/// 화자를 다시 나눌 수 있는 기록인지 여부. 녹음이 있고 화자 구분 모델이 있어야 한다. 한 사람만 말한 것으로 나온
/// 짧은 메모에는 권하지 않는다. 긴 녹음은 두 사람이 한 사람으로 합쳐졌을 수 있다.
fn divides(record: u64, data: &Data) -> bool {
    let (segments, _) = data.source(record);
    let known = segments.iter().any(|segment| !segment.heard().is_empty());
    let one = known && Cast::of(segments).is_empty();
    let tape_ms = data.tape_ms(record);
    !segments.is_empty() && tape_ms > 0 && data.state.model(DIARIZER).file.installed && (!one || tape_ms > ALONE)
}

/// 다른 앱으로 보내는 글. 받아쓴 글이 없으면 비어 있다.
fn letter(record: u64, data: &Data) -> String {
    let (segments, names) = data.source(record);
    if segments.iter().all(|segment| segment.text.trim().is_empty()) {
        return String::new();
    }
    prose::letter(&data.heading(record).1, segments, &Cast::of(segments), |speaker| speaker_name(names, speaker))
}

/// 누르면 바로 하는 일. 이름의 아래에 무엇을 하는지 적는다.
fn line(key: &'static str, icon: Icon, (name, note): (&str, &str), lined: bool, stack: &mut Stack, room: &mut Room) {
    let (glyph, gap, out, colors) = (room.dp(ICON_M), room.dp(S3), room.dp(OUT), room.colors);
    let (width, left) = (stack.width, glyph + gap);
    let title = Words::new(name, BODY, width - left, room);
    let below = (!note.is_empty()).then(|| Words::new(note, CAPTION, width - left, room));
    let text = title.height() + below.as_ref().map_or(0.0, Words::height);
    let thin = room.dp(HAIR).max(1.0);
    let inner = room.dp(TALL_ROW).max(text + room.dp(S3) * 2.0);
    let height = inner + if lined { thin } else { 0.0 };
    let look = Look::paint(|painter| {
        painter.icon(icon, (out + glyph / 2.0, inner / 2.0), glyph, 0.0, colors.ink_2);
        let top = (inner - text) / 2.0;
        title.draw(painter, (out + left, top), width - left, Side::Start, colors.ink);
        if let Some(below) = &below {
            below.draw(painter, (out + left, top + title.height()), width - left, Side::Start, colors.ink_3);
        }
        if lined {
            painter.fill(Rect::new(out, height - thin, width, thin), 0.0, colors.line);
        }
    });
    let rect = Rect::new(stack.left - out, stack.y, width + out * 2.0, height);
    let label = if note.is_empty() { name.to_owned() } else { format!("{name}, {note}") };
    let item = Item::new(Id::one(key), rect, look).act(Act::Own(key, 0), Press::Wide).node(Role::Button, label);
    stack.items.push(item);
    stack.y += height;
}
