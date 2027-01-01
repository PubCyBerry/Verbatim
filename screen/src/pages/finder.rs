//! 제목 옆의 검색. 버튼을 누르면 입력란이 제목 위로 펼쳐진다. 기록과 사전이 함께 쓴다.

use std::time::Duration;

use verbatim_core::{
    paint::{Icon, Rect},
    say,
    tokens::{ICON_L, REACH, S2, S4},
};

use crate::{
    item::{Act, Enter, Field, Id, Item, Keys, Look, Role},
    page::Room,
    widgets::{BODY, Side, Stack, Words, icon_button},
};

/// 검색을 누르고 바탕이 글을 적는 자리까지 펼쳐지는 시간.
pub const SPREADS: Duration = Duration::from_millis(170);

#[derive(Default)]
pub struct Finder {
    pub open: bool,
    pub query: String,
}

impl Finder {
    /// 검색 버튼(`Act::Own("search", 0)`)을 눌렀다.
    pub fn toggle(&mut self) {
        *self = Self { open: !self.open, ..Self::default() };
    }

    /// 제목과 검색 버튼. `hint`는 빈 입력란에 적는 글이고, `beside`는 검색 버튼의 왼쪽에 둘 버튼의 그림과 이름, 하는 일이다.
    pub fn head(&self, title: &str, hint: &str, beside: Option<(Icon, &str, Act)>, stack: &mut Stack, room: &mut Room) {
        let (left, width, top) = (stack.left, stack.width, stack.y);
        let button = room.dp(REACH);
        stack.title(title, room);
        let height = stack.y - top;
        if self.open {
            // 입력란이 제목을 덮는다.
            stack.items.pop();
        } else if let Some(title) = stack.items.last_mut() {
            title.enter = Enter::Fade;
        }
        let (wide, start) = (width - room.dp(REACH + S2), room.dp(S4 + ICON_L + S2));
        let middle = top + ((height - button) / 2.0).round();
        if self.open {
            let rect = Rect::new(left + start, top, wide - start - room.dp(S4), height);
            let mut field = Item::new(Id::one("query"), rect, Look::none());
            field.enter = Enter::Fade;
            field.field = Some(Field {
                rect,
                text: self.query.clone(),
                name: hint.to_owned(),
                face: BODY,
                keys: Keys::Search,
                // 찾는 기록과 단축어에 주소나 계좌번호가 있을 수 있다.
                private: true,
                above: 0.0,
                opens: true,
                waits: if room.reduced { Duration::ZERO } else { SPREADS },
            });
            stack.items.push(field.node(Role::Field, hint));
        } else if let Some((icon, name, act)) = beside {
            let at = (left + wide - button, middle);
            let mut item = icon_button(Id::one("beside"), icon, name, at, true, act, room);
            item.enter = Enter::Fade;
            stack.items.push(item);
        }
        let (icon, name) = if self.open {
            (Icon::Close, say::records::close_search())
        } else {
            (Icon::Search, say::records::search())
        };
        let at = (left + width - button, middle);
        stack.items.push(icon_button(Id::one("search"), icon, name, at, true, Act::Own("search", 0), room));
        if self.open {
            // 오른쪽의 버튼에서 왼쪽으로 펼쳐진다. 버튼의 뒤에 적어야 접히는 동안에도 제목을 가린다.
            let rect = Rect::new(left, top, wide, height);
            let (pad, icon, ink, faint) = (room.dp(S4), room.dp(ICON_L), room.colors.ink, room.colors.ink_3);
            let hint = self.query.is_empty().then(|| Words::single(hint, BODY, room));
            let look = Look::paint(|painter| {
                painter.icon(Icon::Search, (pad + icon / 2.0, height / 2.0), icon, 0.0, ink);
                if let Some(hint) = &hint {
                    hint.draw(painter, (start, (height - hint.height()) / 2.0), hint.width(), Side::Start, faint);
                }
            });
            let mut capsule = Item::new(Id::one("capsule"), rect, look);
            capsule.back = Some((height / 2.0, room.colors.surface));
            capsule.enter = Enter::Spread(Rect::new(wide - height, 0.0, height, height));
            stack.items.push(capsule);
        }
    }
}
