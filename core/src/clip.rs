//! 복사한 것을 입력란에 넣는 방법과, 붙여넣기 전에 보여 줄 글을 정한다. 방법은 종류만 보고 정한다.

use crate::screenshot::accepts;

/// 복사한 것을 입력란에 넣는 방법.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paste {
    /// 앱에 붙여넣기를 시킨다. 길게 눌러 나오는 앱의 메뉴에서 누른 것과 같다.
    App,
    /// 그림을 넘긴다. 입력란이 그 종류를 받는다고 알렸다.
    Image,
    /// 그림이지만 입력란이 받는다고 알리지 않았다. 앱의 메뉴로만 받는 앱이 있으므로 앱에 붙여넣기를 시켜 본다. 받지 않는 앱에서는 아무
    /// 일도 일어나지 않고, 받았는지 알 수 없다.
    Try,
}

/// 붙여넣을 입력란.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place<'a> {
    /// 글 말고 받는다고 알린 종류(`EditorInfo.contentMimeTypes`).
    pub accepted: &'a [String],
    /// 그림이 들어갈 리 없는 곳인지 여부. 검색어, 주소, 숫자, 비밀번호를 적는 칸과 이 앱의 칸이다.
    pub plain: bool,
    /// 고른 글이 있는지 여부. 그림을 받지 않는 앱에 붙여넣기를 시키면 고른 글만 지워진다.
    pub selected: bool,
}

impl Paste {
    /// `kinds`는 복사한 것의 종류(`ClipDescription`). 붙여넣을 수 없으면 `None`이다.
    pub fn of(kinds: &[String], place: Place) -> Option<Self> {
        let Place { accepted, plain, selected } = place;
        let has = |kind: &str| kinds.iter().any(|own| own.eq_ignore_ascii_case(kind));
        if has("text/plain") || has("text/html") {
            // 그림이 함께 있어도 무엇을 넣을지는 앱이 정한다.
            return Some(Self::App);
        }
        let takes_images = accepted.iter().any(|kind| is_image(kind) || kind == "*/*");
        if kinds.iter().any(|kind| fits(accepted, kind)) {
            return Some(Self::Image);
        }
        if has("text/uri-list") {
            // 주소만 있고 무엇의 주소인지 적지 않았다. 누를 때 알아본다.
            return Some(if takes_images { Self::Image } else { Self::App });
        }
        let tries = kinds.iter().any(|kind| is_image(kind)) && !takes_images && !plain && !selected;
        tries.then_some(Self::Try)
    }
}

/// 입력란이 이 그림을 받는지 여부. 어떤 그림인지 적지 않은 `image/*`는 누를 때 알아본다.
fn fits(accepted: &[String], kind: &str) -> bool {
    is_image(kind)
        && (accepts(accepted, kind) || kind.ends_with("/*") && accepted.iter().any(|own| is_image(own) || own == "*/*"))
}

/// 주소만 있고 무엇의 주소인지 적지 않았는지 여부.
pub fn is_address(kinds: &[String]) -> bool {
    !kinds.is_empty() && kinds.iter().all(|kind| kind.eq_ignore_ascii_case("text/uri-list"))
}

/// 앱에 붙여넣기를 시키면 고른 글만 지워질 수 있는지 여부. `scheme`은 주소의 종류다. 이런 주소의 내용을 글로 읽지 못하면 앱은 빈 글을
/// 넣는다. 글 파일이라고 답하면서 글로는 내주지 않는 앱이 많아(`ContentProvider.getStreamTypes`), 내용의 종류로는 가릴 수 없다.
pub fn erases(scheme: &str) -> bool {
    ["content", "file", "android.resource"].contains(&scheme)
}

pub fn is_image(kind: &str) -> bool {
    kind.get(..6).is_some_and(|group| group.eq_ignore_ascii_case("image/"))
}

/// 그림을 넘길 때 적을 종류. `kinds`는 복사한 것의 종류, `own`은 그림을 가진 앱이 답한 종류다. 받지 않는 그림이면 `None`이다.
pub fn image_kind(kinds: &[String], own: Option<&str>, accepted: &[String]) -> Option<String> {
    let listed = kinds.iter().map(String::as_str).filter(|kind| !kind.ends_with("/*"));
    listed.chain(own).find(|kind| is_image(kind) && accepts(accepted, kind)).map(str::to_owned)
}

/// 미리 보일 글을 만들 때 읽는 앞부분의 길이(UTF-16). 한 줄에 들어가고 남는다. 긴 글을 모두 읽지 않게 한다.
pub const HEAD: usize = 200;

/// 붙여넣기 버튼에 보일 글. 화면에 있는 동안에만 두고, 저장하거나 로그에 적지 않는다.
#[derive(Clone, PartialEq, Eq)]
pub enum Preview {
    /// 앞부분을 한 줄로 줄인 글.
    Line(String),
    /// 복사한 앱이 민감하다고 표시했다. 읽지도 않는다.
    Hidden,
    /// 복사한 것이 아니라, 누르면 입력란의 `from`을 `to`로 바꾼다.
    Swap { from: String, to: String },
}

/// 로그에 내용이 섞이지 않게 한다.
impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::Line(_) => "Line",
            Self::Hidden => "Hidden",
            Self::Swap { .. } => "Swap",
        })
    }
}

impl Preview {
    /// 글의 앞부분에서 만든다. 줄바꿈과 이어진 빈칸은 한 칸으로 줄인다. 보일 글자가 없으면 `None`이다.
    pub fn of(head: &str) -> Option<Self> {
        // 보이지 않는 글자는 폭만 차지하거나 글의 방향을 뒤집는다. 이모지를 잇는 글자는 남긴다.
        let hides = |c: char| {
            c.is_control() && !c.is_whitespace()
                || matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{fffc}')
        };
        let shown: String = head.chars().filter(|&c| !hides(c)).collect();
        let line = shown.split_whitespace().collect::<Vec<_>>().join(" ");
        (!line.is_empty()).then_some(Self::Line(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(kinds: &[&str]) -> Vec<String> {
        kinds.iter().map(|&kind| kind.to_owned()).collect()
    }

    fn of(kinds: &[&str], accepted: &[&str]) -> Option<Paste> {
        Paste::of(&list(kinds), Place { accepted: &list(accepted), ..Place::default() })
    }

    #[test]
    fn an_image_goes_to_a_field_that_names_it() {
        for accepted in [&["image/*"][..], &["image/png", "image/gif"], &["*/*"]] {
            assert_eq!(of(&["image/png"], accepted), Some(Paste::Image), "{accepted:?}");
            // 종류를 다 적지 않은 것은 누를 때 알아본다.
            assert_eq!(of(&["image/*"], accepted), Some(Paste::Image), "{accepted:?}");
            assert_eq!(of(&["text/uri-list"], accepted), Some(Paste::Image), "{accepted:?}");
        }
        // 받는 그림을 적었고, 복사한 것은 거기에 없다.
        assert_eq!(of(&["image/jpeg"], &["image/png"]), None);
    }

    #[test]
    fn an_app_that_names_nothing_is_asked_to_paste() {
        assert_eq!(of(&["image/png"], &[]), Some(Paste::Try));
        assert_eq!(of(&["image/*"], &["video/*"]), Some(Paste::Try));
        assert_eq!(of(&["text/uri-list"], &[]), Some(Paste::App));
        assert_eq!(of(&["video/mp4"], &[]), None);
        assert_eq!(of(&[], &[]), None);
        let kinds = list(&["image/png"]);
        assert_eq!(Paste::of(&kinds, Place { plain: true, ..Place::default() }), None);
        assert_eq!(Paste::of(&kinds, Place { selected: true, ..Place::default() }), None);
    }

    #[test]
    fn an_address_is_looked_up_when_it_says_nothing_else() {
        assert!(is_address(&list(&["text/uri-list"])));
        assert!(!is_address(&list(&["text/uri-list", "image/png"])) && !is_address(&list(&["text/plain"])));
        assert!(!is_address(&[]));
        assert!(is_image("IMAGE/png") && !is_image("image") && !is_image("text/plain") && !is_image("그림/png"));
    }

    #[test]
    fn chosen_text_is_not_replaced_with_nothing() {
        for scheme in ["content", "file", "android.resource"] {
            assert!(erases(scheme), "{scheme}");
        }
        assert!(!erases("https") && !erases(""));
    }

    #[test]
    fn text_is_pasted_by_the_app() {
        for kinds in [&["text/plain"][..], &["text/html"], &["image/png", "text/plain"], &["TEXT/HTML", "image/png"]] {
            for accepted in [&[][..], &["image/*"]] {
                assert_eq!(of(kinds, accepted), Some(Paste::App), "{kinds:?} {accepted:?}");
            }
            assert_eq!(Paste::of(&list(kinds), Place { plain: true, ..Place::default() }), Some(Paste::App));
        }
    }

    #[test]
    fn the_kind_is_asked_only_when_it_is_not_written() {
        let kind = |kinds: &[&str], own, accepted: &[&str]| image_kind(&list(kinds), own, &list(accepted));
        assert_eq!(kind(&["image/png"], None, &["image/*"]).as_deref(), Some("image/png"));
        assert_eq!(kind(&["image/*"], Some("image/jpeg"), &["image/*"]).as_deref(), Some("image/jpeg"));
        assert_eq!(kind(&["text/uri-list"], Some("image/png"), &["image/png"]).as_deref(), Some("image/png"));
        assert_eq!(kind(&["text/uri-list"], Some("application/pdf"), &["*/*"]), None);
        assert_eq!(kind(&["image/*"], Some("image/jpeg"), &["image/png"]), None);
        assert_eq!(kind(&["image/*"], None, &["image/*"]), None);
    }

    #[test]
    fn a_preview_is_one_line_without_what_cannot_be_seen() {
        let line = |head: &str| match Preview::of(head) {
            Some(Preview::Line(line)) => Some(line),
            _ => None,
        };
        assert_eq!(line("  내일은\r\n\n\t10시에   만나요\n").as_deref(), Some("내일은 10시에 만나요"));
        assert_eq!(line("\u{202e}abc\u{202c}\u{200b}\u{0} 가").as_deref(), Some("abc 가"));
        assert_eq!(line("👨\u{200d}👩\u{200d}👧 가족").as_deref(), Some("👨\u{200d}👩\u{200d}👧 가족"));
        for empty in ["", " \n\t ", "\u{200b}\u{feff}"] {
            assert_eq!(line(empty), None);
        }
    }

    #[test]
    fn a_preview_never_reaches_the_log() {
        assert_eq!(format!("{:?} {:?}", Preview::of("비밀"), Preview::Hidden), "Some(Line) Hidden");
    }
}
