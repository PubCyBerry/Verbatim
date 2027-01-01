//! 사전의 "자동 학습된 단어". 음성 키보드로 받아쓴 낱말을 자판으로 두 번 고치면 여기에 생긴다.

use verbatim_core::{
    ipc::Command,
    lessons::Lesson,
    paint::{Face, Icon, Rect, Style},
    say::{self, terms},
    tokens::{HAIR, ICON_L, ICON_S, REACH, S2, S4},
};

use super::dictionary::section;
use crate::{
    data::Data,
    item::{Act, Id, Item, Look, Order, Role},
    page::Room,
    widgets::{LABEL, Side, Stack, Words, ending, icon_button},
};

/// 단어 옆에 작게 두는 표시의 크기(dp). 앱이 스스로 넣은 것임을 알린다.
const MARK: f32 = ICON_S;

/// 배운 것이 없으면 묶음을 두지 않는다. 자동 학습을 꺼도 배운 것은 보고 지울 수 있다.
pub fn lay(data: &Data, stack: &mut Stack, room: &mut Room) {
    if data.lessons.is_empty() {
        return;
    }
    section("lessons", terms::lessons(), None, stack, room);
    let last = data.lessons.len() - 1;
    for (i, lesson) in data.lessons.iter().enumerate() {
        row(i, lesson, i < last, stack, room);
    }
}

/// 바른 말의 아래에 잘못 적혔던 말을 적고, 오른쪽에 지우는 버튼을 둔다. 보이지 않으면 자리만 비운다.
fn row(number: usize, Lesson { wrong, right, .. }: &Lesson, lined: bool, stack: &mut Stack, room: &mut Room) {
    let (pad, thin, button) = (room.dp(S4), room.dp(HAIR).max(1.0), room.dp(REACH));
    let (mark, gap, line) = (room.dp(MARK), room.dp(S2), room.metrics(Face::new(Style::Head)).line);
    let width = stack.width - button;
    let name = Words::new(right, Face::new(Style::Head), width - mark - gap, room);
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
        painter.icon(Icon::Tidy, (name.width() + gap + mark / 2.0, pad + line / 2.0), mark, 0.0, colors.ink_3);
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

/// 지우는 버튼을 눌렀다.
pub fn act(name: &str, number: u64, data: &Data) -> Vec<Act> {
    let Some(lesson) = data.lessons.get(number as usize).filter(|_| name == "forget") else { return Vec::new() };
    let forget = Command::ForgetLesson { wrong: lesson.wrong.clone(), right: lesson.right.clone() };
    let undo = Some(Command::RestoreLesson(lesson.clone()));
    vec![Act::Do(Order::Ask(forget)), Act::Notice { text: say::records::lesson_forgotten().to_owned(), undo }]
}
