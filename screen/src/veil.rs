//! 불투명한 면 위의 글을 고를 때, 글의 위에 덮는 옅은 색.

use verbatim_core::paint::Color;

/// `base` 위에 덮으면 `goal`이 되는 색. 글자도 함께 덮으므로 가장 옅은 것을 고른다.
pub fn veil(base: Color, goal: Color) -> Color {
    let parts = |color: Color| [16, 8, 0].map(|shift| (color.0 >> shift & 0xff) as f32);
    let (base, goal) = (parts(base), parts(goal));
    // 밝아지는 쪽은 255까지, 어두워지는 쪽은 0까지만 갈 수 있다.
    let needs = |i: usize| match goal[i] - base[i] {
        0.0 => 0.0,
        far if far > 0.0 => far / (255.0 - base[i]),
        far => -far / base[i],
    };
    let alpha = ((0..3).map(needs).fold(0.0, f32::max) * 255.0).ceil().max(1.0);
    let part = |i: usize| (base[i] + (goal[i] - base[i]) * 255.0 / alpha).round().clamp(0.0, 255.0) as u32;
    Color((alpha as u32) << 24 | part(0) << 16 | part(1) << 8 | part(2))
}

#[cfg(test)]
mod tests {
    use verbatim_core::paint::Colors;

    use super::*;
    use crate::reading::{bubble_color, chosen_veil};

    fn over(veil: Color, base: Color) -> [f32; 3] {
        let alpha = (veil.0 >> 24) as f32 / 255.0;
        [16, 8, 0].map(|shift| {
            let part = |color: Color| (color.0 >> shift & 0xff) as f32;
            part(base) + (part(veil) - part(base)) * alpha
        })
    }

    /// WCAG의 대비.
    fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
        let light = |color: [f32; 3]| {
            let [r, g, b] = color.map(|part| {
                let part = part / 255.0;
                if part <= 0.040_45 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn the_panel_looks_like_a_chosen_page_and_the_text_stays_readable() {
        for colors in [Colors::LIGHT, Colors::DARK] {
            let veil = veil(colors.raised, colors.accent_soft);
            let back = over(veil, colors.raised);
            let goal = over(colors.accent_soft, colors.canvas);
            assert!(back.iter().zip(goal).all(|(a, b)| (a - b).abs() <= 1.0), "{back:?} {goal:?}");
            for ink in [colors.ink, colors.ink_2] {
                let (here, page) = (contrast(over(veil, ink), back), contrast(over(ink, ink), goal));
                assert!(here > page * 0.75 && here > 4.5, "{ink:x?}: {here} {page}");
            }
        }
    }

    /// 말풍선에서 고른 글과 고르지 않은 글이 모두 읽히고, 고른 곳이 보인다.
    #[test]
    fn text_in_a_bubble_stays_readable_when_chosen() {
        for colors in [Colors::LIGHT, Colors::DARK] {
            for mine in [false, true] {
                let bubble = bubble_color(mine, &colors);
                let ink = if mine { colors.on_ink } else { colors.ink };
                let plain = contrast(over(ink, ink), over(bubble, bubble));
                let veil = chosen_veil(mine, &colors);
                let back = over(veil, bubble);
                let here = contrast(over(veil, ink), back);
                assert!(plain > 4.5 && here > 4.5, "{mine}: {plain} {here}");
                let seen = contrast(back, over(bubble, bubble));
                assert!(seen > 1.2, "{mine}: {seen}");
            }
        }
    }
}
