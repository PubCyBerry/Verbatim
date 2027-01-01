//! 다듬기 전의 글에서 찾은 낱말의 자리를 다듬은 글의 자리로 옮긴다.

use std::ops::Range;

/// `said`에서 낱말마다 적어 둔 것 `marks`를, 그 글을 다듬은 `now`의 자리로 옮긴다. 다듬으면서 바뀌었거나 없어진 낱말은 뺀다.
pub fn carry<T>(said: &str, marks: impl IntoIterator<Item = (Range<usize>, T)>, now: &str) -> Vec<(Range<usize>, T)> {
    let (before, after): (Vec<_>, Vec<_>) = (words(said).collect(), words(now).collect());
    let old: Vec<&str> = before.iter().map(|range| bare(&said[range.clone()])).collect();
    let new: Vec<&str> = after.iter().map(|range| bare(&now[range.clone()])).collect();
    let places = align(&old, &new);
    let next_to = |at: usize, place: usize| {
        let left = at > 0 && place > 0 && places[at - 1] == Some(place - 1);
        left || places.get(at + 1) == Some(&Some(place + 1))
    };
    let carried = |(range, mark): (Range<usize>, T)| {
        let inside = |word: &Range<usize>| word.start < range.end && range.start < word.end;
        let first = before.iter().position(inside)?;
        let count = before[first..].iter().take_while(|word| inside(word)).count();
        let place = places[first]?;
        let together = (0..count).all(|step| places[first + step] == Some(place + step));
        // 같은 낱말이 여럿이면 옆의 낱말도 그대로여야 어느 것인지 안다.
        let sure = next_to(first, place) || new.iter().filter(|word| **word == old[first]).count() == 1;
        let range = after[place].start..after[(place + count - 1).min(after.len() - 1)].end;
        (together && sure).then_some((range, mark))
    };
    marks.into_iter().filter_map(carried).collect()
}

/// 띄어쓰기로 나눈 낱말의 자리.
fn words(text: &str) -> impl Iterator<Item = Range<usize>> {
    text.split_whitespace().map(|word| {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        start..start + word.len()
    })
}

/// 앞뒤의 부호를 뺀 낱말.
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// 두 글에 같은 차례로 있는 낱말을 가장 많이 맞췄을 때, `old`의 낱말마다 `new`에서의 자리.
fn align(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    let wide = new.len() + 1;
    let mut most = vec![0_u32; (old.len() + 1) * wide];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            most[i * wide + j] = if old[i] == new[j] {
                most[(i + 1) * wide + j + 1] + 1
            } else {
                most[(i + 1) * wide + j].max(most[i * wide + j + 1])
            };
        }
    }
    let (mut places, mut j) = (vec![None; old.len()], 0);
    for i in 0..old.len() {
        while j < new.len() && old[i] != new[j] && most[i * wide + j + 1] > most[(i + 1) * wide + j] {
            j += 1;
        }
        if j < new.len() && old[i] == new[j] {
            places[i] = Some(j);
            j += 1;
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_follow_their_words_into_the_tidied_text() {
        let said = "음 나는 소티라서 그 운세를 봐. 그 사람은 안 데 갔어.";
        let at = |word: &str, from: usize| {
            let start = from + said[from..].find(word).unwrap();
            (start..start + word.len(), ())
        };
        let second = said.find("그 사람은").unwrap();
        let marks = || [at("소티라서", 0), at("음", 0), at("그", second), at("안 데", 0)];
        let found = |now: &str| {
            carry(said, marks(), now).into_iter().map(|(range, ())| now[range].to_owned()).collect::<Vec<_>>()
        };
        let now = "나는 소티라서 그 운세를 봐. 그 사람은 안 데 갔어";
        assert_eq!(found(now), ["소티라서", "그", "안 데"]);
        assert_eq!(carry(said, marks(), now)[1].0.start, now.rfind("그 ").unwrap());
        // 바뀌었거나 사이에 말이 들어간 낱말은 뺀다.
        assert_eq!(found("나는 소띠라서 운세를 봐. 사람은 안 그런 데 갔어"), Vec::<String>::new());
        assert_eq!(found(""), Vec::<String>::new());
    }
}
