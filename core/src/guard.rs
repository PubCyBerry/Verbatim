//! 실패하면 버려도 되는 일을 감싸, 거기에서 난 panic이 앱을 끝내지 않게 한다.
//!
//! 감싸지 않은 곳의 panic은 앱을 끝내야 한다. 앱의 panic hook이 [`is_guarded`]로 구별한다. 그래서 `catch_unwind`를 바로 부르지 않고
//! 이 모듈을 쓴다.

use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
};

thread_local! {
    static GUARDED: Cell<bool> = const { Cell::new(false) };
}

/// `run`의 결과. 릴리스에서는 도중에 panic이 나면 `None`이다.
///
/// 개발용 빌드에서는 잡지 않는다. 잡으면 시험이 만난 결함이 답을 버린 것으로 보여 드러나지 않는다.
///
/// `run`은 글을 읽어 값을 만들기만 해야 한다. 밖의 값을 바꾸거나 lock을 잡으면, 도중에 끝났을 때 반쯤 바뀐 값이 남는다.
pub fn guard<T>(run: impl FnOnce() -> T) -> Option<T> {
    if cfg!(debug_assertions) { Some(run()) } else { catch(run) }
}

/// 어느 빌드에서나 panic을 잡는 [`guard`]. 잡는 것 자체를 시험할 때만 바로 부른다.
pub fn catch<T>(run: impl FnOnce() -> T) -> Option<T> {
    let outer = GUARDED.replace(true);
    let done = catch_unwind(AssertUnwindSafe(run));
    GUARDED.set(outer);
    done.ok()
}

/// 이 스레드에서 난 panic을 [`catch`]가 잡을지 여부.
pub fn is_guarded() -> bool {
    GUARDED.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_only_a_missing_result() {
        let slice = |at: usize| catch(|| "가나"[..at].to_owned());
        assert_eq!((slice(3), slice(1), slice(6)), (Some("가".to_owned()), None, Some("가나".to_owned())));
        assert!(!is_guarded());
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic = "expected by the test"]
    fn a_test_still_sees_the_panic() {
        guard(|| panic!("expected by the test"));
    }

    #[test]
    fn only_the_work_inside_is_guarded() {
        let inside = catch(|| {
            assert!(is_guarded());
            // 안쪽이 실패해도 바깥쪽은 아직 감싸여 있다.
            assert_eq!(catch(|| -> u8 { panic!("expected by the test") }), None);
            let other = std::thread::spawn(is_guarded).join().unwrap();
            (is_guarded(), other)
        });
        assert_eq!(inside, Some((true, false)));
        assert!(!is_guarded());
    }
}
