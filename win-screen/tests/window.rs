//! 창을 실제로 띄우는 시험. 화면을 쓰는 사람이 없는 GitHub Actions의 Windows에서만 실행한다. 쓰고 있는 PC에서 창이 뜨지 않게
//! `GITHUB_ACTIONS`가 없으면 실패한다.
#![cfg(windows)]

use std::{
    env,
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    appearance::Appearance,
    ipc::{Command, Event},
};
use verbatim_screen::{
    Calendar,
    sample::{App, Case},
};
use verbatim_win_screen::{Host, Window, WindowsCalendar};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS,
            DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
        },
        Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
        System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            Threading::GetCurrentProcess,
        },
        UI::WindowsAndMessaging::{
            FindWindowExW, FindWindowW, GetClientRect, GetWindowRect, IsIconic, PW_RENDERFULLCONTENT, PostMessageW,
            SW_MINIMIZE, SW_RESTORE, SendMessageW, SetWindowPos, ShowWindowAsync, WM_CHAR, WM_DPICHANGED,
            WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEWHEEL,
        },
    },
    core::{HSTRING, w},
};

/// 창의 이름으로 찾으므로 한 번에 하나만 연다.
static ONE: Mutex<()> = Mutex::new(());
const TITLE: &str = "Verbatim test";
const PATIENCE: Duration = Duration::from_secs(20);

struct Told {
    asked: mpsc::Sender<Command>,
    closed: mpsc::Sender<()>,
}

impl Host for Told {
    fn ask(&self, command: Command) {
        let _ = self.asked.send(command);
    }

    fn copy(&self, _: String) {}

    fn closed(&self) {
        let _ = self.closed.send(());
    }
}

/// 열린 창과 앱을 흉내 내는 것.
struct Shown {
    window: Window,
    app: App,
    asked: mpsc::Receiver<Command>,
    closed: mpsc::Receiver<()>,
    handle: HWND,
}

impl Shown {
    fn open() -> Self {
        Self::open_in(Appearance::System)
    }

    fn open_in(appearance: Appearance) -> Self {
        assert!(env::var_os("GITHUB_ACTIONS").is_some(), "this test shows a window, so it runs only in CI");
        let (asked_in, asked) = mpsc::channel();
        let (closed_in, closed) = mpsc::channel();
        let window = Window::open(TITLE, Told { asked: asked_in, closed: closed_in });
        let app = App::new(Case::Usual, WindowsCalendar.now());
        app.start().into_iter().for_each(|event| window.send(event));
        window.send(state(&app, appearance));
        window.show();
        let handle = until(|| unsafe { FindWindowW(None, &HSTRING::from(TITLE)).ok() });
        let shown = Self { window, app, asked, closed, handle };
        shown.settle();
        shown
    }

    /// 화면이 앱에 시킨 일에 답한다.
    fn answer(&mut self) -> Vec<Command> {
        let asked: Vec<Command> = self.asked.try_iter().collect();
        for command in &asked {
            let events = self.app.ask(command.clone(), WindowsCalendar.now());
            events.into_iter().for_each(|event| self.window.send(event));
        }
        asked
    }

    fn size(&self) -> (i32, i32) {
        let mut room = RECT::default();
        unsafe { GetClientRect(self.handle, &mut room).unwrap() };
        (room.right, room.bottom)
    }

    fn place(&self) -> RECT {
        let mut place = RECT::default();
        unsafe { GetWindowRect(self.handle, &mut place).unwrap() };
        place
    }

    /// 제목 줄과 테두리까지 창에 그려진 것. 실행기의 콘솔 창에 가려져 있어도 읽힌다. 점마다 파랑, 초록, 빨강, 빈칸의 차례다.
    fn seen(&self) -> Vec<u8> {
        let place = self.place();
        let (width, height) = (place.right - place.left, place.bottom - place.top);
        let mut pixels = vec![0; (width * height * 4) as usize];
        unsafe {
            let screen = GetDC(None);
            let (paper, sheet) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, width, height));
            let before = SelectObject(paper, sheet.into());
            assert!(PrintWindow(self.handle, paper, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool());
            SelectObject(paper, before);
            let mut kind = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let out = Some(pixels.as_mut_ptr().cast());
            GetDIBits(paper, sheet, 0, height as u32, out, &mut kind, DIB_RGB_COLORS);
            let _ = DeleteObject(sheet.into());
            let _ = DeleteDC(paper);
            ReleaseDC(None, screen);
        }
        pixels
    }

    /// 움직임이 끝나 두 번 이어서 같은 그림이 보일 때까지 기다린다.
    fn settle(&self) -> Vec<u8> {
        let mut last = self.seen();
        until(|| {
            thread::sleep(Duration::from_millis(400));
            let now = self.seen();
            let same = now == last;
            last = now;
            same.then_some(())
        });
        last
    }

    fn post(&self, message: u32, first: usize, (x, y): (i32, i32)) {
        let place = LPARAM(((y as u16 as u32) << 16 | x as u16 as u32) as isize);
        unsafe { PostMessageW(Some(self.handle), message, WPARAM(first), place).unwrap() };
    }

    fn click(&self, at: (i32, i32)) {
        self.post(WM_LBUTTONDOWN, 1, at);
        self.post(WM_LBUTTONUP, 0, at);
    }

    fn close(self) {
        self.window.close();
        self.closed.recv_timeout(PATIENCE).expect("the window closes");
    }
}

/// 화면 모드를 고른 앱의 상태.
fn state(app: &App, appearance: Appearance) -> Event {
    let mut state = app.snapshot();
    state.settings.appearance = appearance;
    Event::State(Box::new(state))
}

fn until<T>(mut ready: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = ready() {
            return found;
        }
        assert!(Instant::now() < end, "it took too long");
        thread::sleep(Duration::from_millis(20));
    }
}

/// 두 그림에서 다른 점의 비율.
fn changed(a: &[u8], b: &[u8]) -> f32 {
    assert_eq!(a.len(), b.len());
    let different = a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a[..3] != b[..3]).count();
    different as f32 * 4.0 / a.len() as f32
}

/// 이 프로세스만 쓰는 메모리(MB).
fn memory() -> f32 {
    let mut count = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    unsafe {
        let place: *mut PROCESS_MEMORY_COUNTERS = (&raw mut count).cast();
        GetProcessMemoryInfo(GetCurrentProcess(), place, size).unwrap();
    }
    count.PrivateUsage as f32 / 1_048_576.0
}

#[test]
#[ignore = "shows a window"]
fn the_wheel_scrolls_and_a_click_opens_a_page() {
    let _one = ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut shown = Shown::open();
    let (width, height) = shown.size();
    println!("client {width} x {height}");
    let home = shown.settle();
    let colors: std::collections::HashSet<&[u8]> = home.chunks(4).collect();
    assert!(colors.len() > 20, "the window is blank: {} colors", colors.len());

    // 아래 막대의 두 번째 버튼. 막대는 가운데에 있고 폭이 480 dp다.
    let density = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(shown.handle) } as f32 / 96.0;
    let middle = (width as f32 / 2.0, height as f32 - 50.0 * density);
    shown.click(((middle.0 - 100.0 * density) as i32, middle.1 as i32));
    let list = shown.settle();
    println!("home to list {}", changed(&home, &list));
    assert!(changed(&home, &list) > 0.01, "the click changed nothing");

    shown.post(WM_MOUSEWHEEL, (-120_i16 as u16 as usize) << 16, (0, 0));
    let scrolled = shown.settle();
    assert!(changed(&list, &scrolled) > 0.01, "the wheel changed nothing");
    shown.post(WM_MOUSEWHEEL, (120_usize) << 16, (0, 0));
    assert!(changed(&list, &shown.settle()) < 0.001, "the wheel did not come back");

    // Esc는 앞 페이지로 간다.
    shown.post(WM_KEYDOWN, 0x1b, (0, 0));
    assert!(changed(&home, &shown.settle()) < 0.02, "Esc did not go home");
    shown.answer();

    unsafe {
        let still = windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE;
        SetWindowPos(shown.handle, None, 0, 0, 600, 700, still).unwrap();
    }
    until(|| (shown.size().0 < width).then_some(()));
    let small = shown.settle();
    let colors: std::collections::HashSet<&[u8]> = small.chunks(4).collect();
    assert!(colors.len() > 20, "the resized window is blank");
    shown.close();
}

#[test]
#[ignore = "shows a window"]
fn closing_the_window_gives_its_memory_back() {
    let _one = ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // 처음 열 때 읽은 DLL과 글꼴은 남는다.
    Shown::open().close();
    let before = memory();
    let mut most = 0.0_f32;
    for _ in 0..4 {
        let shown = Shown::open();
        most = most.max(memory());
        shown.close();
    }
    thread::sleep(Duration::from_secs(1));
    let after = memory();
    println!("before {before:.1} MB, open {most:.1} MB, after {after:.1} MB");
    assert!(after - before < 8.0, "{before} MB became {after} MB");
}

#[test]
#[ignore = "shows a window"]
fn a_monitor_with_another_scale_redraws_a_window_of_the_same_size() {
    let _one = ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let shown = Shown::open();
    let (before, size) = (shown.settle(), shown.size());
    let send = |dpi: usize| unsafe {
        let place = shown.place();
        SendMessageW(
            shown.handle,
            WM_DPICHANGED,
            Some(WPARAM(dpi << 16 | dpi)),
            Some(LPARAM(&raw const place as isize)),
        );
    };
    let own = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(shown.handle) } as usize;
    send(own * 3 / 2);
    let larger = shown.settle();
    assert_eq!(shown.size(), size);
    assert!(changed(&before, &larger) > 0.02, "the old scale stayed");
    // 되돌아오면 처음과 같다.
    send(own);
    assert!(changed(&before, &shown.settle()) < 0.001, "the first scale did not come back");
    shown.close();
}

#[test]
#[ignore = "shows a window"]
fn the_title_and_the_window_follow_the_chosen_mode() {
    let _one = ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let shown = Shown::open_in(Appearance::Dark);
    // 제목 줄의 가운데와 창의 안쪽 왼쪽 위.
    let brightness = || {
        let (pixels, place, mut from) = (shown.settle(), shown.place(), POINT::default());
        assert!(unsafe { ClientToScreen(shown.handle, &mut from) }.as_bool());
        let (left, top) = (from.x - place.left, from.y - place.top);
        let at = |x: i32, y: i32| pixels[((y * (place.right - place.left) + x) * 4) as usize];
        let (title, inside) = (at(left + shown.size().0 / 2, top - 12), at(left + 2, top + 2));
        println!("title {title}, inside {inside}");
        (title, inside)
    };
    let (title, inside) = brightness();
    assert!(title < 100 && inside == 0, "the window did not open dark");

    shown.window.send(state(&shown.app, Appearance::Light));
    let (title, inside) = brightness();
    assert!(title > 150 && inside == 255, "the window did not turn light");

    // 최소화한 동안 바뀐 것은 다시 보일 때 이미 바뀌어 있다.
    let turn = |how| unsafe { ShowWindowAsync(shown.handle, how).unwrap() };
    turn(SW_MINIMIZE);
    thread::sleep(Duration::from_secs(1));
    shown.window.send(state(&shown.app, Appearance::Dark));
    thread::sleep(Duration::from_millis(200));
    turn(SW_RESTORE);
    until(|| (!unsafe { IsIconic(shown.handle) }.as_bool()).then_some(()));
    let (title, inside) = brightness();
    assert!(title < 100 && inside == 0, "the restored window is not dark");
    shown.close();
}

#[test]
#[ignore = "shows a window"]
fn text_is_typed_into_the_search_field() {
    let _one = ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut shown = Shown::open();
    let (width, height) = shown.size();
    let density = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(shown.handle) } as f32 / 96.0;
    let at = |x: f32, y: f32| ((width as f32 / 2.0 + x * density) as i32, (y * density) as i32);
    // 기록 탭과, 폭이 620 dp인 내용의 오른쪽 끝에 있는 찾기 버튼.
    shown.click((at(-100.0, 0.0).0, height - (50.0 * density) as i32));
    shown.settle();
    shown.click(at(288.0, 36.0));
    let edit = || unsafe { FindWindowExW(Some(shown.handle), None, w!("EDIT"), None).ok() };
    let field = until(edit);

    // 칸에 보이는 것. 글이 없을 때는 안내 글이, 적은 뒤에는 적은 글이 바탕 위에 보인다.
    let look = || {
        let (pixels, place, mut room) = (shown.settle(), shown.place(), RECT::default());
        unsafe { GetWindowRect(field, &mut room).unwrap() };
        let row = |y: i32| {
            (room.left - 4..room.left + 120)
                .map(|x| pixels[(((y - place.top) * (place.right - place.left) + x - place.left) * 4 + 1) as usize])
                .collect::<Vec<u8>>()
        };
        let rows: Vec<Vec<u8>> = (room.top..room.bottom).map(row).collect();
        rows
    };
    let inked = |rows: &[Vec<u8>]| rows.iter().flatten().filter(|&&c| c < 160).count();
    let hint = look();
    assert!(inked(&hint) > 100, "the hint is covered");

    // 글자를 조합하기 시작하면 안내 글 대신 칸의 바탕이 보인다.
    unsafe { PostMessageW(Some(field), WM_IME_STARTCOMPOSITION, WPARAM(0), LPARAM(0)).unwrap() };
    assert!(inked(&look()) < 50, "the first letter would be hidden");

    for unit in "회의 3".encode_utf16() {
        unsafe { PostMessageW(Some(field), WM_CHAR, WPARAM(unit.into()), LPARAM(0)).unwrap() };
    }
    let typed = look();
    assert!(inked(&typed) > 50 && typed != hint, "the typed text does not show");
    // 글이 없는 곳은 칸의 바탕색이다.
    assert!(typed.iter().all(|row| row[110].abs_diff(hint[0][0]) <= 1), "the field has another background");
    until(|| {
        let asked = shown.answer();
        asked.iter().any(|command| matches!(command, Command::Search(text) if text == "회의 3")).then_some(())
    });

    unsafe { PostMessageW(Some(field), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap() };
    until(|| unsafe { FindWindowExW(Some(shown.handle), None, w!("EDIT"), None) }.is_err().then_some(()));
    shown.close();
}
