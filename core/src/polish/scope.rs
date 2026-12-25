//! 낱말이 모두 말한 것이어도, 나눈 줄에서 뜻이 달라졌는지 본다.
//!
//! "작품을 만지고 사진을 찍고 음식을 먹으면 안 됩니다"를 줄로 나누면 "안 됩니다"가 마지막 줄에만 남아 앞의 두 줄은 하라는 말이 된다.
//! 말한 낱말이 모두 있어 사용자가 알아채기 어렵다. 마지막에 한 번 말한 끝말과, 앞에서 한 번 말한 사람, 조건, 기한이 여러 항목에 걸리면
//! 항목마다 다시 적지 않은 답을 버린다. 걸리는지 갈리면 걸리는 것으로 본다.

use std::ops::Range;

use super::{
    Fault,
    facts::stem::kin,
    parts::{Part, parts},
    slip::slips,
};
use crate::{
    refine::words::{has_hangul, is_hangul},
    rewrite::facts::Value,
};

/// 답의 한 줄.
pub struct Line<'a> {
    pub kind: Kind,
    pub parts: Vec<Part<'a>>,
    pub text: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 목록 바로 앞의 줄.
    Lead,
    Item,
    /// 목록 앞뒤의 문장.
    Plain,
}

/// 줄 앞의 목록 표시를 떼고 남은 글. 번호이면 그 수도 돌려준다.
fn unmarked(line: &str) -> Option<(Option<usize>, &str)> {
    if let Some(rest) = ["- ", "• ", "* "].iter().find_map(|mark| line.strip_prefix(mark)) {
        return Some((None, rest.trim()));
    }
    let digits = line.find(|c: char| !c.is_ascii_digit())?;
    let rest = line[digits..].strip_prefix(". ").or_else(|| line[digits..].strip_prefix(") "))?;
    Some((Some(line[..digits].parse().ok()?), rest.trim()))
}

/// 낱말은 그대로인데 뜻이 뒤집힌 답([`slips`])과, 줄을 나눈 답 `answer`에서 한 번 말한 끝말, 사람, 조건, 기한이 걸리는 자리가 달라진 답을
/// 막는다. 막기만 하고 말한 사실이 그대로인지는 보지 않으므로 [`accept`](super::accept)가 받은 답에만 쓴다.
pub fn check(said: &str, answer: &str) -> Result<(), Fault> {
    caught(said, answer).first().map_or(Ok(()), |caught| Err(Fault::Scope(caught.why)))
}

/// 막는 까닭 하나.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caught {
    pub why: &'static str,
    /// 답의 몇 번째 줄이 걸렸는지. 빈 줄도 세고 0부터 시작한다. 그 줄만 말한 글로 되돌리면 되는 까닭에만 있다.
    pub line: Option<usize>,
}

/// 막는 까닭을 모두.
pub fn caught(said: &str, answer: &str) -> Vec<Caught> {
    let raw: Vec<(usize, &str)> =
        answer.lines().map(str::trim).enumerate().filter(|(_, line)| !line.is_empty()).collect();
    let first = raw.iter().position(|(_, line)| unmarked(line).is_some());
    let (numbers, lines): (Vec<usize>, Vec<Line>) = raw
        .iter()
        .enumerate()
        .map(|(at, (number, line))| {
            let item = unmarked(line);
            let kind = match item {
                Some(_) => Kind::Item,
                None if Some(at + 1) == first => Kind::Lead,
                None => Kind::Plain,
            };
            let text = item.map_or(*line, |(_, text)| text);
            (*number, Line { kind, parts: parts(text), text })
        })
        .filter(|(_, line)| !line.parts.is_empty())
        .unzip();
    let old = parts(said);
    let new: Vec<(usize, &Part)> =
        lines.iter().enumerate().flat_map(|(at, line)| line.parts.iter().map(move |part| (at, part))).collect();
    let pairs = pairs(&old, &new);
    let mut found = slips(&old, &new, &pairs);
    if first.is_some() {
        let spans = spans(old.len(), &new, &pairs, lines.len());
        found.extend(drops_deed(&old, &lines, &spans, &pairs).into_iter().map(|at| ("빠진 동사", Some(at))));
        found.extend((0..lines.len()).filter(|&at| cuts(&lines[at])).map(|at| ("끊긴 항목", Some(at))));
        found.extend(leaves_name(&old, &lines, &spans).into_iter().map(|at| ("이어진 이름", Some(at))));
        found.extend(breaks(&old, &lines, &spans));
    }
    found.into_iter().map(|(why, line)| Caught { why, line: line.map(|at| numbers[at]) }).collect()
}

/// 이름만 남은 항목이 다음 항목과 함께 말한 것인지 본다. "설거지랑 빨래는 내가 하고"를 "설거지", "빨래: 내가"로 적으면 설거지를 누가
/// 하는지 알 수 없다.
fn leaves_name(old: &[Part], lines: &[Line], spans: &[Range<usize>]) -> Vec<usize> {
    let said = |at: usize| &old[spans[at].clone()];
    // "취소하고"와 "거실하고"는 가를 수 없어 "하고"는 보지 않는다. "사과"와 "치과"의 "과"는 조사가 아니다.
    const NOUNS: [&str; 9] = ["사과", "치과", "내과", "외과", "안과", "결과", "효과", "학과", "통과"];
    let joins = |part: &Part| {
        ["랑", "이랑", "과", "와"].contains(&part.josa()) && !NOUNS.iter().any(|noun| part.key.ends_with(noun))
    };
    // "낡은 이불", "검은 거"의 "은"은 조사가 아니다.
    const STEMS: [&str; 16] =
        ["낡", "검", "붉", "굵", "얇", "젊", "늙", "넓", "좁", "짧", "맑", "밝", "깊", "얕", "같", "늦"];
    // 다음 항목이 이름을 주제로 말을 맺었다. "빨래는 내가 하고"
    let tells = |at: usize| {
        // "안 쓰는 앱"의 "는"도 그렇다.
        let denied = |i: usize| i > 0 && ["안", "못"].contains(&said(at)[i - 1].key.as_str());
        let topic = said(at).iter().take(4).enumerate().position(|(i, part)| {
            ["은", "는"].contains(&part.josa()) && !describes(part) && !STEMS.contains(&part.stem()) && !denied(i)
        });
        topic.is_some_and(|topic| lines[at].parts.len() > topic + 1)
    };
    let mut left = Vec::new();
    for at in (1..lines.len()).rev() {
        let (before, now) = (&lines[at - 1], &lines[at]);
        if before.kind != Kind::Item || now.kind != Kind::Item {
            continue;
        }
        let bare = said(at - 1).last().is_some_and(joins)
            && !before.text.contains(':')
            && before.parts.len() == said(at - 1).len();
        // "의자랑 책상이랑 침대는 버리고"처럼 여럿을 이어 말했다.
        if bare && (tells(at) || left.last() == Some(&at)) {
            left.push(at - 1);
        }
    }
    left.reverse();
    left
}

/// 두 글에서 차례가 같은 낱말이 가장 많도록 맞춘 짝. 말한 글의 자리와 답의 자리다.
fn pairs(old: &[Part], new: &[(usize, &Part)]) -> Vec<(usize, usize)> {
    let same = |a: &Part, b: &Part| a.atoms == b.atoms || a.stem() == b.stem() || kin(&a.key, &b.key);
    let mut best = vec![vec![0_u16; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            let skip = best[i + 1][j].max(best[i][j + 1]);
            best[i][j] = if same(&old[i], new[j].1) { skip.max(best[i + 1][j + 1] + 1) } else { skip };
        }
    }
    let mut found = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        if same(&old[i], new[j].1) && best[i][j] == best[i + 1][j + 1] + 1 {
            found.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[i + 1][j] >= best[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    found
}

/// 항목이 "창문이 북향이라 좀"처럼 서술어를 잃고 끊겼는지 여부. "색종이"가 있어 "이"로 끝난 것은 보지 않는다.
fn cuts(line: &Line) -> bool {
    let Some(last) = line.parts.last().filter(|_| line.kind == Kind::Item) else { return false };
    let object = ["을", "를"].contains(&last.josa());
    let adverb = ["너무", "좀", "안", "못", "잘", "아주", "제일", "자꾸"].contains(&last.key.as_str());
    line.parts.len() > 1 && (object || adverb)
}

/// 다른 항목에는 할 일을 적었는데, 한 항목에서만 동사가 빠져 무엇을 할지 알 수 없는지 여부. "항공권 취소하고 숙소 예약하고"를 "항공권", "숙소
/// 예약"으로 적으면 항공권을 사는 일로 읽힌다.
fn drops_deed(old: &[Part], lines: &[Line], spans: &[Range<usize>], pairs: &[(usize, usize)]) -> Vec<usize> {
    // "살 거"나 "준비물" 아래에서는 "우유 사고", "컵 챙기고"의 동사가 빠져도 할 일이 그대로다.
    #[rustfmt::skip]
    const LIGHT: [&str; 18] = [
        "하고", "사고", "챙기고", "챙겨", "있고", "넣고", "가져가고", "가져오고", "필요하고", "그리고", "주고", "보고", "이고", "들고", "준비하고", "시키고", "주문하고", "쓰고",
    ];
    let kept = |at: usize| pairs.iter().any(|(from, _)| *from == at);
    let links = |at: usize| {
        let key = old[at].key.as_str();
        let copula =
            at > 0 && old[at - 1].key.ends_with(['은', '는']) || old[at].value.is_some() || key.ends_with("이고");
        key.ends_with('고') && key.chars().count() > 1 && !copula
    };
    let items: Vec<(usize, &Line, &Range<usize>)> = lines
        .iter()
        .zip(spans)
        .enumerate()
        .filter(|(_, (line, _))| line.kind == Kind::Item)
        .map(|(at, (line, span))| (at, line, span))
        .collect();
    let deed = |span: &Range<usize>| span.clone().rev().find(|&at| links(at));
    let keeps = items.iter().any(|(.., span)| deed(span).is_some_and(kept));
    let drops = |(_, line, span): &&(usize, &Line, &Range<usize>)| {
        // 목적어 바로 뒤의 동사만 본다. "항공권 취소하고"
        // "점심 식사"처럼 다른 말로 바꿔 적은 것은 빠진 것이 아니다.
        line.parts.len() <= 2
            && (*span).clone().filter(|&at| kept(at)).count() == line.parts.len()
            && deed(span).is_some_and(|at| {
                !kept(at) && at > span.start && kept(at - 1) && !LIGHT.contains(&old[at].key.as_str())
            })
    };
    items.iter().filter(|_| keeps).filter(drops).map(|(at, ..)| *at).collect()
}

/// 줄마다 말한 글의 어디를 적은 것인지. 버린 말은 앞줄의 것으로 본다.
fn spans(end: usize, new: &[(usize, &Part)], pairs: &[(usize, usize)], count: usize) -> Vec<Range<usize>> {
    let mut starts: Vec<Option<usize>> = vec![None; count];
    for (from, to) in pairs {
        starts[new[*to].0].get_or_insert(*from);
    }
    let mut next = end;
    let mut found = vec![0..0; count];
    for at in (0..count).rev() {
        let start = if at == 0 { 0 } else { starts[at].unwrap_or(next) };
        found[at] = start..next.max(start);
        next = start;
    }
    found
}

/// 줄마다 맞춘 말의 자리 `spans`로 보아, 나눈 줄에서 뜻이 달라졌는지 여부. 자리에는 다음 줄 앞까지 버린 말도 들어 있다.
fn breaks(old: &[Part], lines: &[Line], spans: &[Range<usize>]) -> Vec<(&'static str, Option<usize>)> {
    let from = lines.iter().position(|line| line.kind == Kind::Item).unwrap_or(0);
    let items: Vec<(&Line, &[Part])> = lines
        .iter()
        .zip(spans)
        .filter(|(line, _)| line.kind == Kind::Item)
        .map(|(line, span)| (line, &old[span.clone()]))
        .collect();
    let Some((last, before)) = items.split_last() else { return Vec::new() };
    let lead = lines.iter().zip(spans).find(|(line, _)| line.kind == Kind::Lead);
    let head = lead.map_or(&[][..], |(line, _)| &line.parts[..]);
    let lead = lead.map_or(&old[..0], |(_, span)| &old[span.clone()]);
    // 시각이 이어지는 일정에서는 시각이 없는 항목도 앞 시각의 일이 아니라 그다음 일이다.
    let hours = |line: &Line| line.parts.iter().take(2).any(|part| matches!(part.value, Some(Value::Time { .. })));
    let timeline = items.iter().filter(|(line, _)| hours(line)).count() > 1;
    let open = || before.iter().filter(|(_, said)| hangs(said));
    // "뛰지 말고 사진 찍지 말고 음식 먹지 않는 거"는 항목마다 부정했다.
    // 마지막 항목에 제 주어가 있으면 끝말은 그 항목의 것이다. "창문은 열지 않는 거야"
    // "첫째 … 둘째 …"로 나눠 말했으면 항목마다 제 말이 있다.
    const ORDERS: [&str; 6] = ["첫째", "둘째", "셋째", "첫번째", "두번째", "세번째"];
    let ordered = old.iter().filter(|part| ORDERS.iter().any(|word| part.key.starts_with(word))).count() > 1;
    let shared = !ordered && !owns(last.1);
    let done = |line: &Line, said: &[Part]| {
        is_past(said)
            && !said[said.len() - 1].key.ends_with("다가")
            && line.parts.last().is_some_and(|part| part.key.ends_with('기'))
    };
    let whole = [
        ("금지", shared && denies(last.1) && open().any(|(line, said)| !denies(said) && !denies(&line.parts))),
        // "할 일: 청소, 빨래, 장 보는 것까지 다 함"은 청소와 빨래가 남은 일로 읽힌다.
        ("다 한 일", shared && is_past(last.1) && head.iter().any(|part| part.key == "할")),
        ("옮긴 말", shared && told(last.1) && (0..lead.len().min(3)).any(|at| names(lead, at))),
        ("고백", confides(lead)),
        ("높임", is_curt(old, lines)),
    ];
    let whole = whole.into_iter().filter(|(_, broken)| *broken).map(|(why, _)| (why, None));
    let mut found: Vec<_> = whole.collect();
    // 항목은 이어져 있으므로 첫 항목에서 센 자리가 줄의 자리다.
    let turned = items.iter().enumerate().filter(|(_, (line, said))| done(line, said));
    found.extend(turned.map(|(at, _)| ("한 일을 할 일로", Some(from + at))));
    if !ordered {
        let pairs = items.windows(2).filter_map(|pair| hangs_on(pair[0], pair[1], timeline));
        // 앞줄의 사람이나 조건을 다음 줄에 적지 않은 것이라, 한 줄을 되돌려서는 풀리지 않는다.
        found.extend(pairs.map(|why| (why, None)));
    }
    found
}

fn last_word<'a, 'b>(said: &'a [Part<'b>]) -> Option<&'a Part<'b>> {
    said.last()
}

/// 받침이 ㅆ인 글자가 있어 지난 일을 말한 낱말인지 여부. "했어요", "마쳤고". "있어요"와 "하겠어요"는 아니다.
fn is_done(key: &str) -> bool {
    key.chars().any(|c| is_hangul(c) && (c as u32 - 0xac00) % 28 == 20 && !['겠', '있'].contains(&c))
}

/// 항목이 "-고", "-랑"이나 쉼표로 다음 항목에 이어져, 제 끝말이 없는지 여부.
fn hangs(said: &[Part]) -> bool {
    #[rustfmt::skip]
    const LINKS: [&str; 14] = [
        "그리고", "또", "먼저", "우선", "일단", "그다음에", "그다음", "다음에", "다음", "마지막으로", "마지막에", "and", "then", "주시고",
    ];
    let mut words = said.iter().rev().skip_while(|part| LINKS.contains(&part.key.as_str()) && !part.ends);
    let Some(end) = words.next() else { return false };
    let key = end.key.as_str();
    let own = is_done(key) || key.ends_with('요') || key.starts_with("않") || key.starts_with("없");
    // "3주고", "2만 원이고"는 항목마다 제 끝말이 있다.
    let copula = end.value.is_some() && key.ends_with('고') || key.ends_with("이고");
    !end.ends && !own && !copula
}

/// 항목에 제 주어나 주제가 있는지 여부.
fn owns(said: &[Part]) -> bool {
    (0..said.len().min(3)).any(|at| {
        // "옮기는 건", "마시는 거"의 "는"은 조사가 아니다.
        let verb = said.get(at + 1).is_some_and(|next| {
            [
                "거",
                "거랑",
                "거고",
                "거예요",
                "거야",
                "건",
                "것",
                "것은",
                "것이",
                "것도",
                "게",
                "걸",
                "겁니다",
                "일",
                "일은",
                "일이",
            ]
            .contains(&next.key.as_str())
        });
        // "도윤이 데리러 가고"의 "도윤이"는 데려올 사람이다.
        let met = said.get(at + 1).is_some_and(|next| {
            ["데리", "데려", "마중", "태우", "깨우", "재우", "씻기", "챙기", "보러", "만나"]
                .iter()
                .any(|word| next.key.starts_with(word))
        });
        !verb && !met && subject(&said[at]) || ["만", "도", "에는", "엔"].iter().any(|end| said[at].key.ends_with(end))
    })
}

fn subject(part: &Part) -> bool {
    // "고양이", "아이"의 "이"는 조사가 아니다.
    const NOUNS: [&str; 20] = [
        "손잡이",
        "쓰레받이",
        "길이",
        "높이",
        "깊이",
        "넓이",
        "나이",
        "많이",
        "같이",
        "굳이",
        "차이",
        "고양이",
        "아이",
        "어린이",
        "종이",
        "오이",
        "떡볶이",
        "놀이",
        "먹이",
        "휴가",
    ];
    ["이", "가", "은", "는", "께서"].contains(&part.josa())
                && !NOUNS.contains(&part.key.as_str())
        // "구덩이", "목걸이", "달팽이"
        && !["덩이", "걸이", "팽이", "맹이", "둥이", "꽂이", "볶이", "구이", "말이"].iter().any(|end| part.key.ends_with(end))
                && (!part.key.ends_with("하는") || part.key == "반지하는")
        // "예열되는 동안", "10분 있다가", "접었다가"
                // "흐르는 물에", "끓는 물에"
        && !["되는", "흐르는", "오르는", "마르는", "누르는", "자르는", "부르는", "쓰는", "끓는", "나오는", "들어오는", "들어가는", "남는"].iter().any(|end| part.key.ends_with(end))
        && !part.key.strip_suffix("다가").and_then(|stem| stem.chars().last()).is_some_and(|c| c == '하' || is_done(&c.to_string()) || c == '있')
        && !describes(part)
}

/// "작은", "좋은"처럼 뒤의 이름을 꾸미는 말인지 여부.
fn describes(part: &Part) -> bool {
    ["은", "는"].contains(&part.josa())
        && [
            "남은", "삶은", "받은", "찾은", "묵은", "익은", "젖은", "볶은", "맡은", "작은", "좋은", "많은", "적은",
            "낮은", "높은", "같은", "있는", "없는", "먹는", "보는", "가는", "오는",
        ]
        .iter()
        .any(|word| part.key.ends_with(word))
}

/// 마지막에 부정하거나, 금지하거나, 취소하거나, 미룬다고 말했는지 여부.
fn denies(said: &[Part]) -> bool {
    #[rustfmt::skip]
    const STARTS: [&str; 23] = [
        "피하",
        "않", "없", "말고", "말기", "마세요", "말아", "금지", "취소됐", "취소되", "취소된", "취소예", "취소이", "취소야", "취소입", "불가", "미뤘", "미루", "미룸", "삼가", "안돼", "안됩", "보류",
    ];
    const WHOLE: [&str; 11] =
        ["안", "못", "마", "말", "not", "never", "dont", "cant", "cannot", "canceled", "cancelled"];
    let from = said.len().saturating_sub(5);
    (from..said.len()).any(|at| {
        let key = said[at].key.as_str();
        let next = said.get(at + 1).map_or("", |part| part.key.as_str());
        // "손님이 안 오면", "안 매운 라면"의 "안"은 끝말이 아니다.
        let inner = next.ends_with('면') && at + 2 < said.len() || is_adnominal(next) && at + 2 < said.len();
        // "and don't touch the thermostat"는 그 항목의 부정이다.
        let own = at == 0 && !has_hangul(key);
        // "예약하는 거 잊지 마"는 하라는 말이다.
        let remind = at > 0 && ["잊지", "까먹지", "빼먹지", "놓치지"].contains(&said[at - 1].key.as_str());
        !inner
            && !own
            && !remind
            && (WHOLE.contains(&key) || STARTS.iter().any(|start| key.starts_with(start)) && !key.starts_with("없애"))
    })
}

/// "매운", "않는"처럼 뒤의 이름을 꾸미는 꼴로 끝났는지 여부.
fn is_adnominal(key: &str) -> bool {
    let last = key.chars().last().filter(|c| is_hangul(*c));
    key.chars().count() > 1 && last.is_some_and(|c| (c as u32 - 0xac00) % 28 == 4)
}

/// 이미 끝난 일이라고 말했는지 여부. "하기로 했어요", "3일로 잡았어요"는 정한 것이지 끝낸 것이 아니다.
fn is_past(said: &[Part]) -> bool {
    let Some(end) = last_word(said) else { return false };
    let decided = said.len() > 1 && said[said.len() - 2].key.ends_with("기로")
        || ["정했", "잡았", "정해졌", "바꿨", "결정"].iter().any(|word| end.key.starts_with(word));
    // "예방 접종 남았는지"는 물어볼 것이다.
    is_done(&end.key) && !end.key.ends_with("는지") && !decided && !end.key.starts_with("필요")
}

/// 다른 사람의 말을 옮겼는지 여부. "맡기래요", "그리라고 하셨어요"
fn told(said: &[Part]) -> bool {
    const ENDS: [&str; 14] = [
        "래요",
        "래",
        "대요",
        "대",
        "라던데",
        "다던데",
        "랬어요",
        "랬어",
        "랬습니다",
        "라네요",
        "다네요",
        "라고",
        "다고",
        "재요",
    ];
    let quoted =
        said.iter().rev().take(2).any(|part| part.key != "그래" && ENDS.iter().any(|end| part.key.ends_with(end)));
    quoted && said.iter().any(|part| has_hangul(&part.key))
}

/// 사람이나 물건을 주어로 부른 말인지 여부. "팀장님이", "선생님께서"
fn names(lead: &[Part], at: usize) -> bool {
    let part = &lead[at];
    // "하윤이 준비물이"의 "하윤이"는 말한 사람이 아니다.
    if lead.get(at + 1).is_some_and(|next| ["이", "가", "은", "는"].contains(&next.josa()) && next.value.is_none())
    {
        return false;
    }
    // "이사 가는 이유가"의 "이유"는 사람이 아니다.
    if ["준비물", "숙제", "과제", "이유", "까닭", "일", "점", "게", "거", "것", "상황", "내용"].contains(&part.stem())
    {
        return false;
    }
    ["이", "가"].contains(&part.josa()) || part.key.ends_with("께서") || part.key.ends_with("께서는")
}

/// 앞 항목의 사람, 조건, 기한이 다음 항목에도 걸리는데 다음 줄에 적지 않았는지 여부.
fn hangs_on((line, said): (&Line, &[Part]), (next, after): (&Line, &[Part]), timeline: bool) -> Option<&'static str> {
    // "그다음에"로 이은 것은 앞의 일이 끝난 뒤의 일이다. 버린 말은 앞줄의 자리에 들어 있다.
    let steps = said.iter().rev().take(2).chain(after.first()).any(|part| {
        [
            "그다음",
            "그다음에",
            "그다음엔",
            "다음",
            "다음에",
            "마지막으로",
            "끝으로",
            "마지막에",
            "그러고",
            "그리고나서",
            "then",
        ]
        .contains(&part.key.as_str())
    });
    // "반지하는 말고"는 앞의 이름만 뺀 것이다.
    let barred =
        |parts: &[Part]| matches!(parts, [.., before, last] if last.key == "말고" && !before.key.ends_with('지'));
    if steps || !hangs(said) || barred(&line.parts) {
        return None;
    }
    let (now, then) = (&line.parts[..], &next.parts[..]);
    let labelled = |line: &Line| line.text.split_whitespace().take(3).any(|word| word.ends_with(':'));
    // "출시: 2주 연기" 아래의 "광고는 줄이기"에는 제 이름표가 있다.
    if labelled(line) && !labelled(next) && !owns(then) {
        return Some("항목의 이름표");
    }
    let condition = |parts: &[Part]| {
        parts.iter().take(parts.len().saturating_sub(1)).rposition(|part| {
            let key = part.key.as_str();
            // "쓰고 나면"은 차례를 말한 것이다.
            (key.ends_with('면') && key != "나면" || key.ends_with("니까"))
                // "면 넣기"의 "면"은 국수다.
                && key != "면"
                && !["라면", "냉면", "화면", "장면", "측면", "비빔면", "짜장면"].iter().any(|noun| key.ends_with(noun))
                || ["if", "when", "unless", "once"].contains(&key)
                    && parts[..parts.len() - 1].iter().any(|part| part.paused)
        })
    };
    let conditional = condition(now);
    // "10시쯤 도착하면 바로 시작하고 1시에 점심 먹고"의 뒤 항목은 제 때가 있다.
    let later = then.first().is_some_and(|part| matches!(part.value, Some(Value::Time { .. })));
    if conditional.is_some() && condition(then).is_none() && !owns(after) && !later {
        return Some("조건");
    }
    // 조건 안의 주어("손님이 안 오면")는 하는 사람이 아니다.
    let rest = &now[conditional.map_or(0, |at| at + 1)..];
    let acts = now.last().is_some_and(|part| {
        let key = part.key.as_str();
        !has_hangul(key)
            || key.ends_with('기')
            || ["세요", "게", "게요", "줘", "고"].iter().any(|end| key.ends_with(end))
    });
    // "세제는 한 컵만 넣고"의 "세제는"은 넣을 것이다. 수를 말한 것 앞의 주제는 하는 사람이 아니다.
    let measured = rest.windows(2).any(|two| {
        ["은", "는"].contains(&two[0].josa())
            && (two[1].value.is_some() || two[1].key.starts_with("한") && two[1].key.ends_with('만'))
    }) || rest.windows(3).any(|three| {
        ["은", "는"].contains(&three[0].josa()) && ["한", "두", "세", "네"].contains(&three[1].key.as_str())
    });
    // "바다가 보이는 방 잡고"의 "바다가"는 방을 꾸미는 말의 주어다.
    let clause = |at: usize| {
        let (Some(subject), Some(verb)) = (rest.get(at), rest.get(at + 1)) else { return false };
        ["이", "가"].contains(&subject.josa())
            && verb.key.ends_with('는')
            && !verb.key.ends_with("에는")
            && at + 2 < rest.len()
    };
    let inside = |at: usize| clause(at) || at > 0 && clause(at - 1);
    let doer = rest.iter().take(3).enumerate().filter(|(at, _)| !inside(*at)).any(|(_, part)| {
        let meal = ["아침", "점심", "저녁", "간식"].contains(&part.stem());
        subject(part) && part.value.is_none() && part.date.is_none() && !part.stem().ends_with('날') && !meal
    }) && owns(rest)
        && !measured;
    // 이름표가 있으면 그 사람의 일이다.
    if doer && acts && !owns(then) && !labelled(next) {
        return Some("하는 사람");
    }
    let clock = |part: &Part| {
        matches!(part.value, Some(Value::Day(_) | Value::Time { .. })) || matches!(part.date, Some(Value::Time { .. }))
    };
    let timed = |parts: &[Part]| {
        let first = parts.first().is_some_and(|part| {
            // "점심으로 고기국수 먹고"의 "점심으로"는 때가 아니다.
            !["로", "으로", "은", "는"].contains(&part.josa())
                && ["아침", "점심", "저녁", "밤", "새벽", "오전", "오후", "낮"]
                    .iter()
                    .any(|word| part.key.starts_with(word))
                || clock(part)
        });
        // "32쪽까지"의 "까지"는 때가 아니다.
        let until = |part: &Part| {
            let ends = |words: &[&str]| words.iter().any(|end| part.key.ends_with(end));
            ends(&["전에", "안에", "by", "주에", "중순에", "말에", "초에", "날에"])
                                || ends(&["까지"])
                    && (clock(part) || part.date.is_some() || !part.key.chars().any(|c| c.is_ascii_digit()))
                // "옷부터 개고"의 "부터"는 먼저 할 것을 가리킨다.
                || ends(&["부터"]) && (clock(part) || part.date.is_some())
        };
        let month = parts.first().is_some_and(|part| {
            part.date.is_some() || part.key.starts_with(|c: char| c.is_ascii_digit()) && part.key.contains('월')
        });
        first || month || parts.iter().take(3).any(until)
    };
    (acts && !timeline && timed(rest) && !timed(then) && !owns(then)).then_some("때")
}

/// 좋아하는 까닭처럼 마음을 전하는 말인지 여부. 메모처럼 바꾸면 안 된다.
fn confides(lead: &[Part]) -> bool {
    lead.iter().any(|part| {
        ["좋아하", "좋아해", "사랑하", "사랑해", "보고싶", "고마운", "미안한"]
            .iter()
            .any(|word| part.key.starts_with(word))
    }) && lead.iter().any(|part| part.key.starts_with("이유") || part.key.starts_with("까닭"))
}

/// "할머니", "부장님"처럼 윗사람을 부르며 높여 말했는데, 답에 높임말이 하나도 남지 않았는지 여부.
fn is_curt(old: &[Part], lines: &[Line]) -> bool {
    let Some(first) = old.first() else { return false };
    #[rustfmt::skip]
    const ELDERS: [&str; 12] = [
        "할머니", "할아버지", "어머니", "아버지", "어머님", "아버님", "엄마", "아빠", "이모", "고모", "삼촌", "선생님",
    ];
    let key = first.key.as_str();
    let calls = ELDERS.contains(&key) || key.ends_with('님') && key.chars().count() > 1;
    let polite = |part: &Part| ["요", "니다", "까", "죠", "시오"].iter().any(|end| part.key.ends_with(end));
    let kept = lines.iter().filter(|line| line.kind != Kind::Item).any(|line| line.parts.iter().any(polite));
    // "아빠 사진 보내는 거"는 부른 말이 아니다. 답의 머리글이 그 말로 시작한다.
    let thing = !first.paused
        && old.get(1).is_some_and(|next| next.josa().is_empty() && next.value.is_none())
        && lines[0].parts.iter().zip(old).take(2).filter(|(a, b)| a.atoms == b.atoms).count() == 2
        // "가실 때", "드시는"처럼 높인 말이 있으면 그 사람에게 한 말이다.
        && !lines[0].parts.iter().any(|part| ["실", "시는", "시고", "셔"].iter().any(|word| part.key.contains(word)));
    calls && old.iter().any(polite) && !kept && !thing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_taken_first_is_refused_only_when_its_meaning_changed() {
        let mut wrong = Vec::new();
        for line in include_str!("../../tests/polish-scope.tsv").lines().filter(|line| !line.starts_with('#')) {
            let cells: Vec<String> = line.split('\t').map(|cell| cell.replace("\\n", "\n")).collect();
            let [verdict, said, answer] = &cells[..] else { panic!("three columns: {line}") };
            // 막을 답은 `accept`와 이 확인 가운데 하나가 막으면 된다.
            // `accept`가 말한 글로 되돌린 답은 막은 것으로 센다.
            let kept = || super::super::accept(said, answer, true).is_ok_and(|text| text == *answer);
            let taken = check(said, answer).is_ok() && (verdict == "받음" || kept());
            if (verdict == "받음") != taken {
                wrong.push(line);
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_reason_points_at_the_line_that_broke() {
        for (said, answer, wanted) in [
            (
                "할 일은 항공권 취소하고 숙소 예약하고 짐 싸는 거야.",
                "할 일:\n\n- 항공권\n- 숙소 예약\n- 짐 싸기",
                ("빠진 동사", Some(2)),
            ),
            (
                "표랑 숙소는 지수가 예약하고 식당은 민호가 알아봐.",
                "- 표\n- 숙소: 지수\n- 식당: 민호",
                ("이어진 이름", Some(0)),
            ),
            ("제가 그 음 오후에 은행을 가야 돼서요.", "제가 저녁에 은행을 가야 돼서요.", ("바뀐 때", Some(0))),
            // 앞뒤 줄에 함께 걸리는 것은 한 줄만 되돌려서는 풀리지 않는다.
            (
                "비 오면 창문 닫고 빨래 걷고 화분 들여놔.",
                "- 비 오면 창문 닫기\n- 빨래 걷기\n- 화분 들여놓기",
                ("조건", None),
            ),
        ] {
            let found = caught(said, answer);
            assert_eq!(found.first().map(|caught| (caught.why, caught.line)), Some(wanted), "{answer}");
        }
    }

    #[test]
    fn an_answer_without_a_list_is_not_judged() {
        assert_eq!(check("뛰고 떠들면 안 돼요.", "뛰고 떠들면 안 돼요."), Ok(()));
        assert_eq!(check("", ""), Ok(()));
    }
}
