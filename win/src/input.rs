//! 글쇠를 누른 것처럼 글을 넣는다. 지금 입력을 받는 창에 들어간다.

use std::{
    mem, thread,
    time::{Duration, Instant},
};

use windows::Win32::UI::{
    Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN,
        VK_SHIFT,
    },
    WindowsAndMessaging::{GetClassNameW, GetForegroundWindow},
};

/// 이 앱이 넣은 글쇠라는 표시. [`watch`](crate::watch)가 사용자가 누른 것과 가린다.
pub const OWN: usize = 0x5642_544d;

/// 아무 앱도 쓰지 않는 virtual-key code. Alt만 눌렀다 뗀 것으로 보이지 않게 한다.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xe8);

/// 줄바꿈을 넣는 방법. Enter는 메신저에서 글을 보내므로 쓰지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Break {
    ShiftEnter,
    /// 터미널에서는 Shift+Enter도 적던 명령을 실행한다.
    Space,
}

impl Break {
    /// 지금 입력을 받는 창에 맞는 방법.
    pub fn of_front() -> Self {
        let mut name = [0; 64];
        // SAFETY: 받을 자리와 그 길이를 넘긴다.
        let length = unsafe { GetClassNameW(GetForegroundWindow(), &mut name) };
        let name = String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)]);
        Self::of_class(&name)
    }

    /// `name`은 창의 클래스다. 다른 앱 안에 있는 터미널은 가려내지 못한다.
    fn of_class(name: &str) -> Self {
        const TERMINALS: [&str; 6] = [
            "ConsoleWindowClass",
            "CASCADIA_HOSTING_WINDOW_CLASS",
            "mintty",
            "PuTTY",
            "VirtualConsoleClass",
            "Alacritty",
        ];
        if TERMINALS.contains(&name) { Self::Space } else { Self::ShiftEnter }
    }
}

/// 시스템이 글쇠를 받지 않았다. 관리자 권한으로 실행한 앱이거나, 입력을 받는 화면이 바뀌었다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

fn key(key: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT { wVk: key, wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: OWN };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

fn press(code: VIRTUAL_KEY) -> [INPUT; 2] {
    [key(code, 0, KEYBD_EVENT_FLAGS(0)), key(code, 0, KEYEVENTF_KEYUP)]
}

fn send(keys: &[INPUT]) -> Result<(), Refused> {
    // SAFETY: 배열과 원소의 크기를 넘긴다. 시스템은 부르는 동안에만 읽는다.
    let sent = unsafe { SendInput(keys, mem::size_of::<INPUT>() as i32) };
    if sent as usize == keys.len() { Ok(()) } else { Err(Refused) }
}

/// 이 키를 뗄 때까지 기다린다. `most`가 지나도 떼지 않으면 그만 기다린다.
pub fn let_go(code: u16, most: Duration) {
    let end = Instant::now() + most;
    // SAFETY: 키의 상태를 묻기만 한다.
    while unsafe { GetAsyncKeyState(code.into()) } < 0 && Instant::now() < end {
        thread::sleep(Duration::from_millis(10));
    }
}

/// Ctrl, Alt, Shift, Win을 모두 뗄 때까지 기다린다. 눌린 채 글을 넣으면 앱이 그 키와 함께 누른 글쇠로 받는다. Shift와 Delete는 많은 앱에서
/// 잘라내기라 사용자의 클립보드가 바뀐다. `most`가 지나도 떼지 않으면
/// `false`다.
pub fn hands_off(most: Duration) -> bool {
    let end = Instant::now() + most;
    // SAFETY: 키의 상태를 묻기만 한다.
    let held = || {
        [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
            .iter()
            .any(|key| unsafe { GetAsyncKeyState(key.0.into()) } < 0)
    };
    while held() {
        if Instant::now() >= end {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// 글을 넣는다. [`hands_off`]를 먼저 부른다. 한 번에 넘기므로 사용자가 누른 글쇠가 사이에 끼지 않는다.
pub fn write(text: &str, line_break: Break) -> Result<(), Refused> {
    let mut keys = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        match (unit, line_break) {
            (0x0a, Break::ShiftEnter) => {
                keys.push(key(VK_SHIFT, 0, KEYBD_EVENT_FLAGS(0)));
                keys.extend(press(VK_RETURN));
                keys.push(key(VK_SHIFT, 0, KEYEVENTF_KEYUP));
            }
            _ => {
                let unit = if unit == 0x0a { 0x20 } else { unit };
                keys.push(key(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE));
                keys.push(key(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }
    }
    if keys.is_empty() { Ok(()) } else { send(&keys) }
}

/// 아무 일도 하지 않는 글쇠를 하나 누른다.
pub fn cover() -> Result<(), Refused> {
    send(&press(NOTHING))
}

/// 키를 눌렀다 뗀 것으로 넣는다.
pub fn tap(code: u16) -> Result<(), Refused> {
    send(&press(VIRTUAL_KEY(code)))
}

/// 넘기지 않고 두었던 키를 누른 것으로 넣는다.
pub fn replay(code: u16) -> Result<(), Refused> {
    send(&[key(VIRTUAL_KEY(code), 0, KEYBD_EVENT_FLAGS(0))])
}

/// 고른 글을 지운다.
pub(crate) fn erase() -> Result<(), Refused> {
    send(&press(VK_DELETE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_not_broken_in_terminals() {
        assert_eq!(Break::of_class("CASCADIA_HOSTING_WINDOW_CLASS"), Break::Space);
        assert_eq!(Break::of_class("ConsoleWindowClass"), Break::Space);
        assert_eq!(Break::of_class("Notepad"), Break::ShiftEnter);
        assert_eq!(Break::of_class(""), Break::ShiftEnter);
    }
}
