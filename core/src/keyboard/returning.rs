//! 마이크를 누르고 앱에서 녹음을 허용한 뒤 돌아오는 입력란.

use super::{Field, Site};

/// 누른 뒤 이 시간(ms) 안에 돌아와야 듣는다. 권한 화면에 오래 머물렀으면 누르지 않은 것 같은데 듣기 시작하므로 놀란다.
const MOST: u64 = 10_000;

/// 녹음을 허용하지 않은 채 누른 마이크.
#[derive(Clone, Debug)]
pub struct Pressed {
    at: u64,
    site: Site,
    hint: String,
}

impl Pressed {
    pub fn new(site: &Site, hint: &str, now: u64) -> Self {
        Self { at: now, site: site.clone(), hint: hint.to_owned() }
    }

    /// 누른 입력란에서 이어서 들을지 여부. 번호를 주지 않는 웹페이지의 다른 칸은 안내 글로 가린다. 비밀번호 칸에서는 누른 칸이어도 듣지
    /// 않는다.
    pub fn is_at(&self, site: &Site, field: Field, hint: &str, now: u64) -> bool {
        !field.password && self.site == *site && self.hint == hint && now.saturating_sub(self.at) < MOST
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listening_goes_on_only_in_the_same_field_and_soon() {
        let site = Site { package: "browser".to_owned(), field_id: 7, input_type: 0x1, secret: false };
        let pressed = Pressed::new(&site, "메시지", 1000);
        // 앱은 다시 보이는 동안 같은 칸을 여러 번 열기도 한다.
        assert!([1000, 3000, 1000 + MOST - 1].iter().all(|now| pressed.is_at(&site, Field::default(), "메시지", *now)));
        assert!(!pressed.is_at(&site, Field::default(), "메시지", 1000 + MOST));
        assert!(!pressed.is_at(&site, Field::default(), "검색", 3000));
        for next in [
            Site { package: "mail".to_owned(), ..site.clone() },
            Site { field_id: 8, ..site.clone() },
            Site { input_type: 0x81, secret: true, ..site.clone() },
        ] {
            assert!(!pressed.is_at(&next, Field::default(), "메시지", 3000), "{next:?}");
        }
        let password = Field { password: true, secret: true, ..Field::default() };
        assert!(!pressed.is_at(&site, password, "메시지", 3000));
    }
}
