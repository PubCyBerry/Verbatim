//! 처음 쓰는 사람에게 다음에 누를 것을 짚어 주는 차례.
//!
//! 어디까지 했는지 적어 두지 않고 지금의 상태에서 정한다. 시스템의 설정에서 하고 돌아와도, 도중에 앱이 끝나도 맞는 곳에서 이어진다.

use crate::{
    catalog::{self, Model},
    keyboard::Setup,
    state::{Engine, State},
};

/// 다음에 누를 것.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// 음성 모델을 받는다.
    Model,
    /// 마이크를 눌러 말해 본다. 권한은 이때 묻는다.
    Microphone,
    /// 음성 키보드를 켜고 고른다.
    Keyboard,
    /// 언어 모델을 받는다.
    Writer,
}

impl Step {
    /// 다음에 할 일. 안내를 보지 않거나, 다 했거나, 기다려야 하면 `None`이다.
    pub fn next(state: &State) -> Option<Self> {
        if !state.guide || state.recording {
            return None;
        }
        let moving = |model: Model| state.model(model).file.transfer.is_some();
        // 다 받은 뒤 모델을 열기 전에도 `NoModel`이다.
        let begun = |model: Model| moving(model) || state.model(model).file.installed;
        let turned_on = !matches!(state.keyboard, Setup::Off | Setup::On);
        match state.engine {
            Engine::NoModel if !catalog::ALL.into_iter().any(begun) => Some(Self::Model),
            // 받는 동안 키보드를 켤 수 있다.
            Engine::NoModel | Engine::Loading { .. } => (!turned_on).then_some(Self::Keyboard),
            Engine::Failed(_) => None,
            Engine::Ready(_) if !state.hears => Some(Self::Microphone),
            Engine::Ready(_) if !turned_on => Some(Self::Keyboard),
            Engine::Ready(_) => state.suggests_writer().filter(|&model| !moving(model)).map(|_| Self::Writer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        device::Device,
        settings::Settings,
        state::{Ready, Transfer, WordSource},
    };

    fn ready() -> Engine {
        Engine::Ready(Ready {
            model: catalog::DEFAULT,
            description: String::new(),
            device: Device::Cpu,
            load_ms: 0,
            threads: 1,
            supports_style: true,
            words: WordSource::Model,
        })
    }

    #[test]
    fn each_thing_done_leads_to_the_next() {
        let mut state = State::new(Settings::default());
        (state.keyboard, state.guide) = (Setup::Off, true);
        assert_eq!(Step::next(&state), Some(Step::Model));
        // 모델을 받는 동안에는 키보드를 켠다. 시스템에서 켜기만 했으면 고르는 것이 남았다.
        state.model_mut(catalog::DEFAULT).file.transfer = Some(Transfer::default());
        assert_eq!(Step::next(&state), Some(Step::Keyboard));
        state.keyboard = Setup::On;
        assert_eq!(Step::next(&state), Some(Step::Keyboard));
        state.keyboard = Setup::Chosen;
        assert_eq!(Step::next(&state), None, "there is nothing to do but wait");
        let file = &mut state.model_mut(catalog::DEFAULT).file;
        (file.transfer, file.installed) = (None, true);
        assert_eq!(Step::next(&state), None, "the model is about to be opened");
        state.engine = ready();
        assert_eq!(Step::next(&state), Some(Step::Microphone));
        state.hears = true;
        assert_eq!(Step::next(&state), Some(Step::Writer));
        state.model_mut(catalog::DEFAULT_WRITER).file.transfer = Some(Transfer::default());
        assert_eq!(Step::next(&state), None);
    }

    #[test]
    fn nothing_is_pointed_at_while_listening_or_after_it_is_turned_off() {
        let mut state = State::new(Settings::default());
        (state.engine, state.keyboard, state.guide) = (ready(), Setup::Off, true);
        assert!(Step::next(&state).is_some());
        state.recording = true;
        assert_eq!(Step::next(&state), None);
        (state.recording, state.guide) = (false, false);
        assert_eq!(Step::next(&state), None);
    }

    #[test]
    fn a_computer_has_no_keyboard_to_turn_on() {
        let mut state = State::new(Settings::default());
        (state.engine, state.hears, state.guide) = (ready(), true, true);
        assert_eq!(state.keyboard, Setup::Unsupported);
        assert_eq!(Step::next(&state), Some(Step::Writer));
    }
}
