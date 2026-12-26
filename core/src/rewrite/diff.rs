//! 고치기 전의 글과 고친 글을 견주어 바뀐 곳을 찾는다.

use super::change::{Change, Part};

/// `was`를 `text`로 고친 것. 바뀐 곳은 낱말을 나누지 않는다. 바뀐 곳마다 `text`의 그 자리를 앞의 말로 바꾸면 `was`가 된다.
pub fn diff(was: &str, text: String) -> Change {
    let (old, new) = (pieces(was), pieces(&text));
    let same = common(&old, &new);
    let mut parts: Vec<Part> = Vec::new();
    // 다음에 볼 조각과, 그 조각의 앞까지의 길이.
    let (mut i, mut j, mut from, mut at) = (0, 0, 0, 0);
    let width = |pieces: &[&str]| pieces.iter().map(|piece| piece.len()).sum::<usize>();
    // 마지막 바뀐 곳의 뒤로 공백만 지났는지 여부. 그러면 이어진 하나로 본다.
    let mut near = false;
    for (a, b) in same.into_iter().chain([(old.len(), new.len())]) {
        let (gone, come) = (width(&old[i..a]), width(&new[j..b]));
        if gone > 0 || come > 0 {
            let old_end = from + gone;
            match parts.last_mut().filter(|_| near) {
                Some(last) => {
                    last.was += &text[last.now.end..at];
                    last.was += &was[from..old_end];
                    last.now.end = at + come;
                }
                None => parts.push(Part { was: was[from..old_end].to_owned(), now: at..at + come }),
            }
            near = true;
        }
        let Some(piece) = old.get(a) else { break };
        near &= piece.trim().is_empty();
        (from, at) = (from + gone + piece.len(), at + come + piece.len());
        (i, j) = (a + 1, b + 1);
    }
    parts.iter_mut().for_each(|part| trim(part, &text));
    parts.retain(|part| !part.was.is_empty() || !part.now.is_empty());
    Change { text, parts }
}

/// 낱말과 그 사이의 공백.
fn pieces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let end = rest.find(|c: char| c.is_whitespace() != first.is_whitespace()).unwrap_or(rest.len());
        let (piece, after) = rest.split_at(end);
        pieces.push(piece);
        rest = after;
    }
    pieces
}

/// 표를 한 번에 만드는 가장 큰 넓이. 더 넓으면 앞에서부터 나눠 견준다.
const WIDEST: usize = 1_000_000;

/// 나눠 견줄 때 한 번에 보는 조각의 수와, 맞춘 자리를 믿는 데 필요한 이어진 조각의 수.
const CHUNK: usize = 256;
const RUN: usize = 6;

/// 차례를 지키며 남은 조각의 자리. 글이 길지 않으면 가장 많이 남긴 것이다.
fn common(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    let (mut i, mut j, mut found) = (0, 0, Vec::new());
    loop {
        // 첫 조각이 같으면 그것을 맞추는 것이 늘 가장 많이 남긴다.
        while i < old.len() && j < new.len() && old[i] == new[j] {
            found.push((i, j));
            (i, j) = (i + 1, j + 1);
        }
        let (rest, there) = (&old[i..], &new[j..]);
        let whole = rest.len() * there.len() <= WIDEST;
        let size = |pieces: &[&str]| if whole { pieces.len() } else { pieces.len().min(CHUNK) };
        let same = most(&rest[..size(rest)], &there[..size(there)]);
        if whole {
            found.extend(same.into_iter().map(|(a, b)| (i + a, j + b)));
            return found;
        }
        let follows = |pair: &[(usize, usize)]| pair[1] == (pair[0].0 + 1, pair[0].1 + 1);
        // 다시 이어지는 곳이 없으면 나머지는 모두 바뀐 것으로 본다.
        let Some(at) = same.windows(RUN).position(|run| run.windows(2).all(follows)) else { return found };
        found.extend(same[..at + RUN].iter().map(|(a, b)| (i + a, j + b)));
        let (a, b) = same[at + RUN - 1];
        (i, j) = (i + a + 1, j + b + 1);
    }
}

/// 차례를 지키며 가장 많이 남은 조각의 자리. 공백보다 낱말이 남는 것을 앞세운다.
fn most(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    let wide = new.len() + 1;
    let mut best = vec![0_u32; (old.len() + 1) * wide];
    let worth = |piece: &str| if piece.trim().is_empty() { 1 } else { 1_000 };
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            let skip = best[(i + 1) * wide + j].max(best[i * wide + j + 1]);
            let keep = if old[i] == new[j] { best[(i + 1) * wide + j + 1] + worth(old[i]) } else { 0 };
            best[i * wide + j] = skip.max(keep);
        }
    }
    let (mut i, mut j, mut found) = (0, 0, Vec::new());
    while i < old.len() && j < new.len() {
        let here = best[i * wide + j];
        if old[i] == new[j] && here == best[(i + 1) * wide + j + 1] + worth(old[i]) {
            found.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if here == best[(i + 1) * wide + j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    found
}

/// 앞뒤에 함께 있는 공백을 뺀다.
fn trim(part: &mut Part, text: &str) {
    let blank = |a: Option<char>, b: Option<char>| a.filter(|c| c.is_whitespace() && Some(*c) == b);
    while let Some(c) = blank(part.was.chars().next(), text[part.now.clone()].chars().next()) {
        part.was.remove(0);
        part.now.start += c.len_utf8();
    }
    while let Some(c) = blank(part.was.chars().next_back(), text[part.now.clone()].chars().next_back()) {
        part.was.pop();
        part.now.end -= c.len_utf8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 바뀐 곳을 "앞의 말>고친 말"로 적은 것.
    fn show(was: &str, now: &str) -> Vec<String> {
        let change = diff(was, now.to_owned());
        assert_eq!(change.text, now);
        let mut back = now.to_owned();
        for part in change.parts.iter().rev() {
            back.replace_range(part.now.clone(), &part.was);
        }
        assert_eq!(back, was);
        assert!(change.parts.windows(2).all(|pair| pair[0].now.end <= pair[1].now.start));
        change.parts.iter().map(|part| format!("{}>{}", part.was, &now[part.now.clone()])).collect()
    }

    #[test]
    fn a_long_text_is_compared_in_parts() {
        let sentence = |n: usize| format!("{n}번째 상자를 창고로 {}개 옮겼어. ", n % 9);
        let (mut was, mut now, mut wanted) = (String::new(), String::new(), Vec::new());
        for n in 0..500 {
            let one = sentence(n);
            if n % 50 == 20 {
                was += "음 ";
                wanted.push("음 >".to_owned());
            }
            was += &one;
            now += &one;
        }
        assert!(pieces(&was).len() * pieces(&now).len() > WIDEST);
        assert_eq!(show(&was, &now), wanted);
        // 다시 이어지지 않으면 나머지를 한 곳으로 본다.
        let other: String = (0..500).map(|n| format!("{n}: 전혀 다른 말. ")).collect();
        assert_eq!(show(&was, &other).len(), 1);
    }

    #[test]
    fn only_what_changed_is_marked() {
        assert_eq!(show("목요일에 회의가 있어요.", "금요일에 회의가 있어요."), ["목요일에>금요일에"]);
        assert_eq!(
            show("내일 봐. 자료는 내가 가져갈게.", "내일 뵙겠습니다. 자료는 제가 가져가겠습니다."),
            ["봐.>뵙겠습니다.", "내가 가져갈게.>제가 가져가겠습니다."]
        );
        assert_eq!(show("같은 글", "같은 글"), [""; 0]);
        assert_eq!(show("", "새 글"), [">새 글"]);
        assert_eq!(show("모두 지움", ""), ["모두 지움>"]);
    }

    #[test]
    fn added_and_removed_words_are_marked() {
        assert_eq!(show("회의는 정말 길어요", "회의는 길어요"), ["정말 >"]);
        assert_eq!(show("회의는 길어요", "회의는 정말 길어요"), [">정말 "]);
        assert_eq!(show("우유, 달걀, 두부", "- 우유\n- 달걀\n- 두부").len(), 1);
        assert_eq!(show("첫 줄\n둘째 줄", "첫 줄\n\n둘째 줄"), [">\n"]);
    }

    #[test]
    fn every_change_can_be_undone() {
        let words = ["가", "나", "다라", " ", "\n", "  ", "마."];
        let mut seed = 7_u32;
        let mut text = || {
            let mut out = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                out += words[(seed >> 16) as usize % words.len()];
            }
            out
        };
        for _ in 0..2_000 {
            let (was, now) = (text(), text());
            show(&was, &now);
        }
    }
}
