//! 문단 여럿으로 된 글. 화면 가까이에 있는 문단만 낱말째 움직이고, 멈춘 문단은 줄째 그린다.
//!
//! 자리는 글의 왼쪽 위에서 잰다. 글이 바뀌면 보던 글이 화면의 같은 높이에 남도록 스크롤할 거리를 돌려주고, 부른 쪽은 그만큼 바로
//! 스크롤한다. 그 뒤에 화면에서 옮겨 갈 것만 움직인다.

use std::{cell::OnceCell, collections::HashMap, ops::Range, time::Duration};

use crate::{
    paint::{Bounds, Face, Han, Letter, Letters, Metrics, Rect, Ruler, Spot},
    spring::FADE_OUT,
};

use super::{
    Beat, Bit, Caret, Change, GLIDE_WAY, Key, Laid, Paragraph, Piece, STRIKE, Shown, Size, Text, Track, Way,
    layout::Layout,
};

/// 화면 밖에서도 움직이는 거리(em). 화면으로 들어오는 글이 갑자기 나타나지 않게 한다.
const MARGIN: f32 = 8.0;

/// 문단의 글과, 그 위의 빈 곳. 앞 문단과의 사이이고 화자의 이름이 들어가기도 한다.
#[derive(Clone, Debug)]
pub struct Block {
    pub text: Text,
    pub gap: f32,
    /// 글의 언어에 맞는 한자의 모양.
    pub han: Han,
    pub side: Align,
}

/// 문단의 가로 자리.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    /// 줄이 여기에서 시작한다.
    Start(f32),
    /// 가장 긴 줄이 여기에서 끝난다.
    End(f32),
}

/// 글에서 화면에 보이는 곳.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub top: f32,
    pub height: f32,
    /// 글의 위와 아래에 두는 빈 곳. 거기까지 스크롤할 수 있다.
    pub above: f32,
    pub below: f32,
    /// 맨 끝을 보고 있는지 여부. 글이 길어져도 맨 끝에 머문다.
    pub at_end: bool,
}

impl View {
    /// `top`에서 시작하고 높이가 `height`인 것이 화면 가까이에 있는지 여부.
    fn is_near(&self, top: f32, height: f32, em: f32) -> bool {
        let margin = MARGIN * em;
        top + height >= self.top - margin && top <= self.top + self.height + margin
    }

    /// 높이가 `total`인 글에서 갈 수 있는 곳으로 고친다.
    pub fn within(&self, top: f32, total: f32) -> f32 {
        let last = (total + self.below - self.height).max(-self.above);
        if self.at_end { last } else { top.clamp(-self.above, last) }
    }
}

/// 문단 하나. 내용은 [`Story::draw_paragraph`]로 그리고, 내용이 그대로면 자리만 옮긴다.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub index: usize,
    /// 첫 조각의 이름.
    pub key: Key,
    /// 지금의 왼쪽 위.
    pub x: f32,
    pub y: f32,
    /// 다 움직인 뒤의 위와 왼쪽.
    pub rest: f32,
    pub rest_x: f32,
    /// 가장 긴 줄의 폭. 시스템이 줄을 나누는 글이면 줄을 나누는 폭이다.
    pub width: f32,
    /// 자리가 이때까지 바뀐다.
    pub glides_until: Duration,
    pub height: f32,
    pub letters: &'a Letters,
    pub face: Face,
    /// 달라지면 다시 그려야 한다.
    pub version: u64,
    /// 시스템이 줄을 나누는 글이면 그릴 조각이 없다. [`Story::tones`]의 색으로 [`crate::paint::Painter::block`]에 그린다.
    pub by_system: bool,
    /// 내용이 이때까지 바뀐다. 이때나 그 뒤에 그린 것은 다시 그리지 않아도 된다.
    pub until: Duration,
}

/// 누른 자리에 있는 것. 다 움직인 뒤의 자리로 찾는다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// 문단의 차례.
    pub index: usize,
    /// 문단의 글에서 가장 가까운 글자의 경계.
    pub at: usize,
    /// 그 글자가 있는 조각.
    pub key: Key,
    /// 글자 위를 눌렀는지 여부. 아니면 줄의 옆이나 문단의 사이다.
    pub on_text: bool,
}

/// 시스템이 줄을 나누는 글에서 색이 같은 범위.
#[derive(Clone, Debug, PartialEq)]
pub struct Tone {
    pub range: Range<usize>,
    /// [`Piece::ink`]와 같다.
    pub ink: f32,
    pub strike: bool,
}

/// 멈춘 문단의 모습.
#[derive(Clone, Debug)]
struct Rest {
    rows: Vec<Row>,
    caret: Caret,
}

/// 멈춘 글의 한 줄이나 그 일부.
#[derive(Clone, Debug)]
struct Row {
    range: Range<usize>,
    x: f32,
    y: f32,
    width: f32,
    ink: f32,
    strike: f32,
    dotted: bool,
}

#[derive(Clone, Debug)]
struct Para {
    laid: Laid,
    height: f32,
    size: Size,
    x: Track,
    y: Track,
    /// 멈췄을 때의 모습. 긴 글은 대부분 보이지 않으므로 처음 쓸 때 만든다.
    rest: OnceCell<Rest>,
    /// 시스템이 줄을 나누는 글의 끝.
    system_end: Option<(f32, f32)>,
    /// 움직이는 동안의 모습.
    flow: Option<Paragraph>,
}

impl Para {
    /// `system`은 시스템이 줄을 나누는 글의 크기.
    fn new(laid: Laid, size: Size, y: Track, system: Option<Bounds>) -> Self {
        let height = system.map_or(laid.layout.lines as f32 * size.line, |bounds| bounds.height);
        let system_end = system.map(|bounds| bounds.end);
        Self { laid, height, size, x: Track::rest(0.0), y, rest: OnceCell::new(), system_end, flow: None }
    }

    fn width(&self) -> f32 {
        if self.by_system() { self.size.width } else { self.laid.layout.widest().min(self.size.width) }
    }

    /// `side`에 붙였을 때의 왼쪽.
    fn left(&self, side: Align) -> f32 {
        match side {
            Align::Start(left) => left,
            Align::End(right) => right - self.width(),
        }
    }

    fn rest(&self) -> &Rest {
        self.rest.get_or_init(|| {
            let rest = Paragraph::at_rest(&self.laid, self.size, Duration::ZERO);
            let caret = rest.caret(Duration::ZERO);
            if let Some((x, y)) = self.system_end {
                return Rest { rows: Vec::new(), caret: Caret { x, y, ..caret } };
            }
            let mut rows = Vec::new();
            rest.draw(Duration::ZERO, |Piece { range, x, y, width, ink, strike, dotted, .. }| {
                rows.push(Row { range, x, y, width, ink, strike, dotted });
            });
            Rest { rows, caret }
        })
    }

    fn letters(&self) -> &Letters {
        self.laid.text.letters()
    }

    fn key(&self) -> Option<Key> {
        self.laid.text.parts.first().map(|part| part.key)
    }

    /// 낱말째 움직일 수 있는 모습.
    fn flow(&mut self, size: Size, now: Duration) -> &mut Paragraph {
        self.flow.get_or_insert_with(|| Paragraph::at_rest(&self.laid, size, now))
    }

    /// 이 글을 이 모양으로 보여 주고 있는지 여부.
    fn shows(&self, text: &Text, han: Han) -> bool {
        self.laid.text.looks_like(text) && self.laid.source.face.han == han
    }

    fn by_system(&self) -> bool {
        self.letters().by_system()
    }

    /// 문단의 왼쪽 위에서 잰 자리로 그린다.
    fn draw<'a>(&'a self, now: Duration, mut draw: impl FnMut(Piece<'a>)) {
        if let Some(flow) = &self.flow {
            return flow.draw(now, draw);
        }
        let source = &*self.laid.source;
        for &Row { ref range, x, y, width, ink, strike, dotted } in &self.rest().rows {
            let (letters, face, range) = (&source.letters, source.face, range.clone());
            let (scale, shown, alpha) = (1.0, 1.0, 1.0);
            draw(Piece { letters, face, source, range, x, y, width, scale, shown, alpha, ink, strike, dotted });
        }
    }

    fn end(&self) -> Duration {
        let flow = self.flow.as_ref().map_or(Duration::ZERO, |flow| flow.until);
        self.x.end().max(self.y.end()).max(flow)
    }
}

/// 새 글의 문단.
struct New {
    laid: Option<Laid>,
    /// 시스템이 줄을 나누는 글의 크기.
    system: Option<Bounds>,
    /// 앞 글에서 같은 조각으로 시작하는 문단과, 첫 조각이 있던 문단.
    same: Option<usize>,
    from: Option<usize>,
    y: f32,
    side: Align,
    /// 조각마다 앞의 모습과 그것이 있던 문단.
    changes: Vec<Option<(Shown, Change, usize)>>,
}

/// 줄을 다시 나눠도 제자리에 두는 글자.
#[derive(Clone, Copy, Debug)]
struct Held {
    /// 글자가 있는 문단.
    key: Key,
    /// 문단의 글에서의 자리.
    at: usize,
    /// 화면의 위에서 글자가 있는 줄까지의 거리.
    below: f32,
    /// 그때 화면의 위.
    top: f32,
}

/// 문단 여럿으로 된 글과 그 움직임.
#[derive(Clone, Debug)]
pub struct Story {
    /// 글을 잰 글꼴.
    font: Option<(Face, Metrics)>,
    size: Size,
    paras: Vec<Para>,
    /// 없어진 문단에서 사라지고 있던 낱말.
    leaving: Vec<Bit>,
    /// 다른 줄로 옮긴 듣는 점이 있던 자리와 그 불투명도.
    left: Option<(Caret, Track)>,
    /// 마지막으로 줄을 다시 나눌 때 제자리에 둔 글자.
    held: Option<Held>,
    /// 움직이지 않고 바로 바꿀지 여부. 시스템의 움직임을 줄이는 설정을 따른다.
    pub reduced: bool,
    beat: Duration,
    until: Duration,
}

impl Default for Story {
    fn default() -> Self {
        Self::new()
    }
}

impl Story {
    pub fn new() -> Self {
        let (beat, until) = (Duration::ZERO, Duration::ZERO);
        let size = Size { width: 0.0, em: 0.0, line: 0.0 };
        Self {
            font: None,
            size,
            paras: Vec::new(),
            leaving: Vec::new(),
            left: None,
            held: None,
            reduced: false,
            beat,
            until,
        }
    }

    /// `blocks`를 보여 주려면 재야 하는 글. 많으면 다른 스레드에서 재고 그 값을 주는 [`Ruler`]로 [`Self::show`]를 부른다.
    pub fn unmeasured<'a>(
        &self,
        blocks: &'a [Block],
        ruler: &mut dyn Ruler,
        face: Face,
        width: f32,
    ) -> impl Iterator<Item = &'a Letters> {
        let same_font = self.measured_with(face, ruler.metrics(face));
        let same_width = self.size.width == width;
        let known: HashMap<Option<Key>, &Para> = self.paras.iter().map(|para| (para.key(), para)).collect();
        blocks.iter().filter_map(move |Block { text, han, .. }| {
            let same = known
                .get(&text.parts.first().map(|part| part.key))
                .is_some_and(|para| same_font && para.shows(text, *han) && (same_width || !para.by_system()));
            (!same).then_some(text.letters())
        })
    }

    /// 지금 배치를 이 글꼴로 쟀는지 여부.
    fn measured_with(&self, face: Face, metrics: Metrics) -> bool {
        self.font.is_some_and(|(old, was)| old == face && (was.em, was.fonts) == (metrics.em, metrics.fonts))
    }

    /// 새 글로 바꾸고, 부른 쪽이 바로 스크롤해야 하는 거리를 돌려준다. `width`는 한 줄의 폭이다. 바뀐 문단만 잰다.
    pub fn show(
        &mut self,
        blocks: Vec<Block>,
        ruler: &mut dyn Ruler,
        face: Face,
        width: f32,
        view: View,
        now: Duration,
    ) -> f32 {
        let caret = self.caret(now);
        let metrics = ruler.metrics(face);
        let size = Size { width, em: metrics.em, line: metrics.line };
        let same_font = self.measured_with(face, metrics);
        let resized = !self.paras.is_empty() && !(same_font && self.size == size);
        let still = resized || self.reduced;
        let read = resized.then(|| self.read_line(view.top)).flatten();
        (self.font, self.size) = (Some((face, metrics)), size);
        let mut old: Vec<Option<Para>> = std::mem::take(&mut self.paras).into_iter().map(Some).collect();
        for para in old.iter_mut().flatten() {
            para.flow = para.flow.take().filter(|flow| flow.moves(now) && !still);
        }
        let old_places: Vec<(f32, f32)> = old.iter().flatten().map(|para| (para.y.target(), para.height)).collect();
        let home: HashMap<Key, usize> = old
            .iter()
            .flatten()
            .enumerate()
            .flat_map(|(i, para)| para.laid.text.parts.iter().map(move |part| (part.key, i)))
            .collect();

        let mut total = 0.0;
        let mut widths = Vec::new();
        let mut news = Vec::with_capacity(blocks.len());
        // 부른 쪽이 같은 이름을 두 번 써도 글이 빠지지 않게 한다.
        let mut taken = vec![false; old.len()];
        let mut whole = vec![false; old.len()];
        for Block { text, gap, han, side } in blocks {
            let face = Face { han, ..face };
            let key = text.parts.first().map(|part| part.key);
            let from = key.and_then(|key| home.get(&key).copied());
            let same = from.filter(|&i| !taken[i] && old[i].as_ref().is_some_and(|para| para.key() == key));
            same.into_iter().for_each(|i| taken[i] = true);
            let known = same.and_then(|i| old[i].as_ref()).filter(|para| same_font && para.shows(&text, han));
            let y = total + gap;
            let by_system = text.letters().by_system();
            let (laid, system, height) = match known {
                Some(para) if !resized => (None, None, para.height),
                Some(para) if !by_system => {
                    let laid = para.laid.fit(size);
                    let height = laid.layout.lines as f32 * size.line;
                    (Some(laid), None, height)
                }
                _ => {
                    let system = by_system.then(|| ruler.block(text.letters(), width, face));
                    widths.clear();
                    if by_system {
                        widths.resize(text.letters().units().len(), 0.0);
                    } else {
                        ruler.widths(text.letters(), face, &mut widths);
                    }
                    let laid = Laid::new(text, &widths, size, face);
                    let height = system.map_or(laid.layout.lines as f32 * size.line, |bounds| bounds.height);
                    (Some(laid), system, height)
                }
            };
            if let Some(i) = same.filter(|_| laid.is_none()) {
                whole[i] = true;
            }
            total = y + height;
            news.push(New { laid, system, same, from, y, side, changes: Vec::new() });
        }

        let mut strikes = false;
        if !still {
            for new in &mut news {
                let Some(laid) = new.laid.as_ref().filter(|_| new.system.is_none()) else { continue };
                let change = |part: &super::Part| {
                    let (shown, from) = match home.get(&part.key) {
                        Some(&i) if whole[i] => return None,
                        Some(&i) if view.is_near(old_places[i].0, old_places[i].1, size.em) => {
                            let before = old[i].as_mut().filter(|para| !para.by_system())?;
                            (before.flow(size, now).take(part.key)?, i)
                        }
                        // 화면에 보인 적이 없는 글은 움직이지 않는다.
                        Some(_) => return None,
                        None => (Shown::nothing(part)?, usize::MAX),
                    };
                    let change = Change::of(&shown.part, part);
                    Some((shown, change, from))
                };
                new.changes = laid.text.parts.iter().map(change).collect();
                strikes |= new.changes.iter().flatten().any(|(_, change, _)| change.strikes());
            }
        }
        let anchor = match read {
            // 맨 위를 보고 있으면 맨 위에 남는다. 첫 줄을 붙잡으면 그 위의 이름과 빈 곳이 늘어난 만큼 밀려, 글의 위에 있던 것이 가려진다.
            _ if view.top <= -view.above => None,
            // 줄이 다시 나뉘었으면 맨 위에 보이던 줄의 첫 글자가 있는 줄을 그 자리에 둔다.
            Some(Held { key, at, below, .. }) => {
                let new = news.iter().find(|new| new.same.is_some_and(|i| home.get(&key) == Some(&i)));
                new.map(|new| {
                    let inside = new.laid.as_ref().map_or(0.0, |laid| line_top(&laid.layout, at, size));
                    new.y + inside - below - view.top
                })
            }
            None => anchor(&news, &old_places, size, view),
        };
        let anchor = anchor.unwrap_or(0.0);
        let scrolled = view.within(view.top + anchor, total) - view.top;
        let view = View { top: view.top + scrolled, ..view };
        if resized {
            self.held = read.map(|held| Held { top: view.top, ..held });
        }

        let start = if strikes { now + STRIKE } else { self.beat.max(now) };
        let waiting = self.beat > now;
        self.beat = start;
        self.leaving.retain(|bit| bit.end() > now && !still);
        self.leaving.iter_mut().for_each(|bit| bit.y.shift(scrolled));
        for para in old.iter_mut().flatten() {
            para.y.shift(scrolled);
            if waiting {
                para.x.wait_until(start, now);
                para.y.wait_until(start, now);
                para.flow.iter_mut().for_each(|flow| flow.put_off(start, now));
            }
        }

        let had_text = !old_places.is_empty();
        let mut paras = Vec::with_capacity(news.len());
        for New { laid, system, same, from, y, side, changes } in news {
            let was_near = |i: usize| view.is_near(old_places[i].0 + scrolled, old_places[i].1, size.em);
            let Some(laid) = laid else {
                let Some(mut para) = same.and_then(|i| old[i].take()) else { continue };
                let left = para.left(side);
                if still || !view.is_near(y, para.height, size.em) && !same.is_some_and(was_near) {
                    (para.x, para.y) = (Track::rest(left), Track::rest(y));
                    para.flow = None;
                } else {
                    para.x.go(left, GLIDE_WAY, start, now);
                    para.y.go(y, GLIDE_WAY, start, now);
                }
                paras.push(para);
                continue;
            };
            let mut para = Para::new(laid, size, Track::rest(y), system);
            let left = para.left(side);
            para.x = Track::rest(left);
            if still || !view.is_near(y, para.height, size.em) && !from.is_some_and(was_near) {
                paras.push(para);
                continue;
            }
            let mut sunk = 0.0;
            let mut flow = match same {
                Some(i) => {
                    let before = old[i].as_mut();
                    if let Some(before) = before {
                        (para.x, para.y) = (before.x, before.y);
                    }
                    para.x.go(left, GLIDE_WAY, start, now);
                    para.y.go(y, GLIDE_WAY, start, now);
                    sunk = y - (old_places[i].0 + scrolled);
                    let moves = changes.iter().any(Option::is_some);
                    old[i].as_mut().filter(|_| moves).and_then(|before| before.flow.take())
                }
                None => None,
            }
            .unwrap_or_else(|| Paragraph::blank(size, now));
            let gliding = match from {
                Some(i) if same.is_none() => {
                    let lands = land(&para, &changes, old[i].as_ref(), size, now);
                    if let Some((from, top)) = lands {
                        para.x = Track::new(from, left, GLIDE_WAY, start);
                        para.y = Track::new(top.min(y.max(top - size.line)), y, GLIDE_WAY, start);
                    }
                    lands.is_some()
                }
                _ => false,
            };
            let here = (para.x.at(now).at, para.y.at(now).at);
            let changes = changes.into_iter().map(|change| {
                let (mut shown, change, from) = change?;
                if from == usize::MAX || Some(from) == same {
                    return Some((shown, change));
                }
                if gliding && change.exits.iter().all(Option::is_none) {
                    return None;
                }
                // 다른 문단으로 옮긴 글은 화면에서 있던 자리에서 출발한다.
                let before = old[from].as_ref().map_or(here, |para| (para.x.at(now).at, para.y.at(now).at));
                for bit in shown.bits_mut() {
                    bit.x.shift(before.0 - here.0);
                    bit.y.shift(before.1 - here.1);
                }
                Some((shown, change))
            });
            let changes: Vec<_> = changes.collect();
            // 낱말이 움직이지 않으면 줄째 그린다.
            if changes.iter().any(Option::is_some) {
                flow.set(&para.laid, changes, Beat { now, start, sunk });
                if same.is_none() && had_text {
                    flow.caret = flow.caret_at_rest();
                    if from.is_none() {
                        flow.caret.rise(size.em, start);
                    }
                    flow.until = flow.end();
                }
                para.flow = Some(flow);
            }
            paras.push(para);
        }
        for para in old.into_iter().flatten().filter(|_| !still) {
            let (left, top) = (para.x.at(now).at, para.y.at(now).at);
            for mut bit in para.flow.into_iter().flat_map(|flow| flow.leaving) {
                bit.x.shift(left);
                bit.y.shift(top);
                self.leaving.push(bit);
            }
        }
        self.paras = paras;
        self.left = self.left.take().filter(|(_, alpha)| now < alpha.end() && !still);
        // 점이 새 자리에서 다시 나타나면 있던 점은 그 자리에서 흐려진다.
        let jumps = self.caret(now).is_some_and(|caret| caret.alpha == 0.0);
        if let Some(caret) = caret.filter(|caret| jumps && caret.alpha > 0.0) {
            self.left = Some((caret, Track::new(caret.alpha, 0.0, Way::Ease(FADE_OUT), start)));
        }
        if let Some((caret, _)) = &mut self.left {
            caret.y += scrolled;
        }
        let left = self.left.iter().map(|(_, alpha)| alpha.end());
        let ends = self.paras.iter().map(Para::end).chain(self.leaving.iter().map(Bit::end)).chain(left);
        self.until = ends.max().unwrap_or_default();
        scrolled
    }

    /// 줄을 다시 나눌 때 제자리에 둘 글자. 앞서 다시 나눈 뒤로 스크롤하지 않았으면 그때의 글자를 그대로 쓴다. 넓은 줄의 첫
    /// 글자로 바꾸면 화면을 돌렸다가 되돌릴 때 읽던 자리가 밀린다.
    fn read_line(&self, top: f32) -> Option<Held> {
        if let Some(held) = self.held.filter(|held| (held.top - top).abs() < 0.5) {
            return Some(held);
        }
        let (index, line, at) = self.first_line(top)?;
        let para = &self.paras[index];
        Some(Held { key: para.key()?, at, below: para.y.target() + line as f32 * self.size.line - top, top })
    }

    /// `top`에서 시작하는 화면에 처음으로 다 보이는 줄. 문단의 차례, 그 문단에서 몇 번째 줄인지, 그 줄의 첫 글자.
    fn first_line(&self, top: f32) -> Option<(usize, usize, usize)> {
        let index = self.paras.partition_point(|para| para.y.target() + para.height <= top);
        let para = self.paras.get(index)?;
        let line = ((top - para.y.target()) / self.size.line).ceil().max(0.0) as usize;
        match para.laid.layout.first_of(line).filter(|_| !para.letters().by_system()) {
            Some(at) => Some((index, line, at)),
            // 문단의 끝을 지나 다음 문단 사이의 빈 곳이 맨 위에 있다.
            None => self.paras.get(index + 1).map(|_| (index + 1, 0, 0)),
        }
    }

    /// 아직 움직이는지 여부. 아니면 다시 그리지 않아도 된다.
    pub fn moves(&self, now: Duration) -> bool {
        now < self.until
    }

    /// 다 배치한 높이(px).
    pub fn height(&self) -> f32 {
        self.paras.last().map_or(0.0, |para| para.y.target() + para.height)
    }

    pub fn paragraphs(&self, now: Duration) -> impl Iterator<Item = Frame<'_>> {
        (0..self.paras.len()).filter_map(move |index| self.paragraph(index, now))
    }

    /// `index`번째 문단.
    pub fn paragraph(&self, index: usize, now: Duration) -> Option<Frame<'_>> {
        let para = self.paras.get(index)?;
        Some(Frame {
            index,
            key: para.key()?,
            x: para.x.at(now).at,
            y: para.y.at(now).at,
            rest: para.y.target(),
            rest_x: para.x.target(),
            width: para.width(),
            glides_until: para.x.end().max(para.y.end()),
            height: para.height,
            letters: para.letters(),
            face: para.laid.source.face,
            version: para.laid.version,
            by_system: para.by_system(),
            until: para.flow.as_ref().map_or(Duration::ZERO, |flow| flow.until),
        })
    }

    /// 글의 `(x, y)`를 누르면 닿는 것. 문단이 없으면 없다.
    pub fn at(&self, x: f32, y: f32, ruler: &mut dyn Ruler) -> Option<Hit> {
        let after = self.paras.partition_point(|para| para.y.target() <= y);
        let index = after.saturating_sub(1);
        let para = self.paras.get(index)?;
        let (x, inside) = (x - para.x.target(), y - para.y.target());
        let letter = if para.by_system() {
            ruler.block_letter(para.letters(), self.size.width, para.laid.source.face, (x, inside))
        } else {
            let line = (inside / self.size.line).max(0.0) as usize;
            para.laid.layout.letter(line, x).unwrap_or(Letter { start: 0, near: 0, hit: false })
        };
        let text = &para.laid.text;
        let before = |spans: &[Range<usize>]| spans.first().is_some_and(|span| span.start <= letter.start);
        let key = text.parts.iter().zip(&text.spans).rfind(|(_, spans)| before(spans)).map(|(part, _)| part.key);
        Some(Hit { index, at: letter.near, key: key.or_else(|| para.key())?, on_text: letter.hit && inside >= 0.0 })
    }

    /// `index`번째 문단의 글에서 `range`가 놓인, 다 움직인 뒤의 자리. 줄의 끝에서 나뉘고, 목록의 표지와 그 옆의 글도 나뉜다.
    pub fn spots(&self, index: usize, range: Range<usize>, ruler: &mut dyn Ruler) -> Vec<Spot> {
        let Some(para) = self.paras.get(index) else { return Vec::new() };
        let (layout, left, top) = (&para.laid.layout, para.x.target(), para.y.target());
        if para.by_system() {
            let mut spots = Vec::new();
            ruler.block_spots(para.letters(), self.size.width, para.laid.source.face, range, &mut spots);
            spots.iter_mut().for_each(|spot| spot.rect = spot.rect.shifted(left, top));
            return spots;
        }
        let spot = |range: Range<usize>| {
            let (line, x) = layout.place(range.start)?;
            let y = top + line as f32 * self.size.line;
            let rect = Rect::new(left + x, y, layout.width(range.clone()), self.size.line);
            Some(Spot { range, line, rect })
        };
        layout.pieces(range).filter_map(spot).collect()
    }

    /// `index`번째 문단의 글.
    pub fn letters(&self, index: usize) -> Option<&Letters> {
        self.paras.get(index).map(|para| &para.laid.text.letters)
    }

    /// `index`번째 문단에 있는 조각의 이름과, 문단의 글에서의 범위.
    pub fn parts(&self, index: usize) -> impl Iterator<Item = (Key, Range<usize>)> {
        let text = self.paras.get(index).map(|para| &para.laid.text);
        text.into_iter().flat_map(|text| {
            text.parts
                .iter()
                .zip(&text.spans)
                .filter_map(|(part, spans)| Some((part.key, spans.first()?.start..spans.last()?.end)))
        })
    }

    /// 없어진 문단에서 사라지고 있는 낱말이 이때까지 있다.
    pub fn orphans_until(&self) -> Duration {
        self.leaving.iter().map(Bit::end).max().unwrap_or_default()
    }

    /// 시스템이 줄을 나누는 `index`번째 문단의 색. 글 전체를 앞에서부터 겹치지 않게 나눈다.
    pub fn tones(&self, index: usize) -> Vec<Tone> {
        let Some(para) = self.paras.get(index) else { return Vec::new() };
        let text = &para.laid.text;
        let mut tones: Vec<Tone> = Vec::new();
        for (part, spans) in text.parts.iter().zip(&text.spans) {
            for (token, span) in part.tokens.iter().zip(spans) {
                let (ink, strike) = (super::ink(part, token), token.struck);
                match tones.last_mut() {
                    Some(last) if (last.ink, last.strike) == (ink, strike) => last.range.end = span.end,
                    last => {
                        // 낱말 사이의 공백은 앞의 색에 넣는다.
                        if let Some(last) = last {
                            last.range.end = span.start;
                        }
                        tones.push(Tone { range: span.clone(), ink, strike });
                    }
                }
            }
        }
        if let Some(last) = tones.last_mut() {
            last.range.end = para.letters().units().len();
        }
        tones
    }
    /// 듣는 점이 다른 줄로 옮긴 뒤 있던 자리에서 흐려지는 모습.
    pub fn left_caret(&self, now: Duration) -> Option<Caret> {
        let (caret, alpha) = self.left.filter(|(_, alpha)| now < alpha.end())?;
        Some(Caret { alpha: alpha.at(now).at, ..caret })
    }

    /// 듣는 점의 자리.
    pub fn caret(&self, now: Duration) -> Option<Caret> {
        let para = self.paras.last()?;
        let caret = para.flow.as_ref().map_or_else(|| para.rest().caret, |flow| flow.caret(now));
        Some(Caret { x: caret.x + para.x.at(now).at, y: caret.y + para.y.at(now).at, ..caret })
    }

    /// 화면에서 `top`부터 `height`만큼에 `now`에 보이는 조각을, 그것이 있는 문단의 차례와 함께 `draw`에 넘긴다. 없어진 문단에서
    /// 사라지고 있는 낱말은 차례가 없다. 멈춘 문단을 처음 그릴 때만 할당한다.
    pub fn draw<'a>(&'a self, now: Duration, top: f32, height: f32, mut draw: impl FnMut(Option<usize>, Piece<'a>)) {
        self.draw_orphans(now, |piece| draw(None, piece));
        // 움직이는 낱말은 문단의 밖으로 나갈 수 있다.
        let edge = self.size.line * 2.0;
        for (index, para) in self.paras.iter().enumerate() {
            let (left, above) = (para.x.at(now).at, para.y.at(now).at);
            if above + para.height + edge >= top && above - edge <= top + height {
                para.draw(now, |piece| draw(Some(index), Piece { x: piece.x + left, y: piece.y + above, ..piece }));
            }
        }
    }

    /// `index`번째 문단만 그린다. 자리는 그 문단의 왼쪽 위에서 잰다.
    pub fn draw_paragraph<'a>(&'a self, index: usize, now: Duration, draw: impl FnMut(Piece<'a>)) {
        if let Some(para) = self.paras.get(index) {
            para.draw(now, draw);
        }
    }

    /// 없어진 문단에서 사라지고 있는 낱말만 그린다. 자리는 글의 왼쪽 위에서 잰다.
    pub fn draw_orphans<'a>(&'a self, now: Duration, mut draw: impl FnMut(Piece<'a>)) {
        for bit in self.leaving.iter().filter(|bit| now < bit.end()) {
            draw(bit.piece(now));
        }
    }
}

/// 문단의 가운데에 있던 글이 새 문단이 되면 그 문단이 출발할 자리. 글까지 바뀌었으면 낱말이 저마다 움직이므로 없다.
fn land(
    para: &Para,
    changes: &[Option<(Shown, Change, usize)>],
    before: Option<&Para>,
    size: Size,
    now: Duration,
) -> Option<(f32, f32)> {
    let (shown, change, _) = changes.first()?.as_ref()?;
    let bit = shown.words.first()?.bits.first()?;
    let still = shown.words.iter().flat_map(|word| &word.bits).all(|bit| bit.end() <= now);
    if !still || change.exits.iter().any(Option::is_some) || change.kept.iter().any(Option::is_none) {
        return None;
    }
    let ((x, y), before) = (bit.target(), before?);
    let (left, top) = (before.x.at(now).at + x, before.y.at(now).at + y);
    // 여러 줄인 문단이 옆으로 가로지르면 어수선하다. 줄의 가운데에서 시작하던 글이면 앞의 글과 겹치지 않게 그 아랫줄에서 출발한다.
    match para.height > size.line {
        true if x > 1.0 => Some((para.x.target(), top + size.line)),
        true => Some((para.x.target(), top)),
        false => Some((left, top)),
    }
}

/// 화면의 맨 위에 보이는, 새 글에도 남는 줄이 옮겨 간 거리.
fn anchor(news: &[New], old: &[(f32, f32)], size: Size, view: View) -> Option<f32> {
    let bottom = view.top + view.height;
    let mut first: Option<(f32, f32)> = None;
    let mut seen = |before: f32, after: f32| {
        if (view.top..bottom).contains(&before) && first.is_none_or(|(top, _)| before < top) {
            first = Some((before, after));
        }
    };
    for New { laid, same, y, changes, .. } in news {
        let place = same.map(|i| old[i]);
        match (laid, place) {
            (None, Some((top, height))) => {
                // 화면 위에서 시작한 문단은 화면에 보이는 첫 줄로 본다.
                let hidden = ((view.top - top) / size.line).ceil().max(0.0) * size.line;
                if hidden < height {
                    seen(top + hidden, y + hidden);
                }
            }
            (Some(laid), _) => {
                for ((shown, change, from), spans) in
                    changes.iter().zip(&laid.text.spans).filter_map(|(change, spans)| Some((change.as_ref()?, spans)))
                {
                    let Some(&(top, _)) = old.get(*from) else { continue };
                    for (span, kept) in spans.iter().zip(&change.kept) {
                        let bit = kept.and_then(|i| shown.words.get(i)?.bits.first());
                        if let Some(bit) = bit {
                            seen(top + bit.y.target(), y + line_top(&laid.layout, span.start, size));
                        }
                    }
                }
            }
            (None, None) => {}
        }
    }
    first.map(|(before, after)| after - before)
}

fn line_top(layout: &Layout, at: usize, size: Size) -> f32 {
    layout.place(at).map_or(0.0, |(line, _)| line as f32 * size.line)
}

#[cfg(test)]
mod tests;
