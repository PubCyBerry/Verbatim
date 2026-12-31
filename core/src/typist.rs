//! PC에서 말하는 동안의 글을 쓰던 칸에 적는 차례를 정한다. 적는 일은 운영체제마다 따로 한다.
//!
//! 다른 앱의 칸에는 밑줄 친 임시 글을 둘 수 없으므로 한번 적은 글은 되도록 바꾸지 않는다. 중간 결과에서는 두 번 잇달아 같게 나온
//! 낱말까지만 적고, 나머지는 작은 창에 보인다. 이미 적은 글은 칸에 그대로 있는 것을 읽었을 때만 바꾼다. 읽을 수 없는 칸에서는 확정된
//! 글을 더하기만 한다.

/// 지금 칸에서 읽은 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field<'a> {
    /// 커서 앞의 글. 적은 글보다 짧지 않게 읽는다.
    Before(&'a str),
    /// 글을 알려 주지 않는 앱이다.
    Unreadable,
}

/// 칸에 할 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Keep,
    /// 이미 적은 글을 바꿔야 하지만 칸을 읽지 못해 바꾸지 않았다. 나중에 다시 해 본다.
    Wait,
    /// 다 했으면 [`Typist::wrote`]를 부른다. 커서 앞의 `over`를 골라 `text`로 덮는다. `over`가 비어 있으면 커서에 더한다.
    Write {
        over: String,
        text: String,
    },
}

#[derive(Debug, Default)]
pub struct Typist {
    /// 이 앱이 칸에 적은 글.
    typed: String,
    /// 지난 중간 결과.
    heard: String,
    stopped: bool,
}

impl Typist {
    /// 사용자가 글쇠나 마우스를 눌렀거나 창이 바뀌었다. 커서가 적은 글의 뒤에 있다고 믿을 수 없으므로 더 적지 않는다.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// `step`을 칸에 했다. 하지 못했으면 부르지 않는다. 적지 않은 글을 적었다고 알면 그 글이 어디에도 남지 않는다.
    pub fn wrote(&mut self, step: &Step) {
        if let Step::Write { over, text } = step {
            self.typed.truncate(self.typed.len() - over.len());
            self.typed.push_str(text);
        }
    }

    pub fn typed(&self) -> &str {
        &self.typed
    }

    /// 중간 결과가 나왔다. `settled`는 확정된 글 전체, `partial`은 그 뒤에 이어지는 중간 결과다.
    pub fn hear(&mut self, settled: &str, partial: &str, field: Field) -> Step {
        let steady = steady(&self.heard, partial);
        let whole = format!("{settled}{}", if field == Field::Unreadable { "" } else { steady });
        self.heard = partial.to_owned();
        // 적은 글과 다르면 확정될 때까지 둔다. 중간 결과를 따라 바꾸면 글이 깜박인다.
        if whole.starts_with(&self.typed) { self.write(&whole, field) } else { Step::Keep }
    }

    /// 구간이 확정됐거나, 말이 끝나 글 전체를 정리했다. `whole`은 확정된 글 전체다.
    pub fn settle(&mut self, whole: &str, field: Field) -> Step {
        self.heard.clear();
        self.write(whole, field)
    }

    /// `whole`에서 아직 칸에 적지 못한 글. 작은 창에 보인다. 적은 글이 `whole`과 다르면 어디까지 적었는지 가릴 수 없어 모두 보인다.
    pub fn rest<'a>(&self, whole: &'a str) -> &'a str {
        whole.strip_prefix(self.typed.as_str()).unwrap_or(whole).trim_start()
    }

    /// [`Self::rest`]와 같고, 적은 글에 바로 이어지는 글이다. 앞의 빈칸을 빼지 않는다. 이어지지 않으면 `None`이다.
    pub fn tail<'a>(&self, whole: &'a str) -> Option<&'a str> {
        whole.strip_prefix(self.typed.as_str()).filter(|_| !self.stopped)
    }

    fn write(&mut self, whole: &str, field: Field) -> Step {
        if let Field::Before(before) = field
            && !ends_with(before, &self.typed)
        {
            self.stop();
        }
        if self.stopped || whole == self.typed {
            return Step::Keep;
        }
        let same = common(&self.typed, whole);
        let (over, text) = (self.typed[same..].to_owned(), whole[same..].to_owned());
        if !over.is_empty() && field == Field::Unreadable {
            return Step::Wait;
        }
        Step::Write { over, text }
    }
}

/// 두 중간 결과에서 같게 나온 낱말들. 말하던 곳에 붙은 문장 부호는 말이 이어지면 없어지기 쉬워 뺀다.
fn steady<'a>(last: &str, now: &'a str) -> &'a str {
    let same = common(last, now);
    let ends = |text: &str| text[same..].chars().next().is_none_or(char::is_whitespace);
    let whole = if ends(last) && ends(now) { same } else { now[..same].rfind(char::is_whitespace).unwrap_or(0) };
    let text = now[..whole].trim_end();
    if whole < now.trim_end().len() {
        return text;
    }
    text.trim_end_matches(['.', ',', '?', '!', '…', '。', '、', '？', '！'])
}

/// 앞에서부터 같은 바이트의 수. 낱글자를 가르지 않는다.
fn common(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum()
}

/// `before`가 `text`로 끝나는지 여부. 줄바꿈과 빈칸은 앱마다 다른 글자로 알려 준다.
pub fn ends_with(before: &str, text: &str) -> bool {
    plain(before).ends_with(&plain(text))
}

/// 앱마다 다르게 알려 주는 줄바꿈과 빈칸을 하나로 맞춘 글.
pub fn plain(text: &str) -> String {
    let one = text.replace("\r\n", "\n");
    let same = |c| match c {
        '\r' | '\u{b}' => '\n',
        '\u{a0}' => ' ',
        c => c,
    };
    one.chars().map(same).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 칸을 흉내 낸 것. 커서는 언제나 글의 끝에 있다.
    struct Box(String);

    impl Box {
        fn take(&mut self, typist: &mut Typist, step: Step) {
            typist.wrote(&step);
            if let Step::Write { over, text } = step {
                let kept = self.0.strip_suffix(&over).expect("only the text in the box is replaced").len();
                self.0.truncate(kept);
                self.0.push_str(&text);
            }
        }

        fn hear(&mut self, typist: &mut Typist, settled: &str, partial: &str) {
            let before = self.0.clone();
            let step = typist.hear(settled, partial, Field::Before(&before));
            self.take(typist, step);
        }

        fn settle(&mut self, typist: &mut Typist, whole: &str) {
            let before = self.0.clone();
            let step = typist.settle(whole, Field::Before(&before));
            self.take(typist, step);
        }
    }

    #[test]
    fn words_are_written_once_they_are_heard_twice() {
        let (mut typist, mut field) = (Typist::default(), Box("메모: ".into()));
        field.hear(&mut typist, "", "내일 모임");
        assert_eq!(field.0, "메모: ");
        field.hear(&mut typist, "", "내일 모임은 세");
        assert_eq!(field.0, "메모: 내일");
        assert_eq!((typist.rest("내일 모임은 세"), typist.tail("내일 모임은 세")), ("모임은 세", Some(" 모임은 세")));
        field.hear(&mut typist, "", "내일 모임은 세 시로");
        assert_eq!(field.0, "메모: 내일 모임은 세");
        field.settle(&mut typist, "내일 모임은 3시로 옮겼어요.");
        assert_eq!(field.0, "메모: 내일 모임은 3시로 옮겼어요.");
        assert_eq!(typist.rest("내일 모임은 3시로 옮겼어요."), "");
    }

    #[test]
    fn the_last_word_is_written_without_its_mark() {
        for (last, now, expected) in [
            ("내일 모임은.", "내일 모임은.", "내일 모임은"),
            ("내일 모임은.", "내일 모임은 세 시로", "내일"),
            ("네. 내일", "네. 내일", "네. 내일"),
            ("네. 내일", "네. 내일은", "네."),
            ("", "네", ""),
        ] {
            assert_eq!(steady(last, now), expected, "{last} -> {now}");
        }
    }

    #[test]
    fn partial_results_never_change_what_is_written() {
        let (mut typist, mut field) = (Typist::default(), Box(String::new()));
        field.hear(&mut typist, "", "내일 모임은 세 시");
        field.hear(&mut typist, "", "내일 모임은 세 시");
        assert_eq!(field.0, "내일 모임은 세 시");
        for _ in 0..3 {
            field.hear(&mut typist, "", "내일 모양은 세 시로");
        }
        assert_eq!(field.0, "내일 모임은 세 시");
        field.settle(&mut typist, "내일 모양은 세 시로");
        assert_eq!(field.0, "내일 모양은 세 시로");
    }

    #[test]
    fn nothing_is_written_or_replaced_after_the_text_was_changed() {
        let (mut typist, mut field) = (Typist::default(), Box(String::new()));
        field.settle(&mut typist, "첫 문장입니다.");
        field.0.push('ㅋ');
        field.settle(&mut typist, "첫 문장이에요. 다음 문장입니다.");
        assert_eq!(field.0, "첫 문장입니다.ㅋ");
        assert!(typist.is_stopped());
        assert_eq!(typist.tail("첫 문장입니다. 다음"), None);
        // 처음의 모습으로 돌아와도 커서가 어디를 거쳤는지 모른다.
        field.0 = "첫 문장입니다.".into();
        field.settle(&mut typist, "첫 문장입니다. 다음 문장입니다.");
        assert_eq!(field.0, "첫 문장입니다.");
        assert_eq!(typist.rest("첫 문장입니다. 다음 문장입니다."), "다음 문장입니다.");
    }

    #[test]
    fn nothing_is_written_after_a_key_or_another_window() {
        let mut typist = Typist::default();
        typist.stop();
        for field in [Field::Before(""), Field::Unreadable] {
            assert_eq!(typist.settle("안녕하세요.", field), Step::Keep);
        }
        assert_eq!(typist.rest("안녕하세요."), "안녕하세요.");
    }

    #[test]
    fn only_settled_text_is_added_where_the_text_cannot_be_read() {
        let mut typist = Typist::default();
        let add = |text: &str| Step::Write { over: String::new(), text: text.into() };
        for _ in 0..2 {
            assert_eq!(typist.hear("", "내일 모임은 세", Field::Unreadable), Step::Keep);
        }
        for (whole, added) in [("내일 모임은 3시예요.", "내일 모임은 3시예요."), ("내일 모임은 3시예요. 네.", " 네.")]
        {
            let step = typist.settle(whole, Field::Unreadable);
            assert_eq!(step, add(added));
            typist.wrote(&step);
        }
        // 바꾸지 못한 것을 부르는 쪽이 알아야 다시 해 보거나 작은 창에 남긴다.
        assert_eq!(typist.settle("내일 모임은 세 시예요. 네.", Field::Unreadable), Step::Wait);
        assert!(!typist.is_stopped());
        assert_eq!(typist.typed(), "내일 모임은 3시예요. 네.");
    }

    #[test]
    fn text_that_could_not_be_written_is_not_forgotten() {
        let mut typist = Typist::default();
        let step = typist.settle("안녕하세요.", Field::Before(""));
        assert_ne!(step, Step::Keep);
        // 적기 직전에 창이 바뀌었다.
        typist.stop();
        assert_eq!((typist.typed(), typist.rest("안녕하세요.")), ("", "안녕하세요."));
    }

    #[test]
    fn line_breaks_may_be_read_as_other_characters() {
        for before in ["- 하나\n- 둘", "- 하나\r\n- 둘", "- 하나\r- 둘", "-\u{a0}하나\u{b}- 둘"] {
            assert!(ends_with(before, "- 하나\n- 둘"), "{before:?}");
        }
        assert!(!ends_with("- 하나 - 둘", "- 하나\n- 둘"));
    }
}
