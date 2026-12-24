//! 이유를 말하고 다른 문장으로 다시 정한 말에서, 마지막에 정한 것만 남긴 글을 만든다. "3시에 보자. 너무 이르다. 5시에 보자."
//!
//! 앞의 것이 안 되는 까닭인지, 다른 일을 더한 것인지는 [`change`](super::super::change)가 가른다. "커피 사 와. 우유도 없지. 우유 사 와."는
//! 더한 것이므로 만들지 않는다.

use super::{
    super::change::resolutions,
    tok::{Tok, read},
};

pub fn restated(said: &[Tok]) -> Vec<Vec<Tok>> {
    // 부호 없이 이어 말한 글도 문장마다 나눈다.
    let mut text = String::new();
    for (at, tok) in said.iter().enumerate() {
        if !text.is_empty() {
            text.push(' ');
        }
        text += &tok.raw;
        // "5층은 공사 중이지 3층으로 잡아 줘"의 "중이지"처럼, 뒤에 새 값을 말하면 까닭을 맺은 것이다.
        const TOLD: [&str; 11] = ["네", "이다", "이지", "하지", "겠다", "겠네", "잖아", "네요", "구나", "더라", "온대"];
        let told =
            tok.ends_in(&TOLD) && said.get(at + 1).is_some_and(|next| next.value.is_some() || !next.josa().is_empty());
        if tok.mark.is_none() && (told || tok.closes()) && !tok.raw.ends_with(['.', ',', '?', '!']) {
            text.push('.');
        }
    }
    resolutions(&text).iter().map(|text| read(text)).collect()
}

#[cfg(test)]
mod tests {
    use crate::polish::accept;

    #[test]
    fn a_decision_said_again_with_a_reason_replaces_the_first() {
        let mut wrong = Vec::new();
        for line in include_str!("../../../tests/polish-mind.tsv").lines().filter(|line| !line.starts_with('#')) {
            let cells: Vec<&str> = line.split('\t').collect();
            let [verdict, said, answer] = cells[..] else { panic!("three columns: {line}") };
            // 걸린 문장만 되돌린 글은 답과 다르므로 받은 것이 아니다.
            let taken = accept(said, answer, true).is_ok_and(|text| text == answer);
            if (verdict == "받음") != taken {
                wrong.push(line);
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
