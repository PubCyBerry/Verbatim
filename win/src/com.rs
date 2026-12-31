//! 이 스레드에서 COM을 연다.

use std::marker::PhantomData;

use windows::{
    Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
    core::Result,
};

/// COM을 연 것. COM 객체를 모두 놓은 뒤에 버려야 하므로 구조체의 마지막 칸에 둔다. 연 스레드에서 닫아야 해서 다른 스레드로 보낼 수
/// 없다.
pub(crate) struct Com(PhantomData<*const ()>);

impl Com {
    pub fn open() -> Result<Self> {
        // SAFETY: 성공한 만큼 `drop`이 같은 스레드에서 닫는다.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `open`이 연 것을 한 번 닫는다.
        unsafe { CoUninitialize() };
    }
}
