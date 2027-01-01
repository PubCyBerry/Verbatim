//! 처음 쓰는 사람에게 다음에 누를 것 하나만 밝게 두고 나머지를 어둡게 하는 면.
//!
//! 밝게 둔 것은 그림이 아니라 그 버튼이다. 홈의 배치를 그대로 불러 그 항목만 어두운 면 위에 다시 놓으므로, 홈을 고쳐도 어긋나지 않는다.
//! 무엇을 짚을지는 [`Step`]이 정한다.

use verbatim_core::tokens::{ROUND_M, S2, S4};
use verbatim_core::{
    catalog, fmt,
    guide::Step,
    haptic::Haptic,
    ipc::{Command, Event},
    paint::Rect,
    say,
};

use crate::{
    data::Data,
    dock,
    item::{Act, Enter, Id, Item, Look, Order, Role},
    page::{Page, Plan, Room},
    pages::home::{self, Home},
    sheet::scrim,
    stage::Time,
    widgets::{Button, Kind, LABEL, Side, Words},
};

/// 누를 것과 설명을 담은 밝은 면. 다음 것으로 미끄러져 간다.
const SPOT: Id = Id::one("spot");

pub struct Guide;

fn text(step: Step) -> String {
    match step {
        Step::Model => say::home::guide_model().to_owned(),
        Step::Microphone => say::home::guide_microphone().to_owned(),
        Step::Keyboard => say::home::guide_keyboard().to_owned(),
        Step::Writer => say::home::guide_writer(&fmt::bytes(catalog::DEFAULT_WRITER.size_bytes)),
    }
}

impl Guide {
    /// 홈에 있는 항목 `id`와 그 위에 놓인 것.
    fn of_home(id: Id, data: &Data, room: &mut Room) -> Vec<Item> {
        let mut found: Vec<Item> = Vec::new();
        for item in Home::default().lay(data, room).items {
            let above = item.on.is_some_and(|face| found.iter().any(|known| known.id == face));
            if item.id == id || above {
                let on = item.on.filter(|_| above);
                found.push(Item { on, ..item });
            }
        }
        found
    }
}

impl Page for Guide {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let Some(step) = Step::next(&data.state) else { return Plan::default() };
        let speaks = step == Step::Microphone;
        let mut lit = match step {
            Step::Microphone => dock::only_microphone(data, room),
            Step::Model => Self::of_home(home::GET, data, room),
            Step::Keyboard => Self::of_home(home::TURN_ON, data, room),
            Step::Writer => Self::of_home(home::TIDY, data, room),
        };
        let bar = dock::place(room);
        let stop = Button::new(Id::one("stop"), say::home::guide_stop(), Act::Own("stop", 0)).small().kind(Kind::Plain);
        let (stop_width, stop_height) = stop.size(room);
        // 글자가 커서 버튼이 줄의 아래로 내려가면 줄의 자리보다 높다.
        let whole = |lit: &[Item]| lit.iter().map(|item| item.rect).reduce(Rect::around);
        // 낮은 화면에서 줄이 다 들어가지 않으면 그 안의 버튼만 짚는다.
        let room_for_lit = bar.y - room.insets[0] - stop_height - room.dp(S2) * 4.0;
        let only_button = !speaks && whole(&lit).is_some_and(|whole| whole.h > room_for_lit);
        if only_button {
            lit.retain(|item| item.act.is_some());
        }
        let Some(around) = whole(&lit) else { return Plan::default() };
        let target = if speaks { bar } else { around };

        // 줄과 막대는 면의 폭을 다 쓰고, 버튼의 둘레에는 면이 보이게 한다.
        let (pad, gap, colors) = (room.dp(S4), room.dp(S2), room.colors);
        let around = if step == Step::Model || only_button { gap } else { 0.0 };
        let text = text(step);
        let most = target.w - pad * 2.0;
        let words = Words::new(&text, LABEL, most, room);
        let floor = bar.y - gap;
        // 가로 화면에서 글자를 키우면 다 들어가지 않는다. 무엇을 누를지는 밝은 면으로 알 수 있으므로 설명을 뺀다.
        let free = if speaks { floor } else { floor - target.h } - room.insets[0];
        let noted = pad + words.height() + gap + stop_height + gap * 2.0 <= free;
        let note_height = if noted { pad + words.height() } else { 0.0 };
        let more = note_height + gap + stop_height;
        let width = target.w + around * 2.0;

        // 아래에 자리가 없으면 위에 놓는다. 글자가 커서 막대에 가리면 그 위로 올린다.
        let under = !speaks && target.y + target.h + more + around <= floor;
        let lifted = if speaks { 0.0 } else { (target.y + target.h + around - floor).max(0.0) };
        let top = if under { target.y - around } else { target.y - lifted - more - around };
        let spot = Rect::new(target.x - around, top, width, target.h + more + around * 2.0);
        let radius = if speaks { bar.h / 2.0 } else { room.dp(ROUND_M) };
        let at = if under { target.y + target.h + gap } else { top + if noted { pad } else { gap / 2.0 } };
        let look_words = Look::paint(|painter| {
            words.draw(painter, (0.0, 0.0), most, if speaks { Side::Center } else { Side::Start }, colors.ink_2);
        });
        let note = Item::new(Id("note", step as u64), Rect::new(target.x + pad, at, most, words.height()), look_words);
        let stop_left =
            if speaks { (bar.x + (bar.w - stop_width) / 2.0).round() } else { target.x + pad - room.dp(S4) };
        let stop_top = if noted { at + words.height() } else { at };
        let stop = stop.place((stop_left, stop_top + gap / 2.0), None, room);

        // 바깥을 누르면 이번만 닫는다.
        let mut items = vec![
            scrim(room, 1.0),
            Item { solid: true, back: Some((radius, colors.raised)), ..Item::new(SPOT, spot, Look::none()) },
        ];
        for item in &mut lit {
            item.rect = item.rect.shifted(0.0, -lifted);
        }
        items.extend(
            lit.into_iter()
                .chain(noted.then(|| note.node(Role::Text, text.clone())))
                .chain([stop])
                .map(|item| item.on(SPOT)),
        );
        let items = items.into_iter().map(|item| Item { enter: Enter::Fade, ..item.pinned() }).collect();
        Plan { items, height: room.height, name: text, ..Plan::default() }
    }

    fn act(&mut self, name: &'static str, _: u64, _: &Data, _: Time) -> Vec<Act> {
        let ask = |command| Act::Do(Order::Ask(command));
        match name {
            "mic" => {
                vec![Act::Back, ask(Command::Start { resume: false }), Act::Do(Order::Feel(Haptic::Start))]
            }
            "stop" => vec![Act::Back, ask(Command::StopGuide)],
            _ => Vec::new(),
        }
    }

    fn changed(&mut self, _: &Event, data: &Data, _: Time) -> Vec<Act> {
        if Step::next(&data.state).is_none() { vec![Act::Back] } else { Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::{
        device::Device,
        ipc::Notify,
        keyboard::Setup,
        settings::Settings,
        state::{Engine, Ready, State, Transfer},
    };

    use super::*;
    use crate::{
        Gesture, PageName, Screen, Shape, Touch, TouchKind,
        fake::{FakeCalendar, FakeStage},
        mark::Mark,
    };

    struct Rig {
        screen: Screen,
        stage: FakeStage,
        state: State,
        now: u64,
    }

    impl Rig {
        fn new() -> Self {
            let shape = Shape {
                width: 360.0,
                height: 780.0,
                density: 1.0,
                insets: [24.0, 0.0, 16.0, 0.0],
                typing: false,
                dark: false,
                reduced: false,
            };
            let mut state = State::new(Settings::default());
            (state.guide, state.keyboard) = (true, Setup::Off);
            let screen = Screen::new(Box::new(FakeCalendar), shape);
            let mut rig = Self { screen, stage: FakeStage::new(), state, now: 1_000 };
            rig.tell(|_| {});
            rig
        }

        fn tell(&mut self, change: impl FnOnce(&mut State)) {
            change(&mut self.state);
            self.screen.apply(Event::State(Box::new(self.state.clone())), Time::from_millis(self.now));
            self.settle();
        }

        fn settle(&mut self) {
            for _ in 0..40 {
                self.now += 50;
                self.screen.frame(Time::from_millis(self.now), &mut self.stage);
            }
        }

        /// 화면 낭독기로 읽히는 것. 짚어 주는 동안에는 뒤의 홈이 읽히지 않는다.
        fn names(&self) -> Vec<String> {
            self.screen.nodes().iter().map(|placed| placed.node.name.clone()).collect()
        }

        fn press(&mut self, name: &str) -> Vec<Order> {
            let found = self.screen.nodes().iter().find(|placed| placed.clicks && placed.node.name.starts_with(name));
            let key = found.unwrap_or_else(|| panic!("{name}: {:?}", self.names())).key;
            assert!(self.screen.perform(key, Gesture::Click, Time::from_millis(self.now)));
            self.settle();
            self.screen.take_orders()
        }

        fn points(&self) -> bool {
            self.names().iter().any(|name| name == say::home::guide_stop())
        }
    }

    fn ready() -> Engine {
        Engine::Ready(Ready {
            model: catalog::DEFAULT,
            description: String::new(),
            device: Device::Cpu,
            load_ms: 0,
            threads: 1,
            supports_style: true,
        })
    }

    #[test]
    fn what_is_lit_does_what_it_says() {
        let mut rig = Rig::new();
        assert!(rig.points());
        assert!(!rig.names().iter().any(|name| name == "설정"), "only the next thing can be reached");
        assert_eq!(rig.press("다운로드 "), [Order::Ask(Command::Download(catalog::DEFAULT))]);
        rig.tell(|s| s.model_mut(catalog::DEFAULT).file.transfer = Some(Transfer::default()));
        assert_eq!(rig.press(say::home::turn_on_keyboard()), [Order::Ask(Command::SetUpKeyboard)]);
        rig.tell(|s| {
            s.model_mut(catalog::DEFAULT).file.transfer = None;
            (s.engine, s.keyboard) = (ready(), Setup::Chosen);
        });
        let orders = rig.press(say::home::start_dictation());
        assert!(orders.contains(&Order::Ask(Command::Start { resume: false })), "{orders:?}");
        rig.tell(|s| s.hears = true);
        assert_eq!(rig.press("다운로드 "), [Order::Ask(Command::Download(catalog::DEFAULT_WRITER))]);
        rig.tell(|s| s.model_mut(catalog::DEFAULT_WRITER).file.transfer = Some(Transfer::default()));
        assert!(!rig.points(), "everything is done");
        assert!(rig.names().iter().any(|name| name == "설정"));
    }

    #[test]
    fn what_was_closed_comes_back_only_for_the_next_thing() {
        let mut rig = Rig::new();
        rig.press(say::sheets::close());
        rig.tell(|s| s.learned = true);
        assert!(!rig.points());
        // 음성 키보드에서 앱을 열어 미뤘으면 다음에는 같은 것을 짚는다.
        rig.tell(|s| s.guide = false);
        assert!(!rig.points());
        rig.tell(|s| s.guide = true);
        assert!(rig.points());
        rig.tell(|s| s.engine = ready());
        assert!(rig.points());
        assert_eq!(rig.press(say::home::guide_stop()), [Order::Ask(Command::StopGuide)]);
        rig.tell(|s| s.guide = false);
        assert!(!rig.points());
    }

    #[test]
    fn only_the_home_page_is_covered() {
        let mut rig = Rig::new();
        rig.press(say::sheets::close());
        rig.screen.go(Act::Open(PageName::Settings), Time::from_millis(rig.now));
        rig.tell(|s| s.engine = ready());
        assert!(!rig.points());
        rig.screen.go(Act::Open(PageName::Home), Time::from_millis(rig.now));
        rig.settle();
        assert!(rig.points());
    }

    #[test]
    fn a_window_takes_the_place_of_the_guide() {
        let mut rig = Rig::new();
        rig.tell(|s| (s.engine, s.keyboard, s.hears) = (ready(), Setup::Chosen, true));
        rig.press("다운로드 ");
        rig.screen.apply(Event::AsksToNotify(Notify::Received), Time::from_millis(rig.now));
        rig.settle();
        assert!(!rig.points());
        // 받기 시작하면 안내는 끝나지만 묻는 창은 남는다.
        rig.tell(|s| s.model_mut(catalog::DEFAULT_WRITER).file.transfer = Some(Transfer::default()));
        let asks = rig.names().iter().any(|name| name.starts_with(say::app::ask_notifications()));
        assert!(asks, "{:?}", rig.names());
    }

    #[test]
    fn what_was_held_when_the_guide_came_is_let_go() {
        let mut rig = Rig::new();
        rig.press(say::sheets::close());
        let nodes = rig.screen.nodes();
        let at = nodes.iter().find(|p| p.node.name == say::home::turn_on_keyboard()).unwrap().rect.center();
        rig.screen.touch(Touch { kind: TouchKind::Down, pointer: 0, x: at.0, y: at.1, at: Time::from_millis(rig.now) });
        rig.now += 60;
        rig.screen.frame(Time::from_millis(rig.now), &mut rig.stage);
        rig.tell(|s| s.model_mut(catalog::DEFAULT).file.transfer = Some(Transfer::default()));
        assert!(rig.points());
        rig.press(say::sheets::close());
        let shown = rig.screen.shown(Time::from_millis(rig.now));
        assert!(shown.iter().all(|shown| (shown.rect.w - shown.item.rect.w).abs() < 0.01), "nothing looks pressed");
    }

    #[test]
    fn the_lit_face_changes_its_height_little_by_little() {
        let mut rig = Rig::new();
        let raised = rig.screen.colors().raised;
        let height = |rig: &Rig| {
            let marks = rig.stage.placed().into_iter().flat_map(|(_, marks)| marks);
            let mut faces = marks.filter_map(|mark| match mark {
                Mark::Fill { rect, color, .. } if color == raised && rect.h > 80.0 => Some(rect.h),
                _ => None,
            });
            faces.next_back().expect("the face is lit")
        };
        let from = height(&rig);
        rig.state.model_mut(catalog::DEFAULT).file.transfer = Some(Transfer::default());
        rig.screen.apply(Event::State(Box::new(rig.state.clone())), Time::from_millis(rig.now));
        let mut seen = Vec::new();
        for _ in 0..40 {
            rig.screen.frame(Time::from_millis(rig.now), &mut rig.stage);
            rig.now += 16;
            seen.push(height(&rig));
        }
        let to = *seen.last().unwrap();
        assert!(from != to);
        let steps = || std::iter::once(&from).chain(&seen).zip(&seen).map(|(a, b)| (a - b).abs());
        assert!(steps().all(|step| step < (from - to).abs() * 0.6), "{from} {seen:?}");
    }
}
