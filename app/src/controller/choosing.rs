//! 음성 모델이 헷갈린 낱말을 모아 두었다가, 말이 끝나면 언어 모델의 확률로 맞는 말을 고른다.
//!
//! 전사 스레드가 구간을 확정한 뒤 쉴 때 헷갈린 낱말을 찾아 넘기고, 언어 모델의 스레드가 글을 정리한 뒤에 가져간다.

use std::{
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use verbatim_core::{
    choose::{self, Doubt},
    record::Source,
    state::State,
};
use verbatim_engine::{asr, info};

use super::{Controller, writer::Open};

/// 헷갈린 낱말을 고를지 여부.
///
/// 처음 보는 문장에서 맞게 고친 낱말만큼 다른 틀린 말로 바뀌어 꺼 두었다. 바뀐 낱말의 90% 넘게 맞는 기준을 찾으면 켠다.
const PICKS: bool = false;

/// 고르게 한 때부터 답할 때까지 쓰는 가장 긴 시간. 이미 넣은 글이 뒤늦게 바뀌지 않게 한다.
const WITHIN: Duration = Duration::from_secs(1);

/// 그만두라고 했는지 확인하는 간격.
const GLANCE: Duration = Duration::from_millis(20);

/// 음성 키보드로 말한 구간 하나.
struct Heard {
    id: i32,
    record: u64,
    /// 음성 모델이 적은 그대로의 글과 헷갈린 낱말. 아직 찾고 있으면 `None`이다.
    found: Option<(String, Vec<Doubt>)>,
}

/// 마지막 받아쓰기에서 아직 고르지 않은 낱말.
#[derive(Default)]
pub(super) struct Doubted {
    heard: Mutex<Vec<Heard>>,
    told: Condvar,
}

impl Doubted {
    pub(super) fn is_broken(&self) -> bool {
        self.heard.is_poisoned()
    }

    /// 이 구간에서 곧 찾는다. 앞의 받아쓰기에서 남은 것은 버린다.
    pub(super) fn expect(&self, id: i32, record: u64) {
        let mut heard = self.heard.lock().unwrap();
        heard.retain(|heard| heard.record == record && heard.id != id);
        heard.push(Heard { id, record, found: None });
    }

    fn expects(&self, id: i32) -> bool {
        self.heard.lock().unwrap().iter().any(|heard| heard.id == id)
    }

    /// 다 찾았다.
    fn tell(&self, id: i32, said: &str, doubts: Vec<Doubt>) {
        let mut heard = self.heard.lock().unwrap();
        if let Some(heard) = heard.iter_mut().find(|heard| heard.id == id) {
            heard.found = Some((said.to_owned(), doubts));
        }
        // 찾은 것이 하나도 없으면 고를 것이 없다.
        if heard.iter().all(|heard| heard.found.as_ref().is_some_and(|(_, doubts)| doubts.is_empty())) {
            heard.clear();
        }
        drop(heard);
        self.told.notify_all();
    }

    fn is_empty(&self) -> bool {
        self.heard.lock().unwrap().is_empty()
    }

    /// 다 찾기를 기다려 꺼낸다. 그 전에 `stopped`가 참이 되면 찾은 것만 꺼낸다.
    fn take(&self, stopped: &dyn Fn() -> bool) -> Vec<(String, Vec<Doubt>)> {
        let mut heard = self.heard.lock().unwrap();
        while heard.iter().any(|heard| heard.found.is_none()) && !stopped() {
            heard = self.told.wait_timeout(heard, GLANCE).unwrap().0;
        }
        heard.drain(..).filter_map(|heard| heard.found).collect()
    }
}

impl Controller {
    /// 구간 `id`를 확정했다. 음성 키보드로 말했고 저절로 다듬으면 헷갈린 낱말을 찾게 한다. 확정한 글을 알리기 전에 부른다.
    pub(super) fn expect_doubts(&self, id: i32, record: u64, source: Source) {
        if PICKS && source == Source::Keyboard && self.view.read(State::tidies) && !self.field.lock().unwrap().phrase {
            self.writer.doubted.expect(id, record);
        }
    }

    /// 구간 `id`에서 헷갈린 낱말을 찾아야 하는지 여부.
    pub(super) fn wants_doubts(&self, id: i32) -> bool {
        self.writer.doubted.expects(id)
    }

    pub(super) fn tell_doubts(&self, id: i32, said: &str, doubts: Vec<asr::Doubt>) {
        let others = |doubt: asr::Doubt| {
            let others = doubt.others.into_iter().map(|other| (other.text, other.gap)).collect();
            Doubt { range: doubt.range, others }
        };
        self.writer.doubted.tell(id, said, doubts.into_iter().map(others).collect());
    }

    /// 음성 키보드로 방금 말한 글에 고를 낱말이 있거나, 있는지 찾고 있는지 여부.
    pub fn has_doubts(&self) -> bool {
        self.view.read(State::tidies) && !self.writer.doubted.is_empty()
    }

    /// `said`에서 헷갈린 낱말을 골라 바꾼 글. 바꿀 것이 없거나, 언어 모델이 열려 있지 않거나, [`WITHIN`] 안에 고르지 못하면 `None`이다.
    pub(super) fn choose_words(
        &self,
        open: Option<&mut Open>,
        said: &str,
        since: Instant,
        stop: &AtomicBool,
    ) -> Option<String> {
        let stopped = || stop.load(Ordering::Relaxed) || since.elapsed() >= WITHIN;
        // 이것만 하려고 열면 여는 동안 기다릴 수 있는 시간이 지난다. 이번에 말한 것은 버린다.
        let Some(open) = open else {
            self.writer.doubted.take(&|| true);
            return None;
        };
        let heard = self.writer.doubted.take(&stopped);
        let found_ms = since.elapsed().as_millis();
        let start = choose::tail(said);
        let (front, said) = said.split_at(start);
        let dictionary: Vec<String> =
            self.records.lock().unwrap().dictionary.iter().map(|entry| entry.word.clone()).collect();
        let tries = choose::tries(said, &choose::carry(&heard, said), &dictionary);
        if tries.is_empty() || stopped() {
            return None;
        }
        let weights = open.weigh(&choose::texts(said, &tries), &stopped);
        let picked = weights.as_ref().and_then(|weights| choose::pick(said, &tries, weights));
        // 말한 내용은 로그에 적지 않는다.
        info!(
            "Verbatim",
            "words chosen: tries={} waited={found_ms}ms total={}ms done={} changed={}",
            tries.len(),
            since.elapsed().as_millis(),
            weights.is_some(),
            picked.is_some()
        );
        picked.map(|picked| [front, &picked].concat())
    }
}

#[cfg(test)]
mod tests {
    use std::{ops::Range, sync::Arc, thread};

    use super::*;

    fn doubts(range: Range<usize>) -> Vec<Doubt> {
        vec![Doubt { range, others: vec![("소띠".to_owned(), 1.0)] }]
    }

    #[test]
    fn doubts_are_kept_until_they_are_taken_once() {
        let doubted = Doubted::default();
        assert!(doubted.is_empty() && !doubted.expects(1));
        // 부르지 않은 구간의 것은 받지 않는다.
        doubted.tell(1, "소티", doubts(0..6));
        assert!(doubted.is_empty());
        doubted.expect(1, 10);
        assert!(!doubted.is_empty() && doubted.expects(1));
        doubted.tell(1, "소티", doubts(0..6));
        doubted.expect(2, 10);
        doubted.tell(2, "네", Vec::new());
        assert_eq!(doubted.take(&|| false), [("소티".to_owned(), doubts(0..6)), ("네".to_owned(), Vec::new())]);
        assert!(doubted.is_empty());
        // 찾은 것이 없으면 고를 것도 없다.
        doubted.expect(3, 10);
        doubted.tell(3, "네", Vec::new());
        assert!(doubted.is_empty());
        // 새로 받아쓰면 앞의 것을 버린다.
        doubted.expect(4, 10);
        doubted.tell(4, "소티", doubts(0..6));
        doubted.expect(5, 11);
        assert!(!doubted.expects(4));
    }

    #[test]
    fn taking_waits_until_all_is_found_or_it_is_stopped() {
        let doubted = Arc::new(Doubted::default());
        doubted.expect(1, 10);
        let teller = doubted.clone();
        let telling = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            teller.tell(1, "소티", doubts(0..6));
        });
        assert_eq!(doubted.take(&|| false).len(), 1);
        telling.join().unwrap();
        doubted.expect(2, 10);
        assert_eq!(doubted.take(&|| true), []);
        assert!(doubted.is_empty());
    }
}
