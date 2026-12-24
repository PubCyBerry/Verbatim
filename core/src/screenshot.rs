//! 방금 찍은 화면을 클립보드에 넣을지 정한다.
//!
//! 기기의 사진 목록에는 카메라로 찍은 사진과 받은 그림도 함께 있다. 파일의 이름은 받은 그림도 같을 수 있으므로 폴더만 본다. 그림은
//! 고른 것을 버튼에 작게 보여 줄 때만 연다.

/// 이보다 오래된 화면은 넣지 않는다. 키보드의 프로세스가 끝나 있던 동안 찍은 것도 키보드를 열면 넣지만, 찍은 것을 잊을 만큼 지나면
/// 클립보드를 바꾸지 않는다.
pub const RECENT_SECONDS: u64 = 300;

/// 사진을 볼 수 있게 허용해 달라고 묻는 까닭.
pub const ASK_FOR_IMAGES: &str = "모든 사진을 허용해야 찍은 화면을 알아차립니다. 다른 사진은 열지 않습니다.";

/// 스크린샷을 넣는 설정의 설명. `sees`는 사진을 볼 수 있는지 여부다.
pub const fn describe(sees: bool) -> &'static str {
    if sees {
        "화면을 찍고 바로 붙여넣을 수 있습니다"
    } else {
        "모든 사진을 허용해야 합니다"
    }
}

/// 기기의 사진 목록에 있는 그림 하나.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// 목록에 들어간 차례대로 커진다.
    pub id: i64,
    /// 그림이 있는 폴더. 예: `DCIM/Screenshots/`.
    pub folder: String,
    /// 목록에 들어간 시각(epoch 초).
    pub added: u64,
    /// 아직 다 쓰지 않은 파일인지 여부.
    pub pending: bool,
}

impl Image {
    /// 기기가 찍은 화면인지 여부. 삼성은 `DCIM/Screenshots`, 다른 기기는 `Pictures/Screenshots`에 둔다.
    pub fn is_screenshot(&self) -> bool {
        let folder = self.folder.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
        folder.eq_ignore_ascii_case("Screenshots")
    }
}

/// 이미 있는 그림의 가장 큰 번호. 기능을 켤 때 이 번호까지는 본 것으로 친다. 꺼 둔 동안 찍은 화면은 넣지 않는다.
pub fn newest(images: &[Image]) -> i64 {
    images.iter().map(|image| image.id).max().unwrap_or_default()
}

/// 클립보드에 넣을 그림의 번호. `last`는 앞서 본 그림의 번호, `now`는 지금 시각(epoch 초), `copied`는 클립보드가 마지막으로 바뀐
/// 시각(epoch ms)이고 비어 있으면 0이다.
pub fn choose(images: &[Image], last: i64, now: u64, copied: u64) -> Option<i64> {
    let shot = images.iter().filter(|image| image.is_screenshot() && !image.pending).max_by_key(|image| image.id)?;
    let recent = now.saturating_sub(shot.added) <= RECENT_SECONDS;
    // 찍은 뒤에 다른 것을 복사했으면 그것을 지우지 않는다. 찍은 시각은 초까지만 알 수 있다.
    let newest = copied < (shot.added + 1) * 1000;
    (shot.id > last && recent && newest).then_some(shot.id)
}

/// 입력란이 받는 종류(`EditorInfo.contentMimeTypes`)에 `kind`가 있는지 여부. 예: `image/*`는 `image/png`를 받는다.
pub fn accepts(accepted: &[String], kind: &str) -> bool {
    accepted.iter().any(|pattern| match pattern.strip_suffix("/*") {
        Some("*") => true,
        Some(group) => kind.split('/').next().is_some_and(|own| own.eq_ignore_ascii_case(group)),
        None => pattern.eq_ignore_ascii_case(kind),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn image(id: i64, folder: &str, ago: u64) -> Image {
        Image { id, folder: folder.to_owned(), added: NOW - ago, pending: false }
    }

    #[test]
    fn only_the_folder_for_screenshots_counts() {
        for (folder, expected) in [
            ("DCIM/Screenshots/", true),
            ("Pictures/Screenshots/", true),
            ("Pictures/screenshots", true),
            ("DCIM/Camera/", false),
            ("Pictures/KakaoTalk/", false),
            ("Download/", false),
            ("Pictures/Screenshots/Edited/", false),
            ("Pictures/My Screenshots/", false),
            ("", false),
        ] {
            assert_eq!(image(1, folder, 0).is_screenshot(), expected, "{folder}");
        }
    }

    #[test]
    fn the_newest_one_is_put_once() {
        let images = [image(7, "DCIM/Screenshots/", 2), image(9, "DCIM/Camera/", 1), image(5, "DCIM/Screenshots/", 9)];
        assert_eq!(choose(&images, 0, NOW, 0), Some(7));
        assert_eq!(choose(&images, 5, NOW, 0), Some(7));
        assert_eq!(choose(&images, 7, NOW, 0), None);
        assert_eq!(choose(&images[1..2], 0, NOW, 0), None);
        assert_eq!(choose(&[], 0, NOW, 0), None);
    }

    #[test]
    fn ones_taken_before_it_was_turned_on_are_skipped() {
        let mut images = vec![image(7, "DCIM/Screenshots/", 9), image(8, "DCIM/Camera/", 5)];
        let last = newest(&images);
        assert_eq!((last, newest(&[])), (8, 0));
        assert_eq!(choose(&images, last, NOW, 0), None);
        images.push(image(9, "DCIM/Screenshots/", 1));
        assert_eq!(choose(&images, last, NOW, 0), Some(9));
    }

    #[test]
    fn a_file_still_being_written_waits() {
        let mut images = [image(7, "DCIM/Screenshots/", 0)];
        images[0].pending = true;
        assert_eq!(choose(&images, 0, NOW, 0), None);
        images[0].pending = false;
        assert_eq!(choose(&images, 0, NOW, 0), Some(7));
    }

    #[test]
    fn old_ones_and_ones_followed_by_another_copy_are_left_alone() {
        let shot = |ago| [image(7, "DCIM/Screenshots/", ago)];
        assert_eq!(choose(&shot(RECENT_SECONDS), 0, NOW, 0), Some(7));
        assert_eq!(choose(&shot(RECENT_SECONDS + 1), 0, NOW, 0), None);
        // 10초 전에 찍은 것과, 그보다 먼저, 같은 초에, 나중에 복사한 것.
        for (copied, expected) in [(NOW - 11, Some(7)), (NOW - 10, Some(7)), (NOW - 9, None)] {
            assert_eq!(choose(&shot(10), 0, NOW, copied * 1000), expected);
        }
    }

    #[test]
    fn a_field_accepts_what_it_names() {
        let fields = |kinds: &[&str]| kinds.iter().map(|&kind| kind.to_owned()).collect::<Vec<_>>();
        for (kinds, expected) in [
            (&["image/*"][..], true),
            (&["image/gif", "image/png"], true),
            (&["*/*"], true),
            (&["IMAGE/PNG"], true),
            (&["image/gif"], false),
            (&["video/*"], false),
            (&[], false),
        ] {
            assert_eq!(accepts(&fields(kinds), "image/png"), expected, "{kinds:?}");
        }
    }
}
