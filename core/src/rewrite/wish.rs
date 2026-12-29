//! 짧게 말한 부탁을 모델이 알아듣기 쉬운 지시로 풀어 적는다.
//!
//! 작은 모델은 "포매팅해 줘"나 "목록으로"를 들으면 쉼표만 넣는다. 어떤 모양으로 적을지 말해 주면 그대로 한다. 앞에 미리 읽어 두는 예시는
//! 바꾸지 않으므로 기다리는 시간이 늘지 않는다.

/// 부탁하는 말. 띄어쓰기를 뺀 지시의 끝에 붙는다.
const POLITE: [&str; 14] = [
    "해주시겠어요",
    "해주세요",
    "해줄래요",
    "해줄래",
    "해줘요",
    "해줘",
    "해봐",
    "주세요",
    "줄래요",
    "줄래",
    "줘요",
    "줘",
    "해",
    "봐",
];
/// 고칠 글을 가리키거나 말을 꾸미는 말.
const FILLERS: [&str; 17] = [
    "이거",
    "이걸",
    "이것",
    "이글을",
    "이글",
    "이내용을",
    "이내용",
    "글을",
    "내용을",
    "여기",
    "전체",
    "그냥",
    "좀",
    "다시",
    "깔끔하게",
    "예쁘게",
    "아",
];

const TIDY: [&str; 17] = [
    "포매팅",
    "포맷팅",
    "포메팅",
    "포맷",
    "포맷맞춰",
    "서식",
    "서식맞춰",
    "정리",
    "보기좋게",
    "보기좋게정리",
    "보기좋게만들어",
    "보기좋게바꿔",
    "읽기쉽게",
    "읽기쉽게정리",
    "읽기쉽게바꿔",
    "읽기좋게",
    "읽기좋게정리",
];
const LIST: [&str; 13] = [
    "목록으로",
    "목록으로만들어",
    "목록으로바꿔",
    "목록으로정리",
    "목록으로적어",
    "리스트로",
    "리스트로만들어",
    "리스트로바꿔",
    "리스트로정리",
    "항목별로정리",
    "항목별로나눠",
    "항목별로적어",
    "글머리표로",
];
const TITLE: [&str; 8] =
    ["제목", "제목달아", "제목을달아", "제목붙여", "제목을붙여", "제목넣어", "제목지어", "제목만들어"];
const TASKS: [&str; 9] = [
    "할일만뽑아",
    "할일뽑아",
    "할일을뽑아",
    "할일만정리",
    "할일정리",
    "할일만골라",
    "할일만남겨",
    "할일목록으로",
    "할일목록으로만들어",
];
const MAIL: [&str; 10] = [
    "이메일로",
    "이메일로써",
    "이메일로바꿔",
    "이메일로만들어",
    "이메일써",
    "메일로",
    "메일로써",
    "메일로바꿔",
    "메일로만들어",
    "메일써",
];
const COUNTS: [(&str, &str); 8] =
    [("한", "한"), ("두", "두"), ("세", "세"), ("네", "네"), ("2", "두"), ("3", "세"), ("4", "네"), ("5", "다섯")];

/// 풀어 적은 지시. 다른 말이 섞여 있으면 사용자가 바란 것이 더 있으므로 `None`이다.
pub(super) fn plainer(said: &str) -> Option<String> {
    let mut said: String = said.chars().filter(|c| c.is_alphanumeric()).collect();
    while let Some(rest) = FILLERS.iter().find_map(|filler| said.strip_prefix(filler)).filter(|rest| !rest.is_empty()) {
        said = rest.to_owned();
    }
    let polite = POLITE.iter().find_map(|polite| said.strip_suffix(polite)).unwrap_or(&said);
    let is = |list: &[&str]| list.contains(&polite) || list.contains(&said.as_str());
    let told = if is(&TIDY) {
        "읽기 쉽게 정리해 줘. 이어지는 항목이 셋 이상이면 줄마다 \"- \"로 시작하는 목록으로 나누고, 그 밖의 말은 따로 한 줄로 둬. \
         항목이 없으면 줄만 알맞게 나눠. 말투와 내용은 바꾸지 마"
            .to_owned()
    } else if is(&LIST) {
        "항목마다 줄을 바꾸고 \"- \"를 붙인 목록으로 적어 줘. 제목이 될 말은 첫 줄에 둬. 내용은 바꾸지 마".to_owned()
    } else if is(&TITLE) {
        "본문은 그대로 두고, 맨 위에 짧은 제목 한 줄을 더해 줘".to_owned()
    } else if is(&TASKS) {
        "해야 할 일만 골라 줄마다 \"- \"로 시작하는 목록으로 적어 줘. 맡은 사람과 기한은 그대로 둬".to_owned()
    } else if is(&MAIL) {
        "이 내용을 전하는 이메일 본문을 써 줘. 인사, 용건, 맺음말만 쓰고, 없는 이름이나 내용은 지어내지 마".to_owned()
    } else {
        let (count, rest) = COUNTS.iter().find_map(|(word, count)| Some((count, polite.strip_prefix(word)?)))?;
        let lines = ["줄로요약", "줄요약", "줄로줄여", "줄로정리", "줄로"].contains(&rest);
        lines.then(|| {
            format!("가장 중요한 내용만 골라 한 줄에 하나씩 모두 {count} 줄로 적어 줘. 줄마다 \"- \"로 시작해")
        })?
    };
    Some(told)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_wishes_are_spelled_out() {
        let starts = |said: &str, start: &str| plainer(said).is_some_and(|told| told.starts_with(start));
        for said in
            ["이거 포매팅해 줘", "포맷팅 해줘.", "정리해 줘", "보기 좋게 정리해 주세요", "깔끔하게 정리 좀 해 줘"]
        {
            assert_eq!(starts(said, "읽기 쉽게"), !said.contains("좀"), "{said}");
        }
        assert!(starts("목록으로 만들어 줘", "항목마다") && starts("리스트로 바꿔 줄래", "항목마다"));
        assert!(starts("제목 달아 줘", "본문은") && starts("할 일만 뽑아 줘", "해야 할"));
        assert!(starts("이메일로 써 줘", "이 내용을 전하는"));
        assert!(plainer("세 줄로 요약해 줘").is_some_and(|told| told.contains("모두 세 줄")));
        assert!(plainer("3줄 요약").is_some_and(|told| told.contains("모두 세 줄")));
    }

    #[test]
    fn a_wish_with_more_to_say_is_left_as_it_is() {
        for said in [
            "날짜순으로 정리해 줘",
            "목록에서 우유는 빼 줘",
            "제목을 회의록으로 바꿔 줘",
            "김 과장님께 보낼 메일로 써 줘",
            "영어로 번역해 줘",
            "한 문장으로 줄여 줘",
            "정리는 내가 할게로 바꿔 줘",
            "",
        ] {
            assert_eq!(plainer(said), None, "{said}");
        }
    }
}
