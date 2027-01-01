//! 되돌릴 수 없는 일이나 권한이 필요한 일을 하기 전에 묻는 대화 상자.

use verbatim_core::tokens::{ROUND_L, S2, S5, S6};
use verbatim_core::{
    fmt,
    haptic::Haptic,
    ipc::{Command, Event},
    paint::Rect,
    say::{self, terms},
    settings::Change,
};

use super::{HEAD, scrim};
use crate::{
    data::Data,
    item::{Act, Enter, Id, Item, Look, Order, Role},
    page::{Page, Plan, Room, Window},
    stage::Time,
    widgets::{Button, Kind, LABEL, Side, Words},
};

const CARD: Id = Id::one("card");

/// 상자의 가장 넓은 폭, 화면의 양옆에 남기는 폭, 모서리의 반지름(dp).
const WIDEST: f32 = 400.0;
const LEFT_OVER: f32 = S6;
const RADIUS: f32 = ROUND_L;

/// 안쪽의 여백(dp). 아래는 조금 좁다.
const PAD: f32 = S6;
const PAD_BELOW: f32 = S5;

pub struct Confirm {
    title: String,
    text: String,
    action: &'static str,
    command: Command,
    /// "취소"의 자리에 두는 다른 답. 창의 바깥을 누르거나 뒤로 가면 아무것도 하지 않는다.
    other: Option<(&'static str, Command)>,
    /// 하겠다고 답했는지 여부.
    agreed: bool,
    /// 듣고 있던 글을 버릴지 묻는지 여부.
    discards: bool,
}

impl Confirm {
    /// 묻는 창이 아니면 받아쓴 글을 버릴지 묻는다.
    pub fn new(window: Window, data: &Data) -> Self {
        let mut other = None;
        let (title, text, action, command) = match window {
            Window::Ended => (
                say::common::ask_to_stop().to_owned(),
                data.stops_note().unwrap_or_default(),
                say::sheets::finish(),
                Command::Stop,
            ),
            Window::Trim(record) => {
                let (title, text) = match data.cut(record) {
                    Some((from, long)) => (say::sheets::trim_title(&long), say::sheets::trim_text(&from)),
                    None => (say::sheets::trim_rest_title().to_owned(), String::new()),
                };
                (title, text, terms::delete(), Command::TrimRecord(record))
            }
            Window::ClearRecords => (
                say::sheets::clear_title().to_owned(),
                say::sheets::clear_text().to_owned(),
                say::settings::delete_all(),
                Command::ClearRecords,
            ),
            Window::ForgetWords => (
                say::common::delete_learned_title().to_owned(),
                say::sheets::forget_text().to_owned(),
                terms::delete(),
                Command::ForgetWords,
            ),
            Window::Shorten(keep) => {
                let (title, text) =
                    data.asking(keep).unwrap_or_else(|| (say::common::delete_older_title().to_owned(), String::new()));
                (title, text, terms::delete(), Command::Change(Change::Keep(keep)))
            }
            Window::AllowNotifications(why) => (
                say::app::ask_notifications().to_owned(),
                why.text().to_owned(),
                say::sheets::allow(),
                Command::AllowNotifications,
            ),
            Window::CostsData(fetch) => {
                other = Some((say::common::download_now(), Command::DownloadOver { fetch, free_only: false }));
                (
                    say::common::ask_mobile_data().to_owned(),
                    say::common::uses_data(&fmt::bytes(fetch.bytes)),
                    say::common::on_wifi(),
                    Command::DownloadOver { fetch, free_only: true },
                )
            }
            Window::DeleteModel(model) => {
                let text = data.state.delete_note(model);
                (say::sheets::delete_model_title(&model.title()), text, terms::delete(), Command::Delete(model))
            }
            Window::DeleteNpu(model) => {
                let text = data.state.delete_npu_note(model);
                (say::sheets::delete_npu_title().to_owned(), text, terms::delete(), Command::DeleteNpu(model))
            }
            _ => {
                let (title, text) = data.state.discarding(&data.segments).unwrap_or((say::models::discard_title(), ""));
                (title.to_owned(), text.to_owned(), terms::discard(), Command::Discard)
            }
        };
        let discards = command == Command::Discard && data.state.recording;
        Self { title, text, action, command, other, agreed: false, discards }
    }
}

/// 어느 폭에서의 창의 크기와, 버튼 둘의 폭과 창의 위에서 잰 자리.
struct Card {
    width: f32,
    height: f32,
    title: Words,
    text: Option<Words>,
    widths: [f32; 2],
    tops: [f32; 2],
}

impl Card {
    fn new(asked: &Confirm, width: f32, cancel: &Button, confirm: &Button, room: &mut Room) -> Self {
        let (pad, gap) = (room.dp(PAD), room.dp(S2));
        let inner = width - pad * 2.0;
        let title = Words::new(&asked.title, HEAD, inner, room);
        let text = (!asked.text.is_empty()).then(|| Words::new(&asked.text, LABEL, inner, room));
        let top = pad + title.height() + text.as_ref().map_or(0.0, |text| gap + text.height()) + room.dp(S6);
        let ((least, tall), wide) = (cancel.size(room), confirm.size(room).0);
        let half = ((inner - gap) / 2.0).floor();
        // 똑같이 나누면 글이 잘리면 글에 맞춰 나누고, 그래도 들어가지 않으면 위아래로 놓는다.
        let (widths, below, high) = if least.max(wide) <= half {
            ([half, half], 0.0, tall)
        } else if least + gap + wide <= inner {
            ([inner - gap - wide, wide], 0.0, tall)
        } else {
            ([inner, inner], cancel.height(inner, room) + gap, confirm.height(inner, room))
        };
        let height = top + below + high + room.dp(PAD_BELOW);
        Self { width, height, title, text, widths, tops: [top, top + below] }
    }
}

impl Page for Confirm {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        // 묻는 동안 전화가 오면 멈출 때가 밀린다. 답해서 닫히는 동안에는 적혀 있던 때를 그대로 둔다.
        if let Some(note) = data.stops_note().filter(|_| self.command == Command::Stop) {
            self.text = note;
        }
        let (refusal, refuse) = match &self.other {
            Some((name, _)) => (*name, Act::Own("other", 0)),
            None if self.command == Command::Stop => (say::sheets::keep_recording(), Act::Back),
            None => (terms::cancel(), Act::Back),
        };
        let cancel = Button::new(Id::one("cancel"), refusal, refuse);
        let confirm = Button::new(Id::one("confirm"), self.action, Act::Own("confirm", 0)).kind(Kind::Primary);
        let [above, right, below, left] = room.insets;
        let beside = room.dp(LEFT_OVER).max(left).max(right) * 2.0;
        let mut card = Card::new(self, room.dp(WIDEST).min(room.width - beside), &cancel, &confirm, room);
        // 가로 화면에서 글자를 키우면 버튼이 화면 아래로 나간다. 넓혀서 줄을 줄인다.
        if card.height > room.height - above - below {
            card = Card::new(self, room.width - beside, &cancel, &confirm, room);
        }
        // 그래도 넘치면 버튼은 화면 안에 두고 글만 밀어서 읽게 한다.
        let hidden = (card.height - (room.height - above - below)).max(0.0);
        card.height -= hidden;
        card.tops = card.tops.map(|top| top - hidden);
        let Card { width, height, title, text, .. } = card;
        let (pad, gap, inner) = (room.dp(PAD), room.dp(S2), width - room.dp(PAD) * 2.0);
        let middle = above + (room.height - above - below - height) / 2.0;
        let corner = (((room.width - width) / 2.0).round(), ((room.height - height) / 2.0).round().max(0.0));
        let corner = (corner.0, if hidden > 0.0 { middle } else { corner.1 });

        let (radius, colors) = (room.dp(RADIUS), room.colors);
        let back = Look::paint(|painter| painter.fill(Rect::new(0.0, 0.0, width, height), radius, colors.raised));
        let back = Item::new(CARD, Rect::new(corner.0, corner.1, width, height), back);
        let look = Look::paint(|painter| {
            title.draw(painter, (0.0, 0.0), inner, Side::Start, colors.ink);
            if let Some(text) = &text {
                text.draw(painter, (0.0, title.height() + gap), inner, Side::Start, colors.ink_2);
            }
        });
        let said = if self.text.is_empty() { self.title.clone() } else { format!("{} {}", self.title, self.text) };
        let tall = title.height() + text.as_ref().map_or(0.0, |text| gap + text.height());
        let words = Item::new(Id::one("words"), Rect::new(corner.0 + pad, corner.1 + pad, inner, tall), look);
        let words = Item { pinned: hidden == 0.0, ..words.node(Role::Text, said) };
        let left = corner.0 + pad;
        let [cancel_top, confirm_top] = card.tops.map(|top| corner.1 + top);
        let [cancel_width, confirm_width] = card.widths;
        let mut items = vec![
            Item { solid: true, ..back.pinned() },
            words,
            cancel.place((left, cancel_top), Some(cancel_width), room).pinned(),
            confirm.place((left + inner - confirm_width, confirm_top), Some(confirm_width), room).pinned(),
        ];
        items[0].enter = Enter::Pop((corner.0 + width / 2.0, corner.1 + height / 2.0));
        items = items.into_iter().map(|item| item.on(CARD)).collect();
        items.insert(0, scrim(room, 1.0));
        let seen = Rect::new(corner.0, corner.1 + pad / 2.0, width, cancel_top - corner.1 - pad);
        Plan {
            items,
            height: room.height + hidden,
            clip: (hidden > 0.0).then_some(seen),
            name: self.title.clone(),
            ..Plan::default()
        }
    }

    fn leaving(&self, data: &Data) -> Option<Command> {
        // 알림에서 답했거나 이미 멈췄으면 묻는 것이 없다.
        let asks = self.command == Command::Stop && data.state.asks_end.is_some();
        (asks && !self.agreed).then_some(Command::GoOn)
    }

    fn act(&mut self, name: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        self.agreed = true;
        if let Some((_, other)) = &self.other {
            let answer = if name == "other" { other } else { &self.command };
            return vec![Act::Back, Act::Do(Order::Ask(answer.clone()))];
        }
        let ask = Act::Do(Order::Ask(self.command.clone()));
        let feel = if self.command == Command::Stop { Haptic::Done } else { Haptic::Discard };
        let mut acts = vec![Act::Back, Act::Do(Order::Feel(feel)), ask];
        acts.extend((self.command == Command::Discard).then_some(Act::Drop));
        acts
    }

    fn changed(&mut self, _: &Event, data: &Data, _: Time) -> Vec<Act> {
        // 알림에서 답했거나 다시 말하기 시작했다.
        if self.command == Command::Stop && data.state.asks_end.is_none() {
            return vec![Act::Back];
        }
        // 묻는 동안 듣기가 끝나면 글이 이미 저장되므로 버릴 것이 없다.
        if self.discards && !data.state.recording { vec![Act::Back] } else { Vec::new() }
    }
}
