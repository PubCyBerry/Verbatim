//! 다른 앱의 위에 뜨고, 눌러도 입력을 빼앗지 않는 창. 그리는 일은 부르는 쪽이 한다.

use std::{cell::RefCell, collections::VecDeque, marker::PhantomData, time::Duration};

use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
            MonitorFromPoint, MonitorFromWindow,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, HWND_TOPMOST,
                IDC_ARROW, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE, MSG, MWMO_INPUTAVAILABLE,
                MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT, RegisterClassW,
                SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetLayeredWindowAttributes, SetWindowPos, ShowWindow,
                WINDOW_EX_STYLE, WM_APP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WNDCLASSW, WS_EX_LAYERED,
                WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
                WS_POPUP,
            },
        },
    },
    core::{PCWSTR, Result, w},
};

/// 마우스로 누른 것. 자리는 창의 왼쪽 위에서 잰 px이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mouse {
    Down((i32, i32)),
    Up((i32, i32)),
}

thread_local! {
    static CLICKS: RefCell<VecDeque<Mouse>> = const { RefCell::new(VecDeque::new()) };
}

/// 만든 스레드에서만 쓴다. 버리면 창이 없어진다.
pub struct Float {
    window: HWND,
    monitor: std::cell::Cell<HMONITOR>,
    _thread: PhantomData<*const ()>,
}

/// 기다리는 창을 깨운다. 어느 스레드에서나 부를 수 있다.
pub fn wake(handle: isize) {
    if handle != 0 {
        // SAFETY: 메시지를 하나 보내기만 한다. 창이 없어졌으면 오류를 돌려줄 뿐이다.
        _ = unsafe { PostMessageW(Some(HWND(handle as *mut _)), WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

/// 화면의 그 자리에 있는 모니터에서 1 dp의 px.
pub fn density_at(x: i32, y: i32) -> f32 {
    // SAFETY: 그 자리의 모니터를 묻기만 한다.
    density_of(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
}

fn density_of(monitor: HMONITOR) -> f32 {
    let (mut x, mut y) = (96, 96);
    // SAFETY: 받을 자리를 넘긴다. 실패하면 처음 값이 남는다.
    _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    x as f32 / 96.0
}

impl Float {
    /// 창을 만든다. [`Self::show`]를 부를 때까지 보이지 않는다.
    pub fn open() -> Result<Self> {
        Self::make(WINDOW_EX_STYLE(0), w!("Verbatim"))
    }

    /// 마우스를 뒤의 창에 그대로 넘기는 창을 만든다.
    pub fn through() -> Result<Self> {
        let float = Self::make(WS_EX_LAYERED | WS_EX_TRANSPARENT, w!("Verbatim ghost"))?;
        // SAFETY: 이 스레드의 창이다. 불투명도를 정해야 `WS_EX_LAYERED`인 창이 보인다.
        unsafe { SetLayeredWindowAttributes(float.window, COLORREF(0), 255, LWA_ALPHA)? };
        Ok(float)
    }

    fn make(more: WINDOW_EX_STYLE, title: PCWSTR) -> Result<Self> {
        // SAFETY: 창은 이 스레드에서 만들고 `drop`이 없앤다.
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: w!("verbatim-float"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let kind = WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | more;
            let name = w!("verbatim-float");
            let window = CreateWindowExW(kind, name, title, WS_POPUP, 0, 0, 1, 1, None, None, Some(instance), None)?;
            let float = Self { window, monitor: Default::default(), _thread: PhantomData };
            float.follow_front();
            Ok(float)
        }
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    pub fn handle(&self) -> isize {
        self.window.0 as isize
    }

    /// 쓰던 창이 있는 모니터로 정한다. 다음 [`Self::place`]부터 쓴다.
    pub fn follow_front(&self) {
        // SAFETY: 앞에 있는 창과 그 모니터를 묻기만 한다.
        self.monitor.set(unsafe { MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY) });
    }

    /// 정한 모니터에서 1 dp의 px.
    pub fn density(&self) -> f32 {
        density_of(self.monitor.get())
    }

    /// 크기를 정하고, 작업 표시줄을 뺀 화면의 아래 가운데에 `lift`만큼 띄워 놓는다.
    pub fn place(&self, (width, height): (u32, u32), lift: i32) {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: 크기를 적은 자리를 넘기고, 이 스레드의 창을 옮긴다.
        unsafe {
            _ = GetMonitorInfoW(self.monitor.get(), &mut info);
            let (x, y) = spot(info.rcWork, (width as i32, height as i32), lift);
            _ = SetWindowPos(self.window, Some(HWND_TOPMOST), x, y, width as i32, height as i32, SWP_NOACTIVATE);
        }
    }

    /// `x`가 있는 모니터의 폭만큼 넓고 `top`부터 `bottom`까지인 자리. 왼쪽, 위, 폭, 높이다.
    pub fn strip(&self, x: i32, top: i32, bottom: i32) -> [i32; 4] {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: 그 자리의 모니터를 묻고, 크기를 적은 자리를 넘긴다.
        unsafe {
            let monitor = MonitorFromPoint(POINT { x, y: top }, MONITOR_DEFAULTTONEAREST);
            _ = GetMonitorInfoW(monitor, &mut info);
        }
        let RECT { left, right, .. } = info.rcMonitor;
        [left, top, (right - left).max(1), (bottom - top).max(1)]
    }

    /// 정한 자리에 놓는다.
    pub fn put(&self, [x, y, width, height]: [i32; 4]) {
        // SAFETY: 이 스레드의 창을 옮긴다.
        _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE) };
    }

    pub fn show(&self) {
        // SAFETY: 이 스레드의 창이다.
        _ = unsafe { ShowWindow(self.window, SW_SHOWNOACTIVATE) };
    }

    pub fn hide(&self) {
        // SAFETY: 이 스레드의 창이다.
        _ = unsafe { ShowWindow(self.window, SW_HIDE) };
    }

    /// 깨우거나 누르거나 `most`가 지날 때까지 기다리고, 온 메시지를 처리한다. `None`이면 깨울 때까지 기다린다.
    pub fn wait(&self, most: Option<Duration>) {
        const FOREVER: u32 = u32::MAX;
        // 1 ms보다 적게 남은 것을 0으로 보면 그동안 쉬지 않고 돈다.
        let most = most.map_or(FOREVER, |most| most.as_micros().div_ceil(1000).min(60_000) as u32);
        // SAFETY: 이 스레드에 온 메시지를 기다리고 꺼낸다.
        unsafe {
            MsgWaitForMultipleObjectsEx(None, most, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }

    /// 아직 보지 않은, 마우스로 누른 것.
    pub fn mouse(&self) -> Option<Mouse> {
        CLICKS.with(|clicks| clicks.borrow_mut().pop_front())
    }
}

impl Drop for Float {
    fn drop(&mut self) {
        // SAFETY: 이 스레드에서 만든 창을 한 번 없앤다.
        _ = unsafe { DestroyWindow(self.window) };
    }
}

/// 화면 `work`의 아래 가운데에 놓는 자리. 화면보다 크면 왼쪽 위를 맞춘다.
fn spot(work: RECT, (width, height): (i32, i32), lift: i32) -> (i32, i32) {
    let x = work.left + (work.right - work.left - width) / 2;
    (x.max(work.left), (work.bottom - height - lift).max(work.top))
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    let at = || (i32::from(long.0 as i16), i32::from((long.0 >> 16) as i16));
    let click = |mouse| CLICKS.with(|clicks| clicks.borrow_mut().push_back(mouse));
    match message {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            // SAFETY: 이 스레드의 창이다. 창의 밖에서 놓은 것도 받는다.
            unsafe { SetCapture(window) };
            click(Mouse::Down(at()));
        }
        WM_LBUTTONUP => {
            // SAFETY: 위에서 잡은 것을 놓는다.
            _ = unsafe { ReleaseCapture() };
            click(Mouse::Up(at()));
        }
        // SAFETY: 받은 것을 그대로 넘긴다.
        _ => return unsafe { DefWindowProcW(window, message, wide, long) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_floats_above_the_taskbar_in_the_middle() {
        let work = RECT { left: 1920, top: 0, right: 3840, bottom: 1032 };
        assert_eq!(spot(work, (260, 108), 20), (2750, 904));
        assert_eq!(spot(work, (4000, 2000), 20), (1920, 0));
    }
}
