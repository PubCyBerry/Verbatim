//! 다른 앱의 칸에 적을 글을 메모리에서 완성한다. PC에서는 다른 앱의 칸에 밑줄 친 임시 글을 둘 수 없어, 음성 키보드가 입력란에서 하는 일(띄어
//! 쓰기, 자동 포맷, 언어 모델의 정리)을 여기에서 하고 그 결과만 [`Typist`](crate::typist::Typist)가 칸에 옮긴다.

use std::convert::Infallible;

use crate::{
    keyboard::{
        Field, Typing,
        arranging::Room,
        pen::{Line, Pen},
        swap::{Paper, Put, Seen},
        tidying::{Answer, Ear, Step, Tidying},
    },
    state::Segment,
};

/// 언어 모델에 할 부탁.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// 이 글을 다듬어 달라고 한다. 앞에 부탁한 것은 그만둔다.
    Tidy {
        number: u64,
        text: String,
        language: Option<String>,
    },
    Stop,
}

/// 한 번 말하는 동안의 글.
pub struct Page {
    sheet: Sheet,
    typing: Typing,
    tidying: Tidying,
    pen: Pen,
    lines: bool,
    listening: bool,
    /// 말하고 있거나 전사를 기다리는 구간과, 글이 보인 적이 있는지 여부.
    pending: Vec<(i32, bool)>,
    /// 답을 기다리는 물음.
    asked: Option<u64>,
}

impl Page {
    /// `before`는 칸에서 읽은 커서 앞의 글이다. 읽지 못했으면 빈 글로 둔다. `first`는 첫 구간이 받을 번호다. `tidies`면 언어 모델이 다듬는다.
    pub fn new(before: &str, field: Field, first: i32, tidies: bool) -> Self {
        Self {
            sheet: Sheet { given: before.len(), text: before.to_owned(), ..Sheet::default() },
            typing: Typing::new(before, field, first).tidy(tidies),
            tidying: Tidying::default(),
            pen: Pen::default(),
            lines: field.breaks(),
            listening: true,
            pending: Vec::new(),
            asked: None,
        }
    }

    /// 구간이 생겼거나 바뀌었다.
    pub fn hear(&mut self, segment: &Segment, now: u64) {
        self.sheet.now = now;
        self.pending.retain(|(id, _)| *id != segment.id);
        if segment.pending() {
            self.pending.push((segment.id, !segment.text.trim().is_empty()));
        }
        done(self.pen.grip(&mut self.sheet, &mut self.typing));
        let edits = self.typing.update(segment);
        done(self.pen.write(&mut self.sheet, &mut self.typing, edits));
    }

    /// 말이 아니어서 구간이 없어졌다.
    pub fn drop(&mut self, id: i32, now: u64) {
        self.sheet.now = now;
        self.pending.retain(|(known, _)| *known != id);
        done(self.pen.grip(&mut self.sheet, &mut self.typing));
        let edits = self.typing.drop(id);
        done(self.pen.write(&mut self.sheet, &mut self.typing, edits));
    }

    /// 마이크를 껐다. 전사는 남아 있을 수 있다.
    pub fn close(&mut self) {
        self.listening = false;
    }

    /// 언어 모델의 답이 왔다.
    pub fn answer(&mut self, number: u64, answer: Answer) {
        if self.asked == Some(number) {
            self.asked = None;
            self.pen.answer(number, answer);
        }
    }

    /// 다듬을 때가 된 글을 다듬고 언어 모델에 할 부탁을 돌려준다. 위의 함수를 부를 때마다, 그리고 [`Self::next`]의 시각에 부른다.
    pub fn tidy(&mut self, now: u64) -> Vec<Ask> {
        self.sheet.now = now;
        let room = Room { lines: self.lines, waits: false };
        let ear = Ear {
            listening: self.listening,
            speaking: self.listening && self.pending.iter().any(|(_, heard)| !heard),
            partials: true,
            end: (!self.listening && self.pending.is_empty()).then_some(room),
            rests: self.listening.then_some(room),
        };
        let tidied = done(self.pen.tidy(&mut self.sheet, &mut self.typing, &mut self.tidying, ear, now));
        let mut asks = Vec::new();
        for step in tidied.steps {
            match step {
                Step::Ask { number, text, language } => {
                    self.asked = Some(number);
                    asks.push(Ask::Tidy { number, text, language });
                }
                Step::Stop => {
                    self.asked = None;
                    asks.push(Ask::Stop);
                }
                Step::Put { swap, held } => {
                    if self.sheet.text.ends_with(&swap.from)
                        && let Put::Whole(_, text) = done(swap.put(&mut self.sheet))
                    {
                        self.typing.retell(&text, held);
                    }
                }
                // `Pen`이 직접 한다.
                Step::Write { .. } => {}
            }
        }
        asks
    }

    /// 다음에 [`Self::tidy`]를 부를 시각.
    pub fn next(&self) -> Option<u64> {
        self.pen.next(&self.tidying)
    }

    /// 확정한 글과, 아직 바뀔 수 있는 글. 말하기 전부터 있던 글은 뺀다.
    pub fn text(&self) -> (&str, &str) {
        let start = self.sheet.composed.unwrap_or(self.sheet.text.len()).max(self.sheet.given);
        (&self.sheet.text[self.sheet.given..start], &self.sheet.text[start..])
    }

    /// 언어 모델이 정리하기 전의 글 전체. 정리한 것이 없으면 `None`이다.
    pub fn untidied(&self) -> Option<String> {
        let swap = self.typing.untidy()?;
        let (settled, open) = self.text();
        let whole = format!("{settled}{open}");
        whole.strip_suffix(swap.from.as_str()).map(|kept| format!("{kept}{}", swap.to))
    }

    /// 말하고 있는 구간이 없어, 지금의 글을 모두 확정된 것으로 보아도 되는지 여부.
    pub fn is_quiet(&self) -> bool {
        self.pending.is_empty()
    }

    /// 마이크가 꺼지고, 전사와 정리가 모두 끝났는지 여부.
    pub fn is_done(&self) -> bool {
        !self.listening && self.pending.is_empty() && self.asked.is_none() && self.sheet.composed.is_none()
    }
}

fn done<T>(result: Result<T, Infallible>) -> T {
    let Ok(value) = result;
    value
}

/// 이 앱만 쓰는 칸. 커서는 언제나 글의 끝에 있고, 시킨 대로 바로 바뀐다.
#[derive(Debug, Default)]
struct Sheet {
    text: String,
    /// 밑줄 친 글이 시작하는 자리. 끝은 글의 끝이다.
    composed: Option<usize>,
    /// 고른 글.
    chosen: Option<[usize; 2]>,
    /// 말하기 전부터 있던 글의 길이.
    given: usize,
    now: u64,
}

impl Sheet {
    fn put(&mut self, text: &str, composes: bool) {
        let start = self.composed.take().unwrap_or(self.text.len());
        self.text.replace_range(start.., text);
        self.composed = (composes && !text.is_empty()).then_some(start);
    }

    /// 글의 `end`에서 앞으로 UTF-16으로 `units`를 간 자리.
    fn back(&self, end: usize, units: usize) -> usize {
        let mut left = units;
        let taken = self.text[..end].chars().rev().take_while(|c| match left.checked_sub(c.len_utf16()) {
            Some(rest) => {
                left = rest;
                true
            }
            None => false,
        });
        end - taken.map(char::len_utf8).sum::<usize>()
    }

    /// UTF-16으로 센 자리를 바이트로 바꾼다.
    fn at(&self, place: i32) -> Option<usize> {
        let mut units = 0;
        let ends = self.text.char_indices().map(|(at, c)| (at + c.len_utf8(), c.len_utf16() as i32));
        std::iter::once((0, 0)).chain(ends).find_map(|(at, length)| {
            units += length;
            (units == place).then_some(at)
        })
    }
}

impl Line for Sheet {
    type Error = Infallible;

    fn now(&self) -> u64 {
        self.now
    }

    fn before(&mut self, units: usize) -> Result<Option<String>, Infallible> {
        Ok(Some(self.text[self.back(self.text.len(), units)..].to_owned()))
    }

    fn commit(&mut self, text: &str) -> Result<(), Infallible> {
        self.put(text, false);
        Ok(())
    }

    fn compose(&mut self, text: &str) -> Result<(), Infallible> {
        self.put(text, true);
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Infallible> {
        self.composed = None;
        Ok(())
    }

    fn delete(&mut self, units: usize) -> Result<(), Infallible> {
        let end = self.composed.unwrap_or(self.text.len());
        // 말하기 전부터 있던 글은 지우지 않는다.
        let start = self.back(end, units).max(self.given.min(end));
        self.text.replace_range(start..end, "");
        self.composed = self.composed.map(|_| start);
        Ok(())
    }

    fn reach_end(&mut self, _text: &str) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn underline_last_line(&mut self, _text: &str) -> Result<bool, Infallible> {
        Ok(false)
    }

    fn pick_behind(&mut self, _before: &str, _text: &str) -> Result<Option<bool>, Infallible> {
        Ok(None)
    }

    fn underline_behind(&mut self, text: &str) -> Result<bool, Infallible> {
        let there = !text.is_empty() && self.text.ends_with(text);
        if there {
            self.composed = Some(self.text.len() - text.len());
        }
        Ok(there)
    }
}

impl Paper for Sheet {
    type Error = Infallible;

    fn seen(&mut self) -> Result<Option<Seen>, Infallible> {
        let units = |text: &str| text.encode_utf16().count() as i32;
        let [start, end] = self.chosen.unwrap_or([self.text.len(); 2]);
        Ok(Seen::new(&self.text, 0, units(&self.text[..start]), units(&self.text[..end])))
    }

    fn select(&mut self, [start, end]: [i32; 2]) -> Result<(), Infallible> {
        self.chosen = self.at(start).zip(self.at(end)).map(|(start, end)| [start, end]).filter(|[a, b]| a != b);
        Ok(())
    }

    fn commit(&mut self, text: &str) -> Result<(), Infallible> {
        let [start, end] = self.chosen.take().unwrap_or([self.text.len(); 2]);
        self.text.replace_range(start..end, text);
        Ok(())
    }

    fn underline(&mut self, _range: [i32; 2]) -> Result<(), Infallible> {
        Ok(())
    }

    fn begin(&mut self) -> Result<(), Infallible> {
        Ok(())
    }

    fn end(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        state::SegmentState,
        typist::{self, Typist},
    };

    fn segment(id: i32, state: SegmentState, text: &str) -> Segment {
        Segment { id, state, text: text.into(), language: Some("ko".into()), ..Segment::default() }
    }

    fn field() -> Field {
        Field { lines: true, ..Field::default() }
    }

    /// 다듬을 때까지 시각을 옮기며 언어 모델의 답을 준다. 마지막 글을 돌려준다.
    fn finish(page: &mut Page, mut now: u64, answer: impl Fn(&str) -> Option<String>) -> String {
        page.close();
        for _ in 0..50 {
            for ask in page.tidy(now) {
                if let Ask::Tidy { number, text, .. } = ask {
                    let answer = answer(&text).map_or(Answer::Missing, |answer| Answer::check(&text, &answer, true));
                    page.answer(number, answer);
                }
            }
            if page.is_done() && page.next().is_none() {
                break;
            }
            now = page.next().unwrap_or(now + 1).max(now + 1);
        }
        assert!(page.is_done(), "{:?}", page.text());
        page.text().0.to_owned()
    }

    #[test]
    fn segments_are_joined_after_the_text_in_the_box() {
        for tidies in [false, true] {
            let mut page = Page::new("메모:", field(), 0, tidies);
            page.hear(&segment(0, SegmentState::Listening, ""), 1000);
            page.hear(&segment(0, SegmentState::Listening, "내일 모임은"), 1600);
            assert_eq!(page.text(), ("", " 내일 모임은"));
            assert!(!page.is_quiet());
            page.hear(&segment(0, SegmentState::Done, "내일 모임은 세 시예요."), 2200);
            assert!(page.is_quiet());
            page.tidy(2200);
            page.hear(&segment(1, SegmentState::Done, "장소는 도서관이에요."), 5000);
            let text = finish(&mut page, 5100, |_| None);
            assert_eq!(text, " 내일 모임은 세 시예요. 장소는 도서관이에요.", "tidies: {tidies}");
        }
    }

    #[test]
    fn the_language_model_arranges_the_whole_text() {
        let said = "준비할 것은 의자 여덟 개랑 물 스무 병이랑 이름표 서른 장이에요.";
        let list = "준비할 것은\n- 의자 여덟 개\n- 물 스무 병\n- 이름표 서른 장";
        let mut page = Page::new("", field(), 3, true);
        page.hear(&segment(3, SegmentState::Done, said), 1000);
        let asked = std::cell::Cell::new(0);
        let text = finish(&mut page, 1100, |text| {
            asked.set(asked.get() + 1);
            (text == said).then(|| list.to_owned())
        });
        assert!(asked.get() > 0);
        assert_eq!(text, list);
        assert_eq!(page.untidied().as_deref(), Some(said));
        // 확인하지 못한 답은 칸에 넣지 않는다.
        let mut page = Page::new("", field(), 0, true);
        page.hear(&segment(0, SegmentState::Done, said), 1000);
        assert_eq!(finish(&mut page, 1100, |_| Some("전혀 다른 글입니다.".into())), said);
        assert_eq!(page.untidied(), None);
    }

    #[test]
    fn noise_leaves_nothing() {
        let mut page = Page::new("앞의 글", field(), 0, true);
        page.hear(&segment(0, SegmentState::Listening, ""), 1000);
        page.drop(0, 1500);
        assert_eq!(finish(&mut page, 1600, |_| None), "");
    }

    #[test]
    fn segments_of_the_last_dictation_are_ignored() {
        let mut page = Page::new("", field(), 5, false);
        page.hear(&segment(4, SegmentState::Done, "앞에 한 말."), 1000);
        page.hear(&segment(5, SegmentState::Done, "이번에 한 말."), 1100);
        assert_eq!(finish(&mut page, 1200, |_| None), "이번에 한 말.");
    }

    /// 메모리의 글이 어떻게 바뀌어도, 다른 앱의 칸에는 마지막에 같은 글이 있고 앞의 글은 그대로다.
    #[test]
    fn the_box_of_the_other_app_ends_with_the_same_text() {
        const BEFORE: &str = "먼저 적은 글.";
        let mut page = Page::new(BEFORE, field(), 0, true);
        let (mut typist, mut there) = (Typist::default(), BEFORE.to_owned());
        let apply = |typist: &mut Typist, step: typist::Step, there: &mut String| {
            typist.wrote(&step);
            if let typist::Step::Write { over, text } = step {
                let kept = there.strip_suffix(&over).expect("the replaced text is there").len();
                there.truncate(kept);
                there.push_str(&text);
            }
            assert!(there.starts_with(BEFORE));
        };
        let heard = [
            (0, SegmentState::Listening, "음 내일"),
            (0, SegmentState::Listening, "음 내일 모임은"),
            (0, SegmentState::Listening, "음 내일 모임은 세 시"),
            (0, SegmentState::Done, "내일 모임은 3시로 옮겼어요."),
            (1, SegmentState::Listening, "장소는"),
            (1, SegmentState::Listening, "장소는 도서관"),
            (1, SegmentState::Done, "장소는 도서관이고, 자료를 가져오면 돼요."),
        ];
        let mut now = 1000;
        for (id, state, text) in heard {
            now += 600;
            page.hear(&segment(id, state, text), now);
            page.tidy(now);
            let (settled, open) = page.text();
            let before = there.clone();
            let field = typist::Field::Before(&before);
            let step = match page.is_quiet() {
                true => typist.settle(&format!("{settled}{open}"), field),
                false => typist.hear(settled, open, field),
            };
            apply(&mut typist, step, &mut there);
        }
        let text = finish(&mut page, now + 100, |_| None);
        let before = there.clone();
        let step = typist.settle(&text, typist::Field::Before(&before));
        apply(&mut typist, step, &mut there);
        assert_eq!(there, format!("{BEFORE} 내일 모임은 3시로 옮겼어요. 장소는 도서관이고, 자료를 가져오면 돼요."));
    }
}
