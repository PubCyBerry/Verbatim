//! 굳지 않은 글을 다른 앱의 칸 위에 겹쳐 그릴 자리와 크기를 정한다. 어긋나게 그리느니 작은 창에 보인다.

use std::ops::Range;

/// 칸에서 읽은, 커서 앞의 낱말과 그 둘레. 단위는 화면의 px이다.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// 폭을 견줄 글과 그것이 놓인 자리. 낱말에서 [`run`]으로 고른 부분이다.
    pub sample: String,
    pub left: f32,
    pub right: f32,
    /// 낱말의 오른쪽 끝. 여기부터 이어 그린다.
    pub edge: f32,
    pub top: f32,
    pub bottom: f32,
    /// 낱말과 커서 사이의 빈칸.
    pub gap: String,
    /// 칸의 오른쪽 끝.
    pub end: f32,
    /// 커서 뒤에 같은 줄의 글이 없는지 여부.
    pub last: bool,
    pub font: Font,
    /// 글의 색(빨강, 초록, 파랑).
    pub ink: Option<[u8; 3]>,
}

/// 칸의 글꼴. 알려 주지 않는 앱이 많다.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Font {
    pub name: Option<String>,
    /// pt.
    pub size: Option<f32>,
    pub weight: Option<u16>,
    pub italic: bool,
}

/// 칸의 글과 우리가 그릴 글의 폭이 이만큼까지 달라도 같은 크기로 본다. 자리는 px로 반올림되어 오므로 짧은 글에서는 px로 견준다.
const SAME: f32 = 0.03;
const SAME_PX: f32 = 1.5;
/// 폭으로 크기를 다시 맞췄을 때, 줄의 높이가 이만큼까지 달라도 같은 글꼴로 본다.
const TALL: f32 = 0.15;
/// 칸의 오른쪽에 비워 둘 폭(줄 높이에 대한 비율).
const MARGIN: f32 = 0.3;
/// 칸이 알려 준 크기의 몇 배까지 다시 맞출지. 확대한 브라우저는 확대하기 전의 크기를 알려 주기도 한다.
const ZOOM: std::ops::RangeInclusive<f32> = 0.5..=4.0;

/// 낱말에서 글꼴이 하나인 마지막 부분의 자리(글자). 한글과 다른 글자의 글꼴을 따로 두는 앱은 섞인 글의 글꼴을 알려 주지 않는다.
pub fn run(word: &str) -> Range<usize> {
    let letters: Vec<char> = word.chars().collect();
    let Some(last) = letters.iter().rposition(|c| c.is_alphanumeric()) else { return 0..letters.len() };
    let hangul = |c: char| matches!(c, '가'..='힣' | 'ㄱ'..='ㆎ');
    let other = |&c: &char| !c.is_alphanumeric() || hangul(c) != hangul(letters[last]);
    letters[..last].iter().rposition(other).map_or(0, |at| at + 1)..last + 1
}

impl Place {
    /// 칸이 알려 준 글꼴의 이름과 크기(px). `density`는 1 dp의 px이다. 이름을 모르면 그리지 않는다.
    pub fn told(&self, density: f32) -> Option<(&str, f32)> {
        const PT: f32 = 96.0 / 72.0;
        let name = self.font.name.as_deref().filter(|name| !name.is_empty())?;
        Some((name, self.font.size.unwrap_or(10.0) * PT * density))
    }

    /// 크기 `size`로 `sample`을 잰 폭과 줄의 높이가 `drawn`과 `tall`일 때, 칸의 글과 같아 보이는 크기. 다른 글꼴이면 `None`이다.
    pub fn fit(&self, size: f32, drawn: f32, tall: f32) -> Option<f32> {
        let (shown, height) = (self.right - self.left, self.bottom - self.top);
        if shown <= 0.0 || height <= 0.0 || drawn <= 0.0 {
            return None;
        }
        let zoom = shown / drawn;
        if (shown - drawn).abs() <= SAME_PX.max(drawn * SAME) {
            return Some(size);
        }
        // 줄 간격을 넓힌 칸은 자리의 높이가 글꼴의 높이보다 크다.
        let same = tall * zoom >= height * (1.0 - TALL * 3.0) && tall * zoom <= height * (1.0 + TALL);
        (ZOOM.contains(&zoom) && same).then_some(size * zoom)
    }

    /// `gap`부터 이어 그린 폭이 `width`인 글이 이 줄에 들어가는지 여부.
    pub fn holds(&self, width: f32) -> bool {
        self.last && self.edge + width <= self.end - (self.bottom - self.top) * MARGIN
    }

    /// 글자의 밑선. 앱은 글자를 px에 맞춰 놓고, 줄에 남는 높이를 나눌 때 끝수를 버린다. `tall`과 `baseline`은 고른 크기의 줄 높이와, 줄의 위에서 밑선까지다.
    pub fn baseline(&self, tall: f32, baseline: f32) -> f32 {
        self.top + ((self.bottom - self.top - tall) / 2.0).floor() + baseline.round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        Place {
            sample: "모임은".to_owned(),
            left: 150.0,
            right: 200.0,
            edge: 200.0,
            top: 100.0,
            bottom: 120.0,
            gap: " ".to_owned(),
            end: 500.0,
            last: true,
            font: Font { name: Some("맑은 고딕".to_owned()), size: Some(12.0), ..Font::default() },
            ink: None,
        }
    }

    #[test]
    fn the_size_follows_the_text_in_the_box() {
        assert_eq!(place().told(1.5), Some(("맑은 고딕", 24.0)));
        assert_eq!(Place { font: Font::default(), ..place() }.told(1.0), None);
        // 알려 준 크기가 맞으면 그대로 쓴다.
        assert_eq!(place().fit(16.0, 51.0, 20.0), Some(16.0));
        // 브라우저를 1.25배로 확대했다.
        assert_eq!(place().fit(16.0, 40.0, 16.0), Some(20.0));
        // 폭은 맞출 수 있지만 높이가 다르다. 다른 글꼴이다.
        assert_eq!(place().fit(16.0, 40.0, 24.0), None);
        assert_eq!(place().fit(16.0, 5.0, 2.0), None);
        assert_eq!(Place { right: 150.0, ..place() }.fit(16.0, 50.0, 20.0), None);
    }

    #[test]
    fn a_short_sample_is_compared_in_pixels() {
        // 16 px인 한 글자의 자리가 반올림되어 1 px 넓게 왔다.
        assert_eq!(Place { right: 167.0, ..place() }.fit(16.0, 16.0, 20.0), Some(16.0));
    }

    #[test]
    fn a_run_is_in_one_font() {
        let picked = |word: &str| word.chars().collect::<Vec<_>>()[run(word)].iter().collect::<String>();
        assert_eq!(picked("모임은"), "모임은");
        assert_eq!(picked("글."), "글");
        assert_eq!(picked("Windows에서"), "에서");
        assert_eq!(picked("오전10시(Zoom),"), "Zoom");
        assert_eq!(picked("..."), "...");
    }

    #[test]
    fn text_is_drawn_only_where_there_is_room() {
        assert!(place().holds(200.0));
        assert!(!place().holds(298.0), "past the end of the line");
        assert!(!Place { last: false, ..place() }.holds(100.0), "over other text");
    }

    #[test]
    fn the_line_is_in_the_middle_of_a_taller_box() {
        assert_eq!(place().baseline(20.0, 15.0), 115.0);
        assert_eq!(place().baseline(16.0, 12.0), 114.0);
        assert_eq!(place().baseline(14.3, 11.1), 113.0);
    }
}
