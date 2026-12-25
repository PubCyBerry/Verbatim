use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::{spring::Place, words::tokens};

pub(super) const SIZE: Size = Size { width: 320.0, em: 20.0, line: 32.0 };

pub(super) fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// 한글은 20, 공백은 5, 나머지는 10.
pub(super) fn widths(units: &[u16]) -> Vec<f32> {
    let width = |unit: &u16| match *unit {
        0x20 | 0x0a => 5.0,
        unit if unit < 0x80 => 10.0,
        _ => 20.0,
    };
    units.iter().map(width).collect()
}

pub(super) fn part(key: i32, text: &str) -> Part {
    Part { key: (key, 0), tokens: tokens(text, &[]), removed: None, pending: false, fresh: true }
}

/// 조각을 구별하는 번호. 이어서 움직이는 조각은 글이 바뀌어도 번호가 같다.
pub fn next_id() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(super) fn pending(key: i32, text: &str) -> Part {
    Part { pending: true, ..part(key, text) }
}

/// 글 다듬기가 `removed`의 낱말을 뺀 글.
pub(super) fn refined(key: i32, text: &str, removed: &[&str]) -> Part {
    Part { removed: Some(removed.iter().map(|word| (*word).to_owned()).collect()), ..part(key, text) }
}

fn paragraph(parts: Vec<Part>) -> Paragraph {
    let text = Text::new(parts.into_iter().map(|part| Part { fresh: false, ..part }).collect());
    let widths = widths(text.letters.units());
    Paragraph::new(text, &widths, SIZE, ms(0))
}

fn show(paragraph: &mut Paragraph, parts: Vec<Part>, now: u64) {
    let text = Text::new(parts);
    let widths = widths(text.letters.units());
    paragraph.show(text, &widths, SIZE, ms(now));
}

pub(super) fn text(piece: &Piece) -> String {
    String::from_utf16_lossy(&piece.letters.units()[piece.range.clone()])
}

/// 그 시각에 `word`를 그리는 조각. 같은 글이 여럿이면 뒤에 그리는 것부터.
fn pieces<'a>(paragraph: &'a Paragraph, word: &str, now: u64) -> Vec<Piece<'a>> {
    let mut found = Vec::new();
    paragraph.draw(ms(now), |piece| {
        if text(&piece) == word {
            found.push(piece);
        }
    });
    found.reverse();
    found
}

fn piece<'a>(paragraph: &'a Paragraph, word: &str, now: u64) -> Piece<'a> {
    let mut found = pieces(paragraph, word, now);
    assert!(!found.is_empty(), "no {word:?} at {now} ms: {}", drawn(paragraph, now));
    found.swap_remove(0)
}

/// 그 시각에 그리는 것을 모두 적은 것. `글@왼쪽,위`.
fn drawn(paragraph: &Paragraph, now: u64) -> String {
    let mut all = Vec::new();
    paragraph.draw(ms(now), |piece| {
        let Piece { x, y, scale, shown, alpha, ink, strike, .. } = piece;
        let mut line = format!("{}@{x:.0},{y:.0}", text(&piece));
        for (name, value, usual) in [
            ("scale", scale, 1.0),
            ("shown", shown, 1.0),
            ("alpha", alpha, 1.0),
            ("ink", ink, 1.0),
            ("strike", strike, 0.0),
        ] {
            if (value - usual).abs() > 1e-3 {
                line += &format!(" {name}={value:.2}");
            }
        }
        all.push(line);
    });
    all.join(" | ")
}

fn stepped(scale: f32) -> f32 {
    (scale * 64.0).round() / 64.0
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.02
}

#[test]
fn text_that_was_already_there_does_not_move() {
    let still = paragraph(vec![part(1, "다음 주 발표 자료는 목요일까지 만들게요."), part(2, "네.")]);
    assert!(!still.moves(ms(0)));
    assert_eq!(drawn(&still, 0), "다음 주 발표 자료는 목요일까지@0,0 | 만들게요. 네.@0,32");
    assert_eq!(still.height(), 64.0);
}

#[test]
fn new_words_rise_one_after_another() {
    let mut flow = paragraph(vec![pending(1, "다음 주")]);
    show(&mut flow, vec![pending(1, "다음 주 발표 자료는")], 1000);
    assert_eq!(piece(&flow, "다음 주", 1000).x, 0.0);
    let first = piece(&flow, "발표", 1000);
    assert_eq!((first.y, first.scale, first.alpha), (RISE * 20.0, stepped(SMALL), 0.0));
    // 둘뿐이면 간격은 STEP_MS의 끝인 60 ms다.
    assert_eq!(piece(&flow, "자료는", 1060).alpha, 0.0);
    assert!(piece(&flow, "발표", 1060).alpha > 0.2);
    assert!(piece(&flow, "자료는", 1100).alpha > 0.0);
    assert_eq!(drawn(&flow, 1700), "다음 주 발표 자료는@0,0 ink=0.00");
    assert!(!flow.moves(ms(1700)));
}

#[test]
fn a_long_result_still_appears_at_once() {
    let long = "가 ".repeat(80);
    let mut flow = paragraph(vec![]);
    show(&mut flow, vec![part(1, long.trim())], 0);
    // 80개가 6 ms 간격으로 나타난다.
    assert!(flow.moves(ms(480)) && !flow.moves(ms(480 + 440)));
}

#[test]
fn a_longer_word_keeps_its_beginning() {
    let mut flow = paragraph(vec![pending(1, "자료는 보낼")]);
    show(&mut flow, vec![pending(1, "자료는 보낼게요.")], 0);
    let (kept, grown) = (piece(&flow, "자료는 보낼", 0), piece(&flow, "게요.", 0));
    assert_eq!((kept.x, kept.alpha), (0.0, 1.0));
    assert_eq!((grown.x, grown.alpha), (105.0, 0.0));
    assert_eq!(drawn(&flow, 600), "자료는 보낼게요.@0,0 ink=0.00");
}

#[test]
fn a_corrected_word_appears_in_its_place() {
    let mut flow = paragraph(vec![pending(1, "발표는 세 시")]);
    show(&mut flow, vec![pending(1, "발표를 네 세 시")], 0);
    let corrected = piece(&flow, "발표를", 0);
    assert_eq!((corrected.x, corrected.y, corrected.scale, corrected.alpha), (0.0, 0.0, stepped(NEARLY), 0.0));
    assert!(pieces(&flow, "발표는", 0).is_empty());
    // 뒤의 낱말은 있던 곳에서 새 낱말의 폭만큼 밀려난다.
    assert!(near(piece(&flow, "세", 0).x, 65.0));
    assert!((66.0..90.0).contains(&piece(&flow, "세", 60).x));
    assert_eq!(piece(&flow, "발표를 네 세 시", 600).x, 0.0);
}

#[test]
fn removed_words_are_struck_then_folded_while_the_rest_waits() {
    let mut flow = paragraph(vec![part(1, "음, 내일 그 봐요")]);
    show(&mut flow, vec![refined(1, "내일 봐요", &["음", "그"])], 1000);
    // 첫 줄이 먼저 그어지고, 150 ms에는 모두 그어져 있다. 그동안 나머지는 움직이지 않는다.
    let (first, second) = (piece(&flow, "음,", 1060), piece(&flow, "그", 1060));
    assert!(first.strike > second.strike && second.strike > 0.0);
    for word in ["음,", "그"] {
        let struck = piece(&flow, word, 1150);
        assert_eq!((struck.strike, struck.shown, struck.ink), (1.0, 1.0, 0.0), "{word}");
    }
    for at in [1000, 1075, 1150] {
        assert!(near(piece(&flow, "내일", at).x, 35.0), "{}", drawn(&flow, at));
        assert!(near(piece(&flow, "봐요", at).x, 105.0));
    }
    // 접히는 낱말의 오른쪽 끝과 다가오는 낱말의 왼쪽 끝은 같은 스프링을 따른다.
    let (folding, coming) = (piece(&flow, "음,", 1200), piece(&flow, "내일", 1200));
    assert!((0.1..0.9).contains(&folding.shown));
    assert!((folding.shown - coming.x / 35.0).abs() < 0.02, "{} {}", folding.shown, coming.x);
    assert_eq!(drawn(&flow, 1600), "내일 봐요@0,0");
    assert!(!flow.moves(ms(1600)));
}

#[test]
fn a_new_notation_takes_the_place_of_the_old() {
    let mut flow = paragraph(vec![part(1, "내일 네 시에 봐요")]);
    show(&mut flow, vec![refined(1, "내일 4시에 봐요", &[])], 0);
    let (old, new) = (piece(&flow, "네", 60), piece(&flow, "4시에", 60));
    assert!(old.y < 0.0 && old.alpha < 0.8 && old.strike == 0.0);
    assert!(new.y > 0.0 && new.alpha > 0.2 && new.x == 45.0);
    assert_eq!(drawn(&flow, 600), "내일 4시에 봐요@0,0");
}

#[test]
fn everything_that_changes_together_leaves_together() {
    let mut flow = paragraph(vec![part(1, "회의는 세 시"), part(2, "아니 네 시에 해요")]);
    let new = vec![refined(1, "회의는", &["세", "시"]), refined(2, "4시에 해요", &["아니"])];
    show(&mut flow, new, 0);
    assert_eq!(piece(&flow, "4시에", 150).alpha, 0.0);
    assert!(near(piece(&flow, "해요", 150).x, 230.0));
    assert!(piece(&flow, "4시에", 200).alpha > 0.1 && piece(&flow, "해요", 200).x < 220.0);
    assert_eq!(drawn(&flow, 600), "회의는 4시에 해요@0,0");
}

#[test]
fn words_that_change_lines_do_not_cross_the_text() {
    let mut flow = paragraph(vec![part(1, "어 그 다음 주 발표 자료는 목요일까지 만들게요")]);
    show(&mut flow, vec![refined(1, "다음 주 발표 자료는 목요일까지 만들게요", &["어", "그"])], 0);
    assert_eq!(drawn(&flow, 600), "다음 주 발표 자료는 목요일까지@0,0 | 만들게요@0,32");
    // "목요일까지"는 둘째 줄에서 첫 줄로 올라간다.
    for at in 151..600 {
        for piece in pieces(&flow, "목요일까지", at) {
            assert!(piece.x == 180.0 || piece.x == 0.0 && piece.y <= 32.0, "{} at {at}", drawn(&flow, at));
        }
    }
    let both = pieces(&flow, "목요일까지", 190);
    assert_eq!(both.len(), 2);
}

#[test]
fn a_list_unfolds_from_where_the_words_were() {
    let mut flow = paragraph(vec![part(1, "살 것은 첫째 우유 둘째 달걀")]);
    let list = Part { removed: Some(Vec::new()), ..part(1, "살 것은\n1. 우유\n2. 달걀") };
    show(&mut flow, vec![list], 0);
    let start = piece(&flow, "달걀", 0);
    assert_eq!((start.x, start.y), (205.0, 0.0));
    let midway = piece(&flow, "달걀", 80);
    assert!((31.0..204.0).contains(&midway.x) && (1.0..63.0).contains(&midway.y));
    assert_eq!(drawn(&flow, 600), "살 것은@0,0 | 1.@0,32 | 우유@30,32 | 2.@0,64 | 달걀@30,64");
}

#[test]
fn confirmed_text_darkens_from_the_beginning() {
    let mut flow = paragraph(vec![pending(1, "다음 주 발표 자료는")]);
    show(&mut flow, vec![part(1, "다음 주 발표 자료는")], 0);
    let inks: Vec<f32> = ["다음", "주", "발표", "자료는"].map(|word| piece(&flow, word, 100).ink).to_vec();
    assert!(inks.windows(2).all(|pair| pair[0] > pair[1] && pair[1] > 0.0), "{inks:?}");
    assert_eq!(drawn(&flow, 280 + 3 * 14), "다음 주 발표 자료는@0,0");
}

#[test]
fn what_was_said_unfolds_struck_and_folds_without_drawing_again() {
    let said = "음, 내일 봐요";
    let as_said =
        || Part { tokens: tokens(said, std::slice::from_ref(&(0.."음, ".len()))), ..refined(1, "", &["음"]) };
    let mut flow = paragraph(vec![refined(1, "내일 봐요", &["음"])]);
    show(&mut flow, vec![as_said()], 0);
    let unfolding = piece(&flow, "음,", 60);
    assert!((0.1..0.9).contains(&unfolding.shown) && unfolding.strike == 1.0);
    assert_eq!(drawn(&flow, 600), "음,@0,0 ink=0.00 strike=1.00 | 내일 봐요@35,0");

    show(&mut flow, vec![refined(1, "내일 봐요", &["음"])], 1000);
    let folding = piece(&flow, "음,", 1060);
    assert!(folding.shown < 0.9 && folding.strike == 1.0);
    assert_eq!(drawn(&flow, 1600), "내일 봐요@0,0");
}

#[test]
fn a_change_during_the_strike_waits_for_it() {
    let mut flow = paragraph(vec![part(1, "음, 내일 봐요")]);
    show(&mut flow, vec![refined(1, "내일 봐요", &["음"])], 0);
    show(&mut flow, vec![refined(1, "내일 봐요", &["음"]), pending(2, "네")], 60);
    assert_eq!(piece(&flow, "네", 150).alpha, 0.0);
    assert!(piece(&flow, "네", 200).alpha > 0.0);
    // 또 줄을 긋는 것이 오면 먼저 기다리던 것도 함께 미룬다.
    let mut flow = paragraph(vec![part(1, "음, 내일 봐요"), part(2, "어 네")]);
    show(&mut flow, vec![refined(1, "내일 봐요", &["음"]), part(2, "어 네")], 0);
    show(&mut flow, vec![refined(1, "내일 봐요", &["음"]), refined(2, "네", &["어"])], 100);
    assert!(near(piece(&flow, "내일", 250).x, 35.0) && piece(&flow, "음,", 250).shown == 1.0);
    assert!(piece(&flow, "내일", 300).x < 30.0 && piece(&flow, "음,", 300).shown < 0.9);
}

#[test]
fn a_word_can_break_over_two_lines_and_come_back() {
    let long = "가나다라마바사아자차카타파하거너더러";
    let mut flow = paragraph(vec![pending(1, &long[..45])]);
    show(&mut flow, vec![pending(1, long)], 0);
    let end = drawn(&flow, 900);
    assert_eq!(end, "가나다라마바사아자차카타파하거너@0,0 ink=0.00 | 더러@0,32 ink=0.00");
    show(&mut flow, vec![pending(1, &long[..45])], 1000);
    assert_eq!(drawn(&flow, 1900), "가나다라마바사아자차카타파하거@0,0 ink=0.00");
}

#[test]
fn a_word_that_changes_lines_and_grows_stays_whole() {
    let mut flow = paragraph(vec![pending(1, "어 그 다음 주 발표 자료는 목요일까지")]);
    show(&mut flow, vec![refined(1, "다음 주 발표 자료는 목요일까지.", &["어", "그"])], 0);
    let arriving = piece(&flow, "목요일까지.", 200);
    assert!(arriving.scale < 1.0 && (0.1..0.9).contains(&arriving.alpha));
}

#[test]
fn the_caret_goes_along_when_a_list_unfolds() {
    let mut flow = paragraph(vec![part(1, "살 것은 첫째 우유 둘째 달걀")]);
    let list = Part { removed: Some(Vec::new()), ..part(1, "살 것은\n1. 우유\n2. 달걀") };
    show(&mut flow, vec![list], 0);
    let midway = flow.caret(ms(80));
    assert!((71.0..244.0).contains(&midway.x) && (1.0..63.0).contains(&midway.y) && midway.alpha == 1.0);
    assert_eq!(flow.caret(ms(600)), Caret { x: 70.0, y: 64.0, scale: 1.0, alpha: 1.0 });
}

#[test]
fn the_caret_follows_the_last_word() {
    let mut flow = paragraph(vec![pending(1, "다음")]);
    assert_eq!(flow.caret(ms(0)), Caret { x: 40.0, y: 0.0, scale: 1.0, alpha: 1.0 });
    show(&mut flow, vec![pending(1, "다음 주")], 0);
    // 새 낱말이 나타나는 자리를 지나지 않는다.
    assert_eq!(flow.caret(ms(0)), Caret { x: 65.0, y: 0.0, scale: 1.0, alpha: 1.0 });
    show(&mut flow, vec![pending(1, "다음 주 발표 자료는 목요일까지 만들게요")], 1000);
    let moved = flow.caret(ms(1000));
    assert_eq!((moved.x, moved.alpha), (80.0, 0.0));
    assert_eq!(flow.caret(ms(1900)), Caret { x: 80.0, y: 32.0, scale: 1.0, alpha: 1.0 });
}

#[test]
fn another_width_is_laid_out_at_once() {
    let mut flow = paragraph(vec![part(1, "다음 주 발표 자료는")]);
    let text = Text::new(vec![part(1, "다음 주 발표 자료는")]);
    let widths = widths(text.letters.units());
    flow.show(text, &widths, Size { width: 100.0, ..SIZE }, ms(0));
    assert!(!flow.moves(ms(0)));
    assert_eq!(drawn(&flow, 0), "다음 주@0,0 | 발표@0,32 | 자료는@0,64");
}

/// 되풀이해도 같은 순서로 나오는 수.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % sides
    }

    /// 말하는 도중처럼 끝에 낱말이 붙거나, 다듬을 때처럼 가운데가 빠지고 바뀌는 글.
    pub(super) fn text(&mut self, before: &str) -> Part {
        const WORDS: [&str; 12] = [
            "음,",
            "어",
            "그",
            "내일",
            "네",
            "4시에",
            "회의는",
            "발표자료는",
            "on-device",
            "목요일까지",
            "今日は",
            "가나다라마바사아자차카타파하",
        ];
        let mut words: Vec<String> = before.split(' ').filter(|word| !word.is_empty()).map(str::to_owned).collect();
        // 앞 글의 낱말을 모두 적어 두면, 없어진 말은 언제나 글 다듬기가 뺀 말이다.
        let removed = tokens(before, &[]).iter().map(|token| crate::words::stem(token.word()).to_owned()).collect();
        for _ in 0..=self.roll(4) {
            let at = self.roll(words.len() + 1);
            match self.roll(5) {
                0 | 1 => words.push(WORDS[self.roll(WORDS.len())].to_owned()),
                2 if at < words.len() => drop(words.remove(at)),
                3 if at < words.len() => words[at] = WORDS[self.roll(WORDS.len())].to_owned(),
                4 if at < words.len() => words[at].push(['요', '.', '\n'][self.roll(3)]),
                _ => words.insert(at, WORDS[self.roll(WORDS.len())].to_owned()),
            }
        }
        let text = words.join(" ");
        let part = if self.roll(2) == 0 { pending(1, &text) } else { part(1, &text) };
        Part { removed: Some(removed), ..part }
    }
}

/// 낱말의 뒷부분인 조각의 번호. 남는 낱말의 뒤가 바뀌면 흔적 없이 바꾼다.
pub(super) fn tails(flow: &Paragraph) -> Vec<usize> {
    let words = flow.parts.iter().flat_map(|shown| &shown.words);
    let tails = words.flat_map(|word| word.bits.iter().filter(|bit| bit.range.start > word.start));
    tails.map(|bit| bit.id).collect()
}

/// 조각마다의 번호, 글, 값과 속도.
fn state(flow: &Paragraph, now: Duration) -> Vec<(usize, String, [Place; 7])> {
    let words = flow.parts.iter().flat_map(|shown| &shown.words).flat_map(|word| &word.bits);
    let text = |bit: &Bit| String::from_utf16_lossy(&bit.source.letters.units()[bit.range.clone()]);
    words.chain(&flow.leaving).map(|bit| (bit.id, text(bit), bit.tracks().map(|track| track.at(now)))).collect()
}

#[test]
fn a_change_at_any_moment_breaks_neither_place_nor_speed() {
    let mut dice = Dice(7);
    let (mut kept, mut cut) = (0, 0);
    for _ in 0..300 {
        let mut flow = paragraph(vec![]);
        let (mut before, mut now) = (String::new(), 0);
        for _ in 0..12 {
            now += dice.roll(400) as u64;
            let mut new = dice.text(&before);
            new.removed = new.removed.filter(|_| dice.roll(2) == 0);
            before = crate::words::concat(&new.tokens);
            let removed = new.removed.clone().unwrap_or_default();
            let (old, tails) = (state(&flow, ms(now)), tails(&flow));
            show(&mut flow, vec![new], now);
            let new = state(&flow, ms(now));
            for (id, text, tracks) in old.iter().filter(|(.., tracks)| tracks[4].at > 0.02) {
                let Some((_, new_text, after)) = new.iter().find(|(other, ..)| other == id) else {
                    // 고쳐 들은 말만 흔적 없이 바꾼다. 글 다듬기가 뺀 말은 줄을 긋고 접는다.
                    let word = crate::words::stem(text);
                    assert!(tails.contains(id) || removed.iter().all(|removed| removed != word), "{text} vanished");
                    cut += 1;
                    continue;
                };
                // 뒤가 바뀌면 앞부분만 남고, 나란히 멈춘 조각은 하나로 합친다.
                let joined = new_text.starts_with(text) && tracks.iter().all(|track| track.velocity == 0.0);
                assert!(text.starts_with(new_text.as_str()) || joined, "{text} became {new_text}");
                for (i, (a, b)) in tracks.iter().zip(after).enumerate() {
                    assert!((a.at - b.at).abs() < 0.02, "{text}, track {i}: {a:?} became {b:?}");
                    // 자리, 크기, 폭은 속도도 잇는다. 투명도와 색은 값만 잇는다.
                    assert!(i >= 4 || (a.velocity - b.velocity).abs() < 1.0, "{text}, track {i}: {a:?} became {b:?}");
                }
                kept += 1;
            }
        }
    }
    assert!(kept > 10_000 && cut * 5 < kept, "{kept} words went on and {cut} were replaced");
}

#[test]
fn it_ends_where_a_fresh_layout_would_put_it() {
    let mut dice = Dice(99);
    for round in 0..300 {
        let mut flow = paragraph(vec![]);
        let (mut before, mut now, mut last) = (String::new(), 0, None);
        for _ in 0..8 {
            now += dice.roll(500) as u64;
            let mut new = dice.text(&before);
            new.removed = new.removed.filter(|_| dice.roll(2) == 0);
            before = crate::words::concat(&new.tokens);
            last = Some(new.clone());
            show(&mut flow, vec![new], now);
        }
        assert!(flow.until <= ms(now + 1400), "round {round} moves until {:?} from {now}", flow.until);
        let end = flow.until.as_millis() as u64 + 1;
        assert!(!flow.moves(ms(end)));
        let fresh = paragraph(last.into_iter().collect());
        assert_eq!(drawn(&flow, end), drawn(&fresh, 0), "round {round}: {before:?}");
        assert_eq!(flow.caret(ms(end)), fresh.caret(ms(0)));
        assert_eq!(flow.height(), fresh.height());
    }
}

#[test]
fn parts_are_joined_as_their_language_writes_them() {
    let joined = |parts: &[&str]| {
        let parts = parts.iter().enumerate().map(|(i, text)| part(i as i32, text)).collect();
        String::from_utf16_lossy(Text::new(parts).letters.units())
    };
    assert_eq!(joined(&["오늘 회의는", "네 시예요."]), "오늘 회의는 네 시예요.");
    assert_eq!(joined(&["今日は。", "明日も。"]), "今日は。明日も。");
    assert_eq!(joined(&["네.", "", "좋아요."]), "네. 좋아요.");
    assert_eq!(joined(&["1. 우유\n", "네."]), "1. 우유\n네.");
}

#[test]
fn only_the_lines_through_the_words_can_change_without_motion() {
    let said = "음, 내일 봐요";
    let struck = Part { tokens: tokens(said, std::slice::from_ref(&(0.."음, ".len()))), ..part(1, "") };
    let mut flow = paragraph(vec![struck]);
    show(&mut flow, vec![part(1, said)], 0);
    assert!(!flow.moves(ms(0)));
    assert_eq!(drawn(&flow, 0), "음, 내일 봐요@0,0");
}

#[test]
fn sizes_change_in_steps() {
    let mut flow = paragraph(vec![]);
    show(&mut flow, vec![pending(1, "다음")], 0);
    for at in 0..400 {
        for piece in pieces(&flow, "다음", at) {
            assert_eq!((piece.scale * 64.0).fract(), 0.0);
        }
    }
    assert_eq!(piece(&flow, "다음", 600).scale, 1.0);
}

#[test]
fn letters_made_of_several_codes_change_whole() {
    // 폭은 한 덩어리의 첫 부호에만 있다.
    let set = |flow: &mut Paragraph, text: &str, now| {
        let text = Text::new(vec![pending(1, text)]);
        let units = text.letters.units();
        let mut widths = vec![0.0; units.len()];
        widths[0] = 20.0;
        flow.show(text, &widths, SIZE, ms(now));
    };
    for (old, new) in [("👨\u{200d}👩\u{200d}👧", "👨\u{200d}👩\u{200d}👦"), ("👍", "👍🏽"), ("👍", "👎")]
    {
        let mut flow = paragraph(vec![]);
        set(&mut flow, old, 0);
        set(&mut flow, new, 1000);
        for at in (1000..1700).step_by(10) {
            flow.draw(ms(at), |piece| assert!([old, new].contains(&text(&piece).as_str()), "{:?}", text(&piece)));
        }
    }
}
