//! 사전의 아래에 두는 내가 쓰는 말. 음성 키보드로 받아쓴 낱말을 자판으로 두 번 고치면 여기에 생긴다.

use verbatim_core::{
    ipc::Command,
    lessons::Lesson,
    paint::{Face, Icon, Rect, Style},
    say::{self, terms},
    settings::Change,
    tokens::{HAIR, ICON_L, REACH, S2, S3, S4, S8},
};

use crate::{
    data::Data,
    item::{Act, Id, Item, Look, Order, Role},
    page::Room,
    widgets::{LABEL, Living, Row, Side, Stack, Words, ending, flip, icon_button, text},
};

const SWITCH: u64 = 1;

/// 묶음의 제목과 스위치, 줄을 놓는다.
pub fn lay(data: &Data, living: &mut Living, stack: &mut Stack, room: &mut Room) {
    let (face, color) = (Face::new(Style::Head), room.colors.ink);
    stack.space(S8, room);
    let title = text(Id::one("lessons"), terms::lessons(), (stack.left, stack.y), face, color, room)
        .node(Role::Heading, terms::lessons());
    stack.y += title.rect.h;
    stack.items.push(title);
    stack.space(S3, room);
    let switch = Row::new(SWITCH, say::records::learn_fixes())
        .detail(say::records::learn_fixes_note())
        .switch(data.state.settings.lessons);
    stack.block(vec![switch], living, room);
    if data.lessons.is_empty() {
        return;
    }
    stack.space(S2, room);
    let last = data.lessons.len() - 1;
    for (i, lesson) in data.lessons.iter().enumerate() {
        row(i, lesson, i < last, stack, room);
    }
}

/// 바른 말의 아래에 잘못 적혔던 말을 적고, 오른쪽에 지우는 버튼을 둔다. 보이지 않으면 자리만 비운다.
fn row(number: usize, Lesson { wrong, right, .. }: &Lesson, lined: bool, stack: &mut Stack, room: &mut Room) {
    let (pad, thin, button) = (room.dp(S4), room.dp(HAIR).max(1.0), room.dp(REACH));
    let width = stack.width - button;
    let name = Words::new(right, Face::new(Style::Head), width, room);
    let below = Words::new(wrong, LABEL, width, room);
    let inner = pad * 2.0 + name.height() + below.height();
    let height = inner + if lined { thin } else { 0.0 };
    let top = stack.y;
    stack.y += height;
    if !room.is_near(top, height) {
        return;
    }
    let (whole, colors) = (stack.width, room.colors);
    let look = Look::paint(|painter| {
        name.draw(painter, (0.0, pad), width, Side::Start, colors.ink);
        below.draw(painter, (0.0, pad + name.height()), width, Side::Start, colors.ink_2);
        if lined {
            painter.fill(Rect::new(0.0, height - thin, whole, thin), 0.0, colors.line);
        }
    });
    let mut item = Item::new(Id("lesson", number as u64), Rect::new(stack.left, top, whole, height), look);
    item = item.node(Role::Text, right.as_str());
    item.node.iter_mut().for_each(|node| node.value = Some(wrong.clone()));
    stack.items.push(item);
    // 그림의 칠한 부분이 줄의 오른쪽 끝에 맞게 버튼의 여백만큼 내보낸다.
    let middle = ending(Icon::Close, room.dp(ICON_L), stack.left + whole);
    let at = ((middle - button / 2.0).round(), top + ((inner - button) / 2.0).round());
    let act = Act::Own("forget", number as u64);
    let name = say::records::forget(right);
    stack.items.push(icon_button(Id("forget-lesson", number as u64), Icon::Close, &name, at, false, act, room));
}

/// 스위치나 지우는 버튼을 눌렀다.
pub fn act(name: &str, number: u64, data: &Data) -> Vec<Act> {
    if name == "row" && number == SWITCH {
        let on = !data.state.settings.lessons;
        return flip(on, Command::Change(Change::Lessons(on)));
    }
    let Some(lesson) = data.lessons.get(number as usize).filter(|_| name == "forget") else { return Vec::new() };
    let forget = Command::ForgetLesson { wrong: lesson.wrong.clone(), right: lesson.right.clone() };
    let undo = Some(Command::RestoreLesson(lesson.clone()));
    vec![Act::Do(Order::Ask(forget)), Act::Notice { text: say::records::lesson_forgotten().to_owned(), undo }]
}
