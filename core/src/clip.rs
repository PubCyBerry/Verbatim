//! 복사한 것을 입력란에 넣는 방법을 정한다. 종류만 보고 내용은 보지 않는다.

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

/// 앱에 붙여넣기를 시키면 고른 글만 지워지는지 여부. 앱은 `content` 주소의 내용이 글이 아니면 빈 글로 바꿔 넣는다. `scheme`은 주소의
/// 종류, `own`은 주소의 앱이 답한 내용의 종류다.
pub fn erases(scheme: &str, own: Option<&str>) -> bool {
    let is_text = own.and_then(|kind| kind.get(..5)).is_some_and(|group| group.eq_ignore_ascii_case("text/"));
    ["content", "file", "android.resource"].contains(&scheme) && !is_text
}

pub fn is_image(kind: &str) -> bool {
    kind.get(..6).is_some_and(|group| group.eq_ignore_ascii_case("image/"))
}

/// 그림을 넘길 때 적을 종류. `kinds`는 복사한 것의 종류, `own`은 그림을 가진 앱이 답한 종류다. 받지 않는 그림이면 `None`이다.
pub fn image_kind(kinds: &[String], own: Option<&str>, accepted: &[String]) -> Option<String> {
    let listed = kinds.iter().map(String::as_str).filter(|kind| !kind.ends_with("/*"));
    listed.chain(own).find(|kind| is_image(kind) && accepts(accepted, kind)).map(str::to_owned)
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
        for own in [Some("application/pdf"), Some("image/png"), None] {
            assert!(erases("content", own), "{own:?}");
            assert!(!erases("https", own), "{own:?}");
        }
        assert!(!erases("content", Some("text/csv")) && !erases("", None));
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
}
