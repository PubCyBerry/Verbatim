//! Windows에는 NPU와 음성 키보드가 없다. 화면은 운영체제를 묻지 않고 앱이 알려 준 상태만 보므로, 둘이 없는 상태로 모든 페이지를 열어 그런 말이
//! 나오지 않는지 본다.

use std::time::Duration;

use verbatim_core::{
    appearance::Appearance,
    device::Device,
    ipc::{Command, Event},
    keyboard::Setup,
    record::Source,
    state::{Engine, State},
};
use verbatim_screen::{
    Act, Calendar, Screen, Shape,
    fake::{FakeCalendar, FakeStage},
    sample::{App, Case, pages},
};

/// 음성 키보드의 설정이라 Windows에서는 열 수 없는 페이지.
const ONLY_ON_PHONES: [&str; 3] = ["gestures", "typing", "autofill"];
const WORDS: [&str; 6] = ["NPU", "키보드", "휴대폰", "Galaxy", "S25", "전사 시간"];
/// 앱에 든 낱말 목록의 출처. 어디에서나 적는다.
const CREDIT: &str = "낱말 목록은";

// "휴대폰 설정 따르기"는 Windows에서 빌드하면 "Windows 설정 따르기"가 된다. 시험은 다른 운영체제에서도 돌아 이 글은 보지 않는다.

fn on_windows(mut state: Box<State>) -> Box<State> {
    (state.keyboard, state.npu, state.npu_blocked, state.autofill) = (Setup::Unsupported, None, false, None);
    state.models.iter_mut().for_each(|model| model.npu = None);
    if let Engine::Ready(ready) = &mut state.engine {
        ready.device = Device::Cpu;
    }
    state
}

#[test]
fn nothing_about_phones_is_said_on_windows() {
    let shape = Shape {
        width: 1000.0,
        height: 4000.0,
        density: 1.0,
        insets: [0.0; 4],
        typing: false,
        dark: false,
        reduced: true,
    };
    let mut found = Vec::new();
    for (case, _, kind) in Case::ALL {
        for (key, ..) in pages(0).into_iter().filter(|(key, ..)| !ONLY_ON_PHONES.contains(key)) {
            let mut app = App::new(kind, FakeCalendar.now());
            let (mut screen, mut stage) = (Screen::new(Box::new(FakeCalendar), shape), FakeStage::new());
            let (record, now) = (app.newest(), Duration::from_secs(1));
            let mut events = app.start();
            events.extend(app.ask(Command::OpenRecord(record), FakeCalendar.now()));
            for event in events {
                let event = match event {
                    Event::State(state) => Event::State(on_windows(state)),
                    // 예시의 기록 가운데에는 음성 키보드로 쓴 것이 있다.
                    Event::Records(mut records) => {
                        records.iter_mut().for_each(|record| record.source = Source::App);
                        Event::Records(records)
                    }
                    event => event,
                };
                screen.apply(event, now);
            }
            let (.., page) = pages(record).into_iter().find(|(name, ..)| *name == key).unwrap();
            screen.go(Act::Open(page), now);
            for step in 0..3 {
                screen.frame(now + Duration::from_millis(100 * step), &mut stage);
            }
            let texts =
                screen.nodes().iter().flat_map(|placed| [Some(placed.node.name.clone()), placed.node.value.clone()]);
            let told = texts.flatten().filter(|text| {
                !text.contains(CREDIT)
                    && *text != Appearance::System.label()
                    && WORDS.iter().any(|word| text.contains(word))
            });
            found.extend(told.map(|text| format!("{case} {key}: {text}")));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
