use super::*;
use crate::{
    flow::{
        Part,
        tests::{Dice, SIZE, ms, part, pending, refined, tails, text, widths},
    },
    paint::Style,
    spring::Place,
    words::tokens,
};

/// 문단마다 조각들. 문단의 사이는 20.
fn blocks(paragraphs: &[Vec<Part>]) -> Vec<Block> {
    let gap = |i: usize| if i == 0 { 0.0 } else { 20.0 };
    let block = |(i, parts): (usize, &Vec<Part>)| Block {
        text: Text::new(parts.clone()),
        gap: gap(i),
        han: Han::System,
        side: Align::Start(0.0),
    };
    paragraphs.iter().enumerate().map(block).collect()
}

/// 시험의 글꼴. 시스템이 줄을 나누는 글은 10자마다 줄을 바꾸고, 글자의 폭은 모두 10이다.
#[derive(Default)]
struct Fixed {
    measured: usize,
    /// 굵은 글꼴이면 폭이 두 배다.
    bold: bool,
}

impl Ruler for Fixed {
    fn metrics(&mut self, _: Face) -> Metrics {
        Metrics { em: SIZE.em, line: SIZE.line, baseline: 22.0, fonts: u32::from(self.bold) }
    }

    fn widths(&mut self, text: &Letters, _: Face, out: &mut Vec<f32>) {
        self.measured += 1;
        let scale = if self.bold { 2.0 } else { 1.0 };
        out.extend(widths(text.units()).into_iter().map(|width| width * scale));
    }

    fn block(&mut self, text: &Letters, _: f32, _: Face) -> Bounds {
        let length = text.units().len();
        let line = ((length - 1) / 10) as f32 * SIZE.line;
        Bounds { height: line + SIZE.line, end: (((length - 1) % 10 + 1) as f32 * 10.0, line) }
    }

    fn block_letter(&mut self, text: &Letters, _: f32, _: Face, (x, y): (f32, f32)) -> Letter {
        let start = (y / SIZE.line) as usize * 10 + (x / 10.0) as usize;
        Letter { start, near: start, hit: start < text.units().len() }
    }

    fn block_spots(&mut self, _: &Letters, _: f32, _: Face, range: Range<usize>, out: &mut Vec<Spot>) {
        for line in range.start / 10..=(range.end - 1) / 10 {
            let range = range.start.max(line * 10)..range.end.min(line * 10 + 10);
            let (x, y) = ((range.start % 10) as f32 * 10.0, line as f32 * SIZE.line);
            out.push(Spot { rect: Rect::new(x, y, range.len() as f32 * 10.0, SIZE.line), range, line });
        }
    }
}

const FACE: Face = Face::new(Style::Prose);

fn change(story: &mut Story, paragraphs: &[Vec<Part>], view: View, now: u64) -> f32 {
    story.show(blocks(paragraphs), &mut Fixed::default(), FACE, SIZE.width, view, ms(now))
}

const TOP: View = View { top: 0.0, height: 600.0, above: 0.0, below: 0.0, at_end: false };

fn story(paragraphs: &[Vec<Part>], view: View) -> Story {
    let mut story = Story::new();
    let old = |part: &Part| Part { fresh: false, ..part.clone() };
    let still: Vec<Vec<Part>> = paragraphs.iter().map(|parts| parts.iter().map(old).collect()).collect();
    change(&mut story, &still, view, 0);
    assert!(!story.moves(ms(0)));
    story
}

/// 화면에 보이는 것. `top`은 스크롤한 자리.
fn seen(story: &Story, top: f32, now: u64) -> Vec<(String, f32, f32, f32)> {
    let mut all = Vec::new();
    story.draw(ms(now), top, TOP.height, |_, piece| all.push((text(&piece), piece.x, piece.y - top, piece.alpha)));
    all
}

fn find(story: &Story, word: &str, top: f32, now: u64) -> (f32, f32, f32) {
    let all = seen(story, top, now);
    let found = all.iter().rev().find(|(text, ..)| text.contains(word));
    let (_, x, y, alpha) = found.unwrap_or_else(|| panic!("no {word:?} at {now} ms: {all:?}"));
    (*x, *y, *alpha)
}

#[test]
fn only_what_changed_is_measured() {
    let mut paragraphs: Vec<Vec<Part>> = (0..50).map(|i| vec![part(i, &format!("{i}번 문단이에요"))]).collect();
    let mut story = story(&paragraphs, TOP);
    paragraphs[3] = vec![part(3, "세 번째 문단이에요")];
    let new = blocks(&paragraphs);
    let mut ruler = Fixed::default();
    assert_eq!(story.unmeasured(&new, &mut ruler, FACE, SIZE.width).count(), 1);
    story.show(new, &mut ruler, FACE, SIZE.width, TOP, ms(0));
    assert_eq!(ruler.measured, 1);
    // 화면을 돌려 폭만 달라지면 다시 재지 않는다.
    story.show(blocks(&paragraphs), &mut ruler, FACE, 100.0, TOP, ms(0));
    assert_eq!(ruler.measured, 1);
    assert!(!story.moves(ms(0)));
}

#[test]
fn paragraphs_that_change_together_share_the_strike() {
    let mut story = story(&[vec![part(1, "음, 내일 봐요")], vec![part(2, "네 시에 봐요")]], TOP);
    let new = [vec![refined(1, "내일 봐요", &["음"])], vec![refined(2, "4시에 봐요", &[])]];
    change(&mut story, &new, TOP, 0);
    assert_eq!(find(&story, "4시에", 0.0, 150).2, 0.0);
    assert!(find(&story, "4시에", 0.0, 200).2 > 0.1);
    assert!(!story.moves(ms(600)));
}

#[test]
fn paragraphs_below_glide_when_the_one_above_changes_height() {
    let mut story = story(&[vec![part(1, "살 것은 우유 달걀")], vec![part(2, "네")]], TOP);
    let list = Part { removed: Some(Vec::new()), ..part(1, "살 것은\n1. 우유\n2. 달걀") };
    let scrolled = change(&mut story, &[vec![list], vec![part(2, "네")]], TOP, 0);
    assert_eq!(scrolled, 0.0);
    assert_eq!(find(&story, "네", 0.0, 0).1, 52.0);
    assert!((60.0..115.0).contains(&find(&story, "네", 0.0, 120).1));
    assert_eq!(find(&story, "네", 0.0, 600), (0.0, 116.0, 1.0));
    assert_eq!(story.height(), 148.0);
}

#[test]
fn what_is_being_read_stays_while_text_above_shrinks() {
    let long = |removed: bool| {
        let text = "다음 주 발표 자료는 목요일까지 만들게요 그리고 회의는 내일 해요";
        if removed {
            refined(1, text, &["어", "그", "음"])
        } else {
            part(1, &format!("어 그 음 음 음 음 {text}"))
        }
    };
    let rest: Vec<Vec<Part>> = (2..40).map(|i| vec![part(i, &format!("{i}번 문단"))]).collect();
    let all = |removed| [vec![vec![long(removed)]], rest.clone()].concat();
    let view = View { top: 116.0, ..TOP };
    let mut story = story(&all(false), view);
    let before = find(&story, "3번", 116.0, 0);
    let scrolled = change(&mut story, &all(true), view, 0);
    assert!(scrolled < 0.0);
    for at in (0..700).step_by(20) {
        let now = find(&story, "3번", 116.0 + scrolled, at);
        assert!((now.1 - before.1).abs() < 0.1, "{now:?} at {at} ms, was {before:?}");
    }
}

#[test]
fn a_line_that_keeps_its_height_on_screen_does_not_waver() {
    // 보던 줄의 위가 한 줄 줄면 문단은 내려가고 그 줄은 문단 안에서 올라간다. 화면에서는 멈춰 있어야 한다.
    let lines =
        "하나 둘 셋 넷 다섯 여섯 일곱 여덟 아홉 열 열하나 열둘 열셋 열넷 열다섯 열여섯 열일곱 열여덟 열아홉 스물";
    let mut story = story(
        &[vec![part(1, &format!("가나다라마바사아자차카타파하거 {lines}"))]],
        View { top: 32.0, height: 60.0, ..TOP },
    );
    let view = View { top: 32.0, height: 60.0, ..TOP };
    let before = find(&story, "하나", 32.0, 0);
    let new = refined(1, lines, &["가나다라마바사아자차카타파하거"]);
    let scrolled = change(&mut story, &[vec![new]], view, 0);
    assert_eq!(scrolled, -32.0);
    for at in (0..700).step_by(10) {
        let now = find(&story, "하나", 0.0, at);
        assert!((now.1 - before.1).abs() < 0.2, "{now:?} at {at} ms, was {before:?}");
    }
}

#[test]
fn text_glides_up_when_the_end_is_followed() {
    let lines: Vec<Vec<Part>> = (0..20).map(|i| vec![part(i, &format!("{i}번 문단"))]).collect();
    let end = View { top: 20.0 * 52.0 - 20.0 - 600.0, at_end: true, ..TOP };
    let mut story = story(&lines, end);
    let before = find(&story, "19번", end.top, 0).1;
    let scrolled = change(&mut story, &[lines, vec![vec![pending(20, "네")]]].concat(), end, 0);
    assert_eq!(scrolled, 52.0);
    let top = end.top + scrolled;
    assert_eq!(find(&story, "19번", top, 0).1, before);
    assert!((before - 51.0..before - 5.0).contains(&find(&story, "19번", top, 100).1));
    assert_eq!(find(&story, "19번", top, 600).1, before - 52.0);
}

#[test]
fn a_paragraph_that_splits_off_glides_from_where_it_was() {
    let parts = [part(1, "내일 봐요."), part(2, "네.")];
    let mut story = story(&[parts.to_vec()], TOP);
    change(&mut story, &[vec![parts[0].clone()], vec![parts[1].clone()]], TOP, 0);
    assert_eq!(find(&story, "네.", 0.0, 0), (100.0, 0.0, 1.0));
    let midway = find(&story, "네.", 0.0, 100);
    assert!((1.0..99.0).contains(&midway.0) && (1.0..51.0).contains(&midway.1));
    assert_eq!(find(&story, "네.", 0.0, 600), (0.0, 52.0, 1.0));
}

#[test]
fn far_text_changes_at_once() {
    let mut paragraphs: Vec<Vec<Part>> = (0..50).map(|i| vec![part(i, &format!("음, {i}번 문단"))]).collect();
    let mut story = story(&paragraphs, TOP);
    paragraphs[40] = vec![refined(40, "40번 문단", &["음"])];
    change(&mut story, &paragraphs, TOP, 0);
    assert!(!story.moves(ms(0)));
    assert_eq!(find(&story, "40번", 1900.0, 0).0, 0.0);
}

#[test]
fn reduced_motion_shows_the_result_at_once() {
    let mut story = story(&[vec![part(1, "음, 내일 봐요")]], TOP);
    story.reduced = true;
    change(&mut story, &[vec![refined(1, "내일 봐요", &["음"])]], TOP, 0);
    assert!(!story.moves(ms(0)));
    assert_eq!(seen(&story, 0.0, 0), [("내일 봐요".to_owned(), 0.0, 0.0, 1.0)]);
}

/// 낱말째 움직이던 조각마다 화면에서의 자리와 속도, 투명도.
fn on_screen(story: &Story, top: f32, now: Duration) -> HashMap<usize, (String, Place, Place, f32)> {
    let sum = |a: Place, b: Place| Place { at: a.at + b.at, velocity: a.velocity + b.velocity };
    let still = Track::rest(0.0);
    let flows = story.paras.iter().filter_map(|para| Some((&para.x, &para.y, para.flow.as_ref()?)));
    let words = flows.flat_map(|(x, y, flow)| {
        let words = flow.parts.iter().flat_map(|shown| &shown.words).flat_map(|word| &word.bits);
        words.chain(&flow.leaving).map(move |bit| (x, y, bit))
    });
    words
        .chain(story.leaving.iter().map(|bit| (&still, &still, bit)))
        .map(|(left, above, bit)| {
            let y = sum(above.at(now), bit.y.at(now));
            let text = String::from_utf16_lossy(&bit.source.letters.units()[bit.range.clone()]);
            let place = (text, sum(left.at(now), bit.x.at(now)), Place { at: y.at - top, ..y }, bit.alpha.at(now).at);
            (bit.id, place)
        })
        .collect()
}

#[test]
fn stories_keep_their_place_and_end_where_a_fresh_one_would() {
    let mut dice = Dice(2026);
    let mut compared = 0;
    for round in 0..200 {
        let mut texts: Vec<Part> =
            (0..12).map(|i| Part { key: (i, 0), ..dice.text("오늘 회의는 여기까지 해요") }).collect();
        let mut cuts: Vec<bool> = texts.iter().map(|_| dice.roll(2) == 0).collect();
        let arrange = |texts: &[Part], cuts: &[bool]| {
            let mut all: Vec<Vec<Part>> = Vec::new();
            for (part, cut) in texts.iter().zip(cuts) {
                match all.last_mut().filter(|_| !cut) {
                    Some(last) => last.push(part.clone()),
                    None => all.push(vec![part.clone()]),
                }
            }
            all
        };
        let mut view = View { top: dice.roll(300) as f32, height: 300.0, at_end: round % 4 == 0, ..TOP };
        let mut story = story(&arrange(&texts, &cuts), view);
        view.top = view.within(view.top, story.height());
        let mut now = 0;
        for _ in 0..10 {
            now += dice.roll(400) as u64;
            let (first, count) = (dice.roll(texts.len()), dice.roll(4));
            for i in (0..=count).map(|i| (first + i * 5) % 12) {
                let before = crate::words::concat(&texts[i].tokens);
                texts[i] = Part { key: texts[i].key, ..dice.text(&before) };
            }
            // 문단이 나뉘면 줄을 다시 나눠 문단째 옮긴다. 그때는 낱말이 이어지지 않아도 된다.
            let cut = dice.roll(4) == 0;
            if cut {
                let i = dice.roll(cuts.len());
                cuts[i] = !cuts[i];
            }
            let before = on_screen(&story, view.top, ms(now));
            let moving = story.moves(ms(now));
            let tails: Vec<_> = story.paras.iter().filter_map(|para| para.flow.as_ref()).flat_map(tails).collect();
            view.top += change(&mut story, &arrange(&texts, &cuts), view, now);
            let after = on_screen(&story, view.top, ms(now));
            for (id, (text, x, y, alpha)) in before.iter().filter(|(_, (.., alpha))| moving && *alpha > 0.02) {
                let Some((_, new_x, new_y, new_alpha)) = after.get(id) else {
                    // 멈춘 낱말은 이웃과 합쳐 그리기도 한다.
                    let covers = |(line, left, top, _): &(String, f32, f32, f32)| {
                        line.contains(text.as_str()) && *left <= x.at + 0.1 && (top - y.at).abs() < 0.1
                    };
                    let on_screen = (-SIZE.line..view.height).contains(&y.at);
                    let drawn = || seen(&story, view.top, now).iter().any(covers);
                    assert!(
                        cut || !on_screen || tails.contains(id) || drawn(),
                        "{round}: {text} vanished from {x:?} {y:?}"
                    );
                    continue;
                };
                let same = |a: &Place, b: &Place| (a.at - b.at).abs() < 0.1;
                assert!(same(x, new_x) && same(y, new_y), "{round}: {text} {x:?} {y:?} -> {new_x:?} {new_y:?}");
                assert!((alpha - new_alpha).abs() < 0.01, "{round}: {text} {alpha} -> {new_alpha}");
                compared += 1;
            }
        }
        let end = story.until.as_millis() as u64 + 1;
        assert!(end <= now + 1500, "round {round} moves for {} ms", end - now);
        let fresh = self::story(&arrange(&texts, &cuts), view);
        let whole = |story: &Story| {
            let mut all = Vec::new();
            let end = if story.until.is_zero() { 0 } else { end };
            story.draw(ms(end), 0.0, 1e5, |_, piece| {
                all.push(format!("{} {:.1} {:.1} {:.2}", text(&piece), piece.x, piece.y, piece.ink))
            });
            all
        };
        assert_eq!(whole(&story), whole(&fresh), "round {round}");
        assert_eq!(story.height(), fresh.height());
    }
    assert!(compared > 50_000, "only {compared} words were compared");
}

#[test]
fn a_touch_finds_the_letter_and_its_part() {
    let list = part(3, "살 것은\n1. 우유\n2. 달걀");
    let story = story(&[vec![part(1, "내일 봐요."), part(2, "네, 좋아요.")], vec![list]], TOP);
    let hit = |x: f32, y: f32| {
        let hit = story.at(x, y, &mut Fixed::default()).unwrap();
        (hit.index, hit.at, hit.key.0, hit.on_text)
    };
    assert_eq!(hit(5.0, 10.0), (0, 0, 1, true));
    assert_eq!(hit(15.0, 10.0), (0, 1, 1, true));
    // 다음 조각의 첫 글자는 왼쪽 절반을 눌러도 다음 조각이다.
    assert_eq!(hit(106.0, 10.0), (0, 7, 2, true));
    // 줄의 옆과 문단의 사이는 가장 가까운 글자로 답하지만 글 위는 아니다.
    assert_eq!(hit(310.0, 10.0), (0, 14, 2, false));
    assert_eq!(hit(5.0, 40.0), (0, 0, 1, false));
    assert_eq!(hit(-5.0, -20.0), (0, 0, 1, false));
    // 목록의 표지와 글.
    assert_eq!(hit(4.0, 52.0 + 40.0), (1, 5, 3, true));
    assert_eq!(hit(32.0, 52.0 + 40.0), (1, 8, 3, true));
    assert_eq!(hit(5.0, 9000.0).0, 1);
    assert_eq!(Story::new().at(0.0, 0.0, &mut Fixed::default()), None);
}

#[test]
fn a_touch_tells_apart_parts_without_a_space_between() {
    let story = story(&[vec![part(1, "今日は。"), part(2, "明日も。")]], TOP);
    let key = |x: f32| story.at(x, 10.0, &mut Fixed::default()).map(|hit| (hit.at, hit.key.0));
    assert_eq!(key(78.0), Some((4, 1)));
    assert_eq!(key(82.0), Some((4, 2)));
}

#[test]
fn a_range_is_told_line_by_line_where_it_will_be() {
    let mut story = story(&[vec![part(1, "네")], vec![part(2, "다음 주 발표 자료는 목요일까지 만들게요")]], TOP);
    let spots = |story: &Story, range| {
        story
            .spots(1, range, &mut Fixed::default())
            .into_iter()
            .map(|Spot { range, rect: Rect { x, y, w, h }, .. }| (range, x, y, w, h))
            .collect::<Vec<_>>()
    };
    let all = [(0..17, 0.0, 52.0, 280.0, 32.0), (18..22, 0.0, 84.0, 80.0, 32.0)];
    assert_eq!(spots(&story, 0..22), all);
    assert_eq!(spots(&story, 3..6), [(3..6, 45.0, 52.0, 45.0, 32.0)]);
    assert_eq!(spots(&story, 14..19), [(14..17, 220.0, 52.0, 60.0, 32.0), (18..19, 0.0, 84.0, 20.0, 32.0)]);
    // 움직이는 중에는 다 움직인 뒤의 자리다.
    change(&mut story, &[vec![part(1, "네\n네")], vec![part(2, "다음 주 발표 자료는 목요일까지 만들게요")]], TOP, 0);
    assert_eq!(spots(&story, 0..1), [(0..1, 0.0, 84.0, 20.0, 32.0)]);
    assert_eq!(story.spots(7, 0..1, &mut Fixed::default()).len(), 0);
}

#[test]
fn text_laid_out_by_the_system_is_asked_about_and_does_not_move() {
    // 12자와 9자. 10자마다 줄이 바뀐다.
    let struck = Part {
        tokens: tokens("مرحبا بكم في", std::slice::from_ref(&(0.."مرحبا ".len()))), ..part(1, "")
    };
    let mut story = story(&[vec![struck, pending(2, "اهلا وسهلا")], vec![part(3, "네")]], TOP);
    let ruler = &mut Fixed::default();
    assert_eq!(story.height(), 96.0 + 20.0 + 32.0);
    assert_eq!(seen(&story, 0.0, 0), [("네".to_owned(), 0.0, 116.0, 1.0)]);
    let hit = |x, y, ruler: &mut Fixed| story.at(x, y, ruler).map(|hit| (hit.at, hit.key.0, hit.on_text));
    assert_eq!(hit(5.0, 10.0, ruler), Some((0, 1, true)));
    assert_eq!(hit(35.0, 40.0, ruler), Some((13, 2, true)));
    let lines: Vec<_> = story.spots(0, 8..14, ruler).into_iter().map(|spot| (spot.line, spot.range)).collect();
    assert_eq!(lines, [(0, 8..10), (1, 10..14)]);
    let tone = |range, ink, strike| Tone { range, ink, strike };
    assert_eq!(story.tones(0), [tone(0..6, 0.0, true), tone(6..13, 1.0, false), tone(13..23, 0.0, false)]);
    // 바뀌어도 그 문단에는 움직이는 조각이 없고, 아래 문단은 이어서 움직인다.
    change(&mut story, &[vec![part(1, "안녕하세요")], vec![part(3, "네")]], TOP, 0);
    assert_eq!(find(&story, "안녕하세요", 0.0, 0), (0.0, 0.0, 1.0));
    assert_eq!(find(&story, "네", 0.0, 0).1, 116.0);
    assert_eq!(find(&story, "네", 0.0, 600).1, 52.0);
    // 듣는 점은 시스템이 알려 준 끝에 있다.
    change(&mut story, &[vec![part(1, "مرحبا بكم في")]], TOP, 1000);
    assert_eq!(story.caret(ms(1000)).map(|caret| (caret.x, caret.y)), Some((20.0, 32.0)));
}

#[test]
fn another_font_is_measured_again() {
    let text = [vec![part(1, "내일 봐요")]];
    let mut story = story(&text, TOP);
    let bold = &mut Fixed { bold: true, ..Fixed::default() };
    assert_eq!(story.unmeasured(&blocks(&text), bold, FACE, SIZE.width).count(), 1);
    story.show(blocks(&text), bold, FACE, SIZE.width, TOP, ms(0));
    assert_eq!(bold.measured, 1);
    assert_eq!(story.spots(0, 0..5, bold)[0].rect.w, 170.0);
    assert_eq!(story.unmeasured(&blocks(&text), bold, FACE, SIZE.width).count(), 0);
}

#[test]
fn paragraphs_choose_their_own_han() {
    let text = [vec![part(1, "直す")], vec![part(2, "直接")]];
    let mut story = story(&text, TOP);
    let mut new = blocks(&text);
    new[0].han = Han::Japanese;
    let ruler = &mut Fixed::default();
    assert_eq!(story.unmeasured(&new, ruler, FACE, SIZE.width).count(), 1);
    story.show(new, ruler, FACE, SIZE.width, TOP, ms(0));
    let faces: Vec<_> = story.paragraphs(ms(0)).map(|frame| frame.face.han).collect();
    assert_eq!(faces, [Han::Japanese, Han::System]);
    let mut drawn = Vec::new();
    story.draw(ms(0), 0.0, 600.0, |_, piece| drawn.push(piece.face.han));
    assert_eq!(drawn, faces);
}

#[test]
fn an_empty_paragraph_holds_the_place_of_its_first_word() {
    let mut story = story(&[vec![part(1, "네")]], TOP);
    change(&mut story, &[vec![part(1, "네")], vec![pending(2, "")]], TOP, 0);
    assert_eq!(story.height(), 84.0);
    let hit = story.at(5.0, 60.0, &mut Fixed::default()).unwrap();
    assert_eq!((hit.index, hit.at, hit.key.0, hit.on_text), (1, 0, 2, false));
    change(&mut story, &[vec![part(1, "네")], vec![pending(2, "좋아요")]], TOP, 100);
    assert_eq!(story.height(), 84.0);
}

#[test]
fn text_is_not_lost_when_a_name_is_used_twice() {
    let twice = [vec![part(1, "하나")], vec![part(1, "하나")]];
    let mut story = story(&twice, TOP);
    for now in [0, 1000] {
        change(&mut story, &twice, TOP, now);
        assert_eq!(seen(&story, 0.0, now + 900).len(), 2);
    }
}

#[test]
fn a_touch_on_an_empty_line_is_the_end_of_the_line_above() {
    let story = story(&[vec![part(1, "살 것\n\n우유")]], TOP);
    let hit = story.at(5.0, 40.0, &mut Fixed::default()).unwrap();
    assert_eq!((hit.at, hit.on_text), (3, false));
}

#[test]
fn a_new_width_asks_for_a_new_drawing() {
    let text = [vec![part(1, "다음 주 발표 자료는")]];
    let mut story = story(&text, TOP);
    let version = |story: &Story| story.paragraphs(ms(0)).next().unwrap().version;
    let before = version(&story);
    story.show(blocks(&text), &mut Fixed::default(), FACE, 100.0, TOP, ms(0));
    assert_ne!(version(&story), before);
}

#[test]
fn a_paragraph_that_only_moves_keeps_its_drawing() {
    let mut story = story(&[vec![part(1, "살 것은 우유 달걀")], vec![part(2, "네")]], TOP);
    let ids = |story: &Story, now| story.paragraphs(ms(now)).map(|frame| frame.version).collect::<Vec<_>>();
    let before = ids(&story, 0);
    let list = Part { removed: Some(Vec::new()), ..part(1, "살 것은\n1. 우유\n2. 달걀") };
    change(&mut story, &[vec![list], vec![part(2, "네")]], TOP, 0);
    let after = ids(&story, 0);
    assert!(before[0] != after[0] && before[1] == after[1]);
    let untils: Vec<_> = story.paragraphs(ms(0)).map(|frame| frame.until).collect();
    assert!(untils[0] > ms(100) && untils[1].is_zero());
    assert!(story.paragraphs(ms(100)).nth(1).unwrap().y > 52.0);
    // 문단만 그린 것을 제자리에 놓으면 전체를 그린 것과 같다.
    let mut whole = Vec::new();
    story.draw(ms(100), 0.0, 600.0, |index, piece| whole.push((index, text(&piece), piece.x, piece.y)));
    let mut apart = Vec::new();
    for frame in story.paragraphs(ms(100)) {
        story.draw_paragraph(frame.index, ms(100), |piece| {
            apart.push((Some(frame.index), text(&piece), piece.x + frame.x, piece.y + frame.y));
        });
    }
    assert_eq!(whole, apart);
}

#[test]
fn turning_the_screen_and_back_keeps_the_place() {
    let long = "오늘 회의는 세 시에 시작하고 네 시에 끝납니다 모두 늦지 않게 와 주세요 ".repeat(6);
    let paragraphs: Vec<_> = (0..12).map(|i| vec![part(i, long.trim_end())]).collect();
    let show = |story: &mut Story, width: f32, height: f32, top: f32| {
        let view = View { top, height, ..TOP };
        top + story.show(blocks(&paragraphs), &mut Fixed::default(), FACE, width, view, ms(0))
    };
    let mut story = story(&paragraphs, TOP);
    let end = story.height() - TOP.height;
    // 줄의 가운데에서 멈춘 곳과 맨 끝을 함께 본다. 넓은 줄에서는 끝까지 스크롤해도 읽던 줄이 맨 위에 오지 않는다.
    for from in [0.0, 100.0, 1_010.0, 2_345.0, end - 40.0, end] {
        let mut top = from;
        for _ in 0..3 {
            for (width, height) in [(730.0, 200.0), (SIZE.width, TOP.height)] {
                top = show(&mut story, width, height, top);
            }
            assert!((top - from).abs() < 0.5, "{from} became {top}");
        }
    }
    // 돌린 뒤에 스크롤했으면 그 자리를 따른다.
    let wide = show(&mut story, 730.0, 200.0, 1_010.0) + 320.0;
    let read = story.first_line(wide).unwrap();
    let back = show(&mut story, SIZE.width, TOP.height, wide);
    let now = story.first_line(back).unwrap();
    assert!(now.0 == read.0 && now.2 <= read.2 && read.2 - now.2 < 25, "{read:?} became {now:?}");
}

/// 오른쪽에 붙인 문단은 가장 긴 줄이 오른쪽 끝에 닿고, 누르는 자리와 고르는 자리도 함께 간다.
#[test]
fn a_paragraph_on_the_far_side_touches_it_with_its_longest_line() {
    let view = TOP;
    let block = |key: i32, text: &str, side| Block {
        text: Text::new(vec![Part { fresh: false, ..part(key, text) }]),
        gap: 20.0,
        han: Han::System,
        side,
    };
    let show = |story: &mut Story, blocks, now| {
        story.show(blocks, &mut Fixed::default(), FACE, SIZE.width, view, ms(now));
    };
    let mut story = Story::new();
    show(&mut story, vec![block(0, "가나다", Align::Start(0.0)), block(1, "가나", Align::End(320.0))], 0);
    let place = |story: &Story, at| {
        let frames: Vec<_> = story.paragraphs(ms(at)).map(|frame| (frame.x, frame.rest_x, frame.width)).collect();
        frames
    };
    assert_eq!(place(&story, 0), [(0.0, 0.0, 60.0), (280.0, 280.0, 40.0)]);
    let top = story.paragraphs(ms(0)).nth(1).unwrap().rest;
    assert_eq!(story.spots(1, 0..2, &mut Fixed::default())[0].rect, Rect::new(280.0, top, 40.0, SIZE.line));
    let hit = story.at(305.0, top + 5.0, &mut Fixed::default()).unwrap();
    assert_eq!((hit.index, hit.on_text), (1, true));
    assert!(!story.at(100.0, top + 5.0, &mut Fixed::default()).unwrap().on_text);

    // 글이 그대로여도 쪽이 바뀌면 옮겨 간다.
    show(&mut story, vec![block(0, "가나다", Align::End(320.0)), block(1, "가나", Align::End(320.0))], 100);
    assert_eq!(place(&story, 100)[0], (0.0, 260.0, 60.0));
    assert_eq!(place(&story, 2_000)[0].0, 260.0);
    // 글이 자라면 왼쪽으로 넓어지고, 여러 줄이면 가장 긴 줄에 맞춘다.
    show(&mut story, vec![block(0, "가나다", Align::End(320.0)), block(1, "가나다라마", Align::End(320.0))], 3_000);
    assert_eq!(place(&story, 5_000)[1], (220.0, 220.0, 100.0));
    show(&mut story, vec![block(0, "가나다\n가", Align::End(320.0))], 6_000);
    assert_eq!(place(&story, 8_000)[0], (260.0, 260.0, 60.0));
}
