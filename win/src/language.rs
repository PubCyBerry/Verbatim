//! Windows의 화면 언어.

use windows::{
    Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME},
    core::{PWSTR, Result},
};

/// Windows 화면에 쓰는 언어의 목록. 좋아하는 것부터 `ko-KR` 같은 태그로 적는다. 읽지 못하면 비어 있다.
pub fn tags() -> Vec<String> {
    read().unwrap_or_default()
}

fn read() -> Result<Vec<String>> {
    let (mut count, mut length) = (0, 0);
    // SAFETY: 적을 자리를 주지 않으면 필요한 길이만 `length`에 적는다.
    unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut length)? };
    let mut names = vec![0; length as usize];
    // SAFETY: `names`는 `length`만큼 길다.
    unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(names.as_mut_ptr())), &mut length)?;
    }
    // 이름마다 0으로 끝난다.
    Ok(names.split(|&unit| unit == 0).filter(|name| !name.is_empty()).map(String::from_utf16_lossy).collect())
}

#[cfg(test)]
mod tests {
    use std::env;

    use verbatim_core::say::{Locale, pick};

    use super::*;

    /// GitHub의 Windows는 영어다.
    #[test]
    fn an_english_windows_starts_in_english() {
        let tags = tags();
        assert!(!tags.is_empty());
        if env::var_os("GITHUB_ACTIONS").is_some() {
            assert_eq!(pick(None, &tags), Locale::English, "{tags:?}");
        }
    }
}
