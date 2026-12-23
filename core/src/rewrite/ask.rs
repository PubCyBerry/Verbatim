//! 글자를 찾아 바꾸는 것으로 할 수 없는 지시를 언어 모델에 맡긴다.
//!
//! [`ask`]로 모델에 넘길 대화를 만들고, 모델의 답을 [`Ask::answer`]에 넘겨 넣을 글과 바뀐 곳을 받는다. 모델은 부르는 쪽이 실행한다.

use super::{
    change::Change,
    check::{Refusal, Verdict, judge},
    diff::diff,
    mask::{Masked, Shape, mask},
    prompt::Writer,
};

/// 모델과 생각의 설정이 같으면 늘 같은 앞부분. 묻기 전에 미리 읽어 둘 수 있다.
pub fn opening(writer: Writer, think: bool) -> Vec<Message> {
    let prompt = writer.prompt();
    let shown = think && writer.shows_thoughts();
    let system = format!("{}{}", prompt.system, if think { prompt.thinking } else { "" });
    let mut messages = vec![Message { role: Role::System, thought: "", text: system }];
    for shot in prompt.shots {
        messages.extend(exchange(shot.target, shot.said, if shown { shot.thought } else { "" }, shot.result));
    }
    messages
}

/// 지시 하나와 그 답.
fn exchange(target: &str, said: &str, thought: &'static str, result: &str) -> [Message; 2] {
    let user = Message { role: Role::User, thought: "", text: shape(target, said) };
    [user, Message { role: Role::Assistant, thought, text: result.to_owned() }]
}

/// 고칠 글의 가장 긴 길이(글자).
pub const LONGEST: usize = 500;

/// 함께 넘기는 앞의 지시의 수. 둘 이상일 때의 품질은 재지 않았다.
const TURNS: usize = 1;

/// 생각에 쓸 수 있는 토큰의 수.
pub const THOUGHT: usize = 1024;

/// 말로 시킨 고침 한 번.
#[derive(Clone, Copy, Debug)]
pub struct Order<'a> {
    pub target: &'a str,
    pub said: &'a str,
    /// 이 글을 앞서 고친 것. 오래된 것부터 차례로. 그 뒤에 글이 달라졌으면 쓰지 않는다.
    pub before: &'a [Turn],
    /// 사전의 단어.
    pub dictionary: &'a [String],
    pub writer: Writer,
    /// 모델이 답하기 전에 생각하게 할지 여부.
    pub think: bool,
    /// 숫자, 때, 주소, 사전의 단어를 표시로 가리고 넘길지 여부. 가렸을 때의 품질은 아직 재지 않았다.
    pub masks: bool,
}

/// 앞의 지시 하나와 그 결과.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub target: String,
    pub said: String,
    /// 입력란에 넣은 글.
    pub result: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    /// [`Role::Assistant`]가 답하기 전에 한 생각. 없으면 비어 있다.
    pub thought: &'static str,
    pub text: String,
}

/// 모델에 넘길 것. 답을 받을 때까지 갖고 있는다.
#[derive(Clone, Debug)]
pub struct Ask {
    /// 시스템의 말, 예시, 앞의 지시, 이번 지시의 순서다. 마지막은 언제나 [`Role::User`]다.
    pub messages: Vec<Message>,
    /// 앞에서부터 이만큼은 모델과 생각의 설정이 같으면 늘 같다. 모델이 미리 읽어 둘 수 있다.
    pub fixed: usize,
    /// 생각에 쓸 수 있는 토큰의 수. `None`이면 생각하지 않고 답한다.
    pub thought: Option<usize>,
    target: String,
    said: String,
    dictionary: Vec<String>,
    masked: Option<Masked>,
}

/// 모델에 맡길 수 없는 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// 고칠 글이나 지시가 비어 있다.
    Empty,
    /// 고칠 글이 [`LONGEST`]보다 길다. 값은 글자의 수다.
    TooLong(usize),
}

/// 모델의 답.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// 고친 글과 바뀐 곳. 막은 답도 들어 있어 사용자에게 보여 줄 수 있다. 바뀐 곳이 없으면 모델이 글을 그대로 둔 것이다.
    pub change: Change,
    /// 그대로 넣지 않고 사용자에게 물어야 하면 그 까닭.
    pub refused: Option<Refusal>,
    /// 넣되 사용자에게 알려야 하는 것. `refused`가 있으면 비어 있다.
    pub noted: Option<Refusal>,
}

pub fn ask(order: Order) -> Result<Ask, Unfit> {
    let Order { target, said, before, dictionary, writer, think, masks } = order;
    let (text, said) = (target.trim(), said.trim());
    let length = text.chars().count();
    if text.is_empty() || said.is_empty() {
        return Err(Unfit::Empty);
    }
    if length > LONGEST {
        return Err(Unfit::TooLong(length));
    }
    let mut messages = opening(writer, think);
    let fixed = messages.len();
    let masked = masks.then(|| mask(said, text, dictionary, Shape::default())).filter(|masked| !masked.is_empty());
    let turns = linked(before, text);
    // 표시의 번호는 이번 글에서만 뜻이 있어 앞의 글과 섞어 쓸 수 없다.
    if masked.is_none() {
        let before =
            turns.iter().flat_map(|turn| exchange(turn.target.trim(), turn.said.trim(), "", turn.result.trim()));
        messages.extend(before);
    }
    let hidden = masked.as_ref().map_or(text, |masked| &masked.text);
    messages.push(Message { role: Role::User, thought: "", text: shape(hidden, &told(writer, text, said)) });
    Ok(Ask {
        messages,
        fixed,
        thought: think.then_some(THOUGHT),
        target: target.to_owned(),
        said: said.to_owned(),
        dictionary: dictionary.to_vec(),
        masked,
    })
}

impl Ask {
    /// 앞의 지시를 뺀 것. 넘긴 앞의 지시가 없으면 `None`.
    pub fn alone(&self) -> Option<Self> {
        let last = self.messages.len() - 1;
        (last > self.fixed).then(|| {
            let mut alone = self.clone();
            alone.messages.drain(self.fixed..last);
            alone
        })
    }

    /// 모델에 넘긴 고칠 글. 모델의 답은 대개 이 글과 비슷하다.
    pub fn source(&self) -> &str {
        self.masked.as_ref().map_or(self.target.trim(), |masked| &masked.text)
    }

    /// 모델의 답을 확인한다. `text`는 생각을 뺀 답이다.
    pub fn answer(&self, text: &str) -> Answer {
        let source = self.target.trim();
        let answer = unstopped(tidy(text, source), source, &self.said);
        let (answer, broken) = match self.masked.as_ref().map(|masked| masked.restore(answer)) {
            Some(Ok(restored)) => (restored, None),
            // 되돌리지 못한 답은 표시가 남은 채로 보여 준다.
            Some(Err(refusal)) => (answer.to_owned(), Some(refusal)),
            None => (answer.to_owned(), None),
        };
        let Verdict { refused, noted } = match broken {
            Some(refusal) => Verdict { refused: Some(refusal), noted: None },
            None => judge(&self.said, source, &answer, &self.dictionary),
        };
        // 글의 앞뒤에 있던 공백과 줄바꿈은 모델에 넘기지 않았으므로 되돌려 놓는다.
        let start = self.target.len() - self.target.trim_start().len();
        let (head, tail) = (&self.target[..start], &self.target[start + source.len()..]);
        Answer { change: diff(&self.target, format!("{head}{answer}{tail}")), refused, noted }
    }
}

/// 모델에 넘길 지시. 확인할 때는 사용자가 말한 지시를 그대로 쓴다.
fn told(writer: Writer, target: &str, said: &str) -> String {
    let has = |list: &[&str]| list.iter().any(|word| said.contains(word));
    let shortens = has(&["짧", "줄여", "줄이", "핵심", "요약", "간단", "간결"]);
    // 말투나 형식을 말한 지시는 그대로 둔다.
    #[rustfmt::skip]
    let styled = has(&[
        "말투", "공손", "존댓", "반말", "높임", "정중", "격식", "친근", "친구", "부드럽", "단호", "메모", "보고", "목록", "표로", "제목", "영어", "번역",
        "님", "한테", "에게", "처럼",
    ]);
    if !writer.needs_tone() || !shortens || styled || !is_casual(target) {
        return said.to_owned();
    }
    format!("{}. 반말로 써 줘", said.trim_end_matches(['.', '!', ' ']))
}

/// 반말로만 쓴 글인지 여부. "했다"처럼 누구에게 하는 말인지 알 수 없는 글은 아니다.
fn is_casual(text: &str) -> bool {
    const POLITE: [&str; 5] = ["요", "니다", "니까", "시오", "죠"];
    const CASUAL: [char; 22] = [
        '어', '아', '야', '해', '지', '자', '게', '래', '대', '네', '줘', '와', '봐', '워', '냐', '니', '까', '돼',
        '데', '걸', '마', '라',
    ];
    let sentences = text.split_inclusive(['.', '!', '?', '\n']);
    let ends =
        sentences.map(|line| line.trim_end_matches(|c: char| !c.is_alphanumeric())).filter(|line| !line.is_empty());
    let ends: Vec<&str> = ends.collect();
    let polite = |end: &&str| POLITE.iter().any(|tail| end.ends_with(tail));
    !ends.iter().any(polite) && ends.iter().any(|end| end.ends_with(CASUAL))
}

fn shape(target: &str, said: &str) -> String {
    format!("글: {target}\n지시: {said}")
}

/// `before`에서 지금의 글 `target`까지 이어지는 마지막 [`TURNS`]개. 사이에 사용자가 글을 바꿨으면 그 앞은 이어지지 않는다.
fn linked<'a>(before: &'a [Turn], target: &str) -> &'a [Turn] {
    let mut from = before.len();
    let mut next = target;
    while from > 0 && before.len() - from < TURNS && before[from - 1].result.trim() == next {
        from -= 1;
        next = before[from].target.trim();
    }
    &before[from..]
}

/// 고칠 글의 끝에 없던 마침표를 뺀 것. 대화 앱의 글은 마침표로 끝나지 않는다. 지시가 부호를 말했으면 그대로 둔다.
fn unstopped<'a>(answer: &'a str, source: &str, said: &str) -> &'a str {
    let asked = ["마침표", "부호", "온점"].iter().any(|word| said.contains(word));
    let bare = source.ends_with(char::is_alphanumeric);
    // "..."은 마침표가 아니다.
    answer.strip_suffix('.').filter(|rest| bare && !asked && rest.ends_with(char::is_alphanumeric)).unwrap_or(answer)
}

/// 답을 감싼 따옴표와, 글 앞에 붙인 이름을 뺀 것. 고칠 글에도 있던 것은 두며, 나머지 군말은 [`judge`]가 막는다.
fn tidy<'a>(answer: &'a str, source: &str) -> &'a str {
    let mut answer = answer.trim();
    for label in ["고친 글:", "글:", "답:", "Text:"] {
        if !source.starts_with(label) {
            answer = answer.strip_prefix(label).map_or(answer, str::trim_start);
        }
    }
    for (open, close) in [('"', '"'), ('“', '”'), ('\'', '\''), ('‘', '’')] {
        let inner = answer.strip_prefix(open).and_then(|rest| rest.strip_suffix(close));
        // "네"와 "아니요"처럼 따옴표가 둘 있는 글은 감싼 것이 아니다.
        if let Some(inner) = inner.filter(|inner| !source.starts_with(open) && !inner.contains([open, close])) {
            return inner.trim();
        }
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEET: &str = "내일 세 시에 회의실에서 봐. 자료는 내가 가져갈게.";

    fn order<'a>(target: &'a str, said: &'a str) -> Order<'a> {
        Order { target, said, before: &[], dictionary: &[], writer: Writer::Lfm3, think: true, masks: false }
    }

    fn turn(target: &str, said: &str, result: &str) -> Turn {
        Turn { target: target.to_owned(), said: said.to_owned(), result: result.to_owned() }
    }

    fn last(ask: &Ask) -> &str {
        &ask.messages.last().unwrap().text
    }

    #[test]
    fn the_talk_starts_the_same_and_ends_with_the_order() {
        for writer in Writer::ALL {
            let one = ask(Order { writer, ..order(MEET, "더 공손하게") }).unwrap();
            let other = ask(Order { writer, ..order("우유 두 개 사 오세요.", " 짧게 ") }).unwrap();
            assert_eq!(one.messages[..one.fixed], other.messages[..other.fixed]);
            // 미리 읽어 두는 것과 다르면 물을 때 처음부터 다시 읽는다.
            assert_eq!(one.messages[..one.fixed], opening(writer, true));
            assert_eq!(one.messages.len(), one.fixed + 1);
            assert_eq!(last(&one), format!("글: {MEET}\n지시: 더 공손하게"));
            assert_eq!(last(&other), "글: 우유 두 개 사 오세요.\n지시: 짧게");
            let roles = one.messages.iter().map(|message| message.role).collect::<Vec<_>>();
            assert_eq!(roles[0], Role::System);
            assert!(roles[1..].chunks(2).all(|pair| pair[0] == Role::User && pair.get(1) != Some(&Role::User)));
        }
    }

    #[test]
    fn the_model_is_told_to_think_only_when_it_may() {
        let on = ask(order(MEET, "짧게")).unwrap();
        let off = ask(Order { think: false, ..order(MEET, "짧게") }).unwrap();
        assert_eq!((on.thought, off.thought), (Some(THOUGHT), None));
        assert!(on.messages[0].text.contains("Think briefly"));
        assert!(!off.messages[0].text.contains("Think"));
        // 예시의 생각도 켰을 때만 보여 준다.
        let shown = |writer, think| {
            let ask = ask(Order { writer, think, ..order(MEET, "짧게") }).unwrap();
            ask.messages.iter().filter(|message| !message.thought.is_empty()).count()
        };
        assert_eq!((shown(Writer::Lfm3, true), shown(Writer::Lfm3, false)), (5, 0));
        assert_eq!(shown(Writer::Gemma4, true), 0);
    }

    #[test]
    fn examples_pass_the_check() {
        for writer in Writer::ALL {
            for shot in writer.prompt().shots {
                let answer = ask(order(shot.target, shot.said)).unwrap().answer(shot.result);
                assert_eq!((answer.change.text.as_str(), answer.refused), (shot.result, None));
            }
        }
    }

    #[test]
    fn earlier_orders_are_told_while_the_text_is_the_same() {
        let turns = [turn("가", "하나", "나"), turn("나", "둘", "다"), turn("다", "셋", "라 ")];
        let told = |target: &str| {
            let ask = ask(Order { before: &turns, ..order(target, "짧게") }).unwrap();
            ask.messages[ask.fixed..].iter().map(|message| message.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(told("라"), ["글: 다\n지시: 셋", "라", "글: 라\n지시: 짧게"]);
        let with = ask(Order { before: &turns, ..order("라", "짧게") }).unwrap();
        let alone = with.alone().unwrap();
        assert_eq!(alone.messages, ask(order("라", "짧게")).unwrap().messages);
        assert!(alone.alone().is_none());
        // 사용자가 글을 손으로 바꿨다.
        assert_eq!(told("라마"), ["글: 라마\n지시: 짧게"]);
    }

    #[test]
    fn a_casual_text_stays_casual_when_it_is_shortened() {
        let told = |writer, target: &str, said: &str| {
            let ask = ask(Order { writer, think: false, ..order(target, said) }).unwrap();
            last(&ask).rsplit_once("지시: ").unwrap().1.to_owned()
        };
        let gemma = |target: &str, said: &str| told(Writer::Gemma4, target, said);
        assert_eq!(gemma("오늘 좀 늦어. 먼저 먹고 있어.", "짧게 줄여 줘."), "짧게 줄여 줘. 반말로 써 줘");
        assert_eq!(gemma("내일 와 줄래?", "핵심만"), "핵심만. 반말로 써 줘");
        for (target, said) in [
            ("오늘 좀 늦어요. 먼저 드세요.", "짧게 줄여 줘"),
            ("오늘 좀 늦어. 먼저 드세요.", "짧게 줄여 줘"),
            ("오늘은 비가 왔다.", "짧게 줄여 줘"),
            ("오늘 좀 늦어.", "짧고 공손하게"),
            ("오늘 좀 늦어.", "메모로 짧게"),
            ("오늘 좀 늦어.", "맞춤법 고쳐 줘"),
        ] {
            assert_eq!(gemma(target, said), said);
        }
        assert_eq!(told(Writer::Lfm3, "오늘 좀 늦어.", "짧게"), "짧게");
        // 확인은 사용자가 말한 지시로 한다.
        let ask = ask(Order { writer: Writer::Gemma4, ..order("어제 3만 원 썼어. 내일 봐.", "짧게") }).unwrap();
        assert_eq!(ask.answer("내일 봐.").noted, Some(Refusal::Dropped("3만 원".to_owned())));
    }

    #[test]
    fn long_or_empty_texts_are_not_asked() {
        let fault = |target: &str, said: &str| ask(order(target, said)).err();
        assert_eq!(fault("  \n", "짧게"), Some(Unfit::Empty));
        assert_eq!(fault(MEET, " "), Some(Unfit::Empty));
        assert_eq!(fault(&"가".repeat(LONGEST), "짧게"), None);
        assert_eq!(fault(&"가".repeat(LONGEST + 1), "짧게"), Some(Unfit::TooLong(LONGEST + 1)));
    }

    #[test]
    fn a_blocked_answer_can_still_be_seen() {
        let ask = ask(order(MEET, "더 공손하게")).unwrap();
        let good = "내일 세 시에 회의실에서 뵙겠습니다. 자료는 제가 가져가겠습니다.";
        assert_eq!(ask.answer(good).refused, None);
        assert_eq!(ask.answer(good).change.text, good);
        let wrong = "내일 세 시에 회의실에서 뵙겠습니다. 자료는 가져가지 않겠습니다.";
        let answer = ask.answer(wrong);
        assert_eq!((answer.refused, answer.noted), (Some(Refusal::Negation), None));
        assert_eq!(answer.change.text, wrong);
        assert!(!answer.change.parts.is_empty());
        let answer = ask.answer("내일 네 시에 회의실에서 뵙겠습니다. 자료는 제가 가져가겠습니다.");
        assert!(matches!(answer.refused, Some(Refusal::Value(_))), "{:?}", answer.refused);
        assert_eq!(ask.answer("").refused, Some(Refusal::Empty));
    }

    #[test]
    fn what_was_left_out_while_shortening_is_told() {
        let ask = ask(order("어제 3만 원 내고 표를 두 장 샀어. 공연은 금요일이야.", "짧게")).unwrap();
        let answer = ask.answer("표 두 장 샀어. 공연은 금요일이야.");
        assert_eq!((answer.refused, answer.noted), (None, Some(Refusal::Dropped("3만 원".to_owned()))));
        assert_eq!(answer.change.text, "표 두 장 샀어. 공연은 금요일이야.");
    }

    #[test]
    fn wrapping_is_taken_off_and_spaces_around_the_text_stay() {
        let ask = ask(order("\n내일 봐. ", "더 공손하게")).unwrap();
        for answer in [
            "내일 뵙겠습니다.",
            " \"내일 뵙겠습니다.\"\n",
            "고친 글: 내일 뵙겠습니다.",
            "글: “내일 뵙겠습니다.”",
            "Text: 내일 뵙겠습니다.",
        ] {
            let answer = ask.answer(answer);
            assert_eq!((answer.change.text.as_str(), answer.refused), ("\n내일 뵙겠습니다. ", None));
        }
        assert_eq!(tidy("\"네\"와 \"아니요\"", "네와 아니요"), "\"네\"와 \"아니요\"");
        assert_eq!(tidy("\"네\"", "\"응\""), "\"네\"");
        assert!(ask.answer("내일 봐.").change.parts.is_empty());
    }

    #[test]
    fn a_full_stop_is_not_added_to_a_text_without_one() {
        let text = |target: &str, said: &str, answer: &str| {
            let Answer { change, refused, .. } = ask(order(target, said)).unwrap().answer(answer);
            assert_eq!(refused, None);
            assert!(change.parts.iter().all(|part| part.now.end <= change.text.len()));
            (change.text, change.parts.len())
        };
        let same = |text: &str| (text.to_owned(), 0);
        assert_eq!(text("내일 3시에 봐", "맞춤법 고쳐 줘", "내일 3시에 봐."), same("내일 3시에 봐"));
        assert_eq!(
            text("알겠어. 내일 봐", "더 공손하게", "알겠습니다. 내일 뵙겠습니다."),
            ("알겠습니다. 내일 뵙겠습니다".to_owned(), 2)
        );
        assert_eq!(text("내일 봐.", "더 공손하게", "내일 뵙겠습니다.").0, "내일 뵙겠습니다.");
        assert_eq!(text("내일 봐", "마침표 찍어 줘", "내일 봐.").0, "내일 봐.");
        assert_eq!(text("내일 봐", "아쉬운 느낌으로", "내일 봐...").0, "내일 봐...");
    }

    #[test]
    fn values_can_be_hidden_from_the_model() {
        let names = ["지수".to_owned()];
        let turns = [turn("지수가 내일 봐.", "짧게", MEET)];
        let hidden = |masks| {
            ask(Order {
                masks,
                dictionary: &names,
                before: &turns,
                ..order("지수가 내일 세 시에 온대.", "더 공손하게")
            })
        };
        assert_eq!(last(&hidden(false).unwrap()), "글: 지수가 내일 세 시에 온대.\n지시: 더 공손하게");
        let ask = hidden(true).unwrap();
        assert_eq!(last(&ask), "글: [1]가 [2]에 온대.\n지시: 더 공손하게");
        let answer = ask.answer("[1]이 [2]에 온다고 합니다.");
        assert_eq!((answer.change.text.as_str(), answer.refused), ("지수가 내일 세 시에 온다고 합니다.", None));
        // "두 번째"의 "두"를 가리면 모델이 뜻을 알 수 없다.
        let second =
            super::ask(Order { masks: true, ..order("두 번째 안이 세 번째보다 좋아.", "정중하게") }).unwrap();
        assert_eq!(last(&second), "글: 두 번째 안이 세 번째보다 좋아.\n지시: 정중하게");
        let broken = ask.answer("[1]이 온다고 합니다.");
        assert!(broken.refused.is_some());
        assert_eq!(broken.change.text, "[1]이 온다고 합니다.");
    }
}
