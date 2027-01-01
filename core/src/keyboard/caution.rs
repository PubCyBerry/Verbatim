//! 뒤가 빠졌거나 틀렸을 수 있는 구간이 있었다고 알리는 안내.
//!
//! 그 글이 입력란에 남아 있는 동안에만, 말이 끝난 뒤 한 번 보인다.

use super::scene::Scene;
use crate::{say::models::cut_short, state::Segment};

/// 안내를 어디까지 했는지.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    /// 알릴 것이 없거나 다 알렸다.
    #[default]
    Over,
    /// 아직 [`Scene`]에 넘기지 않았다. 보이다가 입력란이 다시 열려 없어졌으면 치울 시각이 있다.
    Waits(Option<u64>),
    /// [`Scene`]에 있다. 보이고 있거나 앞의 알림을 기다린다.
    Told,
}

#[derive(Debug, Default)]
pub struct Caution {
    stage: Stage,
    /// 끊긴 글이 이번에 말한 글을 지워도 남는지 여부. 손을 댔거나 다시 말하기 시작하면 그 앞의 글은 남는다.
    kept: bool,
    /// 화면 낭독기로 이미 읽었는지 여부.
    read: bool,
    /// [`Scene`]에 넘긴 글. 보이는 동안 화면 언어가 바뀌어도 그 알림을 찾는다.
    told: &'static str,
}

impl Caution {
    /// 구간의 글을 입력란에 넣는다.
    pub fn hear(&mut self, segment: &Segment, scene: &mut Scene) {
        if !segment.cut_short() || segment.text.trim().is_empty() {
            return;
        }
        // 앞의 안내가 남아 있으면 말이 끝난 뒤에 한 번만 알린다.
        let left = scene.withdraw(self.told).is_some() || matches!(self.stage, Stage::Waits(_));
        let kept = self.kept && left;
        *self = Self { stage: Stage::Waits(None), kept, ..Self::default() };
    }

    /// 일을 하나 마칠 때마다 부른다. `said`는 이번에 말한 글이 커서 앞에 그대로 있는지 여부다.
    pub fn follow(&mut self, said: bool, scene: &Scene) {
        if self.stage == Stage::Told && !scene.tells(self.told) {
            *self = Self::default();
        }
        self.kept |= self.stage != Stage::Over && !said;
    }

    /// 알릴 것이 있거나 알리고 있는지 여부.
    pub fn is_open(&self) -> bool {
        self.stage != Stage::Over
    }

    /// 말이 끝나고 정리한 글까지 들어갔다. 뺀 말을 알린 다음에 부른다. `stands`는 말한 글이 입력란에 남아 있는지 여부다.
    ///
    /// 화면 낭독기로 읽어야 하면 `true`다.
    pub fn tell(&mut self, scene: &mut Scene, stands: bool, now: u64) -> bool {
        if !stands {
            self.withdraw(scene);
            return false;
        }
        let Stage::Waits(until) = self.stage else { return false };
        if until.is_some_and(|until| until <= now) {
            *self = Self::default();
            return false;
        }
        self.told = cut_short();
        scene.tell_after(self.told.to_owned(), now);
        if let Some(until) = until {
            scene.shorten_notice(self.told, until);
        }
        self.stage = Stage::Told;
        !std::mem::replace(&mut self.read, true)
    }

    /// 입력란이 다시 열려 [`Scene::open`]이 알림을 치우기 전에 부른다. 같은 칸이면 남은 시간만큼 다시 보인다. 글자를 칠 때마다 다시 여는
    /// 앱에서 안내가 계속 남지 않게 한다.
    pub fn reopen(&mut self, scene: &mut Scene, stays: bool) {
        let shown = scene.withdraw(self.told);
        if !stays {
            *self = Self::default();
        } else if self.stage == Stage::Told {
            match shown {
                Some(until) => self.stage = Stage::Waits(until),
                None => *self = Self::default(),
            }
        }
    }

    /// 화면을 돌려 새로 만든 키보드가 앞의 키보드 `scene`에서 이어받는다. 돌리는 동안에는 보이지 않았으므로 처음부터 다시 보인다.
    pub fn hand_over(mut self, scene: &mut Scene) -> Self {
        self.reopen(scene, true);
        if let Stage::Waits(until) = &mut self.stage {
            *until = None;
        }
        self
    }

    /// 이번에 말한 글을 지웠다.
    pub fn take_back(&mut self, scene: &mut Scene) {
        if !self.kept {
            self.withdraw(scene);
        }
    }

    /// 알리지 않는다. 보이고 있으면 치운다.
    pub fn withdraw(&mut self, scene: &mut Scene) {
        scene.withdraw(self.told);
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        keyboard::scene::Enter,
        keys::{Cursor, Editor, Memory},
        say::{Locale, within},
        state::SegmentState,
    };

    fn open(scene: &mut Scene) {
        let cursor = Cursor { start: 0, end: 0, composed: -1 };
        scene.open(Editor::from_editor(1, 0), "말", cursor, Enter::Line, false);
    }

    /// 끊긴 구간을 넣은 뒤의 안내와 화면.
    fn cut() -> (Caution, Scene) {
        let (mut caution, mut scene) = (Caution::default(), Scene::new(Memory::default()));
        open(&mut scene);
        hear(&mut caution, &mut scene, "말", true);
        caution.follow(true, &scene);
        (caution, scene)
    }

    fn hear(caution: &mut Caution, scene: &mut Scene, text: &str, cut: bool) {
        let (text, note) = (text.to_owned(), cut.then(|| "끊김".to_owned()));
        caution.hear(&Segment { state: SegmentState::Done, text, note, ..Segment::default() }, scene);
    }

    #[test]
    fn only_a_text_that_was_cut_short_is_told_and_only_once() {
        let (mut caution, mut scene) = (Caution::default(), Scene::new(Memory::default()));
        hear(&mut caution, &mut scene, "말", false);
        hear(&mut caution, &mut scene, " ", true);
        assert!(!caution.is_open());
        let (mut caution, mut scene) = cut();
        assert!(caution.tell(&mut scene, true, 0) && scene.notice_shown() == Some(cut_short()));
        assert!(!caution.tell(&mut scene, true, 10));
        scene.tick(4000);
        caution.follow(true, &scene);
        assert!(!caution.is_open() && !caution.tell(&mut scene, true, 4000) && scene.notice_shown().is_none());
    }

    /// 글자를 칠 때마다 다시 열어도 처음 보인 때부터 센다.
    #[test]
    fn it_is_shown_for_the_rest_of_its_time_when_the_field_opens_again() {
        let (mut caution, mut scene) = cut();
        caution.tell(&mut scene, true, 0);
        for now in [1000, 2000, 3000] {
            caution.reopen(&mut scene, true);
            open(&mut scene);
            caution.follow(true, &scene);
            // 화면 낭독기로 다시 읽지 않는다.
            assert!(!caution.tell(&mut scene, true, now));
            assert_eq!(scene.notice_shown(), Some(cut_short()));
        }
        scene.tick(4000);
        assert_eq!(scene.notice_shown(), None);
        caution.reopen(&mut scene, true);
        assert!(!caution.is_open());
    }

    #[test]
    fn it_goes_on_after_the_screen_is_turned_but_not_in_another_field() {
        for told in [false, true] {
            for stays in [false, true] {
                let (mut caution, mut last) = cut();
                if told {
                    caution.tell(&mut last, true, 0);
                }
                let mut caution = caution.hand_over(&mut last);
                let mut scene = Scene::new(Memory::default());
                scene.take_after(&last, 3000);
                caution.reopen(&mut scene, stays);
                open(&mut scene);
                caution.tell(&mut scene, true, 5000);
                assert_eq!(scene.notice_shown().is_some(), stays, "{told}");
                scene.tick(8999);
                assert_eq!(scene.notice_shown().is_some(), stays, "{told}");
            }
        }
    }

    #[test]
    fn it_is_not_shown_for_a_text_that_was_taken_back_or_is_gone() {
        for told in [false, true] {
            for erased in [false, true] {
                let (mut caution, mut scene) = cut();
                if told {
                    caution.tell(&mut scene, true, 0);
                }
                match erased {
                    true => caution.take_back(&mut scene),
                    false => drop(caution.tell(&mut scene, false, 10)),
                }
                assert!(!caution.is_open() && !scene.tells(cut_short()));
                assert!(!caution.tell(&mut scene, true, 20) && scene.notice_shown().is_none());
            }
        }
    }

    /// 앞에서 말한 글은 뒤에 말한 글을 버려도 남는다.
    #[test]
    fn an_earlier_text_is_still_told_when_a_later_one_is_discarded() {
        for cut_again in [false, true] {
            let (mut caution, mut scene) = cut();
            caution.follow(false, &scene);
            hear(&mut caution, &mut scene, "뒤의 말", cut_again);
            caution.follow(true, &scene);
            caution.take_back(&mut scene);
            assert!(caution.tell(&mut scene, true, 0) && scene.notice_shown() == Some(cut_short()));
        }
    }

    #[test]
    fn a_notice_in_the_language_before_is_still_found() {
        let (mut caution, mut scene) = cut();
        caution.tell(&mut scene, true, 0);
        within(Locale::English, || {
            caution.follow(true, &scene);
            assert!(caution.is_open() && scene.notice_shown().is_some());
            caution.withdraw(&mut scene);
            assert_eq!(scene.notice_shown(), None);
        });
    }
}
