//! 바탕이 투명한 창과 그림에 그리는 시험. 창을 띄우는 것은 GitHub Actions의 Windows에서만 실행한다.
#![cfg(windows)]

use std::{env, thread, time::Duration};

use verbatim_core::paint::{Color, Colors, Face, Letters, Painter, Rect, Ruler, Style};
use verbatim_win_screen::{FieldFont, Glass, Gpu, Pen, Sketch, family};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND},
        Graphics::Gdi::{CreateSolidBrush, GetDC, GetPixel, ReleaseDC},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, MSG, PM_REMOVE,
                PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
                SetForegroundWindow, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WNDCLASSW, WS_EX_NOACTIVATE,
                WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
            },
        },
    },
    core::w,
};

/// 작은 창의 크기와 그 안의 면(dp).
const SIZE: (f32, f32) = (280.0, 130.0);
const PILL: Rect = Rect::new(34.0, 30.0, 212.0, 52.0);
/// 뒤의 창의 색(파랑, 초록, 빨강).
const BEHIND: [u8; 3] = [0xc0, 0x80, 0x40];

fn pill(pen: &mut Pen, density: f32) {
    let Rect { x, y, w, h } = PILL;
    let rect = Rect::new(x * density, y * density, w * density, h * density);
    pen.raised(rect, rect.h / 2.0, Colors::LIGHT.pill, Colors::LIGHT.shadow);
}

#[test]
fn nothing_is_drawn_around_the_pill_but_its_shadow() {
    let mut sketch = Sketch::new(Gpu::software().unwrap(), family().unwrap(), 2.0, 1.0).unwrap();
    let (width, height) = ((SIZE.0 * 2.0) as u32, (SIZE.1 * 2.0) as u32);
    let sheet = sketch.gpu().sheet(width, height).unwrap();
    sketch.draw(&sheet, Color(0), |pen| pill(pen, 2.0)).unwrap();
    let points = sketch.gpu().read(&sheet).unwrap();
    let alpha = |x: f32, y: f32| points[((y * 2.0) as usize * width as usize + (x * 2.0) as usize) * 4 + 3];
    assert_eq!(alpha(0.0, 0.0), 0);
    assert_eq!(alpha(140.0, 56.0), 255);
    // 면의 모서리 밖과 아래에는 그림자만 옅게 있다.
    for (x, y) in [(36.0, 32.0), (140.0, 88.0)] {
        assert!((1..80).contains(&alpha(x, y)), "{} at {x}, {y}", alpha(x, y));
    }
}

#[test]
fn text_for_a_field_is_drawn_where_it_was_measured() {
    let mut sketch = Sketch::new(Gpu::software().unwrap(), family().unwrap(), 1.0, 1.0).unwrap();
    let sheet = sketch.gpu().sheet(400, 80).unwrap();
    let mut widths = Vec::new();
    for (family, size) in [("Segoe UI", 20.0), ("Malgun Gothic", 20.0), ("Malgun Gothic", 40.0), ("없는 글꼴", 20.0)]
    {
        let field = FieldFont { family: family.to_owned(), size, weight: 400, italic: false };
        let text = Letters::from("회의실 Room 2층");
        let extent = sketch.fonts().extent(&text, &field).unwrap();
        assert!((0.5..1.0).contains(&(extent.baseline / extent.height)), "{family}: {extent:?}");
        let draw = |pen: &mut Pen| pen.field_text(&text, 10.0, 10.0 + extent.baseline, &field, Color(0xff00_0000));
        sketch.draw(&sheet, Color(0), draw).unwrap();
        let points = sketch.gpu().read(&sheet).unwrap();
        let inked: Vec<(usize, usize)> =
            (0..400 * 80).filter(|at| points[at * 4 + 3] > 40).map(|at| (at % 400, at / 400)).collect();
        let (left, right) = (inked.iter().map(|at| at.0).min().unwrap(), inked.iter().map(|at| at.0).max().unwrap());
        let (top, foot) = (inked.iter().map(|at| at.1).min().unwrap(), inked.iter().map(|at| at.1).max().unwrap());
        assert!(left >= 9 && right as f32 <= 11.0 + extent.width, "{family}: {left}..{right}, {extent:?}");
        assert!(right as f32 > extent.width, "{family}: the text is shorter than it was measured");
        assert!(top >= 10 && foot as f32 <= 10.0 + extent.height, "{family}: {top}..{foot}, {extent:?}");
        widths.push(extent.width);
    }
    assert!((widths[2] / widths[1] - 2.0).abs() < 0.02, "{widths:?}");
}

/// 화면에 보이는 점(파랑, 초록, 빨강).
fn seen(x: i32, y: i32) -> [u8; 3] {
    unsafe {
        let screen = GetDC(None);
        let COLORREF(color) = GetPixel(screen, x, y);
        ReleaseDC(None, screen);
        let [r, g, b, _] = color.to_le_bytes();
        [b, g, r]
    }
}

fn pump() {
    let mut message = MSG::default();
    for _ in 0..30 {
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "shows a window"]
fn what_is_behind_shows_through_and_keeps_the_focus() {
    assert!(env::var_os("GITHUB_ACTIONS").is_some(), "this test shows a window, so it runs only in CI");
    unsafe extern "system" fn plain(
        window: HWND,
        message: u32,
        first: windows::Win32::Foundation::WPARAM,
        second: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        unsafe { DefWindowProcW(window, message, first, second) }
    }
    const AT: (i32, i32) = (200, 150);
    let size = |density: f32| ((SIZE.0 * density) as u32, (SIZE.1 * density) as u32);
    let (back, small) = unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None).unwrap().into();
        let [b, g, r] = BEHIND;
        let kind = WNDCLASSW {
            lpfnWndProc: Some(plain),
            hInstance: instance,
            hbrBackground: CreateSolidBrush(COLORREF(u32::from_le_bytes([r, g, b, 0]))),
            lpszClassName: w!("VerbatimBehind"),
            ..Default::default()
        };
        RegisterClassW(&kind);
        let make = |extra: WINDOW_EX_STYLE, style, (x, y), (width, height): (u32, u32)| {
            let (class, name) = (w!("VerbatimBehind"), w!("glass"));
            let (width, height) = (width as i32, height as i32);
            CreateWindowExW(extra, class, name, style, x, y, width, height, None, None, Some(instance), None).unwrap()
        };
        let back = make(WS_EX_TOPMOST, WS_POPUP | WS_VISIBLE, (100, 100), (700, 500));
        let _ = SetForegroundWindow(back);
        let extra = WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        (back, make(extra, WS_POPUP, AT, size(1.0)))
    };
    pump();
    let front = unsafe { GetForegroundWindow() };
    let mut glass = Glass::new(small, family().unwrap(), 1.0, 1.0).unwrap();
    // 처음 그린 뒤에 보여야 빈 창이 번쩍이지 않는다.
    glass.draw(size(1.0), |pen| pill(pen, 1.0)).unwrap();
    unsafe {
        let _ = ShowWindow(small, SW_SHOWNOACTIVATE);
    }
    // 두 번째는 배율이 다른 모니터로 옮긴 것과 같다.
    for density in [1.0, 2.0] {
        let (width, height) = size(density);
        unsafe {
            let still = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(small, None, 0, 0, width as i32, height as i32, still).unwrap();
        }
        glass.rescale(density, 1.0);
        glass.draw((width, height), |pen| pill(pen, density)).unwrap();
        pump();
        let at = |x: f32, y: f32| seen(AT.0 + (x * density) as i32, AT.1 + (y * density) as i32);
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
        assert!(near(at(1.0, 1.0), BEHIND), "x{density}: {:?} instead of what is behind", at(1.0, 1.0));
        assert!(near(at(140.0, 56.0), [0x18, 0x13, 0x11]), "x{density}: {:?} in the pill", at(140.0, 56.0));
        // 그림자가 있는 곳은 뒤의 색이 조금 어두워진다. 검게 덮이지 않는다.
        let shade = at(140.0, 87.0);
        for (part, behind) in shade.into_iter().zip(BEHIND) {
            assert!(part < behind && part > behind / 2, "x{density}: {shade:?} in the shadow");
        }
        // 면의 가장자리는 한두 점 안에서 끝난다. 늘려 그리면 더 넓게 번진다.
        let edge = (-3..4).map(|step| seen(AT.0 + (34.0 * density) as i32 + step, AT.1 + (56.0 * density) as i32)[0]);
        let mixed = edge.filter(|blue| (0x30..0x90).contains(blue)).count();
        assert!(mixed <= 2, "x{density}: the edge is blurred over {mixed} points");
        assert_eq!(unsafe { GetForegroundWindow() }, front, "the small window took the focus");
    }
    drop(glass);
    unsafe {
        DestroyWindow(small).unwrap();
        DestroyWindow(back).unwrap();
    }
}

#[test]
fn text_sits_in_the_middle_of_its_line() {
    // 크게 그려야 밑선을 px에 맞춘 차이가 묻힌다.
    for family in [family().unwrap(), "Malgun Gothic"] {
        let mut sketch = Sketch::new(Gpu::software().unwrap(), family, 8.0, 1.0).unwrap();
        let sheet = sketch.gpu().sheet(1200, 400).unwrap();
        let face = Face::new(Style::Label);
        let metrics = sketch.fonts().metrics(face);
        for text in ["계속 녹음", "다시 받아쓰기", "OK 128", "Verbatim 열기", "Wi-Fi로 받기", "여기에 입력"]
        {
            let letters = Letters::from(text);
            let range = 0..letters.units().len();
            let draw = |pen: &mut Pen| pen.glyphs(&letters, range, 8.0, metrics.baseline, face, Color(0xff00_0000));
            sketch.draw(&sheet, Color(0), draw).unwrap();
            let points = sketch.gpu().read(&sheet).unwrap();
            let inked: Vec<usize> =
                (0..400).filter(|y| (0..1200).any(|x| points[(y * 1200 + x) * 4 + 3] > 127)).collect();
            let middle = (inked[0] + inked[inked.len() - 1] + 1) as f32 / 2.0;
            let off = (middle - metrics.line / 2.0) / metrics.em;
            println!("{family} {text}: {off:.3} em");
            assert!(off.abs() < 0.03, "{family} {text}: {off} em below the middle");
        }
    }
}
