//! 굳지 않은 글을 다른 앱의 칸 위에 겹쳐 그릴 수 있는지 정한다. 어긋나게 그리느니 작은 창에 보인다.

/// 칸에서 읽은, 커서와 그 둘레. 단위는 화면의 px이다.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// 커서의 가로 자리.
    pub left: f32,
    /// 커서가 있는 줄의 위와 아래.
    pub top: f32,
    pub bottom: f32,
    /// 칸의 오른쪽 끝.
    pub end: f32,
    /// 커서 뒤에 같은 줄의 글이 없는지 여부.
    pub last: bool,
    /// 폭을 견줄, 이 앱이 적은 글의 끝부분과 그것이 칸에서 차지한 폭.
    pub sample: String,
    pub shown: f32,
    pub font: Font,
}

/// 칸의 글꼴. 알려 주지 않는 앱이 많다.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Font {
    pub name: Option<String>,
    /// pt.
    pub size: Option<f32>,
}

/// 칸의 글과 우리가 그릴 글의 폭이 이만큼까지 달라도 같은 글꼴로 본다.
const SAME: f32 = 0.03;
/// 칸의 오른쪽에 비워 둘 폭(줄 높이에 대한 비율).
const MARGIN: f32 = 0.3;

impl Place {
    /// `drawn`은 `sample`을, `width`는 굳지 않은 글을 우리가 고른 글꼴로 잰 폭이다.
    pub fn fits(&self, drawn: f32, width: f32) -> bool {
        let height = self.bottom - self.top;
        self.last
            && height > 0.0
            && self.shown > 0.0
            && (self.shown - drawn).abs() <= (self.shown * SAME).max(1.0)
            && self.left + width <= self.end - height * MARGIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        let sample = "모임은".to_owned();
        Place {
            left: 200.0,
            top: 100.0,
            bottom: 120.0,
            end: 500.0,
            last: true,
            sample,
            shown: 50.0,
            font: Font::default(),
        }
    }

    #[test]
    fn text_is_drawn_only_where_it_lines_up() {
        assert!(place().fits(51.0, 100.0));
        assert!(!place().fits(54.0, 100.0), "another font");
        assert!(!place().fits(50.0, 298.0), "past the end of the line");
        assert!(!Place { last: false, ..place() }.fits(50.0, 100.0), "over other text");
        assert!(!Place { shown: 0.0, ..place() }.fits(0.0, 100.0), "nothing to compare with");
    }
}
