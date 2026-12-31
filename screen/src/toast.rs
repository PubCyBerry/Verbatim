//! 화면에 잠깐 보이는 알림. 창이 열려 있어도 보이도록 맨 위에 놓는다. 옆으로 밀어 치울 수 있다.

use std::time::Duration;
use verbatim_core::tokens::{HAIR, ROUND_L, S3, S4, S5, S8, TALL_BUTTON};

use verbatim_core::{
    haptic::Haptic,
    ipc::Command,
    paint::{Pose, Rect},
    spring::{GLIDE, Place, throw},
};

use crate::{
    data::Data,
    dock,
    item::{Act, Drag, Enter, Grab, Id, Item, Look, Node, Order, Press, Role},
    page::{Page, Plan, Room},
    stage::Time,
    widgets::{LABEL, REACH, Side, Words},
};

/// 알림을 보여 주는 시간.
const STAY: Duration = Duration::from_secs(4);

/// 손을 뗀 뒤 멈출 자리가 이보다 멀면 치운다(dp).
const AWAY: f32 = 96.0;

/// 화면의 양옆에서 떨어진 폭, 가장 넓은 폭, 가장 낮은 높이(dp).
const SIDE: f32 = S5;
const WIDEST: f32 = 440.0;
const LOWEST: f32 = TALL_BUTTON;

/// 막대와의 사이와, 창이 열려 있을 때 위쪽 끝에서 떨어진 폭(dp).
const ABOVE: f32 = S8;
const BELOW_TOP: f32 = S4;

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    /// 있으면 버튼([`Command::notice_label`])을 함께 보여 주고, 누르면 이것을 앱에 시킨다.
    pub undo: Option<Command>,
}

#[derive(Default)]
pub struct Toast {
    notice: Option<Notice>,
    /// 창이 열려 있는지 여부. 창의 버튼은 아래쪽에 있으므로 그때는 위에 놓는다. 화면이 채운다.
    pub over_window: bool,
    /// 이때 치운다. 끌고 있는 동안에는 치우지 않는다.
    until: Option<Time>,
    /// 손가락이 옆으로 옮긴 거리.
    pulled: f32,
    /// 치우는 선을 넘었는지 여부.
    past: bool,
    /// 치워서 화면 밖으로 가는 방향.
    sent: Option<f32>,
    /// 1 dp의 px.
    density: f32,
}

const CARD: Id = Id::one("notice");

impl Toast {
    pub fn show(&mut self, notice: Notice, now: Time) {
        (self.notice, self.until) = (Some(notice), Some(now + STAY));
        (self.pulled, self.sent) = (0.0, None);
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    fn clear(&mut self) {
        (self.notice, self.until, self.sent, self.pulled) = (None, None, None, 0.0);
    }
}

impl Page for Toast {
    fn lay(&mut self, _: &Data, room: &mut Room) -> Plan {
        self.density = room.density;
        let Some(notice) = &self.notice else { return Plan::default() };
        let colors = room.colors;
        let width = (room.width - room.insets[1] - room.insets[3] - 2.0 * room.dp(SIDE)).min(room.dp(WIDEST));
        let left = (room.insets[3] + (room.width - room.insets[1] - room.insets[3] - width) / 2.0).round();
        let (start, end, pad) = (room.dp(S5), room.dp(S4), room.dp(S3));
        let undo = notice.undo.as_ref().map(|undo| Words::single(undo.notice_label(), LABEL, room));
        let taken = undo.as_ref().map_or(0.0, |undo| undo.width() + room.dp(S4));
        let words = Words::new(&notice.text, LABEL, width - start - end - taken, room);
        let height = (words.height() + 2.0 * pad).max(room.dp(LOWEST));
        let top = if self.over_window {
            room.insets[0] + room.dp(BELOW_TOP)
        } else {
            room.height - room.insets[2] - room.dp(dock::TALL + ABOVE) - height
        };
        let x = self.sent.map_or(self.pulled, |side| side * (room.width + width) / 2.0);
        // 멀리 밀수록 흐려진다.
        let alpha = (1.0 - self.pulled.abs() / room.dp(AWAY * 2.5)).clamp(0.0, 1.0);
        let faded = |look: Look| {
            if alpha == 1.0 {
                return look;
            }
            let pose = Pose { alpha, ..Pose::default() };
            Look::paint(|painter| painter.posed(pose, None, &mut |painter| look.draw(Time::ZERO, painter)))
        };
        let enter = Enter::Pop((left + width / 2.0, top + height / 2.0));
        let look = Look::paint(|painter| {
            painter.fill(Rect::new(0.0, 0.0, width, height), room.dp(ROUND_L).min(height / 2.0), colors.ink);
            words.draw(painter, (start, (height - words.height()) / 2.0), words.width(), Side::Start, colors.on_ink);
        });
        let mut card = Item::new(CARD, Rect::new(left + x, top, width, height), faded(look)).pinned();
        (card.enter, card.solid, card.grab) = (enter, true, Grab::Across);
        card.node = Some(Node { live: true, ..Node::new(Role::Text, notice.text.clone()) });
        let mut items = vec![card];
        if let Some(undo) = undo {
            let (wide, tall) = (undo.width() + 2.0 * end, height.max(room.dp(REACH)));
            let (y, thin) = ((tall - undo.height()) / 2.0, room.dp(HAIR).max(1.0));
            let look = Look::paint(|painter| {
                undo.draw(painter, (end, y), undo.width(), Side::Start, colors.on_ink);
                let line = Rect::new(end, y + undo.height(), undo.width(), thin);
                painter.fill(line, 0.0, colors.on_ink);
            });
            let rect = Rect::new(left + x + width - wide, top + (height - tall) / 2.0, wide, tall);
            let item = Item::new(Id::one("undo"), rect, faded(look)).pinned().act(Act::Own("undo", 0), Press::Small);
            let label = notice.undo.as_ref().map_or("", Command::notice_label);
            items.push(item.node(Role::Button, label).on(CARD));
        }
        Plan { items, wake: self.until, ..Plan::default() }
    }

    fn act(&mut self, name: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        if name != "undo" {
            return Vec::new();
        }
        let undo = self.notice.take().and_then(|notice| notice.undo);
        self.clear();
        undo.map(|undo| Act::Do(Order::Ask(undo))).into_iter().collect()
    }

    fn woke(&mut self, _: &Data, _: Time) -> Vec<Act> {
        self.clear();
        Vec::new()
    }

    fn dragged(&mut self, _: Id, drag: Drag, _: &Data, now: Time) -> Vec<Act> {
        self.pulled = drag.by.0;
        let away = AWAY * self.density;
        if drag.ended {
            let end = throw(Place { at: self.pulled, velocity: drag.velocity.0 });
            self.past = false;
            if end.abs() > away {
                // 화면 밖으로 나간 뒤에 없앤다.
                (self.sent, self.until) = (Some(end.signum()), Some(now + GLIDE.duration()));
            } else {
                (self.pulled, self.until) = (0.0, Some(now + STAY));
            }
            return Vec::new();
        }
        // 손에 잡혀 있는 동안에는 저절로 사라지지 않는다.
        self.until = None;
        let past = self.pulled.abs() > away;
        let crossed = std::mem::replace(&mut self.past, past) != past;
        crossed.then_some(Act::Do(Order::Feel(Haptic::Threshold))).into_iter().collect()
    }
}
