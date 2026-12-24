//! 앱이 입력란에 넣은 목록을 기억한다.
//!
//! 앱이 넣은 목록의 바로 뒤에 이어 말한 글은 새 줄에서 시작하고, 번호 목록이면 다음 번호를 잇는다. 손으로 적은 목록에서는 마지막 항목에
//! 이어 말하려는 것일 수 있어 그대로 잇는다. 웹의 편집기에서는 문단으로 나눈 번호 목록이 사용자가 빈 줄로 나눈 문단과 똑같이 읽힌다.
//! 글만 읽어서는 구별할 수 없으므로 넣은 목록의 끝부분을 견준다. 저장하지 않는다.

use std::collections::VecDeque;

use super::{
    Around, Site,
    leaving::{SITES, tail},
    one_break,
};
use crate::refine::{ListItem, item_number, list_end};

/// 입력란마다 기억하는 목록의 수. 뒤의 목록을 지우면 커서가 앞의 목록 뒤로 돌아온다.
const LISTS: usize = 8;

/// 입력란마다 넣은 목록들. 마지막에 넣은 것부터 있다.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    lists: VecDeque<(Site, VecDeque<Put>)>,
}

/// 앱이 넣은 목록.
#[derive(Clone, Debug)]
struct Put {
    /// 끝부분.
    end: String,
    /// 마지막 항목.
    item: ListItem,
    /// 줄바꿈 하나를 둘로 읽어 주는, 줄마다 문단으로 나누는 편집기인지 여부. 마지막 항목이 길면 끝부분에는 줄바꿈이 없다.
    doubled: bool,
}

impl Listing {
    /// `site`에 앱이 `text`를 넣는다. 목록으로 끝나지 않으면 기억하지 않는다. 비밀번호처럼 글을 남기면 안 되는 칸도 마찬가지다.
    pub fn put(&mut self, site: &Site, text: &str) {
        if let Some(item) = list_end(&one_break(text)).filter(|_| !site.secret) {
            let known = self.lists.iter().position(|(known, _)| known == site);
            let mut ends = known.and_then(|at| self.lists.remove(at)).map(|(_, ends)| ends).unwrap_or_default();
            ends.retain(|put| put.end != tail(text));
            // 제목과 목록 사이의 빈 줄과 헷갈리지 않게 마지막 항목의 바로 앞을 본다.
            let doubled = text.trim_end().rsplit_once('\n').is_some_and(|(above, _)| above.ends_with('\n'));
            ends.truncate(LISTS - 1);
            ends.push_front(Put { end: tail(text).to_owned(), item, doubled });
            self.lists.truncate(SITES - 1);
            self.lists.push_front((site.clone(), ends));
        }
    }

    /// `site`에 넣은 `text`는 앱이 나눈 목록이 아니라 등록한 글이다. 그 뒤에 말한 글은 목록과 상관없다.
    pub fn forget(&mut self, site: &Site, text: &str) {
        // 번호로 시작하는 글이면 앞의 번호 목록에 말로 더한 항목처럼 보인다.
        let numbered = item_number(text.trim_start()).is_some();
        let known = self.lists.iter_mut().find(|(known, _)| known == site);
        let kept = |put: &Put| put.end != tail(text) && !(numbered && put.item != ListItem::Dashed);
        known.into_iter().for_each(|(_, ends)| ends.retain(kept));
    }

    /// `site`에서 읽은, 커서 앞뒤의 글. 커서가 앱이 넣은 목록의 바로 뒤에 있으면 그것을 알린다.
    ///
    /// `before`는 더 짧게 자르지 않은 것이다. 말로 항목을 더한 번호 목록은 넣은 목록의 끝이 멀리 있다.
    pub fn read(&self, site: &Site, before: String, after: String) -> Around {
        let ends = self.lists.iter().find(|(known, _)| known == site).map(|(_, ends)| ends);
        let ours = ends.and_then(|ends| ends.iter().find_map(|put| put.goes_on(&before)));
        let around = Around::new(before, after);
        if around.item.is_none() && around.is_at_end() { Around { item: ours, ..around } } else { around }
    }
}

impl Put {
    /// `before`가 이 목록의 끝이거나 그 뒤에 다음 번호의 항목만 이어져 있으면, 그 마지막 항목.
    fn goes_on(&self, before: &str) -> Option<ListItem> {
        let rest = &before[before.rfind(&self.end)? + self.end.len()..];
        let ListItem::Numbered(last) = self.item else { return rest.is_empty().then_some(self.item) };
        // 줄바꿈이 그보다 많으면 사용자가 빈 줄을 두어 목록을 끝낸 것이다.
        let line = if self.doubled { "\n\n" } else { "\n" };
        let items = rest.strip_suffix(line).unwrap_or(rest);
        if items.is_empty() {
            return Some(self.item);
        }
        let next = |last, line: &str| item_number(line).filter(|number| *number == last + 1 && !line.contains('\n'));
        let last = items.strip_prefix(line)?.split(line).try_fold(last, next)?;
        (!items.ends_with([' ', ',', ':', '-'])).then_some(ListItem::Numbered(last))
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
        let around = listing.read(&site(package), before.to_owned(), after.to_owned());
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
    fn earlier_lists_are_known_when_later_ones_are_gone() {
        const MORE: [&str; 2] = ["빨래\n- 이불\n- 수건", "- 물 주기\n- 창문 닫기"];
        let mut listing = Listing::default();
        for list in [ITEMS, MORE[0], MORE[1]] {
            listing.put(&site("memo"), list);
        }
        // 셋이 모두 있거나, 뒤에서부터 지웠거나, 가운데 것만 손으로 지웠다.
        for text in [
            format!("{ITEMS}\n{}\n{}", MORE[0], MORE[1]),
            format!("{ITEMS}\n{}", MORE[0]),
            ITEMS.to_owned(),
            format!("{ITEMS}\n{}", MORE[1]),
        ] {
            assert_eq!(say(&listing, "memo", &format!("{text}|")), "\n두 봉지", "{text}");
        }
        // 많이 넣으면 오래된 것부터 잊고, 다른 입력란의 것은 남는다.
        listing.put(&site("chat"), ITEMS);
        for at in 0..LISTS {
            listing.put(&site("memo"), &format!("- 하나\n- {at}"));
        }
        assert_eq!(say(&listing, "memo", &format!("{ITEMS}|")), " 두 봉지");
        assert_eq!(say(&listing, "chat", &format!("{ITEMS}|")), "\n두 봉지");
    }

    #[test]
    fn numbered_lists_put_by_the_app_are_told_from_paragraphs() {
        const PUT: &str = "할 일\n\n1. 보고서\n\n2. 장 보기";
        let last = |listing: &Listing, before: &str| listing.read(&site("web"), before.to_owned(), String::new()).item;
        let mut listing = Listing::default();
        // 사용자가 빈 줄로 나눈 문단과 똑같이 읽힌다.
        assert_eq!(last(&listing, PUT), None);
        listing.put(&site("web"), PUT);
        assert_eq!(last(&listing, PUT), Some(ListItem::Numbered(2)));
        // 말로 항목을 더했거나 줄을 바꿨다.
        let long = "우유 두 팩과 식빵 한 봉지와 달걀 한 판을 사기".repeat(3);
        assert_eq!(last(&listing, &format!("{PUT}\n\n")), Some(ListItem::Numbered(2)));
        assert_eq!(last(&listing, &format!("{PUT}\n\n3. {long}\n\n4. 청소")), Some(ListItem::Numbered(4)));
        // 빈 문단을 두었거나, 번호가 맞지 않거나, 다른 글을 이어 적었거나, 목록을 고쳤다.
        for more in ["\n\n\n\n", "\n\n\n\n3. 우유", "\n\n4. 우유", "\n\n3. 우유,", "\n\n고마워", " 두 봉지"]
        {
            assert_eq!(last(&listing, &format!("{PUT}{more}")), None, "{more:?}");
        }
        assert_eq!(last(&listing, "할 일\n\n1. 보고서\n\n2. 장 보러 가기"), None);
        // 보통의 칸에서 제목 뒤에 빈 줄이 있는 목록이다. 그 뒤에 빈 줄을 두었으면 목록을 끝낸 것이다.
        let titled = "할 일\n\n1. 보고서\n2. 장 보기";
        listing.put(&site("web"), titled);
        assert_eq!(last(&listing, titled), Some(ListItem::Numbered(2)));
        assert_eq!(last(&listing, &format!("{titled}\n\n")), None);
        // 편집기가 스스로 번호를 붙이는 목록으로 바꾸면 번호가 읽히지 않는다.
        listing.put(&site("web"), "할 일\n\n보고서\n\n장 보기");
        assert_eq!(last(&listing, "할 일\n\n보고서\n\n장 보기"), None);
    }

    #[test]
    fn a_long_list_is_known_by_its_end_and_secrets_are_not_kept() {
        let mut listing = Listing::default();
        let long = format!("- {}\n- {}", "가".repeat(BEFORE), "나".repeat(BEFORE));
        listing.put(&site("memo"), &long);
        assert!(listing.lists[0].1[0].end.encode_utf16().count() < BEFORE);
        assert_eq!(say(&listing, "memo", &format!("{long}|")), "\n두 봉지");
        listing.put(&Site { secret: true, ..site("bank") }, ITEMS);
        for name in ["a", "b", "c", "d", "e"] {
            listing.put(&site(name), ITEMS);
        }
        assert_eq!(listing.lists.len(), SITES);
        assert!(listing.lists.iter().all(|(site, _)| !site.secret));
    }
}
