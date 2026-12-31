//! 사용자가 "복사"를 눌렀을 때만 클립보드에 글을 넣는다. 읽지 않는다.

use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
    },
    core::Result,
};

/// `text`를 클립보드에 넣는다.
pub fn copy(text: &str) -> Result<()> {
    let units: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    // SAFETY: 받은 메모리의 크기만큼만 쓴다. 넣은 뒤에는 시스템이 주인이고, 넣지 못했을 때만 여기에서 놓는다.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&units[..]))?;
        let to = GlobalLock(memory).cast::<u16>();
        if to.is_null() {
            _ = GlobalFree(Some(memory));
            return Err(windows::core::Error::from_thread());
        }
        to.copy_from_nonoverlapping(units.as_ptr(), units.len());
        _ = GlobalUnlock(memory);
        let put = OpenClipboard(None).and_then(|()| {
            let put = EmptyClipboard().and_then(|()| SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))));
            _ = CloseClipboard();
            put
        });
        put.map(drop).inspect_err(|_| _ = GlobalFree(Some(memory)))
    }
}
