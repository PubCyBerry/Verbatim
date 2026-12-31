//! 말하기 시작한 칸. 글쇠는 그때그때 입력을 받는 창에 들어가므로, 적기 직전마다 아직 그 칸인지 본다.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo};

/// 앞에 있는 창과, 그 안에서 입력을 받는 창.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Front {
    window: isize,
    focus: isize,
}

impl Front {
    fn now() -> Option<Self> {
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: 크기를 적은 자리를 넘긴다. 0은 앞에 있는 창의 스레드다.
        unsafe {
            GetGUIThreadInfo(0, &mut info).ok()?;
            Some(Self { window: GetForegroundWindow().0 as isize, focus: info.hwndFocus.0 as isize })
        }
    }
}

/// 글을 적을 곳.
#[derive(Clone, Debug)]
pub struct Aim {
    front: Option<Front>,
    /// 사용자가 손댔는지 여부. hook이 바로 켜므로, 알림이 차례를 기다리는 동안에도 안다.
    touched: Arc<AtomicBool>,
}

impl Aim {
    /// 지금 입력을 받는 곳. `touched`는 [`Watch::touched`](crate::watch::Watch::touched)다.
    pub fn take(touched: Arc<AtomicBool>) -> Self {
        Self { front: Front::now(), touched }
    }

    /// 아직 그 칸이고 사용자가 손대지 않았는지 여부.
    pub fn holds(&self) -> bool {
        !self.touched.load(Ordering::SeqCst) && self.front.is_some() && self.front == Front::now()
    }
}
