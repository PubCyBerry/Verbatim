//! 음성 키보드의 화면을 SVG로 그려 HTML 파일 하나에 모은다. 기기 없이 배치와 색을 볼 때 쓴다.
//!
//! `cargo run -p verbatim-core --example keyboard -- keyboard.html`

mod svg;

use std::{env, fmt::Write, fs};

use verbatim_core::{
    font::FAMILY,
    habits::Permit,
    ipc::Level,
    keyboard::{
        Face,
        paint::Type,
        scene::{Enter, Scene, Shape, Target},
    },
    keys::{Code, Cursor, Editor, Gestures, Layer, Shared, Side, Switch},
    record::Source,
    state::Unheard,
};

use svg::Svg;

/// 글꼴 없이 어림한 폭.
fn guess(text: &str, kind: Type) -> f32 {
    text.chars().map(|c| if c.is_ascii() { 0.55 } else { 0.92 }).sum::<f32>() * kind.size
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
            let mut svg = Svg::new(self.html.len(), &guess);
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
        self.add("받아쓰는 중", 0x1, true, late, |scene| scene.set_face(Face::Transcribing, 0));
        let blocked = |reason, fix| move |scene: &mut Scene| scene.set_face(Face::Blocked { reason, fix }, 0);
        self.add("막힘", 0x1, true, late, blocked("음성 모델이 필요합니다", true));
        self.add("언어", 0x1, true, late, |scene| scene.press(Target::Speech, 0));
        self.add("붙여넣기", 0x1, true, late, |scene| scene.set_copied(true));
        self.add("자판에서 붙여넣기", 0x1, false, late, |scene| {
            scene.set_copied(true);
        });
        self.add("삭제", 0x1, true, late, |scene| scene.set_undo(true));
        self.add("지우기와 붙여넣기", 0x1, true, late, |scene| {
            scene.set_undo(true);
            scene.set_copied(true);
        });
        let arrange = |scene: &mut Scene| {
            scene.set_undo(true);
            scene.set_copied(true);
            scene.set_arranging(true, 0);
            scene.tick(1000);
        };
        self.add("정리 중", 0x1, true, &[1000, 1060, 1120, 1180, 9000], arrange);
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
        self.add("정리 중, 자동", 0x1, true, late, |scene| {
            scene.set_speech("자동(한국어와 영어)");
            arrange(scene);
        });
        self.add("다시 받아쓴 뒤 붙여넣기", 0x1, true, late, |scene| {
            scene.set_copied(true);
            scene.set_fixed(Some("다시 받아씀(영어)".to_owned()), 0);
        });
        self.add("다시 받아쓴 뒤", 0x1, true, late, |scene| {
            scene.set_fixed(Some("다시 받아씀(영어)".to_owned()), 0);
        });
        self.add("긴 알림", 0x1, true, &[500], |scene| {
            scene.notify("메모리가 부족합니다. 사용하지 않는 앱을 종료한 후 다시 시도하세요".to_owned(), 0);
        });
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
        self.add("숫자 키", 0x1, false, late, |scene| scene.set_number_row(true));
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
            scene.notify("메모리가 부족합니다. 사용하지 않는 앱을 종료한 후 다시 시도하세요".to_owned(), 0);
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
        };
        self.add("마이크: 치기 전", 0x1, false, late, row);
        self.add("마이크: 복사한 글", 0x1, false, late, |scene| {
            row(scene);
            scene.set_copied(true);
        });
        for (name, voice, side) in [
            ("자판에서 사전의 단어로 바꾸기", false, None),
            ("왼손 자판에서 사전의 단어로 바꾸기", false, Some(Side::Left)),
            ("오른손 자판에서 사전의 단어로 바꾸기", false, Some(Side::Right)),
            ("사전의 단어로 바꾸기", true, None),
            ("왼손으로 사전의 단어로 바꾸기", true, Some(Side::Left)),
        ] {
            self.add(name, 0x1, voice, late, |scene| {
                row(scene);
                scene.move_to(side);
                scene.set_tidied(true, 0);
                scene.set_copied(true);
                scene.set_hint(Some(("김민수".to_owned(), "김민서".to_owned())));
            });
        }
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
            scene.wait_again(1000);
        });
        self.add("마이크: 자판에서 듣기", 0x1, false, late, |scene| {
            row(scene);
            listen(scene, 1000);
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
        for (side, name) in [(Some(Side::Right), "오른손"), (Some(Side::Left), "왼손")] {
            let lean = move |scene: &mut Scene| {
                scene.move_to(side);
                scene.set_emojis(false);
                scene.nodes(0);
            };
            self.add(&format!("마이크: {name}, 자판"), 0x1, false, late, lean);
            self.add(&format!("마이크: {name}, 음성 판"), 0x1, true, late, lean);
            self.add(&format!("마이크: {name}, 자판에서 듣는 중"), 0x1, false, late, move |scene| {
                lean(scene);
                listen(scene, 1000);
            });
            self.add(&format!("마이크: {name}, 음성 판에서 듣는 중"), 0x1, true, late, move |scene| {
                lean(scene);
                listen(scene, 1000);
            });
        }
    }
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
    let phone = Shape { width: 360.0, insets: [0.0, 0.0, 24.0], dp: 1.0, font: 1.0, screen: 780.0, top: 30.0 };
    let font =
        concat!("file:///", env!("CARGO_MANIFEST_DIR"), "/assets/pretendard/PretendardVariable.ttf").replace('\\', "/");
    let mut html = format!(
        "<meta charset=utf-8><style>@font-face{{font-family:'{FAMILY}';src:url('{font}');font-weight:45 930}}\
         body{{margin:8px;display:flex;flex-wrap:wrap;gap:12px;background:#888;font-family:'{FAMILY}',sans-serif}}\
         figure{{margin:0}}figcaption{{font-size:11px}}</style>",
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
