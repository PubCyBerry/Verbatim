//! 작업 표시줄의 아이콘과 메뉴. 만든 스레드에서 메시지를 받는다.

use std::{
    cell::RefCell,
    mem, ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicIsize, Ordering},
    },
};

use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{
            BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW,
            ReleaseDC, SetDIBits,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NOSOUND, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
                DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetIconInfo, GetMessageW, HICON, HMENU,
                ICONINFO, IDI_APPLICATION, KillTimer, LoadIconW, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR,
                MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
                SetForegroundWindow, SetTimer, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
                WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
                WS_OVERLAPPED,
            },
        },
    },
    core::{HSTRING, Result, w},
};

/// 아이콘을 눌렀을 때 시스템이 보내는 메시지.
const CLICKED: u32 = WM_APP + 1;
/// 알릴 글이 있다.
const TOLD: u32 = WM_APP + 2;
/// 듣고 있는지가 바뀌었다.
const HEARS: u32 = WM_APP + 3;

/// 아이콘을 다시 두어 보는 시계의 번호.
const RETRY: usize = 1;

/// 듣고 있는지 여부.
static LISTENING: AtomicBool = AtomicBool::new(false);

/// 듣는 동안 아이콘의 색을 바꾼다. 어느 스레드에서나 부를 수 있다.
pub fn listen(on: bool) {
    if LISTENING.swap(on, Ordering::Relaxed) != on {
        post(HEARS);
    }
}

/// 듣는 동안의 색(빨강, 초록, 파랑). 앱의 `danger`와 같다.
const RED: [u8; 3] = [0xc9, 0x34, 0x34];

/// 아이콘을 둔 창. 없으면 0이다.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// 다음에 알릴 글.
static NEWS: Mutex<String> = Mutex::new(String::new());

/// 아이콘 옆에 잠깐 알린다. 어느 스레드에서나 부를 수 있다. 아이콘이 없으면 아무 일도 하지 않는다.
pub fn tell(text: &str) {
    text.clone_into(&mut NEWS.lock().unwrap());
    post(TOLD);
}

/// 아이콘을 둔 스레드에 알린다.
fn post(message: u32) {
    let window = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if !window.is_invalid() {
        // SAFETY: 메시지를 하나 보내기만 한다.
        _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) };
    }
}

/// 메뉴에 놓는 것.
pub enum Item<T> {
    /// 묶음 사이의 선.
    Gap,
    Row(Row<T>),
    /// 누르면 옆에 펼쳐지는 줄.
    Group(String, Vec<Row<T>>),
}

/// 메뉴의 한 줄.
pub struct Row<T> {
    pub text: String,
    pub enabled: bool,
    /// 켜져 있음을 나타내는 표시를 붙일지 여부.
    pub checked: bool,
    pub choice: T,
}

impl<T> Row<T> {
    /// 누를 수 있는 줄.
    pub fn new(text: &str, choice: T) -> Self {
        Self { text: text.into(), enabled: true, checked: false, choice }
    }
}

type Open = Box<dyn FnMut(HWND)>;

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static AGAIN: RefCell<u32> = const { RefCell::new(0) };
}

/// 아이콘을 두고, 끝내라고 할 때까지 메뉴를 받는다. `items`는 메뉴를 열 때마다 줄을 만들고, `chose`가 `false`를 돌려주면 끝낸다.
pub fn serve<T: 'static>(
    name: &str,
    mut items: impl FnMut() -> Vec<Item<T>> + 'static,
    mut chose: impl FnMut(T) -> bool + 'static,
) -> Result<()> {
    // SAFETY: 창과 메뉴는 이 스레드에서 만들고, 다루고, 없앤다.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: w!("verbatim-tray"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // 작업 표시줄이 다시 시작하면 아이콘이 없어지므로 다시 둔다.
        AGAIN.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("verbatim-tray"),
            w!("Verbatim"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        let mut icon = icon(window, instance, name);
        WINDOW.store(window.0 as isize, Ordering::Relaxed);
        // 로그인한 직후에는 작업 표시줄이 아직 없을 수 있다. 아이콘이 없어도 단축키는 쓸 수 있으므로 앱을 끝내지 않는다.
        if !put(window, instance) {
            SetTimer(Some(window), RETRY, 1000, None);
        }
        OPEN.set(Some(Box::new(move |window| {
            if let Some(choice) = ask(window, items())
                && !chose(choice)
            {
                PostQuitMessage(0);
            }
        })));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
        OPEN.set(None);
        WINDOW.store(0, Ordering::Relaxed);
        icon.uFlags = Default::default();
        _ = Shell_NotifyIconW(NIM_DELETE, &icon);
        DestroyWindow(window)
    }
}

/// 아이콘을 두고, 두기 전에 바뀐 색과 알릴 글을 보인다. 두지 못하면 `false`다.
fn put(window: HWND, instance: HINSTANCE) -> bool {
    let icon = icon(window, instance, "Verbatim");
    // SAFETY: 크기를 적은 자리를 넘긴다. 이미 두었으면 더하지 못하고 고칠 수 있다.
    let done = unsafe { Shell_NotifyIconW(NIM_ADD, &icon).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &icon).as_bool() };
    if done {
        post(HEARS);
        post(TOLD);
    }
    done
}

fn icon(window: HWND, instance: HINSTANCE, name: &str) -> NOTIFYICONDATAW {
    let mut icon = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: CLICKED,
        hIcon: picture(instance),
        ..Default::default()
    };
    fill(&mut icon.szTip, name);
    icon
}

/// 아이콘의 바탕색만 [`RED`]로 바꾼 것. 흰 그림은 그대로 둔다.
fn recolor(icon: HICON) -> Option<HICON> {
    // SAFETY: 받은 그림과 DC는 여기에서 놓는다. 픽셀은 그림의 크기만큼 잡은 자리에 읽고 쓴다.
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let mut size = BITMAP::default();
        let read = GetObjectW(info.hbmColor.into(), size_of::<BITMAP>() as i32, Some((&raw mut size).cast()));
        let screen = GetDC(None);
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.bmWidth,
            biHeight: -size.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut form = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut pixels = vec![[0_u8; 4]; (size.bmWidth * size.bmHeight) as usize];
        let (lines, to) = (size.bmHeight as u32, pixels.as_mut_ptr().cast());
        let copied = GetDIBits(screen, info.hbmColor, 0, lines, Some(to), &mut form, DIB_RGB_COLORS);
        pixels.iter_mut().for_each(paint_red);
        let put = SetDIBits(Some(screen), info.hbmColor, 0, lines, pixels.as_ptr().cast(), &form, DIB_RGB_COLORS);
        let made = (read != 0 && copied != 0 && put != 0).then(|| CreateIconIndirect(&info).ok()).flatten();
        ReleaseDC(None, screen);
        _ = DeleteObject(info.hbmColor.into());
        _ = DeleteObject(info.hbmMask.into());
        made
    }
}

/// 파랑, 초록, 빨강, 불투명도의 차례로 적힌 픽셀. 바탕은 빨강이 적은 파란색이라, 빨강의 양으로 흰색에 가까운 정도를 안다.
fn paint_red(pixel: &mut [u8; 4]) {
    const GROUND: f32 = 58.0;
    let white = ((f32::from(pixel[2]) - GROUND) / (255.0 - GROUND)).clamp(0.0, 1.0);
    let mix = |to: u8| (f32::from(to) + (255.0 - f32::from(to)) * white).round() as u8;
    *pixel = [mix(RED[2]), mix(RED[1]), mix(RED[0]), pixel[3]];
}

/// 끝에 0을 남기고 채운다. 넘치는 글은 자르되, 한 글자를 가르지 않는다.
fn fill(to: &mut [u16], text: &str) {
    let mut at = 0;
    for c in text.chars() {
        let end = at + c.len_utf16();
        if end >= to.len() {
            break;
        }
        c.encode_utf16(&mut to[at..end]);
        at = end;
    }
}

/// 실행 파일에 넣은 아이콘(번호 1). 없으면 시스템의 것을 쓴다.
fn picture(instance: HINSTANCE) -> HICON {
    // SAFETY: 이 프로그램과 시스템의 자료를 읽기만 한다. 번호 1은 이름 대신 쓰는 정해진 방법이다.
    unsafe {
        let own = LoadIconW(Some(instance), windows::core::PCWSTR(ptr::without_provenance(1)));
        own.or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default()
    }
}

/// 메뉴에 줄을 더한다. 줄의 번호는 `choices`에서의 차례에 1을 더한 것이다. 0은 고르지 않은 것이다.
///
/// # Safety
/// `menu`가 살아 있어야 한다. 글은 `AppendMenuW`가 옮겨 적는다.
unsafe fn append<T>(menu: HMENU, row: Row<T>, choices: &mut Vec<T>) {
    let flags = if row.enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
    let flags = if row.checked { flags | MF_CHECKED } else { flags };
    choices.push(row.choice);
    // SAFETY: 부르는 쪽이 보장한다.
    _ = unsafe { AppendMenuW(menu, flags, choices.len(), &HSTRING::from(&row.text)) };
}

/// 커서의 자리에 메뉴를 열고 고른 것을 돌려준다.
///
/// # Safety
/// `window`를 만든 스레드에서 부른다.
unsafe fn ask<T>(window: HWND, items: Vec<Item<T>>) -> Option<T> {
    let mut choices = Vec::new();
    // SAFETY: 부르는 쪽이 보장한다. 옆에 펼쳐지는 메뉴는 그것을 단 메뉴와 함께 없어진다.
    unsafe {
        let menu: HMENU = CreatePopupMenu().ok()?;
        for item in items {
            match item {
                Item::Gap => _ = AppendMenuW(menu, MF_SEPARATOR, 0, None),
                Item::Row(row) => append(menu, row, &mut choices),
                Item::Group(name, rows) => {
                    let Ok(side) = CreatePopupMenu() else { continue };
                    rows.into_iter().for_each(|row| append(side, row, &mut choices));
                    if AppendMenuW(menu, MF_POPUP, side.0 as usize, &HSTRING::from(name)).is_err() {
                        _ = DestroyMenu(side);
                    }
                }
            }
        }
        let mut at = POINT::default();
        _ = GetCursorPos(&mut at);
        // 앞에 있는 창이어야 메뉴의 밖을 눌렀을 때 닫힌다.
        _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, window, None).0;
        _ = DestroyMenu(menu);
        let at = usize::try_from(chosen).ok()?.checked_sub(1)?;
        (at < choices.len()).then(|| choices.swap_remove(at))
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    if message == CLICKED && matches!(long.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU) {
        // 메뉴가 열려 있는 동안 다시 불릴 수 있으므로 꺼내 놓고 부른다.
        if let Some(mut open) = OPEN.with(|open| mem::take(&mut *open.borrow_mut())) {
            open(window);
            OPEN.set(Some(open));
        }
        return LRESULT(0);
    }
    if message == HEARS {
        // SAFETY: 이 프로그램의 번호를 묻고, 크기를 적은 자리를 넘긴다.
        if let Ok(instance) = unsafe { GetModuleHandleW(None) } {
            let mut news = icon(window, instance.into(), "Verbatim");
            let red = LISTENING.load(Ordering::Relaxed).then(|| recolor(news.hIcon)).flatten();
            if let Some(red) = red {
                news.hIcon = red;
                fill(&mut news.szTip, "Verbatim: 듣는 중");
            }
            _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &news) };
            // 시스템이 그림을 옮겨 두었으므로 만든 것은 놓는다.
            if let Some(red) = red {
                _ = unsafe { DestroyIcon(red) };
            }
        }
        return LRESULT(0);
    }
    if message == TOLD {
        let text = mem::take(&mut *NEWS.lock().unwrap());
        if text.is_empty() {
            return LRESULT(0);
        }
        let mut news = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_USER | NIIF_NOSOUND,
            ..Default::default()
        };
        fill(&mut news.szInfoTitle, "Verbatim");
        fill(&mut news.szInfo, &text);
        // SAFETY: 크기를 적은 자리를 넘긴다.
        if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &news) }.as_bool() {
            // 아이콘이 아직 없다. 둔 뒤에 보인다. 그사이에 온 글이 있으면 그것이 새 글이다.
            let mut news = NEWS.lock().unwrap();
            if news.is_empty() {
                *news = text;
            }
        }
        return LRESULT(0);
    }
    if message == WM_TIMER && wide.0 == RETRY {
        // SAFETY: 이 프로그램의 번호를 묻고, 이 창의 시계를 멈춘다.
        if unsafe { GetModuleHandleW(None) }.is_ok_and(|instance| put(window, instance.into())) {
            _ = unsafe { KillTimer(Some(window), RETRY) };
        }
        return LRESULT(0);
    }
    if message != 0 && message == AGAIN.with(|again| *again.borrow()) {
        // SAFETY: 이 프로그램의 번호를 묻고 아이콘을 다시 둔다.
        if let Ok(instance) = unsafe { GetModuleHandleW(None) } {
            put(window, instance.into());
        }
    }
    // SAFETY: 받은 것을 그대로 넘긴다.
    unsafe { DefWindowProcW(window, message, wide, long) }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{IMAGE_ICON, LR_LOADFROMFILE, LoadImageW};

    use super::*;

    /// 실제 아이콘을 바꾼 그림. `VERBATIM_ICON`에 적은 파일로 32 x 32 BGRA를 적어 눈으로 볼 수 있다.
    #[test]
    fn the_icon_of_the_app_turns_red() {
        let path = windows::core::w!("../app/icons/icon.ico");
        // SAFETY: 파일에서 읽은 아이콘과 그 그림을 여기에서 놓는다. 픽셀은 32 x 32를 넘지 않게 읽는다.
        let pixels = unsafe {
            let own = LoadImageW(None, path, IMAGE_ICON, 32, 32, LR_LOADFROMFILE).unwrap();
            let red = recolor(HICON(own.0)).unwrap();
            let mut info = ICONINFO::default();
            GetIconInfo(red, &mut info).unwrap();
            let header = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 32,
                biHeight: -32,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            };
            let mut form = BITMAPINFO { bmiHeader: header, ..Default::default() };
            let mut pixels = vec![[0_u8; 4]; 32 * 32];
            let (screen, to) = (GetDC(None), pixels.as_mut_ptr().cast());
            assert_eq!(GetDIBits(screen, info.hbmColor, 0, 32, Some(to), &mut form, DIB_RGB_COLORS), 32);
            ReleaseDC(None, screen);
            _ = DeleteObject(info.hbmColor.into());
            _ = DeleteObject(info.hbmMask.into());
            _ = DestroyIcon(red);
            _ = DestroyIcon(HICON(own.0));
            pixels
        };
        if let Some(path) = std::env::var_os("VERBATIM_ICON") {
            std::fs::write(path, pixels.as_flattened()).unwrap();
        }
        let [blue, green, red, alpha] = pixels[32 * 4 + 16];
        assert!(red > 180 && green < 80 && blue < 80 && alpha == 255, "{:?}", pixels[32 * 4 + 16]);
        assert!(pixels.iter().any(|pixel| pixel[..3] == [255; 3]), "the microphone stays white");
        assert_eq!(pixels[0][3], 0, "the corner stays clear");
    }

    #[test]
    fn only_the_ground_turns_red() {
        let paint = |mut pixel: [u8; 4]| {
            paint_red(&mut pixel);
            pixel
        };
        assert_eq!(paint([0xd6, 0x4f, 0x3a, 255]), [0x34, 0x34, 0xc9, 255]);
        assert_eq!(paint([255; 4]), [255; 4]);
        assert_eq!(paint([0xd6, 0x4f, 0x3a, 90])[3], 90, "the edge stays soft");
    }

    #[test]
    fn long_news_are_cut_between_letters() {
        let mut to = [0xffff; 5];
        to.fill(0);
        fill(&mut to, "가나다😀라");
        assert_eq!(String::from_utf16(&to[..3]).unwrap(), "가나다");
        assert_eq!(to[3..], [0, 0]);
    }
}
