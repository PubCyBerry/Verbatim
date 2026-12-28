use verbatim_core::paint::Ruler;

use super::*;
use crate::{
    fake::FakeStage,
    mark::{Mark, record},
    page::{Lines, Measured},
};

const LENGTH: u64 = 2_710_000;

/// 폭과 글자 크기.
const SIZES: [(f32, f32); 6] = [(320.0, 1.0), (320.0, 2.0), (360.0, 1.0), (360.0, 1.3), (360.0, 2.0), (800.0, 1.0)];

fn lay(sound: &Sound, (width, text): (f32, f32), now: Time) -> (Vec<Item>, f32) {
    let mut items = Vec::new();
    let mut room = Room {
        width,
        height: 780.0,
        top: 0.0,
        at_end: false,
        insets: [24.0, 0.0, 16.0, 0.0],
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
    let height = place(sound, 100.0, &mut room, &mut items);
    (items, height)
}

fn saved(heard: Option<Heard>) -> Sound {
    Sound::Saved { length_ms: LENGTH, heard }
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
    let (items, _) = lay(&saved(Some(heard)), (360.0, 1.0), seconds(10));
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
    let (items, _) = lay(&saved(Some(heard)), (360.0, 1.0), seconds(10));
    let Look::Live(look) = &items[0].look else { panic!("the button is live") };
    assert_eq!((drawn(&items[0], seconds(90)), look.next(seconds(90))), ("12:34 / 45:10".to_owned(), Next::Rest));
    let node = items[0].node.as_ref().unwrap();
    assert_eq!((node.name.as_str(), node.value.as_deref()), ("녹음 듣기, 45분 10초", Some("12:34 / 45:10")));
}

#[test]
fn a_reader_hears_what_the_button_does_and_how_long_the_sound_is() {
    let playing = Heard { at_ms: 0, since: Some(seconds(1)) };
    let read = |heard| lay(&saved(heard), (360.0, 1.0), seconds(1)).0[0].node.clone().unwrap().name;
    assert_eq!(read(None), "녹음 듣기, 45분 10초");
    assert_eq!(read(Some(playing)), "듣기 멈추기");
}

#[test]
fn the_button_and_the_text_below_stay_where_they_are() {
    let playing = Heard { at_ms: 0, since: Some(seconds(1)) };
    for size in SIZES {
        let (idle, height) = lay(&saved(None), size, seconds(1));
        let (heard, same) = lay(&saved(Some(playing)), size, seconds(1));
        assert_eq!((idle[0].rect, height), (heard[0].rect, same), "{size:?}");
        // 마친 뒤에 읽던 글이 움직이지 않는다.
        let height = |sound: &Sound| lay(sound, size, seconds(1)).1;
        let [silent, taping] = [Sound::Silent, Sound::Taping].map(|sound| height(&sound));
        assert_eq!([silent, taping], [height(&saved(None)); 2], "{size:?}");
    }
}

#[test]
fn everything_fits_and_can_be_pressed() {
    let hour = Heard { at_ms: 3_599_000, since: Some(seconds(1)) };
    let all = [Sound::Taping, Sound::Saved { length_ms: 35_999_000, heard: Some(hour) }];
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
