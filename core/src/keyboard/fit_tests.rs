//! 음성 키보드에 적는 글이 화면 언어를 바꿔도 잘리거나 다른 글, 그림과 겹치지 않는지 본다.
//!
//! 움직임이 끝난 뒤의 모습만 본다. 글자의 폭은 Noto Sans KR(굵기 500)에서 잰 값이고, 휴대폰의 글꼴과는 조금 다르다. 새 알림을 만들면 [`notices`]에 넣는다.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Face,
    card::Card,
    fixing::Miss,
    paint::{Align, Canvas, Color, Icon, Rect, Step, Type},
    scene::{Enter, Scene, Shape, Target},
};
use crate::{
    catalog,
    keys::{Code, Cursor, Editor, Gestures, Grip, Shared, Side},
    rewrite::{Change, Refusal},
    say::{Locale, app, fixing, keyboard, terms, within},
    state::Unheard,
};

const PHONE: Shape = Shape { width: 360.0, insets: [0.0, 0.0, 24.0], dp: 1.0, font: 1.0, screen: 780.0 };
const TABLET: Shape = Shape { width: 824.0, screen: 1318.0, ..PHONE };
const START: Cursor = Cursor { start: 0, end: 0, composed: -1 };

/// 이보다 옅은 것은 보지 않는다.
const FAINT: u32 = 40;

/// 글자의 크기를 1로 할 때 띄어쓰기부터 `~`까지의 폭.
#[rustfmt::skip]
const ADVANCE: [f32; 95] = [
    0.225, 0.343, 0.518, 0.570, 0.570, 0.939, 0.706, 0.298, 0.356, 0.356, 0.484, 0.570, 0.298, 0.357, 0.298, 0.390,
    0.570, 0.570, 0.570, 0.570, 0.570, 0.570, 0.570, 0.570, 0.570, 0.570, 0.298, 0.298, 0.570, 0.570, 0.570, 0.492,
    0.972, 0.622, 0.667, 0.646, 0.699, 0.600, 0.566, 0.701, 0.741, 0.309, 0.549, 0.664, 0.558, 0.830, 0.734, 0.754,
    0.648, 0.754, 0.656, 0.608, 0.611, 0.733, 0.594, 0.894, 0.596, 0.553, 0.607, 0.356, 0.390, 0.356, 0.570, 0.562,
    0.615, 0.575, 0.629, 0.517, 0.630, 0.566, 0.346, 0.578, 0.621, 0.288, 0.289, 0.575, 0.298, 0.943, 0.624, 0.615,
    0.630, 0.630, 0.409, 0.480, 0.396, 0.620, 0.545, 0.829, 0.526, 0.544, 0.491, 0.356, 0.281, 0.356, 0.570,
];

/// 글자의 크기를 1로 할 때 `letter`의 폭.
fn advance(letter: char) -> f32 {
    match letter {
        ' '..='~' => ADVANCE[letter as usize - ' ' as usize],
        '가'..='힣' | 'ㄱ'..='ㅣ' => 0.92,
        _ => 1.0,
    }
}

struct Put {
    what: String,
    is_word: bool,
    rect: Rect,
    /// 잘리지 않는 왼쪽과 오른쪽 끝.
    room: (f32, f32),
}

/// 그린 글과 그림을 모두 적는다.
struct Page {
    room: (f32, f32),
    puts: Vec<Put>,
}

impl Page {
    fn put(&mut self, what: String, is_word: bool, rect: Rect, color: Color) {
        if color.0 >> 24 > FAINT {
            self.puts.push(Put { what, is_word, rect, room: self.room });
        }
    }
}

impl Canvas for Page {
    fn round_rect(&mut self, _: Rect, _: f32, _: Color) {}

    fn shape(&mut self, _: &[Step], _: f32, _: Color) {}

    fn icon(&mut self, icon: Icon, (x, y): (f32, f32), size: f32, color: Color) {
        let rect = Rect::new(x - size / 2.0, y - size / 2.0, size, size);
        self.put(format!("그림 {icon:?}"), false, rect, color);
    }

    fn picture(&mut self, _: Rect, _: f32, _: f32) {}

    fn text(&mut self, text: &str, (x, y): (f32, f32), align: Align, kind: Type, color: Color) {
        let wide = self.width(text, kind);
        let x = match align {
            Align::Start => x,
            Align::Center => x - wide / 2.0,
            Align::End => x - wide,
        };
        // 글자 하나짜리는 자판의 글자다.
        let is_word = text.trim().chars().count() > 1;
        self.put(text.to_owned(), is_word, Rect::new(x, y - kind.size * 0.4, wide, kind.size * 0.8), color);
    }

    fn width(&mut self, text: &str, kind: Type) -> f32 {
        text.chars().map(advance).sum::<f32>() * kind.size
    }

    fn clipped(&mut self, rect: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        let room = (self.room.0.max(rect.x), self.room.1.min(rect.x + rect.w));
        let before = std::mem::replace(&mut self.room, room);
        draw(self);
        self.room = before;
    }
}

/// 잘린 글과, 글이 다른 글이나 그림과 겹친 것.
fn faults(puts: &[Put]) -> Vec<String> {
    let over = |a: Rect, b: Rect| {
        let wide = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let high = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        wide > 2.0 && high > 2.0
    };
    let mut found = Vec::new();
    for (at, put) in puts.iter().enumerate().filter(|(_, put)| put.is_word) {
        if put.rect.x < put.room.0 - 1.0 || put.rect.x + put.rect.w > put.room.1 + 1.0 {
            found.push(format!("잘림 {:?}", put.what));
        }
        let others = puts.iter().enumerate().filter(|(other, one)| *other > at || *other < at && !one.is_word);
        let others = others.filter(|(_, one)| one.what != put.what && over(put.rect, one.rect));
        found.extend(others.map(|(_, one)| format!("겹침 {:?} + {:?}", put.what, one.what)));
    }
    found
}

type Act = Box<dyn Fn(&mut Scene)>;
type Plain = (&'static str, fn(&mut Scene));

/// 키보드에 나올 수 있는 알림. 지금 고른 화면 언어로 적는다.
fn notices() -> Vec<String> {
    let both = terms::korean_and_english();
    let plain = [
        keyboard::recovered(),
        keyboard::suggestion_forgotten(),
        keyboard::selection_kept(),
        keyboard::no_pictures_here(),
        keyboard::may_not_take_pictures(),
        keyboard::allow_photos(),
        keyboard::unchecked(),
        keyboard::answer_cut(),
        keyboard::rehear_failed(),
        keyboard::rehear_same(),
        keyboard::left_out(),
        app::still_transcribing(),
        app::opening_too_long(),
        app::microphone_taken(),
        app::microphone_closed(),
        app::no_microphone(),
        app::allow_all_photos(),
        app::npu_failed_once(),
        app::part_failed(),
    ];
    let why = [keyboard::needs_microphone(), keyboard::needs_model(), keyboard::model_unopened()];
    let misses = [
        Miss::Silent,
        Miss::Unread,
        Miss::Missing("목요일 오후".to_owned()),
        Miss::Repeated(12),
        Miss::Moved,
        Miss::Empty,
        Miss::Unreadable,
        Miss::Refused,
        Miss::Cut,
        Miss::Unanswered,
        Miss::Unsure,
        Miss::Turned,
        Miss::NoWriter,
        Miss::TooLong,
        Miss::Unchanged,
        Miss::Late,
        Miss::Nothing,
    ];
    let refusals =
        [Refusal::Empty, Refusal::TooLong, Refusal::Language("會".to_owned()), Refusal::Tone, Refusal::Answered];
    let mut all: Vec<String> = plain.map(str::to_owned).into();
    all.extend(why.map(keyboard::tap_to_open));
    all.extend(misses.iter().map(Miss::text));
    all.extend(refusals.iter().map(Refusal::text));
    all.extend([keyboard::will_rehear(both), app::model_failed(app::low_memory()), fixing::not_found("Thursday")]);
    all
}

/// 고친 글의 카드에 적는 주의.
fn cautions() -> Vec<String> {
    let name = || "민수".to_owned();
    let list = [
        Refusal::HalfDay("열한 시".to_owned()),
        Refusal::Dropped("3만 원".to_owned()),
        Refusal::Sentences(12),
        Refusal::Vanished,
        Refusal::TooLong,
        Refusal::Chatter("수정한 글".to_owned()),
        Refusal::Left("내일".to_owned()),
        Refusal::Emoji,
        Refusal::Language("會".to_owned()),
        Refusal::Name(name()),
        Refusal::Negation,
        Refusal::Answered,
        Refusal::Asked,
        Refusal::Rewritten,
        Refusal::Condition,
        Refusal::Tone,
        Refusal::Promise("할게요".to_owned()),
        Refusal::Roles(name()),
    ];
    let mut all: Vec<String> = list.iter().map(|refusal| refusal.note("내일 봐.", "내일 봬요.")).collect();
    all.push(Refusal::Value("3만 원".to_owned()).note("회비는 3만 원이야.", "회비는 5만 원입니다."));
    all.push(Refusal::Value("3만 원".to_owned()).note("회비는 3만 원이야.", "The fee is 50,000 won."));
    all
}

/// 이름과, 입력란을 연 뒤에 할 일.
fn states() -> Vec<(String, Act)> {
    let mut all: Vec<(String, Act)> = Vec::new();
    for text in notices() {
        all.push(("알림".to_owned(), Box::new(move |scene| scene.notify(text.clone(), 0))));
    }
    for note in cautions() {
        let card = Card::new(&Change { text: "내일 봬요.".to_owned(), parts: Vec::new() }).with_note(Some(note));
        all.push(("고친 글".to_owned(), Box::new(move |scene| scene.show_card(Some(card.clone()), 0))));
    }
    let why = [
        keyboard::app_listens(),
        keyboard::app_transcribes(),
        keyboard::needs_microphone(),
        keyboard::needs_model(),
        keyboard::model_unopened(),
    ];
    for reason in why {
        let face = Face::Blocked { reason, fix: true };
        all.push(("쓸 수 없음".to_owned(), Box::new(move |scene| scene.set_face(face.clone(), 0))));
    }
    for unheard in [Unheard::Slow, Unheard::Taken, Unheard::Blocked] {
        let face = Face::Listening { since: 0, unheard: Some(unheard) };
        all.push((format!("들리지 않음 {unheard:?}"), Box::new(move |scene| scene.set_face(face.clone(), 0))));
    }
    let plain: [Plain; 7] = [
        ("되돌리기와 붙여넣기", |scene| {
            offer(scene);
            scene.set_tidied(true, 0);
        }),
        ("지우기와 붙여넣기", |scene| {
            offer(scene);
            scene.set_fixable(true, false);
        }),
        ("치는 중의 붙여넣기", |scene| {
            type_letters(scene);
            scene.set_copied(true);
        }),
        ("치는 중의 되돌리기", |scene| {
            type_letters(scene);
            scene.set_copied(true);
            scene.set_tidied(true, 0);
        }),
        ("정리하는 중", |scene| scene.set_arranging(true, 0)),
        ("다시 받아쓰는 중", |scene| scene.show_rehearing(0)),
        ("천지인", |scene| scene.set_cheonjiin(true, 0)),
    ];
    all.extend(plain.map(|(name, act)| (name.to_owned(), Box::new(act) as Act)));
    all
}

fn offer(scene: &mut Scene) {
    scene.set_undo(true);
    scene.set_copied(true);
}

fn type_letters(scene: &mut Scene) {
    for letter in ['ㅎ', 'ㅗ'] {
        let at = scene.keys().board().keys().iter().position(|key| key.code == Code::Char(letter));
        // 음성 판에는 글자가 없다.
        at.into_iter().for_each(|at| scene.press(Target::Key(at), 0));
    }
}

#[test]
fn every_word_fits_in_both_languages() {
    let shapes = [
        ("휴대폰", PHONE, false),
        ("휴대폰, 큰 글자", Shape { font: 1.3, ..PHONE }, false),
        ("태블릿", TABLET, false),
        ("나눈 자판", TABLET, true),
    ];
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for locale in [Locale::Korean, Locale::English] {
        within(locale, || {
            for (name, shape, split) in shapes {
                for (grip, emojis) in
                    [Grip::Off, Grip::Left, Grip::Right].into_iter().flat_map(|grip| [(grip, true), (grip, false)])
                {
                    for (voice, (state, act)) in [false, true].into_iter().flat_map(|voice| {
                        states()
                            .into_iter()
                            .filter(move |(name, _)| !voice || name != "천지인")
                            .map(move |one| (voice, one))
                    }) {
                        let mut scene = Scene::new(Shared::default());
                        scene.resize(shape);
                        scene.set_split([split; 2], Side::Right);
                        scene.set_emojis(emojis);
                        scene.set_speech(catalog::language_label(None));
                        scene.open(Editor::from_editor(1, 4), "", START, Enter::Send, voice);
                        scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
                        act(&mut scene);
                        // 버튼을 모으는 움직임은 처음 그릴 때 시작한다. 다 움직일 때까지 프레임마다 그린다.
                        let mut page = Page { room: (0.0, shape.width), puts: Vec::new() };
                        for now in (0..2000).step_by(16) {
                            page.puts.clear();
                            scene.tick(now);
                            scene.draw(&mut page, now);
                        }
                        let board = if voice { "음성 판" } else { "자판" };
                        for fault in faults(&page.puts) {
                            let at = found.entry(format!("{board} {state}: {fault}")).or_default();
                            at.insert(format!("{name} {grip:?} 이모지={emojis}"));
                        }
                    }
                }
            }
        });
    }
    let list: Vec<_> = found.iter().map(|(fault, at)| format!("{fault} {at:?}")).collect();
    assert!(found.is_empty(), "{}가지\n{}", found.len(), list.join("\n"));
}

#[test]
fn words_that_are_cut_or_covered_are_found() {
    let ink = Color(0xff00_0000);
    let kind = Type { size: 10.0, medium: false };
    let drawn = |draw: &dyn Fn(&mut Page)| {
        let mut page = Page { room: (0.0, 100.0), puts: Vec::new() };
        draw(&mut page);
        faults(&page.puts).len()
    };
    assert_eq!(drawn(&|page| page.text("Paste", (10.0, 10.0), Align::Start, kind, ink)), 0);
    assert_eq!(drawn(&|page| page.text("Paste", (90.0, 10.0), Align::Start, kind, ink)), 1);
    let cut = |page: &mut Page| {
        let rect = Rect::new(0.0, 0.0, 20.0, 20.0);
        page.clipped(rect, &mut |canvas| canvas.text("Paste", (10.0, 10.0), Align::Start, kind, ink));
    };
    assert_eq!(drawn(&cut), 1);
    let covered = |page: &mut Page| {
        page.icon(Icon::Undo, (15.0, 10.0), 20.0, ink);
        page.text("Paste", (10.0, 10.0), Align::Start, kind, ink);
        page.text("Undo", (12.0, 10.0), Align::Start, kind, ink);
    };
    assert_eq!(drawn(&covered), 3);
}

#[test]
fn the_short_word_is_not_longer() {
    for locale in [Locale::Korean, Locale::English, Locale::Japanese, Locale::Chinese] {
        let wide = |text: &str| text.chars().map(advance).sum::<f32>();
        let (short, whole) = within(locale, || (keyboard::arranging_short(), keyboard::arranging()));
        assert!(wide(short) <= wide(whole), "{locale:?}: {short} / {whole}");
    }
}

/// 자판의 위쪽 줄에 정리하는 동안 보이는 것. 자리가 모자라도 아무것도 보이지 않는 일은 없다.
#[test]
fn arranging_is_always_shown_above_the_letters() {
    let shapes = [("폭 320", Shape { width: 320.0, ..PHONE }), ("폭 360", PHONE), ("태블릿", TABLET)];
    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for locale in [Locale::Korean, Locale::English] {
        within(locale, || {
            let words = [keyboard::arranging(), keyboard::rehearing(), keyboard::arranging_short()];
            for (name, shape) in shapes {
                for font in [1.0, 1.3] {
                    for grip in [Grip::Off, Grip::Left, Grip::Right] {
                        for (emojis, again) in [(true, false), (true, true), (false, false), (false, true)] {
                            let mut scene = Scene::new(Shared::default());
                            scene.resize(Shape { font, ..shape });
                            scene.set_emojis(emojis);
                            scene.open(Editor::from_editor(1, 4), "", START, Enter::Send, false);
                            scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
                            if again {
                                scene.show_rehearing(0)
                            } else {
                                scene.set_arranging(true, 0)
                            }
                            let mut page = Page { room: (0.0, shape.width), puts: Vec::new() };
                            for now in (0..2000).step_by(16) {
                                page.puts.clear();
                                scene.tick(now);
                                scene.draw(&mut page, now);
                            }
                            let shown: Vec<_> = page
                                .puts
                                .iter()
                                .filter(|put| words.contains(&put.what.as_str()) || put.what == "그림 Tidy")
                                .map(|put| put.what.clone())
                                .collect();
                            let at = format!("{locale:?} {name} {font} {grip:?} 이모지={emojis}");
                            assert_eq!(shown.len(), 1, "{at}: {shown:?}");
                            assert!(faults(&page.puts).is_empty(), "{at}: {:?}", faults(&page.puts));
                            seen.entry(shown[0].clone()).or_default().insert(at);
                        }
                    }
                }
            }
        });
    }
    // 세 가지가 모두 나와야 자리가 모자라는 때까지 본 것이다.
    for wanted in ["정리하는 중", "정리 중", "그림 Tidy"] {
        assert!(seen.contains_key(wanted), "{wanted}: {:?}", seen.keys());
    }
}
