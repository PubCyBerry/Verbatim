use super::*;

/// 앱의 목록에 없는 로마자 낱말까지 글자로 남는 횟수.
const ENOUGH: usize = UNLISTED as usize;

#[derive(Default)]
struct User {
    counts: Counts,
    /// 지금까지 말한 횟수.
    said: u64,
}

fn key() -> Key {
    Key::from_bytes(&[7; 16]).unwrap()
}

impl User {
    /// 저마다 다른 때에 `times`번 말했다.
    fn said(text: &str, times: usize) -> Self {
        let mut user = Self::default();
        user.say(text, times);
        user
    }

    fn say(&mut self, text: &str, times: usize) {
        for _ in 0..times {
            self.said += 1;
            self.counts.read(&key(), Place::App(self.said), text, |_| {});
        }
    }

    /// 한 입력란에서 손으로 적고 떠난다.
    fn write(&mut self, word: &str, previous: &str) -> bool {
        let kept = self.counts.learn(&key(), Place::Field, word, previous, true);
        self.counts.leave();
        kept
    }

    fn json(&self) -> String {
        serde_json::to_string(&self.counts.file(&key())).unwrap()
    }

    fn reopen(&self) -> Counts {
        Counts::restore(serde_json::from_str(&self.json()).unwrap(), &key())
    }

    fn words(&self) -> Vec<&str> {
        self.counts.list.iter().map(|word| word.word.as_str()).collect()
    }

    fn hashes(&self) -> usize {
        self.counts.once.young.len() + self.counts.once.old.len()
    }

    /// 앱에 든 목록을 뺀 제안.
    fn known(&self, typed: &str, previous: &str) -> Vec<String> {
        self.known_with(&Own::default(), typed, previous)
    }

    fn known_with(&self, own: &Own, typed: &str, previous: &str) -> Vec<String> {
        let (key, mut out) = (key(), Vec::new());
        let mut choice = Choice::new(&self.counts, &key, own, typed, previous);
        if typed.is_empty() {
            choice.offer_next(previous, 0.0)
        } else {
            choice.offer_learned()
        }
        write(&choice.best, typed, &mut out);
        out.iter().map(|text| text.to_string()).collect()
    }

    fn filled(&self, typed: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.counts.suggest(&key(), &Own::default(), typed, "", &mut out);
        out.iter().map(|text| text.to_string()).collect()
    }
}

#[test]
fn what_was_said_once_leaves_only_hashes() {
    let mut user = User::said("이펭 축제에서 만나자", 1);
    assert!(user.words().is_empty() && user.counts.file(&key()).next.is_empty(), "{}", user.json());
    for word in ["이펭", "축제에서", "만나자"] {
        assert!(!user.json().contains(word), "{word}");
    }
    // 조사를 뗀 "축제"도 센다.
    assert_eq!(user.hashes(), 4);
    user.say("이펭 축제에서 만나자", 1);
    assert_eq!(user.words().len(), 4);
}

#[test]
fn words_joined_once_are_not_kept_together() {
    let mut user = User::said("내일", 2);
    user.say("회의", 2);
    // 두 낱말은 글자로 있지만 이어서 쓴 것은 한 번뿐이다.
    user.say("내일 회의", 1);
    assert!(user.counts.file(&key()).next.is_empty() && user.known("", "내일").is_empty());
    user.say("내일 회의", 1);
    assert_eq!(user.known("", "내일"), ["회의"]);
}

#[test]
fn repeating_at_one_time_counts_once() {
    let mut user = User::said("받아쓰기 받아쓰기 받아쓰기 받아쓰기", 1);
    assert!(user.words().is_empty());
    for _ in 0..3 {
        assert!(!user.counts.learn(&key(), Place::Field, "안경집", "", true));
    }
    user.counts.leave();
    assert!(user.write("안경집", ""));
}

#[test]
fn a_dictation_that_goes_on_after_the_keyboard_is_still_the_same_one() {
    let mut user = User::default();
    for (place, text) in [
        (Place::App(1), "이펭 축제"),
        (Place::Field, "다른 말씀"),
        (Place::Field, "다른 말씀"),
        (Place::App(1), "이펭 축제"),
    ] {
        user.counts.read(&key(), place, text, |_| {});
        user.counts.leave();
    }
    assert_eq!(user.words(), ["말씀", "다른"]);
}

#[test]
fn a_word_written_again_in_one_field_counts_once() {
    let mut user = User::default();
    // 조사만 바꾸어 다시 써도 조사를 뗀 말은 같다.
    for word in ["안경집", "안경집", "안경집에서"] {
        assert!(!user.counts.learn(&key(), Place::Field, word, "", true));
    }
    assert!(user.words().is_empty());
    user.counts.leave();
    assert!(user.write("안경집", ""));
    // 앱에서 말한 것은 입력란과 상관이 없다.
    let mut user = User::said("안경집", 1);
    assert!(user.write("안경집", ""));
}

#[test]
fn an_unlisted_latin_word_is_kept_from_the_third_time() {
    let mut user = User::default();
    assert!(!user.write("correcthorse", "") && !user.write("correcthorse", ""));
    assert!(!user.json().contains("correct"));
    assert!(user.write("correcthorse", "") && user.json().contains("correcthorse"));
    // 앱의 목록에 있는 말은 두 번이다.
    assert!(!user.write("battery", "") && user.write("battery", ""));
}

#[test]
fn numbers_and_addresses_leave_nothing() {
    for text in [
        "010-1234-5678 a1b2 482913 3시에",
        "hong@example.com",
        "https://example.com/hong",
        "example.com",
        "공일공 일이삼사 오육칠팔",
        "일이삼사오육",
        "hong 골뱅이 example",
        "example 닷컴",
        "ㅋㅋㅋ 수 x",
    ] {
        let user = User::said(text, ENOUGH);
        assert!(user.counts.is_empty(), "{text}: {}", user.json());
    }
    let user = User::said("인증번호는 이사 구이 일삼.", ENOUGH);
    assert_eq!(user.words(), ["인증번호", "인증번호는"]);
    assert_eq!(User::said("우리 사이에 이사 준비", 2).words().len(), 5);
    assert!(User::said(&"가".repeat(30), 2).counts.is_empty());
}

#[test]
fn hashes_need_the_key_and_do_not_show_the_order() {
    let user = User::said("하나는 둘은 셋은 넷은 다섯은 여섯은", 1);
    let file = user.counts.file(&key());
    assert!(file.once[0].len() >= 6 && file.once[0].is_sorted());
    let other = Key::from_bytes(&[8; 16]).unwrap();
    assert!(Counts::restore(file, &other).once.young.is_empty());
}

#[test]
fn hashes_not_met_again_disappear() {
    let mut user = User::default();
    user.counts.turn(100);
    user.say("오래된 이야기", 1);
    user.counts.turn(100 + TURN - 1);
    assert_eq!(user.hashes(), 2);
    assert!(user.counts.turn(100 + TURN));
    // 앞의 묶음에 있어도 다시 쓰면 안다.
    user.say("오래된", 1);
    // "이야기"와, "오래된"을 문장의 처음에 쓴 것이 남는다.
    assert_eq!((user.words(), user.hashes()), (vec!["오래된"], 2));
    // "이야기"는 60일 동안 다시 쓰지 않아 없어지고, 30일 전에 쓴 것은 남는다.
    user.counts.turn(100 + TURN * 2);
    assert_eq!(user.hashes(), 1);
    user.counts.turn(100 + TURN * 3);
    assert_eq!(user.hashes(), 0);
    user.say("다른 말", 1);
    user.counts.turn(100 + TURN * 9);
    assert_eq!(user.hashes(), 0);
    // 날짜를 뒤로 돌려도 남은 것이 영영 남지 않는다.
    user.say("다른 말", 1);
    user.counts.turn(5);
    user.counts.turn(5 + TURN * 2);
    assert_eq!(user.hashes(), 0);
}

#[test]
fn many_hashes_push_out_the_oldest() {
    let mut once = Once::default();
    (0..MOST_ONCE as u64 * 3).for_each(|hash| once.put(hash));
    assert!(once.young.len() <= MOST_ONCE && once.old.len() <= MOST_ONCE);
    assert!(!once.take(0) && once.take(MOST_ONCE as u64 * 3 - 1));
}

fn old(json: &str) -> Old {
    serde_json::from_str(json).unwrap()
}

#[test]
fn old_words_that_break_the_rules_are_not_moved_as_text() {
    let moved = Counts::migrate(
        old(r#"{
            "list": [
                {"word": "회의", "count": 9, "next": [["자료", 3], ["한번", 5], ["시작", 1]]},
                {"word": "자료", "count": 4},
                {"word": "시작", "count": 3},
                {"word": "한번", "count": 2},
                {"word": "gildong", "count": 40},
                {"word": "example", "count": 7},
                {"word": "com", "count": 30},
                {"word": "공일공일이", "count": 30}
            ],
            "once": [1, 2, 3],
            "hidden": ["안녕하세요"],
            "salt": 5
        }"#),
        &key(),
    );
    let mut user = User { counts: moved, said: 0 };
    assert_eq!(user.words(), ["example", "회의", "시작", "자료"]);
    for word in ["한번", "gildong", "com", "공일공일이"] {
        assert!(!user.json().contains(&format!("\"{word}\"")), "{word}");
    }
    assert_eq!(user.known("", "회의"), ["자료"]);
    assert_eq!(user.counts.hidden, ["안녕하세요"]);
    // 옮긴 해시는 한 번 더 쓰면 글자로 돌아온다.
    user.say("한번", 1);
    user.say("gildong", 1);
    user.say("회의 시작", 1);
    assert!(user.words().contains(&"한번") && user.words().contains(&"gildong"));
    assert_eq!(user.known("", "회의"), ["자료", "시작"]);
}

#[test]
fn counts_are_restored_from_the_file() {
    let mut user = User::said("좋은 아침 good 좋은 저녁", 3);
    user.say("한 번만 쓴 말", 1);
    user.counts.forget(&key(), "안녕하세요");
    let again = user.reopen();
    let words = |counts: &Counts| {
        let rounded = |count: f32| (count * 10.0).round();
        let word = |word: &Word| {
            let mut next: Vec<_> = word.next.iter().map(|(next, count)| (next.clone(), rounded(*count))).collect();
            next.sort_by(|a, b| a.0.cmp(&b.0));
            (word.word.clone(), rounded(word.count), next)
        };
        let mut first: Vec<_> = counts.first.iter().map(|(word, _)| word.clone()).collect();
        first.sort();
        (counts.list.iter().map(word).collect::<Vec<_>>(), first)
    };
    assert_eq!(words(&again), words(&user.counts));
    assert!(again.first.len() == 1 && (again.all - user.counts.all).abs() < 0.1);
    assert_eq!((again.once, again.hidden), (user.counts.once, user.counts.hidden));
}

#[test]
fn a_broken_file_does_not_bring_back_what_must_not_be_kept() {
    let file =
        r#"{"version":1,"words":[["a1b2",9],["회의",3],["회의",4]],"next":[[0,1,3],[1,9,3],[7,1,3]],"later":{}}"#;
    let counts = Counts::restore(serde_json::from_str(file).unwrap(), &key());
    assert_eq!(counts.list.len(), 1);
    assert!(counts.list[0].next.is_empty());
}

#[test]
fn a_new_keyboard_suggests_common_words() {
    let new = User::default();
    assert!(new.filled("안").contains(&"안녕하세요".to_owned()), "{:?}", new.filled("안"));
    assert_eq!(new.filled("ㅇ").len(), SHOWN);
    assert!(new.filled("감사").contains(&"감사합니다".to_owned()));
    assert!(new.filled("Th").contains(&"The".to_owned()));
    assert!(new.filled("mond").contains(&"Monday".to_owned()));
    // 적은 것이 없으면 무엇을 적을지 짐작하지 않는다.
    assert!(new.known("", "").is_empty());
    // 다 적은 낱말은 제안하지 않는다.
    assert!(!new.filled("안녕하세요").contains(&"안녕하세요".to_owned()));
}

#[test]
fn learned_words_come_before_the_list() {
    let user = User::said("안경집 The", ENOUGH);
    assert_eq!(user.filled("안")[0], "안경집");
    // 배운 낱말과 대소문자만 다른 것을 거듭 제안하지 않는다.
    let the = user.filled("th");
    assert_eq!((the[0].as_str(), the.iter().filter(|word| word.eq_ignore_ascii_case("the")).count()), ("The", 1));
}

#[test]
fn a_listed_word_can_be_hidden() {
    let mut user = User::default();
    for word in ["안녕하세요", "Monday", "Monday"] {
        user.counts.forget(&key(), word);
    }
    assert_eq!(user.counts.hidden, ["안녕하세요", "Monday"]);
    user.counts = user.reopen();
    assert!(!user.counts.is_empty());
    assert!(!user.filled("안녕").contains(&"안녕하세요".to_owned()));
    assert!(!user.filled("mond").contains(&"Monday".to_owned()));
    // 다시 두 번 쓰면 배운 낱말로 제안한다.
    user.say("안녕하세요", 2);
    assert_eq!(user.filled("안녕")[0], "안녕하세요");
}

#[test]
fn a_word_is_found_from_any_stroke_of_it() {
    let user = User::said("받아쓰기 방법", 2);
    for typed in ["ㅂ", "바", "받", "받아", "받아ㅆ", "받아쓰", "받아쓱"] {
        assert!(user.known(typed, "").contains(&"받아쓰기".to_owned()), "{typed}");
    }
    assert_eq!(user.known("방", ""), ["방법"]);
    for typed in ["ㅃ", "반", "받아쓰기", "받아쓰기를", "q"] {
        assert!(user.known(typed, "").is_empty(), "{typed}");
    }
    // 이중 모음은 첫 모음까지 적었을 때도 찾는다.
    assert_eq!(User::said("와이파이", 2).known("오", ""), ["와이파이"]);
}

#[test]
fn the_words_used_most_come_first() {
    let mut user = User::said("회의 회사 회원 회식", 2);
    user.say("회원", 1);
    user.say("회사", 2);
    assert_eq!(user.known("회", "")[..2], ["회사", "회원"]);
}

#[test]
fn a_spelling_typed_once_is_not_kept() {
    // 배운 낱말과 대소문자만 다르다. 앞 낱말에 이어지는 낱말로도 남지 않는다.
    let mut user = User::said("the hunter", ENOUGH);
    for _ in 1..ENOUGH {
        assert!(user.write("HunTer", "the"));
        assert!(!user.json().contains("HunTer"), "{}", user.json());
    }
    assert_eq!(user.known("", "the"), ["hunter"]);
    // 같은 표기를 거듭 적으면 그 표기로 제안한다.
    user.write("HunTer", "the");
    assert_eq!((user.known("hu", ""), user.known("", "the")), (vec!["HunTer".to_owned()], vec!["HunTer".to_owned()]));
    assert!(!user.json().contains("hunter"));

    // 다른 표기를 적은 것은 같은 낱말을 적은 것으로 세지 않는다.
    let mut user = User::default();
    user.write("hunter", "");
    assert!(!user.write("Hunter", "") && !user.write("HUNTER", ""));
    assert!(user.words().is_empty());
}

#[test]
fn a_word_is_forgotten_in_any_spelling() {
    let mut user = User::said("say hello", 2);
    assert_eq!(user.known("He", ""), ["Hello"]);
    user.counts.forget(&key(), "Hello");
    assert!(user.known("he", "").is_empty() && user.known("", "say").is_empty());
    // 한 번 쓴 것도 잊는다.
    user.write("비밀이야", "");
    user.counts.forget(&key(), "비밀이야");
    assert!(!user.write("비밀이야", ""));
}

#[test]
fn the_next_word_follows_the_previous_one() {
    let mut user = User::said("좋은 아침", 3);
    user.say("좋은 저녁. 좋은 아이디어", 1);
    user.say("아이디어", 9);
    assert_eq!(user.known("", "좋은"), ["아침"]);
    assert_eq!(user.known("아", ""), ["아이디어", "아침"]);
    assert_eq!(user.known("아", "좋은"), ["아침", "아이디어"]);
    // 마침표를 건너 이어지지 않는다.
    user.say("저녁. 좋은", 2);
    assert!(user.known("", "저녁").is_empty());
}

#[test]
fn a_word_repeated_in_a_row_follows_itself() {
    let user = User::said("빨리 빨리", 3);
    assert_eq!((user.words(), user.known("", "빨리")), (vec!["빨리"], vec!["빨리".to_owned()]));
}

#[test]
fn the_dictionary_is_suggested_from_its_other_spellings() {
    use crate::dictionary::Entry;
    let entry = |word: &str, heard: &[&str]| Entry {
        word: word.to_owned(),
        heard: heard.iter().map(|&h| h.to_owned()).collect(),
    };
    let own = Own::new(&[entry("Hexagon", &["헥사곤"]), entry("글렌 쿠싱", &[]), entry("", &[""])]);
    let user = User::default();
    assert_eq!(user.known_with(&own, "헥사", ""), ["Hexagon"]);
    assert_eq!(user.known_with(&own, "hex", ""), ["Hexagon"]);
    assert_eq!(user.known_with(&own, "글", ""), ["글렌 쿠싱"]);
}

#[test]
fn a_word_takes_one_place_in_any_spelling() {
    let mut user = User::default();
    user.counts.lend(&key(), Lent::of(&["Meeting 준비"]));
    for typed in ["Me", "me", "Meet", "meet"] {
        let words = user.filled(typed);
        let same = words.iter().filter(|word| word.eq_ignore_ascii_case("meeting")).count();
        assert!(same <= 1 && words.len() == SHOWN, "{typed}: {words:?}");
    }
    assert!(user.filled("Meet").contains(&"Meeting".to_owned()));
}

#[test]
fn capitals_follow_what_is_typed() {
    let user = User::said("hello Hexagon", ENOUGH);
    assert_eq!(user.known("He", "")[0], "Hello");
    assert_eq!(user.known("he", ""), ["hello", "Hexagon"]);
    assert!(user.known("Hello", "").is_empty());
}

#[test]
fn rare_words_make_room() {
    let name = |i: usize| {
        ['가', '나', '다'].map(|c| char::from_u32(c as u32 + (i % 580) as u32).unwrap()).iter().collect::<String>()
            + &char::from_u32('라' as u32 + (i / 580) as u32).unwrap().to_string()
    };
    let mut user = User::said("자주 쓰는", 9);
    for i in 0..MOST + DROPPED {
        user.say(&format!("자주 {}", name(i)), 2);
    }
    assert!(user.counts.list.len() <= MOST);
    assert_eq!(user.known("자", ""), ["자주"]);
    assert!(user.counts.list.is_sorted_by(|a, b| a.strokes < b.strokes));
    // 버린 낱말은 이어진 낱말에도 글자로 남지 않는다.
    let known = |word: &String| user.counts.is_known(word);
    assert!(user.counts.list.iter().flat_map(|word| &word.next).all(|(word, _)| known(word)));
}

#[test]
fn a_listed_word_comes_forward_after_one_use_without_being_kept() {
    let mut user = User::default();
    assert_ne!(user.filled("고")[0], "고구마");
    user.say("고구마", 1);
    assert_eq!(user.filled("고")[0], "고구마");
    assert!(user.words().is_empty() && !user.json().contains("고구마"));
}

#[test]
fn forms_with_different_particles_are_gathered() {
    let mut user = User::default();
    for word in ["판교역에서", "판교역까지", "판교역은"] {
        user.say(word, 1);
    }
    assert_eq!((user.words(), user.known("판", "")), (vec!["판교역"], vec!["판교역".to_owned()]));
}

#[test]
fn what_was_used_lately_passes_what_was_used_long_ago() {
    let mut user = User::said("회사", 12);
    (0..HALF as usize * 3).for_each(|_| user.counts.fade());
    user.say("회식", 4);
    assert_eq!(user.known("회", ""), ["회식", "회사"]);
    let all: f32 = user.counts.list.iter().map(|word| word.count).sum();
    assert!((user.counts.all - all).abs() < 0.01);
}

#[test]
fn a_word_seldom_said_next_is_not_offered() {
    // 두 낱말이 글자로 남은 뒤부터 이어 쓴 것을 센다.
    let mut user = User::said("오늘 회의", 3);
    assert_eq!(user.known("", "오늘"), ["회의"]);
    for word in ["저녁", "아침", "점심", "날씨", "약속", "운동", "공부"] {
        user.say(&format!("오늘 {word}"), 9);
    }
    assert!(!user.known("", "오늘").contains(&"회의".to_owned()));
}

#[test]
fn what_is_sent_counts_again_but_not_a_word_that_may_be_a_password() {
    let mut user = User::default();
    for _ in 0..5 {
        user.counts.learn(&key(), Place::Field, "마라탕", "", true);
        user.counts.learn(&key(), Place::Field, "correcthorse", "", true);
        user.counts.send();
    }
    assert_eq!(user.words(), ["마라탕"]);
    assert!(!user.json().contains("correct"));
}

#[test]
fn a_broken_count_does_not_spoil_the_rest() {
    let file = r#"{"version":1,"words":[["회사",-5],["회의",1e30]],"first":[[9,1],[0,2]]}"#;
    let counts = Counts::restore(serde_json::from_str(file).unwrap(), &key());
    assert!(counts.all.is_finite() && counts.list.iter().all(|word| (0.0..=1e6).contains(&word.count)));
    assert_eq!(counts.first.len(), 1);
}

#[test]
fn words_lent_by_the_records_are_suggested_but_not_saved() {
    let mut user = User::default();
    user.counts.lend(&key(), Lent::of(&["판교역에 가자 hong@example.com Kubernetes 010-1234-5678"]));
    // 문장의 처음에 말한 것이 앞이다.
    assert_eq!(user.known("판", "")[..], ["판교역에", "판교역"]);
    assert!(user.known("hong", "").is_empty() && user.known("kub", "").is_empty() && user.known("exa", "").is_empty());
    assert!(!user.json().contains("판교역") && user.words().is_empty());
    // 띄어 적은 번호와 말로 읽은 이메일은 조각도 빌리지 않는다.
    let private = ["인증번호는 사팔 이구 일삼", "홍 길동 골뱅이 지메일 닷컴"];
    user.counts.lend(&key(), Lent::of(&private));
    for part in ["사팔", "이구", "일삼", "길동", "지메일"] {
        assert!(user.known(part, "").is_empty(), "{part}");
    }
    user.counts.lend(&key(), Lent::of(&["판교역에 가자"]));
    // 길게 눌러 지운 것은 다시 빌려도 제안하지 않는다. 글자로 적어 두지 않는다.
    user.counts.forget(&key(), "판교역");
    user.counts = user.reopen();
    user.counts.lend(&key(), Lent::of(&["판교역에 가자"]));
    assert_eq!(user.known("판", ""), ["판교역에"]);
    assert!(!user.json().contains("판교역"));
}

/// 기록에서 빌린 차례로 `previous`의 뒤에 제안하는 낱말.
fn next(user: &User, previous: &str) -> Vec<String> {
    let mut out = Vec::new();
    user.counts.next_words(&key(), &Own::default(), previous, 0.0, &mut out);
    out.iter().map(|text| text.to_string()).collect()
}

#[test]
fn words_follow_as_the_records_say() {
    let mut user = User::default();
    user.counts.lend(&key(), Lent::of(&["나는 할 수 있어. 오늘 할 말이 많아", "내일 할 말이 많아"]));
    // 한 글자인 낱말에서도 끊기지 않는다.
    assert_eq!(next(&user, "할"), ["말이", "수"]);
    assert_eq!(next(&user, "수"), ["있어"]);
    // 비어 있으면 문장의 처음이다.
    let first = next(&user, "");
    assert!(first.len() == 3 && ["나는", "오늘", "내일"].iter().all(|word| first.contains(&(*word).to_owned())));
    assert!(next(&user, "많아").is_empty() && next(&user, "없는").is_empty());
    // 저장하지 않고, 기록을 지우면 없어진다.
    assert!(user.words().is_empty() && user.counts.file(&key()).next.is_empty());
    user.counts.lend(&key(), Lent::default());
    assert!(next(&user, "할").is_empty());
}

#[test]
fn what_must_not_be_lent_breaks_the_order() {
    let mut user = User::default();
    user.counts
        .lend(&key(), Lent::of(&["비밀번호는 1234 그거야", "암호는 Zorkle 그거야", "번호는 공일공 사팔 그거야"]));
    for word in ["비밀번호는", "암호는", "번호는", "사팔", "zorkle", "1234"] {
        assert!(next(&user, word).is_empty(), "{word}");
    }
}

#[test]
fn numbers_read_aloud_never_follow() {
    let secrets = [
        "비밀번호는 사팔 이야",
        "계좌는 삼십오 다시",
        "카드 번호는 우리집 강아지",
        "인증번호 공일 맞아",
        "주민번호 팔팔 그거야",
    ];
    let plain = ["두 시 반에 만나", "세 명이 왔어", "삼월 말에 가자"];
    let mut user = User::default();
    // 두 번 넘게 말해 통계에 글자로 남아도 같다.
    secrets.iter().chain(&plain).for_each(|text| user.say(text, 4));
    user.counts.lend(&key(), Lent::of(&[&secrets[..], &plain].concat()));
    for word in ["비밀번호는", "계좌는", "번호는", "인증번호", "주민번호", "사팔", "삼십오", "공일", "팔팔"]
    {
        assert!(next(&user, word).is_empty(), "{word}: {:?}", next(&user, word));
    }
    for typed in ["사팔", "삼십", "공"] {
        assert!(user.known(typed, "").is_empty(), "{typed}: {:?}", user.known(typed, ""));
    }
    for (word, then) in [("두", "시"), ("시", "반에"), ("세", "명이"), ("삼월", "말에")] {
        assert_eq!(next(&user, word)[0], then, "{word}");
    }
    // 비밀번호가 낱말이어도 같다. 사이에 다른 말이 있어도 세 낱말까지 본다.
    let secrets = ["새비번은 튤립 이야", "인증 코드는 음 튤립 맞지", "비밀번호 알려줄게. 튤립", "password is banana"];
    secrets.iter().for_each(|text| user.say(text, 4));
    user.counts.lend(&key(), Lent::of(&secrets));
    for word in ["새비번은", "코드는", "음", "튤립", "알려줄게", "password", "is"] {
        assert!(next(&user, word).is_empty(), "{word}: {:?}", next(&user, word));
    }
    assert!(!next(&user, "").contains(&"튤립".to_owned()));
    // 영어는 숫자가 이어질 때만 막는다.
    user.say("one two three four", 4);
    user.say("maybe one day", 4);
    user.counts.lend(&key(), Lent::of(&["one two three four", "maybe one day"]));
    assert_eq!((next(&user, "one"), next(&user, "maybe")), (vec!["day".to_owned()], vec!["one".to_owned()]));
    assert!(next(&user, "two").is_empty() && next(&user, "three").is_empty());
}

#[test]
fn rare_openings_are_not_read_when_there_are_many() {
    let mut user = User::default();
    let letters = || ('가'..='힣').step_by(41);
    let mut texts: Vec<String> = letters().map(|c| format!("{c}나무가 자라")).collect();
    assert!(texts.len() > MANY);
    texts.extend(["오늘은 쉬자".to_owned(), "오늘은 쉬자".to_owned()]);
    user.counts.lend(&key(), Lent::of(&texts));
    assert_eq!(next(&user, ""), ["오늘은"]);
}

#[test]
fn a_forgotten_word_takes_its_order_with_it() {
    let mut user = User::default();
    let texts = ["다온이 내일 온대", "다온이 내일 간대"];
    user.counts.lend(&key(), Lent::of(&texts));
    user.counts.forget(&key(), "내일");
    assert!(next(&user, "다온이").is_empty() && next(&user, "내일").is_empty());
    user.counts.lend(&key(), Lent::of(&texts));
    assert!(next(&user, "다온이").is_empty());
    assert_eq!(next(&user, ""), ["다온이"]);
}
