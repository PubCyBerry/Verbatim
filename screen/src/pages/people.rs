//! 목소리를 아는 사람의 목록과, 그 이름을 바꾸거나 지우는 창.

use verbatim_core::{fmt, ipc::Command, people::Known, say, tokens::S4};

use super::dictionary::{input, removed, saves};
use crate::{
    data::Data,
    item::{Act, Id, Item, Keys, Order},
    page::{Page, Plan, Room, Window},
    widgets::{BODY, Button, Kind, LABEL, Living, Row, Stack, narrowest, shortened},
};

/// 줄의 양옆 여백과 오른쪽의 화살표가 차지하는 폭.
const ASIDE: f32 = 56.0;

#[derive(Default)]
pub struct People {
    living: Living,
}

/// 얼마나 쌓였는지. 모델이 바뀌어 다시 쌓아야 하는 사람이면 비어 있다.
fn heard(person: &Known) -> String {
    if person.talks == 0 {
        return String::new();
    }
    // 좁은 화면에서 줄을 나누지 않고 이름의 아래에 놓이게 한다.
    say::records::talks(person.talks, &fmt::duration(person.ms)).replace(' ', "\u{a0}")
}

impl Page for People {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let mut stack = Stack::new(room);
        stack.back(say::records::people(), room);
        if data.people.is_empty() {
            // 마지막 사람을 지운 뒤에만 보인다.
            stack.words(Id::one("empty"), say::records::no_people(), LABEL, room.colors.ink_2, room);
            return stack.finish(room);
        }
        // 줄에서 글이 쓸 수 있는 폭. 낱말 하나가 이보다 넓은 이름은 줄여 적는다.
        let space = stack.width - room.dp(ASIDE);
        let mut rows = Vec::new();
        for (i, person) in data.people.iter().enumerate() {
            let name = match narrowest(&person.name, BODY, room) > space {
                true => String::from_utf16_lossy(shortened(&person.name, BODY, space, room).letters.units()),
                false => person.name.clone(),
            };
            let window = Window::Person(person.name.clone());
            rows.push(Row::new(i as u64, name).value(heard(person)).opens(Act::Show(window)));
        }
        stack.group("", rows, &mut self.living, room);
        stack.finish(room)
    }
}

/// 이름을 바꾸거나 지우는 창의 내용. 폭을 받아 왼쪽 위 (0, 0)에서 배치한다.
pub struct PersonForm {
    original: String,
    name: String,
    /// 적은 이름의 다른 사람이 이미 있는지 여부. 배치할 때 본다.
    joins: bool,
}

const NAME: Id = Id::one("person-field");

impl PersonForm {
    pub fn new(name: String) -> Self {
        Self { original: name.clone(), name, joins: false }
    }

    pub fn lay(&mut self, data: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let name = self.name.trim();
        self.joins = name != self.original && data.people.iter().any(|known| known.name == name);
        let mut stack = Stack::within(width);
        stack.space(S4, room);
        input(NAME, (say::sheets::name(), ""), &self.name, (Keys::Done, false, false), &mut stack, room);
        if self.joins {
            stack.space(8.0, room);
            stack.words(Id::one("twin"), say::sheets::name_taken(), LABEL, room.colors.ink_2, room);
            stack.space(S4, room);
            let join = Button::new(Id::one("save"), say::sheets::merge_into_one(), Act::Own("save", 0));
            stack.button(join.kind(Kind::Primary), room);
            return (stack.items, stack.y);
        }
        stack.space(S4, room);
        saves(true, !self.name.trim().is_empty(), &mut stack, room);
        (stack.items, stack.y)
    }

    pub fn typed(&mut self, text: &str) {
        text.clone_into(&mut self.name);
    }

    /// 키보드의 완료 버튼. 한 사람으로 모을지는 버튼으로 고른다.
    pub fn submitted(&self) -> Vec<Act> {
        if self.joins { Vec::new() } else { self.act("save") }
    }

    pub fn act(&self, name: &str) -> Vec<Act> {
        let (old, new) = (self.original.clone(), self.name.trim().to_owned());
        match name {
            "save" if new.is_empty() => Vec::new(),
            "save" if new == old => vec![Act::Back],
            "save" => vec![Act::Do(Order::Ask(Command::RenamePerson { old, new })), Act::Back],
            "delete" => removed(Command::RemovePerson(old), say::records::person_removed(), Command::RestorePerson),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::ipc::Event;

    use super::*;
    use crate::{
        PageName, Screen, Shape, Time,
        fake::{FakeCalendar, FakeStage},
    };

    fn known(name: &str, talks: usize, minutes: u64) -> Known {
        Known { name: name.to_owned(), talks, ms: minutes * 60_000 }
    }

    #[test]
    fn what_was_heard_is_told_in_short() {
        assert_eq!(heard(&known("서연", 3, 42)), "대화\u{a0}3번,\u{a0}42분");
        assert_eq!(heard(&known("준호", 0, 0)), "");
    }

    #[test]
    fn a_person_is_renamed_or_removed() {
        let mut form = PersonForm::new("서연".to_owned());
        assert_eq!(form.act("save"), [Act::Back]);
        form.typed("  ");
        assert_eq!((form.act("save"), form.submitted()), (vec![], vec![]));
        let rename = |new: &str| {
            let command = Command::RenamePerson { old: "서연".to_owned(), new: new.to_owned() };
            vec![Act::Do(Order::Ask(command)), Act::Back]
        };
        form.typed(" 지은 ");
        assert_eq!((form.act("save"), form.submitted()), (rename("지은"), rename("지은")));
        let delete = form.act("delete");
        assert_eq!(delete[0], Act::Do(Order::Ask(Command::RemovePerson("서연".to_owned()))));
        let notice =
            Act::Notice { text: "화자를 삭제했습니다".to_owned(), undo: Some(Command::RestorePerson) };
        assert_eq!(delete[2], notice);
    }

    /// 휴대폰의 화면에 보이는 글.
    fn shown(screen: &mut Screen) -> Vec<String> {
        screen.frame(Time::ZERO, &mut FakeStage::new());
        screen.nodes().iter().map(|placed| placed.node.name.clone()).collect()
    }

    #[test]
    fn the_list_is_reached_from_the_settings_only_when_someone_is_known() {
        let insets = [24.0, 0.0, 16.0, 0.0];
        let shape =
            Shape { width: 360.0, height: 800.0, density: 1.0, insets, typing: false, dark: false, reduced: true };
        let mut screen = Screen::new(Box::new(FakeCalendar), shape);
        screen.go(Act::Open(PageName::Settings), Time::ZERO);
        assert!(!shown(&mut screen).iter().any(|name| name == "화자"));
        screen.apply(Event::People(vec![known("서연", 3, 42), known("준호", 1, 2)]), Time::ZERO);
        assert!(shown(&mut screen).iter().any(|name| name == "화자"));
        screen.go(Act::Open(PageName::People), Time::ZERO);
        let names = shown(&mut screen);
        assert!(["서연", "준호"].iter().all(|name| names.iter().any(|known| known == name)), "{names:?}");
        screen.go(Act::Show(Window::Person("서연".to_owned())), Time::ZERO);
        assert!(shown(&mut screen).iter().any(|name| name == "삭제"));
        assert!(screen.back(Time::ZERO));
        screen.apply(Event::People(Vec::new()), Time::ZERO);
        screen.frame(Time::from_secs(1), &mut FakeStage::new());
        let names = shown(&mut screen);
        assert!(names.iter().any(|name| name == "저장된 화자가 없습니다"), "{names:?}");
    }
}
