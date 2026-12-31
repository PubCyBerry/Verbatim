//! 되돌릴 수 없는 일이나 권한이 필요한 일을 하기 전에 묻는 대화 상자.

use verbatim_core::tokens::{ROUND_L, S2, S5, S6};
use verbatim_core::{
    haptic::Haptic,
    ipc::{Command, Event},
    paint::Rect,
    say::{attach, common, josa},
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
    /// 하겠다고 답했는지 여부.
    agreed: bool,
    /// 듣고 있던 글을 버릴지 묻는지 여부.
    discards: bool,
}

impl Confirm {
    /// 묻는 창이 아니면 받아쓴 글을 버릴지 묻는다.
    pub fn new(window: Window, data: &Data) -> Self {
        let (title, text, action, command) = match window {
            Window::Ended => {
                ("녹음을 끝낼까요?".to_owned(), data.stops_note().unwrap_or_default(), "끝내기", Command::Stop)
            }
            Window::Trim(record) => {
                let cut = data.cut(record).map(|(from, long)| (from, attach(&long, "을")));
                let (from, long) = cut.unwrap_or_else(|| (String::new(), "뒷부분을".to_owned()));
                let text = if from.is_empty() { from } else { format!("{from} 뒤의 글과 녹음입니다") };
                (format!("{long} 지울까요?"), text, "지우기", Command::TrimRecord(record))
            }
            Window::ClearRecords => (
                "기록을 모두 지울까요?".to_owned(),
                "받아쓴 글과 녹음, 사용량, 배운 낱말을 모두 지웁니다. 되돌릴 수 없습니다.".to_owned(),
                "모두 지우기",
                Command::ClearRecords,
            ),
            Window::ForgetWords => (
                "배운 낱말을 지울까요?".to_owned(),
                "키보드가 제안하려고 배운 낱말과 사전의 배운 말을 모두 지웁니다. 되돌릴 수 없습니다.".to_owned(),
                "지우기",
                Command::ForgetWords,
            ),
            Window::Shorten(keep) => {
                let (title, text) =
                    data.asking(keep).unwrap_or_else(|| ("지난 기록을 지울까요?".to_owned(), String::new()));
                (title, text, "지우기", Command::Change(Change::Keep(keep)))
            }
            Window::AllowImages => (
                "스크린샷을 클립보드에 넣을까요?".to_owned(),
                common::ask_for_images().to_owned(),
                "허용하기",
                Command::AllowImages,
            ),
            Window::DeleteModel(model) => {
                let text = data.state.delete_note(model);
                let title = model.title();
                // "Q4_K_M"은 통째로 읽는 소리를 모르므로 마지막 조각만 본다.
                let tail = title.rsplit([' ', '_']).next().unwrap_or(&title);
                (format!("{title}{} 지울까요?", josa(tail, "을")), text, "지우기", Command::Delete(model))
            }
            Window::DeleteNpu(model) => {
                let text = data.state.delete_npu_note(model);
                ("NPU용 encoder를 지울까요?".to_owned(), text, "지우기", Command::DeleteNpu(model))
            }
            _ => {
                let (title, text) = data.state.discarding(&data.segments).unwrap_or(("받아쓴 글을 버릴까요?", ""));
                (title.to_owned(), text.to_owned(), "버리기", Command::Discard)
            }
        };
        let discards = command == Command::Discard && data.state.recording;
        Self { title, text, action, command, agreed: false, discards }
    }
}

impl Page for Confirm {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        // 묻는 동안 전화가 오면 멈출 때가 밀린다. 답해서 닫히는 동안에는 적혀 있던 때를 그대로 둔다.
        if let Some(note) = data.stops_note().filter(|_| self.command == Command::Stop) {
            self.text = note;
        }
        let width = room.dp(WIDEST).min(room.width - room.dp(LEFT_OVER) * 2.0);
        let (pad, gap) = (room.dp(PAD), room.dp(S2));
        let inner = width - pad * 2.0;
        let title = Words::new(&self.title, HEAD, inner, room);
        let text = (!self.text.is_empty()).then(|| Words::new(&self.text, LABEL, inner, room));
        let refusal = if self.command == Command::Stop { "계속" } else { "취소" };
        let cancel = Button::new(Id::one("cancel"), refusal, Act::Back);
        let confirm = Button::new(Id::one("confirm"), self.action, Act::Own("confirm", 0)).kind(Kind::Primary);
        let words = title.height() + text.as_ref().map_or(0.0, |text| gap + text.height());
        let ((cancel_width, tall), confirm_width) = (cancel.size(room), confirm.size(room).0);
        let half = ((inner - gap) / 2.0).floor();
        // 똑같이 나누면 글이 잘리면 글에 맞춰 나누고, 그래도 들어가지 않으면 위아래로 놓는다.
        let (cancel_width, confirm_width, buttons_height) = if cancel_width.max(confirm_width) <= half {
            (half, half, tall)
        } else if cancel_width + gap + confirm_width <= inner {
            (inner - gap - confirm_width, confirm_width, tall)
        } else {
            (inner, inner, tall * 2.0 + gap)
        };
        let height = pad + words + room.dp(S6) + buttons_height + room.dp(PAD_BELOW);
        let corner = (((room.width - width) / 2.0).round(), ((room.height - height) / 2.0).round().max(0.0));

        let (radius, colors) = (room.dp(RADIUS), room.colors);
        let look = Look::paint(|painter| {
            painter.fill(Rect::new(0.0, 0.0, width, height), radius, colors.raised);
            title.draw(painter, (pad, pad), inner, Side::Start, colors.ink);
            if let Some(text) = &text {
                text.draw(painter, (pad, pad + title.height() + gap), inner, Side::Start, colors.ink_2);
            }
        });
        let said = if self.text.is_empty() { self.title.clone() } else { format!("{} {}", self.title, self.text) };
        let card = Item::new(CARD, Rect::new(corner.0, corner.1, width, height), look);
        let card = Item { solid: true, ..card.node(Role::Text, said) };
        let (left, buttons) = (corner.0 + pad, corner.1 + pad + words + room.dp(S6));
        let mut items = vec![
            card,
            cancel.place((left, buttons), Some(cancel_width), room),
            confirm.place((left + inner - confirm_width, buttons + buttons_height - tall), Some(confirm_width), room),
        ];
        items[0].enter = Enter::Pop((corner.0 + width / 2.0, corner.1 + height / 2.0));
        items = items.into_iter().map(|item| item.pinned().on(CARD)).collect();
        items.insert(0, scrim(room, 1.0));
        Plan { items, height: room.height, name: self.title.clone(), ..Plan::default() }
    }

    fn leaving(&self, data: &Data) -> Option<Command> {
        // 알림에서 답했거나 이미 멈췄으면 묻는 것이 없다.
        let asks = self.command == Command::Stop && data.state.asks_end.is_some();
        (asks && !self.agreed).then_some(Command::GoOn)
    }

    fn act(&mut self, _: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        self.agreed = true;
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
