//! 글을 적는 칸. Windows의 입력란(`EDIT`) 하나를 화면이 정한 자리에 놓는다.
//!
//! 한글의 조합, 커서, 고르기, 복사와 붙여넣기, 되돌리기, 화면 낭독기는 Windows가 한다. 칸의 바탕과 안내 글은 화면이 그린다.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Once,
};

use verbatim_core::{
    font::FILE,
    paint::{Color, Metrics},
};
use verbatim_screen::{Field, Keys};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            ANTIALIASED_QUALITY, AddFontMemResourceEx, CLIP_DEFAULT_PRECIS, CreateFontW, CreateRectRgn, DC_BRUSH,
            DEFAULT_CHARSET, DeleteObject, GetDC, GetStockObject, GetTextMetricsW, GetWindowRgnBox, HDC, HFONT,
            InvalidateRect, OUT_DEFAULT_PRECIS, RGN_ERROR, ReleaseDC, SelectObject, SetBkColor, SetDCBrushColor,
            SetTextColor, SetWindowRgn, TEXTMETRICW,
        },
        UI::{
            Controls::{EM_SETMARGINS, EM_SETSEL},
            Input::Ime::{GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext},
            Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN, VK_TAB},
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Result, w},
};

/// 입력란이 창에 보내는 것. 완료(Enter)를 눌렀다.
pub(crate) const SUBMIT: u32 = WM_APP + 1;
/// 커서의 폭(px). 글이 없으면 이만큼만 보여, 그 옆에 화면이 그린 안내 글이 보인다.
const CARET: i32 = 2;

struct Input {
    edit: HWND,
    font: HFONT,
    /// 입력란의 위에서 글자의 밑선까지.
    ascent: i32,
    field: RefCell<Field>,
    metrics: Metrics,
    /// 마지막으로 그린 바탕.
    surface: Cell<Color>,
}

impl Drop for Input {
    fn drop(&mut self) {
        // SAFETY: 이 스레드에서 만든 것을 한 번씩 없앤다. 글꼴은 입력란이 없어진 뒤에 놓는다.
        unsafe {
            let _ = DestroyWindow(self.edit);
            let _ = DeleteObject(self.font.into());
        }
    }
}

thread_local! {
    static INPUT: RefCell<Option<Rc<Input>>> = const { RefCell::new(None) };
}

/// 지금 쓰는 입력란. 입력란을 만지면 Windows가 곧바로 창을 거쳐 여기를 다시 부르므로, `INPUT`을 빌린 채로 두지 않고 꺼내서 쓴다.
fn current() -> Option<Rc<Input>> {
    INPUT.with_borrow(Clone::clone)
}

/// 화면이 시킨 대로 입력란을 놓거나 옮기거나 없앤다. 입력란을 만지면 Windows가 곧바로 `parent`를 부르므로 창의 상태를 빌린 채로 부르지
/// 않는다.
pub(crate) fn apply(parent: HWND, family: &str, field: Option<(Field, Metrics)>) -> Result<()> {
    let last = INPUT.take();
    let Some((field, metrics)) = field else {
        if last.is_some() {
            focus(parent);
        }
        return Ok(());
    };
    let same = |last: &Rc<Input>| {
        let known = last.field.borrow();
        (&known.name, known.keys, last.metrics) == (&field.name, field.keys, metrics)
    };
    let (input, pressed) = match last.filter(same) {
        Some(last) => {
            let same_text = last.text() == field.text;
            if !same_text {
                last.write(&field.text);
            }
            // 같은 것을 다시 받았으면 그 칸을 다시 누른 것이다.
            let pressed = same_text && last.field.borrow().rect == field.rect;
            last.field.replace(field);
            (last, pressed)
        }
        None => (Rc::new(Input::open(parent, family, field, metrics)?), true),
    };
    input.place((0.0, 0.0));
    let edit = input.edit;
    INPUT.set(Some(input));
    if pressed {
        focus(edit);
    }
    Ok(())
}

/// 창이 없어졌다.
pub(crate) fn close() {
    INPUT.take();
}

/// 칸이 움직이는 동안 입력란도 `by`만큼 옮겨 둔다.
pub(crate) fn carry(by: (f32, f32)) {
    if let Some(input) = current() {
        input.place(by);
    }
}

/// 지금 칸에 있는 글. 화면이 글을 넣는 동안에는 `None`이다.
pub(crate) fn text() -> Option<String> {
    current().map(|input| input.text())
}

/// 창이 다시 앞으로 왔을 때 글을 이어서 적게 한다.
pub(crate) fn refocus() {
    if let Some(input) = current() {
        focus(input.edit);
    }
}

/// 입력란의 글과 바탕의 색을 정한다. `WM_CTLCOLOREDIT`의 답이다.
pub(crate) fn paint(paper: HDC, ink: Color, surface: Color) -> LRESULT {
    // SAFETY: Windows가 이 메시지와 함께 준 종이에 색만 정한다.
    unsafe {
        SetTextColor(paper, color(ink));
        SetBkColor(paper, color(surface));
        SetDCBrushColor(paper, color(surface));
        LRESULT(GetStockObject(DC_BRUSH).0 as isize)
    }
}

/// 화면의 색이 바뀌는 중이면 입력란도 다시 그린다.
pub(crate) fn recolor(surface: Color) {
    if let Some(input) = current().filter(|input| input.surface.replace(surface) != surface) {
        // SAFETY: 이 스레드의 창이다.
        let _ = unsafe { InvalidateRect(Some(input.edit), None, true) };
    }
}

/// 입력란은 DirectWrite가 아니라 GDI로 글을 그리므로, 앱에 담은 글꼴을 GDI에도 알린다. 이 앱에서만 보인다.
fn share_font() {
    static SHARED: Once = Once::new();
    // SAFETY: 글꼴 파일은 프로세스가 끝날 때까지 그 자리에 있다. 실패하면 GDI가 시스템의 글꼴로 그린다.
    SHARED.call_once(|| unsafe {
        let mut count = 0;
        AddFontMemResourceEx(FILE.as_ptr().cast(), FILE.len() as u32, None, &raw mut count);
    });
}

impl Input {
    fn open(parent: HWND, family: &str, field: Field, metrics: Metrics) -> Result<Self> {
        share_font();
        let lines = if field.keys == Keys::Enter { ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN } else { 0 };
        let style = WS_CHILD | WINDOW_STYLE(if lines == 0 { ES_AUTOHSCROLL } else { lines } as u32);
        // SAFETY: 창과 글꼴은 이 스레드가 만들고 `drop`이 없앤다. 넘긴 글은 부르는 동안 살아 있다.
        unsafe {
            let edit = CreateWindowExW(
                Default::default(),
                w!("EDIT"),
                None,
                style,
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                None,
                None,
            )?;
            let weight = i32::from(field.face.weight());
            let (height, family) = (-metrics.em.round() as i32, HSTRING::from(family));
            let (any, clip, smooth) = (OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY);
            let font = CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, any, clip, smooth, 0, &family);
            SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
            SendMessageW(edit, EM_SETMARGINS, Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)), Some(LPARAM(0)));
            let _ = SetWindowSubclass(edit, Some(on_key), 0, 0);
            let mut sizes = TEXTMETRICW::default();
            let paper = GetDC(Some(edit));
            let before = SelectObject(paper, font.into());
            let _ = GetTextMetricsW(paper, &mut sizes);
            SelectObject(paper, before);
            ReleaseDC(Some(edit), paper);
            let (text, surface) = (field.text.clone(), Cell::new(Color(0)));
            let input = Self { edit, font, ascent: sizes.tmAscent, field: field.into(), metrics, surface };
            input.write(&text);
            let _ = ShowWindow(edit, SW_SHOWNA);
            Ok(input)
        }
    }

    /// 글자의 밑선이 화면이 그리는 글과 같은 높이에 오게 놓는다.
    fn place(&self, (x, y): (f32, f32)) {
        let (metrics, Field { rect, keys, above, .. }) = (self.metrics, self.field.borrow().clone());
        let lines = keys == Keys::Enter;
        let above = if lines { above } else { (rect.h - metrics.line) / 2.0 };
        let top = (rect.y + y + above + metrics.baseline).round() as i32 - self.ascent;
        let foot = if lines { rect.h - above } else { above + metrics.line };
        let foot = (rect.y + y + foot).round() as i32;
        let (left, width) = ((rect.x + x).round() as i32, rect.w.round() as i32);
        // SAFETY: 이 스레드의 창이다.
        let _ = unsafe { SetWindowPos(self.edit, None, left, top, width, foot - top, SWP_NOZORDER | SWP_NOACTIVATE) };
        show_hint(self.edit);
    }

    fn text(&self) -> String {
        // SAFETY: 끝의 0까지 들어갈 자리를 넘긴다.
        let units = unsafe {
            let mut units = vec![0; GetWindowTextLengthW(self.edit) as usize + 1];
            let length = GetWindowTextW(self.edit, &mut units);
            units.truncate(length as usize);
            units
        };
        String::from_utf16_lossy(&units).replace("\r\n", "\n")
    }

    fn write(&self, text: &str) {
        let end = usize::from(u16::MAX);
        // SAFETY: 넘긴 글은 부르는 동안 살아 있다.
        unsafe {
            let _ = SetWindowTextW(self.edit, &HSTRING::from(text.replace('\n', "\r\n")));
            SendMessageW(self.edit, EM_SETSEL, Some(WPARAM(end)), Some(LPARAM(end as isize)));
        }
    }
}

/// 글이 없으면 커서만 보이게 잘라, 아래에 화면이 그린 안내 글이 보이게 한다. 조합하는 글자가 있으면 자르지 않는다.
pub(crate) fn show_hint(edit: HWND) {
    // SAFETY: 이 스레드의 창이고, 넘긴 모양은 Windows가 갖는다.
    unsafe {
        let context = ImmGetContext(edit);
        let composing = ImmGetCompositionStringW(context, GCS_COMPSTR, None, 0) > 0;
        let _ = ImmReleaseContext(edit, context);
        let empty = GetWindowTextLengthW(edit) == 0 && !composing;
        let cut = GetWindowRgnBox(edit, &mut RECT::default()) != RGN_ERROR;
        if empty != cut {
            SetWindowRgn(edit, empty.then(|| CreateRectRgn(0, 0, CARET, i32::from(i16::MAX))), true);
        }
    }
}

fn focus(window: HWND) {
    // SAFETY: 이 스레드의 창이다.
    let _ = unsafe { SetFocus(Some(window)) };
}

fn color(Color(color): Color) -> COLORREF {
    let [_, r, g, b] = color.to_be_bytes();
    COLORREF(u32::from_le_bytes([r, g, b, 0]))
}

/// 화면이 할 일이 있는 글쇠는 창에 넘긴다. 한글을 조합하다가 Enter를 누르면 글자가 정해진 글이 먼저 오고 Enter가 이어서 온다.
unsafe extern "system" fn on_key(
    edit: HWND,
    message: u32,
    first: WPARAM,
    second: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: 받은 것을 그대로 넘긴다.
    unsafe {
        let lines = GetWindowLongW(edit, GWL_STYLE) & ES_MULTILINE != 0;
        let key = first.0 as u16;
        let (enter, escape) = (key == VK_RETURN.0 && !lines, key == VK_ESCAPE.0);
        match message {
            WM_KEYDOWN if enter || escape => {
                let message = if enter { SUBMIT } else { WM_KEYDOWN };
                let _ = PostMessageW(GetParent(edit).ok(), message, first, second);
                LRESULT(0)
            }
            // 쓰지 않는 글쇠를 그대로 두면 Windows가 소리를 낸다.
            WM_CHAR if enter || escape || key == VK_TAB.0 => LRESULT(0),
            WM_IME_COMPOSITION | WM_IME_ENDCOMPOSITION => {
                let done = DefSubclassProc(edit, message, first, second);
                show_hint(edit);
                done
            }
            _ => DefSubclassProc(edit, message, first, second),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env, thread,
        time::{Duration, Instant},
    };

    use verbatim_core::{
        font::FAMILY,
        paint::{Face, Rect, Style},
    };
    use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, GetTextFaceW};
    use windows::Win32::UI::Input::Ime::{
        CPS_CANCEL, ImmNotifyIME, ImmSetCompositionStringW, NI_COMPOSITIONSTR, SCS_SETSTR,
    };

    use super::*;
    use crate::fonts::{family, sizes};

    thread_local! {
        /// 창의 바탕색.
        static SURFACE: Cell<Color> = const { Cell::new(Color(0xffff_ffff)) };
    }

    /// 색을 묻거나 글이 바뀌었을 때 앱의 창과 같은 일을 하는 창.
    unsafe extern "system" fn parent(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
        if message == WM_CTLCOLOREDIT {
            recolor(SURFACE.get());
            return paint(HDC(first.0 as *mut _), Color(0xff00_0000), SURFACE.get());
        }
        if message == WM_COMMAND {
            show_hint(HWND(second.0 as *mut _));
        }
        // SAFETY: 받은 것을 그대로 넘긴다.
        unsafe { DefWindowProcW(window, message, first, second) }
    }

    /// 칸 하나가 있는 창.
    struct Page {
        window: HWND,
        edit: HWND,
    }

    impl Page {
        fn open(keys: Keys, text: &str) -> Self {
            assert!(env::var_os("GITHUB_ACTIONS").is_some(), "this test shows a window, so it runs only in CI");
            let face = Face::new(Style::Body);
            let field = Field {
                rect: Rect::new(10.0, 10.0, 300.0, 120.0),
                text: text.to_owned(),
                name: String::new(),
                face,
                keys,
                private: false,
                above: 8.0,
                opens: true,
                waits: Duration::ZERO,
            };
            let window = unsafe {
                let class = w!("verbatim-field-test");
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(parent), lpszClassName: class, ..Default::default() });
                let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
                CreateWindowExW(WS_EX_TOPMOST, class, None, style, 0, 0, 400, 200, None, None, None, None).unwrap()
            };
            apply(window, family().unwrap(), Some((field, sizes(face, 1.0)))).unwrap();
            let page = Self { window, edit: current().unwrap().edit };
            page.pump();
            page
        }

        /// 온 메시지를 처리하고, 창에 완료를 알렸는지 돌려준다.
        fn pump(&self) -> bool {
            let (end, mut message, mut told) = (Instant::now() + Duration::from_millis(200), MSG::default(), false);
            while Instant::now() < end {
                while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                    told |= message.message == SUBMIT;
                    unsafe {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
            told
        }

        fn press(&self, key: u16) {
            for message in [WM_KEYDOWN, WM_CHAR] {
                unsafe { SendMessageW(self.edit, message, Some(WPARAM(key.into())), None) };
            }
        }

        /// 안내 글이 보이게 잘려 있는지 여부.
        fn hints(&self) -> bool {
            self.pump();
            unsafe { GetWindowRgnBox(self.edit, &mut RECT::default()) != RGN_ERROR }
        }
    }

    impl Drop for Page {
        fn drop(&mut self) {
            close();
            let _ = unsafe { DestroyWindow(self.window) };
        }
    }

    #[test]
    fn the_field_uses_the_bundled_font() {
        share_font();
        let name = unsafe {
            let (any, clip, smooth) = (OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY);
            let family = HSTRING::from(FAMILY);
            let font = CreateFontW(-16, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, any, clip, smooth, 0, &family);
            let paper = CreateCompatibleDC(None);
            let before = SelectObject(paper, font.into());
            let mut name = [0; 64];
            let length = GetTextFaceW(paper, Some(&mut name));
            SelectObject(paper, before);
            let _ = DeleteDC(paper);
            let _ = DeleteObject(font.into());
            String::from_utf16_lossy(&name[..length as usize])
        };
        // 길이에는 끝의 0이 들어 있다. 이름이 없는 글꼴이면 GDI가 다른 글꼴을 골라 그 이름을 돌려준다.
        assert_eq!(name.trim_end_matches('\0'), FAMILY);
    }

    #[test]
    #[ignore = "shows a window"]
    fn enter_breaks_the_line_only_where_lines_are_written() {
        for (keys, text, then, tells) in
            [(Keys::Enter, "첫 줄\n둘째 줄", "첫 줄\n둘째 줄\n", false), (Keys::Done, "이름", "이름", true)]
        {
            let page = Page::open(keys, text);
            assert_eq!(super::text().as_deref(), Some(text));
            page.press(VK_RETURN.0);
            assert_eq!(page.pump(), tells);
            assert_eq!(super::text().as_deref(), Some(then));
        }
    }

    #[test]
    #[ignore = "shows a window"]
    fn a_letter_that_was_given_up_brings_the_hint_back() {
        let page = Page::open(Keys::Done, "");
        assert!(page.hints());
        unsafe {
            let context = ImmGetContext(page.edit);
            let letter = ['ㄱ' as u16];
            assert!(ImmSetCompositionStringW(context, SCS_SETSTR, Some(letter.as_ptr().cast()), 2, None, 0).as_bool());
            assert!(!page.hints(), "the letter is hidden");
            // 칸이 움직여도 조합하던 글자는 그대로 보인다.
            carry((3.0, 4.0));
            assert!(!page.hints(), "the letter is hidden after moving");
            assert!(ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0).as_bool());
            let _ = ImmReleaseContext(page.edit, context);
        }
        assert!(page.hints(), "the hint did not come back");
    }

    /// 입력란을 만지는 동안 창이 색을 물어 다시 들어와도 된다.
    #[test]
    #[ignore = "shows a window"]
    fn the_window_may_ask_for_colors_while_the_field_moves() {
        for text in ["", "이름"] {
            let page = Page::open(Keys::Done, text);
            for step in 0..20 {
                SURFACE.set(Color(0xff00_0000 | step));
                carry((step as f32, 0.0));
                unsafe { SendMessageW(page.edit, WM_ERASEBKGND, None, None) };
            }
            page.pump();
            let _ = unsafe { SetWindowTextW(page.edit, w!("")) };
            page.pump();
        }
    }
}
