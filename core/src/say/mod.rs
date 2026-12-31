//! 화면에 보이는 글. 글 하나에 네 언어를 나란히 적어, 번역이 빠지면 컴파일되지 않는다.
//!
//! 쓰는 규칙은 docs/standards/translation.md에, 여러 화면에서 쓰는 이름은 [`terms`]에 있다.

pub mod app;
pub mod common;
pub mod fixing;
pub mod home;
pub mod keyboard;
pub mod records;
pub mod settings;
pub mod sheets;
pub mod terms;

use std::{
    cell::Cell,
    sync::atomic::{AtomicU8, Ordering},
};

use serde::{Deserialize, Serialize};

use crate::refine::words::fit_josa;

/// 모든 글을 옮겼는지 여부. 옮기는 동안 휴대폰의 언어를 따르면 한 화면에 두 언어가 섞이므로, 그동안은 한국어로 적는다.
const FINISHED: bool = false;

/// 번역을 확인해 사용자에게 보여도 되는 언어. 나머지는 고를 수 없고, 휴대폰의 언어여도 쓰지 않는다.
pub const OFFERED: &[Locale] = &[Locale::Korean, Locale::English];

/// 화면의 글을 적는 언어. 받아쓰는 언어([`Settings::language`](crate::settings::Settings::language))와는 따로 고른다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum Locale {
    #[default]
    Korean,
    English,
    Japanese,
    /// 간체. 번체(`zh-Hant`, `zh-TW`, `zh-HK`)를 쓰는 휴대폰에도 이것을 쓴다. 번체를 더할 때는 [`Locale::of`]에서 가른다.
    Chinese,
}

impl Locale {
    pub const ALL: [Self; 4] = [Self::Korean, Self::English, Self::Japanese, Self::Chinese];

    /// `ko-KR` 같은 태그의 언어. 옮기지 않은 언어면 `None`.
    fn of(tag: &str) -> Option<Self> {
        match tag.split('-').next()? {
            "ko" => Some(Self::Korean),
            "en" => Some(Self::English),
            "ja" => Some(Self::Japanese),
            "zh" => Some(Self::Chinese),
            _ => None,
        }
    }

    /// 휴대폰의 언어 목록에서 `offered`에 처음으로 있는 언어. 하나도 없으면 영어다.
    fn of_phone(tags: &[String], offered: &[Self]) -> Self {
        let known = tags.iter().filter_map(|tag| Self::of(tag)).find(|locale| offered.contains(locale));
        known.unwrap_or(Self::English)
    }
}

/// 화면의 글을 적을 언어. `chosen`은 사용자가 고른 것이고, `tags`는 휴대폰의 언어 목록이다.
pub fn pick(chosen: Option<Locale>, tags: &[String]) -> Locale {
    let usual = if FINISHED { Locale::of_phone(tags, OFFERED) } else { Locale::Korean };
    chosen.filter(|locale| OFFERED.contains(locale)).unwrap_or(usual)
}

/// 프로세스에 하나만 둔다. 앱의 화면, 음성 키보드, 알림이 늘 같은 언어를 쓰고, 시간의 길이처럼 설정을 모르는 곳에서도 글을 만든다.
static CHOSEN: AtomicU8 = AtomicU8::new(Locale::Korean as u8);

thread_local! {
    static WITHIN: Cell<Option<Locale>> = const { Cell::new(None) };
}

/// 지금부터 화면의 글을 `locale`로 적는다. 이미 만든 글은 바뀌지 않는다.
pub fn choose(locale: Locale) {
    CHOSEN.store(locale as u8, Ordering::Relaxed);
}

pub fn locale() -> Locale {
    WITHIN.get().unwrap_or(Locale::ALL[usize::from(CHOSEN.load(Ordering::Relaxed))])
}

/// `work`를 하는 동안 이 스레드에서만 `locale`로 적는다. 함께 실행되는 시험이 서로의 언어를 바꾸지 않게 한다.
pub fn within<T>(locale: Locale, work: impl FnOnce() -> T) -> T {
    struct Back(Option<Locale>);
    impl Drop for Back {
        fn drop(&mut self) {
            WITHIN.set(self.0);
        }
    }
    let _back = Back(WITHIN.replace(Some(locale)));
    work()
}

/// 화면의 글을 네 언어로 정한다. 인자가 없는 글은 `&'static str`을, 있는 글은 `String`을 돌려주는 함수가 된다.
///
/// 인자가 없는 글은 시험에서만 쓰는 `PLAIN`에도 모인다. 그래서 모듈 하나에 한 번만 쓴다.
macro_rules! words {
    ($(
        $(#[$about:meta])*
        $name:ident $(($($arg:ident: $kind:ty),+ $(,)?))? {
            ko: $ko:expr, en: $en:expr, ja: $ja:expr, zh: $zh:expr $(,)?
        }
    )*) => {
        $($crate::say::words!(@one $(#[$about])* $name $(($($arg: $kind),+))? { $ko, $en, $ja, $zh });)*

        #[cfg(test)]
        pub(crate) fn plain() -> Vec<(&'static str, fn() -> &'static str)> {
            #[allow(unused_mut)]
            let mut all: Vec<(&'static str, fn() -> &'static str)> = Vec::new();
            $($crate::say::words!(@list all $name $(($($arg),+))?);)*
            all
        }
    };
    (@one $(#[$about:meta])* $name:ident { $ko:expr, $en:expr, $ja:expr, $zh:expr }) => {
        $(#[$about])*
        pub fn $name() -> &'static str {
            $crate::say::words!(@choose $ko, $en, $ja, $zh)
        }
    };
    (@one $(#[$about:meta])* $name:ident ($($arg:ident: $kind:ty),+) { $ko:expr, $en:expr, $ja:expr, $zh:expr }) => {
        $(#[$about])*
        pub fn $name($($arg: $kind),+) -> String {
            $crate::say::words!(@choose $ko, $en, $ja, $zh)
        }
    };
    (@choose $ko:expr, $en:expr, $ja:expr, $zh:expr) => {
        match $crate::say::locale() {
            $crate::say::Locale::Korean => $ko,
            $crate::say::Locale::English => $en,
            $crate::say::Locale::Japanese => $ja,
            $crate::say::Locale::Chinese => $zh,
        }
    };
    (@list $all:ident $name:ident) => {
        $all.push((stringify!($name), $name));
    };
    (@list $all:ident $name:ident ($($arg:ident),+)) => {};
}
pub(crate) use words;

/// 영어에서 센 것. 예: "1 place", "3 places"
pub fn many(count: usize, one: &str, more: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { more })
}

/// 한국어의 낱말에 조사를 붙인다. `shape`는 [`josa`]와 같다.
pub fn attach(word: &str, shape: &str) -> String {
    format!("{word}{}", josa(word, shape))
}

/// `word`의 뒤에 붙는 조사. 따옴표로 감싼 낱말처럼 사이에 다른 글자가 있을 때 쓴다. `shape`는 받침이 있을 때의 모양("을", "이",
/// "은", "과", "으로")이다.
///
/// 읽는 소리를 알 수 없는 낱말에는 두 모양을 함께 적는다. 예: "Hexagon을(를)"
pub fn josa(word: &str, shape: &str) -> String {
    let both = match shape {
        "을" => "을(를)",
        "이" => "이(가)",
        "은" => "은(는)",
        "과" => "과(와)",
        "으로" => "(으)로",
        other => other,
    };
    fit_josa(word, shape).unwrap_or_else(|| both.to_owned())
}

#[cfg(test)]
mod tests {
    use std::{panic, thread};

    use super::*;

    mod sample {
        use crate::say::many;

        words! {
            home { ko: "홈", en: "Home", ja: "ホーム", zh: "首页" }
            fixed(count: usize) {
                ko: format!("{count}곳을 고쳤습니다"),
                en: format!("Fixed {}", many(count, "place", "places")),
                ja: format!("{count}か所を直しました"),
                zh: format!("已修改 {count} 处"),
            }
        }
    }

    fn tags(list: &[&str]) -> Vec<String> {
        list.iter().map(|&tag| tag.to_owned()).collect()
    }

    #[test]
    fn a_word_is_said_in_the_chosen_language() {
        let said = Locale::ALL.map(|locale| within(locale, || (sample::home(), sample::fixed(1), sample::fixed(3))));
        assert_eq!(said.each_ref().map(|said| said.0), ["홈", "Home", "ホーム", "首页"]);
        assert_eq!((said[0].1.as_str(), said[0].2.as_str()), ("1곳을 고쳤습니다", "3곳을 고쳤습니다"));
        assert_eq!((said[1].1.as_str(), said[1].2.as_str()), ("Fixed 1 place", "Fixed 3 places"));
        assert_eq!(sample::plain().len(), 1);
    }

    #[test]
    fn a_language_chosen_for_some_work_stays_in_its_thread_and_ends_with_it() {
        within(Locale::Japanese, || {
            assert_eq!(within(Locale::Chinese, locale), Locale::Chinese);
            assert_eq!(locale(), Locale::Japanese);
            assert_eq!(thread::spawn(locale).join().unwrap(), Locale::Korean);
            let failed = panic::catch_unwind(|| within(Locale::English, || panic!("on purpose")));
            assert!(failed.is_err());
            assert_eq!(locale(), Locale::Japanese);
        });
        assert_eq!(locale(), Locale::Korean);
    }

    #[test]
    fn the_first_language_of_the_phone_that_was_translated_is_used() {
        for (list, expected) in [
            (&["ko-KR", "en-US"][..], Locale::Korean),
            (&["en-GB", "ko-KR"], Locale::English),
            (&["fr-FR", "ja-JP", "en-US"], Locale::Japanese),
            (&["zh-Hans-CN"], Locale::Chinese),
            (&["zh-Hant-TW"], Locale::Chinese),
            (&["fr-FR", "de-DE"], Locale::English),
            (&[], Locale::English),
        ] {
            assert_eq!(Locale::of_phone(&tags(list), &Locale::ALL), expected, "{list:?}");
        }
        // 확인하지 않은 번역은 건너뛴다.
        let offered = |list| Locale::of_phone(&tags(list), &[Locale::Korean, Locale::English]);
        assert_eq!(offered(&["ja-JP", "ko-KR"]), Locale::Korean);
        assert_eq!([offered(&["ja-JP"]), offered(&["zh-Hans-CN"])], [Locale::English; 2]);
    }

    #[test]
    fn the_choice_of_the_user_comes_before_the_phone() {
        assert_eq!(pick(Some(Locale::Korean), &tags(&["en-US"])), Locale::Korean);
        assert_eq!(pick(Some(Locale::English), &tags(&["ko-KR"])), Locale::English);
        let phone = if FINISHED { Locale::English } else { Locale::Korean };
        assert_eq!(pick(None, &tags(&["en-US"])), phone);
        for hidden in Locale::ALL.into_iter().filter(|locale| !OFFERED.contains(locale)) {
            assert_eq!(pick(Some(hidden), &tags(&["en-US"])), phone);
        }
    }

    #[test]
    fn particles_follow_the_sound_of_the_word() {
        assert_eq!([attach("기록", "을"), attach("사전", "이"), attach("화자", "을")], ["기록을", "사전이", "화자를"]);
        assert_eq!([attach("서울", "으로"), attach("부산", "으로")], ["서울로", "부산으로"]);
        assert_eq!([attach("3초", "을"), attach("43분", "을"), attach("NPU", "을")], ["3초를", "43분을", "NPU를"]);
        assert_eq!([josa("Hexagon", "을"), josa("Hexagon", "으로")], ["을(를)", "(으)로"]);
    }

    /// 한 언어에서만 빠뜨린 인자는 컴파일러가 찾지 못한다. 넣은 값이 네 언어에 모두 나와야 한다.
    #[test]
    fn every_value_is_written_in_every_language() {
        type Said = (&'static [&'static str], fn() -> String);
        let all: [Said; 65] = [
            (&["1.5"], || common::decimal_seconds(1.5)),
            (&["7"], || common::seconds(7)),
            (&["7"], || common::minutes(7)),
            (&["7", "38"], || common::minutes_seconds(7, 38)),
            (&["7"], || common::hours(7)),
            (&["7", "38"], || common::hours_minutes(7, 38)),
            (&["12 MB"], || common::each_second("12 MB")),
            (&["7"], || common::speaker(7)),
            (&["7"], || common::new_speaker(7)),
            (&["1"], || common::delete_records_title(1)),
            (&["7"], || common::delete_records_title(7)),
            (&["7 days"], || common::delete_older("7 days")),
            (&["7:05"], || common::stops_in_the_morning(7, 5)),
            (&["7:05"], || common::stops_in_the_afternoon(7, 5)),
            (&["38"], || common::transcribing_file(38)),
            (&["1"], || fixing::tidying_undone_but(1)),
            (&["7"], || fixing::tidying_undone_but(7)),
            (&["Nano"], || home::welcome_note("Nano")),
            (&["38%"], || home::dividing_at(38)),
            (&["38%"], || home::writing_at(38)),
            (&["1.5 s"], || home::loaded_in("1.5 s")),
            (&["12 MB"], || home::memory_used("12 MB")),
            (&["7"], || home::up_to(7)),
            (&["NPU"], || home::time_on("NPU")),
            (&["12 MB"], || home::download_size("12 MB")),
            (&["12 MB"], || home::resume_size("12 MB")),
            (&["12 MB"], || home::delete_size("12 MB")),
            (&["3/7"], || home::right(3, 7)),
            (&["0.15"], || settings::hold_time(150)),
            (&["7"], || settings::buzz_level(7)),
            (&["7", "2027"], || records::date_of(2027, 1, 7)),
            (&["7"], || records::date(1, 7)),
            (&["X"], || records::on_weekday("X", 6)),
            (&["X", "7:05", "38"], || records::heading("X", "7:05", "38")),
            (&["1"], || records::speakers(1)),
            (&["7"], || records::speakers(7)),
            (&["7"], || records::tidied_places(7)),
            (&["7:05"], || records::written_until("7:05")),
            (&["X"], || records::play("X")),
            (&["X"], || records::forget("X")),
            (&["X"], || sheets::trim_title("X")),
            (&["X"], || sheets::trim_text("X")),
            (&["X"], || sheets::delete_model_title("X")),
            (&["X"], || sheets::about("X")),
            (&["X"], || sheets::fixed_together("X")),
            (&["X"], || sheets::always_change("X")),
            (&["X"], || sheets::merged_into("X")),
            (&["X"], || sheets::merge_with_whom("X")),
            (&["X"], || sheets::all_of("X")),
            (&["X"], || sheets::changed_to("X")),
            (&["X"], || sheets::now_of("X")),
            (&["X", "Y"], || sheets::trim_note("X", "Y")),
            (&["X", "Y", "W"], || sheets::again_note("X", "Y", "W")),
            (&["X", "Y", "Z", "W"], || sheets::again_note_timed("X", "Y", "Z", "W")),
            (&["3", "7"], || sheets::pick_right(3, 7)),
            (&["0.42"], || sheets::spent(0.42)),
            (&["X", "1.5"], || sheets::word_at("X", "1.5")),
            (&["7"], || sheets::places(7)),
            (&["7"], || sheets::fix_places(7)),
            (&["7"], || sheets::paragraphs(7)),
            (&["7"], || sheets::fixed_more(7)),
            (&["7"], || sheets::fixed_places(7)),
            (&["7"], || sheets::speakers_now(7)),
            (&["7"], || sheets::places_changed(7)),
            (&["X"], || sheets::heard("X")),
        ];
        for (values, say) in all {
            for locale in Locale::ALL {
                let said = within(locale, say);
                assert!(values.iter().all(|value| said.contains(value)), "{locale:?}: {said}");
                assert!(locale == Locale::Korean || !hangul(&said), "{locale:?}: {said}");
            }
        }
    }

    fn hangul(text: &str) -> bool {
        text.chars().any(|letter| matches!(letter, '가'..='힣' | 'ㄱ'..='ㅣ'))
    }

    /// 인자가 있는 글은 넣을 값을 알 수 없어 보지 않는다.
    #[test]
    fn nothing_is_left_blank_or_in_korean() {
        let modules = [
            app::plain(),
            common::plain(),
            fixing::plain(),
            home::plain(),
            keyboard::plain(),
            records::plain(),
            settings::plain(),
            sheets::plain(),
        ];
        for (name, text) in modules.concat() {
            let said = Locale::ALL.map(|locale| within(locale, text));
            assert!(said.iter().all(|text| !text.trim().is_empty()), "{name}: {said:?}");
            assert!(!said[1..].iter().any(|text| hangul(text)), "{name}: {said:?}");
        }
    }

    /// 번역이 있어도 한국어를 그대로 두었거나 비워 둔 것은 컴파일러가 모른다.
    #[test]
    fn every_term_is_written_in_its_own_language() {
        for (name, term) in terms::plain() {
            let said = Locale::ALL.map(|locale| within(locale, term));
            assert!(said.iter().all(|text| !text.is_empty() && text.trim() == *text), "{name}: {said:?}");
            assert!(hangul(said[0]) && !said[1..].iter().any(|text| hangul(text)), "{name}: {said:?}");
            assert!(said[1].is_ascii(), "{name}: {said:?}");
        }
    }

    /// 두 기능의 이름이 같으면 어느 것을 말하는지 알 수 없다.
    #[test]
    fn no_two_terms_share_a_name() {
        for locale in Locale::ALL {
            let mut said: Vec<_> =
                terms::plain().into_iter().map(|(name, term)| (within(locale, term), name)).collect();
            said.sort_unstable();
            let twice: Vec<_> = said.windows(2).filter(|pair| pair[0].0 == pair[1].0).collect();
            assert!(twice.is_empty(), "{locale:?}: {twice:?}");
        }
    }
}
