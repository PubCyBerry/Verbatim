//! 모든 페이지와 창을 창 없이 그려 PNG로 저장한다. `cargo xtask preview --shots`의 그림과 이름, 크기, 자료가 같아 하나씩 견줄 수 있다.
//!
//! ```text
//! cargo run -p verbatim-win-screen --example shots -- <폴더> [이름에 들어 있는 글] [글꼴]
//! ```
#![cfg(windows)]

use std::{path::Path, time::Duration};

use verbatim_core::{
    ipc::{Command, Event},
    paint::Ruler,
};
use verbatim_screen::{
    Act, Calendar, Order, Screen, Shape, Time, Widths,
    fake::FakeCalendar,
    sample::{App, Case, pages, windows},
};
use verbatim_win_screen::{Canvas, Gpu};
use windows::{
    Win32::{
        Foundation::GENERIC_WRITE,
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
            WICBitmapEncoderNoCache,
        },
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
    },
    core::{HSTRING, Result},
};

/// 이름의 끝, 짧은 변과 긴 변(dp), 1 dp의 px, 세로와 가로에서 가려지는 폭. `tools/preview/src/lib.rs`의 `DEVICES`와 같다.
type Device = (&'static str, (f32, f32), f32, [[f32; 4]; 2]);
const DEVICES: [Device; 4] = [
    ("", (360.0, 780.0), 3.0, [[32.0, 0.0, 24.0, 0.0], [24.0, 0.0, 24.0, 32.0]]),
    ("-tablet", (824.0, 1318.0), 2.125, [[24.0, 0.0, 24.0, 0.0]; 2]),
    ("-half", (653.0, 824.0), 2.125, [[24.0, 0.0, 24.0, 0.0]; 2]),
    ("-third", (436.0, 824.0), 2.125, [[24.0, 0.0, 24.0, 0.0]; 2]),
];
const TEXTS: [f32; 3] = [1.0, 1.3, 2.0];
const SETTLE: Duration = Duration::from_secs(3);
const STEP: Duration = Duration::from_millis(100);
const SPEAK: Duration = Duration::from_secs(9);

struct Show {
    screen: Screen,
    canvas: Canvas,
    app: App,
    now: Time,
}

impl Show {
    fn date(&self) -> u64 {
        FakeCalendar.now() + self.now.as_millis() as u64
    }

    fn apply(&mut self, events: Vec<Event>) {
        events.into_iter().for_each(|event| self.screen.apply(event, self.now));
    }

    fn ask(&mut self, command: Command) {
        let events = self.app.ask(command, self.date());
        self.apply(events);
    }

    fn obey(&mut self) {
        loop {
            let orders = self.screen.take_orders();
            if orders.is_empty() {
                return;
            }
            for order in orders {
                match order {
                    Order::Ask(command) => self.ask(command),
                    Order::Measure(texts) => {
                        let measure = |(letters, face)| {
                            let mut widths = Vec::new();
                            self.canvas.widths(&letters, face, &mut widths);
                            Widths { letters, face, widths }
                        };
                        let measured = texts.into_iter().map(measure).collect();
                        self.screen.measured(measured, self.now);
                    }
                    _ => {}
                }
            }
        }
    }
}

fn draw(page: &str, over: &str, shape: Shape, text: f32, family: &str) -> Result<Vec<u8>> {
    let canvas = Canvas::new(Gpu::software()?, family, shape.density, text)?;
    let screen = Screen::new(Box::new(FakeCalendar), shape);
    let mut show = Show { screen, canvas, app: App::new(Case::Usual, FakeCalendar.now()), now: Time::ZERO };
    let first = show.app.start();
    show.apply(first);
    let record = show.app.newest();
    show.ask(Command::OpenRecord(record));
    if page == "dictation" {
        show.ask(Command::Start { resume: false });
    }
    if let Some((.., page)) = pages(record).into_iter().find(|(key, ..)| *key == page) {
        show.screen.go(Act::Open(page), show.now);
    }
    if let Some((.., window)) = windows(record).into_iter().find(|(key, ..)| *key == over) {
        show.screen.go(Act::Show(window), show.now);
    }
    show.obey();
    let sheet = show.canvas.gpu().sheet(shape.width as u32, shape.height as u32)?;
    let end = if page == "dictation" { SPEAK } else { SETTLE };
    while show.now < end {
        show.now += STEP;
        let events = show.app.tick(show.date());
        show.apply(events);
        show.screen.frame(show.now, &mut show.canvas);
        show.obey();
    }
    show.canvas.show(&sheet, show.screen.colors().canvas)?;
    show.canvas.gpu().read(&sheet)
}

fn save(path: &Path, (width, height): (u32, u32), pixels: &[u8]) -> Result<()> {
    // SAFETY: 받은 것은 참조를 세는 COM 객체이고, 넘긴 값은 부르는 동안 살아 있다.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.expect("the call succeeded");
        frame.Initialize(None)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(height, width * 4, pixels)?;
        frame.Commit()?;
        encoder.Commit()
    }
}

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let folder = Path::new(arguments.first().expect("the first argument is a folder"));
    let only = arguments.get(1).map_or("", String::as_str);
    let family = arguments.get(2).map_or(verbatim_win_screen::family()?, String::as_str);
    std::fs::create_dir_all(folder).expect("the folder can be made");
    // SAFETY: 프로그램이 끝날 때까지 연다.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let pages = pages(0).map(|(key, ..)| (key.to_owned(), key, ""));
    let windows = windows(0).map(|(key, ..)| (format!("window-{key}"), "record", key));
    let all: Vec<_> = pages.into_iter().chain(windows).collect();
    for (last, (short, long), density, insets) in DEVICES {
        for (key, page, over) in &all {
            for (wide, turn) in [(false, "tall"), (true, "wide")] {
                for (dark, color) in [(false, "light"), (true, "dark")] {
                    for text in TEXTS {
                        let name = format!("{key}-{color}-{text:.1}-{turn}{last}");
                        let plain = !dark && text == 1.0;
                        if !(last.is_empty() || plain) || !name.contains(only) {
                            continue;
                        }
                        let (width, height) = if wide { (long, short) } else { (short, long) };
                        let shape = Shape {
                            width: (width * density).round(),
                            height: (height * density).round(),
                            density,
                            insets: insets[usize::from(wide)].map(|dp| dp * density),
                            typing: false,
                            dark,
                            reduced: false,
                        };
                        let pixels = draw(page, over, shape, text, family)?;
                        let size = (shape.width as u32, shape.height as u32);
                        save(&folder.join(format!("{name}.png")), size, &pixels)?;
                    }
                }
            }
        }
    }
    Ok(())
}
