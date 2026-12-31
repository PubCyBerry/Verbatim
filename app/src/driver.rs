//! NPU나 GPU의 드라이버 코드 안에서 앱이 종료되는 것에 대한 대비.
//!
//! 드라이버 안에서 프로세스가 종료되면 오류로 잡을 수 없고, 같은 설정으로 다시 시작하면 또 종료된다. 드라이버 코드를 실행하는 동안
//! [`Prefs::enter`](crate::prefs::Prefs::enter)로 적어 두고, 그 기록이 남아 있으면 다음 실행에서 [`judge`]로 막을지 정한다.
//! 그동안 사용자가 앱을 끝내거나 시스템이 메모리를 회수해도 기록이 남으므로 프로세스가 끝난 까닭을 함께 본다.
//!
//! Rust 코드의 panic도 드라이버의 오류처럼 SIGABRT로 끝난다. 그때 하던 일은 화면을 그리는 것처럼 드라이버와 상관없는 것일 수 있으므로
//! [`Prefs::record_panics`](crate::prefs::Prefs::record_panics)로 따로 적어 두고 구별한다.

use serde::{Deserialize, Serialize};

/// 드라이버의 오류로 볼 까닭이 없어도 같은 일에서 이만큼 연달아 끝나면 막는다. 드라이버가 멈춰 사용자가 앱을 끝냈거나, NPU를 쓰는
/// Rust 코드에서 panic이 되풀이되는 경우다.
const TIMES: u32 = 3;

/// 드라이버 코드를 실행하는 일. 문자열은 모델의 id다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriverCall {
    /// QNN 라이브러리를 열고 NPU 드라이버에 연결한다.
    Probe,
    /// 모델을 NPU에 올린다.
    Open(String),
    /// NPU에 올린 모델의 그래프를 처음 실행한다. 수는 그래프를 구별하는 번호다. 그래프마다 따로 세지 않으면, 다른 그래프가
    /// 끝났을 때 멈춘 그래프의 횟수까지 지워진다.
    FirstRun(String, u32),
    /// PC의 GPU를 찾고, 그 가운데 하나를 고른다. GPU마다 장치를 연다. 수는 이번에 열지 못한 GPU의 수다. 따로 세지 않으면, 처음 고른 것이
    /// 끝났을 때 그다음에 되풀이된 횟수까지 지워진다.
    FindGpu(u32),
    /// 모델을 PC의 GPU에 올리고 확인한다. 드라이버의 버전이 다르면 다른 일로 본다.
    Gpu { model: String, gpu: String, driver: String },
}

/// 끝나지 않은 채 남은 기록.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unfinished {
    pub call: DriverCall,
    /// 그 일을 하던 프로세스.
    pub pid: u32,
}

impl Unfinished {
    /// 그 프로세스가 끝난 까닭. `panicked`는 panic으로 끝난 프로세스들이고, `system`은 시스템이 아는 까닭을 읽는다.
    pub fn exit(&self, panicked: &[u32], system: impl FnOnce(u32) -> Option<Exit>) -> Option<Exit> {
        if panicked.contains(&self.pid) { Some(Exit::Panic) } else { system(self.pid) }
    }
}

/// 같은 일에서 연달아 끝난 횟수.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interrupted {
    pub call: DriverCall,
    pub times: u32,
}

/// 프로세스가 끝난 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// 네이티브 코드의 오류.
    Crash,
    /// Rust 코드의 panic. 어느 스레드에서 났는지는 알 수 없다.
    Panic,
    /// 앱이 하던 일과 상관없이 시스템이 끝냈다.
    Unrelated,
    /// 사용자나 시스템이 끝냈다. 드라이버가 멈춰 있었는지는 알 수 없다.
    Killed,
}

impl Exit {
    /// Android의 `ApplicationExitInfo`에 있는 `getReason()`과 `getStatus()`의 값.
    pub fn from_android(reason: i32, status: i32) -> Self {
        // REASON_SIGNALED, REASON_CRASH_NATIVE, REASON_PERMISSION_CHANGE, REASON_PACKAGE_STATE_CHANGE, REASON_PACKAGE_UPDATED
        const SIGNALED: i32 = 2;
        const CRASH_NATIVE: i32 = 5;
        const PERMISSION_CHANGE: i32 = 8;
        const PACKAGE_STATE_CHANGE: i32 = 15;
        const PACKAGE_UPDATED: i32 = 16;
        // SIGILL, SIGTRAP, SIGABRT, SIGBUS, SIGFPE, SIGSEGV, SIGSYS. 까닭이 신호이면 상태는 신호의 번호다.
        const FAULTS: [i32; 7] = [4, 5, 6, 7, 8, 11, 31];
        match reason {
            CRASH_NATIVE => Self::Crash,
            SIGNALED if FAULTS.contains(&status) => Self::Crash,
            PERMISSION_CHANGE | PACKAGE_STATE_CHANGE | PACKAGE_UPDATED => Self::Unrelated,
            _ => Self::Killed,
        }
    }
}

/// 지난 실행이 `call`을 하다가 끝난 뒤에 할 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// 같은 일을 다시 하지 않는다.
    Block,
    /// 다시 해 본다. 값은 적어 둘 횟수.
    Retry(Option<Interrupted>),
}

/// `exit`는 프로세스가 끝난 까닭이고 알 수 없으면 `None`. `before`는 앞서 적어 둔 횟수다.
pub fn judge(call: &DriverCall, exit: Option<Exit>, before: Option<Interrupted>) -> Verdict {
    let before = before.filter(|before| before.call == *call);
    match exit {
        Some(Exit::Crash) => Verdict::Block,
        Some(Exit::Unrelated) => Verdict::Retry(before),
        Some(Exit::Killed | Exit::Panic) | None => {
            let times = before.map_or(0, |before| before.times) + 1;
            if times >= TIMES {
                Verdict::Block
            } else {
                Verdict::Retry(Some(Interrupted { call: call.clone(), times }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_native_faults_are_crashes() {
        // REASON_CRASH_NATIVE, 그리고 SIGSEGV, SIGABRT, SIGTRAP, SIGSYS로 끝난 REASON_SIGNALED.
        for (reason, status) in [(5, 11), (5, 0), (2, 11), (2, 6), (2, 5), (2, 31)] {
            assert_eq!(Exit::from_android(reason, status), Exit::Crash, "{reason} {status}");
        }
        // SIGKILL, 메모리 부족, ANR, 사용자가 끝냄, 알 수 없음. 신호가 아닌 까닭의 상태는 신호의 번호가 아니다.
        for (reason, status) in [(2, 9), (3, 0), (6, 0), (10, 0), (10, 11), (0, 0)] {
            assert_eq!(Exit::from_android(reason, status), Exit::Killed, "{reason} {status}");
        }
        assert_eq!(Exit::from_android(16, 0), Exit::Unrelated);
    }

    #[test]
    fn a_crash_blocks_at_once() {
        assert_eq!(judge(&DriverCall::Probe, Some(Exit::Crash), None), Verdict::Block);
    }

    #[test]
    fn a_panic_is_told_from_a_driver_fault() {
        let unfinished = Unfinished { call: DriverCall::Open("nano".to_owned()), pid: 7 };
        // 둘 다 시스템에는 SIGABRT로 남는다.
        let aborted = |_| Some(Exit::from_android(5, 6));
        assert_eq!(unfinished.exit(&[6, 7], aborted), Some(Exit::Panic));
        assert_eq!(unfinished.exit(&[], aborted), Some(Exit::Crash));
        // 다른 프로세스의 panic이다.
        assert_eq!(unfinished.exit(&[6], aborted), Some(Exit::Crash));
        assert_eq!(unfinished.exit(&[6], |_| None), None);
    }

    #[test]
    fn being_killed_or_panicking_blocks_only_after_three_times_in_a_row() {
        for exit in [Some(Exit::Killed), Some(Exit::Panic), None] {
            let call = DriverCall::Open("nano".to_owned());
            let Verdict::Retry(first) = judge(&call, exit, None) else { panic!("blocked too early") };
            let Verdict::Retry(second) = judge(&call, exit, first) else { panic!("blocked too early") };
            // 업데이트로 끝난 것은 세지 않는다.
            assert_eq!(judge(&call, Some(Exit::Unrelated), second.clone()), Verdict::Retry(second.clone()));
            // 다른 일은 처음부터 센다.
            let other = DriverCall::FirstRun("nano".to_owned(), 0);
            assert_eq!(
                judge(&other, exit, second.clone()),
                Verdict::Retry(Some(Interrupted { call: other.clone(), times: 1 }))
            );
            assert_eq!(judge(&call, exit, second), Verdict::Block);
        }
    }
}
