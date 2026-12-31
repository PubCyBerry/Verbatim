//! 다른 앱을 쓰는 동안 단축키와, 말하는 동안 사용자가 손댄 것을 알아차린다.
//!
//! 시스템은 모든 앱에서 누른 글쇠를 여기에 알려 준다. 그래서 받는 자리에서 바로 [`Key`]로 바꾸고, 번호는 두지도 넘기지도 않는다.
//! 쉬는 동안에는 단축키만 본다. 마우스와 창은 말하는 동안에만 지켜본다.

use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

use verbatim_core::shortcut::{Act, Answer, Key, Shortcut, Stroke, Way};
use windows::{
    Win32::{
        Foundation::{HMODULE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{GetCurrentProcessId, GetCurrentThreadId},
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetKeyboardLayoutList, HKL, MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW, VIRTUAL_KEY,
                VK_CONTROL, VK_ESCAPE, VK_HANGUL, VK_LCONTROL, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
                VK_SHIFT, VK_V,
            },
            WindowsAndMessaging::{
                CallNextHookEx, EVENT_SYSTEM_FOREGROUND, GetMessageW, GetWindowThreadProcessId, HC_ACTION, HHOOK,
                KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
                WH_KEYBOARD_LL, WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT, WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN,
                WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_XBUTTONDOWN, WindowFromPoint,
            },
        },
    },
    core::Result,
};

use crate::input::{self, OWN};

/// 알아차린 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Act(Act),
    /// 말하는 동안 사용자가 글쇠나 마우스를 눌렀거나 입력을 받는 창이 바뀌었다. 무엇인지는 알리지 않는다.
    Touched,
}

/// 단축키로 쓰는 키.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    /// 오른쪽 Alt 하나.
    RightAlt,
    /// Ctrl을 누른 채 Win. 오른쪽 Alt가 한/영 키인 PC에서 쓴다.
    CtrlWin,
}

impl Keys {
    /// 이 PC에서 처음 값으로 쓸 키. 한글 자판의 "종류 1"에서는 오른쪽 Alt가 한/영 키이므로 빼앗지 않는다.
    pub fn usual() -> Self {
        let mut layouts = [HKL::default(); 32];
        // SAFETY: 받을 자리를 넘기고, 자판의 표를 읽기만 한다.
        let toggles = unsafe {
            let count = GetKeyboardLayoutList(Some(&mut layouts)).clamp(0, 32) as usize;
            let right_alt = |layout: &HKL| MapVirtualKeyExW(0xe038, MAPVK_VSC_TO_VK_EX, Some(*layout));
            layouts[..count].iter().any(|layout| right_alt(layout) == u32::from(VK_HANGUL.0))
        };
        if toggles { Self::CtrlWin } else { Self::RightAlt }
    }

    /// 화면에 적는 이름.
    pub fn name(self) -> &'static str {
        match self {
            Self::RightAlt => "오른쪽 Alt",
            Self::CtrlWin => "Ctrl+Win",
        }
    }

    fn code(self) -> u16 {
        match self {
            Self::RightAlt => VK_RMENU.0,
            Self::CtrlWin => VK_LWIN.0,
        }
    }
}

struct Eye {
    keys: Keys,
    touched: Arc<AtomicBool>,
    shortcut: Shortcut,
    listening: Arc<AtomicBool>,
    tell: Box<dyn FnMut(Seen)>,
}

thread_local! {
    static EYE: RefCell<Option<Eye>> = const { RefCell::new(None) };
}

/// 말하는 동안인지가 바뀌었다고 지켜보는 스레드에 알리는 메시지.
const CHANGED: u32 = WM_APP;

/// 살아 있는 동안 지켜본다.
pub struct Watch {
    thread: u32,
    listening: Arc<AtomicBool>,
    touched: Arc<AtomicBool>,
    joined: Option<thread::JoinHandle<()>>,
}

impl Watch {
    /// `tell`이 끝날 때까지 모든 앱의 입력이 기다리므로 다른 스레드에 넘기기만 한다.
    pub fn start(keys: Keys, way: Way, tell: impl FnMut(Seen) + Send + 'static) -> Result<Self> {
        let (told, ready) = mpsc::channel();
        let listening = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&listening);
        let touched = Arc::new(AtomicBool::new(false));
        let touch_flag = Arc::clone(&touched);
        let joined = thread::spawn(move || {
            let tell = Box::new(tell);
            let shortcut = Shortcut::new(way);
            EYE.set(Some(Eye { keys, shortcut, listening: Arc::clone(&flag), touched: touch_flag, tell }));
            // SAFETY: hook은 이 스레드의 메시지 반복문이 도는 동안에만 불리고 끝나기 전에 뗀다.
            unsafe {
                let keyboard = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module().into()), 0) {
                    Ok(hook) => hook,
                    Err(e) => return drop(told.send(Err(e))),
                };
                drop(told.send(Ok(GetCurrentThreadId())));
                let mut touch = None;
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    if message.message == CHANGED {
                        match (flag.load(Ordering::Relaxed), &touch) {
                            (true, None) => touch = Some(Touch::watch()),
                            (false, Some(_)) => touch = None,
                            _ => {}
                        }
                    }
                }
                drop(touch);
                drop(UnhookWindowsHookEx(keyboard));
            }
            EYE.set(None);
        });
        let thread = ready.recv().unwrap_or_else(|_| Err(windows::core::Error::from_thread()))?;
        Ok(Self { thread, listening, touched, joined: Some(joined) })
    }

    /// 이번에 말하기 시작한 뒤로 사용자가 손댔는지 여부. hook이 [`Seen::Touched`]를 알리기 전에 켠다.
    pub fn touched(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.touched)
    }

    /// 듣기 시작했거나 끝냈다. 듣는 동안에만 사용자가 손댄 것과 Esc를 본다.
    pub fn listen(&self, on: bool) {
        self.listening.store(on, Ordering::Relaxed);
        // SAFETY: 메시지를 하나 보내기만 한다.
        drop(unsafe { PostThreadMessageW(self.thread, CHANGED, WPARAM(0), LPARAM(0)) });
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: 메시지를 하나 보내기만 한다.
        let posted = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(joined)) = (posted, self.joined.take()) {
            drop(joined.join());
        }
    }
}

fn module() -> HMODULE {
    // SAFETY: 이 프로그램의 번호를 묻기만 한다.
    unsafe { GetModuleHandleW(None) }.unwrap_or_default()
}

/// 말하는 동안 거는 마우스와 창의 hook. 버리면 뗀다.
struct Touch {
    mouse: Option<HHOOK>,
    window: HWINEVENTHOOK,
}

impl Touch {
    /// # Safety
    /// 메시지 반복문이 도는 스레드에서 부르고 버려야 한다.
    unsafe fn watch() -> Self {
        let (first, last) = (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND);
        // SAFETY: 부르는 쪽이 보장한다.
        unsafe {
            Self {
                mouse: SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), Some(module().into()), 0).ok(),
                window: SetWinEventHook(first, last, None, Some(on_window), 0, 0, WINEVENT_OUTOFCONTEXT),
            }
        }
    }
}

impl Drop for Touch {
    fn drop(&mut self) {
        // SAFETY: `watch`가 건 것을 한 번 뗀다.
        unsafe {
            if let Some(mouse) = self.mouse {
                drop(UnhookWindowsHookEx(mouse));
            }
            _ = UnhookWinEvent(self.window);
        }
    }
}

/// 글쇠의 번호는 여기까지만 온다.
fn classify(code: u16, shortcut: u16) -> Key {
    match code {
        _ if code == shortcut => Key::Shortcut,
        _ if code == VK_ESCAPE.0 => Key::Escape,
        _ if code == VK_V.0 => Key::Again,
        _ => Key::Other,
    }
}

impl Eye {
    fn key(&mut self, code: u16, down: bool, at: u64, own: bool) -> Answer {
        self.key_with(code, down, at, own, is_down(VK_CONTROL))
    }

    /// `ctrl`은 Ctrl이 눌려 있는지 여부다.
    fn key_with(&mut self, code: u16, down: bool, at: u64, own: bool, ctrl: bool) -> Answer {
        let ready = self.shortcut.is_held() || self.keys != Keys::CtrlWin || ctrl;
        let key = if ready { classify(code, self.keys.code()) } else { classify(code, 0) };
        let listening = self.listening.load(Ordering::Relaxed);
        if !listening && !self.shortcut.is_held() && key != Key::Shortcut && down {
            return Answer::default();
        }
        let answer = self.shortcut.stroke(Stroke { key, down, at, own }, listening);
        if let Some(act) = answer.act {
            // 누르고 있는 동안 듣는 방법에서는 앞의 말을 적는 동안에도 시작이 온다. 그때 손댄 것을 잊으면 안 된다.
            if act == Act::Start && !listening {
                self.touched.store(false, Ordering::SeqCst);
            }
            (self.tell)(Seen::Act(act));
        } else if listening && down && !own && !answer.swallow && key != Key::Shortcut && !is_still(code) {
            self.touch();
        }
        answer
    }

    fn touch(&mut self) {
        self.touched.store(true, Ordering::SeqCst);
        (self.tell)(Seen::Touched);
    }
}

/// 이것만 눌러서는 글도 커서도 바뀌지 않는 키인지 여부. 뒤에 다른 키를 누르면 그 키로 안다. Alt는 메뉴로 옮겨 가므로 넣지 않는다.
fn is_still(code: u16) -> bool {
    [VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_SHIFT, VK_LSHIFT, VK_RSHIFT].iter().any(|key| key.0 == code)
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: 키의 상태를 묻기만 한다.
    unsafe { GetAsyncKeyState(key.0.into()) < 0 }
}

fn with_eye<T: Default>(work: impl FnOnce(&mut Eye) -> T) -> T {
    // 글쇠를 넣는 동안 다시 불리면 앞의 것이 끝나지 않았으므로 그대로 넘긴다.
    EYE.with(|eye| eye.try_borrow_mut().ok().and_then(|mut eye| eye.as_mut().map(work))).unwrap_or_default()
}

unsafe extern "system" fn on_key(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: 시스템이 이 형식의 값을 준다.
        let key = unsafe { *(data.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let own = key.dwExtraInfo == OWN;
        let (shortcut, answer) =
            with_eye(|eye| (eye.keys.code(), eye.key(key.vkCode as u16, down, key.time.into(), own)));
        // 넣지 못해도 할 수 있는 일이 없다. 앱의 메뉴가 열리는 것에 그친다.
        if answer.cover {
            _ = input::cover();
        }
        if answer.replay {
            _ = input::replay(shortcut);
        }
        if answer.swallow {
            return LRESULT(1);
        }
    }
    // SAFETY: 받은 것을 그대로 넘긴다.
    unsafe { CallNextHookEx(None, code, message, data) }
}

/// 이 앱의 창을 누른 것인지 여부. 작은 창의 버튼을 눌러도 쓰던 칸의 커서는 그대로다.
fn is_ours(at: POINT) -> bool {
    let mut process = 0;
    // SAFETY: 그 자리의 창과 그 창의 프로세스를 묻기만 한다.
    unsafe {
        GetWindowThreadProcessId(WindowFromPoint(at), Some(&mut process));
        process == GetCurrentProcessId()
    }
}

unsafe extern "system" fn on_mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    let pressed = matches!(message.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN);
    // SAFETY: 시스템이 이 형식의 값을 준다.
    let mouse = || unsafe { *(data.0 as *const MSLLHOOKSTRUCT) };
    if code == HC_ACTION as i32 && pressed && mouse().dwExtraInfo != OWN && !is_ours(mouse().pt) {
        with_eye(Eye::touch);
    }
    // SAFETY: 받은 것을 그대로 넘긴다.
    unsafe { CallNextHookEx(None, code, message, data) }
}

unsafe extern "system" fn on_window(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    with_eye(Eye::touch);
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    const ALT: u16 = 0xa5;

    fn eye(listening: bool) -> (Eye, Arc<Mutex<Vec<Seen>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let to = Arc::clone(&seen);
        let tell = Box::new(move |one| to.lock().unwrap().push(one));
        let listening = Arc::new(AtomicBool::new(listening));
        let touched = Arc::default();
        (Eye { keys: Keys::RightAlt, shortcut: Shortcut::new(Way::Press), listening, touched, tell }, seen)
    }

    /// 단축키가 아닌 글쇠.
    fn others() -> impl Iterator<Item = u16> {
        (1..=254).filter(|&code| code != ALT && code != VK_ESCAPE.0 && !is_still(code))
    }

    #[test]
    fn nothing_is_told_about_other_keys_while_resting() {
        let (mut eye, seen) = eye(false);
        for code in others().chain([VK_ESCAPE.0]) {
            for down in [true, false] {
                assert_eq!(eye.key(code, down, 0, false), Answer::default());
            }
        }
        assert_eq!(*seen.lock().unwrap(), []);
    }

    #[test]
    fn every_other_key_looks_the_same_while_listening() {
        let mut same = others().map(|code| {
            let (mut eye, seen) = eye(true);
            let answers = [eye.key(code, true, 0, false), eye.key(code, false, 0, false)];
            assert_eq!(answers, [Answer::default(); 2]);
            let told = seen.lock().unwrap().clone();
            // 단축키의 상태에도 무엇을 눌렀는지 남지 않는다.
            (told, format!("{:?}", eye.shortcut))
        });
        let first = same.next().unwrap();
        assert_eq!(first.0, [Seen::Touched]);
        assert!(same.all(|other| other == first));
    }

    /// 끝내려고 Ctrl을 누른 것을 손댄 것으로 보면 마지막 글을 적지 못한다.
    #[test]
    fn ctrl_and_win_start_and_finish_without_a_touch() {
        let (mut eye, seen) = eye(false);
        eye.keys = Keys::CtrlWin;
        let press = |eye: &mut Eye, at| {
            eye.key_with(VK_LCONTROL.0, true, at, false, false);
            eye.key_with(VK_LWIN.0, true, at + 50, false, true);
            let answer = eye.key_with(VK_LWIN.0, false, at + 100, false, true);
            assert!(answer.cover, "the start menu would open");
            eye.key_with(VK_LCONTROL.0, false, at + 150, false, false);
        };
        press(&mut eye, 0);
        eye.listening.store(true, Ordering::Relaxed);
        press(&mut eye, 1000);
        assert_eq!(*seen.lock().unwrap(), [Seen::Act(Act::Start), Seen::Act(Act::Finish)]);
        assert!(!eye.touched.load(Ordering::SeqCst));
        // Win만 누르면 시작 메뉴를 여는 것이다.
        eye.key_with(VK_LWIN.0, true, 2000, false, false);
        assert!(eye.touched.load(Ordering::SeqCst));
    }

    /// 알림이 차례를 기다리는 동안에도 적기를 멈출 수 있어야 한다.
    #[test]
    fn a_touch_is_known_before_it_is_told() {
        let (mut eye, _) = eye(true);
        let touched = Arc::clone(&eye.touched);
        let told = Arc::clone(&touched);
        eye.tell = Box::new(move |_| assert!(told.load(Ordering::SeqCst)));
        eye.key(0x41, true, 0, false);
        assert!(touched.load(Ordering::SeqCst));
        // 새로 말하기 시작하면 잊는다.
        eye.listening.store(false, Ordering::Relaxed);
        eye.tell = Box::new(|_| {});
        eye.key(ALT, true, 100, false);
        eye.key(ALT, false, 200, false);
        assert!(!touched.load(Ordering::SeqCst));
    }

    #[test]
    fn text_typed_by_this_app_is_not_a_touch() {
        let (mut eye, seen) = eye(true);
        eye.key(0xe7, true, 0, true);
        assert_eq!(*seen.lock().unwrap(), []);
    }
}
