//! 같은 말을 받은 음성 모델마다 받아써 견준다. 맞게 적은 줄을 누르면 모델마다 맞은 횟수를 센다. 횟수는 페이지를 나가면 없어진다.

use std::collections::{HashMap, HashSet};
use verbatim_core::tokens::{ICON_M, ROUND_M, S1, S2, S4};

use verbatim_core::{
    catalog::{self, Model},
    compare::{Comparison, Stage},
    fmt,
    haptic::Haptic,
    ipc::Event,
    paint::{Icon, Rect},
    say::{self, terms},
};

use crate::{
    data::Data,
    item::{Act, Id, Item, Look, Order, Press, Role},
    page::{Page, Plan, Room},
    stage::Time,
    widgets::{BODY, CAPTION, LABEL, Side, Stack, Words, ending, narrowest},
};

/// 줄의 위와 아래, 줄과 줄 사이, 이름과 글 사이, 글과 시간 사이의 폭(dp).
const PAD: f32 = S4;
const APART: f32 = S1;
const BELOW_NAME: f32 = S1;
const ABOVE_TIME: f32 = S1;

const ICON: f32 = ICON_M;
const ROUND: f32 = ROUND_M;

#[derive(Default)]
pub struct Compare {
    /// 앞에서 말한 것까지 맞은 횟수.
    right: HashMap<&'static str, u32>,
    /// 이번 말을 맞게 적었다고 누른 모델.
    marked: HashSet<&'static str>,
    /// 받아쓴 말의 수. 모든 모델이 실패한 말은 세지 않는다.
    said: u32,
    /// 마지막으로 받은 상태에서 듣고 있었는지, 모두 받아썼는지 여부.
    listening: bool,
    finished: bool,
}

/// 견줄 수 있는 모델. 받은 음성 모델이다.
pub fn models(data: &Data) -> impl Iterator<Item = Model> {
    catalog::ALL.into_iter().filter(|&model| data.state.model(model).file.installed)
}

/// `model`이 받아쓴 글. 아직이거나 들린 말이 없으면 `None`.
fn text_of(comparison: &Comparison, model: Model) -> Option<&str> {
    match comparison.stage(model)? {
        Stage::Done { text, .. } if !text.is_empty() => Some(text),
        _ => None,
    }
}

impl Compare {
    fn count(&self, model: Model) -> u32 {
        self.right.get(model.id).copied().unwrap_or(0) + u32::from(self.marked.contains(model.id))
    }

    fn row(&self, number: u64, model: Model, data: &Data, stack: &mut Stack, room: &mut Room) {
        // 듣는 동안에는 막대가 알려 준다.
        let comparison = data.state.comparison.as_ref().filter(|comparison| !comparison.listening);
        let stage = comparison.and_then(|comparison| comparison.stage(model));
        let (pad, out, glyph, gap) = (room.dp(PAD), room.dp(PAD), room.dp(ICON), room.dp(APART));
        let (width, colors) = (stack.width - out * 2.0, room.colors);
        let marked = self.marked.contains(model.id);

        let count = (self.said > 0).then(|| say::home::right(self.count(model), self.said));
        let mark = if marked { glyph + gap } else { 0.0 };
        let count_words = count.as_ref().map(|count| Words::single(count, CAPTION, room)).filter(|words| {
            // 글자가 커서 이름의 낱말이 잘리면 맨 아래에 적는다.
            narrowest(model.label(), LABEL, room) <= width - mark - gap - words.width()
        });
        let beside = mark + count_words.as_ref().map_or(0.0, |words| words.width() + gap);
        let name = Words::new(model.label(), LABEL, width - beside, room);
        let (said, below) = match stage {
            None => (None, None),
            Some(Stage::Waiting) => (None, Some(say::home::waiting().to_owned())),
            Some(Stage::Running) => (None, Some(say::home::writing().to_owned())),
            Some(Stage::Failed(why)) => (None, Some(why.clone())),
            Some(Stage::Done { text, wall_ms }) => {
                let text = if text.is_empty() { say::home::nothing_heard() } else { text };
                (Some(text), Some(format!("CPU {}", fmt::seconds(*wall_ms))))
            }
        };
        let text = said.map(|said| Words::new(said, BODY, width, room));
        let last = [count.clone().filter(|_| count_words.is_none()), below.clone()];
        let last = last.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let below_words = (!last.is_empty()).then(|| Words::new(&last, CAPTION, width, room));
        let at_text = pad + name.height() + room.dp(BELOW_NAME);
        let after_text = text.as_ref().map_or(at_text, |text| at_text + text.height() + room.dp(ABOVE_TIME));
        let height = match (&text, &below_words) {
            (_, Some(words)) => after_text + words.height() + pad,
            _ => pad + name.height() + pad,
        };

        let (round, name_line) = (room.dp(ROUND), room.metrics(LABEL).line);
        let count_down = room.metrics(LABEL).baseline - room.metrics(CAPTION).baseline;
        let look = Look::paint(|painter| {
            let back = if marked { colors.accent_soft } else { colors.surface };
            painter.fill(Rect::new(0.0, 0.0, width + out * 2.0, height), round, back);
            name.draw(painter, (out, pad), width - beside, Side::Start, colors.ink_2);
            if let Some(words) = &count_words {
                let left = out + width - mark - words.width();
                words.draw(painter, (left, pad + count_down), words.width(), Side::Start, colors.ink_2);
            }
            if marked {
                let center = (ending(Icon::Check, glyph, out + width), pad + name_line / 2.0);
                painter.icon(Icon::Check, center, glyph, 0.0, colors.accent);
            }
            if let Some(text) = &text {
                text.draw(painter, (out, at_text), width, Side::Start, colors.ink);
            }
            if let Some(words) = &below_words {
                words.draw(painter, (out, after_text), width, Side::Start, colors.ink_3);
            }
        });
        let rect = Rect::new(stack.left, stack.y, width + out * 2.0, height);
        let parts = [Some(model.label().to_owned()), count, said.map(str::to_owned), below];
        let read = parts.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let mut item = Item::new(Id("compared", number), rect, look);
        let answered = comparison.is_some_and(|comparison| text_of(comparison, model).is_some());
        item = if answered {
            let mut item = item.act(Act::Own("right", number), Press::Wide).node(Role::Switch, read);
            if let Some(node) = &mut item.node {
                node.on = Some(marked);
            }
            item
        } else {
            item.node(Role::Text, read)
        };
        stack.items.push(item);
        stack.y += height + room.dp(S2);
    }
}

impl Page for Compare {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let mut stack = Stack::new(room);
        stack.back(terms::compare_models(), room);
        stack.space(16.0, room);
        let hint = if self.finished { say::home::tap_right() } else { say::home::speak_once() };
        stack.words(Id::one("hint"), hint, LABEL, room.colors.ink_2, room);
        stack.space(12.0, room);
        for (number, model) in (0..).zip(models(data)) {
            self.row(number, model, data, &mut stack, room);
        }
        stack.finish(room)
    }

    fn act(&mut self, name: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let (Some(comparison), Some(model)) = (&data.state.comparison, models(data).nth(number as usize)) else {
            return Vec::new();
        };
        let Some(text) = text_of(comparison, model).filter(|_| name == "right") else { return Vec::new() };
        let right = !self.marked.contains(model.id);
        // 글이 같으면 맞고 틀린 것도 같다.
        for same in models(data).filter(|&other| text_of(comparison, other) == Some(text)) {
            if right {
                self.marked.insert(same.id);
            } else {
                self.marked.remove(same.id);
            }
        }
        vec![Act::Do(Order::Feel(Haptic::Tick))]
    }

    fn changed(&mut self, event: &Event, _: &Data, _: Time) -> Vec<Act> {
        let Event::State(state) = event else { return Vec::new() };
        let listening = state.comparison.as_ref().is_some_and(|comparison| comparison.listening);
        let finished = state.comparison.as_ref().is_some_and(Comparison::finished);
        if listening && !self.listening {
            for model in self.marked.drain() {
                *self.right.entry(model).or_default() += 1;
            }
        }
        let said =
            |comparison: &Comparison| comparison.takes.iter().any(|take| matches!(take.stage, Stage::Done { .. }));
        if finished && !self.finished && state.comparison.as_ref().is_some_and(said) {
            self.said += 1;
        }
        (self.listening, self.finished) = (listening, finished);
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::{
        compare::Compare as Request,
        ipc::Command,
        settings::Settings,
        state::{State, Unheard},
    };

    use super::*;
    use crate::{
        PageName, Screen, Shape, Touch, TouchKind,
        fake::{FakeCalendar, FakeStage},
    };

    const SHAPE: Shape = Shape {
        width: 360.0,
        height: 1_600.0,
        density: 1.0,
        insets: [24.0, 0.0, 16.0, 0.0],
        typing: false,
        dark: false,
        reduced: true,
    };

    struct Rig {
        screen: Screen,
        stage: FakeStage,
        state: State,
        now: u64,
    }

    impl Rig {
        /// 음성 모델 `count`개를 받았고, 이 페이지를 연 화면.
        fn new(count: usize) -> Self {
            let mut state = State::new(Settings::default());
            for model in &catalog::ALL[..count] {
                state.model_mut(*model).file.installed = true;
            }
            let screen = Screen::new(Box::new(FakeCalendar), SHAPE);
            let mut rig = Self { screen, stage: FakeStage::new(), state, now: 0 };
            rig.show();
            rig.screen.go(Act::Open(PageName::Compare), Time::ZERO);
            rig.frame();
            rig
        }

        fn frame(&mut self) {
            self.now += 1_000;
            self.screen.frame(Time::from_millis(self.now), &mut self.stage);
        }

        fn show(&mut self) {
            self.screen.apply(Event::State(Box::new(self.state.clone())), Time::from_millis(self.now));
            self.frame();
        }

        /// 말하면 모델마다 이 글을 받아쓴다.
        fn say(&mut self, texts: &[&str]) {
            let models = catalog::ALL.into_iter().take(texts.len());
            let mut comparison = Comparison::new(0, models.clone());
            self.state.comparison = Some(comparison.clone());
            self.show();
            comparison.listening = false;
            for (model, text) in models.zip(texts) {
                comparison.set(model, Stage::Done { text: (*text).to_owned(), wall_ms: 1_300 });
            }
            self.state.comparison = Some(comparison);
            self.show();
        }

        fn tap(&mut self, part: &str) {
            let found = self.screen.nodes().iter().find(|placed| placed.node.name.contains(part));
            let (x, y) = found.unwrap_or_else(|| panic!("no {part}")).rect.center();
            for kind in [TouchKind::Down, TouchKind::Up] {
                self.screen.touch(Touch { kind, pointer: 0, x, y, at: Time::from_millis(self.now) });
                self.now += 20;
            }
            self.frame();
        }

        /// 모델마다의 맞은 횟수. 예: "정확 1/2"
        fn counts(&self) -> Vec<String> {
            let names = self.screen.nodes().iter().map(|placed| placed.node.name.clone());
            names
                .filter_map(|name| name.split(", ").find(|part| part.starts_with("정확 ")).map(str::to_owned))
                .collect()
        }

        fn asked(&mut self) -> Vec<Request> {
            let orders = self.screen.take_orders().into_iter();
            orders
                .filter_map(|order| match order {
                    Order::Ask(Command::Compare(request)) => Some(request),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn right_answers_are_counted_until_the_page_is_left() {
        let mut rig = Rig::new(3);
        assert!(rig.counts().is_empty());
        rig.say(&["잘 들리나?", "잘 뚫리나?", "잘 들리나?"]);
        assert_eq!(rig.counts(), ["정확 0/1"; 3]);
        // 글이 같은 모델도 함께 맞은 것이 된다.
        rig.tap("잘 들리나?");
        assert_eq!(rig.counts(), ["정확 1/1", "정확 0/1", "정확 1/1"]);
        rig.tap("잘 들리나?");
        assert_eq!(rig.counts(), ["정확 0/1"; 3]);
        rig.tap("잘 들리나?");

        rig.say(&["이팽 축제", "이펭 축제", "입행 축제"]);
        assert_eq!(rig.counts(), ["정확 1/2", "정확 0/2", "정확 1/2"]);
        rig.tap("이펭 축제");
        assert_eq!(rig.counts(), ["정확 1/2", "정확 1/2", "정확 1/2"]);

        rig.screen.back(Time::from_millis(rig.now));
        rig.frame();
        rig.state.comparison = None;
        rig.show();
        rig.screen.go(Act::Open(PageName::Compare), Time::from_millis(rig.now));
        rig.frame();
        assert!(rig.counts().is_empty());
    }

    #[test]
    fn a_word_that_no_model_could_write_is_not_counted() {
        let mut rig = Rig::new(2);
        rig.say(&["네.", "네."]);
        let mut comparison = Comparison::new(0, catalog::ALL[..2].iter().copied());
        rig.state.comparison = Some(comparison.clone());
        rig.show();
        comparison.listening = false;
        for take in &mut comparison.takes {
            take.stage = Stage::Failed("메모리 부족".to_owned());
        }
        rig.state.comparison = Some(comparison);
        rig.show();
        assert_eq!(rig.counts(), ["정확 0/1"; 2]);
        assert!(rig.screen.nodes().iter().any(|placed| placed.node.name.contains("메모리 부족")));
    }

    #[test]
    fn the_bar_says_why_nothing_is_heard() {
        let mut rig = Rig::new(2);
        let mut comparison = Comparison::new(0, catalog::ALL[..2].iter().copied());
        let says = |rig: &Rig| rig.screen.nodes().iter().any(|placed| placed.node.name == Unheard::Taken.text());
        for (unheard, said) in [(Some(Unheard::Opening), false), (Some(Unheard::Taken), true), (None, false)] {
            comparison.unheard = unheard;
            rig.state.comparison = Some(comparison.clone());
            rig.show();
            assert_eq!(says(&rig), said, "{unheard:?}");
        }
    }

    #[test]
    fn the_bar_asks_to_listen_and_to_finish_and_leaving_ends_it() {
        let mut rig = Rig::new(2);
        rig.asked();
        rig.tap("녹음");
        assert_eq!(rig.asked(), [Request::Listen]);
        rig.state.comparison = Some(Comparison::new(0, catalog::ALL[..2].iter().copied()));
        rig.show();
        assert_eq!(rig.screen.page_name(), PageName::Compare);
        rig.tap("완료");
        assert_eq!(rig.asked(), [Request::Done]);
        rig.state.comparison.as_mut().unwrap().listening = false;
        rig.show();
        assert!(!rig.screen.nodes().iter().any(|placed| placed.node.name.contains("녹음") && placed.clicks));
        rig.say(&["네.", "네."]);
        rig.tap("다시 녹음");
        assert_eq!(rig.asked(), [Request::Listen]);
        rig.state.comparison = Some(Comparison::new(0, catalog::ALL[..2].iter().copied()));
        rig.show();
        rig.tap("취소");
        assert_eq!(rig.asked(), [Request::Discard]);
        assert_eq!(rig.screen.page_name(), PageName::Compare);
        rig.screen.back(Time::from_millis(rig.now));
        rig.frame();
        assert_eq!(rig.asked(), [Request::Leave]);
    }
}
