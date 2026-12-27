//! 겹친 글의 줄이 화면의 줄과 같은 자리에 있고, 고른 범위가 원래 글로 돌아가는지 확인한다.

use verbatim_core::paint::{Face, Letters, Rect, Spot, Style};
use verbatim_screen::{Cover, TextBlock};

/// 줄마다의 글과 자리로 문단을 만든다. 줄 사이에는 공백이 하나 있다.
fn block(top: f32, left: f32, lines: &[&str]) -> TextBlock {
    let (mut spots, mut at) = (Vec::new(), 0);
    for (line, text) in lines.iter().enumerate() {
        let end = at + text.encode_utf16().count();
        let rect = Rect::new(left, top + line as f32 * 30.0, text.chars().count() as f32 * 10.0, 30.0);
        spots.push(Spot { range: at..end, line, rect });
        at = end + 1;
    }
    TextBlock { letters: Letters::from(lines.join(" ").as_str()), face: Face::new(Style::Body), spots }
}

fn shown(cover: &Cover) -> String {
    String::from_utf16(&cover.units).unwrap()
}

#[test]
fn every_row_is_where_the_screen_drew_it() {
    let blocks = [block(100.0, 24.0, &["첫 줄", "둘째 줄"]), block(180.4, 24.0, &["다음 문단"])];
    let cover = Cover::new(&blocks).unwrap();
    assert_eq!(shown(&cover), "첫 줄\n둘째 줄\n\n다음 문단");
    let heights: Vec<_> = cover.rows.iter().map(|row| row.height).collect();
    // 100, 130, 160에서 끝난 뒤 20을 비우고 180에서 다시 시작한다.
    assert_eq!(heights, [30, 30, 20, 30]);
    assert_eq!((cover.left, cover.top, cover.width, cover.height()), (24.0, 100, 50.0, 110));
    assert_eq!(cover.rows.last().unwrap().range.end, cover.units.len());
}

#[test]
fn rounding_does_not_add_up() {
    let mut long = block(0.0, 0.0, &["가"; 200]);
    for spot in &mut long.spots {
        (spot.rect.y, spot.rect.h) = (spot.line as f32 * 30.4, 30.4);
    }
    let cover = Cover::new(&[long]).unwrap();
    assert_eq!(cover.rows.len(), 200);
    assert_eq!(cover.height(), 6080);
}

#[test]
fn copied_text_has_no_breaks_of_the_screen() {
    let blocks = [block(0.0, 0.0, &["오늘 새 화면에서", "글을 골랐다"]), block(80.0, 0.0, &["다음 문단"])];
    let cover = Cover::new(&blocks).unwrap();
    assert_eq!(cover.text(&blocks, 0..cover.units.len()), "오늘 새 화면에서 글을 골랐다\n다음 문단");
    let (from, to) = (cover.place((0, 5)), cover.place((0, 12)));
    assert_eq!(cover.text(&blocks, from..to), "화면에서 글을");
    // 빈 줄만 고르면 글이 없다.
    let gap = &cover.rows[2];
    assert_eq!(cover.text(&blocks, gap.range.clone()), "");
}

#[test]
fn places_survive_the_round_trip() {
    let blocks = [block(0.0, 0.0, &["Galaxy S25에서", "🙂 확인"]), block(90.0, 0.0, &["끝"])];
    let cover = Cover::new(&blocks).unwrap();
    for (index, block) in blocks.iter().enumerate() {
        for spot in &block.spots {
            for unit in spot.range.clone() {
                assert_eq!(cover.units[cover.place((index, unit))], block.letters.units()[unit]);
            }
        }
    }
    // 줄 끝의 공백은 그 줄의 끝이다.
    assert_eq!(cover.units[cover.place((0, blocks[0].spots[0].range.end))], u16::from(b'\n'));
}

#[test]
fn list_marks_keep_their_distance_from_the_text() {
    let mut item = block(0.0, 24.0, &["1. 물 사기", "그리고 우유"]);
    let first = item.spots.remove(0);
    let mark = Spot { range: 0..2, rect: Rect::new(24.0, 0.0, 14.0, 30.0), ..first.clone() };
    let text = Spot { range: 3..first.range.end, rect: Rect::new(50.0, 0.0, 60.0, 30.0), ..first };
    item.spots.splice(0..0, [mark, text]);
    item.spots[2].rect.x = 50.0;
    let blocks = [item];
    let cover = Cover::new(&blocks).unwrap();
    assert_eq!(shown(&cover), "1.\t물 사기\n그리고 우유");
    assert_eq!((cover.rows[0].indent, cover.rows[0].tab), (0, Some(26)));
    assert_eq!((cover.rows[1].indent, cover.rows[1].tab), (26, None));
    assert_eq!(cover.text(&blocks, 0..cover.units.len()), "1. 물 사기 그리고 우유");
}

#[test]
fn rows_written_backwards_are_measured_from_the_right() {
    let mut arabic = block(0.0, 0.0, &["شغل الآن", "Wi-Fi ثم"]);
    // 폭 300에서 오른쪽에 맞춘 줄.
    arabic.spots.iter_mut().for_each(|spot| spot.rect.x = 300.0 - spot.rect.w);
    let blocks = [arabic, block(80.0, 0.0, &["Hello مرحبا"])];
    let cover = Cover::new(&blocks).unwrap();
    // 로마자로 시작하는 줄도 앞에 둔 글자 때문에 오른쪽에서 시작한다.
    assert_eq!(shown(&cover), "\u{200f}شغل الآن\n\u{200f}Wi-Fi ثم\n\n\u{200e}Hello مرحبا");
    let rows: Vec<_> = cover.rows.iter().map(|row| (row.indent, row.leftward)).collect();
    assert_eq!(rows, [(0, true), (0, true), (0, false), (0, false)]);
    let (from, to) = (cover.place((0, 9)), cover.place((0, 14)));
    assert_eq!(cover.text(&blocks, from..to), "Wi-Fi");
    assert_eq!(cover.text(&blocks, 0..cover.units.len()), "شغل الآن Wi-Fi ثم\nHello مرحبا");
}

#[test]
fn mixed_directions_are_not_a_list_mark() {
    let mut mixed = block(0.0, 0.0, &["شغل Wi-Fi الآن"]);
    let whole = mixed.spots[0].clone();
    let part = |range: std::ops::Range<usize>, x: f32| Spot {
        rect: Rect { x, w: range.len() as f32 * 10.0, ..whole.rect },
        range,
        ..whole.clone()
    };
    mixed.spots = vec![part(0..4, 100.0), part(4..9, 50.0), part(9..14, 0.0)];
    let cover = Cover::new(&[mixed]).unwrap();
    assert_eq!(shown(&cover), "\u{200f}شغل Wi-Fi الآن");
    assert_eq!((cover.rows[0].tab, cover.rows[0].indent), (None, 0));
}

#[test]
fn nothing_to_select_makes_no_cover() {
    assert_eq!(Cover::new(&[]), None);
    assert_eq!(Cover::new(&[TextBlock { spots: Vec::new(), ..block(0.0, 0.0, &["가"]) }]), None);
}
