//! 디자인의 값. 앱의 화면과 음성 키보드가 함께 쓴다.
//!
//! 색, 글자, 간격, 모서리, 크기는 여기에서만 정하고, 움직임은 [`crate::spring`]에서 정한다. 언제 어느 것을 쓰는지는
//! `docs/standards/design.md`에 있다. 길이의 단위는 dp, 글자의 크기는 sp다.

use crate::keyboard::paint::Color;

// 색 ------------------------------------------------------------------------

/// 두 모드에서 같은 색. 스위치와 슬라이더의 손잡이, 색을 밝히거나 어둡게 섞을 때만 쓴다.
pub const WHITE: Color = Color(0xffff_ffff);
pub const BLACK: Color = Color(0xff00_0000);

/// 앱의 색. 쓰임새는 `docs/standards/design.md`의 "색"에 있고, 새 값을 더하기 전에 있는 것에서 찾는다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub canvas: Color,
    pub surface: Color,
    pub raised: Color,
    pub fill: Color,
    /// 다른 사람의 말풍선. 사용자의 말풍선은 `accent_soft`다.
    pub bubble: Color,
    pub line: Color,
    pub ink: Color,
    pub ink_2: Color,
    pub ink_3: Color,
    pub on_ink: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub danger: Color,
    pub pill: Color,
    pub pill_fill: Color,
    pub on_pill: Color,
    pub on_pill_2: Color,
    pub scrim: Color,
    pub shadow: Shadow,
    /// 순서를 바꾸지 않는다. 밝기를 번갈아 두어, 이웃한 바탕끼리 색각 이상에서도 구별된다.
    pub speakers: [Tone; 8],
}

/// 사람을 나타내는 원의 바탕과, 그 위에 적는 글자의 색.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tone {
    pub back: Color,
    pub ink: Color,
}

impl Colors {
    /// 면을 두르는 선이 없는 그림자. 다른 앱의 위에 뜨는 것에는 선을 두르지 않는다.
    pub const fn shadow_only(&self) -> Shadow {
        Shadow { edge: Color(0), ..self.shadow }
    }

    pub const LIGHT: Self = Self {
        canvas: Color(0xffff_ffff),
        surface: Color(0xfff6_f6f8),
        raised: Color(0xffff_ffff),
        fill: Color(0xffe8_e9ed),
        bubble: Color(0xfff1_f2f5),
        line: Color(0xffec_ecf0),
        ink: Color(0xff11_1318),
        ink_2: Color(0xff5b_606b),
        ink_3: Color(0xff68_6e7a),
        on_ink: Color(0xffff_ffff),
        accent: Color(0xff35_56f2),
        accent_soft: Color(0xffea_eeff),
        danger: Color(0xffc9_3434),
        pill: Color(0xff11_1318),
        pill_fill: Color(0xff2a_2d35),
        on_pill: Color(0xffff_ffff),
        on_pill_2: Color(0xff9e_a3af),
        scrim: Color(0x5c0a_0b0e),
        shadow: Shadow { drop: 8.0, blur: 28.0, color: Color(0x1a11_1318), edge: Color(0) },
        speakers: [
            Tone { back: Color(0xffcf_f7eb), ink: Color(0xff00_5545) },
            Tone { back: Color(0xffff_d1bf), ink: Color(0xff7a_2a01) },
            Tone { back: Color(0xffef_e9fe), ink: Color(0xff53_347e) },
            Tone { back: Color(0xffff_cbe2), ink: Color(0xff74_2651) },
            Tone { back: Color(0xffdb_f1fe), ink: Color(0xff02_4e6e) },
            Tone { back: Color(0xffd0_e5b7), ink: Color(0xff37_5101) },
            Tone { back: Color(0xfffe_e9ce), ink: Color(0xff62_4001) },
            Tone { back: Color(0xfffe_cfce), ink: Color(0xff7b_252b) },
        ],
    };

    pub const DARK: Self = Self {
        canvas: Color(0xff00_0000),
        surface: Color(0xff13_1417),
        raised: Color(0xff1a_1b1f),
        fill: Color(0xff26_282e),
        bubble: Color(0xff1a_1c20),
        line: Color(0xff21_2328),
        ink: Color(0xfff3_f4f6),
        ink_2: Color(0xffa3_a8b3),
        ink_3: Color(0xff7f_8591),
        on_ink: Color(0xff0c_0d10),
        accent: Color(0xff83_98ff),
        accent_soft: Color(0xff1b_2140),
        danger: Color(0xffff_7b78),
        pill: Color(0xff1f_2126),
        pill_fill: Color(0xff32_353d),
        on_pill: Color(0xfff3_f4f6),
        on_pill_2: Color(0xff9e_a3af),
        scrim: Color(0x9900_0000),
        shadow: Shadow { drop: 12.0, blur: 32.0, color: Color(0x9900_0000), edge: Color(0xff26_282e) },
        speakers: [
            Tone { back: Color(0xff05_392f), ink: Color(0xffb0_f1df) },
            Tone { back: Color(0xff61_3e30), ink: Color(0xfffe_d8c9) },
            Tone { back: Color(0xff35_2a48), ink: Color(0xffe6_dafe) },
            Tone { back: Color(0xff5e_3b4c), ink: Color(0xffff_d3e6) },
            Tone { back: Color(0xff0e_3448), ink: Color(0xffc2_e7fe) },
            Tone { back: Color(0xff3f_4d2d), ink: Color(0xffd4_ebb9) },
            Tone { back: Color(0xff40_2c0c), ink: Color(0xfffd_dbae) },
            Tone { back: Color(0xff62_3b3b), ink: Color(0xffff_d6d5) },
        ],
    };
}

/// 떠 있는 면의 그림자. 길이의 단위는 dp라서 그릴 때 화면의 배율을 곱한다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// 아래로 내린 거리.
    pub drop: f32,
    /// 흐린 폭. CSS의 `box-shadow`에 적는 값이다.
    pub blur: f32,
    pub color: Color,
    /// 면을 두르는 1 dp의 선. 어두운 바탕에서는 그림자가 보이지 않아 선으로 구별한다.
    pub edge: Color,
}

impl Shadow {
    /// 스위치와 슬라이더의 손잡이의 그림자. 두 모드에서 같다.
    pub const SWITCH: Self = Self { drop: 1.0, blur: 3.0, color: Color(0x3d00_0000), edge: Color(0) };
    pub const SLIDER: Self = Self { drop: 1.0, blur: 4.0, color: Color(0x5200_0000), edge: Color(0) };
}

/// 음성 키보드의 색. [`Colors`]와 이름이 같으면 값도 같다. 다른 것은 아래에 까닭을 적은 것뿐이다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    /// 판의 바탕. 키가 테두리 없이 바탕과의 차이로만 보여야 하므로 앱의 `canvas`보다 키에서 멀다.
    pub canvas: Color,
    /// 글자를 넣는 키와 떠 있는 것의 면. 앱의 `raised`에 해당한다. 어두운 모드에서는 바탕과 더 멀어지게 밝다.
    pub key: Color,
    /// 지우기나 판 전환처럼 글자를 넣지 않는 키의 면. 바탕보다도 키보다도 어두워야 셋이 구별된다.
    pub fill: Color,
    /// 누른 키. 앱은 누른 것을 줄여서 보여 주지만, 키는 손가락에 가려 색으로도 알려야 한다.
    pub press: Color,
    pub ink: Color,
    pub ink_2: Color,
    /// 키에 작게 적는 것. 어두운 모드의 키는 앱의 바탕보다 밝아, 앱의 값으로는 명암비가 3.7이다.
    pub ink_3: Color,
    pub on_ink: Color,
    pub accent: Color,
    /// 알리는 글을 담는 면. 어두운 모드에서는 바탕이 앱보다 밝으므로 그만큼 더 밝다.
    pub pill: Color,
    pub pill_fill: Color,
    pub on_pill: Color,
    pub on_pill_2: Color,
    /// 뒤의 앱 위에 띄운 것의 그림자.
    pub shadow: Color,
}

impl Theme {
    pub const LIGHT: Self = Self {
        canvas: Color(0xffed_eef2),
        fill: Color(0xffdc_dee5),
        press: Color(0xffcd_d0d9),
        ..Self::of(Colors::LIGHT)
    };

    pub const DARK: Self = Self {
        canvas: Color(0xff13_1417),
        key: Color(0xff2b_2d34),
        fill: Color(0xff1f_2126),
        press: Color(0xff43_4650),
        ink_3: Color(0xff8a_909c),
        pill: Color(0xff26_282e),
        pill_fill: Color(0xff3a_3d46),
        ..Self::of(Colors::DARK)
    };

    /// 앱의 색을 그대로 쓴 것.
    const fn of(colors: Colors) -> Self {
        let Colors {
            canvas, raised, fill, ink, ink_2, ink_3, on_ink, accent, pill, pill_fill, on_pill, on_pill_2, ..
        } = colors;
        let shadow = BLACK;
        let (key, press) = (raised, fill);
        Self {
            canvas,
            key,
            fill,
            press,
            ink,
            ink_2,
            ink_3,
            on_ink,
            accent,
            pill,
            pill_fill,
            on_pill,
            on_pill_2,
            shadow,
        }
    }
}

// 글자 ----------------------------------------------------------------------

/// 글의 쓰임새. 크기를 정한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    Display,
    Title,
    Head,
    Body,
    Label,
    Caption,
    /// 받아쓴 글.
    Prose,
}

/// [`Style`]의 값. 크기와 줄 높이는 글자 크기 설정이 보통일 때의 sp, 자간은 글자 크기에 대한 비율이다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub size: f32,
    pub line: f32,
    pub weight: u16,
    pub spacing: f32,
}

impl Style {
    pub const ALL: [Self; 7] =
        [Self::Display, Self::Title, Self::Head, Self::Body, Self::Label, Self::Caption, Self::Prose];

    pub const fn value(self) -> Type {
        let (size, line, weight, spacing) = match self {
            Self::Display => (44.0, 52.0, 700, LARGE_SPACING),
            Self::Title => (28.0, 36.0, 700, LARGE_SPACING),
            Self::Head => (17.0, 24.0, 600, 0.0),
            Self::Body => (16.0, 24.0, 400, 0.0),
            Self::Label => (14.0, 20.0, 500, 0.0),
            Self::Caption => (12.0, 16.0, 500, 0.0),
            Self::Prose => (20.0, 32.0, 500, 0.0),
        };
        Type { size, line, weight, spacing }
    }
}

/// 큰 글의 글자 사이(글자의 크기에 대한 비율). 작은 글은 글꼴이 정한 그대로 둔다. 좁히면 "ri", "tt"처럼 원래 가까운 글자가 붙어 보인다.
const LARGE_SPACING: f32 = -0.02;

/// 밑선에서 글자의 가운데까지의 높이(글자의 크기에 대한 비율). 앱에 담은 글꼴에서 한글, 숫자, 로마자의 대문자가 모든 굵기에서 0.353~0.363이다.
pub const MIDDLE: f32 = 0.36;

// 간격과 모서리 ---------------------------------------------------------------

/// 간격. 이름의 수에 4를 곱한 값이다. 이것과 [`HAIR`], [`TIGHT`]만 쓴다.
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S5: f32 = 20.0;
pub const S6: f32 = 24.0;
pub const S8: f32 = 32.0;
pub const S10: f32 = 40.0;

/// 선의 굵기.
pub const HAIR: f32 = 1.0;
/// 글자나 그림의 바로 곁. 눈으로 가운데를 맞출 때도 쓴다.
pub const TIGHT: f32 = 2.0;

/// 모서리. 묶음과 떠 있는 카드에 `M`, 창에 `L`, 키와 그 안의 것에 `S`를 쓴다. 누르는 것은 높이의 절반으로 둥글린다.
pub const ROUND_S: f32 = 12.0;
pub const ROUND_M: f32 = 20.0;
pub const ROUND_L: f32 = 28.0;

// 크기 ----------------------------------------------------------------------

/// 누를 수 있는 것의 가장 작은 높이와 폭.
pub const REACH: f32 = 44.0;

/// 앱의 화면에서 눌리는 가장 작은 높이와 폭. 이보다 작은 것은 가장자리를 조금 벗어나 눌러도 눌린다.
pub const PRESS: f32 = 48.0;

/// 크게 눌러야 하는 버튼과 입력란의 높이, 목록과 설정의 줄의 높이. 글자가 커지면 더 높아진다.
pub const TALL_BUTTON: f32 = 48.0;
pub const TALL_ROW: f32 = 56.0;

/// 사람을 나타내는 원의 지름. 이름의 옆, 말풍선의 옆, 사람을 늘어놓는 줄에 쓴다. 글자가 커지면 함께 커진다.
pub const PERSON_S: f32 = S6;
pub const PERSON_M: f32 = 36.0;
pub const PERSON_L: f32 = 48.0;

// 화면의 폭 ------------------------------------------------------------------

/// 짧은 변이 이보다 길면 큰 화면으로 본다. Android가 태블릿을 나누는 기준과 같다.
pub const LARGE: f32 = 600.0;
/// 화면의 폭이 이보다 넓으면 막대를 왼쪽에 붙인다.
pub const WIDE: f32 = 800.0;

/// 막대의 두께. 아래에 떠 있을 때의 높이와 왼쪽에 붙었을 때의 폭이다.
pub const BAR: f32 = 64.0;
pub const RAIL: f32 = 88.0;

/// 글의 옆에 나란히 놓는 목록의 폭과, 그 글의 가장 좁은 폭. 둘이 들어가지 않으면 하나만 보인다.
pub const LIST: f32 = 360.0;
pub const BESIDE_LIST: f32 = 380.0;

/// 나란히 놓는 두 열의 가장 좁은 폭. 받아쓴 글의 글자 크기에 대한 배수이고, 둘이 들어가지 않으면 한 열로 놓는다.
pub const COLUMN: f32 = 17.0;

/// 넓은 화면에서도 이보다 넓어지지 않는 폭. 페이지의 내용은 받아쓴 글의 글자 크기에 대한 배수로 한 줄에 한글이 40자쯤 들어가고, 나머지는 패널, 아래의 막대, 알림, 대화 상자의 폭이다.
pub const MEASURE: f32 = 31.0;
pub const MOST_PANEL: f32 = 560.0;
pub const MOST_BAR: f32 = 480.0;
pub const MOST_NOTICE: f32 = 440.0;
pub const MOST_DIALOG: f32 = 400.0;

// 그림 ----------------------------------------------------------------------

/// 그림의 크기. 글 옆의 것, 버튼의 것, 키와 막대의 것이다.
pub const ICON_S: f32 = 18.0;
pub const ICON_M: f32 = 22.0;
pub const ICON_L: f32 = 24.0;
/// 마이크처럼 화면에서 하나뿐인 큰 버튼의 그림.
pub const ICON_XL: f32 = 36.0;
/// 키보드처럼 납작한 그림. 크게 그려야 다른 그림과 같은 크기로 보인다.
pub const ICON_FLAT: f32 = 26.0;

// 자판 ----------------------------------------------------------------------

/// 키에 적는 글자의 크기(sp). 나머지는 이것과 견줘 정한다.
pub const LETTER: f32 = 21.0;

/// 이모지의 크기(dp). 글자처럼 커지지 않는다.
pub const EMOJI: f32 = 26.0;

/// 큰 화면의 자판에서 휴대폰보다 키우는 배율. 글자, 낱말, 그림, 길게 누르는 글자다.
pub const LARGE_LETTERS: f32 = 1.035;
pub const LARGE_WORDS: f32 = 1.34;
pub const LARGE_ICONS: f32 = 1.2;
pub const LARGE_HINTS: f32 = 1.43;

/// 글자의 크기에 대한 획의 굵기. 넓은 자판의 그림은 이 굵기로 그어 글자와 같은 무게로 보인다.
pub const STEM: f32 = 0.08;

/// 글자의 크기에 대한 비율이 이보다 작은 낱말은 중간 굵기로 적는다. 획이 글자와 비슷해진다.
pub const SMALL_WORD: f32 = 0.8;
