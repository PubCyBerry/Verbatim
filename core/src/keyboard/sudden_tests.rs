//! 음성 키보드에서 한 프레임에 나타나거나, 사라지거나, 자리를 뛰어 옮기는 것과, 겹쳐서 읽을 수 없는 글과 그림이 없는지 본다.
//!
//! 상태를 무작위로 바꾸며 프레임마다 그린 것을 앞 프레임과 견준다. 새로 그리는 것을 만들면 저절로 검사된다. 그것을 나타나게 하는 상태가
//! 새것이면 [`EVENTS`]에 넣는다.

use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use super::{
    Face,
    fit_tests::{advance, ink::inked},
    paint::{Align, Canvas, Color, Icon, Rect, Step, Type},
    scene::{Enter, SPEECH, Scene, Shape, Target},
};
use crate::{
    catalog::LANGUAGES,
    clip::Preview,
    keys::{Code, Cursor, Editor, Gestures, Layer, Memory, Side},
    say::{Locale, app, keyboard, locale, undoing, within},
    state::Unheard,
    tokens::S10,
};

const SHAPE: Shape = Shape { width: 360.0, insets: [0.0; 3], dp: 1.0, font: 1.0, screen: 780.0, top: 0.0 };
/// 나눈 자판을 쓰는 태블릿.
const WIDE: Shape = Shape { width: 824.0, screen: 1318.0, ..SHAPE };
pub(super) const START: Cursor = Cursor { start: 0, end: 0, composed: -1 };
const FRAME: u64 = 16;

/// 한 프레임에 이만큼(0~1) 넘게 진해지거나 옅어지면 갑자기 바뀐 것이다. 가장 빠른 용수철(`TOUCH`)과 옅어짐이 겹쳐도 이를 넘지 않는다.
const SUDDEN: f32 = 0.45;

/// 이보다 옅은 것은 보지 않는다.
const FAINT: f32 = 0.06;

/// 한 프레임에 이보다 멀리(dp) 옮겨 가면 뛴 것이다. 고리가 한쪽에서 반대쪽으로 갈 때 가장 빠르면 50쯤이다.
const JUMP: f32 = 56.0;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    Text(String),
    Icon(Icon),
    Fill,
    Shape,
    Picture,
}

#[derive(Clone, Debug)]
pub(super) struct Mark {
    pub(super) what: What,
    pub(super) rect: Rect,
    color: u32,
    pub(super) alpha: f32,
    /// 도형의 둘레에 있는 점.
    points: Vec<(f32, f32)>,
    /// 화면의 옆으로 나가지 않은 정도(0~1).
    inside: f32,
    /// 잘리지 않고 보이는 부분.
    pub(super) shown: Rect,
    /// 도형의 선을 둥글게 넓힌 폭.
    round: f32,
}

impl Mark {
    /// 불투명도를 뺀 색이 `color`인지 여부.
    pub(super) fn is(&self, color: u32) -> bool {
        self.color == color
    }
}

/// 그린 것을 모두 적는다.
#[derive(Default)]
pub(super) struct Seen {
    pub(super) marks: Vec<Mark>,
    clip: Option<Rect>,
    /// 화면의 폭.
    screen: f32,
}

impl Seen {
    /// 폭이 `screen`인 화면.
    pub(super) fn new(screen: f32) -> Self {
        Self { screen, ..Self::default() }
    }

    fn add(&mut self, what: What, rect: Rect, color: Color) {
        let alpha = (color.0 >> 24) as f32 / 255.0;
        // 잘려서 일부만 보이면 그만큼만 있는 것으로 본다.
        let whole = self.clip.map_or(1.0, |clip| {
            let (right, bottom) = ((rect.x + rect.w).min(clip.x + clip.w), (rect.y + rect.h).min(clip.y + clip.h));
            let (w, h) = (right - rect.x.max(clip.x), bottom - rect.y.max(clip.y));
            (w.max(0.0) / rect.w.min(clip.w)).min(1.0) * (h.max(0.0) / rect.h.min(clip.h)).min(1.0)
        });
        let alpha = alpha * whole;
        // 화면의 옆으로 거의 다 나간 것은 보이는 만큼만 센다. 고리가 벽을 따라 구르는 동안의 버튼이 그렇다.
        let wide = (rect.x + rect.w).min(self.screen) - rect.x.max(0.0);
        let inside = if wide < rect.w - 0.5 { (wide / 64.0).clamp(0.0, 1.0) } else { 1.0 };
        // 아주 작게 그린 그림은 진해도 거의 보이지 않는다. 작은 것에서 자라는 것은 나타나는 움직임이다.
        let alpha = if matches!(what, What::Icon(_)) { alpha * (rect.w / 18.0).min(1.0) } else { alpha };
        // 그림자는 여러 겹이 모두 옅다.
        if alpha > FAINT && rect.w > 0.5 && rect.h > 0.5 {
            let color = color.0 & 0x00ff_ffff;
            let shown = self.clip.map_or(rect, |clip| {
                let (x, y) = (rect.x.max(clip.x), rect.y.max(clip.y));
                Rect::new(x, y, (rect.x + rect.w).min(clip.x + clip.w) - x, (rect.y + rect.h).min(clip.y + clip.h) - y)
            });
            self.marks.push(Mark { what, rect, color, alpha, points: Vec::new(), inside, shown, round: 0.0 });
        }
    }
}

impl Canvas for Seen {
    fn round_rect(&mut self, rect: Rect, _: f32, color: Color) {
        self.add(What::Fill, rect, color);
    }

    fn icon(&mut self, icon: Icon, (x, y): (f32, f32), size: f32, _: f32, color: Color) {
        self.add(What::Icon(icon), Rect::new(x - size / 2.0, y - size / 2.0, size, size), color);
    }

    fn shape(&mut self, steps: &[Step], round: f32, color: Color) {
        let mut points: Vec<(f32, f32)> = Vec::new();
        for step in steps {
            match *step {
                Step::Move(x, y) | Step::Line(x, y) => points.push((x, y)),
                Step::Curve([ax, ay, bx, by, x, y]) => {
                    let from = points.last().copied().unwrap_or((x, y));
                    let curve = |t: f32, a: f32, b: f32, c: f32, d: f32| {
                        let s = 1.0 - t;
                        s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d
                    };
                    points.extend(
                        [0.25, 0.5, 0.75, 1.0].map(|t| (curve(t, from.0, ax, bx, x), curve(t, from.1, ay, by, y))),
                    );
                }
                Step::Close => {}
            }
        }
        let around = points.iter().map(|&(x, y)| Rect::new(x, y, 0.0, 0.0)).reduce(Rect::around);
        let count = self.marks.len();
        if let Some(around) = around {
            self.add(What::Shape, around.inset(-round), color);
        }
        self.marks[count..].iter_mut().for_each(|mark| {
            (mark.points, mark.round) = (std::mem::take(&mut points), round);
        });
    }

    fn picture(&mut self, rect: Rect, _: f32, alpha: f32) {
        self.add(What::Picture, rect, Color(0xff00_0000).fade(alpha));
    }

    fn text(&mut self, text: &str, (x, y): (f32, f32), align: Align, kind: Type, color: Color) {
        let wide = self.width(text, kind);
        let x = match align {
            Align::Start => x,
            Align::Center => x - wide / 2.0,
            Align::End => x - wide,
        };
        self.add(What::Text(text.to_owned()), Rect::new(x, y - kind.size / 2.0, wide, kind.size), color);
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        text.chars().map(advance).sum::<f32>() * kind.size
    }

    fn ink(&mut self, text: &str, kind: Type) -> Rect {
        let [x, y, w, h] = inked(text, self.width(text, kind), kind.size);
        Rect::new(x, y, w, h)
    }

    fn clipped(&mut self, rect: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        let last = self.clip.replace(rect);
        draw(self);
        self.clip = last;
    }
}

fn apart(a: Rect, b: Rect) -> f32 {
    let ((ax, ay), (bx, by)) = (a.center(), b.center());
    (ax - bx).hypot(ay - by)
}

fn alike(a: &Mark, b: &Mark) -> bool {
    let channels = |shift: u32| ((a.color >> shift) & 0xff).abs_diff((b.color >> shift) & 0xff);
    let sizes = (a.rect.w - b.rect.w).abs().max((a.rect.h - b.rect.h).abs());
    match (&a.what, &b.what) {
        (What::Fill | What::Shape, _) => {
            matches!(b.what, What::Fill | What::Shape)
                // 막대는 가운데를 거의 지키며 양쪽으로 늘어난다.
                && sizes < 2.0 * JUMP
                && [0, 8, 16].map(channels).iter().all(|&d| d < 90)
        }
        _ => a.what == b.what,
    }
}

/// 고리의 띠처럼 여러 조각으로 나뉘거나 이어지는 도형은 둘레의 점마다 가까이에 있던 것을 찾는다.
fn traced(mark: &Mark, other: &[Mark]) -> bool {
    let like = |old: &&Mark| {
        let channels = |shift: u32| ((mark.color >> shift) & 0xff).abs_diff((old.color >> shift) & 0xff);
        old.alpha > mark.alpha - SUDDEN && [0, 8, 16].map(channels).iter().all(|&d| d < 90)
    };
    let near = |&(x, y): &(f32, f32)| {
        let mut points = other.iter().filter(like).flat_map(|old| &old.points);
        points.any(|(a, b)| (a - x).hypot(b - y) < JUMP)
    };
    !mark.points.is_empty() && mark.points.iter().all(near)
}

/// `marks` 가운데 `other` 프레임에서 이어지는 것이 없는 것.
fn alone<'a>(marks: &'a [Mark], other: &'a [Mark]) -> impl Iterator<Item = &'a Mark> {
    marks.iter().filter(move |mark| {
        let follows =
            |old: &Mark| alike(mark, old) && old.alpha > mark.alpha - SUDDEN && apart(mark.rect, old.rect) < JUMP;
        // 옅어서 적지 않은 것이 있을 수 있다.
        mark.alpha * mark.inside > SUDDEN + FAINT && !other.iter().any(follows) && !traced(mark, other)
    })
}

/// 둘 다 이만큼(0~1) 넘게 보이면서 겹치면 읽을 수 없다. 서로 바뀌는 동안에는 둘을 더해도 1을 거의 넘지 않는다.
const READABLE: f32 = 0.55;

/// `cover`가 `at`을 덮는지 여부. 고리의 띠는 가운데가 비어 있으므로 선의 둘레만 덮는다.
fn covers(cover: &Mark, at: (f32, f32)) -> bool {
    match cover.what {
        What::Fill | What::Picture => cover.rect.contains(at.0, at.1),
        What::Shape if cover.round < 1.0 => cover.rect.contains(at.0, at.1),
        What::Shape => cover.points.iter().any(|(x, y)| (x - at.0).hypot(y - at.1) < cover.round),
        What::Text(_) | What::Icon(_) => false,
    }
}

/// 겹쳐 보이는 글과 그림의 쌍. 뒤에 그린 면이 가린 것은 보이는 만큼만 센다.
pub(super) fn clashes(marks: &[Mark]) -> Vec<(&Mark, &Mark)> {
    let seen = |i: usize, at: (f32, f32)| {
        let over = marks[i + 1..].iter().filter(|cover| covers(cover, at));
        marks[i].alpha * over.map(|cover| 1.0 - cover.alpha).product::<f32>()
    };
    // 둘이 만나는 곳. 가장자리만 닿은 것은 읽을 수 있다.
    let meets = |a: Rect, b: Rect| {
        let (x, y) = (a.x.max(b.x), a.y.max(b.y));
        let (w, h) = ((a.x + a.w).min(b.x + b.w) - x, (a.y + a.h).min(b.y + b.h) - y);
        (w > 0.0 && h > 0.0 && w * h > 0.2 * (a.w * a.h).min(b.w * b.h)).then(|| Rect::new(x, y, w, h).center())
    };
    // 쓸 수 없는 마이크에 긋는 사선은 일부러 겹친다.
    let words: Vec<_> = (0..marks.len())
        .filter(|&i| match marks[i].what {
            What::Icon(icon) => icon != Icon::Slash,
            What::Text(_) => true,
            _ => false,
        })
        .filter(|&i| marks[i].alpha > READABLE)
        .collect();
    let pairs = words.iter().enumerate().flat_map(|(n, &a)| words[n + 1..].iter().map(move |&b| (a, b)));
    pairs
        .filter(|&(a, b)| marks[a].what != marks[b].what)
        .filter(|&(a, b)| {
            meets(marks[a].shown, marks[b].shown).is_some_and(|at| seen(a, at) > READABLE && seen(b, at) > READABLE)
        })
        .map(|(a, b)| (&marks[a], &marks[b]))
        .collect()
}

pub(super) fn name(mark: &Mark, scene: &Scene) -> String {
    let theme = scene.theme();
    let colors = [
        (theme.canvas, "바탕"),
        (theme.key, "키의 면"),
        (theme.fill, "버튼의 면"),
        (theme.pill, "알약"),
        (theme.ink, "먹"),
        (theme.accent, "강조색"),
        (theme.press, "눌린 면"),
    ];
    match &mark.what {
        What::Text(text) => format!("글 {text:?}"),
        What::Icon(icon) => format!("그림 {icon:?}"),
        What::Picture => "찍은 화면".to_owned(),
        What::Fill | What::Shape => {
            let color = colors.iter().find(|(color, _)| color.0 & 0x00ff_ffff == mark.color).map_or("다른 면", |c| c.1);
            format!("{color} {:.0}x{:.0}", mark.rect.w / 20.0, mark.rect.h / 20.0)
        }
    }
}

pub(super) type Event = (&'static str, fn(&mut Scene, u64));

/// 앱이 화면에 알리는 것과 사용자가 누르는 것. 낱말을 치는 것은 뺐다. 치는 동안의 제안과 누른 키는 기다리지 않고 바뀌어야 한다.
pub(super) const EVENTS: [Event; 48] = [
    ("왼쪽을 고름", |scene, _| lean(scene, Some(Side::Left))),
    ("오른쪽을 고름", |scene, _| lean(scene, Some(Side::Right))),
    ("가운데를 고름", |scene, _| lean(scene, None)),
    ("알림", |scene, now| scene.notify(undoing::nothing_to_undo().to_owned(), now)),
    ("긴 알림", |scene, now| scene.notify(app::low_memory().to_owned(), now)),
    ("누르는 알림", |scene, now| scene.ask(keyboard::tap_to_open(keyboard::needs_model()), now)),
    ("알림 치움", |scene, _| scene.clear_notice()),
    ("복사", |scene, _| scene.set_copied(true)),
    ("찍은 화면", |scene, _| scene.set_image(1, true, true)),
    ("그림 복사", |scene, _| scene.set_image(2, true, false)),
    ("복사한 글 미리 보기", |scene, _| {
        scene.set_copied(true);
        scene.set_preview(Some(Preview::Line("관리사무소 앞으로 와 주세요".to_owned())));
    }),
    ("가린 미리 보기", |scene, _| {
        scene.set_copied(true);
        scene.set_preview(Some(Preview::Hidden));
    }),
    ("미리 보기 없음", |scene, _| scene.set_preview(None)),
    ("복사한 것 없음", |scene, _| scene.set_copied(false)),
    ("자동 완성 제안", |scene, _| scene.set_offers(true)),
    ("자동 완성 제안 없음", |scene, _| scene.set_offers(false)),
    ("사전의 단어로 바꾸기", |scene, _| scene.set_hint(Some(("헥사곤".to_owned(), "Hexagon".to_owned())))),
    ("바꿀 말 없음", |scene, _| scene.set_hint(None)),
    ("지울 수 있음", |scene, _| scene.set_undo(true)),
    ("지울 수 없음", |scene, _| scene.set_undo(false)),
    ("정리함", |scene, now| scene.set_tidied(true, now)),
    ("정리를 되돌림", |scene, now| scene.set_tidied(false, now)),
    ("정리를 확인하는 중", |scene, now| scene.set_landing(true, now)),
    ("정리를 확인함", |scene, now| scene.set_landing(false, now)),
    ("쉬며 정리함", |scene, _| scene.set_paused(true)),
    ("정리 중", |scene, now| scene.set_arranging(true, now)),
    ("정리 끝", |scene, now| scene.set_arranging(false, now)),
    ("바꾼 언어로 다시 받아쓰는 중", |scene, now| scene.show_rehearing(now)),
    ("다시 받아쓴 글", |scene, now| scene.set_fixed(Some(undoing::transcribed_again("영어")), now)),
    ("다시 받아쓴 글 치움", |scene, now| scene.set_fixed(None, now)),
    ("듣기", |scene, now| scene.set_face(Face::Listening { since: 0, unheard: None }, now)),
    ("들리지 않음", |scene, now| scene.set_face(Face::Listening { since: 0, unheard: Some(Unheard::Taken) }, now)),
    ("처리 시간", |scene, now| scene.set_face(Face::Transcribing, now)),
    ("준비", |scene, now| scene.set_face(Face::Ready, now)),
    ("다시 받아씀", |scene, now| {
        scene.set_rewriting(true, now);
        scene.set_face(Face::Transcribing, now);
    }),
    ("다시 받아쓰기 끝", |scene, now| scene.set_rewriting(false, now)),
    ("쓸 수 없음", |scene, now| scene.set_face(Face::Blocked { reason: keyboard::needs_model(), fix: true }, now)),
    ("지우기 거절", |scene, now| scene.refuse(Target::Undo, now)),
    ("붙여넣기 거절", |scene, now| scene.refuse(Target::Paste, now)),
    ("인식 언어", |scene, _| {
        let next = LANGUAGES.iter().find(|language| language.label() != scene.speech).unwrap();
        scene.set_speech(next.label());
    }),
    ("자판과 음성 판", |scene, now| click(scene, Target::Board, now)),
    ("언어 목록", |scene, now| click(scene, Target::Speech, now)),
    ("이모지", |scene, now| click(scene, Target::Emojis, now)),
    ("기호", |scene, now| {
        let key = scene.keys().board().keys().iter().position(|key| matches!(key.code, Code::Layer(_) | Code::Letters));
        key.into_iter().for_each(|key| click(scene, Target::Key(key), now));
    }),
    ("다른 입력란", |scene, _| scene.move_on()),
    ("맨 아래의 입력란", |scene, now| _ = place_editor(scene, 0.0, now)),
    ("고리의 위에 닿는 입력란", |scene, now| _ = place_editor(scene, 300.0, now)),
    ("맨 위의 입력란", |scene, now| _ = place_editor(scene, f32::MAX, now)),
];

/// 높이가 56 dp인 입력란의 아래 끝을 앱의 아래 끝에서 `up`(dp)만큼 올려 둔다. 화면의 밖으로는 나가지 않는다.
pub(super) fn place_editor(scene: &mut Scene, up: f32, now: u64) -> (f32, f32) {
    let Shape { dp, screen, top, insets, .. } = scene.shape;
    let (foot, tall) = (scene.height() - insets[2], 56.0 * dp);
    let highest = scene.height() - screen + top;
    let y = (foot - up * dp - tall).max(highest);
    scene.set_editor((y, y + tall), None, now);
    (y, y + tall)
}

/// 글의 길이가 달라지면 겹치는 것도 달라진다.
fn in_both_languages(play: fn()) {
    for locale in [Locale::Korean, Locale::English] {
        within(locale, play);
    }
}

/// 버튼을 모을 쪽을 바꾼다. 두드려 옮길 때와 같은 길로 움직인다.
fn lean(scene: &mut Scene, side: Option<Side>) {
    scene.move_to(side);
}

fn press_key(scene: &mut Scene, now: u64) {
    let at = scene.keys().board().keys().iter().position(|key| matches!(key.code, Code::Char('ㅋ')));
    scene.press(Target::Key(at.expect("the letters are shown")), now);
}

/// 버튼이 옮겨 가는 도중에 다른 일이 겹치거나, 치다가 말하기 시작할 때.
#[test]
fn leaning_meets_other_changes_without_jumping() {
    in_both_languages(lean_and_change);
}

fn lean_and_change() {
    type Act = fn(&mut Scene, u64);
    let board: Act = |scene, now| click(scene, Target::Board, now);
    let listen: Act = |scene, now| scene.set_face(Face::Listening { since: 0, unheard: None }, now);
    let ready: Act = |scene, now| scene.set_face(Face::Ready, now);
    let mut found = Vec::new();
    for (voice, floats, wide) in [(false, true, false), (true, true, false), (true, false, false), (false, true, true)]
    {
        for (from, to) in [
            (None, Some(Side::Left)),
            (None, Some(Side::Right)),
            (Some(Side::Left), Some(Side::Right)),
            (Some(Side::Right), Some(Side::Left)),
            (Some(Side::Left), None),
        ] {
            for (name, act) in [("그대로", (|_, _| ()) as Act), ("판을 바꿈", board), ("듣기", listen)] {
                for wait in [2, 5, 9, 14] {
                    let mut phone = Phone::new(voice, floats, wide);
                    lean(&mut phone.scene, from);
                    (0..60).for_each(|_| drop(phone.frame()));
                    lean(&mut phone.scene, to);
                    let mut seen = phone.watch(wait);
                    act(&mut phone.scene, phone.now);
                    seen.extend(phone.watch(60));
                    if name == "듣기" {
                        ready(&mut phone.scene, phone.now);
                        seen.extend(phone.watch(60));
                    }
                    found.extend(seen.into_iter().map(|(what, how)| {
                        format!("voice={voice} floats={floats} wide={wide} {from:?}>{to:?} {wait}프레임 뒤 {name}: {what} [{how}]")
                    }));
                }
            }
        }
    }
    for side in [None, Some(Side::Left), Some(Side::Right)] {
        for wide in [false, true] {
            let mut phone = Phone::new(false, true, wide);
            lean(&mut phone.scene, side);
            (0..60).for_each(|_| drop(phone.frame()));
            press_key(&mut phone.scene, phone.now);
            (0..60).for_each(|_| drop(phone.frame()));
            listen(&mut phone.scene, phone.now);
            let mut seen = phone.watch(60);
            ready(&mut phone.scene, phone.now);
            seen.extend(phone.watch(60));
            found.extend(
                seen.into_iter().map(|(what, how)| format!("치다가 듣기 {side:?} wide={wide}: {what} [{how}]")),
            );
        }
    }
    found.dedup();
    assert!(found.is_empty(), "LEAN {:?} {}가지\n{}", locale(), found.len(), found.join("\n"));
}

/// 고리를 높이 올려 둔 채 판을 바꾸거나 말한다. 먼 거리를 한 프레임에 건너뛰지 않는다.
#[test]
fn a_ring_put_high_does_not_jump_to_the_row() {
    let mut found = Vec::new();
    for (wide, voice) in [(false, true), (false, false), (true, true), (true, false)] {
        for rise in [0, 300, 600, 1000] {
            for side in [None, Some(Side::Left), Some(Side::Right)] {
                let mut phone = Phone::new(voice, true, wide);
                phone.scene.set_gestures(Gestures { rise, ..Gestures::default() }, phone.now);
                lean(&mut phone.scene, side);
                (0..90).for_each(|_| drop(phone.frame()));
                click(&mut phone.scene, Target::Board, phone.now);
                found.extend(
                    phone
                        .watch(120)
                        .into_iter()
                        .map(|(what, how)| format!("wide={wide} voice={voice} rise={rise} {side:?}: {what} [{how}]")),
                );
            }
        }
    }
    assert!(found.is_empty(), "{}가지\n{}", found.len(), found.join("\n"));
}

/// 알림이 나와 있는 동안 입력란이 고리의 바로 위로 오면, 알림은 고리의 뒤를 지나 아래로 미끄러져 간다.
#[test]
fn a_notice_slides_under_the_ring_when_the_field_comes() {
    let mut phone = Phone::new(true, true, false);
    phone.scene.set_gestures(Gestures { rise: 500, ..Gestures::default() }, phone.now);
    place_editor(&mut phone.scene, 0.0, phone.now);
    (0..90).for_each(|_| drop(phone.frame()));
    phone.scene.notify("확인".to_owned(), phone.now);
    (0..60).for_each(|_| drop(phone.frame()));
    let height = phone.scene.height();
    // 알림의 글이 있는 높이와, 그 글을 고리보다 먼저 그렸는지 여부.
    let notice = |marks: &[Mark]| {
        let text = marks.iter().position(|mark| mark.what == What::Text("확인".to_owned())).expect("it stays");
        let band = marks.iter().position(|mark| matches!(mark.what, What::Shape)).expect("the ring is there");
        (marks[text].rect.center().1 + height, text < band)
    };
    let ring = phone.scene.fan().area();
    let (mut last, _) = notice(&phone.last);
    assert!(last < ring.y);
    place_editor(&mut phone.scene, height - ring.y + 16.0, phone.now);
    let (mut frames, mut behind) = (0, 0);
    for _ in 0..90 {
        phone.frame();
        let (y, hides) = notice(&phone.last);
        // 고리도 입력란을 피해 조금 올라가므로 처음에는 함께 올라갈 수 있다.
        assert!(y >= last - 4.0 && y - last < JUMP, "{last} {y}");
        frames += usize::from(y - last > 0.5);
        behind += usize::from(hides);
        last = y;
    }
    let ring = phone.scene.fan().area();
    assert!(last > ring.y + ring.h && frames > 10 && behind > 10, "{last} {ring:?} {frames} {behind}");
}

/// 휴대폰에서 고리를 맨 위에 두어도 마이크 버튼이 늦게 앉지 않는다. 시간(ms)은 끝에서 2 dp 안에 들어와 머무를 때까지 잰 것이다. 거리와 상관없이
/// 움직이던 때에는 차례로 400, 448, 432, 448이었다. 덮개 화면은 높아서 시간을 늘리는 거리를 조금 넘는다.
#[test]
fn a_ring_put_high_lands_as_soon_on_a_phone() {
    for (width, screen, voice, most) in
        [(360.0, 780.0, true, 400), (360.0, 780.0, false, 464), (344.0, 882.0, true, 512), (344.0, 882.0, false, 576)]
    {
        for side in [None, Some(Side::Left), Some(Side::Right)] {
            let mut phone = Phone::new(voice, true, false);
            phone.scene.resize(Shape { width, screen, ..SHAPE });
            phone.scene.set_gestures(Gestures { rise: Gestures::TOP, ..Gestures::default() }, phone.now);
            lean(&mut phone.scene, side);
            (0..90).for_each(|_| drop(phone.frame()));
            click(&mut phone.scene, Target::Board, phone.now);
            let start = phone.now;
            let places: Vec<_> = (0..90)
                .map(|_| {
                    phone.frame();
                    (phone.now - start, phone.scene.bar(phone.now).center().1)
                })
                .collect();
            let end = places[places.len() - 1].1;
            let late = places.iter().rev().find(|(_, y)| (y - end).abs() > 2.0).map_or(0, |(at, _)| at + FRAME);
            assert!(late <= most, "{width}x{screen} voice={voice} {side:?}: {late} ms");
        }
    }
}

/// 움직임을 줄이면 첫 프레임 뒤에 아무것도 움직이지 않는다.
#[test]
fn a_still_phone_moves_nothing_at_all() {
    let mut found = Vec::new();
    for voice in [true, false] {
        for (event, act) in EVENTS {
            let mut phone = Phone::new(voice, true, false);
            phone.scene.set_still(true);
            drop(phone.frame());
            act(&mut phone.scene, phone.now);
            drop(phone.frame());
            if phone.scene.moves(phone.now) {
                found.push(format!("voice={voice} {event}"));
            }
        }
    }
    assert!(found.is_empty(), "STILL {}가지\n{}", found.len(), found.join("\n"));
}

/// 보이는 것만 누른다.
fn click(scene: &mut Scene, target: Target, now: u64) {
    if scene.nodes(now).iter().any(|node| node.target == target) {
        scene.press(target, now);
    }
}

struct Phone {
    scene: Scene,
    now: u64,
    last: Vec<Mark>,
    /// 이모지 판이 열려 있는지 여부와 고리가 기운 정도.
    was: (bool, f32),
    /// 버튼을 모은 쪽.
    side: &'static str,
    /// 자판의 글자와 기호가 바뀐 때.
    turned: u64,
    layer: Layer,
}

impl Phone {
    fn new(voice: bool, floats: bool, wide: bool) -> Self {
        let mut scene = Scene::new(Memory::default());
        scene.resize(if wide { WIDE } else { SHAPE });
        scene.set_split([wide; 2]);
        scene.set_emojis(true);
        scene.set_grounded(!floats);
        scene.open(Editor::from_editor(0x1, 0), "", START, Enter::Line, voice);
        let mut phone =
            Self { scene, now: 1_000, last: Vec::new(), was: (false, 0.0), side: "", turned: 0, layer: Layer::Voice };
        (0..60).for_each(|_| drop(phone.frame()));
        phone.layer = phone.scene.keys().board().layer;
        phone
    }

    fn frame(&mut self) -> Vec<Mark> {
        self.now += FRAME;
        while self.scene.wake().is_some_and(|at| at <= self.now) {
            self.scene.tick(self.now);
        }
        // 앱도 바뀔 때마다 묻는다.
        let _ = self.scene.take_renamed(self.now);
        let mut seen = Seen::new(self.scene.shape.width);
        self.scene.draw(&mut seen, self.now);
        // 판이 바뀌면 키보드의 높이가 달라진다. 화면의 아래에서 잰다.
        let height = self.scene.height();
        // 넓은 화면에서는 같은 시간에 멀리 간다. 전화기의 폭에 맞춰 잰다.
        let narrow = SHAPE.width / self.scene.shape.width;
        seen.marks.iter_mut().for_each(|mark| {
            mark.rect.y -= height;
            mark.shown.y -= height;
            (mark.shown.x, mark.shown.w) = (mark.shown.x * narrow, mark.shown.w * narrow);
            (mark.rect.x, mark.rect.w) = (mark.rect.x * narrow, mark.rect.w * narrow);
            mark.points.iter_mut().for_each(|(x, y)| (*x, *y) = (*x * narrow, *y - height));
        });
        std::mem::replace(&mut self.last, seen.marks)
    }

    /// `frames`만큼 지나는 동안 한 프레임에 바뀐 것.
    fn watch(&mut self, frames: usize) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for frame in 0..frames {
            let before = self.frame();
            let was = std::mem::replace(&mut self.was, (self.scene.emojis_open(), self.scene.leaning()));
            found.extend(clashes(&self.last).into_iter().map(|(a, b)| {
                let Rect { x, y, .. } = b.rect;
                let what = format!("겹침 {} + {}", name(a, &self.scene), name(b, &self.scene));
                (what, format!("{frame}번째 {x:.0},{y:.0} {:.2} {:.2}", a.alpha, b.alpha))
            }));
            // 이모지 판은 치는 동안의 판이다. 사용자가 판은 깜박임 없이 바로 바뀌기를 바랐다.
            // 이모지 판을 연 채로는 설정에서만 손이 바뀐다. 묶음도 바로 새 자리에 있다.
            let side = std::mem::replace(&mut self.side, self.scene.strip_name());
            if was.0 != self.was.0 || self.was.0 && side != self.side {
                continue;
            }
            let layer = std::mem::replace(&mut self.layer, self.scene.keys().board().layer);
            if layer != self.layer && layer != Layer::Voice && self.layer != Layer::Voice {
                self.turned = self.now;
            }
            // 글자와 기호도 같은 까닭으로 0.15초 안에 바뀐다. 위의 줄은 그대로 본다.
            let strip = 44.0 - self.scene.height();
            let turning = self.now < self.turned + 200;
            // 고리가 옆면을 따라 구르는 동안 버튼의 그림은 벽 속으로 들어갔다가 반대쪽에서 나온다.
            let (rolls, ring) = (was.1 != self.was.1, self.scene.fan().area());
            let narrow = SHAPE.width / self.scene.shape.width;
            // 옅어지는 그림은 고리가 지나간 자리에 남는다.
            let ring = Rect::new(ring.x * narrow, ring.y - self.scene.height(), ring.w * narrow, ring.h).inset(-S10);
            // 미끄러지는 버튼의 뒤를 덮은 면은 줄의 바탕과 색이 같아 보이지 않는다.
            let canvas = self.scene.theme().canvas.0 & 0x00ff_ffff;
            let walled = |mark: &&Mark| {
                let (x, y) = mark.rect.center();
                if matches!(mark.what, What::Fill) && mark.color == canvas && y < strip {
                    return true;
                }
                let inside = (ring.x..ring.x + ring.w).contains(&x) && (ring.y..ring.y + ring.h).contains(&y);
                turning && y > strip
                    || rolls
                        && inside
                        && matches!(mark.what, What::Icon(_) | What::Text(_))
                        && (self.scene.voice() || self.scene.voices())
            };
            let after = &self.last;
            let tell = |way: &str, mark: &Mark, other: &[Mark]| {
                let near = other
                    .iter()
                    .filter(|old| alike(mark, old))
                    .min_by(|a, b| apart(a.rect, mark.rect).total_cmp(&apart(b.rect, mark.rect)));
                let near =
                    near.map_or(String::new(), |old| format!("{:.2} {:.0}dp", old.alpha, apart(old.rect, mark.rect)));
                (format!("{way} {}", name(mark, &self.scene)), {
                    let Rect { x, y, .. } = mark.rect;
                    format!("{frame}번째 {x:.0},{y:.0} {:.2} <- {near}", mark.alpha)
                })
            };
            found.extend(alone(after, &before).filter(|mark| !walled(mark)).map(|mark| tell("나타남", mark, &before)));
            found.extend(alone(&before, after).filter(|mark| !walled(mark)).map(|mark| tell("사라짐", mark, after)));
        }
        found
    }
}

/// 값마다 늘 같은 수.
pub(super) fn dice(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// 앞의 일이 끝나기 전에 위의 줄을 쓰는 것이 바뀐다. 거절한 붙여넣기 버튼과 돌아오던 막대도 차례를 지켜, 겹치거나 한 프레임에 바뀌지 않는다.
#[test]
fn the_row_changes_hands_without_overlapping() {
    let event = |name: &str| EVENTS.iter().find(|(event, _)| *event == name).expect("an event").1;
    const REFUSED: &str = "붙여넣기 거절";
    // 거절한 버튼은 1초 동안 남고, 늦어지는 일을 알리는 글은 1초 뒤에 나온다.
    let paths: [&[&str]; 8] = [
        &["정리 중", "가린 미리 보기", REFUSED, "복사한 것 없음"],
        &["그림 복사", "바꾼 언어로 다시 받아쓰는 중", REFUSED, "복사한 것 없음"],
        &[REFUSED, "누르는 알림"],
        &["누르는 알림", REFUSED],
        &["복사", "기호", REFUSED, "복사한 것 없음", "듣기"],
        &["듣기", "준비", "처리 시간"],
        &["처리 시간", "준비", "처리 시간"],
        &["복사", "오른쪽을 고름", "자판과 음성 판"],
    ];
    let mut found = Vec::new();
    for (wide, side) in
        [false, true].into_iter().flat_map(|wide| [None, Some(Side::Left), Some(Side::Right)].map(|side| (wide, side)))
    {
        for path in paths {
            for wait in [3, 6, 12, 40, 70] {
                let mut phone = Phone::new(false, true, wide);
                lean(&mut phone.scene, side);
                (0..60).for_each(|_| drop(phone.frame()));
                let mut seen = Vec::new();
                for name in path {
                    event(name)(&mut phone.scene, phone.now);
                    seen.extend(phone.watch(wait));
                }
                seen.extend(phone.watch(100));
                found.extend(seen.into_iter().map(|(what, how)| {
                    format!("wide={wide} {side:?} {wait}프레임씩 {}: {what} [{how}]", path.join(" > "))
                }));
            }
        }
    }
    assert!(found.is_empty(), "{}가지\n{}", found.len(), found.join("\n"));
}

/// 붙여넣기를 거절한 뒤 글자를 치면 그 버튼은 제안에 자리를 내어 준다. 복사한 것이 남아 있어도 그렇다.
#[test]
fn a_refused_paste_button_makes_way_for_suggestions() {
    for (wide, side) in
        [false, true].into_iter().flat_map(|wide| [None, Some(Side::Left), Some(Side::Right)].map(|side| (wide, side)))
    {
        // 거절한 것과, 복사한 것이 그대로 있는지와, 글자를 치기까지의 프레임.
        let run = |refused: bool, stays: bool, gap: usize| {
            let mut phone = Phone::new(false, true, wide);
            lean(&mut phone.scene, side);
            phone.scene.set_copied(true);
            (0..90).for_each(|_| drop(phone.frame()));
            if refused {
                phone.scene.refuse(Target::Paste, phone.now);
            }
            phone.scene.set_copied(stays);
            let mut seen = phone.watch(gap);
            for c in ['ㄱ', 'ㅡ'] {
                let key = phone.scene.keys().board().find(Code::Char(c)).expect("the letters are shown").rect;
                let (x, y) = phone.scene.place(key).center();
                phone.scene.down(0, x, y, phone.now);
                seen.extend(phone.watch(3));
                phone.scene.up(0, x, y, phone.now);
                seen.extend(phone.watch(6));
            }
            seen.extend(phone.watch(100));
            let words = phone.scene.nodes(phone.now).into_iter().filter(|n| matches!(n.target, Target::Suggestion(_)));
            let words: Vec<_> = words.map(|node| node.rect).collect();
            let pasted = phone.last.iter().filter(|mark| mark.what == What::Icon(Icon::Paste)).count();
            let overlaps = seen.iter().filter(|(what, _)| what.contains("Paste")).count();
            (words, pasted, overlaps)
        };
        for (stays, gap) in [(true, 6), (false, 6), (true, 100), (false, 100)] {
            let ((usual, _, least), (words, pasted, overlaps)) = (run(false, stays, gap), run(true, stays, gap));
            let name = format!("wide={wide} {side:?} stays={stays} {gap}");
            assert!(!words.is_empty() && words == usual, "{name}: {words:?} {usual:?}");
            assert!(pasted == 0 && overlaps <= least, "{name}: {pasted} {overlaps} {least}");
        }
    }
}

/// 복사한 뒤 바로 글자를 치면 제안은 기다리지 않고 나오고, 붙여넣기 버튼은 제안의 글과 겹치지 않게 비킨다. 겹치지 않는 폭에서는 서서히 옅어진다.
#[test]
fn a_paste_button_gives_way_to_suggestions_at_once() {
    in_both_languages(type_after_copying);
}

fn type_after_copying() {
    let (mut found, mut slow) = (Vec::new(), 0);
    for width in [320.0, 360.0, 384.0, 412.0, 480.0, 600.0, 700.0, 840.0, 1000.0, 1280.0] {
        for (split, side) in [false, true]
            .into_iter()
            .flat_map(|split| [None, Some(Side::Left), Some(Side::Right)].map(|side| (split, side)))
        {
            for (preview, gap) in [(false, 30), (false, 90), (true, 30), (true, 90)] {
                let mut phone = Phone::new(false, true, split);
                phone.scene.resize(Shape { width, screen: if width < 600.0 { 780.0 } else { 1318.0 }, ..SHAPE });
                lean(&mut phone.scene, side);
                (0..60).for_each(|_| drop(phone.frame()));
                phone.scene.set_copied(true);
                phone.scene.set_preview(preview.then(|| Preview::Line("관리사무소 앞으로 와 주세요".to_owned())));
                (0..gap).for_each(|_| drop(phone.frame()));
                let key = phone.scene.keys().board().find(Code::Char('ㄱ')).expect("the letters are shown").rect;
                let (x, y) = phone.scene.place(key).center();
                phone.scene.down(0, x, y, phone.now);
                (0..3).for_each(|_| drop(phone.watch(1)));
                phone.scene.up(0, x, y, phone.now);
                let name = format!("{width} {split} {side:?} {preview} {gap}");
                let mut leaving = 0;
                for frame in 0..30 {
                    phone.frame();
                    let words = phone.scene.suggested.iter().map(|word| What::Text(word.to_string()));
                    let words: Vec<_> = words.collect();
                    let strong = |what: &What| {
                        let same = phone.last.iter().filter(|mark| mark.what == *what);
                        same.map(|mark| mark.alpha).fold(0.0, f32::max)
                    };
                    // 가운데에서는 마이크 버튼이 비켜 주는 동안 나타나고, 한쪽에 모았으면 첫 프레임부터 있다.
                    let there = words.first().is_some_and(|word| strong(word) > 0.95);
                    assert!(there || side.is_none() && frame < 29, "{name} {frame}");
                    leaving += usize::from(strong(&What::Icon(Icon::Paste)) > FAINT);
                    found.extend(clashes(&phone.last).into_iter().map(|(a, b)| {
                        format!("{name} {frame}: {} + {}", self::name(a, &phone.scene), self::name(b, &phone.scene))
                    }));
                }
                slow += usize::from(leaving > 3);
            }
        }
    }
    assert!(found.is_empty(), "{:?} {}가지\n{}", locale(), found.len(), found.join("\n"));
    assert!(slow > 50, "{slow}");
}

#[test]
fn nothing_appears_or_disappears_in_a_single_frame() {
    in_both_languages(change_at_random);
}

fn change_at_random() {
    let mut found: BTreeMap<String, (usize, Vec<&str>, String)> = BTreeMap::new();
    // 더 오래 찾아보려면 `ROUNDS`를 늘린다.
    let rounds: usize = std::env::var("ROUNDS").ok().and_then(|rounds| rounds.parse().ok()).unwrap_or(80);
    for round in 0..rounds {
        let (voice, floats) = (round % 2 == 0, round % 4 < 2);
        let wide = round % 8 > 5;
        let mut phone = Phone::new(voice, floats, wide);
        let first = match (voice, wide) {
            (true, false) => "음성 입력",
            (false, false) => "키보드",
            (true, true) => "태블릿의 음성 판",
            (false, true) => "나눈 자판",
        };
        let mut path = vec![first];
        for step in 0..12 {
            // 상태의 이름마다 수를 뽑아 가장 큰 것을 고른다. 상태를 더해도 그 상태가 뽑힌 자리만 달라지고 나머지 차례는 그대로다.
            let (event, act) = *EVENTS.iter().max_by_key(|(event, _)| dice((round, step, *event))).unwrap();
            path.push(event);
            act(&mut phone.scene, phone.now);
            // 앞의 움직임이 끝나기 전에도 바뀐다. 가끔은 알림이 저절로 사라질 때까지 둔다.
            // 판을 바꾸는 버튼은 손가락으로 0.2초 안에 두 번 누를 수 없다.
            let least = if ["자판과 음성 판", "이모지", "기호"].contains(&event) { 12 } else { 3 };
            let frames = [3, 12, 40, 90, 320][(dice((round, step, "프레임")) % 5) as usize].max(least);
            let board = if phone.scene.voice() { "음성 입력" } else { "키보드" };
            for (what, how) in phone.watch(frames) {
                let entry = found.entry(format!("{board} {what}")).or_insert_with(|| (0, path.clone(), how.clone()));
                entry.0 += 1;
                if path.len() < entry.1.len() {
                    (entry.1, entry.2) = (path.clone(), how);
                }
            }
        }
    }
    let list: Vec<_> = found
        .iter()
        .map(|(what, (times, path, how))| format!("{times:4} {what} [{how}] ({})", path.join(" > ")))
        .collect();
    assert!(found.is_empty(), "{:?}에서 한 프레임에 바뀐 것 {}가지\n{}", locale(), found.len(), list.join("\n"));
}

#[test]
fn a_still_phone_changes_at_once_and_nothing_is_drawn_after_it_settles() {
    for (still, voice, (event, act)) in [true, false]
        .into_iter()
        .flat_map(|still| [true, false].map(|voice| (still, voice)))
        .flat_map(|(still, voice)| EVENTS.into_iter().map(move |event| (still, voice, event)))
    {
        let mut phone = Phone::new(voice, true, false);
        phone.scene.set_still(still);
        act(&mut phone.scene, phone.now);
        // 거절한 버튼은 1초 뒤에 사라진다. 그것까지 끝난 뒤에 본다.
        let frames = if still { 1 } else { 120 };
        (0..frames).for_each(|_| drop(phone.frame()));
        let busy = phone.scene.fades.borrow().moves(phone.now);
        assert!(!busy, "{event} still={still} voice={voice}");
    }
}

#[test]
fn words_on_top_of_each_other_are_found_unless_they_are_covered() {
    let ink = |alpha: f32| Color(0xff00_0000).fade(alpha);
    let kind = Type { size: 14.0, medium: false };
    let drawn = |first: f32, second: f32, cover: Option<f32>| {
        let mut seen = Seen { screen: SHAPE.width, ..Seen::default() };
        seen.text("알림", (10.0, 10.0), Align::Start, kind, ink(first));
        if let Some(alpha) = cover {
            seen.round_rect(Rect::new(0.0, 0.0, 80.0, 20.0), 0.0, ink(alpha));
        }
        seen.text("붙여넣기", (12.0, 10.0), Align::Start, kind, ink(second));
        clashes(&seen.marks).len()
    };
    assert_eq!(drawn(1.0, 1.0, None), 1);
    // 서로 바뀌는 중이다.
    assert_eq!(drawn(0.6, 0.4, None), 0);
    // 사이에 있는 면이 앞의 글을 가린다.
    assert_eq!(drawn(1.0, 1.0, Some(1.0)), 0);
    assert_eq!(drawn(1.0, 1.0, Some(0.2)), 1);
}

/// 고리를 끌어다 놓은 사람은 버튼이 어디로 갔는지 안다. 놓자마자 눌러도 받는다.
#[test]
fn the_buttons_work_right_after_the_ring_is_dropped() {
    for across in [-15.0, 15.0] {
        let mut phone = Phone::new(true, true, false);
        (0..80).for_each(|_| drop(phone.frame()));
        let (x, y) = phone.scene.end_zones()[1].center();
        phone.scene.down(0, x, y, phone.now);
        for step in 1..=10_u8 {
            (0..3).for_each(|_| drop(phone.frame()));
            phone.scene.drag(0, x + across * f32::from(step), y, phone.now);
        }
        assert!(phone.scene.is_carried());
        phone.scene.up(0, x + across * 10.0, y, phone.now);
        // 차례가 뒤집히는 동안 벽 속에 들어간 버튼은 나온 뒤에 누른다.
        while phone.scene.fan().seen(SPEECH) <= 0.5 {
            phone.frame();
            assert!(phone.scene.moves(phone.now), "{across}");
        }
        let (x, y) = phone.scene.fan().spot(SPEECH).center();
        phone.scene.down(0, x, y, phone.now);
        phone.scene.up(0, x, y, phone.now + 30);
        assert!(phone.scene.picking(), "{across}");
    }
}

/// 버튼을 모은 쪽이 바뀌면 마이크 버튼은 새 자리까지 이어서 간다. 나머지는 미끄러지지 않고, 사라졌다가 새 자리에 나타난다. 도중에 다시 바뀌어도
/// 그 자리에서 이어 간다.
#[test]
fn the_microphone_slides_and_the_others_hop_to_the_other_side() {
    let centers = |phone: &Phone, icon: &str| -> Vec<f32> {
        let strip = 44.0 - phone.scene.height();
        let icons = phone.last.iter().filter(|mark| mark.rect.y < strip);
        icons.filter(|mark| format!("{:?}", mark.what).contains(icon)).map(|mark| mark.rect.center().0).collect()
    };
    for (from, to) in
        [(Some(Side::Left), Some(Side::Right)), (Some(Side::Right), Some(Side::Left)), (None, Some(Side::Right))]
    {
        for (typed, turns) in [(false, false), (true, false), (true, true)] {
            let mut phone = Phone::new(false, true, false);
            lean(&mut phone.scene, from);
            if typed {
                let key = phone.scene.keys().board().keys().iter().position(|key| key.code == Code::Char('ㅎ'));
                click(&mut phone.scene, Target::Key(key.unwrap()), phone.now);
            }
            (0..80).for_each(|_| drop(phone.frame()));
            let mut last = ["Voice", "Mic", "Smile"].map(|icon| centers(&phone, icon)[0]);
            lean(&mut phone.scene, to);
            for frame in 0..60 {
                if turns && frame == 6 {
                    lean(&mut phone.scene, from);
                }
                drop(phone.frame());
                for (icon, last) in ["Voice", "Mic", "Smile"].into_iter().zip(&mut last) {
                    let now = centers(&phone, icon);
                    let case = format!("{from:?} {to:?} {icon} {frame}: {last} {now:?}");
                    // 사라진 동안에는 그리지 않는다.
                    let Some(&at) = now.first().filter(|_| now.len() == 1) else {
                        assert!(now.is_empty() && icon != "Mic", "{case}");
                        *last = f32::NAN;
                        continue;
                    };
                    let most = if icon == "Mic" { 45.0 } else { 0.1 };
                    assert!(last.is_nan() || (at - *last).abs() < most, "{case}");
                    *last = at;
                }
            }
            let seats = [Target::Board, Target::Mic, Target::Emojis].map(|target| {
                let nodes = phone.scene.nodes(phone.now);
                nodes.into_iter().find(|node| node.target == target).unwrap().rect.center().0
            });
            assert!(last.iter().zip(seats).all(|(at, seat)| (at - seat).abs() < 0.1), "{last:?} {seats:?}");
        }
    }
}

/// 시스템에서 움직임을 껐으면 미끄러지지 않고 바로 새 자리에 있다.
#[test]
fn the_buttons_do_not_slide_when_motion_is_off() {
    let mut phone = Phone::new(false, true, false);
    phone.scene.set_still(true);
    lean(&mut phone.scene, Some(Side::Left));
    (0..3).for_each(|_| drop(phone.frame()));
    lean(&mut phone.scene, Some(Side::Right));
    drop(phone.frame());
    let mic = phone.last.iter().find(|mark| format!("{:?}", mark.what).contains("Icon(Mic")).unwrap().rect.center().0;
    let nodes = phone.scene.nodes(phone.now);
    let seat = nodes.into_iter().find(|node| node.target == Target::Mic).unwrap().rect.center().0;
    assert!((mic - seat).abs() < 0.1, "{mic} {seat}");
}

/// 창을 필요한 만큼만 두는 기기에서는 자판의 위를 비우지 않고, 고리를 띄운 동안에만 비운다. 어느 때나 창의 밖에 그려 잘리는 것이 없다.
#[test]
fn a_snug_window_is_only_as_tall_as_what_is_drawn() {
    for (width, screen) in [(800.0, 1280.0), (1280.0, 800.0), (673.0, 841.0)] {
        for side in [None, Some(Side::Left), Some(Side::Right)] {
            let case = format!("{width}x{screen} {side:?}");
            let mut phone = Phone::new(false, true, false);
            phone.scene.set_snug(true);
            phone.scene.move_to(side);
            phone.scene.resize(Shape { width, screen, insets: [0.0, 0.0, 48.0], ..SHAPE });
            phone.scene.lay();
            assert_eq!(phone.scene.headroom(), 0.0, "{case}");
            for act in 0..5 {
                match act {
                    1 | 3 => click(&mut phone.scene, Target::Board, phone.now),
                    2 => phone.scene.tell("마이크를 쓸 수 없습니다".to_owned(), phone.now),
                    _ => {}
                }
                for frame in 0..90 {
                    // 앱은 바뀐 것을 그리기 전에 다시 배치한다.
                    if phone.scene.is_misfit() {
                        phone.scene.lay();
                        // 시스템은 정한 높이를 내주며 한 번 더 잰다.
                        assert!(!phone.scene.is_misfit(), "{case} {act}");
                    }
                    drop(phone.frame());
                    let (top, height) = (-phone.scene.headroom(), phone.scene.height());
                    for mark in phone.last.iter().filter(|mark| mark.alpha > 0.05) {
                        let (y, bottom) = (mark.rect.y + height, mark.rect.y + mark.rect.h + height);
                        assert!(
                            y >= top - 0.5 && bottom <= height + 0.5,
                            "{case} {act} {frame}: {mark:?} {top} {height}"
                        );
                    }
                }
                assert_eq!(phone.scene.headroom() > 0.0, phone.scene.voice(), "{case} {act}");
                assert!(phone.scene.voice() || phone.scene.height() < screen * 0.6, "{case} {act}");
            }
        }
    }
}

/// 고리는 어느 크기의 화면에서나 상태 막대의 바로 아래까지 올라간다. 창을 어떻게 두는지와 상관없다.
#[test]
fn the_ring_reaches_the_top_of_any_screen() {
    for (width, screen) in
        [(360.0, 780.0), (411.0, 915.0), (673.0, 841.0), (800.0, 1280.0), (824.0, 1318.0), (1280.0, 800.0)]
    {
        let highest = |snug: bool| {
            let mut phone = Phone::new(true, true, false);
            phone.scene.set_snug(snug);
            phone.scene.resize(Shape { width, screen, insets: [0.0, 0.0, 24.0], ..SHAPE });
            phone.scene.lay();
            phone.scene.most_clearance()
        };
        let (usual, snug) = (highest(false), highest(true));
        assert_eq!(usual, snug, "{width}x{screen}");
        // 고리의 지름과 위아래에 남기는 자리를 뺀 나머지를 모두 쓴다.
        assert!(usual > screen - 24.0 - 40.0 - 260.0, "{width}x{screen}: {usual}");
    }
}
