//! 로그인할 때 앱을 켤지 여부.
//!
//! 이 사용자의 `Run`에 실행 파일의 경로를 한 줄 적는다. 시작 폴더의 바로 가기와 하는 일은 같지만 파일을 새로 만들지 않고, 앱의 이름으로 Windows
//! 설정의 "시작프로그램"에 나온다. 사용자가 거기에서 끈 것도 읽어, 앱에 켜진 것으로 보이지 않게 한다.

use std::{env, path::Path};

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR},
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
            RegSetKeyValueW,
        },
    },
    core::{HSTRING, PCWSTR},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Windows 설정에서 켜고 끈 것을 적는 곳. 첫 바이트가 홀수이면 끈 것이다.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "Verbatim";

/// 시스템이 읽는 명령의 가장 긴 길이(글자).
const LONGEST: usize = 260;

/// 로그인할 때 켜지는지 여부. Windows 설정에서 껐으면 `false`다.
pub fn is_on() -> bool {
    is_on_at(RUN, APPROVED)
}

/// 로그인할 때 켤지 정한다. 켜면 Windows 설정에서 꺼 둔 것도 지운다.
pub fn set(on: bool) -> Result<(), String> {
    set_at(RUN, APPROVED, on.then(command).transpose()?.as_deref())
}

/// 앱의 폴더를 옮겼으면 적어 둔 경로를 고친다. 켜 두지 않았으면 아무 일도 하지 않는다. 앱을 켤 때 한 번 부른다.
pub fn follow() -> Result<(), String> {
    let Some(known) = text(RUN, NAME) else { return Ok(()) };
    let now = command()?;
    if known == now { Ok(()) } else { write(RUN, &now) }
}

/// 지금 실행한 파일을 여는 명령.
fn command() -> Result<String, String> {
    quoted(&env::current_exe().map_err(|e| e.to_string())?)
}

fn quoted(path: &Path) -> Result<String, String> {
    let command = format!("\"{}\"", path.to_str().ok_or("the path is not Unicode")?);
    if command.encode_utf16().count() > LONGEST { Err("the path is too long".to_owned()) } else { Ok(command) }
}

fn is_on_at(run: &str, approved: &str) -> bool {
    text(run, NAME).is_some() && !first_byte(approved, NAME).is_some_and(|byte| byte & 1 == 1)
}

/// `command`가 없으면 끈다.
fn set_at(run: &str, approved: &str, command: Option<&str>) -> Result<(), String> {
    match command {
        Some(command) => write(run, command)?,
        None => remove(run)?,
    }
    remove(approved)
}

fn write(key: &str, command: &str) -> Result<(), String> {
    let (key, name, value) = (HSTRING::from(key), HSTRING::from(NAME), HSTRING::from(command));
    let bytes = (value.len() + 1) * size_of::<u16>();
    // SAFETY: 끝의 0까지 센 글과 그 크기를 넘긴다.
    let code =
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, Some(value.as_ptr().cast()), bytes as u32) };
    done(code)
}

/// 없으면 지운 것으로 본다.
fn remove(key: &str) -> Result<(), String> {
    // SAFETY: 이름만 넘긴다.
    let code = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(NAME)) };
    if code == ERROR_FILE_NOT_FOUND { Ok(()) } else { done(code) }
}

fn done(code: WIN32_ERROR) -> Result<(), String> {
    if code == ERROR_SUCCESS { Ok(()) } else { Err(format!("the registry refused it ({})", code.0)) }
}

fn text(key: &str, name: &str) -> Option<String> {
    // 앱이 적은 것은 [`LONGEST`]를 넘지 않는다. 더 긴 것은 앱이 적은 것이 아니므로 읽지 않는다.
    let mut value = [0_u16; LONGEST + 1];
    let mut bytes = size_of_val(&value) as u32;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    // SAFETY: 받을 자리와 그 크기를 넘긴다. 시스템이 끝에 0을 붙인다.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let end = value.iter().position(|unit| *unit == 0)?;
    (code == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&value[..end]))
}

fn first_byte(key: &str, name: &str) -> Option<u8> {
    let mut value = [0_u8; 64];
    let mut bytes = value.len() as u32;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    // SAFETY: 받을 자리와 그 크기를 넘긴다.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    (code == ERROR_SUCCESS && bytes > 0).then_some(value[0])
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    use super::*;

    /// 레지스트리에 시험마다 따로 만드는 자리. 시작프로그램은 바꾸지 않는다.
    struct Place(String);

    impl Place {
        /// 사용자가 쓰는 PC의 레지스트리에는 적지 않도록 GitHub Actions에서만 만든다.
        fn new(name: &str) -> Option<Self> {
            if env::var_os("GITHUB_ACTIONS").is_none() {
                println!("skipped: this test writes to the registry, so it runs only in CI");
                return None;
            }
            Some(Self(format!(r"Software\Verbatim.test.{}.{name}", std::process::id())))
        }

        fn keys(&self) -> (String, String) {
            (format!(r"{}\Run", self.0), format!(r"{}\Approved", self.0))
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            // SAFETY: 이 시험이 만든 자리를 지운다.
            _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0)) };
        }
    }

    fn approve(key: &str, value: [u8; 12]) {
        let (key, name) = (HSTRING::from(key), HSTRING::from(NAME));
        // SAFETY: 자리와 그 크기를 넘긴다.
        let code =
            unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_BINARY.0, Some(value.as_ptr().cast()), 12) };
        assert_eq!(code, ERROR_SUCCESS);
    }

    #[test]
    fn it_is_off_until_it_is_turned_on() {
        let Some(place) = Place::new("on") else { return };
        let (run, approved) = place.keys();
        assert!(!is_on_at(&run, &approved));
        let command = quoted(Path::new(r"C:\받은 파일\Verbatim\Verbatim.exe")).unwrap();
        set_at(&run, &approved, Some(&command)).unwrap();
        assert!(is_on_at(&run, &approved));
        assert_eq!(text(&run, NAME).as_deref(), Some(r#""C:\받은 파일\Verbatim\Verbatim.exe""#));
        for _ in 0..2 {
            set_at(&run, &approved, None).unwrap();
            assert!(!is_on_at(&run, &approved) && text(&run, NAME).is_none());
        }
    }

    #[test]
    fn what_the_user_turned_off_in_windows_is_off() {
        let Some(place) = Place::new("approved") else { return };
        let (run, approved) = place.keys();
        set_at(&run, &approved, Some("a")).unwrap();
        approve(&approved, [3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(!is_on_at(&run, &approved));
        approve(&approved, [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(is_on_at(&run, &approved));
        approve(&approved, [3; 12]);
        set_at(&run, &approved, Some("a")).unwrap();
        assert!(is_on_at(&run, &approved));
    }

    #[test]
    fn a_path_the_system_cannot_read_is_refused() {
        let path = |length: usize| Path::new(&"가".repeat(length)).to_owned();
        assert!(quoted(&path(LONGEST - 2)).is_ok() && quoted(&path(LONGEST - 1)).is_err());
        let Some(place) = Place::new("long") else { return };
        let (run, approved) = place.keys();
        let longest = quoted(&path(LONGEST - 2)).unwrap();
        set_at(&run, &approved, Some(&longest)).unwrap();
        assert_eq!(text(&run, NAME), Some(longest));
    }
}
