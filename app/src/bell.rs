//! 받을 것이 생겼다고 다른 스레드를 한 번만 깨우는 표시.

use std::sync::atomic::{AtomicBool, Ordering};

/// 깨워 두었지만 아직 받아 가지 않았는지 여부.
pub struct Bell(AtomicBool);

impl Bell {
    pub const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    /// 깨워 둔 것이 없으면 `send`로 깨운다. 깨우지 못했으면(`false`) 다음에 다시 깨운다.
    pub fn ring(&self, send: impl FnOnce() -> bool) {
        if !self.0.swap(true, Ordering::SeqCst) && !send() {
            self.0.store(false, Ordering::SeqCst);
        }
    }

    /// 깨어났다. 받기 전에 부른다. 받은 뒤에 부르면 그사이에 온 것을 알리지 않는다.
    pub fn answer(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_rings_once_until_it_is_answered() {
        let bell = Bell::new();
        let rings = |sent| {
            let mut rang = false;
            bell.ring(|| {
                rang = true;
                sent
            });
            rang
        };
        assert!(rings(true) && !rings(true) && !rings(true));
        bell.answer();
        assert!(rings(true));
        bell.answer();
        // 화면이 열리기 전처럼 깨울 스레드가 없었다. 그 뒤의 것까지 막으면 화면이 바뀌지 않는다.
        assert!(rings(false) && rings(false) && rings(true) && !rings(true));
    }
}
