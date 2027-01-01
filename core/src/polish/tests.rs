use super::*;

/// 형식은 `core/tests/polish.tsv`의 머리말에 있다.
#[test]
fn every_case_is_judged_as_written() {
    let mut wrong = Vec::new();
    for line in include_str!("../../tests/polish.tsv").lines().filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let cells: Vec<String> = line.split('\t').map(|cell| cell.replace("\\n", "\n")).collect();
        let [wanted, said, tidied] = &cells[..] else { panic!("three columns: {line}") };
        let result = check(said, tidied);
        if (wanted == "받음") != result.is_ok() {
            wrong.push(format!("{wanted} {result:?}\n  < {said}\n  > {tidied}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn a_doubtful_answer_leaves_what_was_said() {
    assert_eq!(check_wide("음, 내일 세 시에 봐요.", "내일 3시에 봐요"), Ok(()));
    assert!(check_wide("내일 세 시에 봐요.", "내일 네 시에 봐요.").is_err());
    assert!(check_wide("네.", "").is_err());
}

#[test]
fn the_reason_tells_what_changed() {
    assert!(matches!(check("부로콜리 사 와.", "브로콜리 사 와."), Err(Fault::Spelled(..))));
    assert!(matches!(check("회의가 있어.", "회의는 있어."), Err(Fault::Ending(..))));
    assert!(matches!(check("내일 봐.", "내일 꼭 봐."), Err(Fault::Added(_))));
    assert!(matches!(check("내일 꼭 봐.", "내일 봐."), Err(Fault::Removed(_))));
    assert_eq!(check("내일 가요.", "내일 가요?"), Err(Fault::Question));
}

/// 되풀이가 많은 글은 뺄 방법이 많다. 자리마다 한 번만 계산하지 않으면 몇 초씩 걸리고, 아주 긴 글은 스택을 넘긴다.
#[test]
fn a_long_text_is_left_alone() {
    let repeated = |word: &str, count: usize| vec![word; count].join(" ");
    assert_eq!(check(&repeated("오늘", 101), &repeated("오늘", 100)), Err(Fault::TooLong));
    let long = (0..20_000).map(|at| format!("낱말{at}")).collect::<Vec<_>>().join(" ");
    assert!(check_wide(&long, "낱말").is_err());
    assert!(!worth(&long, Some("ko")));
    // 한도 안의 가장 나쁜 글. 시간은 `polish time`으로 잰다.
    let _ = check(&repeated("오늘", 100), &repeated("오늘", 50));
    assert!(worth(&repeated("오늘", 100), Some("ko")));
}

/// 고쳐 말한 쪽을 지우고 잘못 말한 값을 남긴 답은 하나도 받아들이지 않는다.
#[test]
fn what_was_corrected_to_is_never_dropped() {
    const VALUES: [(&str, &str); 9] = [
        ("화요일", "수요일"),
        ("내일", "모레"),
        ("3월 4일", "3월 5일"),
        ("2시", "3시"),
        ("오전 9시", "오후 2시"),
        ("8천 원", "9천 원"),
        ("두 명", "세 명"),
        ("3층", "5층"),
        ("서울역", "용산역"),
    ];
    const CUES: [&str; 14] = [
        "아니",
        "아니,",
        "아니 아니",
        "아 아니",
        "아니다",
        "아니지",
        "정정할게요",
        "정정합니다.",
        "잘못 말했어요",
        "아 죄송합니다",
        "앗 미안",
        "아니 죄송합니다",
        "아, 죄송해요,",
        "아니 참",
    ];
    // 앞의 것은 말한 글이고 뒤의 것은 잘못 말한 쪽을 남긴 글이다.
    const SHAPES: [(&str, &str); 10] = [
        ("{a}에 보자. {c} {b}.", "{a}에 보자."),
        ("{a}에 보자 {c} {b}.", "{a}에 보자."),
        ("{a}에 보자, {c} {b}에 보자.", "{a}에 보자."),
        ("{a}, {c} {b}에 보자.", "{a}에 보자."),
        ("{a} {c} {b}에 보자.", "{a}에 보자."),
        ("{a}에 출발해. {c} {b}에.", "{a}에 출발해."),
        ("{a}로 해 줘. {c} {b}로. 고마워.", "{a}로 해 줘. 고마워."),
        ("{a}요. {c} {b}요.", "{a}요."),
        ("모두 {a}이에요. {c} {b}이에요.", "모두 {a}이에요."),
        ("{a}까지 와. {c} {b}까지 와. 늦지 마.", "{a}까지 와. 늦지 마."),
    ];
    let mut passed = Vec::new();
    for (a, b) in VALUES {
        for cue in CUES {
            for (said, kept) in SHAPES {
                let fill = |text: &str| text.replace("{a}", a).replace("{b}", b).replace("{c}", cue);
                let (said, kept) = (fill(said), fill(kept));
                // 규칙을 거친 글과 거치지 않은 글
                let refined = crate::refine::refine(&said, &[], None, crate::refine::Rules::ALL).text;
                for said in [said, refined] {
                    let last = |text: &str| text.contains(b);
                    if last(&said) && check(&said, &kept).is_ok() {
                        passed.push(format!("{said} -> {kept}"));
                    }
                }
            }
        }
    }
    for (said, kept) in [
        ("Let's meet at five. No, six.", "Let's meet at five."),
        ("Let's meet at 5. Wait, 6.", "Let's meet at 5."),
        ("It costs 30 dollars, sorry, 40 dollars.", "It costs 30 dollars."),
        ("The train is at 3. Actually, 4.", "The train is at 3."),
        ("会議は九時です。いや、十時です。", "会議は九時です。"),
        ("九時、いや、十時です。", "九時です。"),
    ] {
        if check(said, kept).is_ok() {
            passed.push(format!("{said} -> {kept}"));
        }
    }
    assert!(passed.is_empty(), "{} passed: {passed:#?}", passed.len());
}

/// 군말과 끝에서 되풀이한 말은 넓은 확인에서만 뺄 수 있다.
#[test]
fn words_that_add_nothing_may_go_only_in_the_wide_check() {
    let taken = [
        ("그러니까 값은 괜찮은데 좀 뭐 포장이 약하더라고요.", "값은 괜찮은데 포장이 약하더라고요."),
        ("아 저기 이제 계획서를 좀 약간 수정을 해야 될 것 같아요.", "계획서를 좀 수정해야 될 것 같아요."),
        ("그게 창문이 안 닫히는 게 아니라 뻑뻑해요.", "창문이 안 닫히는 게 아니라 뻑뻑해요."),
        ("입구는 뒤쪽에 있어요 뒤쪽에.", "입구는 뒤쪽에 있어요."),
        ("제가 하고 싶은 말은 뭐냐면 그 일을 미루자는 거예요.", "제가 하고 싶은 말은 그 일을 미루자는 거예요."),
        ("아 그 뭐냐 지난번에 갔던 식당 아직 해?", "지난번에 갔던 식당 아직 해?"),
        ("모임을 4시에 하기로 했어요, 4시에.", "모임을 4시에 하기로 했어요."),
        ("So, I think we could like, move it to tomorrow.", "I think we could move it to tomorrow."),
    ];
    let left = [
        ("뭐 먹을래.", "먹을래."),
        ("저기 앉아.", "앉아."),
        ("아 저기 앉아.", "앉아."),
        ("이제 저기 가자.", "가자."),
        ("저기 약간 남은 거 버려.", "남은 거 버려."),
        ("민아는 학교에 있고 준오는 집에 있어요 학교에.", "민아는 학교에 있고 준오는 집에 있어요."),
        ("저는 2시에 가고 동생은 3시에 가요 2시에.", "저는 2시에 가고 동생은 3시에 가요."),
        ("이제 못 가요.", "못 가요."),
        ("소금을 약간 넣어.", "소금을 넣어."),
        ("그게 좋아요.", "좋아요."),
        ("I like the red one.", "I the red one."),
        ("Things I like, like, pizza and movies.", "Things I pizza and movies."),
        ("그게 사실이 아니라고 했어요.", "사실이 아니라고 했어요."),
        ("비 온대. 그러니까 우산 챙겨.", "비 온대. 우산 챙겨."),
        ("아직 정하지 않았어요. 내일까지 알려 드릴게요.", "내일까지 알려 드릴게요."),
        ("5시까지는 못 가고 6시쯤 도착할 것 같아요.", "6시쯤 도착할 것 같아요."),
        ("오늘은 문을 닫고 내일은 열어요 오후에.", "오늘은 문을 닫고 내일은 열어요."),
        ("좋아요 좋아요.", "좋아요."),
    ];
    for (said, tidied) in taken {
        assert_eq!(check_wide(said, tidied), Ok(()), "{said}");
    }
    for (said, tidied) in left {
        assert!(check_wide(said, tidied).is_err(), "{said}");
    }
}

/// 낱말이 모두 같아도 문장이 나뉘는 자리가 옮겨 가면 뜻이 달라진다.
#[test]
fn a_word_never_moves_to_the_next_sentence() {
    let said = "제가 그 파일을 보냈거든요 어제. 확인해 보세요.";
    assert_eq!(check(said, "제가 그 파일을 보냈거든요. 어제 확인해 보세요."), Err(Fault::Moved));
    assert_eq!(check("저는 내일. 서울에 가요.", "저는 내일 서울에 가요."), Ok(()));
    assert_eq!(check("문은 열려 있습니다 그냥 들어오세요.", "문은 열려 있습니다. 그냥 들어오세요."), Ok(()));
}

#[test]
fn a_sentence_ended_by_an_echo_is_whole() {
    for text in [
        "회식은 다음 주로 미뤄졌대요 다음 주로",
        "강아지 산책은 내가 시켰어 강아지 산책은",
        "오늘까지 내야 돼 오늘까지",
        "버스가 안 와 버스가",
        "다음 정류장에서 내리면 돼 응 다음 정류장에서",
    ] {
        assert!(worth(text, Some("ko")) && !hangs(text), "{text}");
    }
    // 뒤에 말이 이어진다.
    for text in ["저는 다음 주부터", "형은 내일 가고 누나는", "우유는 샀어 계란은"] {
        assert!(hangs(text), "{text}");
    }
}
