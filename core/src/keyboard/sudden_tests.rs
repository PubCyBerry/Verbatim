//! 음성 키보드에서 한 프레임에 나타나거나, 사라지거나, 자리를 뛰어 옮기는 것이 없는지 본다.
//!
//! 상태를 무작위로 바꾸며 프레임마다 그린 것을 앞 프레임과 견준다. 새로 그리는 것을 만들면 저절로 검사된다. 그것을 나타나게 하는 상태가
//! 새것이면 [`EVENTS`]에 넣는다.

use std::collections::BTreeMap;

use super::{
    Face,
    card::Card,
    paint::{Align, Canvas, Color, Icon, Rect, Step, Type},
    scene::{Caption, Enter, Scene, Shape, Target},
};
use crate::{
    catalog::LANGUAGES,
    clip::Preview,
    keys::{Code, Cursor, Editor, Gestures, Grip, Layer, Memory, Side},
    rewrite::Part,
    state::Unheard,
    tokens::S10,
};

const SHAPE: Shape = Shape { width: 360.0, insets: [0.0; 3], dp: 1.0, font: 1.0, screen: 780.0 };
/// 나눈 자판을 쓰는 태블릿.
const WIDE: Shape = Shape { width: 824.0, screen: 1318.0, ..SHAPE };
const START: Cursor = Cursor { start: 0, end: 0, composed: -1 };
const FRAME: u64 = 16;

/// 한 프레임에 이만큼(0~1) 넘게 진해지거나 옅어지면 갑자기 바뀐 것이다. 가장 빠른 용수철(`TOUCH`)과 옅어짐이 겹쳐도 이를 넘지 않는다.
const SUDDEN: f32 = 0.45;

/// 이보다 옅은 것은 보지 않는다.
const FAINT: f32 = 0.06;

/// 한 프레임에 이보다 멀리(dp) 옮겨 가면 뛴 것이다.
const JUMP: f32 = 48.0;

#[derive(Clone, Debug, PartialEq)]
enum What {
    Text(String),
    Icon(Icon),
    Fill,
    Shape,
    Picture,
}

#[derive(Clone, Debug)]
struct Mark {
    what: What,
    rect: Rect,
    color: u32,
    alpha: f32,
    /// 도형의 둘레에 있는 점.
    points: Vec<(f32, f32)>,
    /// 화면의 옆으로 나가지 않은 정도(0~1).
    inside: f32,
}

/// 그린 것을 모두 적는다.
#[derive(Default)]
struct Seen {
    marks: Vec<Mark>,
    clip: Option<Rect>,
    /// 화면의 폭.
    screen: f32,
}

impl Seen {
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
        let shown = (rect.x + rect.w).min(self.screen) - rect.x.max(0.0);
        let inside = if shown < rect.w - 0.5 { (shown / 32.0).clamp(0.0, 1.0) } else { 1.0 };
        // 아주 작게 그린 그림은 진해도 거의 보이지 않는다. 작은 것에서 자라는 것은 나타나는 움직임이다.
        let alpha = if matches!(what, What::Icon(_)) { alpha * (rect.w / 18.0).min(1.0) } else { alpha };
        // 그림자는 여러 겹이 모두 옅다.
        if alpha > FAINT && rect.w > 0.5 && rect.h > 0.5 {
            self.marks.push(Mark { what, rect, color: color.0 & 0x00ff_ffff, alpha, points: Vec::new(), inside });
        }
    }
}

impl Canvas for Seen {
    fn round_rect(&mut self, rect: Rect, _: f32, color: Color) {
        self.add(What::Fill, rect, color);
    }

    fn icon(&mut self, icon: Icon, (x, y): (f32, f32), size: f32, color: Color) {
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
        self.marks[count..].iter_mut().for_each(|mark| mark.points = std::mem::take(&mut points));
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
        text.chars().map(|c| if c.is_ascii() { 0.55 } else { 0.95 }).sum::<f32>() * kind.size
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
                && sizes < JUMP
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

fn name(mark: &Mark, scene: &Scene) -> String {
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

type Event = (&'static str, fn(&mut Scene, u64));

fn card(note: Option<&str>) -> Card {
    let text = "내일 네 시에 만나요".to_owned();
    Card { parts: vec![Part { was: "세".to_owned(), now: 7..10 }], note: note.map(str::to_owned), text }
}

/// 앱이 화면에 알리는 것과 사용자가 누르는 것. 낱말을 치는 것은 뺐다. 치는 동안의 제안과 누른 키는 기다리지 않고 바뀌어야 한다.
const EVENTS: [Event; 51] = [
    ("왼쪽을 고름", |scene, now| lean(scene, Grip::Left, now)),
    ("오른쪽을 고름", |scene, now| lean(scene, Grip::Right, now)),
    ("가운데를 고름", |scene, now| lean(scene, Grip::Off, now)),
    ("알림", |scene, now| scene.notify("고칠 글이 없습니다".to_owned(), now)),
    ("긴 알림", |scene, now| {
        scene.notify("언어 모델을 여는 데 필요한 메모리가 모자라 고치지 못했습니다".to_owned(), now)
    }),
    ("누르는 알림", |scene, now| scene.ask("앱을 열어 모델을 받아 주세요".to_owned(), now)),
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
    ("지울 수 있음", |scene, _| scene.set_undo(true)),
    ("지울 수 없음", |scene, _| scene.set_undo(false)),
    ("정리함", |scene, now| scene.set_tidied(true, now)),
    ("정리를 되돌림", |scene, now| scene.set_tidied(false, now)),
    ("정리를 확인하는 중", |scene, now| scene.set_landing(true, now)),
    ("정리를 확인함", |scene, now| scene.set_landing(false, now)),
    ("쉬며 정리함", |scene, _| scene.set_paused(true)),
    ("정리하는 중", |scene, now| scene.set_arranging(true, now)),
    ("정리 끝", |scene, now| scene.set_arranging(false, now)),
    ("바꾼 언어로 다시 받아쓰는 중", |scene, now| scene.show_rehearing(now)),
    ("글을 고름", |scene, _| scene.set_fixable(true, true)),
    ("고칠 수 있음", |scene, _| scene.set_fixable(true, false)),
    ("고칠 수 없음", |scene, _| scene.set_fixable(false, false)),
    ("고칠 글", |scene, now| scene.set_fixing(Some(Caption::Target("내일 세 시에 만나요".to_owned())), now)),
    ("들은 지시", |scene, now| scene.set_fixing(Some(Caption::Said("네 시로 바꿔 줘".to_owned())), now)),
    ("생각하기", |scene, now| scene.think("네 시로 바꿔 줘".to_owned(), now)),
    ("고치기 끝", |scene, now| scene.set_fixing(None, now)),
    ("카드", |scene, now| scene.show_card(Some(card(None)), now)),
    ("까닭이 있는 카드", |scene, now| scene.show_card(Some(card(Some("시각이 바뀌었습니다"))), now)),
    ("카드 치움", |scene, now| scene.show_card(None, now)),
    ("고친 글", |scene, now| scene.set_fixed(Some("시각을 고쳤습니다".to_owned()), now)),
    ("고친 글 치움", |scene, now| scene.set_fixed(None, now)),
    ("듣기", |scene, now| scene.set_face(Face::Listening { since: 0, unheard: None }, now)),
    ("들리지 않음", |scene, now| scene.set_face(Face::Listening { since: 0, unheard: Some(Unheard::Taken) }, now)),
    ("전사", |scene, now| scene.set_face(Face::Transcribing, now)),
    ("준비", |scene, now| scene.set_face(Face::Ready, now)),
    ("다시 받아씀", |scene, now| {
        scene.set_rewriting(true, now);
        scene.set_face(Face::Transcribing, now);
    }),
    ("다시 받아쓰기 끝", |scene, now| scene.set_rewriting(false, now)),
    ("쓸 수 없음", |scene, now| scene.set_face(Face::Blocked { reason: "받은 모델이 없습니다", fix: true }, now)),
    ("고치기 거절", |scene, now| scene.refuse(Target::Fix, now)),
    ("붙여넣기 거절", |scene, now| scene.refuse(Target::Paste, now)),
    ("말하는 언어", |scene, _| {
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
];

/// 버튼을 모을 쪽을 바꾼다. 손을 알아내 옮길 때와 같은 길로 움직인다.
fn lean(scene: &mut Scene, grip: Grip, now: u64) {
    scene.set_gestures(Gestures { grip, ..Gestures::default() }, now);
}

fn press_key(scene: &mut Scene, now: u64) {
    let at = scene.keys().board().keys().iter().position(|key| matches!(key.code, Code::Char('ㅋ')));
    scene.press(Target::Key(at.expect("the letters are shown")), now);
}

/// 버튼이 옮겨 가는 도중에 다른 일이 겹치거나, 치다가 말하기 시작할 때.
#[test]
fn leaning_meets_other_changes_without_jumping() {
    type Act = fn(&mut Scene, u64);
    let board: Act = |scene, now| click(scene, Target::Board, now);
    let listen: Act = |scene, now| scene.set_face(Face::Listening { since: 0, unheard: None }, now);
    let ready: Act = |scene, now| scene.set_face(Face::Ready, now);
    let mut found = Vec::new();
    for (voice, floats) in [(false, true), (true, true), (true, false)] {
        for (from, to) in
            [(Grip::Off, Grip::Left), (Grip::Off, Grip::Right), (Grip::Left, Grip::Right), (Grip::Right, Grip::Left)]
        {
            for (name, act) in [("그대로", (|_, _| ()) as Act), ("판을 바꿈", board), ("듣기", listen)] {
                for wait in [2, 5, 9, 14] {
                    let mut phone = Phone::new(voice, floats, false);
                    lean(&mut phone.scene, from, phone.now);
                    (0..60).for_each(|_| drop(phone.frame()));
                    lean(&mut phone.scene, to, phone.now);
                    let mut seen = phone.watch(wait);
                    act(&mut phone.scene, phone.now);
                    seen.extend(phone.watch(60));
                    if name == "듣기" {
                        ready(&mut phone.scene, phone.now);
                        seen.extend(phone.watch(60));
                    }
                    found.extend(seen.into_iter().map(|(what, how)| {
                        format!("voice={voice} floats={floats} {from:?}>{to:?} {wait}프레임 뒤 {name}: {what} [{how}]")
                    }));
                }
            }
        }
    }
    for grip in [Grip::Off, Grip::Left, Grip::Right] {
        for wide in [false, true] {
            let mut phone = Phone::new(false, true, wide);
            lean(&mut phone.scene, grip, phone.now);
            (0..60).for_each(|_| drop(phone.frame()));
            press_key(&mut phone.scene, phone.now);
            (0..60).for_each(|_| drop(phone.frame()));
            listen(&mut phone.scene, phone.now);
            let mut seen = phone.watch(60);
            ready(&mut phone.scene, phone.now);
            seen.extend(phone.watch(60));
            found.extend(
                seen.into_iter().map(|(what, how)| format!("치다가 듣기 {grip:?} wide={wide}: {what} [{how}]")),
            );
        }
    }
    found.dedup();
    assert!(found.is_empty(), "LEAN {}가지\n{}", found.len(), found.join("\n"));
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
    /// 자판의 글자와 기호가 바뀐 때.
    turned: u64,
    layer: Layer,
}

impl Phone {
    fn new(voice: bool, floats: bool, wide: bool) -> Self {
        let mut scene = Scene::new(Memory::default());
        scene.resize(if wide { WIDE } else { SHAPE });
        scene.set_split([wide; 2], Side::Left);
        scene.set_emojis(true);
        scene.set_grounded(!floats);
        scene.open(Editor::from_editor(0x1, 0), "", START, Enter::Line, voice);
        let mut phone = Self { scene, now: 1_000, last: Vec::new(), was: (false, 0.0), turned: 0, layer: Layer::Voice };
        (0..60).for_each(|_| drop(phone.frame()));
        phone.layer = phone.scene.keys().board().layer;
        phone
    }

    fn frame(&mut self) -> Vec<Mark> {
        self.now += FRAME;
        while self.scene.wake().is_some_and(|at| at <= self.now) {
            self.scene.tick(self.now);
        }
        let mut seen = Seen { screen: self.scene.shape.width, ..Seen::default() };
        self.scene.draw(&mut seen, self.now);
        // 판이 바뀌면 키보드의 높이가 달라진다. 화면의 아래에서 잰다.
        let height = self.scene.height();
        // 넓은 화면에서는 같은 시간에 멀리 간다. 전화기의 폭에 맞춰 잰다.
        let narrow = SHAPE.width / self.scene.shape.width;
        seen.marks.iter_mut().for_each(|mark| {
            mark.rect.y -= height;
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
            // 이모지 판은 치는 동안의 판이다. 사용자가 판은 깜박임 없이 바로 바뀌기를 바랐다.
            if was.0 != self.was.0 {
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
            let walled = |mark: &&Mark| {
                let (x, y) = mark.rect.center();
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

#[test]
fn nothing_appears_or_disappears_in_a_single_frame() {
    let mut found: BTreeMap<String, (usize, Vec<&str>, String)> = BTreeMap::new();
    let mut seed = 701_u64;
    let mut dice = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    // 더 오래 찾아보려면 `ROUNDS`를 늘린다.
    let rounds = std::env::var("ROUNDS").ok().and_then(|rounds| rounds.parse().ok()).unwrap_or(80);
    for round in 0..rounds {
        let (voice, floats) = (round % 2 == 0, round % 4 < 2);
        let wide = round % 8 > 5;
        let mut phone = Phone::new(voice, floats, wide);
        let first = match (voice, wide) {
            (true, false) => "음성 판",
            (false, false) => "자판",
            (true, true) => "태블릿의 음성 판",
            (false, true) => "나눈 자판",
        };
        let mut path = vec![first];
        for _ in 0..12 {
            let (event, act) = EVENTS[dice(EVENTS.len())];
            path.push(event);
            act(&mut phone.scene, phone.now);
            // 앞의 움직임이 끝나기 전에도 바뀐다. 가끔은 알림이 저절로 사라질 때까지 둔다.
            // 판을 바꾸는 버튼은 손가락으로 0.2초 안에 두 번 누를 수 없다.
            let least = if event == "자판과 음성 판" { 12 } else { 3 };
            let frames = [3, 12, 40, 90, 320][dice(5)].max(least);
            let board = if phone.scene.voice() { "음성 판" } else { "자판" };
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
    assert!(found.is_empty(), "한 프레임에 바뀐 것 {}가지\n{}", found.len(), list.join("\n"));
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
