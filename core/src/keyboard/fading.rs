//! 나타나고 사라지는 것. 그리는 것에 이름([`Part`])과 내용의 열쇠를 주면, 내용이 바뀔 때 앞의 것은 옅어지고 새것은 나타난다.
//!
//! 상태를 바꾸는 쪽은 움직임을 생각하지 않아도 된다. 마지막으로 그린 것을 적어 두었다가, 다음에 그리지 않거나 열쇠가 달라졌으면 그것을 옅게
//! 그린다.

use std::time::Duration;

use super::{
    paint::{Align, Canvas, Color, Faded, Icon, Rect, Step, Type},
    sliding::{Lane, pushed},
};
use crate::spring::{FADE_IN, FADE_OUT, GLIDE, Place};

/// 함께 나타나고 사라지는 한 덩어리.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// 위의 줄에 알리는 글.
    Notice,
    /// 위의 줄의 제안한 낱말.
    Suggestions,
    /// 음성 판에서 알리는 글을 담는 알약과, 그 글.
    Pill,
    Words,
    Paste,
    Undo,
    /// 고리의 말하는 언어.
    Speech,
    /// 위의 줄의 언어의 이름, 음성 판을 여는 버튼, 이모지 버튼, 마이크 버튼, 늦어지는 정리를 알리는 글.
    Language,
    Voice,
    Emojis,
    Mic,
    Arranging,
    /// 듣는 동안의 버리기와 완료, 막대 안의 파형.
    Discard,
    Done,
    Wave,
    /// 붙여넣을 내용을 보여 주는 알약과 그 안의 것. 열쇠에 복사한 글을 적지 않는다.
    Clip,
    Clipped,
    /// 언어의 목록에서 고른 언어.
    Chosen,
}

/// 다른 자리로 옮길 때 옅어지지 않고 줄의 위쪽 끝으로 들어가고, 새 자리의 아래쪽 끝에서 나오는 것. 함께 위로 움직이므로 서로 만나지 않는다. 모서리로 가려면 마이크 버튼을 지나가야 한다.
fn is_lifted(part: Part) -> bool {
    matches!(part, Part::Paste | Part::Undo)
}

/// 지금 그리는 위의 줄.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub rect: Rect,
    /// 버튼을 모은 쪽의 이름.
    pub side: &'static str,
    /// 마이크 버튼의 왼쪽과 오른쪽의 빈 곳.
    pub lanes: [Lane; 2],
}

/// 줄의 끝으로 들어간 자리.
#[derive(Clone, Copy, Debug)]
struct Lift {
    row: Rect,
    /// 아래쪽 끝에 있는지 여부. 위쪽 끝이면 거짓이다.
    below: bool,
}

impl Lift {
    /// 줄의 끝으로 들어간 만큼 옮겨 그린다. `seen`은 나온 정도(0~1)이고 `aside`는 옆으로 밀린 거리다.
    fn draw(&self, canvas: &mut dyn Canvas, [seen, fade]: [f32; 2], aside: f32, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        let far = self.row.h * (1.0 - seen * seen * (3.0 - 2.0 * seen));
        let moved = (aside, if self.below { far } else { -far });
        canvas.clipped(self.row, &mut |canvas| {
            draw(&mut Faded { canvas, fade, scale: 1.0, center: (0.0, 0.0), moved });
        });
    }
}

/// 떠 있는 것이 나타날 때의 크기.
const SMALL: f32 = 0.92;

/// 적어 둔 그림 하나.
#[derive(Clone, Debug)]
enum Mark {
    Fill(Rect, f32, Color),
    /// 크기와 선의 굵기.
    Icon(Icon, (f32, f32), [f32; 2], Color),
    Shape(Vec<Step>, f32, Color),
    Picture(Rect, f32, f32),
    Text(String, (f32, f32), Align, Type, Color),
    Clipped(Rect, Vec<Mark>),
}

impl Mark {
    /// 아래로 `down`만큼 옮긴다.
    fn sink(&mut self, down: f32) {
        match self {
            Self::Fill(rect, ..) | Self::Picture(rect, ..) => rect.y += down,
            Self::Icon(_, (_, y), ..) | Self::Text(_, (_, y), ..) => *y += down,
            Self::Shape(steps, ..) => steps.iter_mut().for_each(|step| match step {
                Step::Move(_, y) | Step::Line(_, y) => *y += down,
                Step::Curve([_, a, _, b, _, c]) => [a, b, c].into_iter().for_each(|y| *y += down),
                Step::Close => {}
            }),
            Self::Clipped(rect, marks) => {
                rect.y += down;
                marks.iter_mut().for_each(|mark| mark.sink(down));
            }
        }
    }
}

/// 가장 진한 것의 진하기.
fn strength(marks: &[Mark]) -> f32 {
    let alpha = |color: &Color| (color.0 >> 24) as f32 / 255.0;
    let of = |mark: &Mark| match mark {
        Mark::Fill(.., color) | Mark::Icon(.., color) | Mark::Shape(.., color) | Mark::Text(.., color) => alpha(color),
        Mark::Picture(.., alpha) => *alpha,
        Mark::Clipped(_, marks) => strength(marks),
    };
    marks.iter().map(of).fold(0.0, f32::max)
}

/// 글과 그림이 놓인 곳의 왼쪽 끝과 오른쪽 끝. 바탕은 뺀다.
fn spans(marks: &[Mark], canvas: &mut dyn Canvas) -> Vec<(f32, f32)> {
    let mut spans = Vec::new();
    for mark in marks {
        match mark {
            Mark::Icon(_, (x, _), [size, _], _) => spans.push((x - size / 2.0, x + size / 2.0)),
            Mark::Picture(rect, ..) => spans.push((rect.x, rect.x + rect.w)),
            Mark::Text(text, (x, _), align, kind, _) => {
                let wide = canvas.width(text, *kind);
                let from = match align {
                    Align::Start => *x,
                    Align::Center => x - wide / 2.0,
                    Align::End => x - wide,
                };
                spans.push((from, from + wide));
            }
            Mark::Clipped(rect, marks) => {
                let inside = |(from, to): (f32, f32)| (from.max(rect.x), to.min(rect.x + rect.w));
                spans.extend(self::spans(marks, canvas).into_iter().map(inside));
            }
            Mark::Fill(..) | Mark::Shape(..) => {}
        }
    }
    spans
}

fn replay(marks: &[Mark], canvas: &mut dyn Canvas) {
    for mark in marks {
        match mark {
            Mark::Fill(rect, radius, color) => canvas.round_rect(*rect, *radius, *color),
            Mark::Icon(icon, center, [size, line], color) => canvas.icon(*icon, *center, *size, *line, *color),
            Mark::Shape(steps, round, color) => canvas.shape(steps, *round, *color),
            Mark::Picture(rect, radius, alpha) => canvas.picture(*rect, *radius, *alpha),
            Mark::Text(text, at, align, kind, color) => canvas.text(text, *at, *align, *kind, *color),
            Mark::Clipped(rect, marks) => canvas.clipped(*rect, &mut |canvas| replay(marks, canvas)),
        }
    }
}

/// 그리면서 적는 그림판.
struct Tape<'a> {
    canvas: &'a mut dyn Canvas,
    marks: Vec<Mark>,
}

impl Canvas for Tape<'_> {
    fn round_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.marks.push(Mark::Fill(rect, radius, color));
        self.canvas.round_rect(rect, radius, color);
    }

    fn icon(&mut self, icon: Icon, center: (f32, f32), size: f32, line: f32, color: Color) {
        self.marks.push(Mark::Icon(icon, center, [size, line], color));
        self.canvas.icon(icon, center, size, line, color);
    }

    fn shape(&mut self, steps: &[Step], round: f32, color: Color) {
        self.marks.push(Mark::Shape(steps.to_vec(), round, color));
        self.canvas.shape(steps, round, color);
    }

    fn picture(&mut self, rect: Rect, radius: f32, alpha: f32) {
        self.marks.push(Mark::Picture(rect, radius, alpha));
        self.canvas.picture(rect, radius, alpha);
    }

    fn text(&mut self, text: &str, at: (f32, f32), align: Align, kind: Type, color: Color) {
        self.marks.push(Mark::Text(text.to_owned(), at, align, kind, color));
        self.canvas.text(text, at, align, kind, color);
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        self.canvas.width(text, kind)
    }

    fn ink(&mut self, text: &str, kind: Type) -> Rect {
        self.canvas.ink(text, kind)
    }

    fn clipped(&mut self, rect: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        let marks = &mut self.marks;
        self.canvas.clipped(rect, &mut |canvas| {
            let mut tape = Tape { canvas, marks: Vec::new() };
            draw(&mut tape);
            marks.push(Mark::Clipped(rect, tape.marks));
        });
    }
}

#[derive(Debug)]
struct Slot {
    part: Part,
    key: String,
    /// 나타나기 시작한 때.
    since: i64,
    /// 이번에 그렸는지 여부.
    drawn: bool,
    marks: Vec<Mark>,
    /// 위의 줄에서 나타났으면 그때 버튼을 모은 쪽의 이름. 쪽이 달라졌을 때만 옮겨 간 것이다.
    side: Option<&'static str>,
    /// 앞의 자리에서 옮겨 와 줄의 끝에서 나오고 있으면 그 끝.
    lifted: Option<Lift>,
}

/// 옅어지고 있는 것.
#[derive(Debug)]
struct Leaving {
    part: Part,
    key: String,
    since: i64,
    /// 옅어지기 시작할 때의 진하기.
    alpha: f32,
    marks: Vec<Mark>,
    /// 다른 자리로 옮겨 가 줄의 끝으로 들어가고 있으면 그 끝과, 마이크 버튼의 오른쪽에 있었는지 여부.
    lifted: Option<(Lift, bool)>,
}

impl Leaving {
    fn alpha(&self, now: u64) -> f32 {
        // 들어가는 것은 빨리 움직이면 한 프레임에 없어진 것으로 보인다.
        self.alpha * (1.0 - spent(self.since, if self.lifted.is_some() { FADE_IN } else { FADE_OUT }, now))
    }
}

/// `since`부터 `whole` 가운데 지난 정도(0~1).
fn spent(since: i64, whole: Duration, now: u64) -> f32 {
    ((now as i64 - since) as f32 / whole.as_millis() as f32).clamp(0.0, 1.0)
}

#[derive(Debug, Default)]
pub struct Fades {
    slots: Vec<Slot>,
    leaving: Vec<Leaving>,
    /// 이모지 판을 열며 위의 줄을 치웠으면, 그때 버튼을 모은 쪽의 이름.
    cleared: Option<&'static str>,
    /// 한 번이라도 다 그렸는지 여부. 처음 보이는 것은 키보드가 열리는 것이라 하나씩 나타나지 않는다.
    begun: bool,
    /// 움직임이 끝나는 때.
    until: u64,
    /// 위의 줄. 음성 판에는 없다.
    row: Option<Row>,
}

impl Fades {
    /// 아직 그려야 할 것이 있는지 여부.
    pub fn moves(&self, now: u64) -> bool {
        now < self.until
    }

    /// 키보드의 높이가 바뀌어 화면에서 같은 자리가 `down`만큼 아래가 되었다.
    pub fn sink(&mut self, down: f32) {
        let rows = self.slots.iter_mut().filter_map(|slot| slot.lifted.as_mut());
        let rows = rows.chain(self.leaving.iter_mut().filter_map(|old| old.lifted.as_mut().map(|(row, _)| row)));
        rows.for_each(|lift| lift.row.y += down);
        let slots = self.slots.iter_mut().map(|slot| &mut slot.marks);
        let leaving = self.leaving.iter_mut().map(|old| &mut old.marks);
        slots.chain(leaving).flatten().for_each(|mark| mark.sink(down));
    }

    /// 이번에 그리는 위의 줄을 적는다. 줄의 것을 그리기 전에 부른다. 음성 판이면 `None`이다.
    pub fn set_row(&mut self, row: Option<Row>) {
        self.row = row;
    }

    /// 이모지 판을 열 때 위의 줄에 있던 것을 옅어지는 것 없이 없앤다.
    pub fn clear_row(&mut self, open: Option<&'static str>) {
        if open.is_some() && self.cleared != open {
            let row = |part| is_in_row(part) || matches!(part, Part::Mic | Part::Voice | Part::Emojis | Part::Words);
            self.slots.retain(|slot| !row(slot.part));
            self.leaving.retain(|old| !row(old.part));
        }
        self.cleared = open;
    }

    /// 옅어지고 있던 `part`를 바로 없앤다.
    pub fn leave_behind(&mut self, part: Part) {
        self.leaving.retain(|old| old.part != part);
    }

    /// 다른 것이 `part`를 이어받아 그린다. 둘로 보이지 않게 옅어지는 것 없이 없앤다.
    pub fn hand_over(&mut self, part: Part, key: &str) {
        self.slots.retain(|slot| slot.part != part || slot.key != key);
        self.leaving.retain(|old| old.part != part || old.key != key);
    }

    /// 열쇠가 `key`인 `part`가 나타난 정도(0~1). 아직 한 번도 그리지 않았으면 다 나타난 것으로 본다.
    pub fn seen(&self, (part, key): (Part, &str), now: u64) -> f32 {
        if !self.begun {
            return 1.0;
        }
        let slots = self.slots.iter().filter(|slot| slot.part == part && slot.key == key);
        slots.map(|slot| spent(slot.since, FADE_IN, now)).fold(0.0, f32::max)
    }

    /// 사라지고 있는 `part`가 아직 보이는 정도(0~1).
    pub fn going(&self, part: Part, now: u64) -> f32 {
        self.leaving.iter().filter(|old| old.part == part).map(|old| old.alpha(now)).fold(0.0, f32::max)
    }

    /// `part`를 지금 그리고 있는지 여부.
    pub fn has(&self, part: Part) -> bool {
        self.slots.iter().any(|slot| slot.part == part)
    }

    /// `slot`을 그린 뒤에 버튼을 모은 쪽이 바뀌었는지 여부.
    fn crosses(&self, slot: &Slot) -> bool {
        slot.side.zip(self.row).is_some_and(|(side, row)| side != row.side)
    }

    /// `part`를 이번에 그린다. 진하기와 크기를 돌려준다. `key`가 다르면 다른 것으로 본다.
    fn enter(&mut self, part: Part, key: &str, grows: bool, still: bool, now: u64) -> (f32, f32, Option<Lift>) {
        let known = self.slots.iter_mut().find(|slot| slot.part == part && slot.key == key);
        let (since, lifted) = match known {
            Some(slot) => {
                slot.drawn = true;
                slot.side = self.row.map(|row| row.side);
                (slot.since, slot.lifted)
            }
            None => {
                let (full, now) = (FADE_IN.as_millis() as i64, now as i64);
                let words = matches!(part, Part::Words | Part::Notice | Part::Clipped | Part::Suggestions);
                // 알림과 붙여넣을 내용도 자리가 같다.
                let row = |part| matches!(part, Part::Notice | Part::Clipped | Part::Words);
                let same = |other: Part| other == part || row(other) && row(part);
                let there = self.slots.iter().any(|slot| same(slot.part)).then_some(now);
                let going = self.leaving.iter().filter(|old| same(old.part)).map(|old| old.since).max();
                // 앞의 글이 다 사라지는 때.
                let clear = there.max(going).filter(|_| words).map(|since| since + FADE_OUT.as_millis() as i64);
                // 사라지던 것이 돌아오면 그 진하기에서 이어 간다.
                // 글이 아닌 것은 그사이에 자리나 진하기가 바뀌었을 수 있으므로 새로 나타난다.
                let same_again = |old: &Leaving| (words || old.lifted.is_some()) && old.part == part && old.key == key;
                let back = self.leaving.iter().position(same_again);
                let back = back.map(|at| self.leaving.remove(at));
                // 들어가던 것이 돌아오면 그 끝에서 다시 나온다.
                let again = back.as_ref().and_then(|old| old.lifted).map(|(lift, _)| lift);
                let moves = |slot: &Slot| slot.part == part && slot.key != key && self.crosses(slot);
                let fresh = self.row.filter(|_| is_lifted(part) && self.slots.iter().any(moves));
                let lifted = again.or(fresh.map(|row| Lift { row: row.rect, below: true }));
                let whole = |old: &Leaving| if lifted.is_some() { 1.0 } else { strength(&old.marks) };
                let alpha = back.map_or(0.0, |old| old.alpha(now as u64) * whole(&old));
                let settled = GLIDE.duration().as_millis() as i64;
                // 제안은 반대쪽으로 옮길 때만 옅어졌다가 나타난다.
                let at_once = part == Part::Suggestions && clear.is_none();
                let since = if still || !self.begun || at_once {
                    now - settled
                } else if let Some(clear) = clear.filter(|_| alpha <= 0.0) {
                    // 같은 자리의 글은 앞의 것이 사라진 뒤에 나타난다. 함께 보이면 겹쳐 읽을 수 없다.
                    clear.max(now)
                } else {
                    now - (alpha * full as f32) as i64
                };
                self.until = self.until.max((since + if grows { settled } else { full }).max(0) as u64);
                self.slots.push(Slot {
                    part,
                    key: key.to_owned(),
                    since,
                    drawn: true,
                    marks: Vec::new(),
                    side: self.row.map(|row| row.side),
                    lifted,
                });
                (since, lifted)
            }
        };
        let scale = match grows {
            true => GLIDE.at(Place::rest(SMALL), 1.0, Duration::from_millis((now as i64 - since).max(0) as u64)).at,
            false => 1.0,
        };
        (
            spent(since, FADE_IN, now),
            if now as i64 >= since + GLIDE.duration().as_millis() as i64 { 1.0 } else { scale },
            lifted,
        )
    }

    fn keep(&mut self, part: Part, key: &str, marks: Vec<Mark>) {
        if let Some(slot) = self.slots.iter_mut().find(|slot| slot.part == part && slot.key == key) {
            slot.marks = marks;
        }
    }

    /// `picks`가 고른 것 가운데 이번에 그리지 않은 것을 옅게 그린다.
    fn leave(&mut self, canvas: &mut dyn Canvas, picks: impl Fn(Part) -> bool, still: bool, now: u64) {
        let Self { slots, leaving, until, row, .. } = self;
        // 다른 자리에 그린 것은 옮겨 간 것이다.
        let moved: Vec<Part> =
            slots.iter().filter(|slot| slot.drawn && is_lifted(slot.part)).map(|slot| slot.part).collect();
        for slot in slots.extract_if(.., |slot| picks(slot.part) && !std::mem::take(&mut slot.drawn)) {
            let alpha = spent(slot.since, FADE_IN, now);
            if !still && alpha > 0.0 {
                *until = (*until).max(now + FADE_IN.as_millis() as u64);
                let lifted =
                    row.filter(|row| slot.side.is_some_and(|side| side != row.side) && moved.contains(&slot.part));
                let lifted = lifted.map(|Row { rect, lanes, .. }| {
                    let from = spans(&slot.marks, canvas).iter().map(|span| span.0).fold(f32::MAX, f32::min);
                    // 아직 다 나오지 않았으면 나오던 끝으로 돌아간다.
                    let lift = slot.lifted.filter(|_| alpha < 1.0).unwrap_or(Lift { row: rect, below: false });
                    (lift, from > (lanes[0].1 + lanes[1].0) / 2.0)
                });
                let (since, Slot { part, key, marks, .. }) = (now as i64, slot);
                leaving.push(Leaving { part, key, since, alpha, marks, lifted });
            }
        }
        leaving.retain(|old| !still && old.alpha(now) > 0.0);
        // 제안은 앞의 것을 기다리지 않는다. 같은 자리에서 나가는 것이 제안이 진해진 만큼 먼저 비킨다.
        let words = slots.iter().find(|slot| slot.part == Part::Suggestions && !leaving.is_empty());
        let (words, strong) = words.map_or((Vec::new(), 0.0), |slot| {
            (spans(&slot.marks, canvas), strength(&slot.marks) * spent(slot.since, FADE_IN, now))
        });
        let room = |old: &Leaving, canvas: &mut dyn Canvas| {
            let met = is_in_row(old.part) && strong > 0.0 && {
                let old = spans(&old.marks, canvas);
                old.iter().any(|a| words.iter().any(|b| a.0 < b.1 && b.0 < a.1))
            };
            if met { 1.0 - strong } else { 1.0 }
        };
        // 나란히 있던 것은 함께 밀린다.
        let asides = [false, true].map(|right| {
            let beside = leaving.iter().filter(|old| old.lifted.is_some_and(|(_, side)| side == right));
            let ends: Vec<_> = beside.flat_map(|old| spans(&old.marks, canvas)).collect();
            let all = ends.into_iter().reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
            all.zip(*row).map_or(0.0, |(all, row)| pushed(all, row.lanes[usize::from(right)]))
        });
        // 늘 있는 버튼은 옮겨 가며 그 줄의 다른 것을 덮고 있었다. 함께 사라질 때도 위에 그린다.
        for below in [true, false] {
            for old in leaving.iter().filter(|old| picks(old.part) && is_in_row(old.part) == below) {
                if let Some((lift, right)) = old.lifted {
                    // 그 자리에 알약이 펼쳐지면 글과 겹치지 않게 옅어지기도 한다.
                    let (seen, fade) = (old.alpha(now), if row.is_some() { 1.0 } else { old.alpha(now) });
                    lift.draw(canvas, [seen, fade], asides[usize::from(right)], &mut |canvas| {
                        replay(&old.marks, canvas)
                    });
                    continue;
                }
                let (fade, center) = (old.alpha(now).min(room(old, canvas)), (0.0, 0.0));
                replay(&old.marks, &mut Faded { canvas, fade, scale: 1.0, center, moved: (0.0, 0.0) });
            }
        }
    }
}

/// `part`를 그린다. `key`는 다른 것으로 바뀌었는지 가리는 열쇠다. 글이 자라거나 숫자가 바뀌는 것처럼 이어지는 내용이면 같은 열쇠를 준다.
/// `around`가 있으면 그 가운데에서 살짝 커지며 나타난다. 한 덩어리의 안에서 다른 덩어리를 그리면 안 된다.
pub fn show(
    fades: &std::cell::RefCell<Fades>,
    canvas: &mut dyn Canvas,
    (part, key): (Part, &str),
    around: Option<Rect>,
    still: bool,
    now: u64,
    draw: &mut dyn FnMut(&mut dyn Canvas),
) {
    let (fade, scale, lifted) = fades.borrow_mut().enter(part, key, around.is_some(), still, now);
    let mut run = |canvas: &mut dyn Canvas| {
        let mut tape = Tape { canvas, marks: Vec::new() };
        draw(&mut tape);
        tape.marks
    };
    let marks = if let Some(lift) = lifted.filter(|_| fade < 1.0) {
        let mut marks = Vec::new();
        lift.draw(canvas, [fade, 1.0], 0.0, &mut |canvas| marks = run(canvas));
        marks
    } else if fade < 1.0 || scale != 1.0 {
        let center = around.map_or((0.0, 0.0), Rect::center);
        run(&mut Faded { canvas, fade, scale, center, moved: (0.0, 0.0) })
    } else {
        run(canvas)
    };
    fades.borrow_mut().keep(part, key, marks);
}

/// 막대와 언어의 목록에 있는 것. 막대의 뒤에 그리는 것보다 나중에 정해진다.
fn is_above(part: Part) -> bool {
    matches!(part, Part::Words | Part::Discard | Part::Done | Part::Wave | Part::Chosen)
}

/// 자판의 위의 줄에서 늘 있는 버튼보다 뒤에 있는 것.
fn is_in_row(part: Part) -> bool {
    use Part::{Arranging, Clip, Clipped, Notice, Paste, Suggestions, Undo};
    matches!(part, Arranging | Clip | Clipped | Notice | Paste | Suggestions | Undo)
}

/// 자판에서 늘 있는 버튼을 그리기 전에 불러, 사라지는 것이 옮겨 가는 버튼을 덮지 않게 한다.
pub fn finish_row(fades: &std::cell::RefCell<Fades>, canvas: &mut dyn Canvas, still: bool, now: u64) {
    fades.borrow_mut().leave(canvas, is_in_row, still, now);
}

/// 음성 키보드와 이모지 버튼을 그린 뒤, 마이크 버튼을 그리기 전에 부른다.
pub fn finish_buttons(fades: &std::cell::RefCell<Fades>, canvas: &mut dyn Canvas, still: bool, now: u64) {
    fades.borrow_mut().leave(canvas, |part| matches!(part, Part::Voice | Part::Emojis), still, now);
}

/// 막대를 그리기 전에 불러, 사라지는 버튼과 알약이 날아가는 마이크 버튼을 덮지 않게 한다. `row`는 [`finish_row`]를 이미 불렀는지 여부다.
pub fn finish_below(fades: &std::cell::RefCell<Fades>, canvas: &mut dyn Canvas, row: bool, still: bool, now: u64) {
    let drawn = |part| row && (is_in_row(part) || matches!(part, Part::Voice | Part::Emojis));
    let picks = |part| !is_above(part) && !drawn(part);
    fades.borrow_mut().leave(canvas, picks, still, now);
}

/// 나머지 가운데 이번에 그리지 않은 것을 옅게 그린다. 모두 그린 뒤에 부른다.
pub fn finish(fades: &std::cell::RefCell<Fades>, canvas: &mut dyn Canvas, still: bool, now: u64) {
    let mut fades = fades.borrow_mut();
    fades.leave(canvas, is_above, still, now);
    fades.begun = true;
}
