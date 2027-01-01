//! 글이 반말인지 존댓말인지 문장의 끝을 보고 알아낸다.
//!
//! 말투를 말하지 않은 지시에도 언어 모델이 반말을 존댓말로 바꾸는 일이 잦다. 고칠 글의 말투를 지시에 덧붙여 알려 주고, 답의 말투가
//! 달라졌는지 확인하는 데 쓴다.

use super::check::without_request;

/// 문장 하나의 말투.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    /// 반말. "늦어", "보자", "갈게"
    Casual,
    /// 존댓말. "늦어요", "늦습니다"
    Polite,
    /// 누구에게 하는 말인지 알 수 없는 글. "비가 왔다"
    Plain,
}

/// 글 전체의 말투. 문장 끝으로 말투를 알 수 없으면 정하지 않는다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Manner {
    Casual,
    Polite,
    Plain,
    /// 반말과 존댓말이 섞였다.
    Mixed,
}

/// 문장마다의 끝. 끝의 부호, 이모지, "ㅋㅋ"와 "ㅠㅠ"는 뺀다.
fn ends(text: &str) -> impl Iterator<Item = &str> {
    let mark = |c: char| !c.is_alphanumeric() || ('\u{3131}'..='\u{318e}').contains(&c);
    text.split(['.', '!', '?', '\n']).map(move |line| line.trim_end_matches(mark)).filter(|line| !line.is_empty())
}

fn tone(end: &str) -> Option<Tone> {
    const POLITE: [&str; 6] = ["요", "니다", "니까", "시오", "죠", "시다"];
    // "준비가 필요"와 "왔으니까"는 말끝이 아니다.
    const NOUNS: [&str; 6] = ["필요", "중요", "수요", "개요", "주요", "소요"];
    const CASUAL: [char; 30] = [
        '어', '아', '야', '해', '지', '자', '게', '래', '대', '네', '줘', '와', '봐', '워', '냐', '니', '까', '돼',
        '데', '걸', '마', '라', '써', '려', '놔', '춰', '겨', '쳐', '켜', '꿔',
    ];
    // "가"로 끝난 다른 말은 조사이거나 "휴가"다.
    const GO: [&str; 8] = ["가", "나가", "들어가", "올라가", "내려가", "돌아가", "걸어가", "사"];
    let word = end.split_whitespace().next_back()?;
    let reason = word.strip_suffix("니까").is_some_and(|stem| {
        // "갑니까"와 "먹습니까"의 앞 글자는 받침이 ㅂ이다. "가니까"와 "먹으니까"는 까닭이다.
        stem.chars().next_back().is_none_or(|c| !('가'..='힣').contains(&c) || (c as u32 - 0xac00) % 28 != 17)
    });
    match () {
        () if NOUNS.contains(&word) => None,
        () if POLITE.iter().any(|tail| word.ends_with(tail)) && !reason => Some(Tone::Polite),
        () if word.ends_with('다') => Some(Tone::Plain),
        () if word.ends_with(CASUAL) || GO.contains(&word) => Some(Tone::Casual),
        () => None,
    }
}

/// 문장의 끝 `end`가 반말이나 "~다"인지 여부.
pub(crate) fn is_casual(end: &str) -> bool {
    matches!(tone(end), Some(Tone::Casual | Tone::Plain))
}

pub(super) fn manner(text: &str) -> Option<Manner> {
    let tones: Vec<Tone> = ends(text).filter_map(tone).collect();
    let has = |tone| tones.contains(&tone);
    match (has(Tone::Casual), has(Tone::Polite), has(Tone::Plain)) {
        (true, true, _) => Some(Manner::Mixed),
        // "나 지금 간다. 조금만 기다려."는 반말이다.
        (true, false, _) => Some(Manner::Casual),
        (false, true, false) => Some(Manner::Polite),
        (false, true, true) => Some(Manner::Mixed),
        (false, false, true) => Some(Manner::Plain),
        (false, false, false) => None,
    }
}

impl Manner {
    /// 지시의 뒤에 덧붙여 말투를 알려 주는 말. 존댓말은 덧붙이지 않아도 그대로 둔다.
    pub(super) fn hint(self) -> Option<&'static str> {
        match self {
            Self::Casual => Some("반말로 써 줘"),
            Self::Plain => Some("문장은 '~다'로 끝내 줘"),
            Self::Mixed => Some("문장마다 반말은 반말로, 존댓말은 존댓말로 둬"),
            Self::Polite => None,
        }
    }

    /// 답의 말투가 달라졌을 때 다시 물으면서 덧붙이는 말.
    pub(super) fn plea(self) -> &'static str {
        match self {
            Self::Casual => "존댓말로 바꾸지 말고, '~요'나 '~니다' 없이 '~어', '~게'처럼 끝나는 반말로 써 줘",
            Self::Polite => "반말로 바꾸지 말고 존댓말로 써 줘",
            Self::Plain => "문장을 '~어'나 '~요'가 아니라 '~다'로 끝내 줘",
            Self::Mixed => "반말로 쓴 문장은 반말로, 존댓말로 쓴 문장은 존댓말로 그대로 둬",
        }
    }

    /// 이 말투의 글을 고친 답 `answer`의 말투가 달라졌는지 여부.
    pub(super) fn is_lost(self, answer: &str) -> bool {
        let tones: Vec<Tone> = ends(answer).filter_map(tone).collect();
        let has = |tone| tones.contains(&tone);
        match self {
            // 명사로 끝난 목록이나 메모는 달라진 것이 아니다.
            Self::Casual => has(Tone::Polite) || has(Tone::Plain) && !has(Tone::Casual),
            Self::Plain => has(Tone::Polite) || has(Tone::Casual) && !has(Tone::Plain),
            Self::Polite => !has(Tone::Polite) && (has(Tone::Plain) || ends(answer).any(is_surely_casual)),
            // 문장을 하나로 줄였으면 둘 다 남을 수 없다.
            Self::Mixed => tones.len() > 1 && !(has(Tone::Polite) && (has(Tone::Casual) || has(Tone::Plain))),
        }
    }
}

/// "의자"와 "침대"처럼 명사일 수 있는 끝은 뺀, 반말이 틀림없는 끝인지 여부.
fn is_surely_casual(end: &str) -> bool {
    const ENDS: [&str; 24] = [
        "어", "았어", "해줘", "줘", "돼", "봐", "할게", "갈게", "을게", "줄게", "할래", "갈래", "을래", "거든", "잖아",
        "거야", "이야", "겠지", "었지", "았지", "했지", "었네", "았네", "했네",
    ];
    ENDS.iter().any(|tail| end.ends_with(tail))
}

/// 말투가 달라져도 되는 지시인지 여부. 말투나 받을 사람, 글의 형식을 말했거나, 글에 없던 말을 넣으라고 했다.
pub(super) fn frees(said: &str) -> bool {
    #[rustfmt::skip]
    const WORDS: [&str; 56] = [
        // 말투
        "말투", "공손", "존댓", "존대", "높임", "높여", "반말", "정중", "격식", "친근", "친구", "부드럽", "단호", "다정", "차분", "예의", "상냥",
        "따뜻", "겸손", "편하게", "편한", "말하듯", "사무적", "딱딱", "귀엽", "재밌", "재미", "어투", "문체", "니다", "체로", "사투리", "처럼", "스타일",
        // 받을 사람과 형식
        "님", "께", "에게", "한테", "보낼", "보내", "메일", "카톡", "뉴스", "기사", "보고서", "메모", "회의록", "일기", "발표", "편지", "공지", "번역",
        // 넣을 말
        "추가", "넣어", "붙여", "라고",
    ];
    // "고쳐 주세요"의 말투는 글의 말투가 아니다.
    let said = without_request(said);
    WORDS.iter().any(|word| said.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manner_is_read_from_how_sentences_end() {
        for (text, found) in [
            ("오늘 좀 늦어. 먼저 먹고 있어.", Some(Manner::Casual)),
            ("버스 놓쳐서 십 분 늦어", Some(Manner::Casual)),
            ("나 지금 간다. 조금만 기다려 ㅋㅋ", Some(Manner::Casual)),
            ("비 오니까 우산 챙겨. 늦었으니까!", Some(Manner::Casual)),
            ("오늘 좀 늦어요 ㅠㅠ", Some(Manner::Polite)),
            ("언제 오십니까? 기다리겠습니다.", Some(Manner::Polite)),
            ("오늘은 비가 왔다.", Some(Manner::Plain)),
            ("나 내일 못 가. 제가 말씀드릴게요.", Some(Manner::Mixed)),
            ("우리 가족 휴가", None),
            ("우유 두 개, 식빵, 달걀 한 판.", None),
            ("확인이 필요", None),
            ("See you at noon.", None),
        ] {
            assert_eq!(manner(text), found, "{text}");
        }
    }

    #[test]
    fn an_answer_in_another_manner_is_noticed() {
        for (manner, answer, lost) in [
            (Manner::Casual, "내일 두 시에 만나요. 책은 가져갈게요.", true),
            (Manner::Casual, "내일 두 시에 만나자. 책은 가져갈게요.", true),
            (Manner::Casual, "내일 두 시에 만난다.", true),
            (Manner::Casual, "내일 두 시에 만나자. 책은 내가 가져간다.", false),
            (Manner::Casual, "- 내일 두 시\n- 책 세 권", false),
            (Manner::Polite, "내일 두 시에 만나.", false),
            (Manner::Polite, "내일 두 시에 봤어.", true),
            (Manner::Polite, "- 주문한 의자\n- 침대", false),
            (Manner::Polite, "네. 내일 두 시에 만나요.", false),
            (Manner::Plain, "비가 와서 집에 있었어.", true),
            (Manner::Plain, "비가 와서 집에 있었다.", false),
            (Manner::Mixed, "저는 못 가요. 제가 말씀드릴게요.", true),
            (Manner::Mixed, "나는 못 가. 제가 말씀드릴게요.", false),
            (Manner::Mixed, "못 가니 제가 말씀드릴게요.", false),
        ] {
            assert_eq!(manner.is_lost(answer), lost, "{manner:?} {answer}");
        }
    }

    #[test]
    fn orders_about_the_manner_or_the_reader_are_free_to_change_it() {
        for said in [
            "존댓말로 바꿔 줘",
            "공손하게 고쳐 줘",
            "부장님께 보낼 거니까 다듬어 줘",
            "친구한테 말하듯이 써 줘",
            "이메일로 써 줘",
            "끝에 감사합니다 추가해 줘",
            "일기로 바꿔 줘",
            "사투리로 바꿔 줘",
        ] {
            assert!(frees(said), "{said}");
        }
        for said in ["다듬어 줘", "자연스럽게 고쳐 주세요", "맞춤법 고쳐 줘", "짧게 해 줘", "깔끔하게 다시 써 줄래요?"]
        {
            assert!(!frees(said), "{said}");
        }
    }
}
