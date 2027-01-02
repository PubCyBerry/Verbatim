//! 페이지 위에 여는 창. 아래에서 올라오는 패널과, 되돌릴 수 없는 일을 묻는 대화 상자가 있다.

pub mod again;
pub mod choices;
mod confirm;
mod fixing;
mod license;
pub mod model;
mod more;
mod name;
mod same;
mod segment;
mod speaker;
#[cfg(test)]
mod tests;

use verbatim_core::tokens::{MOST_PANEL, ROUND_L, S1, S2, S3, S4, S6};
use verbatim_core::{
    haptic::Haptic,
    paint::{Face, Rect, Style},
    say,
    spring::{Place, STRETCH, stretch, throw},
};

use crate::{
    data::Data,
    item::{Act, Drag, Enter, Grab, Id, Item, Look, Order, Role, Selection},
    page::{MARGIN, Page, Plan, Room, Window},
    pages::{dictionary::WordForm, people::PersonForm, phrases::PhraseForm},
    stage::Time,
    veil::veil,
    widgets::{Side, Words},
};

pub use speaker::Spoken;

const HEAD: Face = Face::new(Style::Head);

/// 손을 뗀 뒤 멈출 자리가 패널 높이의 이 비율보다 아래면 닫는다.
const CLOSE_AT: f32 = 0.33;

/// 패널의 위 모서리의 반지름(dp).
const RADIUS: f32 = ROUND_L;

/// 손잡이가 놓이는 높이, 제목의 위와 내용의 아래에 비우는 높이, 화면의 위에 남기는 높이(dp).
const GRIP: f32 = 36.0;
const HANDLE: f32 = ROUND_L;
const ABOVE: f32 = S2;
const BELOW: f32 = S6;
const LEFT_OVER: f32 = S4;

/// 늘 보이는 버튼의 위에 비우는 높이(dp)와, 그런 버튼이 있는 창의 가장 큰 높이. 화면의 높이에 대한 비율이다.
const ABOVE_FOOT: f32 = S4;
const TALLEST: f32 = 0.75;

const PANEL: Id = Id::one("panel");
const SCRIM: Id = Id::one("scrim");

/// `window`를 연다. 창은 페이지처럼 화면 전체에 배치하고, 뒤를 어둡게 하는 면도 항목으로 적는다.
pub fn open(window: Window, data: &Data) -> Box<dyn Page> {
    let body: Box<dyn Body> = match window {
        Window::Segment { record, segment } => Box::new(segment::Detail::new(record, segment)),
        Window::SpeakerName { record, speaker } => Box::new(name::Naming::new(record, speaker, data)),
        Window::Speaker { record, place } => Box::new(speaker::Moving::new(record, place, data)),
        Window::More(record) => Box::new(more::More::new(record)),
        Window::Listed(record) => Box::new(more::More::listed(record)),
        Window::Again(record) => Box::new(again::Again::new(record)),
        Window::Fix(chosen) => Box::new(fixing::Fixing::new(chosen, data)),
        Window::Same { record, groups } => Box::new(same::Same::new(record, groups)),
        Window::Alike(offer) => Box::new(fixing::Similar::new(*offer)),
        Window::Word(word) => Box::new(WordForm::new(word, data)),
        Window::Phrase(call) => Box::new(PhraseForm::new(call, data)),
        Window::Person(name) => Box::new(PersonForm::new(name)),
        Window::Language => Box::new(choices::language()),
        Window::Locale => Box::new(choices::locale()),
        Window::Split => Box::new(choices::split()),
        Window::Keep => Box::new(choices::keep()),
        Window::Ending => Box::new(choices::ending()),
        Window::Appearance => Box::new(choices::appearance()),
        Window::Hangul => Box::new(choices::hangul()),
        Window::Pace => Box::new(choices::pace()),
        Window::Switch => Box::new(choices::switch()),
        Window::License => Box::new(license::License),
        Window::Model(model) => Box::new(model::Detail::new(model)),
        Window::Discard
        | Window::Ended
        | Window::Trim(_)
        | Window::ClearRecords
        | Window::ForgetWords
        | Window::Shorten(_)
        | Window::CostsData(_)
        | Window::AllowNotifications(_)
        | Window::DeleteModel(_)
        | Window::DeleteNpu(_) => {
            return Box::new(confirm::Confirm::new(window, data));
        }
    };
    Box::new(Panel { body, pulled: 0.0, past: false, height: 0.0, density: 1.0, selecting: None })
}

/// 패널의 내용.
trait Body {
    fn title(&self, data: &Data) -> String;

    /// 폭이 `width`인 자리의 (0, 0)에서 배치한 항목과 전체의 높이. 제목 바로 아래에서 시작한다.
    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32);

    /// 내용이 길어 스크롤되어도 창의 아래에 늘 보이는 항목과 그 높이. (0, 0)에서 배치한다.
    fn foot(&mut self, _width: f32, _room: &mut Room) -> Option<(Vec<Item>, f32)> {
        None
    }

    fn act(&mut self, _name: &'static str, _number: u64, _data: &Data, _now: Time) -> Vec<Act> {
        Vec::new()
    }

    fn typed(&mut self, _field: Id, _text: &str) {}

    fn submitted(&mut self, _field: Id) -> Vec<Act> {
        Vec::new()
    }

    /// `id`를 누르거나 길게 누르려고 한다. [`Page::touched`]와 같다.
    fn touched(&mut self, _id: Id, _at: Option<(f32, f32)>) {}

    /// 길게 눌러 고르기 시작한 글. 자리는 내용의 (0, 0)에서 잰다. 한 번 돌려주면 비운다.
    fn selection(&mut self) -> Option<Selection> {
        None
    }

    /// 전체를 복사할 때의 글.
    fn whole_text(&self, _data: &Data) -> Option<String> {
        None
    }

    /// 이때가 되면 다시 배치한다.
    fn wakes(&self) -> Option<Time> {
        None
    }

    /// 창을 저절로 닫을 때.
    fn closes(&self) -> Option<Time> {
        None
    }
}

/// 아래에서 올라오는 패널. 끌어내려도 닫힌다.
struct Panel {
    body: Box<dyn Body>,
    /// 손가락이 끌어내린 거리(px). 위로 당기면 음수다.
    pulled: f32,
    /// 여기서 손을 떼면 닫히는지 여부.
    past: bool,
    /// 마지막으로 배치한 패널의 높이와 1 dp의 px.
    height: f32,
    density: f32,
    /// 글을 고르는 동안, 고르기 시작한 때의 패널의 폭과 높이.
    selecting: Option<(f32, f32)>,
}

/// 화면을 덮어 뒤를 어둡게 하는 면. 누르면 창을 닫는다.
pub(crate) fn scrim(room: &Room, alpha: f32) -> Item {
    let (rect, color) = (Rect::new(0.0, 0.0, room.width, room.height), room.colors.scrim.fade(alpha));
    let mut item = Item::new(SCRIM, rect, Look::paint(|painter| painter.fill(rect, 0.0, color))).pinned();
    item = item.node(Role::Button, say::sheets::close());
    (item.enter, item.act, item.solid) = (Enter::Fade, Some(Act::Back), true);
    item
}

/// 내비게이션 버튼의 자리를 패널의 색으로 덮고 그 위를 흐려, 스크롤하는 글이 버튼과 겹치지 않게 한다. `panel`은 패널의 자리다.
///
/// 끝까지 스크롤하면 [`BELOW`]만큼 비므로 마지막 줄은 흐려지지 않는다.
///
/// `buttons`는 늘 보이는 버튼의 높이다. 그 자리도 덮는다.
fn foot(panel: Rect, buttons: f32, scrolls: bool, room: &Room) -> Item {
    let (below, color) = (room.dp(BELOW), room.colors.raised);
    let tall = below + buttons + room.insets[2];
    let look = Look::paint(|painter| {
        // 화면 키보드가 열려 있으면 버튼은 키보드의 위에 있다.
        if scrolls && (buttons > 0.0 || !room.typing) {
            painter.shade(Rect::new(0.0, 0.0, panel.w, below), false, color.fade(0.0), color);
            painter.fill(Rect::new(0.0, below, panel.w, tall - below), 0.0, color);
        }
    });
    let rect = Rect::new(panel.x, panel.y.max(room.height - panel.h) + panel.h - tall, panel.w, tall);
    Item::new(Id::one("foot"), rect, look).pinned()
}

impl Page for Panel {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let width = room.width.min(room.dp(MOST_PANEL));
        let left = room.centered(width);
        // 패널이 가려진 곳에 닿을 때만 그만큼 안으로 들인다.
        let covered = |inset: f32, beside: f32| (inset - beside).max(0.0) + room.dp(MARGIN);
        let (inner_left, right) = (covered(room.insets[3], left), covered(room.insets[1], room.width - width - left));
        let inner = width - inner_left - right;

        let name = self.body.title(data);
        let (title, ink) = (Words::new(&name, HEAD, inner, room), room.colors.ink);
        let (body, body_height) = self.body.lay(data, inner, room);
        let (handle, above) = (room.dp(HANDLE), room.dp(ABOVE));
        let foot_items = self.body.foot(inner, room);
        let buttons = foot_items.as_ref().map_or(0.0, |(_, height)| height + room.dp(ABOVE_FOOT));
        let content = handle + above + title.height() + body_height + buttons + room.dp(BELOW) + room.insets[2];
        let most = room.height - room.insets[0] - room.dp(LEFT_OVER);
        let most = if buttons > 0.0 { most.min((room.height * TALLEST).round()) } else { most };
        let height = content.min(most);
        (self.height, self.density) = (height, room.density);
        let top = room.height - height + self.pulled;

        let alpha = 1.0 - (self.pulled / height.max(1.0)).clamp(0.0, 1.0);
        let (radius, colors) = (room.dp(RADIUS), room.colors);
        // 높이가 줄어드는 동안에도, 위로 당겨도 바닥이 드러나지 않게 화면의 아래까지 넉넉히 칠한다.
        let tall = most + room.dp(STRETCH) + radius;
        let bar = Rect::new((width - room.dp(GRIP)) / 2.0, room.dp(S3), room.dp(GRIP), room.dp(S1));
        let look = Look::paint(|painter| {
            painter.fill(Rect::new(0.0, 0.0, width, tall), radius, colors.raised);
            painter.fill(bar, bar.h / 2.0, colors.fill);
        });
        let mut panel = Item::new(PANEL, Rect::new(left, top, width, height), look).pinned();
        panel.bleed = tall - height;
        // 창에서 움직이는 것은 이것 하나다. 나머지는 이 위에 놓여 따라간다.
        (panel.enter, panel.grab, panel.solid) = (Enter::Slide(0.0, height), Grab::Down, true);
        let mut items = vec![scrim(room, alpha), panel];

        let (x, y) = (left + inner_left, top + handle + above);
        let look = Look::paint(|painter| title.draw(painter, (0.0, 0.0), inner, Side::Start, ink));
        let rect = Rect::new(x, y, inner, title.height());
        items.push(Item::new(Id::one("title"), rect, look).node(Role::Heading, &*name));
        let below = y + title.height();
        items.extend(body.into_iter().map(|item| Item { rect: item.rect.shifted(x, below), ..item }));
        items.push(foot(Rect::new(left, top, width, height), buttons, content > most, room));
        if let Some((foot, tall)) = foot_items {
            let at = room.height - room.insets[2] - room.dp(BELOW) - tall + self.pulled;
            items.extend(foot.into_iter().map(|item| Item { rect: item.rect.shifted(x, at), ..item.pinned() }));
        }
        if let Some(mut selection) = self.body.selection() {
            let spots = selection.blocks.iter_mut().flat_map(|block| &mut block.spots);
            spots.for_each(|spot| spot.rect = spot.rect.shifted(x, below - room.top));
            selection.seen = (top + handle, room.height - room.insets[2]);
            selection.veil = Some(veil(colors.raised, colors.accent_soft));
            self.selecting = Some((width, height));
            room.order(Order::Select(Some(selection)));
        } else if self.selecting.take_if(|size| *size != (width, height)).is_some() {
            // 글이 옮겨 가면 시스템이 표시한 자리와 어긋난다.
            room.order(Order::Select(None));
        }
        items = items.into_iter().map(|item| if item.id == SCRIM { item } else { item.on(PANEL) }).collect();

        // 다 보이지 않으면 손잡이 아래에서 내용만 스크롤한다.
        let clip = (content > most).then(|| Rect::new(left, top + handle, width, room.height - top - handle));
        let height = room.height - height + content;
        Plan {
            items,
            height,
            clip,
            wake: [self.body.closes(), self.body.wakes()].into_iter().flatten().min(),
            name,
            ..Plan::default()
        }
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, now: Time) -> Vec<Act> {
        self.body.act(name, number, data, now)
    }

    fn typed(&mut self, field: Id, text: &str, _: &Data) -> Vec<Act> {
        self.body.typed(field, text);
        Vec::new()
    }

    fn submitted(&mut self, field: Id, _: &Data) -> Vec<Act> {
        self.body.submitted(field)
    }

    fn touched(&mut self, id: Id, at: Option<(f32, f32)>) {
        self.body.touched(id, at);
    }

    fn deselected(&mut self) {
        self.selecting = None;
    }

    fn whole_text(&self, data: &Data) -> Option<String> {
        self.body.whole_text(data)
    }

    fn woke(&mut self, _: &Data, now: Time) -> Vec<Act> {
        if self.body.closes().is_some_and(|at| now >= at) { vec![Act::Back] } else { Vec::new() }
    }

    fn dragged(&mut self, id: Id, drag: Drag, _: &Data, _: Time) -> Vec<Act> {
        if id != PANEL {
            return Vec::new();
        }
        let (by, line) = (drag.by.1, self.height * CLOSE_AT);
        if drag.ended {
            self.past = false;
            if throw(Place { at: by, velocity: drag.velocity.1 }) > line {
                return vec![Act::Back];
            }
            self.pulled = 0.0;
            return Vec::new();
        }
        self.pulled = if by < 0.0 { -stretch(-by, STRETCH * self.density) } else { by };
        let past = by > line;
        if past == std::mem::replace(&mut self.past, past) {
            return Vec::new();
        }
        vec![Act::Do(Order::Feel(Haptic::Threshold))]
    }
}

impl Body for WordForm {
    fn title(&self, _: &Data) -> String {
        Self::title(self).to_owned()
    }

    fn lay(&mut self, _: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let (items, height) = Self::lay(self, width, room);
        let above = room.dp(S4);
        (items.into_iter().map(|item| Item { rect: item.rect.shifted(0.0, above), ..item }).collect(), above + height)
    }

    fn act(&mut self, name: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        Self::act(self, name)
    }

    fn typed(&mut self, field: Id, text: &str) {
        Self::typed(self, field, text);
    }

    fn submitted(&mut self, field: Id) -> Vec<Act> {
        Self::submitted(self, field)
    }
}

impl Body for PersonForm {
    fn title(&self, _: &Data) -> String {
        say::sheets::speaker_name().to_owned()
    }

    fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        Self::lay(self, data, width, room)
    }

    fn act(&mut self, name: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        Self::act(self, name)
    }

    fn typed(&mut self, _: Id, text: &str) {
        Self::typed(self, text);
    }

    fn submitted(&mut self, _: Id) -> Vec<Act> {
        Self::submitted(self)
    }
}

impl Body for PhraseForm {
    fn title(&self, _: &Data) -> String {
        Self::title(self).to_owned()
    }

    fn lay(&mut self, _: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let (items, height) = Self::lay(self, width, room);
        let above = room.dp(S4);
        (items.into_iter().map(|item| Item { rect: item.rect.shifted(0.0, above), ..item }).collect(), above + height)
    }

    fn act(&mut self, name: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        Self::act(self, name)
    }

    fn typed(&mut self, field: Id, text: &str) {
        Self::typed(self, field, text);
    }

    fn submitted(&mut self, field: Id) -> Vec<Act> {
        Self::submitted(self, field)
    }
}
