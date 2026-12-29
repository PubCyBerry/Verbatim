//! 글자를 찾아 바꾸는 것으로 할 수 없는 지시를 언어 모델에 맡긴다.
//!
//! [`ask`]로 모델에 넘길 대화를 만들고, 모델의 답을 [`Ask::answer`]에 넘겨 넣을 글과 바뀐 곳을 받는다. 모델은 부르는 쪽이 실행한다.

use super::{
    change::Change,
    check::{Refusal, Verdict, judge, translates, without_request},
    diff::diff,
    mask::{Masked, Shape, mask},
    prompt::{CASUAL_FIRST, Writer},
    relay::{echoed, plainly, relayed},
    tone::{self, Manner, manner},
    tongue::tongue,
    wish::plainer,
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
    writer: Writer,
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
    /// 고칠 글의 뒤에 넣지 않은 마침표.
    stop: Option<char>,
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
    /// 고친 글과 바뀐 곳. 바뀐 곳이 없으면 모델이 글을 그대로 둔 것이다.
    pub change: Change,
    /// 답을 글로 볼 수 없어 넣지 않으면 그 까닭.
    pub refused: Option<Refusal>,
    /// 넣고 사용자에게 알려야 하는 것. `refused`가 있으면 비어 있다.
    pub noted: Option<Refusal>,
}

impl Answer {
    fn is_doubtful(&self) -> bool {
        Verdict { refused: self.refused.clone(), noted: self.noted.clone() }.doubt().is_some()
    }
}

pub fn ask(order: Order) -> Result<Ask, Unfit> {
    let Order { target, said, before, dictionary, writer, think, masks } = order;
    let (text, said) = (bare(target).1, said.trim());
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
            turns.iter().flat_map(|turn| exchange(bare(&turn.target).1, turn.said.trim(), "", bare(&turn.result).1));
        messages.extend(before);
    }
    let hidden = masked.as_ref().map_or(text, |masked| &masked.text);
    messages.push(Message { role: Role::User, thought: "", text: shape(hidden, &told(writer, text, said, None)) });
    Ok(Ask {
        writer,
        messages,
        fixed,
        thought: think.then_some(THOUGHT),
        target: target.to_owned(),
        said: said.to_owned(),
        dictionary: dictionary.to_vec(),
        masked,
        stop: None,
    })
}

impl Ask {
    /// 고칠 글의 뒤에 넣지 않은 마침표가 있다. 그것이 없으면 말한 것이 물음으로 바뀌었는지 알 수 없다.
    pub fn with_stop(self, stop: Option<char>) -> Self {
        Self { stop, ..self }
    }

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
        self.masked.as_ref().map_or(bare(&self.target).1, |masked| &masked.text)
    }

    /// 답 `first`의 문장이 시킨 것보다 많거나, 시키지 않았는데 말투가 달라졌거나, "~고 해 줘"라는 지시를 그대로 적었으면 한 번 더 물을 것. 두 답 가운데 쓸 것은
    /// [`better`](Self::better)가 고른다.
    ///
    /// 처음부터 덧붙이면 마침표만 지우거나 말투가 바뀌는 답이 있어, 처음에 틀렸을 때만 덧붙인다.
    pub fn again(&self, first: &str) -> Option<Self> {
        let text = bare(&self.target).1;
        if self.writer.asks_again() && self.echoes(first) {
            let order = plainly(relayed(&self.said)?);
            return Some(self.asking(told(self.writer, text, &order, None)));
        }
        let lost = self.lost(first);
        // 생각하는 답은 오래 걸려 다시 묻지 않는다. 처음부터 붙인 지시는 다시 물어도 같은 답이 온다.
        if lost == Some(Manner::Casual) && self.writer.needs_casual_first() && self.thought.is_none() {
            let order = format!("{CASUAL_FIRST} {}", self.said);
            let new = !self.messages.last().is_some_and(|message| message.text.contains(CASUAL_FIRST));
            return new.then(|| self.asking(order));
        }
        if let Some(manner) = lost.filter(|_| self.writer.asks_again()) {
            return Some(self.asking(told(self.writer, text, &self.said, Some(manner.plea()))));
        }
        // 나누라는 지시에 문장을 이으라고 덧붙이면 거꾸로 시키는 것이다.
        let splits = ["나눠", "나누", "쪼개"].iter().any(|word| self.said.contains(word));
        let wanted = wanted_sentences(&self.said).filter(|_| self.writer.asks_again() && !splits)?;
        if sentences(first).count() <= wanted {
            return None;
        }
        let more = match wanted {
            1 => "문장을 나누지 말고 '~고', '~는데'로 이어서 하나로 써 줘".to_owned(),
            2 => "앞의 문장들을 '~고', '~는데'로 이어서 문장이 두 개만 남게 해 줘".to_owned(),
            _ => format!("앞의 문장들을 '~고', '~는데'로 이어서 문장이 {wanted}개만 남게 해 줘"),
        };
        Some(self.asking(told(self.writer, text, &self.said, Some(&more))))
    }

    /// 마지막 지시만 `order`로 바꾼 것. 답은 처음의 지시로 확인한다.
    fn asking(&self, order: String) -> Self {
        let mut ask = self.clone();
        ask.messages.pop();
        ask.messages.push(Message { role: Role::User, thought: "", text: shape(self.source(), &order) });
        ask
    }

    /// 답에서 잃은 원래 글의 말투. 그대로이거나 달라져도 되면 `None`.
    fn lost(&self, answer: &str) -> Option<Manner> {
        kept(bare(&self.target).1, &self.said).filter(|manner| manner.is_lost(answer))
    }

    fn echoes(&self, answer: &str) -> bool {
        echoed(&self.said, self.source(), answer).is_some()
    }

    /// 처음의 답과 다시 물은 답 가운데 쓸 것. 다시 물은 답은 의심스러운 데가 없고, 처음에 틀린 것이 맞을 때만 쓴다.
    pub fn better<'a>(&self, first: &'a str, second: &'a str) -> &'a str {
        let answer = self.answer(second);
        let change = &answer.change;
        let right = if self.echoes(first) {
            // 그대로 적은 답은 넣지 않으므로 고르지 않는다. 전할 말을 빼고 글만 돌려준 답이 있다.
            !change.parts.is_empty()
        } else if self.lost(first).is_some() {
            self.lost(second).is_none()
        } else {
            Some(sentences(&change.text).count()) == wanted_sentences(&self.said)
        };
        if right && !answer.is_doubtful() { second } else { first }
    }

    /// 한 번 더 물어서 받은 답을 확인한다.
    ///
    /// 전할 말을 다시 물을 때는 원래 글을 남기라고 한다. 남지 않은 문장이 있으면 뜻이 바뀌었을 수 있어 알린다.
    pub fn answer_again(&self, text: &str) -> Answer {
        let mut answer = self.answer(text);
        if relayed(&self.said).is_some() && answer.refused.is_none() && answer.noted.is_none() {
            // 문장 부호와 띄어쓰기만 다른 것은 남은 것이다.
            let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
            let now = letters(&answer.change.text);
            let gone = sentences(bare(&self.target).1).find(|sentence| !now.contains(&letters(sentence)));
            answer.noted = gone.map(|gone| Refusal::Dropped(gone.trim_end_matches(['.', '!', '?']).to_owned()));
        }
        answer
    }

    /// 모델의 답을 확인한다. `text`는 생각을 뺀 답이다.
    pub fn answer(&self, text: &str) -> Answer {
        let (head, source, tail) = bare(&self.target);
        let answer = unstopped(tidy(text, source, &self.said), source, &self.said);
        let (answer, broken) = match self.masked.as_ref().map(|masked| masked.restore(answer)) {
            Some(Ok(restored)) => (restored, None),
            // 되돌리지 못한 답에는 표시가 남아 있어 넣을 수 없다.
            Some(Err(refusal)) => (answer.to_owned(), Some(refusal)),
            None => (answer.to_owned(), None),
        };
        let Verdict { refused, noted } = match broken {
            Some(refusal) => Verdict { refused: Some(refusal), noted: None },
            None => {
                let ended = self.stop.map_or(source.to_owned(), |stop| format!("{source}{stop}"));
                judge(&self.said, &ended, &answer, &self.dictionary)
            }
        };
        // "전해 주세요"처럼 말끝만 바꿔 적으면 지시와 글자가 달라 [`judge`]가 놓친다.
        let refused = refused.or_else(|| echoed(&self.said, source, &answer).map(Refusal::Chatter));
        let noted = noted.filter(|_| refused.is_none());
        // 섞어 쓴 말투는 어느 문장이 어떻게 바뀌었는지 가리기 어려워 알리기만 한다. 다시 묻지 않는 모델은 말투를 자주 바꾸므로, 넣지 않으면
        // 고칠 수 있는 글이 거의 없다.
        let (refused, noted) = match self.lost(&answer).filter(|_| refused.is_none()) {
            Some(manner) if manner != Manner::Mixed && self.writer.asks_again() => (Some(Refusal::Tone), None),
            Some(_) => (None, noted.or(Some(Refusal::Tone))),
            None => (refused, noted),
        };
        let count = sentences(&answer).count();
        let wrong = wanted_sentences(&self.said).is_some_and(|wanted| wanted != count);
        let noted = noted.or_else(|| (wrong && refused.is_none()).then_some(Refusal::Sentences(count)));
        // 모델에 넘기지 않은 앞뒤를 되돌려 놓는다. 없으면 앞 문장과 붙는다.
        Answer { change: diff(&self.target, format!("{head}{answer}{tail}")), refused, noted }
    }
}

/// 모델에 넘길 지시. 확인할 때는 사용자가 말한 지시를 그대로 쓴다.
fn told(writer: Writer, target: &str, said: &str, more: Option<&str>) -> String {
    let tail = if let Some(language) = tongue(target).filter(|_| !translates(said, target)) {
        // 지시문이 우리말 글을 고치라고 하므로, 말하지 않으면 다른 언어의 글을 우리말로 바꾼다. 언어의 이름을 말해야 듣는다.
        Some(format!("Keep it in {language}"))
    } else if !writer.needs_tone() {
        None
    } else if target.contains('\n') && only_tone(said) {
        // 말투를 바꾸면서 여러 줄을 한 줄로 잇는다.
        Some("줄바꿈은 그대로 둬".to_owned())
    } else {
        kept(target, said)
            .filter(|_| only_rewords(said) || plainer(said).is_some_and(|told| !told.contains("이메일")))
            .filter(|_| more.is_none_or(|more| !more.contains("반말")))
            .and_then(Manner::hint)
            .map(str::to_owned)
    };
    let plainer = plainer(said);
    // "이메일로 써 줘"는 받을 사람에게 맞는 말투로 쓴다. 내용을 바꾸는 지시에는 답의 말투가 달라졌을 때만 붙인다.
    let casual = writer.needs_casual_first() && only_rewords(said) && kept(target, said) == Some(Manner::Casual);
    let said = plainer.as_deref().unwrap_or(said);
    let first;
    let said = if casual {
        first = format!("{CASUAL_FIRST} {said}");
        &first
    } else {
        said
    };
    if more.is_none() && tail.is_none() {
        return said.to_owned();
    }
    let parts = [Some(said.trim_end_matches(['.', '!', ' '])), more, tail.as_deref()];
    parts.into_iter().flatten().collect::<Vec<_>>().join(". ")
}

/// 말투를 바꾸라고만 한 지시인지 여부. 줄이거나 빼라는 말도 있으면 줄바꿈이 달라져도 된다.
fn only_tone(said: &str) -> bool {
    let said = without_request(said);
    let has = |list: &[&str]| list.iter().any(|word| said.contains(word));
    #[rustfmt::skip]
    let tone = has(&[
        "말투", "공손", "존댓", "반말", "높임", "정중", "격식", "친근", "친구", "부드럽", "단호", "다정", "차분", "예의", "상냥", "따뜻", "겸손", "편하게", "말하듯",
    ]);
    #[rustfmt::skip]
    let shape = has(&[
        "짧", "줄", "핵심", "요약", "간단", "간결", "문장", "목록", "표로", "빼", "지워", "없애", "삭제", "넣", "추가", "붙", "합쳐", "이어", "나눠", "정리", "번역",
    ]);
    tone && !shape
}

/// 글 전체를 줄이거나 다듬으라는 말뿐인 지시인지 여부. 받을 사람이나 말투, 형식, 글의 내용을 말했으면 아니다. "금액은 빼 줘"에 말투를 덧붙이면
/// 금액이 아닌 것을 빼는 일이 있다.
fn only_rewords(said: &str) -> bool {
    #[rustfmt::skip]
    const REWORD: [&str; 32] = [
        "짧", "줄여", "줄이", "핵심", "요약", "간단", "간결", "문장", "다듬", "자연스", "매끄럽", "매끈", "깔끔", "깨끗", "맞춤법", "띄어쓰기", "오타", "오탈자",
        "틀린", "틀리", "잘못", "어색", "이상한", "명확", "분명", "읽기", "읽히", "보기", "쉽게", "좋게", "문법", "표현",
    ];
    #[rustfmt::skip]
    const STARTS: [&str; 28] = [
        "길", "조금", "아주", "훨씬", "최대한", "너무", "이거", "이걸", "내용", "전체", "하나", "남겨", "남기", "정리", "고쳐", "다시", "바꿔", "만들", "써", "적어", "수정", "교정", "봐", "부분", "곳", "데", "더", "부탁",
    ];
    // "이사님"과 "한국어"는 아니므로 그대로일 때만 본다.
    #[rustfmt::skip]
    const WHOLE: [&str; 25] = [
        "더", "좀", "반으로", "절반으로", "이", "글", "글을", "한", "두", "세", "네", "개로", "두개로", "만", "해", "해줘", "줘", "주세요", "줄래", "줄래요", "잘", "글이", "내", "것", "거",
    ];
    let words: Vec<&str> = said.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty()).collect();
    let starts = |word: &&str, list: &[&str]| list.iter().any(|start| word.starts_with(start));
    words.iter().any(|word| starts(word, &REWORD))
        && words.iter().all(|word| starts(word, &REWORD) || starts(word, &STARTS) || WHOLE.contains(word))
}

/// 답에서도 그대로여야 하는 말투. 지시가 말투를 바꾸게 했거나 글의 말투를 알 수 없으면 `None`.
fn kept(target: &str, said: &str) -> Option<Manner> {
    let changes = tone::frees(said) || relayed(said).is_some() || translates(said, target);
    if changes { None } else { manner(target) }
}

/// 지시가 말한 문장의 수. "한 문장으로 줄여 줘" "첫 문장을 두 문장으로"처럼 글의 일부를 말한 것은 글 전체의 수가 아니다.
fn wanted_sentences(said: &str) -> Option<usize> {
    let said: String = said.split_whitespace().collect();
    #[rustfmt::skip]
    const PARTS: [&str; 14] = [
        "첫문장", "첫번째", "첫째", "앞문장", "앞의", "앞두", "처음", "둘째", "두번째", "셋째", "세번째", "뒤", "뒷", "마지막",
    ];
    if PARTS.iter().any(|part| said.contains(part)) {
        return None;
    }
    let counts = [("한", "하나"), ("두", "두개"), ("세", "세개"), ("네", "네개")];
    (1..).zip(counts).find_map(|(count, (word, whole))| {
        let says = [
            format!("{word}문장으로"),
            format!("{count}문장으로"),
            format!("문장{whole}로"),
            format!("문장{count}개로"),
        ];
        says.iter().any(|text| said.contains(text)).then_some(count)
    })
}

/// 문장마다 나눈 것. "3.5"의 점은 문장의 끝이 아니다.
fn sentences(text: &str) -> impl Iterator<Item = &str> {
    let mut letters = text.char_indices().peekable();
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some((at, c)) = letters.next() {
            let stops = matches!(c, '.' | '!' | '?') && letters.peek().is_none_or(|(_, next)| next.is_whitespace());
            let end = at + c.len_utf8();
            if (stops || c == '\n' || letters.peek().is_none()) && text[from..end].contains(char::is_alphanumeric) {
                let sentence = text[from..end].trim();
                from = end;
                return Some(sentence);
            }
        }
        None
    })
}

/// 고칠 글을 앞, 모델에 넘길 글, 뒤로 나눈 것. 앞뒤에는 공백과 줄바꿈이 있다.
///
/// 끝 마침표를 빼는 입력란에서 이어 말하면 앞 문장의 마침표가 뒤의 글과 함께 들어간다. ". 내일 봐요"의 ". "도 앞이다.
fn bare(target: &str) -> (&str, &str, &str) {
    let mut text = target.trim_start();
    // ".env"의 점은 글의 일부다.
    while let Some(rest) =
        text.strip_prefix('。').or_else(|| text.strip_prefix('.').filter(|rest| rest.starts_with(char::is_whitespace)))
    {
        text = rest.trim_start();
    }
    let (head, rest) = target.split_at(target.len() - text.len());
    let (text, tail) = rest.split_at(rest.trim_end().len());
    (head, text, tail)
}

fn shape(target: &str, said: &str) -> String {
    format!("글: {target}\n지시: {said}")
}

/// `before`에서 지금의 글 `target`까지 이어지는 마지막 [`TURNS`]개. 사이에 사용자가 글을 바꿨으면 그 앞은 이어지지 않는다.
fn linked<'a>(before: &'a [Turn], target: &str) -> &'a [Turn] {
    let mut from = before.len();
    let mut next = target;
    while from > 0 && before.len() - from < TURNS && bare(&before[from - 1].result).1 == next {
        from -= 1;
        next = bare(&before[from].target).1;
    }
    &before[from..]
}

/// 고칠 글의 끝에 없던 마침표를 뺀 것. 끝 마침표를 빼는 입력란의 글은 마침표로 끝나지 않는다. 지시가 부호를 말했으면 그대로 둔다.
fn unstopped<'a>(answer: &'a str, source: &str, said: &str) -> &'a str {
    let asked = ["마침표", "부호", "온점"].iter().any(|word| said.contains(word));
    let bare = source.ends_with(char::is_alphanumeric);
    // "..."은 마침표가 아니다.
    answer.strip_suffix('.').filter(|rest| bare && !asked && rest.ends_with(char::is_alphanumeric)).unwrap_or(answer)
}

/// 답을 감싼 따옴표와, 글 앞에 붙인 이름을 뺀 것. 고칠 글에도 있던 것은 두며, 나머지 군말은 [`judge`]가 막는다.
fn tidy<'a>(answer: &'a str, source: &str, said: &str) -> &'a str {
    let mut answer = answer.trim();
    for label in ["고친 글:", "글:", "답:", "Text:"] {
        if !source.starts_with(label) {
            answer = answer.strip_prefix(label).map_or(answer, str::trim_start);
        }
    }
    // 따옴표로 감싸라고 했다.
    if said.contains("따옴표") {
        return answer;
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
        for said in [
            "짧게",
            "좀 더 짧게 해 줘",
            "반으로 줄여 줘",
            "너무 길어. 줄여 줘",
            "이거 한 문장으로 줄여 줘",
            "핵심만 남겨 줘",
            "간단하게 정리해 줘",
            "2문장으로 요약해 줘",
            "맞춤법 고쳐 줘",
            "다듬어 줘",
            "자연스럽게 고쳐 주세요",
        ] {
            assert!(gemma("오늘 좀 늦어.", said).ends_with("반말로 써 줘"), "{said}");
        }
        for (target, said) in [
            ("오늘 좀 늦어요. 먼저 드세요.", "짧게 줄여 줘"),
            ("오늘 좀 늦어.", "짧고 공손하게"),
            ("오늘 좀 늦어.", "메모로 짧게"),
            ("오늘 좀 늦어.", "거래처에 보낼 거니까 짧고 예의 있게"),
            ("오늘 좀 늦어.", "카톡으로 보내게 짧게"),
            ("오늘 좀 늦어.", "이사님께 보내게 짧게"),
            ("오늘 좀 늦어.", "이사님 보시게 짧게"),
            ("오늘 좀 늦어.", "뉴스 말투로 짧게"),
        ] {
            assert_eq!(gemma(target, said), said);
        }
        assert_eq!(told(Writer::Lfm3, "오늘 좀 늦어.", "짧게"), "짧게");
        // 확인은 사용자가 말한 지시로 한다.
        let ask = ask(Order { writer: Writer::Gemma4, ..order("어제 3만 원 썼어. 내일 봐.", "짧게") }).unwrap();
        assert_eq!(ask.answer("내일 봐.").noted, Some(Refusal::Dropped("3만 원".to_owned())));
    }

    #[test]
    fn an_order_to_pass_on_is_asked_once_more_when_it_is_written_as_it_is() {
        let gemma = |target, said| ask(Order { writer: Writer::Gemma4, think: false, ..order(target, said) }).unwrap();
        let one = gemma("할머니, 저예요. 김치 잘 먹고 있어요.", "설에 내려간다고 전해 줘");
        let echo = "할머니, 저예요. 김치 잘 먹고 있어요. 설에 내려간다고 전해 주세요.";
        let right = "할머니, 저예요. 김치 잘 먹고 있어요. 설에 내려가요.";
        assert!(matches!(one.answer(echo).refused, Some(Refusal::Chatter(_))));
        assert_eq!(one.answer(right).refused, None);
        assert!(one.again(right).is_none());
        let again = one.again(echo).unwrap();
        assert_eq!(again.messages[..again.fixed], one.messages[..one.fixed]);
        assert!(last(&again).ends_with("이 말도 직접 하게 고쳐 줘: 설에 내려간다"), "{}", last(&again));
        assert_eq!(one.better(echo, right), right);
        // 다시 물어도 그대로 적거나 글을 바꾸지 않았으면 처음의 답을 쓴다.
        let other = "할머니, 저예요. 설에 내려간다고 말해 줘.";
        assert_eq!(one.better(echo, other), echo);
        assert_eq!(one.better(echo, "할머니, 저예요. 김치 잘 먹고 있어요."), echo);
        // 원래 글의 문장이 남지 않은 것은 다시 물은 답에서만 알린다.
        assert_eq!(one.answer_again(right).noted, None);
        assert_eq!(one.answer_again("할머니 저예요! 김치, 잘 먹고있어요. 설에 내려가요.").noted, None);
        let changed = "할머니, 저예요. 김치 먹고 설에 내려가요.";
        assert_eq!(one.answer(changed).noted, None);
        assert_eq!(one.answer_again(changed).noted, Some(Refusal::Dropped("김치 잘 먹고 있어요".to_owned())));
        // 답이 느린 모델은 다시 묻지 않는다.
        assert!(ask(order("나야.", "늦는다고 해 줘")).unwrap().again("늦는다고 해 줘").is_none());
    }

    #[test]
    fn a_wrong_number_of_sentences_is_asked_once_more_and_told() {
        let text = "오늘 회의는 네 시야. 장소는 5층이야. 늦으면 문자 줘.";
        let gemma = |said| ask(Order { writer: Writer::Gemma4, think: false, ..order(text, said) }).unwrap();
        let one = gemma("한 문장으로 줄여 줘");
        let joined = "오늘 회의는 네 시고 장소는 5층이니 늦으면 문자 줘.";
        assert!(one.again(joined).is_none());
        let again = one.again(text).unwrap();
        assert_eq!(again.messages[..again.fixed], one.messages[..one.fixed]);
        assert_eq!(
            last(&again),
            format!(
                "글: {text}\n지시: 한 문장으로 줄여 줘. 문장을 나누지 말고 '~고', '~는데'로 이어서 하나로 써 줘. 반말로 써 줘"
            )
        );
        assert_eq!(one.better(text, joined), joined);
        // 다시 물어도 틀렸거나 막히면 처음의 답을 쓴다.
        assert_eq!(one.better(text, "오늘 회의는 네 시야. 장소는 5층이니 늦으면 문자 줘."), text);
        assert_eq!(one.better(text, "오늘 회의는 다섯 시고 장소는 5층이니 늦으면 문자 줘."), text);
        assert_eq!(one.answer(text).noted, Some(Refusal::Sentences(3)));
        assert_eq!(one.answer(joined).noted, None);
        assert_eq!(gemma("두 문장으로").answer(joined).noted, Some(Refusal::Sentences(1)));
        assert!(gemma("두 문장으로").again(joined).is_none());
        assert!(gemma("더 공손하게").again(text).is_none());
        assert!(ask(order(text, "한 문장으로")).unwrap().again(text).is_none());
        let counts = ["1문장으로", "문장 두 개로", "세 문장으로 나눠", "문장으로"].map(wanted_sentences);
        assert_eq!(counts, [Some(1), Some(2), Some(3), None]);
        for part in ["첫 문장을 두 문장으로 나눠 줘", "앞의 두 문장을 한 문장으로 합쳐 줘", "마지막 문장을 두 문장으로"]
        {
            assert_eq!(wanted_sentences(part), None, "{part}");
        }
        assert!(gemma("두 문장으로 나눠 줘").again(text).is_none());
        assert_eq!(
            ["3.5점이야. 좋아", "가자...", "네.\n아니요?", ""].map(|text| sentences(text).count()),
            [2, 1, 2, 0]
        );
    }

    #[test]
    fn a_statement_whose_stop_was_left_out_is_not_turned_into_a_question() {
        let answer =
            |target: &str, said: &str, stop, text: &str| ask(order(target, said)).unwrap().with_stop(stop).answer(text);
        // 부호가 없으면 물음일 수도 있다.
        assert_eq!(answer("내일 회의가 있어요", "더 공손하게", None, "내일 회의가 있나요?").refused, None);
        let asked = answer("내일 회의가 있어요", "더 공손하게", Some('.'), "내일 회의가 있나요?");
        assert_eq!((asked.refused, asked.noted), (None, Some(Refusal::Asked)));
        let right = answer("내일 회의가 있어요", "더 공손하게", Some('.'), "내일 회의가 있습니다.");
        assert_eq!((right.refused, right.noted, right.change.text.as_str()), (None, None, "내일 회의가 있습니다"));
    }

    /// 반말로 쓴 글을 존댓말로 바꾼 답은 다시 묻고, 또 바꾸면 넣지 않는다.
    #[test]
    fn the_manner_of_the_text_is_kept_unless_the_order_changes_it() {
        let text = "내일 두 시에 도서관 앞에서 보자. 책 세 권 가져갈게.";
        let (polite, casual) = (
            "내일 두 시에 도서관 앞에서 만나요. 책 세 권 가져갈게요.",
            "내일 두 시에 도서관 앞에서 만나자. 책 세 권 가져갈게.",
        );
        let asked =
            |writer, target: &str, said: &str| ask(Order { writer, think: false, ..order(target, said) }).unwrap();
        let gemma = asked(Writer::Gemma4, text, "다듬어 줘");
        let again = gemma.again(polite).unwrap();
        assert!(last(&again).ends_with("끝나는 반말로 써 줘"), "{}", last(&again));
        assert_eq!(gemma.better(polite, casual), casual);
        assert_eq!(gemma.better(polite, polite), polite);
        assert_eq!(gemma.answer(polite).refused, Some(Refusal::Tone));
        assert!(gemma.again(casual).is_none());
        let kept = gemma.answer(casual);
        assert_eq!((kept.refused, kept.noted), (None, None));

        for said in ["존댓말로 바꿔 줘", "부장님께 보내게 다듬어 줘"] {
            let ask = asked(Writer::Gemma4, text, said);
            assert!(ask.again(polite).is_none(), "{said}");
            assert_eq!(ask.answer(polite).refused, None, "{said}");
        }
        // 섞어 쓴 글과 다시 묻지 않는 모델의 답은 넣고 알린다.
        let mixed = asked(Writer::Gemma4, "나 내일 못 가. 선생님께는 제가 말씀드릴게요.", "다듬어 줘");
        let answer = mixed.answer("저는 내일 못 가요. 선생님께는 제가 말씀드릴게요.");
        assert_eq!((answer.refused, answer.noted), (None, Some(Refusal::Tone)));
        let ask = asked(Writer::Raon1, text, "다듬어 줘");
        assert!(last(&ask).ends_with("지시: 친구한테 하는 반말로 다듬어 줘") && ask.again(polite).is_none());
        let raon = ask.answer(polite);
        assert_eq!((raon.refused, raon.noted), (None, Some(Refusal::Tone)));
        // 내용을 바꾸는 지시에는 답의 말투가 달라졌을 때 붙인다.
        let ask = asked(Writer::Raon1, text, "세 권을 두 권으로 고쳐 줘");
        assert!(last(&ask).ends_with("지시: 세 권을 두 권으로 고쳐 줘"));
        assert!(last(&ask.again(polite).unwrap()).ends_with("지시: 친구한테 하는 반말로 세 권을 두 권으로 고쳐 줘"));
        let polite_text = asked(Writer::Raon1, "내일 두 시에 만나요.", "다듬어 줘");
        assert!(last(&polite_text).ends_with("지시: 다듬어 줘"));
    }

    #[test]
    fn lines_stay_when_only_the_tone_changes() {
        let told = |writer, target: &str, said: &str| {
            let ask = ask(Order { writer, ..order(target, said) }).unwrap();
            last(&ask).rsplit_once("지시: ").unwrap().1.to_owned()
        };
        let lines = "나 도착했어\n저녁은 친구랑 먹을게";
        assert_eq!(told(Writer::Gemma4, lines, "존댓말로 바꿔 줘."), "존댓말로 바꿔 줘. 줄바꿈은 그대로 둬");
        for said in ["공손하게 바꿔 줄래?", "존댓말로 바꿔 줄 수 있어?", "조금만 더 공손하게"]
        {
            assert!(told(Writer::Gemma4, lines, said).ends_with("줄바꿈은 그대로 둬"), "{said}");
        }
        for said in ["존댓말로 짧게", "한 줄로 공손하게", "저녁 얘기는 빼고 공손하게"] {
            assert_eq!(told(Writer::Gemma4, lines, said), said);
        }
        assert_eq!(told(Writer::Gemma4, lines, "저녁을 점심으로"), "저녁을 점심으로");
        assert_eq!(told(Writer::Gemma4, "나 도착했어", "존댓말로"), "존댓말로");
        // 앞뒤의 줄바꿈은 모델에 넘기지 않는다.
        assert_eq!(told(Writer::Gemma4, "\n나 도착했어\n", "존댓말로"), "존댓말로");
        assert_eq!(told(Writer::Lfm3, lines, "존댓말로"), "존댓말로");
    }

    #[test]
    fn quotes_asked_for_stay() {
        let answer = ask(order("내일 봐", "따옴표로 감싸 줘")).unwrap().answer("\"내일 봐\"");
        assert_eq!((answer.refused, answer.change.text.as_str()), (None, "\"내일 봐\""));
        assert!(!answer.change.parts.is_empty());
    }

    #[test]
    fn what_joins_the_text_to_the_one_before_it_stays() {
        for (target, given, answer, result) in [
            // 끝 마침표를 빼는 입력란에서 이어 말한 글은 앞 문장의 마침표로 시작한다.
            (". 내일 봐요", "내일 봐요", "내일 뵙겠습니다.", ". 내일 뵙겠습니다"),
            ("\n둘째, 우유", "둘째, 우유", "둘째, 우유입니다.", "\n둘째, 우유입니다"),
            (".\n내일 봐요 \n", "내일 봐요", "내일 뵙겠습니다", ".\n내일 뵙겠습니다 \n"),
            ("。明日会おう", "明日会おう", "明日お会いしましょう", "。明日お会いしましょう"),
            (".env 파일 봐 줘", ".env 파일 봐 줘", ".env 파일 봐 주세요", ".env 파일 봐 주세요"),
        ] {
            let ask = ask(order(target, "더 공손하게")).unwrap();
            assert!(last(&ask).starts_with(&format!("글: {given}\n지시: 더 공손하게")), "{}", last(&ask));
            assert_eq!(ask.source(), given);
            assert_eq!(ask.answer(answer).change.text, result);
        }
        // 그런 글을 이어서 다시 고친다.
        let turns = [turn(". 내일 봐요", "더 공손하게", ". 내일 뵙겠습니다")];
        let ask = super::ask(Order { before: &turns, ..order(". 내일 뵙겠습니다", "짧게") }).unwrap();
        assert_eq!(ask.messages.len(), ask.fixed + 3);
        assert_eq!(super::ask(order(". \n", "짧게")).err(), Some(Unfit::Empty));
    }

    #[test]
    fn a_text_in_another_language_stays_in_it() {
        let told = |target: &str, said: &str| {
            let ask = ask(order(target, said)).unwrap();
            last(&ask).rsplit_once("지시: ").unwrap().1.to_owned()
        };
        let text = "Send me the report by Friday.";
        assert_eq!(told(text, "더 공손하게."), "더 공손하게. Keep it in English");
        assert_eq!(told("明日行きます。", "짧게"), "짧게. Keep it in Japanese");
        assert_eq!(told(text, "한국어로 바꿔 줘"), "한국어로 바꿔 줘");
        assert_eq!(told(text, "일본어로 번역해 줘"), "일본어로 번역해 줘");
        assert_eq!(told("내일 meeting이 있어.", "더 공손하게"), "더 공손하게");
        let answer = ask(order(text, "더 공손하게")).unwrap().answer("금요일까지 보고서를 보내 주세요.");
        assert!(matches!(answer.noted, Some(Refusal::Language(_))), "{:?}", answer.noted);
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
    fn an_answer_whose_meaning_changed_is_put_and_told() {
        let ask = ask(order(MEET, "더 공손하게")).unwrap();
        let good = "내일 세 시에 회의실에서 뵙겠습니다. 자료는 제가 가져가겠습니다.";
        assert_eq!(ask.answer(good).refused, None);
        assert_eq!(ask.answer(good).change.text, good);
        let wrong = "내일 세 시에 회의실에서 뵙겠습니다. 자료는 가져가지 않겠습니다.";
        let answer = ask.answer(wrong);
        assert_eq!((answer.refused, answer.noted), (None, Some(Refusal::Negation)));
        assert_eq!(answer.change.text, wrong);
        assert!(!answer.change.parts.is_empty());
        let answer = ask.answer("내일 네 시에 회의실에서 뵙겠습니다. 자료는 제가 가져가겠습니다.");
        assert!(matches!(answer.noted, Some(Refusal::Value(_))), "{:?}", answer.noted);
        // 글로 볼 수 없는 답은 넣지 않는다.
        assert_eq!(ask.answer("").refused, Some(Refusal::Empty));
        assert!(matches!(ask.answer("내일 세 시에 會議室에서 뵙겠습니다.").refused, Some(Refusal::Language(_))));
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
        assert_eq!(tidy("\"네\"와 \"아니요\"", "네와 아니요", "짧게"), "\"네\"와 \"아니요\"");
        assert_eq!(tidy("\"네\"", "\"응\"", "짧게"), "\"네\"");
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
