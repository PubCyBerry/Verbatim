//! 음성 키보드의 화면을 SVG로 그려 HTML 파일 하나에 모은다. 기기 없이 배치와 색을 볼 때 쓴다.
//!
//! `cargo run -p verbatim-core --example keyboard -- keyboard.html`

use std::{env, fmt::Write, fs};

use verbatim_core::{
    habits::Permit,
    ipc::Level,
    keyboard::{
        Face,
        card::Card,
        paint::{Align, Canvas, Color, Icon, Rect, Step, Type},
        scene::{Caption, Enter, Scene, Shape, Target},
    },
    keys::{Code, Cursor, Editor, Gestures, Grip, Layer, Shared, Switch},
    record::Source,
    rewrite::Part,
    state::Unheard,
};

struct Svg {
    text: String,
    /// 파일 하나에 모은 그림들이 서로 다른 이름을 쓰게 하는 번호.
    clips: usize,
}

fn fill(color: Color) -> String {
    format!("#{:06x}{:02x}", color.0 & 0xff_ffff, color.0 >> 24)
}

impl Canvas for Svg {
    fn round_rect(&mut self, Rect { x, y, w, h }: Rect, radius: f32, color: Color) {
        let (w, h) = (w.max(0.0), h.max(0.0));
        let radius = radius.min(w / 2.0).min(h / 2.0);
        let fill = fill(color);
        let _ = write!(self.text, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}" fill="{fill}"/>"#);
    }

    fn icon(&mut self, icon: Icon, (x, y): (f32, f32), size: f32, color: Color) {
        let mut path = String::new();
        for step in icon.steps() {
            let _ = match step {
                Step::Move(x, y) => write!(path, "M{x} {y}"),
                Step::Line(x, y) => write!(path, "L{x} {y}"),
                Step::Curve([a, b, c, d, e, f]) => write!(path, "C{a} {b} {c} {d} {e} {f}"),
                Step::Close => write!(path, "Z"),
            };
        }
        let (scale, half, width, stroke) = (size / Icon::BOX, Icon::BOX / 2.0, Icon::STROKE, fill(color));
        let _ = write!(
            self.text,
            r#"<path transform="translate({x} {y}) scale({scale}) translate(-{half} -{half})" d="{path}" fill="none" stroke="{stroke}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"/>"#,
        );
    }

    fn shape(&mut self, steps: &[Step], round: f32, color: Color) {
        let mut path = String::new();
        for step in steps {
            let _ = match step {
                Step::Move(x, y) => write!(path, "M{x} {y}"),
                Step::Line(x, y) => write!(path, "L{x} {y}"),
                Step::Curve([a, b, c, d, e, f]) => write!(path, "C{a} {b} {c} {d} {e} {f}"),
                Step::Close => write!(path, "Z"),
            };
        }
        let (fill, wide) = (format!("#{:06x}", color.0 & 0xff_ffff), 2.0 * round);
        let fade = (color.0 >> 24) as f32 / 255.0;
        let _ = write!(
            self.text,
            r#"<path d="{path}Z" fill="{fill}" stroke="{fill}" stroke-width="{wide}" stroke-linejoin="round" opacity="{fade}"/>"#,
        );
    }

    /// 예제에는 그림이 없으므로 자리만 보인다.
    fn picture(&mut self, rect: Rect, radius: f32, alpha: f32) {
        self.round_rect(rect, radius, Color(0xff8a_b4f8).fade(alpha));
    }

    fn text(&mut self, text: &str, (x, y): (f32, f32), align: Align, kind: Type, color: Color) {
        let anchor = match align {
            Align::Start => "start",
            Align::Center => "middle",
            Align::End => "end",
        };
        let (y, size, weight) = (y + kind.size * 0.36, kind.size, if kind.medium { 500 } else { 400 });
        let text = text.replace('&', "&amp;").replace('<', "&lt;");
        let fill = fill(color);
        let _ = write!(
            self.text,
            r#"<text x="{x}" y="{y}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}" fill="{fill}">{text}</text>"#,
        );
    }

    /// 글꼴 없이 어림한 폭.
    fn width(&mut self, text: &str, kind: Type) -> f32 {
        text.chars().map(|c| if c.is_ascii() { 0.55 } else { 0.92 }).sum::<f32>() * kind.size
    }

    fn clipped(&mut self, Rect { x, y, w, h }: Rect, draw: &mut dyn FnMut(&mut dyn Canvas)) {
        self.clips += 1;
        let id = self.clips;
        let _ = write!(
            self.text,
            r#"<clipPath id="c{id}"><rect x="{x}" y="{y}" width="{w}" height="{h}"/></clipPath><g clip-path="url(#c{id})">"#
        );
        draw(self);
        self.text += "</g>";
    }
}

const NONE: Cursor = Cursor { start: 0, end: 0, composed: -1 };

struct Show {
    html: String,
    shape: Shape,
    dark: bool,
}

impl Show {
    /// `run`이 만든 화면을 `at`(ms)마다 그린다.
    fn add(&mut self, name: &str, input_type: i32, voice: bool, at: &[u64], run: impl FnOnce(&mut Scene)) {
        let memory = Shared::default();
        let permit = Permit::said_in_app();
        (1..=2).for_each(|id| memory.hear(&permit, Source::App, id, "안녕하세요 안녕히 회의 회의록 회의실"));
        let mut scene = Scene::new(memory);
        scene.resize(self.shape);
        scene.set_theme(self.dark);
        scene.set_face(Face::Ready, 0);
        scene.open(Editor::from_editor(input_type, 4), "", NONE, Enter::Send, voice);
        run(&mut scene);
        for &now in at {
            let mut svg = Svg { text: String::new(), clips: self.html.len() };
            scene.draw(&mut svg, now);
            let (w, head) = (self.shape.width, scene.headroom());
            // 고리를 띄우면 뒤에 있는 앱이 보인다.
            let behind = if scene.footprint(now).is_some() { "#dfe3ea" } else { "none" };
            let h = scene.height() + head;
            let _ = write!(
                self.html,
                r#"<figure><figcaption>{name} {now} ms</figcaption><svg width="{w}" height="{h}" viewBox="0 -{head} {w} {h}"><rect y="-{head}" width="{w}" height="{h}" fill="{behind}"/>{}</svg></figure>"#,
                svg.text
            );
        }
    }

    fn add_all(&mut self) {
        let late = &[9000][..];
        self.add("음성", 0x1, true, late, |_| {});
        self.add("듣는 중", 0x1, true, &[1040, 1120, 1240, 5000], |scene| listen(scene, 1000));
        let unheard = |why| {
            move |scene: &mut Scene| {
                scene.set_face(Face::Listening { since: 1000, unheard: Some(why) }, 0);
            }
        };
        self.add("들리지 않음", 0x1, true, late, unheard(Unheard::Taken));
        self.add("자판에서 들리지 않음", 0x1, false, late, unheard(Unheard::Blocked));
        self.add("전사 중", 0x1, true, late, |scene| scene.set_face(Face::Transcribing, 0));
        let blocked = |reason, fix| move |scene: &mut Scene| scene.set_face(Face::Blocked { reason, fix }, 0);
        self.add("막힘", 0x1, true, late, blocked("받아쓰기 모델이 필요합니다", true));
        self.add("언어", 0x1, true, late, |scene| scene.press(Target::Speech, 0));
        self.add("붙여넣기", 0x1, true, late, |scene| scene.set_copied(true));
        self.add("자판에서 붙여넣기", 0x1, false, late, |scene| {
            scene.set_copied(true);
            scene.set_fixable(true, true);
        });
        self.add("지우기", 0x1, true, late, |scene| scene.set_undo(true));
        self.add("지우기와 붙여넣기", 0x1, true, late, |scene| {
            scene.set_undo(true);
            scene.set_copied(true);
            scene.set_fixable(true, false);
        });
        let arrange = |scene: &mut Scene| {
            scene.set_undo(true);
            scene.set_copied(true);
            scene.set_fixable(true, false);
            scene.set_arranging(true, 0);
            scene.tick(1000);
        };
        self.add("정리하는 중", 0x1, true, &[1000, 1060, 1120, 1180, 9000], arrange);
        self.add("정리가 끝남", 0x1, true, &[2040, 2080, 2160], |scene| {
            arrange(scene);
            scene.set_arranging(false, 2000);
        });
        self.add("자판에서 정리하는 중", 0x1, false, late, arrange);
        self.add("자판에서 정리하는 중, 붙여넣기 없음", 0x1, false, late, |scene| {
            arrange(scene);
            scene.set_copied(false);
        });
        self.add("자판에서 되돌리기", 0x1, false, late, |scene| {
            scene.set_copied(true);
            scene.set_tidied(true, 0);
        });
        self.add("자판에서 되돌리기, 붙여넣기 없음", 0x1, false, late, |scene| scene.set_tidied(true, 0));
        self.add("정리하는 중, 한국어와 영어", 0x1, true, late, |scene| {
            scene.set_speech("한국어와 영어");
            arrange(scene);
        });
        self.add("고친 뒤 붙여넣기", 0x1, true, late, |scene| {
            scene.set_copied(true);
            scene.set_fixable(true, false);
            scene.set_fixed(Some("금요일로 바꿈".to_owned()), 0);
        });
        self.add("고칠 글 있음", 0x1, true, late, |scene| {
            scene.set_undo(true);
            scene.set_fixable(true, true);
        });
        self.add("지시를 기다림", 0x1, true, late, |scene| {
            let text = "네, 확인했습니다. 회의는 다음 주 목요일 오후 세 시에 본관 2층 회의실에서 하겠습니다.";
            scene.set_fixing(Some(Caption::Target(text.to_owned())), 0);
            listen(scene, 1000);
        });
        self.add("지시를 들음", 0x1, true, late, |scene| {
            scene.set_fixing(Some(Caption::Said("목요일을 금요일로 바꿔".to_owned())), 0);
            listen(scene, 1000);
        });
        self.add("고친 뒤", 0x1, true, late, |scene| {
            scene.set_fixable(true, true);
            scene.set_fixed(Some("금요일로 바꿈".to_owned()), 0);
        });
        self.add("고치지 못함", 0x1, true, late, |scene| {
            scene.set_fixable(true, true);
            scene.notify("'목요일을 금요일로'처럼 말해 주세요".to_owned(), 8000);
        });
        self.add("생각하는 중", 0x1, true, &[3400], |scene| scene.think("조금 더 공손하게 바꿔 줘".to_owned(), 0));
        self.add("모델이 고친 뒤", 0x1, true, late, |scene| {
            scene.set_fixable(true, false);
            scene.set_fixed(Some("LFM3-1.7B 4.2초".to_owned()), 0);
            scene.show_card(
                Some(card("내일 회의에 조금 늦을 것 같습니다. 먼저 시작해 주세요.", &["것 같습니다", "시작해 주세요"])),
                0,
            );
        });
        self.add("긴 글", 0x1, true, late, |scene| {
            let text = "안녕하세요. 지난주에 보내 주신 자료는 잘 받았습니다. 검토하는 데 시간이 걸려서 답이 늦었습니다. \
                        내일 오후까지 의견을 정리해서 보내 드리겠습니다. 더 필요한 것이 있으면 말씀해 주세요. 고맙습니다.";
            scene.set_fixable(true, false);
            scene.set_fixed(Some("LFM3-1.7B 12초".to_owned()), 0);
            scene.show_card(Some(card(text, &["보내 드리겠습니다"])), 0);
        });
        self.add("까닭이 있는 답", 0x1, true, late, |scene| {
            let note = "이름이 빠졌거나 바뀌었을 수 있습니다: 민수";
            let card = card("민주 씨, 내일 회의에 조금 늦을 것 같습니다.", &["민주", "것 같습니다"]);
            scene.set_fixable(true, false);
            scene.set_fixed(Some("Gemma 4 E2B 4.2초".to_owned()), 0);
            scene.show_card(Some(card.with_note(Some(note.to_owned()))), 0);
        });
        self.add("까닭이 긴 답", 0x1, true, late, |scene| {
            let note = "금액이 바뀌었을 수 있습니다: 1인당 3만 5천 원 → 1인당 5만 3천 원";
            let card = card("회비는 1인당 5만 3천 원입니다.", &["5만 3천 원입니다"]);
            scene.set_fixable(true, false);
            scene.set_fixed(Some("Gemma 4 E2B 4.2초".to_owned()), 0);
            scene.show_card(Some(card.with_note(Some(note.to_owned()))), 0);
        });
        self.add("글이 아닌 답", 0x1, true, &[500], |scene| {
            scene.set_fixable(true, false);
            scene.notify("다른 언어의 글자가 섞여 그대로 두었습니다: 會".to_owned(), 0);
        });
        self.add("긴 알림", 0x1, true, &[500], |scene| {
            scene.notify("메모리가 모자랍니다. 최근 앱에서 쓰지 않는 앱을 닫고 다시 해 주세요".to_owned(), 0);
        });
        self.add("자판에서 선택", 0x1, false, late, |scene| scene.set_fixable(true, true));
        self.add("한글", 0x1, false, late, |scene| {
            for c in "ㅎㅗㅣ".chars() {
                let key = *scene.keys().board().find(Code::Char(c)).expect("the letter is on the board");
                let node = scene.nodes(0).into_iter().filter(|node| node.types);
                let index = scene.keys().board().keys().iter().position(|other| *other == key).unwrap_or(0);
                let node = node.clone().nth(index).expect("every key has a node");
                scene.press(node.target, 0);
            }
        });
        self.add("천지인", 0x1, false, late, |scene| {
            scene.set_cheonjiin(true, 0);
            for key in "ㅅㅅㆍㅡㅣ".chars() {
                let at = scene.keys().board().keys().iter().position(|other| other.code == Code::Stroke(key));
                scene.press(Target::Key(at.expect("the stroke is on the board")), 0);
            }
        });
        self.add("천지인과 숫자 줄", 0x1, false, late, |scene| {
            scene.set_number_row(true);
            scene.set_cheonjiin(true, 0);
        });
        self.add("누름", 0x1, false, &[1000], |scene| scene.down(0, 60.0, 60.0, 1000));
        self.add("길게 누름", 0x1, false, &[2000], |scene| {
            scene.down(0, 340.0, 60.0, 1000);
            scene.tick(1600);
        });
        self.add("자판에서 듣기", 0x1, false, late, |scene| listen(scene, 1000));
        self.add("음성에서 자판으로", 0x1, true, &[1040, 1100, 1160], |scene| {
            scene.down(0, 20.0, 230.0, 990);
            scene.up(0, 20.0, 230.0, 1000);
        });
        let open = |scene: &mut Scene, codes: &[Code]| {
            for code in codes {
                let at = scene.keys().board().keys().iter().position(|key| key.code == *code);
                scene.press(Target::Key(at.expect("the key is on the board")), 0);
            }
        };
        const SYMBOLS: Code = Code::Layer(Layer::Symbols);
        const MORE: Code = Code::Layer(Layer::More);
        self.add("기호", 0x1, false, late, |scene| open(scene, &[SYMBOLS]));
        self.add("둘째 기호", 0x1, false, late, |scene| open(scene, &[SYMBOLS, MORE]));
        self.add("숫자 줄", 0x1, false, late, |scene| scene.set_number_row(true));
        self.add("숫자 줄과 기호", 0x1, false, late, |scene| {
            scene.set_number_row(true);
            open(scene, &[SYMBOLS]);
        });
        self.add("숫자 줄과 둘째 기호", 0x1, false, late, |scene| {
            scene.set_number_row(true);
            open(scene, &[SYMBOLS, MORE]);
        });
        self.add("주소의 영문", 0x11, false, late, |scene| scene.set_number_row(true));
        self.add("주소의 기호", 0x11, false, late, |scene| {
            scene.set_number_row(true);
            open(scene, &[SYMBOLS]);
        });
        self.add("이메일", 0x21, false, late, |_| {});
        self.add("자판의 알림", 0x1, false, &[500], |scene| {
            scene.notify("메모리가 모자랍니다. 최근 앱에서 쓰지 않는 앱을 닫고 다시 해 주세요".to_owned(), 0);
        });
        self.add("자판의 붙여넣기와 선택", 0x1, false, late, |scene| {
            scene.set_copied(true);
            scene.set_fixable(true, true);
        });
        for (name, dx) in [("조금", 12.0), ("넘어가는 자리까지", 20.0), ("멀리", 34.0)] {
            self.add(&format!("띄어쓰기를 {name} 밀기"), 0x1, false, &[1300], |scene| _ = swipe(scene, dx));
        }
        self.add("띄어쓰기를 밀고 뗀 뒤", 0x1, false, &[1310, 1360, 1420, 9000], |scene| {
            let (x, y) = swipe(scene, 28.0);
            scene.up(0, x, y, 1300);
        });
        for (name, cheonjiin) in [("한/영 키가 없는 판", false), ("한/영 키가 없는 천지인", true)] {
            self.add(name, 0x1, false, late, |scene| {
                scene.set_cheonjiin(cheonjiin, 0);
                scene.set_gestures(Gestures { switch: Switch::Swipe, ..Gestures::default() }, 0);
            });
        }
        // 위의 줄의 마이크 버튼은 하는 일에 따라 폭이 바뀐다.
        let row = |scene: &mut Scene| {
            scene.set_number_row(true);
            scene.set_emojis(false);
            scene.set_fixable(true, false);
        };
        self.add("마이크: 치기 전", 0x1, false, late, row);
        self.add("마이크: 복사한 글", 0x1, false, late, |scene| {
            row(scene);
            scene.set_copied(true);
        });
        self.add("마이크: 되돌리기", 0x1, false, late, |scene| {
            row(scene);
            scene.set_tidied(true, 0);
        });
        self.add("마이크: 치는 중", 0x1, false, late, |scene| {
            row(scene);
            open(scene, &[Code::Char('ㅎ'), Code::Char('ㅗ'), Code::Char('ㅣ')]);
        });
        self.add("마이크: 쓸 수 없음", 0x81, false, &[1000, 1060, 1140, 2000], |scene| {
            row(scene);
            scene.set_fixable(false, false);
            scene.wait_again(1000);
        });
        self.add("마이크: 고칠 글 없음", 0x1, false, &[1000, 1040, 1100, 1160, 1500], |scene| {
            row(scene);
            scene.refuse(Target::Fix, 1000);
        });
        self.add("마이크: 자판에서 듣기", 0x1, false, late, |scene| {
            row(scene);
            listen(scene, 1000);
        });
        self.add("마이크: 지시를 들음", 0x1, false, late, |scene| {
            row(scene);
            scene.set_fixing(Some(Caption::Said("더 공손하게 바꿔 줘".to_owned())), 0);
            listen(scene, 1000);
        });
        self.add("마이크: 생각하는 중", 0x1, false, &[3400], |scene| {
            row(scene);
            scene.think("더 공손하게 바꿔 줘".to_owned(), 0);
        });
        self.add("마이크: 음성 키보드", 0x1, true, late, row);
        self.add("마이크: 음성 키보드에서 말한 뒤", 0x1, true, late, |scene| {
            row(scene);
            scene.set_undo(true);
        });
        self.add("마이크: 음성 키보드에서 듣기", 0x1, true, late, |scene| {
            row(scene);
            listen(scene, 1000);
        });
        for (name, code) in [("기호로", Code::Layer(Layer::Symbols)), ("영문으로", Code::Language)] {
            self.add(&format!("마이크: {name}"), 0x1, false, &[1000, 1040, 1080, 1160], |scene| {
                row(scene);
                let at = scene.keys().board().keys().iter().position(|key| key.code == code);
                scene.press(Target::Key(at.expect("the key is on the board")), 1000);
            });
        }
        self.add("마이크: 자판에서 음성으로", 0x1, false, &[1000, 1060, 1120, 1200, 1400], |scene| {
            row(scene);
            scene.press(Target::Board, 1000);
        });
        self.add("마이크: 음성에서 자판으로", 0x1, true, &[1000, 1060, 1120, 1200, 1400], |scene| {
            row(scene);
            scene.press(Target::Board, 1000);
        });
        self.add("마이크: 전사 중", 0x1, false, late, |scene| {
            row(scene);
            scene.set_face(Face::Transcribing, 0);
        });
        self.add("마이크: 누른 뒤", 0x1, false, &[1000, 1040, 1100, 1200, 1500], |scene| {
            row(scene);
            let mic = scene.nodes(0).into_iter().find(|node| node.target == Target::Mic).expect("it is above");
            let (x, y) = mic.rect.center();
            scene.down(0, x, y, 1000);
            listen(scene, 1000);
        });
        self.add("이모지", 0x1, false, late, |scene| {
            scene.press(Target::Emojis, 0);
        });
        self.add("비밀번호", 0x81, true, late, |_| {});
        self.add("숫자", 0x2, true, late, |_| {});
        for (grip, name) in [(Grip::Right, "오른손"), (Grip::Left, "왼손")] {
            let lean = move |scene: &mut Scene| {
                scene.set_gestures(Gestures { grip, ..Gestures::default() }, 0);
                scene.set_emojis(false);
                scene.set_fixable(true, false);
                scene.nodes(0);
            };
            self.add(&format!("마이크: {name}, 자판"), 0x1, false, late, lean);
            self.add(&format!("마이크: {name}, 음성 판"), 0x1, true, late, lean);
            self.add(&format!("마이크: {name}, 자판에서 듣는 중"), 0x1, false, late, move |scene| {
                lean(scene);
                listen(scene, 1000);
            });
            for (long, text) in [
                (false, "파란 셔츠도 괜찮아. 내일 가져갈게"),
                (
                    true,
                    "자료는 어제 메일로 보냈어. 확인해 보고 고칠 곳이 있으면 알려 줘. 파란 셔츠도 괜찮아. 내일 가져갈게",
                ),
            ] {
                self.add(&format!("마이크: {name}, 고친 글 {long}"), 0x1, true, late, move |scene| {
                    lean(scene);
                    let at =
                        |word: &str| text.find(word).map(|start| start..start + word.len()).expect("the text has it");
                    let lost = at("내일").start;
                    let parts = vec![
                        Part { was: "괜찮고 흰 셔츠도 괜찮아".to_owned(), now: at("괜찮아") },
                        Part { was: "꼭 ".to_owned(), now: lost..lost },
                    ];
                    scene.set_undo(true);
                    scene.show_card(Some(Card { text: text.to_owned(), parts, note: None }), 0);
                    // 높이는 한 번 그린 뒤에 정해진다.
                    scene.draw(&mut Svg { text: String::new(), clips: 0 }, 8000);
                });
            }
            self.add(&format!("마이크: {name}, 음성 판에서 듣는 중"), 0x1, true, late, move |scene| {
                lean(scene);
                listen(scene, 1000);
            });
        }
    }
}

/// `new`가 새로 넣은 말인 카드.
fn card(text: &str, new: &[&str]) -> Card {
    let part = |new: &&str| {
        let start = text.find(*new).expect("the text has it");
        Part { was: "말".to_owned(), now: start..start + new.len() }
    };
    Card { text: text.to_owned(), parts: new.iter().map(part).collect(), note: None }
}

/// 띄어쓰기를 오른쪽으로 `dx`만큼 밀고 있다. 손가락이 있는 자리를 돌려준다.
fn swipe(scene: &mut Scene, dx: f32) -> (f32, f32) {
    let node = scene.nodes(0).into_iter().find(|node| node.switches).expect("the space bar can be swiped");
    let (x, y) = node.rect.center();
    scene.down(0, x, y, 1000);
    scene.drag(0, x + dx, y, 1300);
    (x + dx, y)
}

fn listen(scene: &mut Scene, now: u64) {
    scene.set_face(Face::Listening { since: 1000, unheard: None }, now);
    for i in 0..60 {
        let loud = ((i as f32 * 0.9).sin() * 0.5 + 0.5) * ((i as f32 * 0.23).sin() * 0.5 + 0.5);
        scene.level(Level { db: -56.0 + loud * 42.0, voice: loud > 0.12 }, now);
        scene.tick(now + 60);
        scene.tick(now + 120);
    }
}

fn main() {
    let path = env::args().nth(1).expect("give a path for the HTML file");
    let phone = Shape { width: 360.0, insets: [0.0, 0.0, 24.0], dp: 1.0, font: 1.0, screen: 780.0 };
    let mut html = String::from(
        "<meta charset=utf-8><style>body{margin:8px;display:flex;flex-wrap:wrap;gap:12px;background:#888;\
         font-family:'Noto Sans KR','Malgun Gothic',sans-serif}figure{margin:0}figcaption{font-size:11px}</style>",
    );
    for (shape, dark) in [
        (phone, false),
        (phone, true),
        (Shape { width: 360.0, font: 1.3, ..phone }, false),
        (Shape { width: 320.0, ..phone }, false),
        (Shape { width: 320.0, font: 1.3, ..phone }, false),
        (Shape { width: 780.0, insets: [32.0, 24.0, 0.0], screen: 360.0, ..phone }, false),
        (Shape { width: 740.0, screen: 850.0, font: 1.3, ..phone }, true),
        // 12.4인치 태블릿의 세로와 가로, 화면을 둘로 나눈 폭.
        (Shape { width: 824.0, screen: 1318.0, ..phone }, false),
        (Shape { width: 1318.0, screen: 824.0, ..phone }, false),
        (Shape { width: 650.0, screen: 824.0, ..phone }, false),
        (Shape { width: 960.0, screen: 600.0, ..phone }, false),
        (Shape { width: 400.0, screen: 1318.0, ..phone }, false),
    ] {
        let mut show = Show { html, shape, dark };
        show.add_all();
        html = show.html + "<hr style='width:100%'>";
    }
    fs::write(path, html).expect("the file can be written");
}
