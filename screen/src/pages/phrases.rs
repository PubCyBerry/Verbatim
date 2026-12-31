//! 사전의 아래에 두는 자주 쓰는 글. 부르는 말만 말하면 음성 키보드가 글을 넣는다.

use verbatim_core::tokens::REACH;
use verbatim_core::{
    ipc::Command,
    paint::{Face, Icon, Style},
    phrases::{Phrase, Problem, check},
    say::{self, terms},
};

use super::dictionary::{input, note, removed, row, saves};
use crate::{
    data::Data,
    item::{Act, Id, Item, Keys, Order, Role},
    page::{Room, Window},
    widgets::{CAPTION, LABEL, OUT, Stack, icon_button, shortened, text},
};

/// 묶음의 제목과 줄을 놓는다.
pub fn lay(data: &Data, stack: &mut Stack, room: &mut Room) {
    let (face, button) = (Face::new(Style::Head), room.dp(REACH));
    stack.space(32.0, room);
    let height = button.max(room.metrics(face).line);
    let at = (stack.left, stack.y + ((height - room.metrics(face).line) / 2.0).round());
    let color = room.colors.ink;
    stack
        .items
        .push(text(Id::one("phrases"), terms::phrases(), at, face, color, room).node(Role::Heading, terms::phrases()));
    let at = (stack.left + stack.width - button, stack.y + ((height - button) / 2.0).round());
    let add = Act::Show(Window::Phrase(None));
    stack.items.push(icon_button(Id::one("add-phrase"), Icon::Plus, say::records::add_phrase(), at, true, add, room));
    stack.y += height;
    if data.phrases.is_empty() {
        return note(Id::one("no-phrases"), say::records::no_phrases(), stack, room);
    }
    stack.space(8.0, room);
    let last = data.phrases.len() - 1;
    for (i, Phrase { call, text }) in data.phrases.iter().enumerate() {
        // 여러 줄이어도 한 줄로 이어 앞부분만 보여 준다.
        let whole = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let line = shortened(&whole, LABEL, stack.width - room.dp(OUT), room);
        let line = String::from_utf16_lossy(line.letters.units());
        row("phrase", call, &line, Window::Phrase(Some(call.clone())), i < last, stack, room);
    }
}

/// 자주 쓰는 글을 넣거나 고치거나 빼는 창의 내용. 폭을 받아 왼쪽 위 (0, 0)에서 배치한다.
pub struct PhraseForm {
    /// 원래 글. 새로 넣는 글이면 `None`.
    original: Option<Phrase>,
    call: String,
    text: String,
    /// 부르는 말로 쓸 수 없는 까닭.
    problem: Option<Problem>,
    /// 이미 있는 글.
    known: Vec<Phrase>,
}

const CALL: Id = Id::one("call-field");
const TEXT: Id = Id::one("text-field");

impl PhraseForm {
    pub fn new(call: Option<String>, data: &Data) -> Self {
        let known = data.phrases.clone();
        let original = call.and_then(|call| known.iter().find(|phrase| phrase.call == call)).cloned();
        let Phrase { call, text } = original.clone().unwrap_or_default();
        let problem = check(&known, original.as_ref().map(|old| old.call.as_str()), &call);
        Self { original, call, text, problem, known }
    }

    pub fn title(&self) -> &'static str {
        if self.original.is_some() { say::records::edit_phrase() } else { say::records::add_phrase() }
    }

    /// 넣을 글은 적은 그대로 둔다.
    fn phrase(&self) -> Option<Phrase> {
        let ready = self.problem.is_none() && !self.text.trim().is_empty();
        ready.then(|| Phrase { call: self.call.trim().to_owned(), text: self.text.clone() })
    }

    /// 항목과 전체의 높이.
    pub fn lay(&self, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let mut stack = Stack::within(width);
        let new = self.original.is_none();
        input(
            CALL,
            (terms::trigger(), say::records::trigger_example()),
            &self.call,
            (Keys::Next, new, true),
            &mut stack,
            room,
        );
        if let Some(problem) = self.problem.filter(|problem| problem.shown(&self.text)) {
            stack.space(4.0, room);
            stack.words(Id::one("problem"), problem.note(), CAPTION, room.colors.danger, room);
        }
        stack.space(16.0, room);
        input(TEXT, (say::records::text_to_insert(), ""), &self.text, (Keys::Enter, false, true), &mut stack, room);
        stack.space(16.0, room);
        saves(!new, self.phrase().is_some(), &mut stack, room);
        (stack.items, stack.y)
    }

    pub fn typed(&mut self, field: Id, text: &str) {
        let value = if field == CALL { &mut self.call } else { &mut self.text };
        text.clone_into(value);
        self.problem = check(&self.known, self.original.as_ref().map(|old| old.call.as_str()), &self.call);
    }

    /// 키보드의 완료 버튼. 넣을 글의 칸에서는 줄을 바꾸므로 부르지 않는다.
    pub fn submitted(&self, field: Id) -> Vec<Act> {
        if field == CALL { vec![Act::Focus(TEXT)] } else { Vec::new() }
    }

    pub fn act(&self, name: &str) -> Vec<Act> {
        let command = match (name, self.phrase(), &self.original) {
            ("save", Some(phrase), old) => {
                Command::SavePhrase { call: old.as_ref().map(|old| old.call.clone()), phrase }
            }
            ("delete", _, Some(phrase)) => {
                let undo = Command::SavePhrase { call: None, phrase: phrase.clone() };
                return removed(Command::DeletePhrase(phrase.call.clone()), say::records::phrase_removed(), undo);
            }
            _ => return Vec::new(),
        };
        vec![Act::Do(Order::Ask(command)), Act::Back]
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::ipc::Event;

    use super::*;
    use crate::{
        Next, PageName, Screen, Shape, Time,
        fake::{FakeCalendar, FakeStage},
    };

    fn phrase(call: &str, text: &str) -> Phrase {
        Phrase { call: call.to_owned(), text: text.to_owned() }
    }

    fn data(phrases: Vec<Phrase>) -> Data {
        let mut data = Data::new(Box::new(FakeCalendar));
        data.apply(&Event::Phrases(phrases));
        data
    }

    #[test]
    fn phrases_are_listed_below_the_words() {
        let insets = [24.0, 0.0, 16.0, 0.0];
        let shape =
            Shape { width: 360.0, height: 800.0, density: 1.0, insets, typing: false, dark: false, reduced: true };
        let (mut screen, mut stage) = (Screen::new(Box::new(FakeCalendar), shape), FakeStage::new());
        let long = format!("첫 줄\n\n둘째 줄 {}", "긴 글 ".repeat(40));
        screen.apply(Event::Phrases(vec![phrase("인사", &long), phrase("계좌", "1")]), Time::ZERO);
        screen.go(Act::Open(PageName::Dictionary), Time::ZERO);
        assert_eq!(screen.frame(Time::ZERO, &mut stage), Next::Rest);
        let nodes: Vec<_> = screen.nodes()[5..9].iter().map(|placed| &placed.node).collect();
        let names: Vec<_> = nodes.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, ["자주 쓰는 글", "자주 쓰는 글 넣기", "인사", "계좌"]);
        let shown = nodes[2].value.as_deref().unwrap();
        assert!(shown.starts_with("첫 줄 둘째 줄 긴 글") && shown.ends_with('…'), "{shown}");
    }

    #[test]
    fn keyboards_do_not_learn_what_is_written() {
        let shape = Shape {
            width: 360.0,
            height: 800.0,
            density: 1.0,
            insets: [24.0, 0.0, 16.0, 0.0],
            typing: false,
            dark: false,
            reduced: true,
        };
        let (mut screen, mut stage) = (Screen::new(Box::new(FakeCalendar), shape), FakeStage::new());
        screen.go(Act::Show(Window::Phrase(None)), Time::ZERO);
        screen.frame(Time::ZERO, &mut stage);
        let fields = screen.laid(Time::ZERO).iter().filter_map(|laid| laid.item.field.clone()).collect::<Vec<_>>();
        assert_eq!(
            fields.iter().map(|field| (field.keys, field.private)).collect::<Vec<_>>(),
            [(Keys::Next, true), (Keys::Enter, true)]
        );
    }

    #[test]
    fn a_new_phrase_is_saved_as_it_was_written() {
        let mut form = PhraseForm::new(None, &data(vec![phrase("계좌", "1")]));
        assert_eq!((form.title(), form.act("save")), ("자주 쓰는 글 넣기", vec![]));
        form.typed(CALL, " 집 주소 ");
        assert_eq!(form.act("save"), []);
        form.typed(TEXT, "가온로 1\n\n  2층\n");
        let save = Command::SavePhrase { call: None, phrase: phrase("집 주소", "가온로 1\n\n  2층\n") };
        assert!(form.act("save") == [Act::Do(Order::Ask(save)), Act::Back]);
        assert_eq!(form.submitted(CALL), [Act::Focus(TEXT)]);
        for (call, problem) in [("집", Problem::Short), ("계 좌.", Problem::Taken)] {
            form.typed(CALL, call);
            assert_eq!((form.problem, form.act("save")), (Some(problem), vec![]), "{call}");
        }
        assert_eq!(form.act("delete"), []);
    }

    #[test]
    fn a_short_call_is_told_only_after_the_text_is_written() {
        let told = |call: &str, text: &str| {
            let mut form = PhraseForm::new(None, &data(vec![phrase("계좌", "1")]));
            form.typed(CALL, call);
            form.typed(TEXT, text);
            form.problem.filter(|problem| problem.shown(&form.text))
        };
        assert_eq!((told("", ""), told("집", ""), told("집 주소", "")), (None, None, None));
        assert_eq!((told("집", "글"), told("", "글")), (Some(Problem::Short), Some(Problem::Short)));
        assert_eq!(told("계좌", ""), Some(Problem::Taken));
    }

    #[test]
    fn a_known_phrase_can_be_changed_or_removed() {
        let known = data(vec![phrase("계좌", "1"), phrase("인사", "안녕하세요")]);
        let mut form = PhraseForm::new(Some("계좌".to_owned()), &known);
        assert_eq!((form.title(), form.problem), ("자주 쓰는 글 고치기", None));
        form.typed(TEXT, "2");
        let save = Command::SavePhrase { call: Some("계좌".to_owned()), phrase: phrase("계좌", "2") };
        assert!(form.act("save")[0] == Act::Do(Order::Ask(save)));
        // 되돌리면 창에서 고치던 글이 아니라 있던 글이 돌아온다.
        let undo = Command::SavePhrase { call: None, phrase: phrase("계좌", "1") };
        let delete = Act::Do(Order::Ask(Command::DeletePhrase("계좌".to_owned())));
        let notice = Act::Notice { text: "자주 쓰는 글을 뺐습니다".to_owned(), undo: Some(undo) };
        assert_eq!(form.act("delete"), [delete, Act::Back, notice]);
    }
}
