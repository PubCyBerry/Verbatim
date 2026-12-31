//! panic이 났을 때 하는 일.
//!
//! 스레드 하나가 panic으로 끝나면 앱이 멈춘 채 남으므로 앱을 끝낸다. 그래야 다음 실행에서 되돌리는 기록이 동작한다. `verbatim_core::guard`로
//! 감싼 일이면 끝내지 않는다. 음성 키보드는 키보드를 통째로 버리고 새로 만든다(`platform/android/keyboard/revive.rs`).
//!
//! 메시지는 어디에도 적지 않는다. 사용자의 글이 들어 있을 수 있다. 글자의 가운데를 자르면 그 글자가, 글이 든 오류를 `unwrap`하면 글 전체가
//! 들어간다. 앱을 직접 끝내는 까닭도 이것이다. `panic = "abort"`로 끝내면 표준 라이브러리가 메시지를 시스템에 넘기고, 시스템은 그것을
//! 로그와 버그 보고서에 적는다.

use std::panic::{self, Location, PanicHookInfo};
#[cfg(not(windows))]
use std::process;

use verbatim_core::guard::is_guarded;
use verbatim_engine::error;

/// 이제부터 panic이 나면 난 곳을 로그에 적고 앱을 끝낸다. 다른 hook보다 먼저 정한다.
pub fn end_the_app() {
    panic::set_hook(Box::new(|info| {
        error!("Verbatim", "{}", line(info, is_guarded()));
        if !is_guarded() {
            // Windows는 `abort`로 끝난 앱의 메모리를 오류 보고에 담는다. 거기에도 글이 있을 수 있다.
            #[cfg(windows)]
            verbatim_win::process::end();
            #[cfg(not(windows))]
            process::abort();
        }
    }));
}

/// 로그에 적을 줄.
fn line(info: &PanicHookInfo, guarded: bool) -> String {
    let place = info.location().map(Location::to_string).unwrap_or_default();
    if guarded { format!("gave up after a panic at {place}") } else { format!("panicked at {place}") }
}

/// hook은 프로세스에 하나다. 이것을 바꾸는 시험은 차례로 실행한다.
#[cfg(test)]
pub static HOOK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn a_panic_is_logged_without_its_message() {
        let _hook = HOOK.lock().unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        panic::set_hook(Box::new(move |info| sink.lock().unwrap().push((info.to_string(), line(info, is_guarded())))));
        let done = verbatim_core::guard::catch(|| -> u8 { panic!("비밀번호는 1234") });
        drop(panic::take_hook());

        assert_eq!(done, None);
        // 다른 시험의 panic이 섞일 수 있다.
        let lines = lines.lock().unwrap();
        let (_, line) = lines.iter().find(|(message, _)| message.contains("비밀번호는 1234")).unwrap();
        assert!(line.starts_with("gave up after a panic at ") && line.contains("panics.rs:"), "{line}");
        assert!(line.is_ascii() && !line.contains("1234"), "{line}");
    }
}
