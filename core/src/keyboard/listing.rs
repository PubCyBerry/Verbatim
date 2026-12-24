//! 앱이 입력란에 넣은 "- " 목록을 기억한다.
//!
//! 앱이 넣은 목록의 바로 뒤에 이어 말한 글은 새 줄에서 시작한다. 손으로 적은 목록에서는 마지막 항목에 이어 말하려는 것일 수 있어 그대로
//! 잇는다. 입력란의 글만 읽어서는 둘을 구별할 수 없으므로 넣은 목록의 끝부분을 견준다. 저장하지 않는다.

use std::collections::VecDeque;

use super::{
    Around, Site,
    leaving::{SITES, tail},
};
use crate::refine::{ListItem, list_end};

/// 입력란마다 마지막으로 넣은 "- " 목록의 끝부분.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    lists: VecDeque<(Site, String)>,
}

impl Listing {
    /// `site`에 앱이 `text`를 넣는다. "- " 목록으로 끝나지 않으면 기억하지 않는다. 비밀번호처럼 글을 남기면 안 되는 칸도 마찬가지다.
    pub fn put(&mut self, site: &Site, text: &str) {
        if !site.secret && list_end(text) == Some(ListItem::Dashed) {
            self.lists.retain(|(known, _)| known != site);
            self.lists.truncate(SITES - 1);
            self.lists.push_front((site.clone(), tail(text).to_owned()));
        }
    }

    /// `site`에서 읽은 글. 커서가 앱이 넣은 "- " 목록의 바로 뒤에 있으면 그것을 알린다.
    pub fn read(&self, site: &Site, around: Around) -> Around {
        let ours = self.lists.iter().any(|(known, end)| known == site && around.before.ends_with(end.as_str()));
        if ours && around.is_at_end() { Around { item: Some(ListItem::Dashed), ..around } } else { around }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        keyboard::{BEFORE, Edit, Field, Typing},
        state::{Segment, SegmentState},
    };

    const ITEMS: &str = "장보기\n- 우유\n- 빵";

    fn site(package: &str) -> Site {
        Site { package: package.to_owned(), field_id: 1, input_type: 1, secret: false }
    }

    /// `package`의 입력란에 `before|after`가 있을 때 "두 봉지"라고 말해서 넣는 글.
    fn say(listing: &Listing, package: &str, field: &str) -> String {
        let (before, after) = field.split_once('|').unwrap();
        let around = listing.read(&site(package), Around::new(before.to_owned(), after.to_owned()));
        let mut typing = Typing::new(around, Field { lines: true, ..Field::default() }, 0);
        let said = Segment { state: SegmentState::Done, text: "두 봉지".to_owned(), ..Segment::default() };
        let [Edit::Commit(text)] = &typing.update(&said)[..] else { panic!("one text is put") };
        text.clone()
    }

    #[test]
    fn only_a_list_put_by_the_app_is_followed_by_a_new_line() {
        let mut listing = Listing::default();
        assert_eq!(say(&listing, "memo", &format!("{ITEMS}|")), " 두 봉지");
        listing.put(&site("memo"), ITEMS);
        assert_eq!(say(&listing, "memo", &format!("{ITEMS}|")), "\n두 봉지");
        assert_eq!(say(&listing, "memo", &format!("앞의 글\n{ITEMS}|\n뒤의 글")), "\n두 봉지");
        // 같은 줄의 뒤에 글이 있거나, 넣은 뒤에 손으로 고쳤거나, 다른 입력란이다.
        assert_eq!(say(&listing, "memo", &format!("{ITEMS}|과 잼")), " 두 봉지 ");
        assert_eq!(say(&listing, "memo", &format!("{ITEMS} |")), "두 봉지");
        assert_eq!(say(&listing, "memo", &format!("{ITEMS}\n- 달걀|")), " 두 봉지");
        assert_eq!(say(&listing, "memo", &format!("{ITEMS}\n|")), "두 봉지");
        assert_eq!(say(&listing, "chat", &format!("{ITEMS}|")), " 두 봉지");
        // 목록이 아닌 글을 넣어도 앞의 목록은 그대로 기억한다.
        listing.put(&site("memo"), "내일 봐요");
        assert_eq!(say(&listing, "memo", "내일 봐요|"), " 두 봉지");
        assert_eq!(say(&listing, "memo", &format!("{ITEMS}|")), "\n두 봉지");
    }

    #[test]
    fn a_long_list_is_known_by_its_end_and_secrets_are_not_kept() {
        let mut listing = Listing::default();
        let long = format!("- {}\n- {}", "가".repeat(BEFORE), "나".repeat(BEFORE));
        listing.put(&site("memo"), &long);
        assert!(listing.lists[0].1.encode_utf16().count() < BEFORE);
        assert_eq!(say(&listing, "memo", &format!("{long}|")), "\n두 봉지");
        listing.put(&Site { secret: true, ..site("bank") }, ITEMS);
        for name in ["a", "b", "c", "d", "e"] {
            listing.put(&site(name), ITEMS);
        }
        assert_eq!(listing.lists.len(), SITES);
        assert!(listing.lists.iter().all(|(site, _)| !site.secret));
    }
}
