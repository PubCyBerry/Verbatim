//! "늦는다고 해 줘"처럼 전할 말을 시키는 지시.

/// 전하라고 시키는 말. 앞에 "~다고", "~라고", "~자고", "~냐고"가 온다.
const TELL: [&str; 16] = [
    "해 줘",
    "해줘",
    "해 주",
    "해주",
    "해 줄",
    "해줄",
    "전해",
    "말해",
    "말씀해",
    "물어봐",
    "얘기해",
    "덧붙여",
    "적어 ",
    "써 ",
    "써줘",
    "써주",
];

/// 지시를 전하려는 말과 시키는 말로 나눈 것. "간식도 있다고도 말해 줘"는 "간식도 있다"와 "말해"
fn split(said: &str) -> Option<(&str, String)> {
    let said = said.trim_end_matches(|c: char| !c.is_alphanumeric());
    ["고 ", "고도 "].iter().find_map(|end| {
        let (what, tell) = said.rsplit_once(end)?;
        let mut tell: String = tell.split_whitespace().filter(|word| *word != "좀").collect();
        if let Some(verb) = ["주세요", "줄래요", "줄래", "줘"].iter().find_map(|end| tell.strip_suffix(end)) {
            tell.truncate(verb.len());
        }
        let tells =
            ["해", "전해", "말해", "말씀해", "물어봐", "얘기해", "덧붙여", "적어", "써"].contains(&tell.as_str());
        let says = what.ends_with(['다', '라', '자', '냐']) && what.chars().count() > 1;
        (tells && says).then(|| (what.trim_start(), tell))
    })
}

/// 말을 전하라는 지시가 전하려는 말. "늦는다고 해 줘"의 "늦는다"
pub fn relayed(said: &str) -> Option<&str> {
    split(said).map(|(what, _)| what)
}

/// `answer`가 전할 말을 글로 옮기지 않고 지시를 그대로 적었으면 그 말. `source`에 있던 말은 아니다.
pub fn echoed(said: &str, source: &str, answer: &str) -> Option<String> {
    let what = relayed(said)?;
    let ends = ["다고", "라고", "자고", "냐고"].iter().flat_map(|end| [format!("{end} "), format!("{end}도 ")]);
    let mut forms = ends.flat_map(|end| TELL.map(|tell| format!("{end}{tell}")));
    // "엄마한테 전해 달라고 해 줘"는 전해 달라는 말을 글에 적으라는 것이다.
    let found = forms
        .find(|form| answer.contains(form.as_str()) && ![source, what].iter().any(|text| text.contains(form.as_str())));
    // "내가 산다고 해"를 그대로 적었다. "해 줘"라고 한 지시의 답에 있는 "온다고 해"는 들은 말을 옮긴 것일 수 있다.
    let bare = |text: &str| text.trim_end_matches(|c: char| !c.is_alphanumeric()).ends_with("고 해");
    let copied = bare(said) && bare(answer) && !bare(source);
    found.or_else(|| copied.then(|| "고 해".to_owned()))
}

/// 그대로 적었을 때 다시 물을 지시. 처음부터 이렇게 물으면 글의 말을 바꾸지 않고 뒤에 붙이기만 하는 답이 는다.
pub fn plainly(what: &str) -> String {
    format!("원래 글은 남기고, 글쓴이가 읽는 사람에게 이 말도 직접 하게 고쳐 줘: {what}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_to_pass_on_is_read() {
        let cases = [
            ("십 분 늦는다고 해 줘", Some("십 분 늦는다")),
            ("고맙다고 전해 주세요.", Some("고맙다")),
            ("두 명이라고 말해줘", Some("두 명이라")),
            ("밥 먹었냐고 물어봐", Some("밥 먹었냐")),
            ("영화 보자고 좀 해 줘", Some("영화 보자")),
            ("문 잠그라고 해 줄래?", Some("문 잠그라")),
            ("자리도 있다고도 말해 줘", Some("자리도 있다")),
            ("개는 못 데려온다고도 써 줘", Some("개는 못 데려온다")),
            ("짧고 쉽게 써 줘", None),
            ("차는 내가 가져간다고 해", Some("차는 내가 가져간다")),
            ("늦을 것 같다고 덧붙여 줘", Some("늦을 것 같다")),
            ("못 간다고 바꿔 줘", None),
            ("존댓말로 바꾸고 줄여 줘", None),
            ("고쳐 줘", None),
            ("더 공손하게 말해 줘", None),
            ("", None),
        ];
        for (said, what) in cases {
            assert_eq!(relayed(said), what, "{said}");
        }
    }

    #[test]
    fn an_order_written_as_it_is_is_found() {
        let echoed = |said, source, answer| echoed(said, source, answer).is_some();
        assert!(echoed("늦는다고 해 줘", "지금 출발했어.", "지금 출발했어. 늦는다고 해 줘."));
        assert!(echoed("설에 내려간다고 전해 줘", "할머니 저예요.", "할머니, 저예요. 설에 내려간다고 전해 주세요."));
        assert!(!echoed("늦는다고 해 줘", "지금 출발했어.", "지금 출발했어. 늦을 것 같아."));
        assert!(echoed("문 잠그라고 해 줄래", "나 나왔어.", "나 나왔어. 문 잠그라고 해 줄래?"));
        assert!(echoed("자리도 있다고도 말해 줘", "카페예요.", "카페예요. 자리도 있다고도 말해 주세요."));
        assert!(echoed("차는 내가 가져간다고 해", "내일 가자.", "내일 가자. 차는 내가 가져간다고 해."));
        let park = "공원은 9시에 열어요.";
        assert!(echoed("개는 못 데려온다고도 써 줘", park, "공원은 9시에 열어요. 개는 못 데려온다고도 써 주세요."));
        assert!(!echoed("문에 휴무라고 써 놨다고 해 줘", "오늘 쉬어.", "오늘 쉬어. 문에 휴무라고 써 놨어."));
        // 들은 말을 옮긴 것이다.
        assert!(!echoed("민수가 못 온다고 해 줘", "모임은 7시야.", "모임은 7시야. 민수는 못 온다고 해."));
        // 글에 있던 말이거나 전할 말의 일부다.
        assert!(!echoed("고맙다고 해 줘", "형한테 온다고 전해 줘.", "형한테 온다고 전해 줘. 고마워."));
        assert!(!echoed("형한테 간다고 전해 달라고 해 줘", "나야.", "나야. 형한테 간다고 전해 줘."));
        assert!(!echoed("더 공손하게", "나야.", "온다고 전해 주세요."));
    }
}
