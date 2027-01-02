//! 이어서 말하는 글이 어디까지 문장을 맺었는지 본다.

use super::tok::{Tok, read};

/// 토막들과 그 말이 글에서 시작하는 자리.
struct Text<'a> {
    text: &'a str,
    toks: Vec<Tok>,
    starts: Vec<usize>,
}

impl<'a> Text<'a> {
    fn new(text: &'a str) -> Option<Self> {
        let toks = read(text);
        let mut at = 0;
        let starts = toks.iter().map(|tok| {
            let word = tok.raw.split(' ').next()?;
            let start = at + text[at..].find(word)?;
            at = start + word.len();
            Some(start)
        });
        let starts = starts.collect::<Option<Vec<usize>>>()?;
        Some(Self { text, toks, starts })
    }

    fn start(&self, at: usize) -> usize {
        self.starts.get(at).copied().unwrap_or(self.text.len())
    }

    /// 문장을 맺었는지 여부. 음성 모델은 말하다 만 자리에도 마침표를 찍는다.
    fn closes(&self, at: usize) -> bool {
        let tok = &self.toks[at];
        // 부호 없이 받아쓴 글의 "2시로 잡자", "수업 있다"
        let ends = tok.ends_in(&["자", "다", "더라", "구나", "요", "죠", "야지", "할래", "을래"])
            && !tok.ends_in(&["다가", "보다", "마다"]);
        let finite = ends && tok.josa().is_empty() && is_verb(tok);
        !self.trails(at) && (tok.closes() || tok.requests() || tok.promises() || finite)
    }

    /// 말을 흐렸거나, 서술어 없이 마침표만 찍힌 조각인지 여부. "신호가...", "불량률이 왜 이렇게."
    ///
    /// "회의 3시.", "우유 두 개."는 서술어가 없어도 맺은 말이다.
    fn trails(&self, at: usize) -> bool {
        #[rustfmt::skip]
        const HANGING: [&str; 18] = [
            "이렇게", "그렇게", "저렇게", "어떻게", "왜", "자꾸", "새로", "좀", "막", "이번에", "지금", "아직", "그냥", "계속", "맨날", "요즘", "우리", "저희",
        ];
        #[rustfmt::skip]
        const JOSA: [&str; 14] = [
            "이", "가", "은", "는", "을", "를", "에", "에서", "에게", "한테", "으로", "로", "랑", "이랑",
        ];
        // 뒤에 말이 더 있어야 하는 영어 낱말. "I was going to."
        #[rustfmt::skip]
        const OPEN: [&str; 29] = [
            "to", "the", "a", "an", "my", "your", "our", "their", "his", "for", "with", "from", "and", "but", "or", "because", "if", "is", "was", "are",
            "were", "should", "would", "could", "probably", "i", "we", "gonna", "going",
        ];
        let tok = &self.toks[at];
        let marks = self.text[self.starts[at]..self.start(at + 1)].trim_end();
        let bare = tok.value.is_none() && !tok.is_surely_verb() && !tok.requests() && !tok.promises();
        marks.ends_with("..")
            || marks.ends_with('…')
            || tok.mark == Some('.') && bare && (tok.is(&HANGING) || tok.is(&OPEN) || JOSA.contains(&tok.josa()))
    }
}

fn is_verb(tok: &Tok) -> bool {
    tok.is_verb() || tok.is_surely_verb()
}

/// 맺은 문장까지의 글의 길이(바이트). 끝까지 맺었으면 글 전체이고, 맺은 문장이 없으면 0이다. "내일 보자. 그 파일을 제가"의 "내일 보자."
pub fn finished(text: &str) -> usize {
    let Some(read) = Text::new(text) else { return 0 };
    let count = read.toks.len();
    // 글의 마지막 말은 부호가 없으면 맺었는지 말끝으로만 안다.
    let ends = |at: usize| {
        let tok = &read.toks[at];
        let marked = matches!(tok.mark, Some('.' | '?' | '!'));
        let bare = tok.requests() || tok.promises() || is_verb(tok) && tok.ends_in(&["다", "요", "죠", "자", "더라"]);
        read.closes(at) && (at + 1 < count || marked || bare)
    };
    let last = (0..count).rev().find(|&at| ends(at));
    last.map_or(0, |at| text[..read.start(at + 1)].trim_end().len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_finished_up_to_its_last_sentence() {
        for (text, done) in [
            ("내일 보자. 그 파일을 제가", "내일 보자."),
            ("그 파일을 제가", ""),
            ("그 파일을 제가.", ""),
            ("내일 보자. 불량률이 왜 이렇게.", "내일 보자."),
            ("우유 사고 빵도 사 줘", "우유 사고 빵도 사 줘"),
            ("회의 3시.", "회의 3시."),
            ("언제 오세요?", "언제 오세요?"),
            ("", ""),
        ] {
            assert_eq!(&text[..finished(text)], done, "{text}");
        }
    }
}
