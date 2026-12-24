//! 글 다듬기. 말한 그대로의 글에서 간투어와 되풀이를 빼고, 스스로 고친 말을 반영하고, 표기와 구조를 정리한다.
//!
//! 뜻을 바꾸지 않는 것이 가장 중요하다. 규칙은 확실한 경우에만 고치고, 두 가지로 읽히는 말은 그대로 둔다. 한국어와 영어의 표만
//! 있으므로 다른 언어의 글은 고치지 않는다. 포르투갈어의 "um"처럼 다른 언어에서는 뜻이 있는 말이 간투어 표에 있다.
//!
//! 고친 곳은 모두 [`Edit`]로 남는다. 화면은 이것으로 뺀 말을 보여 주고, 골라서 되돌릴 수 있다.

mod doc;
mod edit;
mod filler;
mod layout;
mod notation;
mod repair;
mod repeat;
pub(crate) mod value;
pub(crate) mod words;

use serde::{Deserialize, Serialize};

pub use edit::{Edit, Kind, apply, char_ranges, follow};
pub use layout::{after_item, item_number, list_end};

use crate::{keyboard::Field, speaker::Word};
use doc::Doc;

/// 종류별로 고칠지 여부.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub fillers: bool,
    pub repeats: bool,
    pub repairs: bool,
    pub notation: bool,
    pub layout: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self::ALL
    }
}

impl Rules {
    pub const ALL: Self = Self { fillers: true, repeats: true, repairs: true, notation: true, layout: true };
    pub const NONE: Self = Self { fillers: false, repeats: false, repairs: false, notation: false, layout: false };

    /// 이 종류도 고친다.
    pub fn with(mut self, kind: Kind) -> Self {
        *match kind {
            Kind::Filler => &mut self.fillers,
            Kind::Repeat => &mut self.repeats,
            Kind::Repair => &mut self.repairs,
            Kind::Notation => &mut self.notation,
            Kind::Layout => &mut self.layout,
        } = true;
        self
    }

    /// 구간 하나가 확정됐을 때 쓸 것. 구조는 글 전체가 있어야 정할 수 있다.
    pub fn for_segment(self) -> Self {
        Self { layout: false, ..self }
    }

    /// 음성 키보드의 입력란에 쓸 것. 입력란에 넣은 글은 다시 고치지 않으므로 구조도 구간 안에서 정한다.
    pub fn for_field(self, field: Field) -> Self {
        match field {
            // 비밀번호는 되풀이와 간투어처럼 보이는 말도 그대로 적어야 한다.
            Field { password: true, .. } => Self::NONE,
            Field { phrase, lines, .. } => Self { layout: self.layout && lines && !phrase, ..self },
        }
    }
}

/// 다듬을 구간 하나.
#[derive(Clone, Copy, Debug)]
pub struct Piece<'a> {
    pub text: &'a str,
    pub words: &'a [Word],
    /// 이 구간을 전사한 언어의 코드. 모르면 `None`이고 글을 보고 판단한다.
    pub language: Option<&'a str>,
}

/// 다듬은 구간 하나.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refined {
    pub text: String,
    /// 다듬은 글에 맞춘 단어 타임스탬프.
    pub words: Vec<Word>,
    /// 원래 글에서 고친 곳. 앞에서부터 순서대로 있고 겹치지 않는다.
    pub edits: Vec<Edit>,
}

/// 구간 하나를 다듬는다. `language`는 언어 코드이고, 자동 감지면 `None`.
pub fn refine(text: &str, words: &[Word], language: Option<&str>, rules: Rules) -> Refined {
    refine_all(&[Piece { text, words, language }], rules).pop().unwrap_or_default()
}

/// 이어서 말한 구간들을 글 하나로 보고 다듬는다. 앞 구간에서 한 말을 뒤 구간에서 고친 것과, 여러 구간에 걸친 목록도 찾는다.
///
/// 표가 없는 언어의 구간은 고치지 않고, 그 앞과 뒤의 구간도 이어진 글로 보지 않는다. 결과는 구간마다 하나씩이다. 앞 구간과 줄을 나눠야 하는 구간은 글이 줄바꿈으로 시작한다.
pub fn refine_all(pieces: &[Piece], rules: Rules) -> Vec<Refined> {
    let speaks = |piece: &Piece| Doc::speaks(piece.text, piece.language);
    let runs = pieces.chunk_by(|a, b| speaks(a) == speaks(b));
    runs.flat_map(|run| refine_run(run, if speaks(&run[0]) { rules } else { Rules::NONE })).collect()
}

fn refine_run(pieces: &[Piece], rules: Rules) -> Vec<Refined> {
    let mut doc = Doc::new(pieces);
    if rules != Rules::NONE {
        if rules.fillers {
            filler::sounds(&mut doc);
        }
        if rules.repairs {
            repair::run(&mut doc);
        }
        // "I mean"처럼 고친 말 앞에도 쓰는 간투어는 고친 말을 찾은 뒤에 뺀다.
        if rules.fillers {
            filler::phrases(&mut doc);
        }
        if rules.repeats {
            repeat::run(&mut doc);
        }
        if rules.notation {
            notation::run(&mut doc);
        }
        if rules.layout {
            layout::run(&mut doc);
        }
    }
    doc.finish(pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_decides_how_much_is_changed() {
        let letter = "Hi Anna, um, my number is 5. Thanks, Jack.";
        let typed = |field| refine(letter, &[], None, Rules::ALL.for_field(field)).text;
        let field = Field { lines: true, ..Field::default() };
        assert_eq!(typed(field), "Hi Anna,\n\nMy number is 5.\n\nThanks,\nJack");
        assert_eq!(typed(Field { phrase: true, ..field }), "Hi Anna, my number is 5. Thanks, Jack.");
        assert_eq!(typed(Field::default()), "Hi Anna, my number is 5. Thanks, Jack.");
        assert_eq!(typed(Field { secret: true, password: true, phrase: true, ..field }), letter);
        // 기록하지 말라는 칸은 남기지 않을 뿐이고 다듬는 것은 같다.
        for phrase in [false, true] {
            let field = Field { phrase, ..field };
            assert_eq!(typed(Field { secret: true, ..field }), typed(field));
        }
    }

    #[test]
    fn each_kind_can_be_turned_off() {
        let refined = |rules| refine("음, 내일 세 시 아니 네 시에 제가 제가 갈게요.", &[], None, rules).text;
        assert_eq!(refined(Rules::ALL), "내일 4시에 제가 갈게요.");
        assert_eq!(refined(Rules { fillers: false, ..Rules::ALL }), "음, 내일 4시에 제가 갈게요.");
        assert_eq!(refined(Rules { repeats: false, ..Rules::ALL }), "내일 4시에 제가 제가 갈게요.");
        assert_eq!(refined(Rules { repairs: false, ..Rules::ALL }), "내일 3시 아니 4시에 제가 갈게요.");
        assert_eq!(refined(Rules { notation: false, ..Rules::ALL }), "내일 네 시에 제가 갈게요.");
    }

    #[test]
    fn only_korean_and_english_are_changed() {
        // 포르투갈어의 "um"은 관사이고 독일어의 "um"은 시각 앞에 온다.
        for (text, language) in [("Eu tenho um carro.", "pt"), ("Wir treffen uns um 7 Uhr.", "de")] {
            assert_eq!(refine(text, &[], Some(language), Rules::ALL).text, text);
            assert_eq!(refine(text, &[], None, Rules::ALL).text, text);
            // 한국어 구간과 이어져 있어도 그 구간은 그대로다.
            for language in [Some(language), None] {
                let korean = |text| Piece { text, words: &[], language: language.map(|_| "ko") };
                let pieces = [korean("음, 네."), Piece { text, words: &[], language }, korean("어, 가요.")];
                let texts: Vec<_> = refine_all(&pieces, Rules::ALL).into_iter().map(|r| r.text).collect();
                assert_eq!(texts, ["네.", text, "가요."]);
            }
        }
    }

    #[test]
    fn a_removed_part_can_be_put_back() {
        let text = "음, 내일 제가 제가 갈게요.";
        let edits = refine(text, &[], None, Rules::ALL).edits;
        let kinds: Vec<_> = edits.iter().map(|e| (e.kind, &text[e.start..e.end])).collect();
        assert_eq!(kinds, [(Kind::Filler, "음, "), (Kind::Repeat, "제가 ")]);
        assert_eq!(apply(text, edits.iter().filter(|e| e.kind != Kind::Repeat)), "내일 제가 제가 갈게요.");
    }
}
