//! 고칠 글이 어느 언어인지 알아낸다. 모델에게 그 언어로 쓰라고 말할 때 이름이 필요하다.

/// `text`의 언어를 영어로 부르는 이름. 우리말이 섞였거나 알 수 없으면 `None`이다.
pub(super) fn tongue(text: &str) -> Option<&'static str> {
    let has = |range: std::ops::RangeInclusive<char>| text.chars().any(|c| range.contains(&c));
    if has('가'..='힣') {
        return None;
    }
    if has('ぁ'..='ヿ') {
        return Some("Japanese");
    }
    // 이 앱이 받아쓰는 언어 가운데 글자만 보고 알 수 있는 것.
    let scripts = [('一'..='鿿', "Chinese"), ('\u{0600}'..='\u{06ff}', "Arabic"), ('Ͱ'..='Ͽ', "Greek")];
    if let Some((_, name)) = scripts.into_iter().find(|(range, _)| has(range.clone())) {
        return Some(name);
    }
    // 다른 언어와 겹치지 않거나, 겹쳐도 함께 나오면 가려지는 흔한 낱말.
    #[rustfmt::skip]
    const COMMON: [(&str, &[&str]); 9] = [
        ("English", &["the", "and", "is", "are", "i'm", "it's", "to", "of", "you", "my", "me", "for", "this", "that", "with", "please", "will", "can", "i", "we", "at", "on", "have", "see", "your", "be", "was", "not", "don't", "thanks"]),
        ("Spanish", &["el", "la", "los", "las", "es", "y", "que", "en", "un", "una", "por", "para", "con", "no", "mi", "hoy", "mañana", "está", "gracias", "nos", "del", "lo", "se", "pero"]),
        ("French", &["le", "les", "la", "est", "et", "je", "suis", "vous", "nous", "un", "une", "des", "du", "pour", "avec", "pas", "ne", "en", "merci", "demain", "sans", "moi", "ce", "c'est"]),
        ("German", &["der", "die", "das", "ist", "und", "ich", "nicht", "ein", "eine", "mit", "für", "bitte", "wir", "sie", "zu", "im", "den", "auf", "morgen", "heute", "danke", "es", "uns"]),
        ("Italian", &["il", "la", "gli", "è", "e", "che", "di", "un", "una", "per", "con", "non", "sono", "mi", "ci", "grazie", "domani", "oggi", "della", "del", "ma", "lo"]),
        ("Portuguese", &["o", "a", "os", "as", "é", "e", "que", "de", "um", "uma", "para", "com", "não", "eu", "em", "obrigado", "amanhã", "hoje", "do", "da", "você", "no", "na"]),
        ("Dutch", &["de", "het", "een", "is", "en", "ik", "niet", "van", "met", "voor", "je", "we", "op", "te", "dat", "morgen", "vandaag", "bedankt", "zijn", "naar"]),
        ("Polish", &["jest", "i", "w", "na", "nie", "się", "do", "z", "to", "że", "jutro", "dziś", "dziękuję", "proszę", "o", "ja", "mam", "za"]),
        ("Vietnamese", &["là", "và", "không", "tôi", "bạn", "của", "có", "cho", "ngày", "mai", "hôm", "nay", "được", "một", "cảm", "ơn", "này", "với"]),
    ];
    let lower = text.to_lowercase();
    let words: Vec<&str> =
        lower.split(|c: char| !c.is_alphabetic() && c != '\'').filter(|word| !word.is_empty()).collect();
    let mut found = COMMON.map(|(name, common)| (words.iter().filter(|word| common.contains(word)).count(), name));
    found.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
    // 비슷한 언어 둘이 똑같이 맞으면 고르지 않는다.
    (found[0].0 > found[1].0).then_some(found[0].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_told_apart() {
        for (text, expected) in [
            ("Hey, I'm running late. Start without me and I'll catch up around 3.", Some("English")),
            ("Send me the report by Friday.", Some("English")),
            ("Hoy llego tarde. Empiecen sin mi y nos vemos a las 3.", Some("Spanish")),
            ("Je suis en retard. Commencez sans moi.", Some("French")),
            ("Ich komme heute etwas später. Fangt ohne mich an.", Some("German")),
            ("Non posso venire oggi, ci vediamo domani.", Some("Italian")),
            ("Eu não posso ir hoje, mas amanhã eu vou com você.", Some("Portuguese")),
            ("Ik kan vandaag niet komen, het is te laat.", Some("Dutch")),
            ("Nie mogę dziś przyjść, spotkajmy się jutro.", Some("Polish")),
            ("Hôm nay tôi không đến được.", Some("Vietnamese")),
            ("明日の会議は三時からです。", Some("Japanese")),
            ("我今天会晚到。", Some("Chinese")),
            ("سأتأخر اليوم.", Some("Arabic")),
            ("Θα αργήσω σήμερα.", Some("Greek")),
            ("내일 meeting이 있어.", None),
            ("OK", None),
            ("3:30", None),
        ] {
            assert_eq!(tongue(text), expected, "{text}");
        }
    }
}
