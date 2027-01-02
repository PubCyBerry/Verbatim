use verbatim_core::{paint::Ruler, state::Segment};

use super::*;
use crate::{
    fake::FakeStage,
    mark::{Mark, record},
    page::{Lines, Measured},
};

const LENGTH: u64 = 2_710_000;

/// 폭과 글자 크기.
const SIZES: [(f32, f32); 6] = [(320.0, 1.0), (320.0, 2.0), (360.0, 1.0), (360.0, 1.3), (360.0, 2.0), (800.0, 1.0)];

fn lay(sound: &Sound, size: (f32, f32), now: Time) -> (Vec<Item>, f32) {
    lay_with(sound, Again::Always, size, now)
}

fn lay_with(sound: &Sound, again: Again, (width, text): (f32, f32), now: Time) -> (Vec<Item>, f32) {
    let mut items = Vec::new();
    let mut room = Room {
        width,
        height: 780.0,
        top: 0.0,
        at_end: false,
        insets: [24.0, 0.0, 16.0, 0.0],
        rail: 0.0..0.0,
        beside: None,
        typing: false,
        editing: None,
        density: 1.0,
        colors: Colors::LIGHT,
        reduced: false,
        now,
        ruler: &mut FakeStage { scale: text, ..FakeStage::new() },
        measured: &Measured::new(),
        lines: &mut Lines::default(),
        orders: &mut Vec::new(),
    };
    let height = place(sound, again, 100.0, &mut room, &mut items);
    (items, height)
}

fn saved(name: Option<&str>, heard: Option<Heard>) -> Sound {
    Sound::Saved { name: name.map(str::to_owned), length_ms: LENGTH, heard, until_ms: None, before: false }
}

fn importing(name: &str, step: Step, speakers: bool) -> Sound {
    let name = name.to_owned();
    let file = Importing { record: 1, name, step, done_ms: 34, total_ms: 100, ..Importing::default() };
    Sound::Importing { file, speakers }
}

/// `now`에 그린 글. 이어 그린 것은 띄어 적는다.
fn drawn(item: &Item, now: Time) -> String {
    let marks = record(|painter| item.look.draw(now, painter));
    let text = |mark: &Mark| match mark {
        Mark::Glyphs { text, range, .. } => Some(String::from_utf16_lossy(&text.units()[range.clone()])),
        _ => None,
    };
    marks.iter().filter_map(text).collect::<Vec<_>>().join(" ")
}

fn seconds(seconds: u64) -> Time {
    Time::from_secs(seconds)
}

#[test]
fn the_time_is_drawn_once_a_second_until_the_end() {
    let heard = Heard { at_ms: 598_400, since: Some(seconds(10)) };
    let (items, _) = lay(&saved(None, Some(heard)), (360.0, 1.0), seconds(10));
    let Look::Live(look) = &items[0].look else { panic!("the time moves") };
    assert_eq!(drawn(&items[0], seconds(10)), "9:58 / 45:10");
    let next = Time::from_millis(10_600);
    assert_eq!(look.next(seconds(10)), Next::At(next));
    assert_eq!(drawn(&items[0], next), "9:59 / 45:10");
    assert_eq!(look.next(next), Next::At(Time::from_millis(11_600)));
    assert_eq!(drawn(&items[0], Time::from_millis(11_600)), "10:00 / 45:10");
    // 앱이 끝을 알리기 전에 길이를 넘지 않는다.
    let end = seconds(10_000);
    assert_eq!((drawn(&items[0], end), look.next(end)), ("45:10 / 45:10".to_owned(), Next::Rest));
}

#[test]
fn a_stopped_sound_keeps_its_place_and_rests() {
    let heard = Heard { at_ms: 754_000, since: None };
    let (items, _) = lay(&saved(None, Some(heard)), (360.0, 1.0), seconds(10));
    let Look::Live(look) = &items[0].look else { panic!("the button is live") };
    assert_eq!((drawn(&items[0], seconds(90)), look.next(seconds(90))), ("12:34 / 45:10".to_owned(), Next::Rest));
    let node = items[0].node.as_ref().unwrap();
    assert_eq!((node.name.as_str(), node.value.as_deref()), ("듣기, 45분 10초", Some("12:34 / 45:10")));
}

#[test]
fn a_reader_hears_what_the_button_does_and_how_long_the_sound_is() {
    let playing = Heard { at_ms: 0, since: Some(seconds(1)) };
    let read = |name, heard| lay(&saved(name, heard), (360.0, 1.0), seconds(1)).0[0].node.clone().unwrap().name;
    assert_eq!(read(None, None), "듣기, 45분 10초");
    assert_eq!(read(Some("통화.m4a"), None), "통화.m4a 재생, 45분 10초");
    assert_eq!(read(Some("통화.m4a"), Some(playing)), "일시정지");
}

#[test]
fn the_button_and_the_text_below_stay_where_they_are() {
    let playing = Heard { at_ms: 0, since: Some(seconds(1)) };
    for size in SIZES {
        for name in [None, Some("통화.m4a"), Some("주간 회의 녹음 12월 셋째 주.m4a")] {
            let (idle, height) = lay(&saved(name, None), size, seconds(1));
            let (heard, same) = lay(&saved(name, Some(playing)), size, seconds(1));
            assert_eq!((idle[0].rect, height), (heard[0].rect, same), "{size:?} {name:?}");
        }
        // 마친 뒤에 읽던 글이 움직이지 않는다.
        let height = |sound: &Sound| lay_with(sound, Again::Beside, size, seconds(1)).1;
        let [silent, taping] = [Sound::Silent, Sound::Taping].map(|sound| height(&sound));
        assert_eq!([silent, taping], [height(&saved(None, None)); 2], "{size:?}");
    }
}

#[test]
fn everything_fits_and_can_be_pressed() {
    let long = "아주긴파일이름".repeat(12) + ".m4a";
    let hour = Heard { at_ms: 3_599_000, since: Some(seconds(1)) };
    let mut all = vec![Sound::Taping, Sound::Missing("음성 키보드에서는 녹음이 저장되지 않습니다")];
    for name in ["통화.m4a", &long, "مرحبا بكم في الاجتماع.m4a"] {
        all.extend([(None, false), (None, true), (Some(754_000), false), (Some(754_000), true)].map(
            |(until_ms, before)| Sound::Saved {
                name: Some(name.to_owned()),
                length_ms: 35_999_000,
                heard: Some(hour),
                until_ms,
                before,
            },
        ));
        all.extend([None, Some(754_000)].map(|until_ms| Sound::Read { name: name.to_owned(), until_ms }));
        for step in [Step::Copying, Step::Writing, Step::Resting, Step::Splitting] {
            all.extend([true, false].map(|speakers| importing(name, step, speakers)));
        }
    }
    for size in SIZES {
        for sound in &all {
            let (items, height) = lay(sound, size, seconds(1));
            for item in &items {
                let Rect { x, y, w, h } = item.rect;
                let inside = x >= 20.0 && x + w <= size.0 - 20.0 + 0.5 && y >= 100.0 && y + h <= 100.0 + height + 0.5;
                assert!(inside, "{size:?} {sound:?} {:?} {:?} {height}", item.id, item.rect);
                assert!(item.act.is_none() || h >= REACH && w >= REACH, "{size:?} {sound:?} {:?}", item.rect);
                for mark in record(|painter| item.look.draw(seconds(1), painter)) {
                    if let Mark::Glyphs { text, range, left, face, .. } = mark {
                        let mut widths = Vec::new();
                        FakeStage { scale: size.1, ..FakeStage::new() }.widths(&text, face, &mut widths);
                        let right = left + widths[range].iter().sum::<f32>();
                        assert!(right <= w + 1.0, "{size:?} {sound:?} {right} {w}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_file_says_when_the_speakers_come() {
    let read = |sound: &Sound| {
        let (items, _) = lay(sound, (360.0, 1.0), seconds(1));
        let node = items[0].node.clone().unwrap();
        (node.name, node.value.unwrap())
    };
    let owned = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let name = "통화.m4a";
    assert_eq!(read(&importing(name, Step::Writing, true)), owned(name, "34%, 화자 구분은 마지막에 진행됩니다"));
    assert_eq!(read(&importing(name, Step::Splitting, true)), owned(name, "화자를 구분하는 중입니다"));
    assert_eq!(read(&importing(name, Step::Writing, false)), owned(name, "34%"));
    // 글만 바뀌고 자리는 그대로다.
    let rects =
        |step| lay(&importing(name, step, true), (360.0, 1.0), seconds(1)).0.iter().map(|i| i.rect).collect::<Vec<_>>();
    assert_eq!(rects(Step::Writing), rects(Step::Splitting));
}

#[test]
fn a_record_without_a_recording_tells_why() {
    let segment = |at_ms| Segment { at_ms, ..Segment::default() };
    let why = |source, at_ms| missing(&Record { source, segments: vec![segment(at_ms)], ..Record::default() });
    let keyboard = why(Source::Keyboard, None);
    let (lost, unknown) = (why(Source::App, Some(0)), why(Source::App, None));
    assert_eq!(keyboard, Sound::Missing("음성 키보드에서는 녹음이 저장되지 않습니다"));
    assert_eq!(lost, Sound::Missing("녹음이 삭제되었거나 저장되지 않았습니다"));
    assert_eq!(unknown, Sound::Missing("녹음이 없습니다"));
    // 끄고 시작했다가 켠 뒤에 녹음을 지웠으면, 지운 것이 까닭이다.
    let off = |at_ms| missing(&Record { untaped: true, segments: vec![segment(at_ms)], ..Record::default() });
    assert_eq!(off(None), Sound::Missing("녹음 저장이 꺼져 있었습니다"));
    assert_eq!(off(Some(0)), lost);
}

/// 한 줄에 있어야 말하기를 마칠 때 읽던 글이 내려가지 않는다.
#[test]
fn listening_and_transcribing_again_share_a_line_on_a_phone() {
    let hour = Heard { at_ms: 0, since: Some(seconds(1)) };
    for (name, heard) in [(None, None), (None, Some(hour)), (Some("아주 긴 이름의 회의 녹음 파일.m4a"), None)]
    {
        let (items, height) = lay(&saved(name, heard), (360.0, 1.0), seconds(1));
        let [play, again, file @ ..] = &items[..] else { panic!("{} items", items.len()) };
        assert_eq!((play.id, again.id), (Id::one("play"), Id::one("again")));
        assert!(play.rect.x + play.rect.w < again.rect.x && play.rect.y == again.rect.y, "{name:?}");
        assert_eq!((play.rect.w, play.rect.h), (again.rect.w, again.rect.h));
        // 파일의 이름은 버튼의 아래에 적는다.
        assert_eq!(
            (file.len(), height),
            (usize::from(name.is_some()), if name.is_some() { REACH + 32.0 } else { REACH })
        );
    }
    let (items, _) = lay(&saved(None, None), (360.0, 2.0), seconds(1));
    assert!(items[1].rect.y >= items[0].rect.y + items[0].rect.h, "큰 글자에서는 다음 줄에 놓는다");
}
