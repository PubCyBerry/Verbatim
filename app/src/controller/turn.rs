//! 뒤에서 하는 일의 차례.
//!
//! 음성 파일을 받아쓰기, 녹음을 다시 받아쓰기, 글이 없는 녹음을 채우기, 화자를 다시 나누기는 한 번에 하나만 한다. [`Turn`]을 가진 쪽만 일하고,
//! 놓으면 앱이 저절로 할 일이 남았는지 다시 찾는다.

use std::sync::atomic::Ordering;

use super::{Controller, import::AFTER_SPEECH, picked::drop_copy};

/// 지금 일하는 쪽이 갖는 것. 놓으면 가져온 파일의 사본과 화면의 진행을 지운다. 읽던 파일을 먼저 닫아야 한다.
pub(super) struct Turn {
    controller: &'static Controller,
    looks: bool,
}

impl Turn {
    /// 저절로 시작한 일을 하지 못했다. 놓은 뒤에 바로 다시 찾으면 같은 일을 되풀이하므로, 다음에 부를 때 찾는다.
    pub(super) fn give_up(mut self) {
        self.looks = false;
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let importer = &self.controller.importer;
        drop_copy(&self.controller.dirs.files);
        // 그 사이에 다음 파일을 골랐으면 그것을 가져오는 중으로 보인다.
        let picked = !importer.opening.lock().unwrap().tickets.is_empty();
        // 진행이 없어진 것을 본 쪽이 바로 다음 일을 시킬 수 있게 함께 바꾼다.
        self.controller.view.update(|s| {
            if !picked {
                s.importing = None;
            }
            importer.taken.store(false, Ordering::SeqCst);
        });
        if self.looks {
            self.controller.look_for_work();
        }
    }
}

impl Controller {
    /// 뒤에서 하는 일을 시작한다. 다른 일을 하고 있으면 `None`.
    pub(super) fn take_turn(&'static self) -> Option<Turn> {
        if self.importer.taken.swap(true, Ordering::SeqCst) {
            return None;
        }
        self.importer.stopped.store(false, Ordering::SeqCst);
        Some(Turn { controller: self, looks: true })
    }

    /// 앱이 저절로 할 일을 찾아 시작한다. 하던 일이 끝났거나, 할 수 있게 되었을 때마다 부른다.
    pub(super) fn look_for_work(&'static self) {
        self.fill_sounds();
        self.divide_owed();
    }

    /// 뒤에서 하는 일이 있는지 여부. 자동 시험은 이것이 끝난 뒤에 다음 파일을 넣는다.
    pub fn is_taken(&self) -> bool {
        self.importer.taken.load(Ordering::SeqCst)
    }

    /// 사용자가 하던 일이 없어 뒤에서 하는 일을 이어 가도 되는지 여부. 말을 마친 직후와, 음성 모델을 견주거나 언어 모델이 답하는 동안에는 쉰다.
    /// 말하는 중인지는 부르는 쪽에서 따로 본다.
    pub(super) fn may_work(&self) -> bool {
        let spoke = *self.released.lock().unwrap();
        spoke.is_none_or(|at| at.elapsed() >= AFTER_SPEECH) && !self.is_comparing() && !self.writer.busy()
    }
}

#[cfg(test)]
mod tests {
    use crate::controller::session::tests::controller;

    #[test]
    fn only_one_works_at_a_time_and_the_screen_is_cleared_after_it() {
        let (controller, _dir) = controller();
        let turn = controller.take_turn().unwrap();
        assert!(controller.take_turn().is_none() && controller.is_taken());
        controller.view.update(|s| s.importing = Some(Default::default()));
        controller.stop_import();
        drop(turn);
        assert!(!controller.is_taken() && controller.view.read(|s| s.importing.is_none()));
        // 앞의 일을 멈추라고 한 것이 다음 일까지 멈추지 않는다.
        let turn = controller.take_turn().unwrap();
        assert!(!controller.importer.stopped.load(std::sync::atomic::Ordering::SeqCst));
        turn.give_up();
        assert!(!controller.is_taken());
    }
}
