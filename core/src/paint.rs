//! 화면과 그리는 곳 사이의 약속. 화면은 [`Ruler`]로 글을 재고 [`Painter`]에 그린다.
//!
//! 기기에서는 Android의 Canvas가, PC에서는 미리 보기와 시험용 구현이 받는다. 좌표와 크기의 단위는 px이다.

use std::{
    hash::{Hash, Hasher},
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::bidi::Levels;
pub use crate::{
    bidi::Run,
    keyboard::paint::{Color, Icon, Rect, Step},
    tokens::{Colors, Shadow, Style, Type},
};

/// 한자를 어느 나라의 모양으로 그릴지. 글자의 번호가 같아도 나라마다 모양이 다르다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Han {
    /// 시스템의 언어를 따른다.
    #[default]
    System,
    Korean,
    Japanese,
    Chinese,
}

/// 글자의 모양. 잴 때와 그릴 때 같은 값을 써야 자리가 맞는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Face {
    pub style: Style,
    /// 고른 것처럼 두드러져야 하는 글. 굵기를 600으로 한다.
    pub strong: bool,
    /// 숫자의 폭을 같게 할지 여부. 바뀌는 수가 흔들리지 않는다.
    pub even_digits: bool,
    pub han: Han,
}

impl Face {
    pub const fn new(style: Style) -> Self {
        Self { style, strong: false, even_digits: false, han: Han::System }
    }

    pub const fn weight(self) -> u16 {
        let own = self.style.value().weight;
        if self.strong && own < 600 { 600 } else { own }
    }
}

/// 이 기기에서 [`Face`]가 차지하는 크기(px). 글자 크기 설정이 들어 있다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub em: f32,
    pub line: f32,
    /// 줄의 위에서 글자의 밑선까지.
    pub baseline: f32,
    /// 글꼴의 세대. 크기는 같아도 시스템의 굵기나 언어가 바뀌어 글자의 폭이 달라질 수 있으면 다른 수로 바꾼다.
    pub fonts: u32,
}

/// 시스템이 줄을 나눈 글의 크기.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub height: f32,
    /// 글의 끝이 있는 줄의 위에서, 다음 글자를 놓을 자리.
    pub end: (f32, f32),
}

/// 누른 자리의 글자.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letter {
    /// 글자의 앞.
    pub start: usize,
    /// 글자의 앞과 뒤 가운데 누른 자리에서 가까운 쪽.
    pub near: usize,
    /// 그 글자의 위를 눌렀는지 여부. 아니면 줄의 옆이다.
    pub hit: bool,
}

/// 글의 범위가 한 줄에서 차지하는 자리.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub range: Range<usize>,
    /// 문단에서 몇 번째 줄인지. 목록의 표지와 그 옆의 글처럼 한 줄에 자리가 둘일 수 있다.
    pub line: usize,
    pub rect: Rect,
}

/// 글의 범위에 쓰는 색과 취소선.
#[derive(Clone, Debug, PartialEq)]
pub struct Tint {
    pub range: Range<usize>,
    pub color: Color,
    pub strike: bool,
}

/// 재고 그릴 글. 자리는 UTF-16으로 센다. 복사해도 글은 하나만 둔다.
#[derive(Clone, Debug)]
pub struct Letters {
    id: u64,
    units: Arc<[u16]>,
    /// 오른쪽에서 왼쪽으로 쓰는 글자가 있을 때만 있다. 그릴 때마다 가리지 않게 글과 함께 둔다.
    levels: Option<Arc<Levels>>,
}

impl Letters {
    pub fn new(units: impl Into<Arc<[u16]>>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let units = units.into();
        let levels = Levels::new(&units).map(Arc::new);
        Self { id: NEXT.fetch_add(1, Ordering::Relaxed), units, levels }
    }

    /// 같으면 글도 같다. 그리는 쪽이 자기 형식으로 바꿔 둔 글을 다시 쓸 수 있다.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn units(&self) -> &[u16] {
        &self.units
    }

    /// 오른쪽에서 왼쪽으로 쓰는 글자가 들어 있어 줄 나누기와 그리기를 시스템에 맡기는 글인지 여부.
    pub fn by_system(&self) -> bool {
        self.levels.is_some()
    }

    /// 오른쪽에서 왼쪽으로 쓰는 문단인지 여부. 처음 나오는 글자의 방향을 따른다.
    pub fn leftward(&self) -> bool {
        self.leftward_at(0)
    }

    /// `at`이 있는 문단을 오른쪽에서 왼쪽으로 쓰는지 여부. 글에 줄바꿈이 있으면 문단마다 다를 수 있다.
    pub fn leftward_at(&self, at: usize) -> bool {
        self.levels.as_ref().is_some_and(|levels| levels.base(at) == 1)
    }

    /// 한 줄에 놓이는 `range`를 왼쪽부터 놓을 조각으로 나눈다. 기기와 미리 보는 도구는 이것이 정한 방향으로만 그린다.
    pub fn runs(&self, range: Range<usize>) -> impl Iterator<Item = Run> + use<> {
        let (one, many) = match &self.levels {
            None => (Some(Run { range, backwards: false }), Vec::new()),
            Some(levels) => (None, levels.runs(&self.units, range)),
        };
        one.into_iter().chain(many)
    }
}

/// 번호가 달라도 글이 같으면 같다.
impl PartialEq for Letters {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id || self.units == other.units
    }
}

impl Eq for Letters {}

impl Hash for Letters {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.units.hash(state);
    }
}

impl From<&str> for Letters {
    fn from(text: &str) -> Self {
        Self::new(text.encode_utf16().collect::<Vec<_>>())
    }
}

/// 글을 재는 것.
pub trait Ruler {
    fn metrics(&mut self, face: Face) -> Metrics;

    /// 비어 있는 `out`에 글자마다 폭을 더한다. 글과 길이가 같아야 한다. 한 덩어리로 그리는 글자는 첫 글자에만 폭이 있고 나머지는
    /// 0이다.
    fn widths(&mut self, text: &Letters, face: Face, out: &mut Vec<f32>);

    /// 시스템이 줄을 나누는 글의 크기. 이 함수와 아래의 둘은 [`Letters::by_system`]인 글에만 쓰고, 자리는 글의 왼쪽 위에서 잰다.
    fn block(&mut self, text: &Letters, width: f32, face: Face) -> Bounds;

    /// `at`에 있거나 가장 가까운 글자.
    fn block_letter(&mut self, text: &Letters, width: f32, face: Face, at: (f32, f32)) -> Letter;

    /// `range`가 놓인 자리를 `out`에 더한다. 쓰는 방향이 섞이면 한 줄에 여럿일 수 있다.
    fn block_spots(&mut self, text: &Letters, width: f32, face: Face, range: Range<usize>, out: &mut Vec<Spot>);
}

/// 그린 것을 옮기고 키우고 흐리게 하는 방법.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    /// 크기를 바꿀 때 움직이지 않는 자리.
    pub pivot: (f32, f32),
    pub alpha: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, scale: 1.0, pivot: (0.0, 0.0), alpha: 1.0 }
    }
}

/// 따로 그려 두고 자리만 바꾸는 것의 이름.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LayerId(pub u32);

/// 그리는 곳. 좌표는 지금 그리는 것의 왼쪽 위에서 잰다.
pub trait Painter {
    fn fill(&mut self, rect: Rect, radius: f32, color: Color);

    /// 그림자가 있는 면.
    fn raised(&mut self, rect: Rect, radius: f32, color: Color, shadow: Shadow);

    /// 색이 이어지며 바뀌는 면. `across`면 왼쪽에서 오른쪽으로, 아니면 위에서 아래로 바뀐다.
    fn shade(&mut self, rect: Rect, across: bool, from: Color, to: Color);

    /// 24 x 24로 그린 아이콘을 `center`에 `size` 크기로 그린다. `turn`은 시계 방향으로 돌린 정도(도).
    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, turn: f32, color: Color);

    /// `text`의 `range`를 한 줄로 그린다. `range` 밖의 글자도 모양을 정하는 데 쓴다. [`Letters::runs`]의 조각마다 그 방향으로
    /// 그려야 한다.
    fn glyphs(&mut self, text: &Letters, range: Range<usize>, left: f32, baseline: f32, face: Face, color: Color);

    /// 시스템이 줄을 나눠 그리는 글. `at`은 왼쪽 위다. `tints`는 글 전체를 앞에서부터 겹치지 않게 나눈다.
    fn block(&mut self, text: &Letters, width: f32, at: (f32, f32), face: Face, tints: &[Tint]);

    /// `draw`가 그린 것에 `pose`를 적용한다. `clip`은 `pose`를 적용하기 전의 자리다.
    fn posed(&mut self, pose: Pose, clip: Option<Rect>, draw: &mut dyn FnMut(&mut dyn Painter));

    /// 이 자리에 다른 층을 놓는다.
    fn layer(&mut self, id: LayerId);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_to_left_text_is_left_to_the_system() {
        for (text, expected) in
            [("오늘 회의는", false), ("今日は", false), ("café 😀", false), ("مرحبا", true), ("שלום", true)]
        {
            assert_eq!(Letters::from(text).by_system(), expected, "{text}");
        }
    }

    #[test]
    fn copies_keep_their_number() {
        let text = Letters::from("네");
        assert_eq!(text.clone().id(), text.id());
        assert_ne!(Letters::from("네").id(), text.id());
    }
}
