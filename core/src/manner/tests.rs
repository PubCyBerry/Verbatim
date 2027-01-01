use super::*;

/// 글을 하나씩 센 뒤의 표.
fn counted(texts: &[&str]) -> String {
    let mut manner = Manner::default();
    texts.iter().for_each(|text| manner.count(text));
    serde_json::to_string(&manner).unwrap()
}

#[test]
fn endings_and_marks_are_counted_by_place() {
    for (text, table) in [
        ("벌써 먹었오...", r#"{"반말 짧은 글":[0,0,1],"어":[0,1]}"#),
        ("내일 봐용~", r#"{"요":[0,1],"요 짧은 글":[0,0,0,1]}"#),
        ("감사합니다", r#"{"니다 짧은 글":[1],"다":[1]}"#),
        ("넵!", r#"{"네":[0,0,1],"요 짧은 글":[0,0,0,0,1]}"#),
        ("퇴근ㅋㅋ", r#"{"명사 짧은 글":[0,0,0,0,0,1]}"#),
        ("이제 나왔어. 이따 저녁에 다시 연락할게요", r#"{"어":[1],"요":[1],"요 긴 글":[1]}"#),
        // 묻는 글, 남의 말, 말끝이 아닌 명사.
        ("밥 먹었어?", "{}"),
        ("엄마가 \"늦었오\"", "{}"),
        ("사용", r#"{"명사 짧은 글":[1]}"#),
        // 번호와 링크가 든 글.
        ("3시에 봤오", "{}"),
        ("example.com 봤오", "{}"),
        ("", "{}"),
    ] {
        assert_eq!(counted(&[text]), table, "{text}");
    }
}

#[test]
fn a_changed_habit_is_followed() {
    let mut manner = Manner::default();
    (0..500).for_each(|_| manner.count("벌써 먹었어"));
    (0..300).for_each(|_| manner.count("벌써 먹었오"));
    let counts = &manner.0["어"];
    assert!(counts.iter().sum::<u32>() < FULL && counts[1] > counts[0] * 4, "{counts:?}");
}

#[test]
fn only_a_swapped_ending_is_counted_as_a_fix() {
    for (from, to, table) in [
        ("수고했어.", "수고했오.", r#"{"어":[0,3]}"#),
        ("좋아용", "좋아요", r#"{"요":[3]}"#),
        ("수고했어", "먹었오", "{}"),
        ("했어", "했어요", "{}"),
        ("회의", "회의용", "{}"),
    ] {
        let mut manner = Manner::default();
        manner.fixed(from, to);
        assert_eq!(serde_json::to_string(&manner).unwrap(), table, "{from} {to}");
        assert_eq!(is_ending(from, to), table != "{}");
    }
}
