//! 방금 입력란에 보낸 글. 다른 칸에 들어갔으면 찾는다.
//!
//! 웹페이지는 글이 닿는 순간 초점이 있는 칸에 넣는다. 키보드가 글을 보낸 뒤 닿기 전에 사용자가 비밀번호 칸을 누르면, 다른 칸이 열렸다고 알려
//! 오기 전에 말한 글이 거기에 들어간다. 보내기 전에 읽어서는 막을 수 없으므로 새 칸이 열릴 때 찾아서 지운다.

use std::collections::VecDeque;

/// 보낸 글이 다른 칸에 들어갔을 수 있는 시간(ms).
const LATEST: u64 = 3000;
/// 적어 두는 일의 수.
const MOST: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    Commit(String),
    Compose(String),
    /// 밑줄만 없앴다.
    Finish,
    /// 커서 앞을 UTF-16 단위로 지웠다.
    Delete(usize),
}

/// 입력란에 보냈지만 들어갔다고 알려 오지 않은 일. 시각은 ms다.
#[derive(Debug, Default)]
pub struct Trail {
    sent: VecDeque<(u64, Sent)>,
    /// 앱이 마지막으로 알린 커서와, 그때 밑줄 친 글의 길이.
    cursor: Option<i64>,
    composed: i64,
}

impl Trail {
    /// 새 입력란이 열렸다. `cursor`는 앱이 알려 준 커서이고, 모르면 음수다.
    pub fn open(&mut self, cursor: i32) {
        self.sent.clear();
        (self.cursor, self.composed) = ((cursor >= 0).then_some(cursor.into()), 0);
    }

    pub fn send(&mut self, sent: Sent, now: u64) {
        self.sent.push_back((now, sent));
        if self.sent.len() > MOST {
            self.sent.pop_front();
        }
    }

    /// 앱이 커서를 알렸다. 보낸 글만큼 옮겨졌으면 거기까지는 원래의 칸에 들어간 것이다.
    pub fn told(&mut self, cursor: i32) {
        let cursor = i64::from(cursor);
        let mut landed = None;
        if let Some(mut at) = self.cursor {
            let mut composed = self.composed;
            for (count, (_, sent)) in self.sent.iter().enumerate() {
                match sent {
                    Sent::Commit(text) => (at, composed) = (at - composed + units(text), 0),
                    Sent::Compose(text) => (at, composed) = (at - composed + units(text), units(text)),
                    Sent::Finish => composed = 0,
                    Sent::Delete(length) => at -= *length as i64,
                }
                if at == cursor {
                    landed = Some((count + 1, composed));
                }
            }
        }
        if let Some((count, composed)) = landed {
            self.sent.drain(..count);
            self.composed = composed;
        }
        self.cursor = Some(cursor);
    }

    /// 새로 열린 비밀번호 칸에서 커서 앞의 글이 `before`일 때, 그 끝에 있는 보낸 글의 길이(UTF-16). `whole`은 `before`가 칸의 글 전체인지 여부다.
    ///
    /// 들어갔다는 알림이 늦으면 원래의 칸에 들어간 글도 남아 있으므로, 그 칸에 들어갔다는 근거가 있을 때만 센다. 저장된 비밀번호를 지우면 가려져
    /// 있어 사용자가 알 수 없다.
    ///
    /// - 앱은 방금 들어간 마지막 글자를 잠깐 가리지 않는다. 그 글자가 보낸 글의 끝과 같으면 앞에 다른 글이 있어도 된다.
    /// - 글자를 모두 가렸으면 칸의 글 전체의 길이가 같아야 하고, 가리지 않는 칸이면 글 전체가 같아야 한다.
    pub fn strayed(&self, before: &str, whole: bool, now: u64) -> usize {
        let Some(recent) = self.sent.iter().position(|(at, _)| now.saturating_sub(*at) < LATEST) else { return 0 };
        let all = units(before);
        let fits = |text: &str| match masked(before) {
            Some("") => whole && units(text) == all,
            Some(shown) => text.ends_with(shown) && units(text) <= all,
            None => whole && before == text,
        };
        // 몇 번째로 보낸 것부터 그 칸에 들어갔는지 모르므로, 맞는 것 가운데 가장 긴 것이다.
        let texts = (recent..self.sent.len()).map(|first| self.written(first)).filter(|text| !text.is_empty());
        texts.filter(|text| fits(text)).map(|text| units(&text) as usize).max().unwrap_or(0)
    }

    /// `first`번째부터 빈 칸에 들어갔을 때 그 칸에 남는 글.
    fn written(&self, first: usize) -> String {
        let (mut fixed, mut composed) = (String::new(), String::new());
        for (_, sent) in self.sent.iter().skip(first) {
            match sent {
                Sent::Commit(text) => {
                    composed.clear();
                    fixed += text;
                }
                Sent::Compose(text) => composed.clone_from(text),
                Sent::Finish => fixed += &std::mem::take(&mut composed),
                Sent::Delete(length) => {
                    let mut left = *length;
                    while left > 0
                        && let Some(c) = fixed.pop()
                    {
                        left = left.saturating_sub(c.len_utf16());
                    }
                }
            }
        }
        fixed + &composed
    }
}

fn units(text: &str) -> i64 {
    text.encode_utf16().count() as i64
}

/// 비밀번호를 점으로 가린 글이면, 가리지 않은 마지막 글자. 모두 가렸으면 비어 있다. Android는 방금 적은 글자를 잠깐 보여 준다.
fn masked(text: &str) -> Option<&str> {
    let shown = text.trim_start_matches(['•', '●', '*']);
    (shown.len() < text.len() && shown.chars().nth(1).is_none()).then_some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trail(sent: &[Sent]) -> Trail {
        let mut trail = Trail::default();
        trail.open(5);
        sent.iter().for_each(|sent| trail.send(sent.clone(), 1000));
        trail
    }

    fn commit(text: &str) -> Sent {
        Sent::Commit(text.to_owned())
    }

    fn compose(text: &str) -> Sent {
        Sent::Compose(text.to_owned())
    }

    #[test]
    fn speech_that_went_to_another_field_is_found() {
        let sent = trail(&[commit("."), commit(" 네")]);
        assert_eq!(sent.strayed(". 네", true, 1200), 3);
        // 칸이 바뀌기 전에 보낸 것은 원래의 칸에 있다.
        assert_eq!(sent.strayed(" 네", true, 1200), 2);
        assert_eq!(sent.strayed("", true, 1200), 0);
        assert_eq!(sent.strayed("다른 글", true, 1200), 0);
    }

    #[test]
    fn composed_speech_is_found_as_it_was_last_shown() {
        let sent = trail(&[compose("내일"), compose("내일 세 시"), compose("내일 3시에")]);
        assert_eq!(sent.strayed("내일 3시에", true, 1200), 6);
        let sent = trail(&[compose("내일"), Sent::Finish, Sent::Delete(2), commit("모레")]);
        assert_eq!(sent.strayed("모레", true, 1200), 2);
        let sent = trail(&[compose("내일"), commit("모레"), compose(" 봐")]);
        assert_eq!(sent.strayed("모레 봐", true, 1200), 4);
    }

    #[test]
    fn speech_in_a_masked_field_is_found_by_its_last_letter() {
        let sent = trail(&[compose("내일 세 시")]);
        assert_eq!(sent.strayed("•••••시", true, 1200), 6);
        // 적혀 있던 비밀번호의 뒤에 들어갔다.
        assert_eq!(sent.strayed("••••••••••••시", true, 1200), 6);
        assert_eq!(sent.strayed("••••••••••••시", false, 1200), 6);
        assert_eq!(sent.strayed("••••••a", true, 1200), 0);
        assert_eq!(sent.strayed("••시", true, 1200), 0);
        // 마지막 글자까지 가렸으면 길이만 안다.
        assert_eq!(sent.strayed("••••••", true, 1200), 6);
        assert_eq!(trail(&[compose("네")]).strayed("네", true, 1200), 1);
    }

    /// 원래의 칸에 들어갔지만 알림이 늦었거나, 앱이 글을 바꿔 커서가 맞지 않은 때다.
    #[test]
    fn a_saved_password_is_never_shortened() {
        for said in ["네", "1", "내일 세 시", "hunter2"] {
            let sent = trail(&[compose(said)]);
            for saved in ["abc1", "hunter2네", "비밀 내일 세 시"] {
                assert_eq!(sent.strayed(saved, true, 1200), 0, "{said} {saved}");
                let length = saved.chars().count();
                if length != said.chars().count() {
                    assert_eq!(sent.strayed(&"•".repeat(length), true, 1200), 0, "{said} {saved}");
                }
            }
            // 커서의 뒤에 글이 더 있으면 칸의 글 전체가 아니다.
            let same = "•".repeat(said.chars().count());
            assert_eq!((sent.strayed(&same, false, 1200), sent.strayed(said, false, 1200)), (0, 0), "{said}");
        }
    }

    #[test]
    fn speech_that_was_seen_in_its_field_is_not_taken_out() {
        let mut sent = trail(&[compose("내일"), compose("내일 세 시")]);
        sent.told(7);
        assert_eq!(sent.strayed("•••••시", true, 1200), 6);
        sent.told(11);
        assert_eq!(sent.strayed("•••••시", true, 1200), 0);
        // 밑줄 친 글을 바꾸면 그만큼만 옮겨진다.
        sent.send(commit("내일 3시."), 1100);
        sent.send(compose(" 네"), 1100);
        sent.told(11);
        assert_eq!(sent.strayed("•네", true, 1200), 2);
        sent.told(13);
        assert_eq!(sent.strayed("•네", true, 1200), 0);
    }

    #[test]
    fn only_recent_speech_is_taken_out() {
        let mut sent = trail(&[commit("네")]);
        assert_eq!(sent.strayed("네", true, 1000 + LATEST), 0);
        sent.open(0);
        assert_eq!(sent.strayed("네", true, 1000), 0);
    }
}
