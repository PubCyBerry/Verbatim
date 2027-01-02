//! 항목의 목록을 층으로 옮긴다. 달라진 것만 다시 그리고, 나머지는 자리만 바꾼다.

pub mod item;
pub mod mark;
pub mod stage;

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use self::{
    item::{Enter, Id, Item, Look, Press},
    mark::Mark,
    stage::{Next, ROOT, Stage, Time},
};
use crate::{
    flow::{Track, Way},
    paint::{Color, LayerId, Pose, Rect},
    spring::{DIM, FADE_IN, FADE_OUT, GLIDE, LIT, MORPH, PRESSED, PRESSED_WIDE, Place, SNAP, TOUCH},
    tokens::{ROUND_S, S8, TIGHT},
};

/// 페이지가 바뀌는 방향.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// 옆의 탭. 오른쪽 탭으로 가면 `true`.
    Side(bool),
    /// 줄을 눌러 그 안으로.
    Deeper,
    Shallower,
    /// 마이크 버튼에서 올라온 받아쓰는 화면.
    Rise,
    Sink,
    /// 이 줄이 펼쳐진 페이지.
    Unfold(Id),
    Fold(Id),
    /// 보던 것을 버리고 돌아간다.
    Drop,
}

impl Turn {
    pub fn back(self) -> Self {
        match self {
            Self::Side(right) => Self::Side(!right),
            Self::Rise => Self::Sink,
            Self::Unfold(row) => Self::Fold(row),
            _ => Self::Shallower,
        }
    }

    /// 새 페이지가 지금 페이지 위로 오는지 여부. 아니면 지금 페이지가 걷히면서 아래의 페이지가 드러난다.
    pub fn covers(self) -> bool {
        matches!(self, Self::Side(_) | Self::Deeper | Self::Rise | Self::Unfold(_))
    }
}

/// 페이지가 바뀔 때 옮겨 가는 거리(dp). 방향을 알 수 있을 만큼만 움직인다.
const SHIFT: f32 = S8;

/// 새로 생기거나 없어지는 항목의 크기와, 화면 가운데에서 나타나는 창의 처음 크기.
const SMALL: f32 = 0.96;
const POP: f32 = 0.92;

const GLIDES: Way = Way::Spring(GLIDE);
const SNAPS: Way = Way::Spring(SNAP);
const MORPHS: Way = Way::Spring(MORPH);

/// 배치를 다시 한 까닭. 무엇이 움직여야 하는지가 다르다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cause {
    /// 처음 보여 준다. 항목은 움직이지 않고 페이지째 움직인다.
    Open,
    /// 창을 연다. 항목이 저마다 나타난다.
    Raise,
    Change,
    /// 손가락이 끌고 있다. 손가락이 옮긴 만큼 바로 옮긴다.
    Drag,
    /// 끌던 손가락이 이 속도(px/s)로 놓았다.
    Drop((f32, f32)),
    /// 보이는 곳이 바뀌었다. 새 항목은 전부터 있던 것이다.
    Scroll,
    /// 폭이나 색이 바뀌었거나 움직임을 줄인 설정이다.
    Still,
}

/// 새 배치와 함께 알아야 하는 것.
#[derive(Clone, Copy, Debug)]
pub struct News {
    pub cause: Cause,
    /// 내용에서 화면에 보이는 위와 아래.
    pub view: (f32, f32),
    /// 이번에 바로 스크롤한 거리.
    pub scrolled: f32,
}

/// 층의 번호를 차례로 준다.
#[derive(Debug)]
pub struct Ids(u32);

impl Default for Ids {
    fn default() -> Self {
        Self(ROOT.0)
    }
}

impl Ids {
    pub fn give(&mut self) -> LayerId {
        self.0 += 1;
        LayerId(self.0)
    }
}

/// 움직이는 자리, 크기, 투명도.
#[derive(Clone, Copy, Debug)]
struct Moves {
    x: Track,
    y: Track,
    w: Track,
    h: Track,
    scale: Track,
    alpha: Track,
    pivot: (f32, f32),
}

impl Moves {
    fn rest((x, y): (f32, f32), (w, h): (f32, f32)) -> Self {
        let [x, y, w, h, one] = [x, y, w, h, 1.0].map(Track::rest);
        Self { x, y, w, h, scale: one, alpha: one, pivot: (0.0, 0.0) }
    }

    fn end(&self) -> Time {
        [&self.x, &self.y, &self.w, &self.h, &self.scale, &self.alpha]
            .map(Track::end)
            .into_iter()
            .max()
            .unwrap_or_default()
    }

    fn pose(&self, now: Time) -> Pose {
        let at = |track: &Track| track.at(now).at;
        let alpha = at(&self.alpha).clamp(0.0, 1.0);
        Pose { x: at(&self.x), y: at(&self.y), scale: at(&self.scale), pivot: self.pivot, alpha }
    }

    fn fade(&mut self, to: f32, length: Duration, start: Time, now: Time) {
        self.alpha.go(to, Way::Ease(length), start, now);
    }
}

/// 층에 마지막으로 그린 것.
#[derive(Clone, Debug)]
struct Drawn {
    size: (f32, f32),
    bleed: f32,
    back: Option<(f32, Color)>,
    marks: Vec<Mark>,
    version: Option<u64>,
    next: Next,
}

/// 항목 하나와 그 층.
#[derive(Debug)]
struct Entry<A> {
    item: Item<A>,
    layer: LayerId,
    /// 놓인 면. [`Item::on`]이 화면에 있을 때만 있다.
    on: Option<Id>,
    /// 면이 있으면 그 왼쪽 위에서 잰 자리와, 면의 것에 곱하는 크기와 투명도다. 면의 움직임은 넣지 않는다.
    moves: Moves,
    /// 면과 함께 사라지고 있는지 여부. 스스로 사라지지 않는다.
    rides: bool,
    /// 누르고 있는 동안의 크기.
    press: Track,
    drawn: Option<Drawn>,
    placed: Option<Pose>,
    flat: bool,
    /// 사라지는 동안 바로 뒤에 있던 층. 맨 뒤로 보내면 바탕을 덮는 항목에 가려 한 번에 없어진 것처럼 보인다.
    over: Option<LayerId>,
}

impl<A> Entry<A> {
    /// `at`은 면이 있으면 면에서, 없으면 내용이나 화면에서 잰 자리다.
    fn new(item: Item<A>, layer: LayerId, on: Option<Id>, at: (f32, f32)) -> Self {
        let moves = Moves::rest(at, (item.rect.w, item.rect.h));
        let press = Track::rest(1.0);
        Self { item, layer, on, moves, rides: false, press, drawn: None, placed: None, flat: false, over: None }
    }

    fn center(&self) -> (f32, f32) {
        (self.item.rect.w / 2.0, self.item.rect.h / 2.0)
    }

    fn enter(&mut self, now: Time) {
        let Moves { x, y, w, h, scale, alpha, pivot } = &mut self.moves;
        let (to_x, to_y) = (x.target(), y.target());
        let fade = |start| Track::new(0.0, 1.0, Way::Ease(FADE_IN), start);
        match self.item.enter {
            Enter::None => {}
            Enter::Fade => *alpha = fade(now),
            Enter::Follow => *alpha = fade(now + FADE_OUT),
            Enter::Grow => {
                *pivot = (self.item.rect.w / 2.0, self.item.rect.h / 2.0);
                *scale = Track::new(SMALL, 1.0, GLIDES, now);
                // 없어지는 것이 비켜난 뒤에 나타난다.
                *alpha = fade(now + FADE_OUT / 2);
            }
            Enter::Slide(dx, dy) => {
                *x = Track::new(to_x + dx, to_x, GLIDES, now);
                *y = Track::new(to_y + dy, to_y, GLIDES, now);
            }
            Enter::Pop(center) => {
                *pivot = (center.0 - to_x, center.1 - to_y);
                *scale = Track::new(POP, 1.0, SNAPS, now);
                *alpha = fade(now);
            }
            Enter::Spread(from) => {
                let track = |from: f32, to: f32| Track::new(from, to, MORPHS, now);
                (*x, *y) = (track(to_x + from.x, to_x), track(to_y + from.y, to_y));
                (*w, *h) = (track(from.w, w.target()), track(from.h, h.target()));
                *alpha = fade(now);
            }
        }
    }

    /// 나타난 것과 반대로 사라진다.
    fn leave(&mut self, now: Time) {
        match self.item.enter {
            Enter::None => self.moves.alpha = Track::rest(0.0),
            Enter::Slide(dx, dy) => {
                let Moves { x, y, .. } = &mut self.moves;
                x.go(x.target() + dx, GLIDES, now, now);
                y.go(y.target() + dy, GLIDES, now, now);
            }
            Enter::Fade | Enter::Follow => self.moves.fade(0.0, FADE_OUT, now, now),
            Enter::Spread(to) => {
                let Moves { x, y, w, h, .. } = &mut self.moves;
                x.go(x.target() + to.x, MORPHS, now, now);
                y.go(y.target() + to.y, MORPHS, now, now);
                w.go(to.w, MORPHS, now, now);
                h.go(to.h, MORPHS, now, now);
                // 가렸던 것을 지나간 뒤에 흐려진다.
                self.moves.fade(0.0, FADE_OUT, now + FADE_OUT / 2, now);
            }
            Enter::Grow | Enter::Pop(_) => {
                if self.item.enter == Enter::Grow {
                    self.moves.pivot = self.center();
                }
                self.moves.scale.go(SMALL, GLIDES, now, now);
                self.moves.fade(0.0, FADE_OUT, now, now);
            }
        }
    }

    /// 사라지기 시작한다. `with_face`면 면이 사라지는 대로 따라 사라진다.
    fn depart(&mut self, with_face: bool, now: Time) {
        self.rides = with_face;
        if !with_face {
            self.leave(now);
        }
    }

    /// 사라졌는지 여부. 흐려진 뒤에는 자리가 덜 가라앉았어도 없앤다.
    fn is_gone(&self, now: Time) -> bool {
        let faded = self.moves.alpha.target() == 0.0 && now >= self.moves.alpha.end();
        faded || now >= self.moves.end()
    }

    fn pose(&self, now: Time) -> Pose {
        let mut pose = self.moves.pose(now);
        let press = self.press.at(now).at;
        if press != 1.0 {
            pose.pivot = self.center();
            pose.scale *= press;
        }
        pose
    }

    /// `pose`는 면의 움직임까지 넣은 모습이다.
    fn frame(&mut self, pose: Pose, now: Time, stage: &mut dyn Stage) -> Next {
        // 누르거나 읽기만 하는 자리에는 층을 두지 않는다.
        if self.item.is_empty() {
            if self.drawn.take().is_some() {
                stage.remove(self.layer);
            }
            (self.placed, self.flat) = (None, false);
            return Next::Rest;
        }
        let size = (self.moves.w.at(now).at, self.moves.h.at(now).at);
        let (marks, version) = match &self.item.look {
            Look::Marks(marks) => (Some(marks), None),
            Look::Live(live) => (None, Some(live.version())),
        };
        let fresh = self.drawn.as_ref().is_some_and(|drawn| {
            let same = (drawn.size, drawn.bleed, drawn.back, drawn.version)
                == (size, self.item.bleed, self.item.back, version);
            let due = match drawn.next {
                Next::Vsync => true,
                Next::At(at) => now >= at,
                Next::Rest => false,
            };
            same && !due && marks.is_none_or(|marks| drawn.marks == *marks)
        });
        if !fresh {
            let item = &self.item;
            stage.draw(self.layer, size, item.bleed, &mut |painter| item.draw(size, now, painter));
            let next = if let Look::Live(live) = &item.look { live.next(now) } else { Next::Rest };
            let marks = marks.cloned().unwrap_or_default();
            self.drawn = Some(Drawn { size, bleed: item.bleed, back: item.back, marks, version, next });
        }
        let (shift, until) = match &self.item.look {
            Look::Live(live) => live.shift(now),
            Look::Marks(_) => ((0.0, 0.0), Time::ZERO),
        };
        let mut pose = pose;
        (pose.x, pose.y) = (pose.x + shift.0.round(), pose.y + shift.1.round());
        let flat = pose.scale != 1.0;
        if flat != self.flat {
            stage.flatten(self.layer, flat);
            self.flat = flat;
        }
        if self.placed != Some(pose) {
            stage.place(self.layer, pose);
            self.placed = Some(pose);
        }
        let next = self.drawn.as_ref().map_or(Next::Rest, |drawn| drawn.next);
        if now < self.moves.end().max(self.press.end()).max(until) { Next::Vsync } else { next }
    }
}

/// `pose`인 면 위에 `own`으로 놓인 것의 모습. 면이 커지거나 줄거나 흐려지면 그 위의 것도 똑같이 된다.
fn upon(pose: Pose, own: Pose) -> Pose {
    let along =
        |from: f32, pivot: f32, at: f32, center: f32| from + pivot + (at + center - pivot) * pose.scale - center;
    Pose {
        x: along(pose.x, pose.pivot.0, own.x, own.pivot.0),
        y: along(pose.y, pose.pivot.1, own.y, own.pivot.1),
        scale: pose.scale * own.scale,
        pivot: own.pivot,
        alpha: pose.alpha * own.alpha,
    }
}

/// 넓은 줄을 눌렀을 때 드러나는 면.
#[derive(Debug)]
struct Glow<A> {
    of: Id,
    entry: Entry<A>,
}

/// 페이지, 막대, 창 하나의 층들. 스크롤되는 것은 층 하나에 모아 그 층만 옮긴다.
#[derive(Debug)]
pub struct Surface<A> {
    layer: LayerId,
    inside: LayerId,
    entries: Vec<Entry<A>>,
    /// 사라지고 있는 것.
    ghosts: Vec<Entry<A>>,
    glow: Option<Glow<A>>,
    moves: Moves,
    /// 스크롤되는 내용만 옮긴 거리.
    slide: Track,
    placed: Option<Pose>,
    inside_placed: Option<Pose>,
    /// 마지막으로 그린 차례.
    order: Option<[Vec<LayerId>; 2]>,
    size: (f32, f32),
    /// 스크롤되는 층의 크기.
    long: (f32, f32),
    /// 더 쓰지 않는 층.
    dead: Vec<LayerId>,
    /// 사라지고 있는지 여부.
    pub leaving: bool,
    /// 스크롤되는 내용이 보이는 화면의 자리.
    pub clip: Option<Rect>,
    clipped: Option<Rect>,
}

impl<A> Surface<A> {
    pub fn new(ids: &mut Ids) -> Self {
        Self {
            layer: ids.give(),
            inside: ids.give(),
            entries: Vec::new(),
            ghosts: Vec::new(),
            glow: None,
            moves: Moves::rest((0.0, 0.0), (0.0, 0.0)),
            slide: Track::rest(0.0),
            placed: None,
            inside_placed: None,
            order: None,
            size: (0.0, 0.0),
            long: (0.0, 0.0),
            dead: Vec::new(),
            leaving: false,
            clip: None,
            clipped: None,
        }
    }

    pub fn layer(&self) -> LayerId {
        self.layer
    }

    /// 보이는 항목과 그 층의 번호. 뒤에 있는 것부터.
    pub fn items(&self) -> impl DoubleEndedIterator<Item = (&Item<A>, LayerId)> {
        self.entries.iter().map(|entry| (&entry.item, entry.layer))
    }

    /// 층마다의 지금 모습. 면의 움직임은 여기에서 한 번만 셈하고, 그 위의 것은 면에서의 자리만 갖는다.
    fn poses(&self, now: Time) -> HashMap<LayerId, Pose> {
        let all = || self.entries.iter().chain(&self.ghosts);
        let faces: HashMap<Id, &Entry<A>> = all().map(|entry| (entry.item.id, entry)).collect();
        let glow = self.glow.as_ref().map(|glow| &glow.entry);
        let pose = |entry: &Entry<A>| {
            let (mut pose, mut on) = (entry.pose(now), entry.on);
            // 카드 위의 줄 위의 스위치처럼 겹겹이 놓인다.
            while let Some(face) = on.and_then(|id| faces.get(&id)) {
                pose = upon(face.pose(now), pose);
                on = face.on;
            }
            // 글자가 번지지 않게 화소에 맞춘다. 크기가 바뀌는 동안에는 맞출 화소가 없다.
            if pose.scale == 1.0 {
                (pose.x, pose.y) = (pose.x.round(), pose.y.round());
            }
            pose
        };
        all().chain(glow).map(|entry| (entry.layer, pose(entry))).collect()
    }

    /// 지금 그리는 항목과 그 모습. 사라지고 있는 것까지 뒤에 있는 것부터 있다. 스크롤한 만큼은 넣지 않는다.
    pub fn shown(&self, now: Time) -> Vec<(&Item<A>, Pose, bool)> {
        let slide = self.slide.at(now).at.round();
        let poses = self.poses(now);
        let pose = |entry: &Entry<A>| {
            let own = poses[&entry.layer];
            let (x, y) = if let Look::Live(live) = &entry.item.look { live.shift(now).0 } else { (0.0, 0.0) };
            let slide = if entry.item.pinned { 0.0 } else { slide };
            Pose { x: own.x + x.round(), y: own.y + y.round() + slide, ..own }
        };
        let leaves = |entry: &Entry<A>| self.ghosts.iter().any(|ghost| ghost.layer == entry.layer);
        self.in_order().into_iter().map(|entry| (&entry.item, pose(entry), leaves(entry))).collect()
    }

    /// 새로 배치한 항목을 받는다.
    pub fn set(&mut self, items: Vec<Item<A>>, News { cause, view, scrolled }: News, ids: &mut Ids, now: Time) {
        // 보던 것이 화면의 같은 높이에 남도록, 있던 것을 모두 스크롤한 만큼 옮긴다.
        let glow = self.glow.iter_mut().map(|glow| &mut glow.entry);
        for entry in self.entries.iter_mut().chain(&mut self.ghosts).chain(glow).filter(|entry| !entry.item.pinned) {
            // 면 위의 것은 면이 옮겨 가면 따라간다.
            if entry.on.is_none() {
                entry.moves.y.shift(scrolled);
            }
            entry.item.rect.y += scrolled;
        }
        let order: Vec<_> = self.in_order().into_iter().map(|entry| entry.layer).collect();
        // 새 배치에서 항목마다의 자리와, 전부터 있던 면.
        let places: HashMap<Id, Rect> = items.iter().map(|item| (item.id, item.rect)).collect();
        let stood: HashSet<Id> = self.entries.iter().map(|entry| entry.item.id).collect();
        let mut old: Vec<Option<Entry<A>>> = std::mem::take(&mut self.entries).into_iter().map(Some).collect();
        let moves = matches!(cause, Cause::Change | Cause::Raise | Cause::Drag | Cause::Drop(_));
        let seen = |rect: Rect, pinned: bool| pinned || rect.y < view.1 && rect.y + rect.h > view.0;
        for item in items {
            let on = item.on.filter(|id| *id != item.id && places.contains_key(id));
            let corner = on.map_or((0.0, 0.0), |id| (places[&id].x, places[&id].y));
            let to = (item.rect.x - corner.0, item.rect.y - corner.1);
            let same = |entry: &Entry<A>| entry.item.id == item.id;
            let known = old.iter_mut().find(|entry| entry.as_ref().is_some_and(same)).and_then(Option::take);
            // 사라지던 것이 돌아오면 그 자리와 투명도에서 되돌아온다.
            let back = || {
                let index = self.ghosts.iter().position(same)?;
                let mut ghost = self.ghosts.remove(index);
                ghost.rides = false;
                ghost.moves.fade(1.0, FADE_IN, now, now);
                ghost.moves.scale.go(1.0, GLIDES, now, now);
                Some(ghost)
            };
            let Some(mut entry) = known.or_else(back) else {
                let mut entry = Entry::new(item, ids.give(), on, to);
                // 면도 새로 생겼으면 면이 나타나는 대로 따라 나타난다.
                let alone = on.is_none_or(|id| stood.contains(&id));
                if moves && alone && seen(entry.item.rect, entry.item.pinned) {
                    entry.enter(now);
                    if on.is_some() && entry.item.enter == Enter::Grow {
                        // 옛 내용이 비켜난 뒤에 나타나면 그 사이에 빈 면이 보인다.
                        entry.moves.alpha = Track::new(0.0, 1.0, Way::Ease(FADE_IN), now);
                    }
                }
                self.entries.push(entry);
                continue;
            };
            let shown = seen(item.rect, item.pinned) || seen(entry.item.rect, item.pinned);
            let moved = std::mem::replace(&mut entry.on, on) != on;
            let way = if item.back.is_some() { MORPHS } else { GLIDES };
            let Moves { x, y, w, h, .. } = &mut entry.moves;
            let from = (x.target(), y.target());
            if item.back.is_some() && cause != Cause::Still && item.glides && shown {
                w.go(item.rect.w, way, now, now);
                h.go(item.rect.h, way, now, now);
            } else {
                (*w, *h) = (Track::rest(item.rect.w), Track::rest(item.rect.h));
            }
            if cause == Cause::Still || !item.glides || !shown || moved {
                (*x, *y) = (Track::rest(to.0), Track::rest(to.1));
            } else if cause == Cause::Drag {
                // 돌아가던 중에 잡았으면 남은 움직임을 이어 간다.
                x.shift(to.0 - from.0);
                y.shift(to.1 - from.1);
            } else if let Cause::Drop(velocity) = cause
                && from != to
            {
                let launch = |track: &Track, to: f32, velocity: f32| {
                    let from = Place { at: track.at(now).at, velocity };
                    Track::launch(from, to, GLIDES, now)
                };
                (*x, *y) = (launch(x, to.0, velocity.0), launch(y, to.1, velocity.1));
            } else {
                x.go(to.0, way, now, now);
                y.go(to.1, way, now, now);
            }
            if cause == Cause::Still {
                entry.moves = Moves::rest(to, (item.rect.w, item.rect.h));
            }
            entry.item = item;
            self.entries.push(entry);
        }
        for mut entry in old.into_iter().flatten() {
            if moves && seen(entry.item.rect, entry.item.pinned) {
                let kept = |layer: &&LayerId| self.entries.iter().chain(&self.ghosts).any(|kept| kept.layer == **layer);
                let behind = order.iter().take_while(|layer| **layer != entry.layer).collect::<Vec<_>>();
                entry.over = behind.into_iter().rev().find(kept).copied();
                entry.depart(entry.on.is_some_and(|id| !places.contains_key(&id)), now);
                self.ghosts.push(entry);
            } else {
                self.dead.push(entry.layer);
            }
        }
        if cause == Cause::Still {
            self.dead.extend(self.ghosts.drain(..).map(|ghost| ghost.layer));
        }
    }

    /// 창을 닫는다. 항목이 저마다 사라진 뒤 [`Self::is_gone`]이 참이 된다.
    pub fn close(&mut self, now: Time) {
        self.leaving = true;
        let mut over = None;
        for mut entry in std::mem::take(&mut self.entries) {
            entry.over = over.replace(entry.layer);
            entry.depart(entry.on.is_some(), now);
            self.ghosts.push(entry);
        }
    }

    pub fn is_gone(&self, now: Time) -> bool {
        let faded = self.moves.alpha.target() == 0.0 && now >= self.moves.alpha.end();
        self.leaving
            && (faded || self.entries.is_empty() && self.ghosts.iter().all(|ghost| ghost.rides || ghost.is_gone(now)))
    }

    /// 페이지가 나타난다. `away`는 펼쳐지기 전의 줄에서 내용의 처음까지의 거리.
    pub fn come(&mut self, turn: Turn, away: Option<f32>, density: f32, now: Time) {
        let shift = SHIFT * density;
        let from = |from: f32| Track::new(from, 0.0, GLIDES, now);
        match turn {
            Turn::Side(true) | Turn::Deeper => self.moves.x = from(shift),
            Turn::Side(false) | Turn::Shallower => self.moves.x = from(-shift / 2.0),
            Turn::Rise => self.moves.y = from(shift * 2.0),
            Turn::Unfold(_) => match away {
                Some(away) => self.slide = from(away),
                None => self.moves.x = from(shift),
            },
            Turn::Sink | Turn::Fold(_) | Turn::Drop => {}
        }
        // 떠나는 페이지와 함께 바뀌어야 그 사이에 바탕만 보이는 때가 없다.
        self.moves.alpha = Track::new(0.0, 1.0, Way::Ease(FADE_IN), now);
    }

    /// 페이지가 사라진다.
    pub fn go(&mut self, turn: Turn, away: Option<f32>, density: f32, now: Time) {
        let shift = SHIFT * density;
        self.leaving = true;
        let to = |track: &mut Track, to: f32| track.go(to, GLIDES, now, now);
        match turn {
            Turn::Side(true) | Turn::Deeper => to(&mut self.moves.x, -shift / 2.0),
            Turn::Side(false) | Turn::Shallower => to(&mut self.moves.x, shift),
            Turn::Sink => to(&mut self.moves.y, shift * 2.0),
            Turn::Drop => {
                to(&mut self.moves.y, shift / 2.0);
                self.moves.pivot = (self.size.0 / 2.0, self.size.1 / 2.0);
                self.moves.scale.go(POP, GLIDES, now, now);
            }
            Turn::Fold(_) => match away {
                Some(away) => to(&mut self.slide, away),
                None => to(&mut self.moves.x, shift),
            },
            Turn::Rise | Turn::Unfold(_) => {}
        }
        self.moves.fade(0.0, FADE_OUT, now, now);
    }

    /// 움직이고 있는 항목이 제자리에서 떨어진 거리.
    pub fn away(&self, id: Id, now: Time) -> (f32, f32) {
        let Some(entry) = self.entries.iter().find(|entry| entry.item.id == id) else { return (0.0, 0.0) };
        let (own, all) = (self.poses(now)[&entry.layer], self.moves.pose(now));
        let slide = if entry.item.pinned { 0.0 } else { self.slide.at(now).at };
        let (x, y) = (entry.item.rect.x.round(), entry.item.rect.y.round());
        (own.x + all.x.round() - x, own.y + all.y.round() + slide.round() - y)
    }

    /// 항목 하나를 지금 자리에서 `by`만큼 옮긴다.
    pub fn send(&mut self, id: Id, by: f32, now: Time) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.item.id == id) {
            entry.moves.y.go(entry.moves.y.target() + by, GLIDES, now, now);
        }
    }

    /// 항목 하나를 `by`만큼 떨어진 곳에서 데려온다.
    pub fn bring(&mut self, id: Id, by: f32, now: Time) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.item.id == id) {
            let to = entry.moves.y.target();
            entry.moves.y = Track::new(to + by, to, GLIDES, now);
        }
    }

    pub fn press(&mut self, id: Id, (fill, density): (Color, f32), still: bool, ids: &mut Ids, now: Time) {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.item.id == id) else { return };
        if let Look::Live(live) = &entry.item.look {
            live.pressed(true, now);
        }
        let to = match entry.item.press {
            Press::None => return,
            Press::Small => PRESSED,
            Press::Wide => PRESSED_WIDE,
        };
        if !still {
            entry.press.go(to, Way::Spring(TOUCH), now, now);
        }
        if entry.item.press == Press::Wide {
            // 위아래의 줄에 닿아 보이지 않게 조금 줄인다.
            let rect = entry.item.rect.inset(TIGHT * density);
            let rect = Rect { x: entry.item.rect.x, w: entry.item.rect.w, ..rect };
            let (Rect { w, h, .. }, pinned) = (rect, entry.item.pinned);
            let radius = ROUND_S * density;
            let mut face = Item::new(
                id,
                rect,
                Look::paint(|painter| {
                    painter.fill(Rect::new(0.0, 0.0, w, h), radius, fill);
                }),
            );
            face.pinned = pinned;
            // 줄이 눌리고 옮겨 가는 대로 따라간다.
            let mut glow = Entry::new(face, ids.give(), Some(id), (0.0, TIGHT * density));
            glow.moves.alpha = Track::new(0.0, 1.0, Way::Ease(LIT), now);
            self.dead.extend(self.glow.replace(Glow { of: id, entry: glow }).map(|glow| glow.entry.layer));
        }
    }

    pub fn release(&mut self, id: Id, now: Time) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.item.id == id) {
            entry.press.go(1.0, SNAPS, now, now);
            if let Look::Live(live) = &entry.item.look {
                live.pressed(false, now);
            }
        }
        if let Some(glow) = self.glow.as_mut().filter(|glow| glow.of == id) {
            glow.entry.moves.fade(0.0, DIM, now, now);
        }
    }

    /// 층의 내용이 지워졌다. 다음 프레임에 모두 다시 그린다.
    pub fn forget(&mut self) {
        (self.placed, self.inside_placed, self.order) = (None, None, None);
        let glow = self.glow.iter_mut().map(|glow| &mut glow.entry);
        for entry in self.entries.iter_mut().chain(&mut self.ghosts).chain(glow) {
            (entry.drawn, entry.placed, entry.flat) = (None, None, false);
        }
    }

    /// 모든 층을 지운다.
    pub fn clear(&mut self, stage: &mut dyn Stage) {
        let glow = self.glow.take().map(|glow| glow.entry);
        let all = self.entries.drain(..).chain(self.ghosts.drain(..)).chain(glow).map(|entry| entry.layer);
        self.dead.extend(all);
        self.dead.extend([self.inside, self.layer]);
        self.dead.drain(..).for_each(|layer| stage.remove(layer));
        self.forget();
    }

    /// `top`은 내용에서 화면의 맨 위에 보이는 자리, `size`는 화면의 크기, `height`는 내용의 높이.
    pub fn frame(&mut self, now: Time, top: f32, size: (f32, f32), height: f32, stage: &mut dyn Stage) -> Next {
        let gone = self.ghosts.extract_if(.., |ghost| !ghost.rides && ghost.is_gone(now)).map(|ghost| ghost.layer);
        self.dead.extend(gone);
        // 면을 따라 사라지던 것은 면과 함께 없앤다.
        loop {
            let faces: HashSet<Id> = self.entries.iter().chain(&self.ghosts).map(|entry| entry.item.id).collect();
            let alone = |ghost: &mut Entry<A>| ghost.rides && ghost.on.is_none_or(|id| !faces.contains(&id));
            let before = self.dead.len();
            self.dead.extend(self.ghosts.extract_if(.., alone).map(|ghost| ghost.layer));
            if self.dead.len() == before {
                break;
            }
        }
        let dark = |glow: &mut Glow<A>| glow.entry.moves.alpha.target() == 0.0 && glow.entry.is_gone(now);
        self.dead.extend(self.glow.take_if(dark).map(|glow| glow.entry.layer));

        let (mut next, poses) = (Next::Rest, self.poses(now));
        let glow = self.glow.iter_mut().map(|glow| &mut glow.entry);
        for entry in self.entries.iter_mut().chain(&mut self.ghosts).chain(glow) {
            next = next.sooner(entry.frame(poses[&entry.layer], now, stage));
        }
        self.arrange(size, height, stage);
        let inside = Pose { y: self.slide.at(now).at.round() - top.round(), ..Pose::default() };
        if self.inside_placed != Some(inside) {
            stage.place(self.inside, inside);
            self.inside_placed = Some(inside);
        }
        let pose = self.moves.pose(now);
        let pose = Pose { x: pose.x.round(), y: pose.y.round(), ..pose };
        if self.placed != Some(pose) {
            if (pose.scale != 1.0) != self.placed.is_some_and(|placed| placed.scale != 1.0) {
                stage.flatten(self.layer, pose.scale != 1.0);
            }
            stage.place(self.layer, pose);
            self.placed = Some(pose);
        }
        self.dead.drain(..).for_each(|layer| stage.remove(layer));
        if now < self.moves.end().max(self.slide.end()) { Next::Vsync } else { next }
    }

    /// 놓인 차례가 바뀌었으면 다시 적는다. 스크롤되는 것보다 앞에 적은 고정된 항목은 그 뒤에, 나머지는 그 위에 놓는다.
    /// 보이는 것과 사라지는 것을 뒤에 있는 것부터.
    fn in_order(&self) -> Vec<&Entry<A>> {
        let mut order: Vec<_> = self.entries.iter().collect();
        let mut rest: Vec<_> = self.ghosts.iter().collect();
        // 뒤에 있던 것이 없는 것은 차례대로 맨 뒤에 놓는다.
        let mut bottom = 0;
        while !rest.is_empty() {
            let place = |ghost: &&Entry<A>| order.iter().position(|entry| Some(entry.layer) == ghost.over);
            let found = rest.iter().enumerate().find_map(|(index, ghost)| Some((index, place(ghost)? + 1)));
            // 뒤에 있던 것도 사라지는 중이면 그것부터 놓는다.
            let waits = |ghost: &&Entry<A>| rest.iter().any(|other| Some(other.layer) == ghost.over);
            let first = rest.iter().position(|ghost| !waits(ghost)).unwrap_or(0);
            let (index, at) = found.unwrap_or((first, bottom));
            order.insert(at, rest.remove(index));
            bottom += usize::from(found.is_none());
        }
        order
    }

    fn arrange(&mut self, size: (f32, f32), height: f32, stage: &mut dyn Stage) {
        let (mut behind, mut inside, mut above) = (Vec::new(), Vec::new(), Vec::new());
        let glow = self.glow.as_ref().map(|glow| (glow.of, glow.entry.layer));
        let drawn = |entry: &&Entry<A>| !entry.item.is_empty();
        for entry in self.in_order().into_iter().filter(drawn) {
            let list = match entry.item.pinned {
                false => &mut inside,
                true if inside.is_empty() => &mut behind,
                true => &mut above,
            };
            list.extend(glow.filter(|(of, _)| *of == entry.item.id).map(|(_, layer)| layer));
            list.push(entry.layer);
        }
        behind.push(self.inside);
        behind.append(&mut above);
        // 층의 밖은 잘린다. 글이 한 줄 늘 때마다 다시 적지 않도록 화면의 높이 단위로 넉넉하게 잡는다.
        let long = (size.0, (height / size.1).ceil().max(1.0) * size.1 + size.1);
        let old = self.order.take().filter(|_| (self.size, self.long, self.clipped) == (size, long, self.clip));
        (self.size, self.long, self.clipped) = (size, long, self.clip);
        if old.as_ref().is_none_or(|[_, old]| *old != inside) {
            stage.draw(self.inside, long, 0.0, &mut |painter| inside.iter().for_each(|&layer| painter.layer(layer)));
        }
        if old.as_ref().is_none_or(|[old, _]| *old != behind) {
            let (inside, clip) = (self.inside, self.clip);
            stage.draw(self.layer, size, 0.0, &mut |painter| {
                for &layer in &behind {
                    match clip.filter(|_| layer == inside) {
                        Some(clip) => painter.posed(Pose::default(), Some(clip), &mut |painter| painter.layer(layer)),
                        None => painter.layer(layer),
                    }
                }
            });
        }
        self.order = Some([behind, inside]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl<A> Surface<A> {
        /// 그리는 차례대로 항목의 이름.
        fn names(&self) -> Vec<&'static str> {
            self.in_order().into_iter().map(|entry| entry.item.id.0).collect()
        }
    }

    #[test]
    fn what_leaves_fades_in_front_of_what_it_was_in_front_of() {
        let item = |name: &'static str| -> Item<()> {
            let look = Look::paint(|painter| painter.fill(Rect::new(0.0, 0.0, 10.0, 10.0), 0.0, Color(0xff00_0000)));
            Item::new(Id::one(name), Rect::new(0.0, 0.0, 10.0, 10.0), look).pinned()
        };
        let mut ids = Ids::default();
        let mut surface = Surface::<()>::new(&mut ids);
        let news = |cause| News { cause, view: (0.0, 100.0), scrolled: 0.0 };
        let mut set = |surface: &mut Surface<()>, names: &[&'static str], cause| {
            surface.set(names.iter().map(|name| item(name)).collect(), news(cause), &mut ids, Time::ZERO);
            surface.names()
        };
        assert_eq!(set(&mut surface, &["veil", "chip", "text", "top"], Cause::Open), ["veil", "chip", "text", "top"]);
        // 바탕을 덮는 것의 앞에 있던 것은 사라지는 동안에도 그 앞에 있다.
        assert_eq!(set(&mut surface, &["veil", "top", "new"], Cause::Change), ["veil", "chip", "text", "top", "new"]);
        assert_eq!(set(&mut surface, &["new"], Cause::Change), ["veil", "chip", "text", "top", "new"]);
    }

    #[test]
    fn a_background_spreads_from_its_first_shape_and_folds_back_to_it() {
        let mut ids = Ids::default();
        let mut surface = Surface::<()>::new(&mut ids);
        let mut set = |surface: &mut Surface<()>, width: Option<f32>, at: u64| {
            let item = width.map(|width| {
                let mut item = Item::new(Id::one("field"), Rect::new(0.0, 0.0, width, 40.0), Look::none());
                item.back = Some((20.0, Color(0xff00_0000)));
                item.enter = Enter::Spread(Rect::new(160.0, 0.0, 40.0, 40.0));
                item
            });
            let news = News { cause: Cause::Change, view: (0.0, 100.0), scrolled: 0.0 };
            surface.set(item.into_iter().collect(), news, &mut ids, Duration::from_millis(at));
        };
        // 왼쪽 끝과 폭.
        let shape = |surface: &Surface<()>, at: u64| {
            let (moves, now) = (surface.entries.iter().chain(&surface.ghosts).next()?.moves, Duration::from_millis(at));
            Some((moves.x.at(now).at, moves.w.at(now).at))
        };
        set(&mut surface, Some(200.0), 0);
        assert_eq!(shape(&surface, 0), Some((160.0, 40.0)));
        let (x, w) = shape(&surface, 80).unwrap();
        // 오른쪽 끝은 제자리에 있다.
        assert!(x > 20.0 && (x + w - 200.0).abs() < 0.01, "{x} {w}");
        // 펼쳐지던 도중에 접어도 그 자리에서 이어 간다.
        set(&mut surface, None, 80);
        assert_eq!(shape(&surface, 80), Some((x, w)));
        set(&mut surface, Some(200.0), 120);
        assert_eq!(shape(&surface, 3000), Some((0.0, 200.0)));
        // 그대로 있으면서 폭만 바뀌어도 움직인다.
        set(&mut surface, Some(100.0), 3000);
        assert_eq!(shape(&surface, 3000), Some((0.0, 200.0)));
        assert_eq!(shape(&surface, 6000), Some((0.0, 100.0)));
    }
}
