//! 자동 포맷. 말한 그대로의 글에서 간투어와 되풀이를 빼고, 스스로 고친 말을 반영하고, 표기와 구조를 정리한다.
//!
//! 뜻을 바꾸지 않는 것이 가장 중요하다. 규칙은 확실한 경우에만 고치고, 두 가지로 읽히는 말은 그대로 둔다. 한국어와 영어의 표만
//! 있으므로 다른 언어의 글은 고치지 않는다. 포르투갈어의 "um"처럼 다른 언어에서는 뜻이 있는 말이 간투어 표에 있다.
//!
//! 고친 곳은 모두 [`Edit`]로 남는다. 화면은 이것으로 뺀 말을 보여 주고, 골라서 되돌릴 수 있다.

mod chatter;
mod doc;
mod edit;
mod filler;
mod fragment;
mod layout;
mod notation;
mod pair;
mod range;
mod repair;
mod repeat;
mod restate;
mod stops;
pub(crate) mod value;
pub(crate) mod words;

use std::ops::Range;

use serde::{Deserialize, Serialize};

pub use edit::{Edit, Kind, apply, char_ranges, follow};
pub use layout::{ListItem, after_item, is_dashed, item_number, list_end, relayout};

use crate::{keyboard::Field, speaker::Word};
use doc::Doc;
pub use stops::Next;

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

/// 구간 하나를 다듬는다. `language`는 언어 코드이고, 정하지 않았으면 `None`.
pub fn refine(text: &str, words: &[Word], language: Option<&str>, rules: Rules) -> Refined {
    refine_all(&[Piece { text, words, language }], rules).pop().unwrap_or_default()
}

/// 이어서 말한 구간들을 글 하나로 보고 다듬는다. 앞 구간에서 한 말을 뒤 구간에서 고친 것과, 여러 구간에 걸친 목록도 찾는다.
///
/// 표가 없는 언어의 구간은 고치지 않고, 그 앞과 뒤의 구간도 이어진 글로 보지 않는다. 결과는 구간마다 하나씩이다. 앞 구간과 줄을 나눠야 하는 구간은 글이 줄바꿈으로 시작한다.
pub fn refine_all(pieces: &[Piece], rules: Rules) -> Vec<Refined> {
    refine_runs(pieces, rules, Around::default())
}

/// 구간들의 둘레에서 안 것.
#[derive(Clone, Copy, Default)]
pub struct Around<'a> {
    /// 여러 명이 말한 기록인지 여부. "그 우리가"의 "그"처럼 뜻이 있는 말로도 쓰는 군말까지 뺀다.
    pub talk: bool,
    /// 구간마다 말한 시간(ms). 비어 있으면 구간의 끝에 찍힌 마침표를 그대로 둔다.
    pub spans: &'a [Range<u64>],
    /// 구간마다 바로 앞에서 다른 사람이 물었는지 여부.
    pub asked: &'a [bool],
    /// 마지막 구간의 뒤에 있는, 함께 다듬지 않는 구간에서 같은 사람이 이어 한 말.
    pub next: Option<Next<'a>>,
}

/// 기록에서 한 사람이 이어 말한 구간들을 다듬는다. [`refine_all`]에 더해 구간의 둘레를 보고 문장 가운데에 찍힌 마침표를 뺀다.
pub fn refine_record(pieces: &[Piece], around: Around, rules: Rules) -> Vec<Refined> {
    refine_runs(pieces, rules, around)
}

fn refine_runs(pieces: &[Piece], rules: Rules, around: Around) -> Vec<Refined> {
    let speaks = |piece: &Piece| Doc::speaks(piece.text, piece.language);
    let mut at = 0;
    let runs = pieces.chunk_by(|a, b| speaks(a) == speaks(b));
    runs.flat_map(|run| {
        let here = Around {
            talk: around.talk,
            spans: &around.spans[at.min(around.spans.len())..],
            asked: &around.asked[at.min(around.asked.len())..],
            next: around.next.filter(|_| at + run.len() == pieces.len()),
        };
        at += run.len();
        refine_run(run, if speaks(&run[0]) { rules } else { Rules::NONE }, here)
    })
    .collect()
}

fn refine_run(pieces: &[Piece], rules: Rules, around: Around) -> Vec<Refined> {
    let mut doc = Doc::new(pieces);
    if rules != Rules::NONE {
        if rules.fillers {
            filler::sounds(&mut doc);
        }
        // 고쳐 말한 값을 찾기 전에 붙여야 어림수의 반만 바꾸지 않는다. "두 세 개 아니 네 개"
        if rules.notation {
            range::run(&mut doc);
        }
        if rules.repairs {
            repair::run(&mut doc);
        }
        // "I mean"처럼 고친 말 앞에도 쓰는 간투어는 고친 말을 찾은 뒤에 뺀다.
        if rules.fillers {
            filler::phrases(&mut doc);
            if around.talk {
                chatter::run(&mut doc);
            }
        }
        if rules.repeats {
            repeat::run(&mut doc);
        }
        if rules.notation {
            notation::run(&mut doc);
        }
        // "세 시"와 "3시"를 같은 모양으로 적은 뒤에 견준다.
        if rules.repairs {
            restate::run(&mut doc);
        }
        if rules.layout {
            layout::run(&mut doc);
        }
        // 다른 규칙은 구간의 끝을 문장의 끝으로 보고 만들었으므로 맨 뒤에 뺀다.
        if rules.notation {
            stops::run(&mut doc, around, pieces.len());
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
    fn a_value_said_again_is_mended_with_its_place() {
        let refined = |text: &str| refine(text, &[], None, Rules::ALL);
        for (said, wanted) in [
            ("분리수거는 수요일이야. 아니 목요일.", "분리수거는 목요일이야."),
            ("회의는 세 시에 시작해. 아니 네 시.", "회의는 4시에 시작해."),
            ("음, 회의는 삼월 사일이야. 아니 삼월 오일. 늦지 마.", "회의는 3월 5일이야. 늦지 마."),
            ("분리수거는 수요일이야. 아니 목요일. 아니 금요일.", "분리수거는 금요일이야."),
            ("요금은 이만 오천 원이야. 아니 육천 원.", "요금은 2만 5천 원이야. 아니 6천 원."),
            // 부호로 적는 단위가 두 번 적히지 않는다.
            ("할인은 50%. 아니 60%.", "할인은 60%."),
            ("50% 할인이야. 아니 60%.", "60% 할인이야."),
            ("할인은 50%. 아니 60%입니다.", "할인은 60%입니다."),
            ("제출일은 17일. 아니 18일입니다.", "제출일은 18일입니다."),
            ("할인율은 20%, 아니 30%야.", "할인율은 30%야."),
            ("할인율은 20%, 아니 30%예요. 내일까지래요.", "할인율은 30%예요. 내일까지래요."),
            ("이자는 3.5%, 아니 3.8%입니다.", "이자는 3.8%입니다."),
            ("배터리가 50% 남았어. 아니 60%. 충전해.", "배터리가 60% 남았어. 충전해."),
            ("오십 퍼센트 할인이야. 아니 육십 퍼센트.", "60% 할인이야."),
        ] {
            let Refined { text, edits, .. } = refined(said);
            assert_eq!(text, wanted, "{said}");
            // 고친 곳을 모두 되돌리면 말한 글이고, 모두 고치면 다듬은 글이다.
            assert_eq!(apply(said, &edits), text);
            assert_eq!(apply(said, []), said);
            assert!(edits.windows(2).all(|pair| pair[0].end <= pair[1].start), "{edits:?}");
            // 다시 다듬어도 같다.
            assert_eq!(refined(&text).text, text);
            assert_eq!(crate::polish::mend(&text), None);
        }
        // 단어의 시각은 바꾼 말의 자리에 남는다.
        let word = |text: &str, start_ms| Word { text: text.to_owned(), start_ms, end_ms: start_ms + 100 };
        let said = "회의는 수요일 3시야. 아니 목요일 4시. 늦지 마.";
        let words: Vec<Word> = said.split(' ').zip(0..).map(|(text, i)| word(text, i * 100)).collect();
        let Refined { text, words, .. } = refine(said, &words, None, Rules::ALL);
        assert_eq!(text, "회의는 목요일 4시야. 늦지 마.");
        assert_eq!(words.iter().map(|word| word.text.trim()).collect::<Vec<_>>().join(" "), text);
        assert_eq!(words.last(), Some(&word("마.", 700)));
        // 끄면 고치지 않는다.
        let said = "분리수거는 수요일이야. 아니 목요일.";
        assert_eq!(refine(said, &[], None, Rules { repairs: false, ..Rules::ALL }).text, said);
        assert_eq!(refine(said, &[], None, Rules::NONE).text, said);
        // 한 사람이 이어 말한 구간은 하나의 글로 본다. 다른 사람의 말은 함께 넘기지 않는다.
        let piece = |text| Piece { text, words: &[], language: Some("ko") };
        let texts: Vec<_> = refine_all(&[piece("분리수거는 수요일이야."), piece("아니 목요일. 늦지 마.")], Rules::ALL)
            .into_iter()
            .map(|r| r.text)
            .collect();
        assert_eq!(texts, ["분리수거는 목요일이야.", "늦지 마."]);
        // 값의 뜻이 갈리면 그대로 둔다. 예전 규칙은 "2만 3만 원", "다음 주 내일"로 고쳤다.
        for said in [
            "요금은 2만 5천 원이야. 아니 3만 원.",
            "요금은 2만 5천 원이야. 아니 6천 원.",
            "120만 원 보냈어. 아니 30만 원.",
            "35분 걸려. 아니 8분.",
            "오전 11시에 봐. 아니 1시.",
            "다음 주 월요일에 봐. 아니 내일.",
            "수요일은 안 돼. 아니 목요일.",
            "3시부터 5시까지야. 아니 6시.",
        ] {
            assert_eq!(refined(said).text, said);
        }
    }

    /// 둘째 문장을 시작하자마자 고쳐 말해도 앱이 끝나지 않는다.
    #[test]
    fn a_sentence_can_begin_with_what_is_mended() {
        for (said, wanted) in [
            ("The library, I mean, the cafe.", "The library, I mean, the cafe."),
            ("Library, I mean, the cafe.", "Library, I mean, the cafe."),
            ("At the library, I mean, the cafe.", "At the cafe."),
            ("Meet me at the library, I mean, the cafe.", "Meet me at the cafe."),
        ] {
            assert_eq!(refine(&format!("Okay. {said}"), &[], None, Rules::ALL).text, format!("Okay. {wanted}"));
        }
    }

    #[test]
    fn an_amount_is_replaced_as_a_whole_or_left_alone() {
        for (said, wanted) in [
            ("3만 5천 원, 아니 3만 6천 원 보냈어.", "3만 6천 원 보냈어."),
            ("삼만 오천 원, 아니 사만 이천 원 보냈어.", "4만 2천 원 보냈어."),
            ("30만 원, 아니 40만 원 보냈어.", "40만 원 보냈어."),
            ("30만 원, 아니 120만 원 보냈어.", "120만 원 보냈어."),
            ("8천 원, 아니 만 이천 원 냈어.", "1만 2천 원 냈어."),
            ("2만 5천 원, 아니 26,000원 냈어.", "26,000원 냈어."),
            ("12명, 아니 8명이 왔어.", "8명이 왔어."),
        ] {
            assert_eq!(refine(said, &[], None, Rules::ALL).text, wanted, "{said}");
        }
        for said in [
            "3만 5천 원, 아니 4만 원 보냈어.",
            "3만 5천 원 보냈어요. 아니 4만 원 보냈어요.",
            "계약금은 1억 2천만 원, 아니 2억 원이에요.",
            "2만 5천 원, 아니 6천 원 냈어.",
            "2만 5천 원 아니 6천 원 냈어.",
            "2천 5백만 원, 아니 30만 원이에요.",
            "120만 원, 아니 30만 원 보냈어.",
            "12만 원, 아니 3만 원 냈어.",
        ] {
            assert_eq!(refine(said, &[], None, Rules::ALL).text, said);
        }
        let said = "삼만 오천 원, 아니 사만 원 보냈어.";
        assert_eq!(refine(said, &[], None, Rules::ALL).text, "3만 5천 원, 아니 4만 원 보냈어.");
    }

    #[test]
    fn items_stay_apart_without_the_filler_between_them() {
        for (said, wanted) in [
            (
                "To do for today: call the bank, um, pick up the dry cleaning, and then email Sarah the invoice.",
                "To do for today: call the bank, pick up the dry cleaning, and then email Sarah the invoice.",
            ),
            (
                "Pick up the dry cleaning, uh, call the bank, and email Sarah.",
                "Pick up the dry cleaning, call the bank, and email Sarah.",
            ),
            ("I need the charger, um, the adapter, and the cable.", "I need the charger, the adapter, and the cable."),
            ("Buy milk, um, eggs, and bread.", "Buy milk, eggs, and bread."),
            ("우유, 음, 계란, 빵 사 와.", "우유, 계란, 빵 사 와."),
            ("우유, 계란, 음, 빵 사 와.", "우유, 계란, 빵 사 와."),
            // 간투어 때문에 생긴 쉼표
            ("We need, um, milk, eggs, and bread.", "We need milk, eggs, and bread."),
            ("Can you, um, call the bank, and then email Sarah?", "Can you call the bank, and then email Sarah?"),
            (
                "The flight was at 10 am, and it took, um, about three hours.",
                "The flight was at 10 am, and it took about three hours.",
            ),
            ("The demo is, uh, almost ready, and we ship today.", "The demo is almost ready, and we ship today."),
            ("We need, um, milk, and eggs.", "We need milk, and eggs."),
            ("It looked, um, cold, and I left.", "It looked cold, and I left."),
            ("The shop, um, closes early, and we should hurry.", "The shop closes early, and we should hurry."),
            ("가격은, 음, 만 원이에요.", "가격은 1만 원이에요."),
        ] {
            assert_eq!(refine(said, &[], None, Rules::ALL).text, wanted, "{said}");
        }
    }

    #[test]
    fn a_phone_number_is_written_once() {
        for (said, wanted) in [
            ("Call me at (408) 123-4567.", "Call me at (408) 123-4567."),
            ("Call me at (408) 1234567.", "Call me at (408) 123-4567."),
            ("Call me at 408 123 4567.", "Call me at (408) 123-4567."),
            ("My phone (408 123 4567) is off.", "My phone ((408) 123-4567) is off."),
        ] {
            let once = refine(said, &[], None, Rules::ALL).text;
            assert_eq!(once, wanted);
            assert_eq!(refine(&once, &[], None, Rules::ALL).text, wanted);
        }
    }

    #[test]
    fn a_second_plan_that_came_to_mind_does_not_remove_the_first() {
        for said in [
            "월요일 3시에 회의 있어. 아 맞다, 수요일 5시에 회의 있어.",
            "월요일 3시에 회의 있어. 아 맞다, 수요일 5시에 회의 있어. 둘 다 와 줘.",
            "9시에 열어요. 아 맞다, 10시에 열어요.",
            "5월 3일에 회의 있어. 아 맞다, 5월 4일에 회의 있어.",
            "지수랑 월요일에 회의 있어. 아 맞다, 지수랑 수요일에 회의 있어.",
            "3시에 시험 봐. 아 맞다, 5시에 시험 봐.",
            "월요일에 영화 봐요. 아 맞다, 수요일에 영화 봐요.",
            "1번 방 청소해 주세요. 아 맞다, 2번 방 청소해 주세요.",
            "3시에 만나자. 아 맞다, 5시에 만나자. 둘 다 나와.",
            "3시에 만나자. 아니 5시에 만나자. 둘다 나와.",
            "3시에 만나자. 아니 5시에 만나자. 모두다 나와.",
            "3시에 만나자. 아니 5시에 만나자. 두 번 다 나와.",
            "월요일마다 모여요. 아 맞다, 수요일마다 모여요.",
            "매주 월요일에 모여요. 아 맞다, 매주 수요일에 모여요.",
            "3시에 회의하고, 아 맞다, 5시.",
            "지수랑 월요일에, 아 맞다, 지수랑 수요일에 회의 있어.",
            "월요일 3시에 만나자. 아 맞다, 수요일 5시에 만나자.",
            "3시에 만나자. 아니 5시에 만나자. 둘 다 나와.",
        ] {
            assert_eq!(refine(said, &[], None, Rules::ALL).text, said);
        }
        // 약속의 때 하나를 옮긴 것이다.
        for (said, wanted) in [
            ("내일 3시에 만나요. 아 맞다, 4시에 만나요.", "내일 4시에 만나요."),
            ("월요일에 봐. 아 맞다, 수요일에 봐.", "수요일에 봐."),
            ("월요일마다 3시에 만나요. 아 맞다, 4시에 만나요.", "월요일마다 4시에 만나요."),
            ("월요일마다 모여요. 아니 수요일마다 모여요.", "수요일마다 모여요."),
            ("지수랑 3시에 봐요. 아 맞다, 지수랑 4시에 봐요.", "지수랑 4시에 봐요."),
            ("3시에 강남역에서 봐요. 아 맞다, 4시에 강남역에서 봐요.", "4시에 강남역에서 봐요."),
            ("5월 3일에 모여요. 아니 6월 4일에 모여요.", "6월 4일에 모여요."),
            ("3시 30분에 만나요. 아니 4시 20분에 만나요.", "4시 20분에 만나요."),
            ("3시 30분에 만나요. 아 맞다, 4시 20분에 만나요.", "4시 20분에 만나요."),
            // "아니"로 고쳐 말하면 날과 시각이 모두 바뀌어도 약속 하나다.
            ("월요일 3시에 만나자. 아니 수요일 5시에 만나자.", "수요일 5시에 만나자."),
            ("지수랑 월요일 3시에 회의 있어. 아니 지수랑 수요일 5시에 회의 있어.", "지수랑 수요일 5시에 회의 있어."),
        ] {
            assert_eq!(refine(said, &[], None, Rules::ALL).text, wanted, "{said}");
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
