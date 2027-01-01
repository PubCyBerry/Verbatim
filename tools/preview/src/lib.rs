//! 앱의 화면(`screen`)을 PC의 Chrome에서 보고 만져 보는 도구. 사용법은 `tools/preview/README.md`에 있다.
//!
//! 화면의 코드는 기기와 같고, 그리는 곳([`canvas`])과 앱([`verbatim_screen::sample`])만 다르다.

#![cfg(target_family = "wasm")]

mod board;
mod canvas;
mod design;
mod shots;
#[path = "../../../core/examples/svg/mod.rs"]
mod svg;

use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

use js_sys::Date;
use verbatim_core::{
    ipc::{Command, Event},
    paint::{Color, Rect, Ruler},
    say::{self, Locale},
    settings::Change,
    spring::FADE_OUT,
};
use verbatim_screen::{
    Act, Calendar, Field, Local, Next, Order, Placed, Screen, Shape, Time, Touch, TouchKind, Widths,
    fake::FakeCalendar,
    most_text,
    sample::{App, Case, pages, windows},
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure, convert::FromWasmAbi, prelude::wasm_bindgen};
use web_sys::{
    Document, EventTarget, HtmlElement, HtmlInputElement, HtmlSelectElement, KeyboardEvent, PointerEvent,
    UrlSearchParams,
};

use canvas::Canvas;

/// 흉내 내는 화면.
#[derive(Clone, Copy, PartialEq)]
struct Device {
    key: &'static str,
    name: &'static str,
    /// 짧은 변과 긴 변(dp).
    size: (f32, f32),
    /// 1 dp의 px.
    density: f32,
    /// 상태 표시줄과 내비게이션 막대, 앞면 카메라가 가리는 폭(dp)과 화면 키보드의 높이. 세로와 가로 순서다. 기기에서 잰 것이 아니라
    /// 눈으로 볼 때 쓰는 대강의 값이다.
    insets: [[f32; 4]; 2],
    keyboard: [f32; 2],
}

/// 첫 번째는 Galaxy S25(1080 x 2340), 두 번째는 갤럭시 탭 S7+(1752 x 2800). 뒤의 둘은 태블릿을 가로로 들고 둘로 나눈 화면이다.
const DEVICES: [Device; 4] = [
    Device {
        key: "phone",
        name: "전화기",
        size: (360.0, 780.0),
        density: 3.0,
        insets: [[32.0, 0.0, 24.0, 0.0], [24.0, 0.0, 24.0, 32.0]],
        keyboard: [300.0, 200.0],
    },
    tablet("tablet", "태블릿", (824.0, 1318.0)),
    tablet("half", "태블릿의 절반", (653.0, 824.0)),
    tablet("third", "태블릿의 3분의 1", (436.0, 824.0)),
];

const fn tablet(key: &'static str, name: &'static str, size: (f32, f32)) -> Device {
    Device { key, name, size, density: 2.125, insets: [[24.0, 0.0, 24.0, 0.0]; 2], keyboard: [340.0, 340.0] }
}
/// 누를 수 있는 것의 가장 작은 크기(dp).
const TOUCHABLE: f32 = 44.0;
/// 앱을 흉내 내는 간격.
const TICK_MS: i32 = 100;

const SWITCHES: [&str; 5] = ["dark", "wide", "reduced", "outlines", "english"];

/// 화면을 빌린 채로 할 수 없는 일. 입력란의 초점이 바뀌면 브라우저가 곧바로 이쪽을 다시 부른다.
enum Later {
    Edit(Option<Field>),
    Copy(String),
    Log(String),
}

/// 도구의 설정.
#[derive(Clone, Copy)]
struct Options {
    device: Device,
    dark: bool,
    wide: bool,
    /// 움직임을 줄일지 여부.
    reduced: bool,
    /// 화면 낭독기가 읽는 자리를 선으로 두를지 여부.
    outlines: bool,
    /// 화면의 글을 영어로 적을지 여부.
    english: bool,
    /// 글자 크기 설정.
    text: f32,
}

struct Preview {
    screen: Screen,
    canvas: Canvas,
    app: App,
    options: Options,
    typing: bool,
    /// 다음 프레임을 부탁해 두었는지 여부.
    waiting: bool,
    later: Vec<Later>,
    /// 그림으로 저장할 때의 시각. 같은 그림이 다시 나오도록 시계를 읽지 않는다.
    fixed: Option<Time>,
}

thread_local! {
    static PREVIEW: RefCell<Option<Preview>> = const { RefCell::new(None) };
}

/// 화면과 앱이 함께 쓰는 시계. 움직임을 자세히 보려고 느리게 가게 할 수 있다.
#[derive(Clone, Copy)]
struct Pace {
    /// 실제 시각과 그때 이 시계의 시각(초).
    since: (f64, f64),
    /// 실제보다 느린 정도.
    slow: f64,
}

thread_local! {
    static PACE: Cell<Pace> = const { Cell::new(Pace { since: (0.0, 0.0), slow: 1.0 }) };
}

impl Pace {
    /// 이벤트에 적힌 것과 같은 실제 시각.
    fn real() -> f64 {
        window().performance().expect("Chrome has a clock").now() / 1_000.0
    }

    fn at(self, real: f64) -> Time {
        Duration::from_secs_f64((self.since.1 + (real - self.since.0) / self.slow).max(0.0))
    }

    /// 지금부터 `slow`배 느리게 간다. 시각은 건너뛰지 않는다.
    fn set(slow: f64) {
        let real = Self::real();
        PACE.set(Self { since: (real, now().as_secs_f64()), slow });
    }
}

/// 이 시계로 읽은 지금(epoch ms).
fn date() -> u64 {
    let performance = window().performance().expect("Chrome has a clock");
    performance.time_origin() as u64 + now().as_millis() as u64
}

struct Clock;

impl Calendar for Clock {
    fn now(&self) -> u64 {
        date()
    }

    fn local(&self, epoch_ms: u64) -> Local {
        let date = Date::new(&JsValue::from_f64(epoch_ms as f64));
        let offset_ms = date.get_timezone_offset() * 60_000.0;
        Local {
            year: date.get_full_year() as i32,
            month: date.get_month() + 1,
            day: date.get_date(),
            hour: date.get_hours(),
            minute: date.get_minutes(),
            days: ((epoch_ms as f64 - offset_ms) / 86_400_000.0).floor() as i64,
        }
    }
}

impl Options {
    fn read() -> Self {
        let [dark, wide, reduced, outlines, english] = SWITCHES.map(|id| element::<HtmlInputElement>(id).checked());
        let text = element::<HtmlSelectElement>("text").value().parse().unwrap_or(1.0);
        let chosen = element::<HtmlSelectElement>("device").value();
        let device = DEVICES.into_iter().find(|device| device.key == chosen).unwrap_or(DEVICES[0]);
        Self { device, dark, wide, reduced, outlines, english, text }
    }

    /// 화면의 글을 적는 언어.
    fn locale(self) -> Locale {
        if self.english { Locale::English } else { Locale::Korean }
    }

    /// 글자의 배율. 좁은 화면에서는 기기에서처럼 덜 키운다.
    fn text(self) -> f32 {
        self.text.min(most_text(self.size().0))
    }

    /// 화면의 폭과 높이(dp).
    fn size(self) -> (f32, f32) {
        let (short, long) = self.device.size;
        if self.wide { (long, short) } else { (short, long) }
    }

    fn shape(self, typing: bool) -> Shape {
        let (width, height) = self.size();
        let (turn, density) = (usize::from(self.wide), self.device.density);
        let mut insets = self.device.insets[turn];
        if typing {
            insets[2] = self.device.keyboard[turn];
        }
        Shape {
            width: (width * density).round(),
            height: (height * density).round(),
            density,
            insets: insets.map(|dp| dp * density),
            typing,
            dark: self.dark,
            reduced: self.reduced,
        }
    }
}

impl Preview {
    fn now(&self) -> Time {
        self.fixed.unwrap_or_else(now)
    }

    /// 지금(epoch ms).
    fn date(&self) -> u64 {
        self.fixed.map_or_else(date, |time| FakeCalendar.now() + time.as_millis() as u64)
    }

    fn apply(&mut self, events: Vec<Event>) {
        let now = self.now();
        events.into_iter().for_each(|event| self.screen.apply(event, now));
    }

    /// 화면이 시킨 일을 한다. 앱이 답을 보내 다시 그려야 하면 `true`.
    fn obey(&mut self) -> bool {
        let (now, date) = (self.now(), self.date());
        let mut answered = false;
        loop {
            let orders = self.screen.take_orders();
            if orders.is_empty() {
                return answered;
            }
            for order in orders {
                match order {
                    Order::Ask(command) => {
                        self.later.push(Later::Log(format!("{command:?}")));
                        // 고르지 않으면 "영어"를 켰는지에 따른다. 앱에서는 휴대폰의 언어가 그 자리에 있다.
                        if let Command::Change(Change::Locale(chosen)) = &command {
                            say::choose(chosen.unwrap_or(Options::read().locale()));
                        }
                        let events = self.app.ask(command, date);
                        answered |= !events.is_empty();
                        self.apply(events);
                    }
                    Order::Measure(texts) => {
                        let mut measured = Vec::new();
                        for (letters, face) in texts {
                            let mut widths = Vec::new();
                            self.canvas.widths(&letters, face, &mut widths);
                            measured.push(Widths { letters, face, widths });
                        }
                        self.screen.measured(measured, now);
                        answered = true;
                    }
                    Order::Edit(field) => self.later.push(Later::Edit(field)),
                    Order::Copy(text) => self.later.push(Later::Copy(text)),
                    // 미리 보기의 입력란은 칸이 멈춘 뒤의 자리에 놓는다.
                    Order::CarryField(..) | Order::Select(_) | Order::SlideSelection(_) | Order::Feel(_) => {
                        self.later.push(Later::Log(format!("{order:?}")));
                    }
                }
            }
        }
    }

    /// 목록에서 고른 페이지와 그 위의 창을 연다. 내용이 보이도록 기록을 받아 두고 받아쓰기도 시작한다.
    fn open(&mut self, page: &str, over: &str) {
        let (now, record) = (self.now(), self.app.newest());
        while self.screen.back(now) {}
        let mut asks = vec![Command::OpenRecord(record)];
        if page == "dictation" && !self.app.listening() {
            asks.push(Command::Start { resume: false });
        }
        for command in asks {
            let events = self.app.ask(command, self.date());
            self.apply(events);
        }
        if let Some((.., page)) = pages(record).into_iter().find(|(key, ..)| *key == page) {
            self.screen.go(Act::Open(page), now);
        }
        if let Some((.., window)) = windows(record).into_iter().find(|(key, ..)| *key == over) {
            self.screen.go(Act::Show(window), now);
        }
    }

    fn resize(&mut self) {
        let shape = self.options.shape(self.typing);
        self.canvas.resize(shape.width, shape.height, self.options.text());
        let now = self.now();
        self.screen.resize(shape, now);
    }

    fn frame(&mut self) {
        let now = self.now();
        let next = self.screen.frame(now, &mut self.canvas);
        let outlines =
            if self.options.outlines { outlines(self.screen.nodes(), self.options.device.density) } else { Vec::new() };
        self.canvas.show(self.screen.colors().canvas, &outlines);
        self.later.extend(self.canvas.take_faults().into_iter().map(|fault| Later::Log(format!("잘못: {fault}"))));
        if self.obey() {
            return self.wait();
        }
        match next {
            Next::Vsync => self.wait(),
            Next::At(time) => {
                let delay = (time.saturating_sub(self.now()).as_millis() as f64 * PACE.get().slow) as i32;
                let wake = Closure::once_into_js(|| with(|_| {}));
                let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(wake.unchecked_ref(), delay);
            }
            Next::Rest => {}
        }
    }

    /// 다음 프레임에 그린다.
    fn wait(&mut self) {
        if !std::mem::replace(&mut self.waiting, true) {
            let frame = Closure::once_into_js(|| {
                run(|preview| {
                    preview.waiting = false;
                    preview.frame();
                });
            });
            let _ = window().request_animation_frame(frame.unchecked_ref());
        }
    }
}

/// `change`를 하고 다음 프레임에 그린다.
fn with(change: impl FnOnce(&mut Preview)) {
    run(|preview| {
        change(preview);
        preview.obey();
        preview.wait();
    });
}

fn run(change: impl FnOnce(&mut Preview)) {
    let later = PREVIEW.with_borrow_mut(|preview| {
        let Some(preview) = preview else { return Vec::new() };
        change(preview);
        std::mem::take(&mut preview.later)
    });
    for later in later {
        match later {
            Later::Edit(field) => edit(field),
            Later::Copy(text) => {
                let _ = window().navigator().clipboard().write_text(&text);
                log(&format!("복사: {text}"));
            }
            Later::Log(line) => log(&line),
        }
    }
}

#[wasm_bindgen(start)]
fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&info.to_string().into());
        log(&info.to_string());
    }));
    if let Some(only) = window().location().hash().unwrap_or_default().strip_prefix("#shots") {
        return shots::show(only.trim_start_matches('='));
    }
    if window().location().hash().is_ok_and(|hash| hash == "#design") {
        return design::show();
    }
    fill("page", pages(0).iter().map(|(key, name, _)| (*key, *name)));
    fill("window", [("", "없음")].into_iter().chain(windows(0).iter().map(|(key, name, _)| (*key, *name))));
    fill("device", DEVICES.iter().map(|device| (device.key, device.name)));
    fill("case", Case::ALL.iter().map(|(key, name, _)| (*key, *name)));
    restore();

    let options = Options::read();
    say::choose(options.locale());
    let chosen = element::<HtmlSelectElement>("case").value();
    let case = Case::ALL.iter().find(|(key, ..)| *key == chosen).map_or(Case::Usual, |(.., case)| *case);
    let app = App::new(case, date());
    let mut screen = Screen::new(Box::new(Clock), options.shape(false));
    app.start().into_iter().for_each(|event| screen.apply(event, now()));
    let canvas = Canvas::new(element("screen"), options.device.density);
    PREVIEW.set(Some(Preview {
        screen,
        canvas,
        app,
        options,
        typing: false,
        waiting: false,
        later: Vec::new(),
        fixed: None,
    }));
    changed(true);
    listen();
    let tick = Closure::<dyn FnMut()>::new(|| {
        run(|preview| {
            let events = preview.app.tick(date());
            if !events.is_empty() {
                preview.apply(events);
                preview.obey();
                preview.wait();
            }
        });
    });
    let _ = window().set_interval_with_callback_and_timeout_and_arguments_0(tick.as_ref().unchecked_ref(), TICK_MS);
    tick.forget();
}

/// 도구의 설정이 바뀌었다. `page`면 고른 페이지와 창도 연다.
fn changed(page: bool) {
    let options = Options::read();
    Pace::set(element::<HtmlSelectElement>("speed").value().parse().unwrap_or(1.0));
    let style = element::<HtmlElement>("screen").style();
    let (width, height) = options.size();
    let _ = style.set_property("width", &format!("{width}px"));
    let _ = style.set_property("height", &format!("{height}px"));
    let [name, over] = ["page", "window"].map(|id| element::<HtmlSelectElement>(id).value());
    with(|preview| {
        preview.options = options;
        preview.resize();
        if page {
            preview.open(&name, &over);
        }
    });
    remember(&name, &over);
}

/// 새로 고쳐도 같은 화면이 나오게 주소에 적는다.
fn remember(page: &str, over: &str) {
    let [device, case, text, speed] =
        ["device", "case", "text", "speed"].map(|id| element::<HtmlSelectElement>(id).value());
    let mut hash = format!("page={page}&device={device}&case={case}&text={text}&speed={speed}");
    if !over.is_empty() {
        hash += &format!("&window={over}");
    }
    for id in SWITCHES.into_iter().filter(|id| element::<HtmlInputElement>(id).checked()) {
        hash += &format!("&{id}=1");
    }
    let _ = window().location().set_hash(&hash);
}

fn restore() {
    let hash = window().location().hash().unwrap_or_default();
    let known = UrlSearchParams::new_with_str(hash.trim_start_matches('#')).expect("a string can be parsed");
    for id in ["page", "window", "device", "case", "text", "speed"] {
        if let Some(value) = known.get(id) {
            element::<HtmlSelectElement>(id).set_value(&value);
        }
    }
    for id in SWITCHES {
        element::<HtmlInputElement>(id).set_checked(known.has(id));
    }
}

fn listen() {
    let screen = element::<HtmlElement>("screen");
    for (name, kind) in [
        ("pointerdown", TouchKind::Down),
        ("pointermove", TouchKind::Move),
        ("pointerup", TouchKind::Up),
        ("pointercancel", TouchKind::Cancel),
    ] {
        on(&screen, name, move |event: PointerEvent| {
            match kind {
                TouchKind::Down if event.button() != 0 => return,
                // 화면의 밖으로 나가도 손을 뗄 때까지 받는다.
                TouchKind::Down => drop(element::<HtmlElement>("screen").set_pointer_capture(event.pointer_id())),
                // 누르지 않은 마우스가 지나가는 것은 손가락에 없는 일이다.
                TouchKind::Move if event.buttons() & 1 == 0 => return,
                _ => {}
            }
            let touch = Touch {
                kind,
                pointer: event.pointer_id(),
                x: event.offset_x() as f32,
                y: event.offset_y() as f32,
                at: PACE.get().at(event.time_stamp() / 1_000.0),
            };
            with(|preview| {
                let density = preview.options.device.density;
                preview.screen.touch(Touch { x: touch.x * density, y: touch.y * density, ..touch });
            });
        });
    }
    // 기기, 상황, 언어는 앱과 화면을 처음부터 다시 만들어야 바뀐다.
    for id in ["device", "case", "english"] {
        on(&element::<HtmlElement>(id), "change", |_: web_sys::Event| {
            changed(false);
            let _ = window().location().reload();
        });
    }
    for id in ["page", "window"] {
        on(&element::<HtmlElement>(id), "change", |_: web_sys::Event| changed(true));
    }
    for id in SWITCHES.into_iter().chain(["text", "speed"]) {
        on(&element::<HtmlElement>(id), "change", |_: web_sys::Event| changed(false));
    }
    on(&element::<HtmlElement>("back"), "click", |_: web_sys::Event| back());
    let field = element::<HtmlInputElement>("field");
    on(&field, "input", |_: web_sys::Event| {
        let text = element::<HtmlInputElement>("field").value();
        with(|preview| preview.screen.typed(&text, now()));
    });
    on(&field, "focus", |_: web_sys::Event| typing(true));
    on(&field, "blur", |_: web_sys::Event| typing(false));
    // 한글을 조합하는 동안의 Enter는 글자를 정하는 것이다.
    on(&field, "keydown", |event: KeyboardEvent| {
        if event.key() == "Enter" && !event.is_composing() {
            with(|preview| preview.screen.submitted(now()));
        }
    });
    on(&document(), "keydown", |event: KeyboardEvent| {
        if event.key() == "Escape" {
            back();
        }
    });
}

fn back() {
    with(|preview| {
        if !preview.screen.back(now()) {
            preview.later.push(Later::Log("홈 화면으로 나감".to_owned()));
        }
    });
}

/// 화면 키보드가 열렸는지에 맞춰 아래쪽을 비운다.
fn typing(on: bool) {
    with(|preview| {
        preview.typing = on;
        preview.resize();
    });
}

/// 화면이 정한 자리에 입력란을 놓는다.
fn edit(field: Option<Field>) {
    let input = element::<HtmlInputElement>("field");
    let Some(Field { rect, text, name, face, waits, .. }) = field else { return input.set_hidden(true) };
    let style = input.style();
    let kind = face.style.value();
    let options = Options::read();
    let (size, density) = (kind.size * options.text(), options.device.density);
    for (name, value) in [
        ("left", rect.x / density),
        ("top", rect.y / density),
        ("width", rect.w / density),
        ("height", rect.h / density),
        ("font-size", size),
        ("letter-spacing", size * kind.spacing),
    ] {
        let _ = style.set_property(name, &format!("{value}px"));
    }
    let _ = style.set_property("font-weight", &face.weight().to_string());
    let _ = input.set_attribute("aria-label", &name);
    if input.hidden() {
        input.set_value(&text);
        input.set_hidden(false);
        // 빠르기에 맞춰 앱과 같은 때에 드러낸다.
        let slow = PACE.get().slow;
        let [fade, waits] = [FADE_OUT, waits].map(|time| time.as_secs_f64() * slow);
        let shows = if waits > 0.0 { format!("show {fade}s {waits}s backwards") } else { "none".to_owned() };
        let _ = style.set_property("animation", &shows);
        let _ = input.focus();
    }
}

/// 화면 낭독기가 읽는 자리. 누를 수 있는 것은 초록, 그 가운데 작은 것은 빨강, 나머지는 파랑이다.
fn outlines(nodes: &[Placed], density: f32) -> Vec<(Rect, Color)> {
    let least = TOUCHABLE * density - 0.5;
    let color = |placed: &Placed| match (placed.clicks, placed.rect.w < least || placed.rect.h < least) {
        (true, true) => Color(0xffff_2020),
        (true, false) => Color(0xff20_a040),
        (false, _) => Color(0xff80_80ff),
    };
    nodes.iter().map(|placed| (placed.rect, color(placed))).collect()
}

fn log(line: &str) {
    let list = element::<HtmlElement>("log");
    let item = document().create_element("li").expect("a list item can be made");
    item.set_text_content(Some(line));
    let _ = list.prepend_with_node_1(&item);
    while list.child_element_count() > 200 {
        list.last_element_child().expect("the list is not empty").remove();
    }
}

fn fill<'a>(id: &str, options: impl Iterator<Item = (&'a str, &'a str)>) {
    let html: String = options.map(|(key, name)| format!("<option value=\"{key}\">{name}</option>")).collect();
    element::<HtmlElement>(id).set_inner_html(&html);
}

fn on<E: FromWasmAbi + 'static>(target: &EventTarget, name: &str, act: impl FnMut(E) + 'static) {
    let act = Closure::<dyn FnMut(E)>::new(act);
    let _ = target.add_event_listener_with_callback(name, act.as_ref().unchecked_ref());
    act.forget();
}

fn now() -> Time {
    PACE.get().at(Pace::real())
}

fn window() -> web_sys::Window {
    web_sys::window().expect("this runs in a page")
}

fn document() -> Document {
    window().document().expect("the window has a document")
}

fn element<T: JsCast>(id: &str) -> T {
    let found = document().get_element_by_id(id).unwrap_or_else(|| panic!("index.html has no #{id}"));
    found.dyn_into().unwrap_or_else(|_| panic!("#{id} is another kind of element"))
}
