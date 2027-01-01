//! 글쇠를 실제로 넣어 보는 시험. 화면을 쓰는 사람이 없는 GitHub Actions의 Windows에서만 실행한다.
//!
//! 글쇠는 지금 입력을 받는 창에 들어가므로, 쓰고 있는 PC에서 실행하면 사용자의 글에 들어간다. 그래서 `GITHUB_ACTIONS`가 없으면 실패한다.
#![cfg(windows)]

use std::{
    env,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    shortcut::{Act, Keys, Way},
    typist::{Field, Step, Typist},
};
use verbatim_win::{
    aim::Aim,
    field::{Failed, Reader},
    input::{self, Break},
    watch::{Seen, Watch},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
        },
        System::{DataExchange::GetClipboardSequenceNumber, LibraryLoader::LoadLibraryW},
        UI::{
            Input::KeyboardAndMouse::{
                GetKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
                KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
                SendInput, SetFocus, VIRTUAL_KEY, VK_A, VK_BACK, VK_CAPITAL, VK_F9, VK_LEFT, VK_MENU, VK_RMENU,
                VK_SHIFT, VK_TAB, VK_V,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, ES_AUTOVSCROLL, ES_MULTILINE, ES_PASSWORD,
                EnumWindows, FindWindowExW, FindWindowW, GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo,
                GetMessageW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, MSG,
                PostMessageW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetCursorPos,
                SetForegroundWindow, SetWindowPos, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE,
                WM_GETTEXT, WM_GETTEXTLENGTH, WM_KEYDOWN, WM_SETTEXT, WS_CHILD, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW,
                WS_VISIBLE, WindowFromPoint,
            },
        },
    },
    core::{BOOL, HSTRING, PCWSTR, w},
};

/// 지금 입력을 받는 칸.
fn here() -> Aim {
    Aim::take(Arc::default())
}

/// 창의 스레드를 멈추라는 메시지.
const FREEZE: u32 = WM_APP;

/// 시험용 입력란이 받은, 누른 글쇠의 번호.
static DOWNS: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// 한 번에 하나만 입력을 받을 수 있다.
static ONE: Mutex<()> = Mutex::new(());

/// 시험용 창과 그 안의 입력란.
struct Page {
    top: isize,
    edit: isize,
}

impl Page {
    fn open(class: &'static str) -> Self {
        Self::open_with(class, ES_MULTILINE | ES_AUTOVSCROLL)
    }

    fn open_with(class: &'static str, kind: i32) -> Self {
        assert!(
            env::var_os("GITHUB_ACTIONS").is_some(),
            "this test types into the window in front, so it runs only in CI"
        );
        let (told, ready) = mpsc::channel();
        thread::spawn(move || {
            // SAFETY: 창은 만든 스레드에서 다루고, 끝날 때 없앤다.
            unsafe {
                LoadLibraryW(w!("Msftedit.dll")).unwrap();
                let make = |class: PCWSTR, style: WINDOW_STYLE, parent: Option<HWND>, extra: WINDOW_EX_STYLE| {
                    CreateWindowExW(extra, class, w!("page"), style, 20, 20, 700, 400, parent, None, None, None)
                        .unwrap()
                };
                let top = make(w!("STATIC"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, None, WS_EX_TOPMOST);
                let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(kind as u32);
                let edit = make(PCWSTR(HSTRING::from(class).as_ptr()), style, Some(top), WINDOW_EX_STYLE(0));
                _ = SetForegroundWindow(top);
                SetFocus(Some(edit)).unwrap();
                told.send((top.0 as isize, edit.0 as isize)).unwrap();
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    if message.message == WM_CLOSE {
                        break;
                    }
                    if message.message == FREEZE {
                        thread::sleep(Duration::from_millis(message.wParam.0 as u64));
                        continue;
                    }
                    if message.message == WM_KEYDOWN {
                        DOWNS.lock().unwrap().push(message.wParam.0 as u16);
                    }
                    _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                DestroyWindow(top).unwrap();
            }
        });
        let (top, edit) = ready.recv().unwrap();
        let page = Self { top, edit };
        let started = Instant::now();
        until("the window to come to the front", || {
            // SAFETY: 앞에 있는 창을 묻기만 한다.
            let front = unsafe { GetForegroundWindow().0 as isize == top };
            // 다른 앱을 쓰다가 끝내면 시스템이 창을 앞으로 내주지 않는다. 사람처럼 제목 줄을 누른다.
            if !front && started.elapsed() > Duration::from_secs(1) {
                click_at(300, 32);
            }
            front
        });
        // 창의 이름이 입력란의 처음 글이 된다.
        page.set("");
        page
    }

    /// 시스템이 알려 주는 커서의 왼쪽, 위, 아래. 화면의 좌표다.
    fn caret(&self) -> (i32, i32, i32) {
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: 크기를 적은 자리를 넘긴다.
        unsafe {
            GetGUIThreadInfo(GetWindowThreadProcessId(self.edit(), None), &mut info).unwrap();
            let (mut top, mut bottom) =
                (POINT { x: info.rcCaret.left, y: info.rcCaret.top }, POINT { x: 0, y: info.rcCaret.bottom });
            assert!(ClientToScreen(info.hwndCaret, &mut top).as_bool());
            assert!(ClientToScreen(info.hwndCaret, &mut bottom).as_bool());
            (top.x, top.y, bottom.y)
        }
    }

    fn edit(&self) -> HWND {
        HWND(self.edit as *mut _)
    }

    fn text(&self) -> String {
        text_of(self.edit())
    }

    fn set(&self, text: &str) {
        let text = HSTRING::from(text);
        // SAFETY: 부르는 동안 글이 살아 있다.
        unsafe { SendMessageW(self.edit(), WM_SETTEXT, None, Some(LPARAM(text.as_ptr() as isize))) };
    }

    /// 창의 스레드를 잠깐 멈춘다.
    fn freeze(&self, time: Duration) {
        let time = WPARAM(time.as_millis() as usize);
        // SAFETY: 메시지를 하나 보내기만 한다.
        unsafe { PostMessageW(Some(HWND(self.top as *mut _)), FREEZE, time, LPARAM(0)).unwrap() };
    }

    #[track_caller]
    fn shows(&self, text: &str) {
        let end = Instant::now() + Duration::from_secs(3);
        while self.text() != text && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(self.text(), text);
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: 메시지를 하나 보내기만 한다.
        drop(unsafe { PostMessageW(Some(HWND(self.top as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) });
    }
}

#[track_caller]
fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < end, "waited too long for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// 사용자가 누른 것처럼, 이 앱의 표시가 없는 글쇠를 넣는다.
fn user(key: VIRTUAL_KEY, down: bool) {
    let right = if key == VK_RMENU { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    let up = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
    let key = if key == VK_RMENU { VK_MENU } else { key };
    let ki = KEYBDINPUT { wVk: key, wScan: 0, dwFlags: right | up, time: 0, dwExtraInfo: 0 };
    let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
    // SAFETY: 배열과 원소의 크기를 넘긴다.
    assert_eq!(unsafe { SendInput(&[input], size_of::<INPUT>() as i32) }, 1);
    thread::sleep(Duration::from_millis(40));
}

fn tap(key: VIRTUAL_KEY) {
    user(key, true);
    user(key, false);
}

const CLASSES: [&str; 2] = ["EDIT", "RICHEDIT50W"];

#[test]
#[ignore = "types into the window in front"]
fn text_is_typed_as_it_is() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: 번호를 묻기만 한다.
    let clipboard = unsafe { GetClipboardSequenceNumber() };
    for class in CLASSES {
        let page = Page::open(class);
        let text = "안녕하세요. \"따옴표\", café 3시 😀 끝";
        input::write(text, Break::ShiftEnter).unwrap();
        page.shows(text);
        input::write("\n둘째 줄", Break::ShiftEnter).unwrap();
        page.shows(&format!("{text}\n둘째 줄"));
        input::write("\n셋째", Break::Space).unwrap();
        page.shows(&format!("{text}\n둘째 줄 셋째"));
        let long = "긴 글을 한 번에 넣습니다. ".repeat(100);
        page.set("");
        input::write(&long, Break::ShiftEnter).unwrap();
        page.shows(&long);
    }
    // SAFETY: 위와 같다.
    assert_eq!(unsafe { GetClipboardSequenceNumber() }, clipboard, "the clipboard was touched");
}

#[test]
#[ignore = "types into the window in front"]
fn typed_text_is_read_and_replaced() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let reader = Reader::new().unwrap();
    for class in CLASSES {
        let page = Page::open(class);
        input::write("앞의 글. ", Break::ShiftEnter).unwrap();
        page.shows("앞의 글. ");
        let mut typist = Typist::default();
        let mut settle = |whole: &str| {
            let before = reader.before(typist.typed()).expect("the box can be read");
            let step = typist.settle(whole, Field::Before(&before));
            typist.wrote(&step);
            assert_ne!(step, Step::Keep, "{class}: {before:?}");
            reader.apply(&step, Break::ShiftEnter, &here()).unwrap();
            page.shows(&format!("앞의 글. {whole}"));
        };
        settle("음 내일 모임은 세 시로 옮겼어요");
        settle("내일 모임은 3시로 옮겼어요. 😀");
        settle("내일 모임은 3시로 옮겼어요.");
        settle("준비할 것\n- 의자\n- 자료");
        settle("준비할 것\n- 의자\n- 물");

        // 다른 글이 뒤에 붙었으면 바꾸지 않는다.
        input::write("ㅋ", Break::ShiftEnter).unwrap();
        page.shows("앞의 글. 준비할 것\n- 의자\n- 물ㅋ");
        let step = Step::Write { over: "물".into(), text: "불".into() };
        assert_eq!(reader.apply(&step, Break::ShiftEnter, &here()), Err(Failed::Gone));
        page.shows("앞의 글. 준비할 것\n- 의자\n- 물ㅋ");

        // 글을 골라 두었으면 읽지 않는다. 거기에 적으면 고른 글이 지워진다.
        user(VK_SHIFT, true);
        tap(VK_LEFT);
        user(VK_SHIFT, false);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(reader.before("ㅋ"), None, "{class}");
    }
}

/// 단축키를 지켜보며 한 일을 모은다. 앱처럼 듣기 시작하면 `Watch::listen`을 부른다.
struct Ear {
    watch: Watch,
    seen: mpsc::Receiver<Seen>,
    acts: Vec<Act>,
    touched: bool,
}

impl Ear {
    fn new(way: Way) -> Self {
        Self::with(Keys::RightAlt, way)
    }

    fn with(keys: Keys, way: Way) -> Self {
        let (tell, seen) = mpsc::channel();
        let watch = Watch::start(keys, way, move |one| _ = tell.send(one)).unwrap();
        Self { watch, seen, acts: Vec::new(), touched: false }
    }

    /// 지금까지 온 것을 읽는다.
    fn listen(&mut self) -> &mut Self {
        while let Ok(seen) = self.seen.recv_timeout(Duration::from_millis(100)) {
            match seen {
                Seen::Touched => self.touched = true,
                Seen::Act(act) => {
                    match act {
                        Act::Start => self.watch.listen(true),
                        Act::Finish | Act::Discard => self.watch.listen(false),
                        Act::Again => {}
                    }
                    self.acts.push(act);
                }
            }
        }
        self
    }
}

#[test]
#[ignore = "types into the window in front"]
fn the_shortcut_starts_and_the_app_goes_on() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("EDIT");
    let mut ear = Ear::new(Way::Press);
    tap(VK_A);
    assert!(!ear.listen().touched, "keys are told while resting");
    page.shows("a");
    tap(VK_RMENU);
    assert_eq!(ear.listen().acts, [Act::Start]);
    input::write("말한 글", Break::ShiftEnter).unwrap();
    page.shows("a말한 글");
    assert!(!ear.listen().touched, "typing by this app looks like the user");
    tap(VK_A);
    assert!(ear.listen().touched);
    page.shows("a말한 글a");
    tap(VK_RMENU);
    assert_eq!(ear.listen().acts, [Act::Start, Act::Finish]);

    // Alt+V는 앱에 들어가지 않고, 메뉴도 열리지 않아 이어서 칠 수 있다.
    user(VK_RMENU, true);
    tap(VK_V);
    // 아직 누르고 있으면 적지 않는다. 뗀 뒤에 적으면 그대로 들어간다.
    assert!(!input::hands_off(Duration::from_millis(100)));
    let writer =
        thread::spawn(|| input::hands_off(Duration::from_secs(5)) && input::write("다시", Break::ShiftEnter).is_ok());
    thread::sleep(Duration::from_millis(150));
    page.shows("a말한 글a");
    user(VK_RMENU, false);
    assert!(writer.join().unwrap());
    page.shows("a말한 글a다시");
    assert_eq!(ear.listen().acts.last(), Some(&Act::Again));
    tap(VK_A);
    page.shows("a말한 글a다시a");
}

/// F9은 시스템에 등록하고, Caps Lock은 hook으로 받는다. 어느 쪽도 쓰던 앱에 누른 것이 가지 않는다.
#[test]
#[ignore = "types into the window in front"]
fn a_key_that_works_alone_is_kept_from_the_app() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("EDIT");
    // SAFETY: 키의 상태를 묻기만 한다. 켜짐은 이 스레드가 메시지를 받을 때 바뀌므로 창의 스레드가 아니어도 된다.
    let capitals = || unsafe { GetKeyState(VK_CAPITAL.0.into()) } & 1;
    let before = capitals();
    for (keys, key) in [(Keys::Function(9), VK_F9), (Keys::CapsLock, VK_CAPITAL)] {
        DOWNS.lock().unwrap().clear();
        page.set("");
        let mut ear = Ear::with(keys, Way::Press);
        tap(key);
        assert_eq!(ear.listen().acts, [Act::Start], "{keys:?}");
        tap(key);
        assert_eq!(ear.listen().acts, [Act::Start, Act::Finish], "{keys:?}");
        assert!(!ear.touched);
        // 누른 채 V를 누르면 마지막 글이다. V도 적히지 않는다.
        user(key, true);
        tap(VK_V);
        user(key, false);
        assert_eq!(ear.listen().acts[2..], [Act::Again], "{keys:?}");
        assert!(DOWNS.lock().unwrap().is_empty(), "{keys:?}");
        // 다른 키와 함께 누른 것은 쓰던 앱의 것이다.
        user(VK_SHIFT, true);
        tap(key);
        user(VK_SHIFT, false);
        assert_eq!(ear.listen().acts.len(), 3, "{keys:?}");
        assert!(DOWNS.lock().unwrap().contains(&key.0), "{keys:?}");
        if keys == Keys::CapsLock {
            tap_caps_back(&mut ear);
        }
        tap(VK_A);
        page.shows("a");
        drop(ear);
        let mut held = Ear::with(keys, Way::Hold);
        user(key, true);
        assert_eq!(held.listen().acts, [Act::Start], "{keys:?}");
        user(key, false);
        assert_eq!(held.listen().acts, [Act::Start, Act::Finish], "{keys:?}");
    }
    assert_eq!(capitals(), before, "the capital letters are on");
}

/// Shift+Caps Lock으로 바뀐 대문자를 되돌린다.
fn tap_caps_back(ear: &mut Ear) {
    user(VK_SHIFT, true);
    tap(VK_CAPITAL);
    user(VK_SHIFT, false);
    ear.listen();
}

#[test]
#[ignore = "types into the window in front"]
fn text_is_typed_while_the_shortcut_is_held() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("EDIT");
    let mut ear = Ear::new(Way::Hold);
    user(VK_RMENU, true);
    assert_eq!(ear.listen().acts, [Act::Start]);
    input::write("누르고 있는 동안", Break::ShiftEnter).unwrap();
    page.shows("누르고 있는 동안");
    user(VK_RMENU, false);
    assert_eq!(ear.listen().acts, [Act::Start, Act::Finish]);
}

#[test]
#[ignore = "types into the window in front"]
fn another_window_is_noticed_only_while_listening() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let first = Page::open("EDIT");
    let mut ear = Ear::new(Way::Press);
    let second = Page::open("EDIT");
    assert!(!ear.listen().touched);
    // 다른 키와 함께 누른 것은 단축키가 아니다.
    user(VK_RMENU, true);
    tap(VK_TAB);
    user(VK_RMENU, false);
    assert_eq!(ear.listen().acts, []);
    // Alt+Tab으로 앞의 창이 바뀌었을 수 있다.
    let third = Page::open("EDIT");
    tap(VK_RMENU);
    assert_eq!(ear.listen().acts, [Act::Start]);
    assert!(!ear.touched);
    let fourth = Page::open("EDIT");
    assert!(ear.listen().touched);
    drop((first, second, third, fourth));
}

#[test]
#[ignore = "types into the window in front"]
fn nothing_is_typed_after_the_window_has_changed() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let reader = Reader::new().unwrap();
    let step = Step::Write { over: String::new(), text: "말한 글".into() };
    let first = Page::open("EDIT");
    let aim = here();
    let second = Page::open("EDIT");
    assert_eq!(reader.apply(&step, Break::ShiftEnter, &aim), Err(Failed::Moved));
    // 같은 칸이어도 사용자가 손댔으면 적지 않는다.
    let touched = Arc::new(std::sync::atomic::AtomicBool::new(true));
    assert_eq!(reader.apply(&step, Break::ShiftEnter, &Aim::take(touched)), Err(Failed::Moved));
    thread::sleep(Duration::from_millis(200));
    assert_eq!((first.text(), second.text()), (String::new(), String::new()));
}

#[test]
#[ignore = "types into the window in front"]
fn nothing_is_typed_into_a_password_box() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let reader = Reader::new().unwrap();
    let step = Step::Write { over: String::new(), text: "말한 글".into() };
    let page = Page::open_with("EDIT", ES_PASSWORD);
    assert!(reader.is_password());
    page.set("abc");
    assert_eq!((reader.context(8), reader.before("abc"), reader.place("abc")), (None, None, None));
    page.set("");
    assert_eq!(reader.apply(&step, Break::ShiftEnter, &here()), Err(Failed::Password));
    thread::sleep(Duration::from_millis(200));
    assert_eq!(page.text(), "");
    drop(page);
    let page = Page::open("EDIT");
    assert!(!reader.is_password());
    reader.apply(&step, Break::ShiftEnter, &here()).unwrap();
    page.shows("말한 글");
}

#[test]
#[ignore = "types into the window in front"]
fn the_place_of_the_caret_is_known() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let reader = Reader::new().unwrap();
    for class in CLASSES {
        let page = Page::open(class);
        input::write("내일 모임은", Break::ShiftEnter).unwrap();
        page.shows("내일 모임은");
        reader.before("내일 모임은").unwrap();
        let place = reader.place("내일 모임은").expect("the place is known");
        let caret = page.caret();
        println!("{class}: {place:?}, caret {caret:?}");
        assert_eq!((place.sample.as_str(), place.gap.as_str(), place.last), ("모임은", "", true));
        assert!(place.right > place.left && place.end > place.right);
        assert!((place.edge - caret.0 as f32).abs() <= 3.0, "the word ends away from the caret");
        assert!(place.top <= caret.1 as f32 + 3.0 && place.bottom + 3.0 >= caret.2 as f32);

        // 빈칸으로 끝나면 낱말의 자리는 그대로이고 빈칸을 따로 안다.
        input::write(" ", Break::ShiftEnter).unwrap();
        reader.before("모임은 ").unwrap();
        let spaced = reader.place("내일 모임은 ").expect("the place is known");
        assert_eq!((spaced.edge, spaced.gap.as_str()), (place.edge, " "));
        tap(VK_LEFT);

        // 커서를 한 글자 앞으로 옮기면 뒤에 글이 있다.
        tap(VK_LEFT);
        assert!(!reader.place("내일 모임").expect("the place is known").last);

        // 한글과 문장 부호의 글꼴이 달라도 한글의 글꼴을 안다.
        page.set("");
        input::write("앞의 글.", Break::ShiftEnter).unwrap();
        page.shows("앞의 글.");
        reader.before("앞의 글.").unwrap();
        let mixed = reader.place("앞의 글.").expect("the place is known");
        assert_eq!((mixed.sample.as_str(), &mixed.font.name), ("글", &place.font.name));
        assert!((mixed.edge - page.caret().0 as f32).abs() <= 3.0 && mixed.edge > mixed.right);
    }
}

/// 앱의 작은 창이 보이면 그 자리. 화면의 왼쪽, 위, 오른쪽, 아래다.
fn pane() -> Option<RECT> {
    float(w!("Verbatim"))
}

/// 앱이 띄운, 이름이 `title`인 창이 보이면 그 자리.
fn float(title: PCWSTR) -> Option<RECT> {
    // SAFETY: 창을 찾고 그 자리를 묻기만 한다.
    unsafe {
        let window =
            FindWindowW(w!("verbatim-float"), title).ok().filter(|window| IsWindowVisible(*window).as_bool())?;
        let mut rect = RECT::default();
        GetWindowRect(window, &mut rect).ok()?;
        Some(rect)
    }
}

/// 화면의 한 부분을 `VERBATIM_SHOTS` 폴더에 BMP로 남긴다. 사람이 눈으로 보는 데 쓴다.
fn shoot(name: &str, rect: RECT) {
    let Some(folder) = env::var_os("VERBATIM_SHOTS") else { return };
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    let mut pixels = vec![0_u8; (width * height * 4) as usize];
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut form = BITMAPINFO { bmiHeader: header, ..Default::default() };
    // SAFETY: 만든 그림과 DC는 여기에서 놓고, 픽셀은 그림의 크기만큼 잡은 자리에 읽는다.
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let picture = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, picture.into());
        BitBlt(memory, 0, 0, width, height, Some(screen), rect.left, rect.top, SRCCOPY).unwrap();
        SelectObject(memory, old);
        let to = Some(pixels.as_mut_ptr().cast());
        assert_ne!(GetDIBits(memory, picture, 0, height as u32, to, &mut form, DIB_RGB_COLORS), 0);
        _ = DeleteObject(picture.into());
        _ = DeleteDC(memory);
        ReleaseDC(None, screen);
    }
    let mut file = b"BM".to_vec();
    file.extend((54 + pixels.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(54_u32.to_le_bytes());
    for number in [40, width, -height] {
        file.extend(number.to_le_bytes());
    }
    file.extend([1, 0, 32, 0]);
    file.extend([0; 24]);
    file.extend(&pixels);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(std::path::Path::new(&folder).join(format!("{name}.bmp")), file).unwrap();
}

/// 앱을 따로 실행해 단축키를 누르고, 시험용 음성의 글이 칸에 적히는지 본다. `VERBATIM_APP`은 앱의 실행 파일이다.
#[test]
#[ignore = "types into the window in front"]
fn spoken_text_is_written_by_the_app() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("RICHEDIT50W");
    let Some(mut app) = App::start(&[]) else { return };
    // 모델을 연다. 여는 동안에도 말할 수 있지만 hook이 걸린 뒤여야 한다.
    thread::sleep(Duration::from_secs(15));
    assert!(app.0.try_wait().unwrap().is_none(), "the app has ended");
    input::write("앞의 글.", Break::ShiftEnter).unwrap();
    page.shows("앞의 글.");
    let started = Instant::now();
    assert!(pane().is_none(), "the small window is shown while resting");
    tap(VK_RMENU);
    // 나타나는 동안과 다 나타난 뒤.
    for i in 0..8 {
        if let Some(rect) = pane() {
            shoot(&format!("1-appears-{i}"), rect);
        }
        thread::sleep(Duration::from_millis(60));
    }
    let (mut shots, mut ghosts) = (0, 0);
    let (mut last, mut changed) = (page.text(), Instant::now());
    // 음성이 끝나면 스스로 멈춘다. 글이 있고 8초 동안 그대로면 다 적은 것이다.
    while started.elapsed() < Duration::from_secs(120)
        && (last == "앞의 글." || changed.elapsed() < Duration::from_secs(8))
    {
        thread::sleep(Duration::from_millis(50));
        let now = page.text();
        assert!(now.starts_with("앞의 글."), "{now}");
        if now != last {
            println!("{:5} ms: {}", started.elapsed().as_millis(), &now["앞의 글.".len()..]);
            (last, changed) = (now, Instant::now());
        }
        let due = shots < 30 && started.elapsed() > Duration::from_millis(1000 + shots * 300);
        if let Some(rect) = pane().filter(|_| due) {
            shoot(&format!("2-listens-{shots:02}"), rect);
            shots += 1;
        }
        // 굳지 않은 글이 칸 위에 겹쳐 있어도, 누르면 뒤의 칸이 눌린다.
        if let Some(rect) = float(w!("Verbatim ghost")) {
            let caret = page.caret();
            let middle = POINT { x: caret.0 + 12, y: (rect.top + rect.bottom) / 2 };
            // SAFETY: 그 자리의 창을 묻기만 한다.
            assert_eq!(unsafe { WindowFromPoint(middle) }, page.edit(), "the grey text is in the way");
            if ghosts < 24 {
                // SAFETY: 받을 자리를 넘긴다.
                let mut around = RECT::default();
                unsafe { GetWindowRect(page.edit(), &mut around).unwrap() };
                shoot(&format!("3-box-{ghosts:02}"), RECT { bottom: around.top + 60, ..around });
            }
            ghosts += 1;
            thread::sleep(Duration::from_millis(100));
        }
        // SAFETY: 앞에 있는 창을 묻기만 한다.
        assert_eq!(unsafe { GetForegroundWindow().0 as isize }, page.top, "the small window took the input");
    }
    assert!(shots > 3, "the small window was not shown");
    assert!(ghosts > 3, "the grey text was not shown");
    assert!(float(w!("Verbatim ghost")).is_none(), "the grey text stays after everything is written");
    assert!(pane().is_none(), "the small window stays after everything is written");
    let bare: String = last.chars().filter(|c| !c.is_whitespace()).collect();
    // 끝의 마침표는 휴대폰의 음성 키보드처럼 처음 값으로는 빼고 적는다.
    assert_eq!(bare, "앞의글.에어로스미스는투어콘서트에남아있는공연들을취소했다");
    assert!(last.starts_with("앞의 글. 에어로"), "the text is not spaced from the text before: {last}");
}

fn text_of(edit: HWND) -> String {
    // SAFETY: 받을 자리와 그 길이를 넘긴다.
    unsafe {
        let length = SendMessageW(edit, WM_GETTEXTLENGTH, None, None).0 as usize;
        let mut units = vec![0u16; length + 1];
        let (size, to) = (WPARAM(units.len()), LPARAM(units.as_mut_ptr() as isize));
        let read = SendMessageW(edit, WM_GETTEXT, Some(size), Some(to)).0 as usize;
        // 글이 들어가는 도중에 읽으면 이모지가 반만 있을 수 있다.
        String::from_utf16_lossy(&units[..read]).replace("\r\n", "\n").replace(['\r', '\u{b}'], "\n")
    }
}

/// 따로 실행한 앱. 버리면 끝낸다.
struct App(std::process::Child);

impl App {
    /// `more`는 시험 음성 말고 더 넘길 인자다. `VERBATIM_APP`이 없으면 `None`이다.
    fn start(more: &[&str]) -> Option<Self> {
        let Some(path) = env::var_os("VERBATIM_APP") else {
            println!("VERBATIM_APP is not set");
            return None;
        };
        let app = std::process::Command::new(path).arg("type=ko-10s").args(more).current_dir("..").spawn();
        Some(Self(app.unwrap()))
    }

    /// 앱이 켜지면 단축키를 누른다. 말하기 시작한 때를 돌려준다.
    ///
    /// 작은 창은 보이지 않아도 단축키를 받을 수 있게 된 뒤에 만들어진다. 기다리지 않고 거듭 누르면 늦게 받은 두 번째가 말하기를 끝낸다.
    fn talk(&mut self) -> Instant {
        let started = Instant::now();
        // SAFETY: 창을 찾기만 한다.
        while unsafe { FindWindowW(w!("verbatim-float"), w!("Verbatim")) }.is_err() {
            assert!(self.0.try_wait().unwrap().is_none(), "the app has ended");
            assert!(started.elapsed() < Duration::from_secs(30), "the app is not ready");
            thread::sleep(Duration::from_millis(20));
        }
        // 작은 창을 만든 바로 뒤에 단축키를 지켜보기 시작한다.
        thread::sleep(Duration::from_secs(1));
        let pressed = Instant::now();
        tap(VK_RMENU);
        while pane().is_none() {
            assert!(pressed.elapsed() < Duration::from_secs(15), "the shortcut is not noticed");
            thread::sleep(Duration::from_millis(20));
        }
        pressed
    }
}

impl Drop for App {
    fn drop(&mut self) {
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

const SAID: &str = " 에어로 스미스는 투어 콘서트에 남아 있는 공연들을 취소했다";

/// 칸의 글이 `text`가 될 때까지 기다린다. 기다리는 동안 앞의 글이 바뀌면 실패한다.
#[track_caller]
fn wait_for(page: &Page, text: &str, given: &str) {
    let started = Instant::now();
    while page.text() != text {
        let now = page.text();
        assert!(now.starts_with(given), "the text of the user has changed: {now:?}");
        assert!(started.elapsed() < Duration::from_secs(60), "{now:?} is not {text:?}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// `text`가 `time` 동안 그대로인지 본다.
#[track_caller]
fn stays(page: &Page, text: &str, time: Duration) {
    let started = Instant::now();
    while started.elapsed() < time {
        assert_eq!(page.text(), text);
        thread::sleep(Duration::from_millis(20));
    }
}

/// 모델을 올리는 동안 시작한 말도 처음부터 적힌다.
#[test]
#[ignore = "types into the window in front"]
fn words_said_before_the_model_is_open_are_written() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("RICHEDIT50W");
    let started = Instant::now();
    let Some(mut app) = App::start(&["opens=12"]) else { return };
    let spoke = app.talk();
    let early = Duration::from_secs(12).saturating_sub(spoke - started);
    println!("spoke {} ms before the model starts to open", early.as_millis());
    // 시험 음성의 말이 끝나는 7초보다 오래 남아 있어야, 모든 말을 모델 없이 듣는다.
    assert!(early > Duration::from_secs(8), "the model was already opening");
    wait_for(&page, SAID.trim_start(), "");
}

/// 말이 끝난 뒤 언어 모델이 나눈 줄이 칸에도 들어가고, 앞에 있던 글은 그대로다.
#[test]
#[ignore = "types into the window in front"]
fn tidied_text_replaces_what_was_said() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("RICHEDIT50W");
    let Some(mut app) = App::start(&[TIDY, "tidyMs=1500"]) else { return };
    page.set("");
    input::write("앞의 글.", Break::ShiftEnter).unwrap();
    app.talk();
    wait_for(&page, &format!("앞의 글.{SAID}"), "앞의 글.");
    if let Some(rect) = pane() {
        shoot("4-tidying", rect);
    }
    // 나눈 줄은 휴대폰의 음성 키보드처럼 앞의 글 아래에서 시작한다.
    wait_for(&page, &format!("앞의 글.\n{TIDIED}"), "앞의 글.");
    // 되돌리는 버튼은 5초 동안 보인다.
    assert!(pane().is_some());
    thread::sleep(Duration::from_secs(3));
    until("the small window to go", || pane().is_none());
}

const TIDIED: &str = "에어로 스미스는\n투어 콘서트에 남아 있는 공연들을 취소했다";
const TIDY: &str = "tidy=스미스는 =>스미스는\\n";

/// 정리하는 동안 사용자가 글을 치면 칸을 건드리지 않는다. 친 글과 말한 글이 모두 남고, 정리한 글은 작은 창에 남는다.
#[test]
#[ignore = "types into the window in front"]
fn text_typed_while_tidying_is_kept() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("RICHEDIT50W");
    let Some(mut app) = App::start(&[TIDY, "tidyMs=4000"]) else { return };
    app.talk();
    wait_for(&page, SAID.trim_start(), "");
    tap(VK_A);
    let kept = format!("{}a", SAID.trim_start());
    page.shows(&kept);
    stays(&page, &kept, Duration::from_secs(8));
    let rect = pane().expect("the tidied text is left in the small window");
    shoot("5-left", rect);
}

/// 정리하는 동안 다른 창으로 옮기면 어느 칸도 건드리지 않는다.
#[test]
#[ignore = "types into the window in front"]
fn nothing_is_tidied_after_the_window_has_changed() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("RICHEDIT50W");
    let Some(mut app) = App::start(&[TIDY, "tidyMs=4000"]) else { return };
    app.talk();
    wait_for(&page, SAID.trim_start(), "");
    let other = Page::open("RICHEDIT50W");
    other.set("스미스는 ");
    stays(&page, SAID.trim_start(), Duration::from_secs(8));
    assert_eq!(other.text(), "스미스는 ");
}

/// 쓰던 앱이 잠깐 멈춰도 글이 사라지지 않는다. 다시 답하면 정리한 글로 바뀌거나, 말한 글이 그대로 남는다.
#[test]
#[ignore = "types into the window in front"]
fn an_app_that_stops_answering_loses_nothing() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("RICHEDIT50W");
    let Some(mut app) = App::start(&[TIDY, "tidyMs=1000"]) else { return };
    page.set("");
    input::write("앞의 글.", Break::ShiftEnter).unwrap();
    app.talk();
    let said = format!("앞의 글.{SAID}");
    wait_for(&page, &said, "앞의 글.");
    page.freeze(Duration::from_secs(5));
    thread::sleep(Duration::from_secs(12));
    let tidied = format!("앞의 글.\n{TIDIED}");
    let now = page.text();
    println!("after the app came back: {now:?}");
    assert!(now == said || now == tidied, "{now:?}");
}

/// 정리하는 동안 다시 말하면 정리를 그만두고 듣는다. 앞에 말한 글은 그대로이고, 새로 말한 글이 그 뒤에 온다.
#[test]
#[ignore = "types into the window in front"]
fn speaking_again_while_tidying_keeps_what_was_said() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("RICHEDIT50W");
    let Some(mut app) = App::start(&[TIDY, "tidyMs=30000"]) else { return };
    app.talk();
    let said = SAID.trim_start();
    wait_for(&page, said, "");
    // 마지막 글이 적힌 뒤에도 소리가 조금 남아 있다. 듣기가 끝나고 정리만 남을 때까지 기다린다.
    thread::sleep(Duration::from_secs(5));
    assert_eq!(page.text(), said);
    tap(VK_RMENU);
    let started = Instant::now();
    while !page.text()[said.len()..].trim_start_matches(['.', ' ']).starts_with(said) {
        let now = page.text();
        assert!(now.starts_with(said), "what was said has changed: {now:?}");
        assert!(started.elapsed() < Duration::from_secs(40), "the second dictation is not written: {now:?}");
        thread::sleep(Duration::from_millis(20));
    }
    println!("both dictations: {:?}", page.text());
}

fn click_at(x: i32, y: i32) {
    // SAFETY: 커서를 옮겨 누른다.
    unsafe {
        SetCursorPos(x, y).unwrap();
        for flags in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
            let mi = MOUSEINPUT { dwFlags: flags, ..Default::default() };
            let input = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } };
            assert_eq!(SendInput(&[input], size_of::<INPUT>() as i32), 1);
            thread::sleep(Duration::from_millis(60));
        }
    }
}

/// 작은 창의 아래 가운데에 있는 버튼을 누른다. 배율은 100%다.
fn press_middle_button() {
    let rect = pane().expect("the small window is shown");
    click_at((rect.left + rect.right) / 2, rect.bottom - 32 - 26);
}

/// 정리한 글을 되돌리면 말한 글로 한 번에 돌아간다. 그사이 글을 쳤으면 칸을 건드리지 않는다.
#[test]
#[ignore = "types into the window in front"]
fn tidied_text_can_be_undone() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    for types in [false, true] {
        let page = Page::open("RICHEDIT50W");
        let Some(mut app) = App::start(&[TIDY, "tidyMs=1500"]) else { return };
        page.set("");
        input::write("앞의 글.", Break::ShiftEnter).unwrap();
        app.talk();
        let tidied = format!("앞의 글.\n{TIDIED}");
        wait_for(&page, &tidied, "앞의 글.");
        // 버튼이 다 나타난 뒤에 누른다.
        thread::sleep(Duration::from_millis(1200));
        if let Some(rect) = pane() {
            shoot("7-undo", rect);
        }
        if types {
            tap(VK_A);
            page.shows(&format!("{tidied}a"));
        }
        press_middle_button();
        if types {
            stays(&page, &format!("{tidied}a"), Duration::from_secs(2));
            shoot("7-kept", pane().expect("the text before tidying is left"));
        } else {
            page.shows(&format!("앞의 글.{SAID}"));
            until("the small window to go", || pane().is_none());
            // 이어서 치는 글은 그 뒤에 온다. 버튼을 눌러도 커서는 쓰던 칸에 있다.
            tap(VK_A);
            page.shows(&format!("앞의 글.{SAID}a"));
        }
    }
}

/// 단축키를 고르는 창에서 키를 바꾸면 바로 그 키로 시작한다. 고르면서 누른 것은 받아쓰기를 시작하지 않는다.
#[test]
#[ignore = "types into the window in front"]
fn the_shortcut_is_changed_in_the_window() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("RICHEDIT50W");
    let Some(_app) = App::start(&["window=1"]) else { return };
    let mut window = HWND::default();
    let started = Instant::now();
    // 음성 모델을 여는 동안에는 늦을 수 있다.
    while !unsafe { IsWindowVisible(window) }.as_bool() {
        assert!(started.elapsed() < Duration::from_secs(30), "the window of the shortcut is not shown");
        thread::sleep(Duration::from_millis(50));
        // SAFETY: 창을 찾기만 한다.
        window = unsafe { FindWindowW(w!("VerbatimScreen"), w!("Verbatim")) }.unwrap_or_default();
    }
    let mut whole = RECT::default();
    // SAFETY: 창을 글을 적을 창의 제목 줄과 겹치지 않게 옮기고, 받을 자리를 넘긴다.
    unsafe {
        SetWindowPos(window, None, 560, 100, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
        GetWindowRect(window, &mut whole).unwrap();
    }
    let front = |window: HWND, x: i32, y: i32| {
        // SAFETY: 앞에 있는 창을 묻기만 한다.
        let ahead = || unsafe { GetForegroundWindow() };
        let before = ahead();
        if before != window {
            click_at(x, y);
        }
        for _ in 0..50 {
            if ahead() == window {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        shoot("8-front", RECT { left: 0, top: 0, right: 1024, bottom: 768 });
        panic!("{before:?} became {:?} {:?}, not {window:?} {:?}", ahead(), title(ahead()), title(window));
    };
    // 글을 적을 창은 늘 위에 있어 이 창의 왼쪽을 가린다.
    let bar = (whole.left + 230, whole.top + 15);
    front(window, bar.0, bar.1);
    // SAFETY: 키의 상태를 묻기만 한다.
    let capitals = || unsafe { GetKeyState(VK_CAPITAL.0.into()) } & 1;
    let before = capitals();
    // "다른 키로 바꾸기"는 창의 안쪽 가운데에 있다. 혼자 쓰는 키이면 알리는 글이 그 위에 한 줄 더 있다. 배율은 100%다.
    let pick = |lower: i32, key: VIRTUAL_KEY, name: &str| {
        thread::sleep(Duration::from_secs(1));
        let mut inside = POINT { x: 0, y: 107 + lower };
        // SAFETY: 자리를 바꿔 적기만 한다.
        assert!(unsafe { ClientToScreen(window, &mut inside) }.as_bool());
        click_at((whole.left + whole.right) / 2, inside.y);
        thread::sleep(Duration::from_secs(1));
        tap(VK_A);
        thread::sleep(Duration::from_secs(1));
        shoot(&format!("8-{name}-picking"), whole);
        tap(key);
        thread::sleep(Duration::from_secs(1));
        shoot(&format!("8-{name}"), whole);
        assert!(pane().is_none(), "{name}: picking has started the dictation");
    };
    thread::sleep(Duration::from_secs(1));
    shoot("8-first", whole);
    pick(0, VK_CAPITAL, "caps");
    assert_eq!(capitals(), before, "the capital letters are on");
    pick(32, VK_F9, "f9");
    front(HWND(page.top as *mut _), 300, 200);
    tap(VK_F9);
    wait_for(&page, SAID.trim_start(), "");
    // 다음 시험을 위해 되돌린다.
    front(window, bar.0, bar.1);
    pick(32, VK_RMENU, "right-alt");
    front(HWND(page.top as *mut _), 300, 200);
    tap(VK_RMENU);
    until("the dictation to start", || pane().is_some());
}

/// 실제로 쓰는 앱. 글은 창에서 읽는다. 버리면 끝낸다.
struct Real {
    process: std::process::Child,
    window: isize,
    /// 웹페이지이면 창의 이름에서, 아니면 이 칸에서 읽는다.
    edit: Option<isize>,
    _folder: Option<TempFolder>,
}

/// 브라우저가 쓰는 폴더. 사용자의 프로필과 섞이지 않는다.
struct TempFolder(std::path::PathBuf);

impl Drop for TempFolder {
    fn drop(&mut self) {
        // 브라우저가 늦게 놓은 파일은 남을 수 있다. CI의 PC는 쓰고 버린다.
        _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 칸의 글을 창의 이름에 옮겨 적는 페이지. 입력을 받고 있으면 `[`, 아니면 `(`로 시작한다. 이름에서는 빈칸이 하나로 줄고 줄바꿈이 없어지므로 다른 글자로 바꾼다.
const PAGE: &str = "<!DOCTYPE html><meta charset=utf-8><body style='margin:0;font:16px sans-serif'>BOX<script>
const box=document.querySelector('#box');
const show=()=>{const text=box.value??box.innerText;document.title=(document.hasFocus()&&document.activeElement===box?'[':'(')+text.replace(/\\n/g,'/').replace(/[ \\u00a0]/g,'_')+']'};
box.addEventListener('input',show);box.focus();show();setInterval(show,50);</script>";

const BOXES: [&str; 2] = [
    "<textarea id=box style='width:95vw;height:80vh;font:inherit'></textarea>",
    "<div id=box contenteditable style='width:95vw;height:80vh;white-space:pre-wrap'></div>",
];

const BROWSERS: [&str; 2] = [
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
];

impl Real {
    fn notepad() -> Self {
        let process = std::process::Command::new("notepad.exe").spawn().unwrap();
        let id = process.id();
        let window = window_of(id, |_| true);
        // SAFETY: 그 창의 칸을 찾기만 한다.
        let edit = unsafe { FindWindowExW(Some(HWND(window as *mut _)), None, w!("Edit"), None) }.unwrap();
        let app = Self { process, window, edit: Some(edit.0 as isize), _folder: None };
        app.front();
        app
    }

    /// 없는 브라우저이면 `None`.
    fn browser(path: &str, kind: &str) -> Option<Self> {
        if !std::path::Path::new(path).exists() {
            println!("{path} is not here");
            return None;
        }
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = env::temp_dir().join(format!("verbatim-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let page = folder.join("page.html");
        std::fs::write(&page, PAGE.replace("BOX", kind)).unwrap();
        let profile = format!("--user-data-dir={}", folder.join("profile").display());
        let process = std::process::Command::new(path)
            .args([&profile, "--no-first-run", "--no-default-browser-check", "--new-window", "--window-size=900,600"])
            .arg(format!("--app=file:///{}", page.display().to_string().replace('\\', "/")))
            .spawn()
            .unwrap();
        let window = window_of(0, |title| title.starts_with(['[', '(']));
        let app = Self { process, window, edit: None, _folder: Some(TempFolder(folder)) };
        app.front();
        app.click();
        until("the page to take the input", || title(HWND(app.window as *mut _)).starts_with('['));
        // 처음 켠 브라우저는 커서를 둔 뒤에도 잠깐 글쇠를 버린다. 하나가 들어갈 때까지 쳐 보고 지운다.
        until("the page to take a key", || {
            tap(VK_A);
            thread::sleep(Duration::from_millis(300));
            !app.text().is_empty()
        });
        until("the page to be empty", || {
            tap(VK_BACK);
            thread::sleep(Duration::from_millis(100));
            app.text().trim().is_empty()
        });
        Some(app)
    }

    fn front(&self) {
        let window = HWND(self.window as *mut _);
        until("the app to come to the front", || {
            // SAFETY: 창을 앞으로 부르고, 앞에 있는 창을 묻는다.
            unsafe {
                _ = SetForegroundWindow(window);
                GetForegroundWindow() == window
            }
        });
    }

    /// 창의 가운데를 눌러 칸에 커서를 둔다.
    fn click(&self) {
        let mut rect = RECT::default();
        // SAFETY: 받을 자리를 넘긴다.
        unsafe { GetWindowRect(HWND(self.window as *mut _), &mut rect).unwrap() };
        click_at((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
    }

    fn text(&self) -> String {
        if let Some(edit) = self.edit {
            return text_of(HWND(edit as *mut _));
        }
        let title = title(HWND(self.window as *mut _));
        let text = title.strip_prefix(['[', '(']).and_then(|rest| rest.split_once(']')).map_or("", |(text, _)| text);
        text.replace('/', "\n").replace('_', " ")
    }

    #[track_caller]
    fn shows(&self, text: &str, time: Duration) {
        let started = Instant::now();
        while self.text() != text {
            assert!(started.elapsed() < time, "{:?} is not {text:?}", self.text());
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        // 브라우저는 프로세스가 여럿이므로 딸린 것까지 끝낸다.
        let id = self.process.id().to_string();
        _ = std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &id]).output();
        _ = self.process.wait();
    }
}

fn title(window: HWND) -> String {
    let mut units = [0_u16; 1024];
    // SAFETY: 받을 자리를 넘긴다.
    let length = unsafe { GetWindowTextW(window, &mut units) } as usize;
    String::from_utf16_lossy(&units[..length])
}

/// 보이는 창 가운데 `process`의 것이고 이름이 `fits`인 것. `process`가 0이면 프로세스를 가리지 않는다.
fn window_of(process: u32, fits: fn(&str) -> bool) -> isize {
    struct Search {
        process: u32,
        fits: fn(&str) -> bool,
        found: isize,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: 부르는 동안 살아 있는 것을 넘겼다.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut owner = 0;
        // SAFETY: 창의 주인과 보이는지를 묻기만 한다.
        let visible = unsafe {
            GetWindowThreadProcessId(window, Some(&mut owner));
            IsWindowVisible(window).as_bool()
        };
        if visible && (search.process == 0 || owner == search.process) && (search.fits)(&title(window)) {
            search.found = window.0 as isize;
        }
        BOOL::from(search.found == 0)
    }
    let mut search = Search { process, fits, found: 0 };
    let started = Instant::now();
    while search.found == 0 {
        assert!(started.elapsed() < Duration::from_secs(60), "the window of the app does not appear");
        // SAFETY: 부르는 동안 `search`가 살아 있다.
        _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
        thread::sleep(Duration::from_millis(50));
    }
    search.found
}

/// 메모장과 브라우저의 칸에서도 적은 글을 읽고, 그 글만 바꾸고, 자리를 안다.
#[test]
#[ignore = "types into the window in front"]
fn real_apps_take_text_and_changes() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    assert!(env::var_os("GITHUB_ACTIONS").is_some(), "this test types into the window in front, so it runs only in CI");
    let try_one = |name: &str, app: Real| {
        let reader = Reader::new().unwrap();
        let wait = Duration::from_secs(5);
        input::write("앞의 글.", Break::of_front()).unwrap();
        app.shows("앞의 글.", wait);
        input::write(" 내일 모임은 세 시예요", Break::of_front()).unwrap();
        app.shows("앞의 글. 내일 모임은 세 시예요", wait);
        let before = reader.before(" 내일 모임은 세 시예요");
        let place = reader.place("앞의 글. 내일 모임은 세 시예요");
        println!("REAL {name}: before={before:?} place={place:?}");
        let Some(before) = before else { return println!("REAL {name}: the text cannot be read") };
        assert!(before.ends_with(" 내일 모임은 세 시예요"), "{name}: {before:?}");
        let step =
            Step::Write { over: "세 시예요".into(), text: "네 시예요.\n장소는 그대로예요".into() };
        let done = reader.apply(&step, Break::of_front(), &here());
        println!("REAL {name}: changed {done:?}");
        done.unwrap();
        app.shows("앞의 글. 내일 모임은 네 시예요.\n장소는 그대로예요", wait);
    };
    try_one("notepad", Real::notepad());
    for path in BROWSERS {
        for kind in BOXES {
            let name = format!("{} {}", path.rsplit('\\').next().unwrap(), &kind[1..5]);
            if let Some(app) = Real::browser(path, kind) {
                try_one(&name, app);
            }
        }
    }
}

/// 말한 글이 메모장과 브라우저의 칸에 적히고, 정리한 글로 바뀐다.
#[test]
#[ignore = "types into the window in front"]
fn spoken_text_is_written_into_real_apps() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    assert!(env::var_os("GITHUB_ACTIONS").is_some(), "this test types into the window in front, so it runs only in CI");
    let try_one = |name: &str, real: Real| {
        let Some(mut app) = App::start(&[TIDY, "tidyMs=1500"]) else { return };
        input::write("앞의 글.", Break::of_front()).unwrap();
        real.shows("앞의 글.", Duration::from_secs(5));
        app.talk();
        let (started, tidied) = (Instant::now(), format!("앞의 글.\n{TIDIED}"));
        let mut ghosts = 0;
        while real.text() != tidied {
            let now = real.text();
            assert!(now.starts_with("앞의 글."), "{name}: the text of the user has changed: {now:?}");
            assert!(started.elapsed() < Duration::from_secs(60), "{name}: {now:?} is not {tidied:?}");
            if float(w!("Verbatim ghost")).is_some() {
                if ghosts % 10 == 0 && ghosts < 60 {
                    let mut rect = RECT::default();
                    // SAFETY: 받을 자리를 넘긴다.
                    unsafe { GetWindowRect(HWND(real.window as *mut _), &mut rect).unwrap() };
                    shoot(
                        &format!("6-{}-{ghosts:02}", name.replace([' ', '.'], "-")),
                        RECT { bottom: rect.top + 160, ..rect },
                    );
                }
                ghosts += 1;
            }
            thread::sleep(Duration::from_millis(50));
        }
        println!("REAL {name}: written and tidied, the grey text was seen {ghosts} times");
    };
    try_one("notepad", Real::notepad());
    for path in BROWSERS {
        for kind in BOXES {
            let name = format!("{} {}", path.rsplit('\\').next().unwrap(), &kind[1..5]);
            if let Some(app) = Real::browser(path, kind) {
                try_one(&name, app);
            }
        }
    }
}

/// 정리하는 동안 비밀번호 칸으로 옮겨 단축키를 누르면 듣지 않고, 작은 창도 남지 않는다.
#[test]
#[ignore = "types into the window in front"]
fn a_password_box_ends_the_tidying_without_listening() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let page = Page::open("RICHEDIT50W");
    let Some(mut app) = App::start(&[TIDY, "tidyMs=30000"]) else { return };
    app.talk();
    wait_for(&page, SAID.trim_start(), "");
    thread::sleep(Duration::from_secs(5));
    let secret = Page::open_with("EDIT", ES_PASSWORD);
    tap(VK_RMENU);
    until("the small window to go", || pane().is_none());
    thread::sleep(Duration::from_secs(4));
    assert_eq!((page.text().as_str(), secret.text().as_str()), (SAID.trim_start(), ""));
}
