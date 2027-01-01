//! 두 글을 견주어 바뀐 곳을 센다.

/// `was`를 `text`로 바꾼 곳의 수. 낱말로 견주고, 사이에 공백만 있는 곳은 하나로 본다.
pub fn places(was: &str, text: &str) -> usize {
    let (old, new) = (pieces(was), pieces(text));
    let (mut i, mut j, mut count) = (0, 0, 0);
    // 마지막 바뀐 곳의 뒤로 공백만 지났는지 여부.
    let mut near = false;
    for (a, b) in common(&old, &new).into_iter().chain([(old.len(), new.len())]) {
        if a > i || b > j {
            count += usize::from(!near);
            near = true;
        }
        near &= old.get(a).is_some_and(|piece| piece.trim().is_empty());
        (i, j) = (a + 1, b + 1);
    }
    count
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_words_are_one_place() {
        for (was, text, count) in [
            ("내일 세 시에 봐요.", "내일 세 시에 봐요.", 0),
            ("내일 세 시에 봐요.", "내일 네 시에 봐요.", 1),
            ("어 그 내일 봐요.", "내일 봐요.", 1),
            ("내일 세 시에 봐요.", "모레 세 시에 만나요.", 2),
            ("내일 봐요.", "내일\n봐요.", 1),
            ("", "내일 봐요.", 1),
        ] {
            assert_eq!(places(was, text), count, "{was} > {text}");
        }
    }

    /// 나눠 견주어도 앞과 뒤에서 바뀐 곳을 모두 찾는다.
    #[test]
    fn a_long_text_is_compared_in_parts() {
        let was: Vec<String> = (0..3000).map(|i| format!("낱말{i}")).collect();
        let mut text = was.clone();
        for at in [10, 1500, 2990] {
            text[at] = "다른말".to_owned();
        }
        assert_eq!(places(&was.join(" "), &text.join(" ")), 3);
    }
}
