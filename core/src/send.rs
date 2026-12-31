//! 글과 녹음을 다른 앱으로 보내기.

use serde::{Deserialize, Serialize};

use crate::say::common;

/// 공유 창으로 보낼 것. `name`은 파일로 보낼 때의 이름이고 확장자는 적지 않는다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Parcel {
    /// 글. [`LONG`]보다 길면 텍스트 파일로 보낸다.
    Text { name: String, text: String },
    /// 기록 `record`와 함께 둔 소리.
    Sound { record: u64, name: String },
}

/// 글이 이보다 길면(글자) 텍스트 파일로 보낸다. 메신저가 한 번에 받는 글자 수에는 한도가 있다.
pub const LONG: usize = 5_000;

/// 이름의 최대 길이(UTF-8 바이트). 파일 시스템의 한도는 255이고 확장자를 붙일 자리를 남긴다.
const NAME_MOST: usize = 200;

/// 어느 기기에서나 파일의 이름으로 쓸 수 있게 고친 것. 남는 글자가 없으면 "기록"이다.
pub fn file_name(name: &str) -> String {
    let allowed = |c: char| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { ' ' } else { c };
    let words = name.chars().map(allowed).collect::<String>();
    let mut name = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut end = name.len().min(NAME_MOST);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.truncate(end);
    // 점으로 시작하면 숨은 파일이 되고, 점으로 끝나는 이름은 Windows가 고친다.
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() { common::transcript().to_owned() } else { name.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_fits_every_file_system() {
        assert_eq!(file_name("12월 28일 15:30"), "12월 28일 15 30");
        assert_eq!(file_name("../../files/settings.json"), "files settings.json");
        assert_eq!(file_name(" \n..\t"), "기록");
        let long = file_name(&"가".repeat(300));
        assert!(long.len() <= NAME_MOST && long.chars().all(|c| c == '가') && long.len() > NAME_MOST - 3);
    }
}
