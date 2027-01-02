//! 앱의 화면을 보여 주는 창.
//!
//! 창은 스레드 하나를 혼자 쓴다. 닫으면 그 스레드가 끝나며 화면, 글리프, 그래픽 메모리가 모두 돌아온다.

use std::{
    cell::RefCell,
    mem::{self, ManuallyDrop},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicIsize, Ordering},
        mpsc,
    },
    thread,
    time::Instant,
};

use verbatim_core::{
    ipc::{Command, Event},
    paint::{Face, Letters, Metrics, Ruler},
};
use verbatim_screen::{Field, Next, Order, PageName, Screen, Shape, Time, Touch, TouchKind, Widths};
use windows::{
    Win32::{
        Foundation::{DXGI_STATUS_OCCLUDED, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Direct2D::{
                Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT},
                D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1,
            },
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Dxgi::{
                Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC},
                DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_NONE, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
                DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIDevice1,
                IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
            },
            Gdi::{
                GetMonitorInfoW, HDC, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
                ValidateRect,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::{
                GetKeyState, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW, ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_CONTROL,
                VK_ESCAPE, VK_MENU, VK_NEXT, VK_PRIOR, VK_PROCESSKEY, VK_RCONTROL, VK_RMENU,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Interface, Result, w},
};

use crate::{
    canvas::Canvas,
    field,
    fonts::{Fonts, family, sizes},
    gpu::{Gpu, PLAIN},
    system::{Taste, WindowsCalendar},
};

/// 다른 스레드가 이 창에 맡긴 것이 있다.
const WAKE: u32 = WM_APP;
/// 처음 여는 크기와 가장 작은 크기(dp).
const SIZE: (f32, f32) = (1000.0, 760.0);
/// 페이지 하나만 보이는 창을 처음 여는 크기. 높이는 보일 때 내용에 맞춘다.
const SMALL: (f32, f32) = (436.0, 480.0);
const LEAST: (f32, f32) = (360.0, 480.0);
/// 가려진 창을 다시 그려 볼 때까지 기다리는 시간(ms).
const HIDDEN: u32 = 200;
/// 휠을 한 칸 굴릴 때 미는 거리(dp).
const NOTCH: f32 = 100.0;

/// 창이 앱에 부탁하는 것. 창의 스레드에서 부르므로 오래 걸리는 일은 다른 스레드에 넘긴다.
pub trait Host: Send {
    fn ask(&self, command: Command);

    /// 글을 클립보드에 넣는다.
    fn copy(&self, text: String);

    /// 창이 닫혔다.
    fn closed(&self);
}

enum Note {
    Event(Box<Event>),
    Measured(Fit, Vec<Widths>),
    Show,
    Close,
}

/// 글의 폭이 달라지는 조건.
#[derive(Clone, Debug, PartialEq)]
struct Fit {
    family: String,
    scale: f32,
}

/// 열린 창. 어느 스레드에서나 쓸 수 있고, 버려도 창은 닫히지 않는다.
#[derive(Clone)]
pub struct Window {
    notes: Notes,
}

#[derive(Clone)]
struct Notes {
    sender: Arc<Mutex<mpsc::Sender<Note>>>,
    /// 창의 손잡이. 아직 없거나 닫혔으면 0이다.
    window: Arc<AtomicIsize>,
}

impl Notes {
    fn send(&self, note: Note) {
        // 창이 닫혔으면 받을 곳이 없다.
        let _ = self.sender.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).send(note);
        let window = self.window.load(Ordering::Acquire);
        if window != 0 {
            // SAFETY: 손잡이가 그사이 없어졌으면 오류를 돌려줄 뿐이다.
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WAKE, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Window {
    /// 홈부터 모두 보이거나 다른 페이지 `page` 하나만 보이는 창을 만든다. [`Self::show`]를 부를 때까지 보이지 않는다. 첫 이벤트(`State`, `Records` 등)는 부른 쪽이 이어서 보낸다.
    pub fn open(title: &str, page: PageName, host: impl Host + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        let notes = Notes { sender: Arc::new(Mutex::new(sender)), window: Arc::default() };
        let (title, own) = (HSTRING::from(title), notes.clone());
        let work = move || {
            // 창을 만들지 못했어도 닫힌 것으로 알려 앱이 다시 열 수 있게 한다.
            let host: Rc<dyn Host> = Rc::new(host);
            let _ = run(&title, page, host.clone(), &own, receiver);
            own.window.store(0, Ordering::Release);
            host.closed();
        };
        thread::Builder::new().name("verbatim-screen".to_owned()).spawn(work).expect("a thread can be started");
        Self { notes }
    }

    pub fn send(&self, event: Event) {
        self.notes.send(Note::Event(Box::new(event)));
    }

    /// 창을 보이고 맨 앞으로 가져온다.
    pub fn show(&self) {
        self.notes.send(Note::Show);
    }

    pub fn close(&self) {
        self.notes.send(Note::Close);
    }
}

/// 창에 그리는 곳. 그래픽 장치를 잃으면 통째로 다시 만든다.
struct Surface {
    canvas: Canvas,
    chain: IDXGISwapChain1,
    /// 크기를 바꾸는 동안에는 없다.
    target: Option<ID2D1Bitmap1>,
    /// 장치를 `chain`보다 오래 둔다.
    _device: IDXGIDevice1,
}

impl Surface {
    fn new(window: HWND, fit: &Fit, density: f32) -> Result<Self> {
        let gpu = Gpu::new()?;
        let device: IDXGIDevice1 = gpu.device.cast()?;
        let kind = DXGI_SWAP_CHAIN_DESC1 {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            // 크기를 바꾸는 동안 앞의 그림이 늘어나 보이지 않는다.
            Scaling: DXGI_SCALING_NONE,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        // SAFETY: 받은 것은 참조를 세는 COM 객체이고, 창은 이 스레드가 만들어 아직 열려 있다.
        let chain = unsafe {
            // 기다리는 프레임이 쌓이면 손가락을 늦게 따라간다.
            device.SetMaximumFrameLatency(1)?;
            let adapter: IDXGIAdapter = device.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let chain = factory.CreateSwapChainForHwnd(&device, window, &kind, None, None)?;
            factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER)?;
            chain
        };
        let scale = fit.scale / density;
        let canvas = Canvas::new(gpu, &fit.family, density, scale)?;
        Ok(Self { canvas, chain, target: None, _device: device })
    }

    /// 창의 크기가 바뀌었다.
    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        // 앞의 버퍼를 가리키는 것이 남아 있으면 크기를 바꿀 수 없다.
        self.target = None;
        // SAFETY: 위에서 버퍼를 모두 놓았다.
        unsafe { self.chain.ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)) }
    }

    fn target(&mut self) -> Result<ID2D1Bitmap1> {
        if let Some(target) = &self.target {
            return Ok(target.clone());
        }
        let kind = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: PLAIN,
            dpiY: PLAIN,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: ManuallyDrop::new(None),
        };
        // SAFETY: 받은 것은 참조를 세는 COM 객체다.
        let target = unsafe {
            let buffer: IDXGISurface = self.chain.GetBuffer(0)?;
            self.canvas.gpu().context.CreateBitmapFromDxgiSurface(&buffer, Some(&kind))?
        };
        self.target = Some(target.clone());
        Ok(target)
    }

    /// 그린 것을 보인다. 다른 창에 가려져 보이지 않으면 `false`.
    fn show(&mut self, screen: &Screen) -> Result<bool> {
        let target = self.target()?;
        self.canvas.paint(&target, screen.colors().canvas)?;
        // SAFETY: 이 스레드만 쓰는 객체다.
        let shown = unsafe { self.chain.Present(1, DXGI_PRESENT(0)) };
        shown.ok()?;
        Ok(shown != DXGI_STATUS_OCCLUDED)
    }
}

/// 창의 스레드가 갖고 있는 것.
struct State {
    window: HWND,
    /// 1 dp의 px. 창이 있는 모니터를 따른다.
    density: f32,
    notes: Notes,
    receiver: mpsc::Receiver<Note>,
    screen: Screen,
    /// 그릴 수 없으면 `None`. 다음에 그릴 때 다시 만든다.
    surface: Option<Surface>,
    taste: Taste,
    /// 제목 줄이 어두운 모드인지 여부.
    dark_title: bool,
    family: String,
    since: Instant,
    next: Next,
    /// 가려져 있어 띄엄띄엄 그리는지 여부.
    hidden: bool,
    /// 보일 때 높이를 내용에 맞출지 여부.
    fits: bool,
    /// 이미 재고 있는 글.
    measuring: Option<(Fit, Vec<(Letters, Face)>)>,
}

/// 창의 상태를 빌린 채로 할 수 없는 일. Windows가 곧바로 [`procedure`]를 다시 부른다.
enum Later {
    Ask(Command),
    Copy(String),
    Edit(Option<(Field, Metrics)>),
    Carry(f32, f32),
    /// 안쪽의 높이를 이만큼으로 바꾼다(px). 화면을 넘으면 넘지 않게 줄이고 위로 옮긴다.
    Fit(i32),
    Show,
    Close,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static HOST: RefCell<Option<Rc<dyn Host>>> = const { RefCell::new(None) };
}

impl State {
    fn now(&self) -> Time {
        self.since.elapsed()
    }

    fn fit(&self) -> Fit {
        Fit { family: self.family.clone(), scale: self.density * self.taste.text }
    }

    fn shape(&self) -> Shape {
        let mut room = RECT::default();
        // SAFETY: 적을 자리는 부르는 동안 살아 있다.
        let _ = unsafe { GetClientRect(self.window, &mut room) };
        Shape {
            width: (room.right - room.left).max(1) as f32,
            height: (room.bottom - room.top).max(1) as f32,
            density: self.density,
            insets: [0.0; 4],
            typing: false,
            dark: self.taste.dark,
            reduced: self.taste.reduced,
        }
    }

    /// 창의 크기, 화면의 배율, Windows의 설정 가운데 무엇이 바뀌었다.
    fn reshape(&mut self) {
        let (shape, now) = (self.shape(), self.now());
        if let Some(surface) = &mut self.surface {
            surface.canvas.rescale(shape.density, self.taste.text);
            if surface.resize(shape.width as u32, shape.height as u32).is_err() {
                self.surface = None;
            }
        }
        self.screen.resize(shape, now);
        self.next = Next::Vsync;
    }

    fn is_seen(&self) -> bool {
        // SAFETY: 창은 이 스레드가 만들어 아직 열려 있다.
        unsafe { IsWindowVisible(self.window).as_bool() && !IsIconic(self.window).as_bool() }
    }

    /// 밝은 모드와 어두운 모드가 바뀌었을 수 있다. 제목 줄의 색을 맞추고, 창이 보이지 않으면 안의 색도 바로 바꾼다.
    fn recolor(&mut self) {
        if !self.is_seen() {
            self.screen.skip_tint();
        }
        let dark = self.screen.is_dark();
        if std::mem::replace(&mut self.dark_title, dark) == dark {
            return;
        }
        let (value, size) = (i32::from(dark), size_of::<i32>() as u32);
        // SAFETY: 이 설정은 `BOOL` 하나를 읽는다. 모르는 Windows에서는 오류를 돌려줄 뿐이다.
        unsafe {
            let _ = DwmSetWindowAttribute(self.window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const value).cast(), size);
            // Windows 11보다 앞의 것은 창이 앞으로 오거나 물러날 때만 제목 줄을 다시 그린다.
            let front = GetForegroundWindow() == self.window;
            for active in [!front, front] {
                DefWindowProcW(self.window, WM_NCACTIVATE, WPARAM(active.into()), LPARAM(0));
            }
        }
    }

    fn frame(&mut self, later: &mut Vec<Later>) {
        let fit = self.fit();
        if self.surface.is_none() {
            self.surface = Surface::new(self.window, &fit, self.density).ok();
        }
        let now = self.now();
        let Some(surface) = &mut self.surface else {
            // 그래픽 장치가 돌아올 때까지 천천히 다시 해 본다.
            self.hidden = true;
            return;
        };
        self.next = self.screen.frame(now, &mut surface.canvas);
        match surface.show(&self.screen) {
            Ok(shown) => self.hidden = !shown,
            // 그래픽 장치를 잃었다. 다음 프레임에 새로 만든다. 새 `Canvas`에는 층이 없으므로 화면이 모두 다시 그린다.
            Err(_) => (self.surface, self.next) = (None, Next::Vsync),
        }
        if self.obey(later) {
            self.next = Next::Vsync;
        }
    }

    /// 화면이 시킨 일을 한다. 다시 그려야 하면 `true`.
    fn obey(&mut self, later: &mut Vec<Later>) -> bool {
        let orders = self.screen.take_orders();
        let any = !orders.is_empty();
        for order in orders {
            match order {
                Order::Ask(command) => later.push(Later::Ask(command)),
                Order::Measure(texts) => self.measure(texts),
                Order::Copy(text) => later.push(Later::Copy(text)),
                Order::Edit(field) => {
                    let scale = self.fit().scale;
                    later.push(Later::Edit(field.map(|field| (field.clone(), sizes(field.face, scale)))));
                }
                Order::CarryField(x, y) => later.push(Later::Carry(x, y)),
                // 진동은 PC에 없다. 글 고르기는 아직 만들지 않았다.
                Order::Feel(_) | Order::Select(_) | Order::SlideSelection(_) => {}
            }
        }
        any
    }

    /// 다른 스레드에서 글의 폭을 잰다. 긴 기록을 여기에서 재면 창이 멈춘다.
    fn measure(&mut self, texts: Vec<(Letters, Face)>) {
        let job = (self.fit(), texts);
        // 다 재기 전에 화면이 다시 배치되면 같은 글을 또 맡긴다.
        if self.measuring.as_ref() == Some(&job) {
            return;
        }
        self.measuring = Some(job.clone());
        let (notes, (fit, texts)) = (self.notes.clone(), job);
        let work = move || {
            let Ok(mut fonts) = Fonts::new(&fit.family, fit.scale) else { return };
            let measure = |(letters, face)| {
                let mut widths = Vec::new();
                fonts.widths(&letters, face, &mut widths);
                Widths { letters, face, widths }
            };
            let measured = texts.into_iter().map(measure).collect();
            notes.send(Note::Measured(fit, measured));
        };
        // 스레드를 만들지 못하면 화면이 다시 배치될 때 또 맡긴다.
        if thread::Builder::new().name("verbatim-text".to_owned()).spawn(work).is_err() {
            self.measuring = None;
        }
    }

    fn take_notes(&mut self, later: &mut Vec<Later>) {
        while let Ok(note) = self.receiver.try_recv() {
            let now = self.now();
            match note {
                Note::Event(event) => self.screen.apply(*event, now),
                Note::Measured(fit, widths) => {
                    // 재는 동안 글꼴의 크기가 바뀌었으면 화면이 새로 맡긴다.
                    if fit == self.fit() {
                        self.measuring = None;
                        self.screen.measured(widths, now);
                    }
                }
                Note::Show => {
                    if mem::take(&mut self.fits) {
                        self.frame(later);
                        later.push(Later::Fit(self.screen.height() as i32));
                    }
                    later.push(Later::Show);
                }
                Note::Close => later.push(Later::Close),
            }
            self.next = Next::Vsync;
        }
        self.recolor();
    }

    fn touch(&mut self, kind: TouchKind, (x, y): (i32, i32)) {
        let at = self.now();
        self.screen.touch(Touch { kind, pointer: 0, x: x as f32, y: y as f32, at });
        self.next = Next::Vsync;
    }

    /// 메시지 하나를 처리한다. Windows가 마저 할 일이 있으면 `None`.
    fn handle(&mut self, message: u32, first: WPARAM, second: LPARAM, later: &mut Vec<Later>) -> Option<LRESULT> {
        let at = (i32::from(second.0 as i16), i32::from((second.0 >> 16) as i16));
        match message {
            WAKE => self.take_notes(later),
            WM_SIZE if first.0 as u32 != SIZE_MINIMIZED => {
                self.reshape();
                // 창의 모서리를 끄는 동안에는 `run`의 고리가 돌지 않는다.
                self.frame(later);
            }
            WM_PAINT => {
                // SAFETY: 창이 열려 있는 동안에만 온다.
                let _ = unsafe { ValidateRect(Some(self.window), None) };
                self.frame(later);
            }
            // 바탕을 지우면 크기를 바꾸는 동안 깜박인다.
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                let taste = Taste::read();
                if taste != self.taste {
                    self.taste = taste;
                    self.reshape();
                    self.recolor();
                }
                return None;
            }
            WM_LBUTTONDOWN => self.touch(TouchKind::Down, at),
            // 누르지 않은 마우스가 지나가는 것은 손가락에 없는 일이다.
            WM_MOUSEMOVE if first.0 & 1 != 0 => self.touch(TouchKind::Move, at),
            WM_LBUTTONUP => self.touch(TouchKind::Up, at),
            WM_CAPTURECHANGED => {
                let now = self.now();
                self.screen.cancel_touch(now);
                self.next = Next::Vsync;
            }
            WM_MOUSEWHEEL => {
                let notches = f32::from((first.0 >> 16) as i16) / WHEEL_DELTA as f32;
                // 휠은 창이 아니라 모니터에서 잰 자리로 온다.
                let mut over = POINT { x: at.0, y: at.1 };
                let _ = unsafe { ScreenToClient(self.window, &raw mut over) };
                let now = self.now();
                self.screen.wheel(over.x as f32, -notches * NOTCH * self.density, now);
                self.next = Next::Vsync;
            }
            WM_COMMAND if (first.0 >> 16) as u32 == EN_CHANGE => {
                let now = self.now();
                if let Some(text) = field::text() {
                    self.screen.typed(&text, now);
                    self.next = Next::Vsync;
                }
            }
            WM_CTLCOLOREDIT => {
                let colors = self.screen.colors();
                return Some(field::paint(HDC(first.0 as *mut _), colors.ink, colors.surface));
            }
            field::SUBMIT => {
                let now = self.now();
                self.screen.submitted(now);
                self.next = Next::Vsync;
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let (key, now) = (key_of(first, second), self.now());
                // SAFETY: 키의 상태를 묻기만 한다.
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0.into()) } < 0;
                // Alt+F4처럼 Alt와 함께 누른 것은 Windows의 것이다. 오른쪽 Alt를 누른 것도 Alt와 함께 누른 것으로 온다.
                let with_alt = second.0 >> 29 & 1 == 1 && key != VK_RMENU.0;
                match key {
                    _ if with_alt => return None,
                    _ if self.screen.key(key, ctrl, now) => {}
                    _ if key == VK_ESCAPE.0 => drop(self.screen.back(now)),
                    _ if key == VK_PRIOR.0 || key == VK_NEXT.0 => {
                        // 휠처럼 마우스가 있는 쪽을 민다.
                        let mut at = POINT::default();
                        let known = unsafe {
                            GetCursorPos(&raw mut at).is_ok() && ScreenToClient(self.window, &raw mut at).as_bool()
                        };
                        self.screen.scroll(key == VK_NEXT.0, known.then_some(at.x as f32), now);
                    }
                    _ => return None,
                }
                self.next = Next::Vsync;
            }
            // 다른 창으로 옮겼으면 키를 고르지 않는 것이다.
            WM_KILLFOCUS => {
                let now = self.now();
                self.screen.key(VK_ESCAPE.0, false, now);
                self.next = Next::Vsync;
            }
            _ => return None,
        }
        if self.obey(later) {
            self.next = Next::Vsync;
        }
        Some(LRESULT(0))
    }
}

/// 상태를 빌려 `work`를 하고, 돌려준 뒤에 나머지를 한다. 이미 빌린 중이면 `None`.
fn with<T>(work: impl FnOnce(&mut State, &mut Vec<Later>) -> T) -> Option<T> {
    let mut later = Vec::new();
    let (done, window, family, surface) = STATE.with(|state| {
        let mut state = state.try_borrow_mut().ok()?;
        let state = state.as_mut()?;
        let done = work(state, &mut later);
        Some((done, state.window, state.family.clone(), state.screen.colors().surface))
    })?;
    field::recolor(surface);
    for later in later {
        // SAFETY: 창은 이 스레드가 만들었고, 닫은 뒤에는 상태가 없어 여기에 오지 않는다.
        unsafe {
            match later {
                Later::Ask(command) => tell(|host| host.ask(command)),
                Later::Copy(text) => tell(|host| host.copy(text)),
                // 입력란을 만들지 못하면 글을 적지 못할 뿐 창은 그대로 쓴다.
                Later::Edit(field) => drop(field::apply(window, &family, field)),
                Later::Carry(x, y) => field::carry((x, y)),
                Later::Fit(height) => {
                    let (mut whole, mut inside) = (RECT::default(), RECT::default());
                    let _ = GetWindowRect(window, &mut whole).and_then(|()| GetClientRect(window, &mut inside));
                    let (width, frame) = (whole.right - whole.left, whole.bottom - whole.top - inside.bottom);
                    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut monitor);
                    let room = monitor.rcWork;
                    let height = (height + frame).min(room.bottom - room.top);
                    let top = whole.top.min(room.bottom - height);
                    let still = SWP_NOZORDER | SWP_NOACTIVATE;
                    let _ = SetWindowPos(window, None, whole.left, top, width, height, still);
                }
                Later::Show => {
                    let _ = ShowWindow(window, if IsIconic(window).as_bool() { SW_RESTORE } else { SW_SHOW });
                    let _ = SetForegroundWindow(window);
                }
                Later::Close => drop(DestroyWindow(window)),
            }
        }
    }
    Some(done)
}

fn tell(work: impl FnOnce(&dyn Host)) {
    if let Some(host) = HOST.with_borrow(Clone::clone) {
        work(&*host);
    }
}

/// 누른 글쇠의 번호. Ctrl과 Alt는 왼쪽과 오른쪽을 가리고, 한글 입력기가 가져간 글쇠는 원래의 번호로 바꾼다.
fn key_of(first: WPARAM, second: LPARAM) -> u16 {
    let (place, right) = ((second.0 >> 16) as u32 & 0xff, second.0 >> 24 & 1 == 1);
    match VIRTUAL_KEY(first.0 as u16) {
        VK_MENU if right => VK_RMENU.0,
        VK_CONTROL if right => VK_RCONTROL.0,
        // SAFETY: 자판의 표를 읽기만 한다.
        VK_PROCESSKEY => unsafe { MapVirtualKeyW(place, MAPVK_VSC_TO_VK_EX) as u16 },
        key => key.0,
    }
}

extern "system" fn procedure(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    // SAFETY: Windows가 준 값을 그대로 넘기거나, 메시지마다 정해진 구조체로 읽는다.
    unsafe {
        match message {
            WM_LBUTTONDOWN => {
                SetCapture(window);
            }
            WM_GETMINMAXINFO => {
                let density = GetDpiForWindow(window) as f32 / PLAIN;
                let limits = &mut *(second.0 as *mut MINMAXINFO);
                limits.ptMinTrackSize =
                    POINT { x: (LEAST.0 * density).round() as i32, y: (LEAST.1 * density).round() as i32 };
                return LRESULT(0);
            }
            // 배율이 다른 모니터로 옮겼다. Windows가 권하는 크기로 바꾼다.
            WM_DPICHANGED => {
                with(|state, _| state.density = f32::from(first.0 as u16) / PLAIN);
                let RECT { left, top, right, bottom } = *(second.0 as *const RECT);
                let still = SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = SetWindowPos(window, None, left, top, right - left, bottom - top, still);
                // 배율만 다르고 크기가 같으면 `WM_SIZE`가 오지 않는다.
                with(|state, later| {
                    state.reshape();
                    state.frame(later);
                });
                return LRESULT(0);
            }
            WM_SETFOCUS => {
                field::refocus();
                return LRESULT(0);
            }
            // Alt나 F10만 눌렀다 떼면 없는 메뉴를 열어 다음 글쇠를 버린다. Alt+빈칸은 창의 메뉴다.
            WM_SYSCOMMAND if first.0 as u32 & 0xfff0 == SC_KEYMENU && second.0 == 0 => return LRESULT(0),
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        let done = with(|state, later| state.handle(message, first, second, later)).flatten();
        if message == WM_COMMAND {
            field::show_hint(HWND(second.0 as *mut _));
        }
        if message == WM_LBUTTONUP {
            let _ = ReleaseCapture();
        }
        done.unwrap_or_else(|| DefWindowProcW(window, message, first, second))
    }
}

/// 창을 만들고 닫힐 때까지 메시지를 받는다.
fn run(
    title: &HSTRING,
    page: PageName,
    host: Rc<dyn Host>,
    notes: &Notes,
    receiver: mpsc::Receiver<Note>,
) -> Result<()> {
    let size = if page == PageName::Home { SIZE } else { SMALL };
    let taste = Taste::read();
    // SAFETY: 창과 클래스는 이 스레드가 만들고 쓴다. 넘긴 글은 부르는 동안 살아 있다.
    let window = unsafe {
        // 다른 창의 배율에는 영향을 주지 않는다.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?.into();
        let class = w!("VerbatimScreen");
        let kind = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        };
        // 창을 다시 열면 이미 있다.
        RegisterClassExW(&kind);
        let (style, any) = (WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, CW_USEDEFAULT);
        let window = CreateWindowExW(
            Default::default(),
            class,
            title,
            style,
            any,
            any,
            any,
            any,
            None,
            None,
            Some(instance),
            None,
        )?;
        let density = GetDpiForWindow(window) as f32 / PLAIN;
        let (width, height) = ((size.0 * density) as i32, (size.1 * density) as i32);
        SetWindowPos(window, None, 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE)?;
        window
    };
    let shape = Shape {
        width: 1.0,
        height: 1.0,
        density: 1.0,
        insets: [0.0; 4],
        typing: false,
        dark: taste.dark,
        reduced: taste.reduced,
    };
    let mut state = State {
        window,
        // SAFETY: 위에서 만든 창이다.
        density: unsafe { GetDpiForWindow(window) } as f32 / PLAIN,
        notes: notes.clone(),
        receiver,
        screen: Screen::alone(page, Box::new(WindowsCalendar), shape),
        surface: None,
        taste,
        dark_title: false,
        family: family()?.to_owned(),
        since: Instant::now(),
        next: Next::Vsync,
        hidden: false,
        fits: page != PageName::Home,
        measuring: None,
    };
    state.reshape();
    STATE.set(Some(state));
    HOST.set(Some(host));
    notes.window.store(window.0 as isize, Ordering::Release);
    // 손잡이를 적기 전에 온 것은 깨우지 못했다.
    with(|state, later| state.take_notes(later));
    pump();
    notes.window.store(0, Ordering::Release);
    HOST.set(None);
    field::close();
    STATE.set(None);
    Ok(())
}

fn pump() {
    let mut message = MSG::default();
    loop {
        // SAFETY: 적을 자리는 부르는 동안 살아 있다.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let wait = with(|state, later| {
            if !state.is_seen() {
                return u32::MAX;
            }
            let due = match state.next {
                Next::Vsync => true,
                Next::At(time) => time <= state.now(),
                Next::Rest => false,
            };
            if due {
                // `Present`가 다음 수직 동기화까지 기다린다.
                state.frame(later);
            }
            match state.next {
                Next::Vsync if state.hidden => HIDDEN,
                Next::Vsync => 0,
                Next::At(time) => time.saturating_sub(state.now()).as_millis() as u32 + 1,
                Next::Rest => u32::MAX,
            }
        });
        let wait = wait.unwrap_or(u32::MAX);
        if wait > 0 {
            // SAFETY: 기다릴 손잡이가 없고 메시지만 기다린다.
            unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
    }
}
