//! 말하는 동안의 작은 창을 [`Pen`]으로 그려 투명한 PNG로 저장한다. 작은 창을 그리는 방법의 예다. 자리와 움직임은 앱이 정한다.
//!
//! ```text
//! cargo run -p verbatim-win-screen --example pill -- <파일> [1 dp의 px]
//! ```

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    use std::path::Path;

    use verbatim_core::paint::{Color, Colors, Icon, Letters, Painter, Rect};
    use verbatim_win_screen::{FieldFont, Gpu, Sketch, family};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let path = arguments.first().expect("the first argument is a file");
    let density: f32 = arguments.get(1).map_or(1.0, |density| density.parse().expect("the density is a number"));
    // SAFETY: 프로그램이 끝날 때까지 연다.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let mut sketch = Sketch::new(Gpu::software()?, family()?, density, 1.0)?;
    let dp = |length: f32| length * density;
    let sheet = sketch.gpu().sheet(dp(280.0) as u32, dp(150.0) as u32)?;

    // 커서 뒤의 글은 그 칸의 글꼴을 따른다.
    let field = FieldFont { family: "Segoe UI".to_owned(), size: dp(15.0), weight: 400, italic: false };
    let ghost = Letters::from("회의실이고 2층");
    let extent = sketch.fonts().extent(&ghost, &field)?;

    let colors = Colors::LIGHT;
    let levels = [0.1, 0.1, 0.4, 0.6, 0.8, 0.5, 0.1, 0.1, 0.45, 0.9, 1.0, 0.95, 0.8, 0.4, 0.1, 0.6, 0.9, 1.0, 0.7, 0.8];
    sketch.draw(&sheet, Color(0), |pen| {
        pen.field_text(&ghost, dp(34.0), dp(6.0) + extent.baseline, &field, colors.ink.fade(0.4));

        let pill = Rect::new(dp(34.0), dp(50.0), dp(212.0), dp(52.0));
        pen.raised(pill, dp(26.0), colors.pill, colors.shadow);
        let middle = pill.y + pill.h / 2.0;
        let (left, right) = (pill.x + dp(26.0), pill.x + pill.w - dp(26.0));
        for (x, face, icon, ink) in
            [(left, colors.pill_fill, Icon::Close, colors.on_pill), (right, colors.on_pill, Icon::Check, colors.pill)]
        {
            let side = dp(36.0);
            pen.fill(Rect::new(x - side / 2.0, middle - side / 2.0, side, side), side / 2.0, face);
            pen.icon(icon, (x, middle), dp(20.0), 0.0, ink);
        }
        let (wide, step) = (dp(3.0), dp(6.0));
        let start = (left + right - step * (levels.len() - 1) as f32 - wide) / 2.0;
        for (i, level) in levels.into_iter().enumerate() {
            let height = (dp(26.0) * level).max(wide);
            let bar = Rect::new(start + step * i as f32, middle - height / 2.0, wide, height);
            pen.fill(bar, wide / 2.0, colors.on_pill.fade(if level > 0.2 { 1.0 } else { 0.4 }));
        }
    })?;
    sketch.gpu().save(&sheet, Path::new(path))
}

#[cfg(not(windows))]
fn main() {}
