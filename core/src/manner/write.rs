//! 받아쓴 글을 센 버릇대로 적는다.

use super::{MARKS, Manner, closing, sentences};
use crate::{lessons::Lesson, manner::spot::SPOTS};

/// 이만큼 세기 전에는 바꾸지 않는다.
const ENOUGH: u32 = 20;

/// 한 표기가 이만큼(%)을 넘어야 바꾼다. 높이는 말은 틀렸을 때의 부담이 커서 더 높다.
const MOSTLY: u32 = 80;
const MOSTLY_POLITE: u32 = 90;

/// 되돌린 글은 이만큼 친 것으로 센다. 그 버릇은 [`ENOUGH`]까지만 남기므로, 오래 쓴 버릇도 두 번 되돌리면 쉰다.
const UNDONE: u32 = 3;

/// 자리마다 화면에 보일 보기. 앱에 든 글이고 사용자가 쓴 것이 아니다.
const SAMPLES: [(&str, &str); 14] = [
    ("어", "수고했어"),
    ("요", "좋아요"),
    ("다", "감사합니다"),
    ("네", "네"),
    ("응", "응"),
    ("야", "갈 거야"),
    ("반말 짧은 글", "다 왔어"),
    ("반말 긴 글", "아까 역 앞에서 친구 만났어"),
    ("요 짧은 글", "내일 봐요"),
    ("요 긴 글", "내일 저녁에 같이 밥 먹어요"),
    ("니다 짧은 글", "고맙습니다"),
    ("니다 긴 글", "내일 아침에 다시 연락드리겠습니다"),
    ("명사 짧은 글", "퇴근"),
    ("명사 긴 글", "이번 주 토요일 저녁 여섯 시 반"),
];

#[rustfmt::skip]
/// 이런 말이 있는 글은 바꾸지 않는다. 슬프거나 다친 소식에 장난스러운 말끝이나 "~"가 붙으면 크게 틀린다. 기쁜 글이 걸려도 받아쓴 그대로일
/// 뿐이므로 넓게 둔다.
const GRAVE: [&str; 96] = [
    "돌아가셨", "돌아가신", "돌아가실", "세상을 떠", "세상 떠", "떠나보", "하늘나라", "별세", "사망", "숨졌", "숨을 거", "눈을 감", "임종", "운명하", "장례", "부고", "빈소", "조문", "발인", "명복", "상중", "유가족", "조의", "화장터", "위독", "중환자", "중태", "말기", "투병", "의식이 없", "의식을 잃", "암이", "암으로", "암 진단", "암에 걸", "수술", "입원", "응급실", "구급차", "사고", "다쳤", "다쳐", "다친", "부러졌", "골절", "쓰러졌", "쓰러지", "쓰러지셨", "편찮", "실종", "참사", "유산했", "이혼", "파혼", "안락사", "무지개다리", "상가에", "문상", "조의금", "부의금", "영정", "추모", "유골", "납골", "봉안당", "사별", "유언", "시한부", "호스피스", "안치", "입관", "상을 당", "삼일장", "초상을", "죽었", "죽은", "죽을 고비", "별이 됐", "별이 되", "하늘로 갔", "하늘로 떠", "천국", "먼저 갔", "마지막 인사", "부상", "화상을", "출혈", "재활", "항암", "수혈", "뇌졸중", "심정지", "유산", "파산", "해고", "구속",
];

impl Manner {
    /// 문장마다 말끝을 버릇대로 바꾼 글. 문장의 끝을 알 수 있게 부호를 빼기 전의 글을 넘긴다.
    pub fn endings(&self, text: &str) -> String {
        let mut out = text.to_owned();
        if is_grave(text) {
            return out;
        }
        // 뒤에서부터 바꾸면 앞의 자리가 밀리지 않는다.
        for sentence in sentences(text).rev() {
            let Some((spot, _, range)) = sentence.end() else { continue };
            if let Some(habit) = self.habit(spot.forms()[0]) {
                out.replace_range(range, spot.forms()[habit]);
            }
        }
        out
    }

    /// 다 말한 글 `text`의 끝에 버릇대로 붙일 부호. 이미 부호가 있으면 `None`이다. `drops`면 느낌표는 붙이지 않는다.
    pub fn mark(&self, text: &str, drops: bool) -> Option<&'static str> {
        // 링크나 번호로 끝난 글에 붙이면 그 일부가 된다.
        let hangul = text.chars().next_back().is_some_and(|c| ('가'..='힣').contains(&c));
        let (place, 0) = closing(text).filter(|_| hangul && !text.contains('\n') && !is_grave(text))? else {
            return None;
        };
        let mark = MARKS[self.habit(&place)?];
        (["...", "~"].contains(&mark) || mark == "!" && !drops).then_some(mark)
    }

    /// 사용자가 `worn`으로 바꾼 글을 `heard`로 되돌렸다. 그렇게 적은 것으로 센다.
    pub fn undone(&mut self, worn: &str, heard: &str) {
        for (new, old) in sentences(worn).zip(sentences(heard)) {
            if let (Some((spot, new, _)), Some((same, old, _))) = (new.end(), old.end())
                && spot == same
                && new != old
            {
                self.turn_back(spot.forms()[0], new, old);
            }
        }
        if let (Some((_, new)), Some((place, old))) = (closing(worn), closing(heard))
            && new > 1
            && new != old
        {
            self.turn_back(&place, new, old);
        }
    }

    fn turn_back(&mut self, place: &str, new: usize, old: usize) {
        if let Some(count) = self.0.get_mut(place).and_then(|counts| counts.get_mut(new)) {
            *count = ENOUGH.min(*count);
        }
        self.add(place, old, UNDONE);
    }

    /// 표준과 다르게 배운 것. 고친 낱말과 같은 모양으로 보인다.
    pub fn lessons(&self) -> Vec<Lesson> {
        let learned = |(place, _): &(&str, &str)| self.habit(place).and_then(|habit| lesson(place, habit));
        SAMPLES.iter().filter_map(learned).collect()
    }

    /// [`Self::lessons`]의 하나를 잊는다. 그런 것이 아니면 false.
    pub fn forget(&mut self, wrong: &str, right: &str) -> bool {
        find_lesson(wrong, right).is_some_and(|(place, _)| self.0.remove(place).is_some())
    }

    /// 잊은 것을 되돌린다. 막 배운 것과 같아진다.
    pub fn restore(&mut self, wrong: &str, right: &str) -> bool {
        find_lesson(wrong, right).is_some_and(|(place, choice)| {
            self.add(place, choice, ENOUGH);
            true
        })
    }

    /// 이 자리에서 늘 쓰는 것의 차례. 아직 모르면 `None`이다.
    fn habit(&self, place: &str) -> Option<usize> {
        let counts = self.0.get(place)?;
        let all: u32 = counts.iter().sum();
        let polite = ["요", "니다", "다", "네"].contains(&place.split(' ').next()?);
        let mostly = if polite { MOSTLY_POLITE } else { MOSTLY };
        counts.iter().position(|count| all >= ENOUGH && count * 100 > all * mostly)
    }
}

/// `place`에서 `choice`를 쓰는 버릇의 보기. 표준이거나 붙이지 않는 부호면 `None`이다.
fn lesson(place: &str, choice: usize) -> Option<Lesson> {
    let (_, sample) = SAMPLES.iter().find(|(known, _)| *known == place)?;
    let right = match SPOTS.iter().find(|spot| spot.forms()[0] == place) {
        Some(spot) => sample.strip_suffix(place)?.to_owned() + spot.forms().get(choice).filter(|_| choice > 0)?,
        None => (*sample).to_owned() + MARKS.get(choice).filter(|mark| ["...", "~", "!"].contains(*mark))?,
    };
    Some(Lesson::new(sample, &right))
}

fn find_lesson(wrong: &str, right: &str) -> Option<(&'static str, usize)> {
    SAMPLES.iter().find_map(|&(place, _)| {
        let is = |choice: &usize| lesson(place, *choice).is_some_and(|one| one.wrong == wrong && one.right == right);
        Some((place, (0..MARKS.len()).find(is)?))
    })
}

fn is_grave(text: &str) -> bool {
    GRAVE.iter().any(|word| text.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::marks::Marks;

    /// 표준 표기로 적은, 메신저에 칠 만한 글.
    const TYPED: [&str; 60] = [
        "지하철",
        "회의",
        "도착",
        "집",
        "운동",
        "야근",
        "낮잠",
        "산책",
        "나 이제 나왔어",
        "퇴근",
        "아까 그거 봤어",
        "벌써 먹었어",
        "조금 늦겠어",
        "버스 탔어",
        "그 집은 문을 닫았어 다른 데로 가자",
        "다 왔어",
        "방금 일어났어",
        "점심",
        "어제 산 책을 벌써 다 읽었어",
        "표는 내가 끊었어",
        "비 그쳤어",
        "우산 챙겼어",
        "집이야",
        "엄마한테 말했어",
        "오늘은 일찍 끝났어",
        "졸려",
        "사진 보냈어",
        "커피 샀어",
        "저 지금 가요",
        "그 노래 좋아요",
        "내일은 제가 갈게요",
        "사진 잘 나왔네요",
        "조금만 기다려 주세요",
        "고마워요",
        "저는 따뜻한 거 마실래요",
        "표는 제가 끊을게요",
        "비가 많이 와요",
        "이따 전화할게요",
        "여기 정말 예뻐요",
        "저도 그렇게 생각해요",
        "주말에는 집에 있어요",
        "그 가게는 일찍 닫아요",
        "강아지가 자요",
        "오늘은 좀 추워요",
        "지금 회의 중이에요",
        "잘 받았어요",
        "먼저 드세요",
        "내일 봐요",
        "오늘 저녁에는 집에서 김치찌개 끓여 먹었어",
        "아까 역 앞에서 고등학교 때 친구를 만났어",
        "주말에 볼 영화 표는 내가 미리 예매했어",
        "새로 산 의자가 생각보다 훨씬 편해서 놀랐어",
        "내일 비가 온다고 해서 우산을 가방에 넣었어",
        "그 책은 도서관에 벌써 돌려주고 왔어",
        "버스가 안 와서 한참 동안 정류장에 서 있었어요",
        "제가 내일 아침에 다시 확인하고 알려 드릴게요",
        "그 식당은 예약을 안 하면 오래 기다려야 해요",
        "지난번에 빌린 책은 이번 주 안에 가져다드릴게요",
        "생각보다 일이 일찍 끝나서 지금 집에 가고 있어요",
        "요즘 저녁마다 강아지랑 공원을 한 바퀴씩 걸어요",
    ];

    /// `name`의 버릇대로 친 글을 여섯 번씩 보냈다. 스무 번에 한 번쯤은 버릇대로 치지 않는다.
    fn person(name: &str) -> Manner {
        let mut manner = Manner::default();
        for (i, typed) in TYPED.iter().cycle().take(TYPED.len() * 6).enumerate() {
            let short = typed.chars().filter(|c| !c.is_whitespace()).count() <= 10;
            let past =
                typed.replace("났어", "났오").replace("었어", "었오").replace("았어", "았오").replace("했어", "했오");
            let past = ["왔", "봤", "겠", "탔", "쳤", "겼", "냈", "샀"]
                .iter()
                .fold(past, |text, stem| text.replace(&format!("{stem}어"), &format!("{stem}오")));
            let past = if typed.ends_with('요') { (*typed).to_owned() } else { past };
            let text = match name {
                _ if i % 23 == 0 => (*typed).to_owned(),
                "가" => past + if short && !typed.ends_with('요') { "..." } else { "" },
                "나" => typed.strip_suffix('요').map_or((*typed).to_owned(), |stem| format!("{stem}용")) + "~",
                _ => (*typed).to_owned(),
            };
            manner.count(&text);
        }
        manner
    }

    /// 앱이 하는 차례대로 한다. 말끝을 바꾸고, 문장 끝의 부호를 빼고, 끝의 부호를 붙인다.
    fn write(manner: &Manner, said: &str) -> String {
        let bare = Marks::ENDS.strip(&manner.endings(said), &[]);
        let mark = manner.mark(&bare, true).unwrap_or_default();
        bare + mark
    }

    fn typed(texts: &[(u32, &str)]) -> Manner {
        let mut manner = Manner::default();
        texts.iter().for_each(|(times, text)| (0..*times).for_each(|_| manner.count(text)));
        manner
    }

    #[test]
    fn dictated_text_is_written_in_the_manner_of_its_person() {
        let texts = include_str!("../../tests/manner.tsv");
        for line in texts.lines().filter(|line| !line.starts_with('#') && !line.is_empty()) {
            let [name, _, said, wanted] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("{line}") };
            assert_eq!(write(&person(name), said), wanted, "{name} {said}");
        }
    }

    #[test]
    fn a_habit_is_used_only_after_enough_and_mostly_the_same() {
        for (texts, said, written) in [
            (&[(19, "다 왔오")][..], "다 끝났어", "다 끝났어"),
            (&[(20, "다 왔오")], "다 끝났어", "다 끝났오"),
            (&[(30, "다 왔오"), (10, "다 왔어")], "다 끝났어", "다 끝났어"),
            // 높이는 말은 더 많이 그래야 한다.
            (&[(34, "감사합니당"), (6, "감사합니다")], "고맙습니다", "고맙습니다"),
            (&[(38, "감사합니당"), (2, "감사합니다")], "고맙습니다", "고맙습니당"),
            // 웃음과 마침표는 붙이지 않는다.
            (&[(40, "퇴근 ㅎㅎ")], "도착", "도착"),
            (&[(40, "퇴근.")], "도착", "도착"),
            (&[(40, "퇴근!")], "도착", "도착"),
        ] {
            assert_eq!(write(&typed(texts), said), written, "{texts:?}");
        }
        assert_eq!(typed(&[(40, "퇴근!")]).mark("도착", false), Some("!"));
    }

    /// 음성 모델이 물음표를 빠뜨려도 묻는 글에는 "..."을 붙이지 않는다.
    #[test]
    fn questions_without_a_question_mark_are_left_alone() {
        let manner = person("가");
        for text in ["언제 도착했어", "왜 안 왔어", "어떻게 됐어", "이제 도착했어?"] {
            assert_eq!(write(&manner, text), text);
        }
    }

    #[test]
    fn undoing_a_few_times_ends_the_habit() {
        let mut manner = Manner::default();
        for typed_times in [30, 190] {
            manner = typed(&[(typed_times, "다 왔오...")]);
            for _ in 0..2 {
                assert_eq!(write(&manner, "다 끝났어"), "다 끝났오...", "{typed_times}");
                manner.undone("다 끝났오...", "다 끝났어");
            }
            assert_eq!(write(&manner, "다 끝났어"), "다 끝났어", "{typed_times}");
        }
        // 존댓말의 끝은 한 번이면 쉰다.
        let mut polite = typed(&[(190, "내일 봐용")]);
        polite.undone("지금 가용", "지금 가요");
        assert_eq!(write(&polite, "지금 가요"), "지금 가요");
        // 말투가 아닌 것을 되돌린 것은 세지 않는다.
        let before = manner.clone();
        manner.undone("내일 3시에 봐", "음 내일 세 시에 봐");
        assert_eq!(manner, before);
    }

    #[test]
    fn what_was_learned_is_shown_forgotten_and_put_back() {
        let mut manner = typed(&[(30, "다 왔오..."), (30, "내일 봐용~")]);
        let shown = |manner: &Manner| manner.lessons().into_iter().map(|one| one.right).collect::<Vec<_>>();
        assert_eq!(shown(&manner), ["수고했오", "좋아용", "다 왔어...", "내일 봐요~"]);
        for lesson in manner.lessons() {
            assert!(manner.forget(&lesson.wrong, &lesson.right));
            assert!(!manner.lessons().contains(&lesson) && !manner.forget(&lesson.wrong, &lesson.right));
            assert!(manner.restore(&lesson.wrong, &lesson.right) && manner.lessons().contains(&lesson));
        }
        assert!(!manner.forget("가운누리", "가온누리") && !manner.restore("가운누리", "가온누리"));
    }
}
