//! 커서가 화면의 어디에 있는지.
//!
//! 웹페이지에서는 다른 칸으로 옮겨도, 스크립트가 같은 칸을 다시 열어도 똑같이 같은 칸을 다시 연 것으로 알린다. 번호와 안내 글도 같다. 말한 글이
//! 아직 보이지 않으면 글로도 가릴 수 없으므로 커서의 자리로 가린다.

use super::sending::is_enter;
use crate::keys::Action;

/// 답하는 앱에서 커서의 자리나 다시 열린 칸을 더 기다리는 시간(ms).
pub const PLACING: u64 = 500;

/// 화면에서 커서가 있는 자리(px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    x: f32,
    top: f32,
    height: f32,
}

impl Caret {
    /// 커서가 화면에 없어 자리를 모르면 `None`이다.
    pub fn new(x: f32, top: f32, bottom: f32) -> Option<Self> {
        let height = bottom - top;
        (x.is_finite() && top.is_finite() && height.is_finite() && height > 0.0).then_some(Self { x, top, height })
    }

    /// 커서의 위 끝과 아래 끝.
    pub fn rows(self) -> (f32, f32) {
        (self.top, self.top + self.height)
    }

    /// 같은 칸의 커서인지 여부. 나란히 놓인 칸은 높이가 같으므로 가로도 본다.
    pub fn is_same(self, other: Self) -> bool {
        let near = self.height.min(other.height) / 2.0;
        (self.x - other.x).abs() < near && (self.top - other.top).abs() < near
    }

    /// 여기까지 있던 글을 비웠을 때 커서가 갈 수 있는 자리인지 여부. 높이는 그대로이고 오른쪽으로는 가지 않는다.
    fn clears_to(self, other: Self) -> bool {
        let near = self.height.min(other.height) / 2.0;
        (self.top - other.top).abs() < near && other.x < self.x + near
    }

    /// 빈 칸의 자리. 앞서 안 자리 `home`에서 오른쪽으로 갔으면, 글이 들어갔다는 것보다 자리가 먼저 온 것이므로 앞의 것을 쓴다.
    pub fn or_home(self, home: Option<Self>) -> Self {
        home.filter(|home| self.clears_to(*home) && !self.is_same(*home)).unwrap_or(self)
    }
}

/// 받아쓰던 칸을 알아볼 표시. 말한 글이 보이기 전의 커서 자리와, 칸에 있던 글 전체다.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub caret: Caret,
    /// 읽지 못했으면 비어 있다.
    pub text: String,
}

impl Spot {
    /// 다시 열린 칸이 이 칸인지 여부. `text`는 다시 열린 칸의 글 전체이고, 자리가 다를 때만 읽는다.
    ///
    /// 스크립트가 칸을 새로 만들어 끼우면 커서가 글의 처음이나 끝으로 가고, 페이지에 줄이 끼어들면 칸이 밀린다. 글이 그대로면 같은 칸이다.
    /// 빈 칸은 글로 가릴 수 없다.
    pub fn is_same<E>(&self, caret: Caret, text: impl FnOnce() -> Result<Option<String>, E>) -> Result<bool, E> {
        if self.caret.is_same(caret) {
            return Ok(true);
        }
        Ok(!self.text.is_empty() && text()?.is_some_and(|text| text == self.text))
    }

    /// 비어 있는 채로 다시 열린 칸이, 글을 보내고 비운 이 칸인지 여부. `home`은 이 칸이 비어 있을 때의 자리다.
    ///
    /// 그 자리를 모르면 엔터를 친 직후(`sent`)에만, 글을 비워 갈 수 있는 자리인지 본다.
    pub fn is_cleared(&self, caret: Caret, home: Option<Caret>, sent: bool) -> bool {
        home.map_or(sent && self.caret.clears_to(caret), |home| home.is_same(caret))
    }
}

/// 친 것이 커서를 옮겨 앞서 안 자리가 맞지 않게 되는지 여부. `hears`는 듣는 중인지 여부다.
///
/// 듣지 않는 동안 친 엔터는 앞의 자리를 남긴다. 멈춘 앱에서는 새 자리가 오지 않는다.
pub fn moves(action: &Action, hears: bool) -> bool {
    *action != Action::Finish && (hears || !is_enter(action))
}

/// 친 글자만큼 커서가 옮겨 갔으므로 앞의 자리를 잊는다. 그 자리와 견주면 같은 칸도 다른 칸으로 보인다.
///
/// `placed`는 커서의 자리를 이미 물었는지 여부다. 듣는 동안이면 다시 묻게 한다. 듣지 않는 동안에는 다시 묻지 않아도 새 자리가 온다.
pub fn forget(spot: &mut Option<Spot>, placed: &mut bool, hears: bool) {
    *spot = None;
    *placed &= !hears;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 듣는 동안 글자를 치면 커서의 자리를 다시 묻는다. 묻지 않으면 멈췄다가 다시 열린 웹의 칸을 같은 칸으로 알아보지 못한다.
    #[test]
    fn the_cursor_is_asked_for_again_only_when_typing_while_listening() {
        let (letter, enter) = (Action::Commit('가'.into()), Action::Commit('\n'.into()));
        for (action, hears, known, asked) in [
            (&letter, true, false, false),
            (&enter, true, false, false),
            (&letter, false, false, true),
            (&enter, false, true, true),
            (&Action::Submit, false, true, true),
            (&Action::Finish, true, true, true),
            (&Action::Finish, false, true, true),
        ] {
            let mut spot = Some(Spot { caret: caret(10.0, 335.0), text: String::new() });
            let mut placed = true;
            if moves(action, hears) {
                forget(&mut spot, &mut placed, hears);
            }
            assert_eq!((spot.is_some(), placed), (known, asked), "{action:?} {hears}");
        }
    }

    fn caret(x: f32, top: f32) -> Caret {
        Caret::new(x, top, top + 61.0).unwrap()
    }

    #[test]
    fn a_field_is_told_by_where_its_cursor_is() {
        let first = caret(10.0, 335.0);
        assert!(first.is_same(caret(10.0, 335.0)));
        // 배율을 곱하면서 생기는 오차
        assert!(first.is_same(caret(10.4, 336.0)));
        assert!(!first.is_same(caret(10.0, 545.0)), "아래의 칸");
        assert!(!first.is_same(caret(551.0, 335.0)), "옆의 칸");
    }

    #[test]
    fn a_cursor_off_the_screen_has_no_caret() {
        assert_eq!(Caret::new(f32::NAN, f32::NAN, f32::NAN), None);
        assert_eq!(Caret::new(1.0, 5.0, 5.0), None);
    }

    #[test]
    fn a_cleared_field_is_told_by_where_it_starts() {
        let spot = Spot { caret: caret(300.0, 335.0), text: "보낼 말".to_owned() };
        let (home, beside) = (caret(10.0, 335.0), caret(551.0, 335.0));
        for sent in [false, true] {
            assert!(spot.is_cleared(home, Some(home), sent));
            assert!(!spot.is_cleared(beside, Some(home), sent), "옆의 칸");
            assert!(!spot.is_cleared(caret(10.0, 545.0), Some(home), sent), "아래의 칸");
            // 글이 있는 채로 열린 칸
            assert_eq!(spot.is_cleared(home, None, sent), sent);
        }
        assert!(!spot.is_cleared(caret(10.0, 545.0), None, true));
        assert!(!spot.is_cleared(beside, None, true), "오른쪽의 칸");
        // 글이 들어간 자리는 빈 칸의 자리로 보지 않는다. 칸이 밀렸거나 앞의 자리가 틀렸으면 새 자리를 쓴다.
        assert_eq!(spot.caret.or_home(Some(home)), home);
        assert_eq!(home.or_home(Some(spot.caret)), home);
        assert_eq!(caret(10.0, 545.0).or_home(Some(home)), caret(10.0, 545.0));
        assert_eq!(spot.caret.or_home(None), spot.caret);
    }

    #[test]
    fn a_field_moved_with_its_text_is_the_same_field() {
        let is_same = |was: &str, there: Caret, now: Option<&str>| {
            let spot = Spot { caret: caret(300.0, 335.0), text: was.to_owned() };
            spot.is_same::<()>(there, || Ok(now.map(str::to_owned))).unwrap()
        };
        // 커서가 글의 처음으로 갔거나, 칸이 밀렸다.
        assert!(is_same("앞말", caret(10.0, 335.0), Some("앞말")));
        assert!(is_same("앞말", caret(300.0, 495.0), Some("앞말")));
        assert!(!is_same("앞말", caret(10.0, 545.0), Some("다른 글")));
        assert!(!is_same("앞말", caret(10.0, 545.0), None), "읽지 못함");
        assert!(!is_same("", caret(300.0, 545.0), Some("")), "빈 칸");
    }

    #[test]
    fn the_text_is_not_read_when_the_place_is_the_same() {
        let spot = Spot { caret: caret(10.0, 335.0), text: "앞말".to_owned() };
        assert_eq!(spot.is_same(caret(10.0, 335.0), || Err(())), Ok(true));
    }
}
