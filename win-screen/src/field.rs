//! 글을 적는 칸. Windows의 입력란(`EDIT`) 하나를 화면이 정한 자리에 놓는다.
//!
//! 한글의 조합, 커서, 고르기, 복사와 붙여넣기, 되돌리기, 화면 낭독기는 Windows가 한다. 칸의 바탕과 안내 글은 화면이 그린다.

use std::cell::RefCell;

use verbatim_core::paint::{Color, Metrics};
use verbatim_screen::{Field, Keys};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{
            ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateRectRgn, DC_BRUSH, DEFAULT_CHARSET,
            DeleteObject, GetDC, GetStockObject, GetTextMetricsW, HDC, HFONT, InvalidateRect, OUT_DEFAULT_PRECIS,
            ReleaseDC, SelectObject, SetBkColor, SetDCBrushColor, SetTextColor, SetWindowRgn, TEXTMETRICW,
        },
        UI::{
            Controls::{EM_SETMARGINS, EM_SETSEL},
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
    field: Field,
    metrics: Metrics,
    /// 마지막으로 그린 바탕.
    surface: Color,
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
    static INPUT: RefCell<Option<Input>> = const { RefCell::new(None) };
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
    let same = |last: &Input| (&last.field.name, last.field.keys, last.metrics) == (&field.name, field.keys, metrics);
    let (input, pressed) = match last.filter(same) {
        Some(mut last) => {
            // 같은 것을 다시 받았으면 그 칸을 다시 누른 것이다.
            let pressed = last.field == field;
            if last.text() != field.text {
                last.write(&field.text);
            }
            last.field = field;
            (last, pressed)
        }
        None => (Input::open(parent, family, field, metrics)?, true),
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
    INPUT.with_borrow(|input| input.iter().for_each(|input| input.place(by)));
}

/// 사용자가 글을 바꿨으면 그 글.
pub(crate) fn changed() -> Option<String> {
    INPUT.with_borrow_mut(|input| {
        let input = input.as_mut()?;
        let text = input.text();
        if text == input.field.text {
            return None;
        }
        input.field.text.clone_from(&text);
        input.show_hint();
        Some(text)
    })
}

/// 창이 다시 앞으로 왔을 때 글을 이어서 적게 한다.
pub(crate) fn refocus() {
    if let Some(edit) = INPUT.with_borrow(|input| input.as_ref().map(|input| input.edit)) {
        focus(edit);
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
    INPUT.with_borrow_mut(|input| {
        if let Some(input) = input.as_mut().filter(|input| input.surface != surface) {
            input.surface = surface;
            // SAFETY: 이 스레드의 창이다.
            let _ = unsafe { InvalidateRect(Some(input.edit), None, true) };
        }
    });
}

impl Input {
    fn open(parent: HWND, family: &str, field: Field, metrics: Metrics) -> Result<Self> {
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
            let input = Self { edit, font, ascent: sizes.tmAscent, field, metrics, surface: Color(0) };
            input.write(&input.field.text);
            let _ = ShowWindow(edit, SW_SHOWNA);
            Ok(input)
        }
    }

    /// 글자의 밑선이 화면이 그리는 글과 같은 높이에 오게 놓는다.
    fn place(&self, (x, y): (f32, f32)) {
        let (rect, metrics) = (self.field.rect, self.metrics);
        let above = if self.field.keys == Keys::Enter { self.field.above } else { (rect.h - metrics.line) / 2.0 };
        let top = (rect.y + y + above + metrics.baseline).round() as i32 - self.ascent;
        let foot = if self.field.keys == Keys::Enter { rect.h - above } else { above + metrics.line };
        let foot = (rect.y + y + foot).round() as i32;
        let (left, width) = ((rect.x + x).round() as i32, rect.w.round() as i32);
        // SAFETY: 이 스레드의 창이다.
        let _ = unsafe { SetWindowPos(self.edit, None, left, top, width, foot - top, SWP_NOZORDER | SWP_NOACTIVATE) };
        self.show_hint();
    }

    /// 글이 없으면 커서만 보이게 잘라, 아래에 화면이 그린 안내 글이 보이게 한다.
    fn show_hint(&self) {
        // SAFETY: 이 스레드의 창이고, 넘긴 모양은 Windows가 갖는다.
        unsafe {
            let shape = self.field.text.is_empty().then(|| CreateRectRgn(0, 0, CARET, i32::from(i16::MAX)));
            SetWindowRgn(self.edit, shape, true);
        }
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
            WM_IME_STARTCOMPOSITION => {
                // 첫 글자를 조합하는 동안 `show_hint`가 자른 곳에 가려지지 않게 한다.
                SetWindowRgn(edit, None, true);
                DefSubclassProc(edit, message, first, second)
            }
            _ => DefSubclassProc(edit, message, first, second),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use verbatim_core::paint::{Face, Rect, Ruler, Style};

    use super::*;
    use crate::fonts::{Fonts, family};

    /// 보이지 않는 창에 놓은 칸에서 Enter를 누른 뒤의 글과, 창에 완료를 알렸는지 여부.
    fn enter_in(keys: Keys, text: &str) -> (String, bool) {
        let (family, face) = (family().unwrap(), Face::new(Style::Body));
        let metrics = Fonts::new(family, 1.0).unwrap().metrics(face);
        let field = Field {
            rect: Rect::new(0.0, 0.0, 300.0, 120.0),
            text: text.to_owned(),
            name: String::new(),
            face,
            keys,
            private: false,
            above: 8.0,
            opens: true,
            waits: Duration::ZERO,
        };
        unsafe {
            let parent = WS_OVERLAPPEDWINDOW;
            let parent =
                CreateWindowExW(Default::default(), w!("STATIC"), None, parent, 0, 0, 400, 200, None, None, None, None);
            let parent = parent.unwrap();
            let input = Input::open(parent, family, field, metrics).unwrap();
            input.place((0.0, 0.0));
            assert_eq!(input.text(), text);
            SendMessageW(input.edit, WM_KEYDOWN, Some(WPARAM(VK_RETURN.0.into())), None);
            SendMessageW(input.edit, WM_CHAR, Some(WPARAM(VK_RETURN.0.into())), None);
            let mut message = MSG::default();
            let told = PeekMessageW(&mut message, Some(parent), SUBMIT, SUBMIT, PM_REMOVE).as_bool();
            let text = input.text();
            drop(input);
            DestroyWindow(parent).unwrap();
            (text, told)
        }
    }

    #[test]
    #[ignore = "makes a window"]
    fn enter_breaks_the_line_only_where_lines_are_written() {
        assert_eq!(enter_in(Keys::Enter, "첫 줄\n둘째 줄"), ("첫 줄\n둘째 줄\n".to_owned(), false));
        assert_eq!(enter_in(Keys::Done, "이름"), ("이름".to_owned(), true));
    }
}
