//! 음성 모델이 헷갈린 낱말을 모아 두었다가, 말이 끝나면 언어 모델의 확률로 맞는 말을 고른다.
//!
//! 전사 스레드가 구간을 확정한 뒤 쉴 때 헷갈린 낱말을 찾아 넘긴다. 음성 키보드로 말한 글은 정리한 뒤 바로 고르고, 앱에서 받아쓴 기록은 다 받아쓴
//! 뒤 쉬는 동안 구간마다 고른다.

use std::{
    ops::Range,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use verbatim_core::{
    choose::{self, Doubt, Try},
    record::{Keep, Source},
    state::State,
};
use verbatim_engine::{asr, info};

use super::{
    Controller,
    session::Unfinished,
    writer::{Job, Open},
};

/// 헷갈린 낱말을 고를지 여부.
///
/// 처음 보는 문장에서 맞게 고친 낱말만큼 다른 틀린 말로 바뀌어 꺼 두었다. 바뀐 낱말의 90% 넘게 맞는 기준을 찾으면 켠다.
const PICKS: bool = false;

/// 고르게 한 때부터 답할 때까지 쓰는 가장 긴 시간. 이미 넣은 글이 뒤늦게 바뀌지 않게 한다.
const WITHIN: Duration = Duration::from_secs(1);

/// 그 가운데 헷갈린 낱말을 다 찾기를 기다리는 가장 긴 시간. 지나면 찾은 것에서만 고른다.
const FINDING: Duration = Duration::from_millis(400);

/// 그만두라고 했는지 확인하는 간격.
const GLANCE: Duration = Duration::from_millis(20);

/// 앱에서 받아쓴 기록에서 고르기를 기다리는 가장 많은 구간. 넘으면 먼저 말한 것부터 버린다.
const MOST: usize = 1_000;

/// 글이 있는 구간 하나.
struct Heard {
    id: i32,
    record: u64,
    source: Source,
    /// 음성 모델이 적은 그대로의 글과 헷갈린 낱말. 아직 찾고 있으면 `None`이다.
    found: Option<(String, Vec<Doubt>)>,
}

/// 아직 고르지 않은 낱말. 음성 키보드의 것은 마지막 받아쓰기의 것만 둔다.
#[derive(Default)]
pub(super) struct Doubted {
    heard: Mutex<Vec<Heard>>,
    told: Condvar,
    /// 음성 키보드의 마지막 받아쓰기에서 바꾸기 전의 말과 바꾼 말.
    chosen: Mutex<Vec<(String, String)>>,
    /// 기록에서 고르는 일을 맡겨 둔 채인지 여부.
    queued: AtomicBool,
}

impl Doubted {
    pub(super) fn is_broken(&self) -> bool {
        self.heard.is_poisoned() || self.chosen.is_poisoned()
    }

    /// 이 구간에서 곧 찾는다. 음성 키보드의 앞 받아쓰기에서 남은 것은 버린다.
    pub(super) fn expect(&self, id: i32, record: u64, source: Source) {
        let mut heard = self.heard.lock().unwrap();
        let old = |heard: &Heard| source == Source::Keyboard && heard.source == source && heard.record != record;
        heard.retain(|heard| heard.id != id && !old(heard));
        if heard.len() >= MOST {
            heard.remove(0);
        }
        heard.push(Heard { id, record, source, found: None });
        if source == Source::Keyboard {
            self.chosen.lock().unwrap().clear();
        }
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
        let nothing = |heard: &Heard| heard.found.as_ref().is_some_and(|(_, doubts)| doubts.is_empty());
        // 음성 키보드의 글은 구간들의 글이 모두 있어야 낱말의 자리를 안다. 찾은 것이 하나도 없으면 고를 것도 없다.
        let idle = heard.iter().filter(|heard| heard.source == Source::Keyboard).all(nothing);
        heard.retain(|heard| !nothing(heard) || heard.source == Source::Keyboard && !idle);
        drop(heard);
        self.told.notify_all();
    }

    fn is_empty(&self, source: Source) -> bool {
        self.heard.lock().unwrap().iter().all(|heard| heard.source != source)
    }

    /// 음성 키보드로 말한 것을 다 찾기를 기다려 꺼낸다. 그 전에 `stopped`가 참이 되면 찾은 것만 꺼낸다.
    fn take(&self, stopped: &dyn Fn() -> bool) -> Vec<(String, Vec<Doubt>)> {
        let mut heard = self.heard.lock().unwrap();
        let typed = |heard: &Heard| heard.source == Source::Keyboard;
        while heard.iter().any(|heard| typed(heard) && heard.found.is_none()) && !stopped() {
            heard = self.told.wait_timeout(heard, GLANCE).unwrap().0;
        }
        heard.extract_if(.., |heard| typed(heard)).filter_map(|heard| heard.found).collect()
    }

    /// 앱에서 받아쓴, 다 찾은 구간들과 그 기록.
    fn ready(&self) -> Vec<(i32, u64)> {
        let heard = self.heard.lock().unwrap();
        let ready = heard.iter().filter(|heard| heard.source == Source::App && heard.found.is_some());
        ready.map(|heard| (heard.id, heard.record)).collect()
    }

    fn found(&self, id: i32) -> Option<(String, Vec<Doubt>)> {
        self.heard.lock().unwrap().iter().find(|heard| heard.id == id)?.found.clone()
    }

    fn drop(&self, id: i32) {
        self.heard.lock().unwrap().retain(|heard| heard.id != id);
    }
}

impl Controller {
    /// 구간 `id`를 확정했다. 언어 모델로 저절로 다듬으면 헷갈린 낱말을 찾게 한다. 확정한 글을 알리기 전에 부른다.
    pub(super) fn expect_doubts(&self, id: i32, record: u64, source: Source) {
        let fits = || match source {
            Source::Keyboard => !self.field.lock().unwrap().phrase,
            Source::App => self.view.settings().clean,
        };
        if PICKS && self.view.read(State::tidies) && fits() {
            self.writer.doubted.expect(id, record, source);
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
        self.mend_later();
    }

    /// 앱에서 받아쓴 기록에 고를 낱말이 있으면 언어 모델의 스레드에 맡긴다.
    pub(super) fn mend_later(&self) {
        let doubted = &self.writer.doubted;
        if !doubted.is_empty(Source::App) && !doubted.queued.swap(true, Ordering::Relaxed) {
            self.writer.send(Job::Mend);
        }
    }

    /// 다 받아쓴 기록에서 헷갈린 낱말을 고른다. 듣거나 전사하거나 다른 물음이 있으면 그만두고, 받아쓰기가 끝나면 이어서 한다.
    pub(super) fn mend_records(&'static self, open: &mut Option<Open>) {
        let doubted = &self.writer.doubted;
        doubted.queued.store(false, Ordering::Relaxed);
        let must_stop = || self.busy() || self.is_comparing() || self.writer.is_waited();
        let started = Instant::now();
        let (mut looked, mut changed) = (0, 0);
        for (id, record) in doubted.ready() {
            if must_stop() || !self.view.read(State::tidies) {
                break;
            }
            let said = match self.finished_text(record, id) {
                Ok(Some(said)) => said,
                Ok(None) => {
                    doubted.drop(id);
                    continue;
                }
                Err(Unfinished) => continue,
            };
            let Some(heard) = doubted.found(id) else { continue };
            let tries = self.tries(&[heard], &said);
            if tries.is_empty() {
                doubted.drop(id);
                continue;
            }
            // 고를 것이 있을 때만 연다.
            let Ok(open) = self.open_writer(open) else { break };
            let Some(weights) = open.weigh(&choose::texts(&said, &tries), &must_stop) else { break };
            doubted.drop(id);
            looked += 1;
            if let Some(picked) = choose::pick(&said, &tries, &weights) {
                changed += 1;
                self.mend_words(record, id, &said, &picked);
            }
        }
        if looked > 0 {
            let ms = started.elapsed().as_millis();
            info!("Verbatim", "records mended: segments={looked} changed={changed} in {ms}ms");
        }
    }

    pub(super) fn tries(&self, heard: &[(String, Vec<Doubt>)], said: &str) -> Vec<Try> {
        let dictionary: Vec<String> =
            self.records.lock().unwrap().dictionary.iter().map(|entry| entry.word.clone()).collect();
        let mut tries = choose::tries(said, &choose::carry(heard, said), &dictionary);
        self.learned.lessons(|lessons| {
            tries.retain(|tried| {
                let (wrong, right) = tried.pair(said);
                !lessons.is_rejected(wrong, right, &self.learned.key)
            });
        });
        tries
    }

    /// 앱이 바꾼 말을 사용자가 되돌렸다. 바꾸기 전의 말과 바꾼 말의 짝을 적어 두고 다시 바꾸지 않는다. 배우지 않는 설정이면 적지 않는다.
    pub(super) fn reject_words(&self, pairs: &[(String, String)]) {
        if pairs.is_empty() || !self.remembers() {
            return;
        }
        self.change_lessons(|lessons| {
            let mut noted = false;
            for (wrong, right) in pairs {
                noted |= lessons.reject(wrong, right, &self.learned.key);
            }
            noted
        });
    }

    fn remembers(&self) -> bool {
        let settings = self.view.settings();
        settings.lessons && settings.keep != Keep::Never
    }

    /// 음성 키보드에서 글을 말한 그대로 되돌렸다. 그 글에서 바꾼 낱말이 또 되돌려지면 다시 바꾸지 않는다. `swaps`는 받아쓸 때 바꾼 낱말의, 들은 말과 바꾼
    /// 말이다.
    #[allow(dead_code, reason = "Android의 음성 키보드만 부른다")]
    pub fn undo_chosen(&self, swaps: impl IntoIterator<Item = (String, String)>) {
        let mut chosen = std::mem::take(&mut *self.writer.doubted.chosen.lock().unwrap());
        chosen.extend(swaps);
        if !chosen.is_empty() && self.remembers() {
            self.change_lessons(|lessons| lessons.undo(&chosen, &self.learned.key));
        }
    }

    /// 음성 키보드로 방금 말한 글에 고를 낱말이 있거나, 있는지 찾고 있는지 여부.
    pub fn has_doubts(&self) -> bool {
        self.view.read(State::tidies) && !self.writer.doubted.is_empty(Source::Keyboard)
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
        let heard = self.writer.doubted.take(&|| stopped() || since.elapsed() >= FINDING);
        let found_ms = since.elapsed().as_millis();
        let start = choose::tail(said);
        let (front, said) = said.split_at(start);
        let tries = self.tries(&heard, said);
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
        let picked = picked?;
        let pair = |(range, right): (Range<usize>, String)| (said[range].to_owned(), right);
        *self.writer.doubted.chosen.lock().unwrap() = choose::changes(said, &picked).into_iter().map(pair).collect();
        Some([front, &picked].concat())
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, thread};

    use super::*;

    fn doubts(range: Range<usize>) -> Vec<Doubt> {
        vec![Doubt { range, others: vec![("소띠".to_owned(), 1.0)] }]
    }

    #[test]
    fn doubts_are_kept_until_they_are_taken_once() {
        let doubted = Doubted::default();
        assert!(doubted.is_empty(Source::Keyboard) && !doubted.expects(1));
        // 부르지 않은 구간의 것은 받지 않는다.
        doubted.tell(1, "소티", doubts(0..6));
        assert!(doubted.is_empty(Source::Keyboard));
        doubted.expect(1, 10, Source::Keyboard);
        assert!(!doubted.is_empty(Source::Keyboard) && doubted.expects(1));
        doubted.tell(1, "소티", doubts(0..6));
        doubted.expect(2, 10, Source::Keyboard);
        doubted.tell(2, "네", Vec::new());
        assert_eq!(doubted.take(&|| false), [("소티".to_owned(), doubts(0..6)), ("네".to_owned(), Vec::new())]);
        assert!(doubted.is_empty(Source::Keyboard));
        // 찾은 것이 없으면 고를 것도 없다.
        doubted.expect(3, 10, Source::Keyboard);
        doubted.tell(3, "네", Vec::new());
        assert!(doubted.is_empty(Source::Keyboard));
        // 새로 받아쓰면 앞의 것을 버린다.
        doubted.expect(4, 10, Source::Keyboard);
        doubted.tell(4, "소티", doubts(0..6));
        doubted.expect(5, 11, Source::Keyboard);
        assert!(!doubted.expects(4));
    }

    #[test]
    fn taking_waits_until_all_is_found_or_it_is_stopped() {
        let doubted = Arc::new(Doubted::default());
        doubted.expect(1, 10, Source::Keyboard);
        let teller = doubted.clone();
        let telling = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            teller.tell(1, "소티", doubts(0..6));
        });
        assert_eq!(doubted.take(&|| false).len(), 1);
        telling.join().unwrap();
        doubted.expect(2, 10, Source::Keyboard);
        assert_eq!(doubted.take(&|| true), []);
        assert!(doubted.is_empty(Source::Keyboard));
    }

    #[test]
    fn records_keep_only_the_segments_with_doubts() {
        let doubted = Doubted::default();
        for (id, record) in [(1, 10), (2, 10), (3, 11)] {
            doubted.expect(id, record, Source::App);
        }
        doubted.expect(4, 12, Source::Keyboard);
        doubted.tell(1, "네", Vec::new());
        doubted.tell(2, "소티", doubts(0..6));
        doubted.tell(4, "소티", doubts(0..6));
        assert_eq!(doubted.ready(), [(2, 10)]);
        // 음성 키보드의 것만 꺼낸다.
        assert_eq!(doubted.take(&|| false).len(), 1);
        doubted.tell(3, "소티", doubts(0..6));
        assert_eq!(doubted.ready(), [(2, 10), (3, 11)]);
        assert_eq!(doubted.found(2), Some(("소티".to_owned(), doubts(0..6))));
        doubted.drop(2);
        assert_eq!(doubted.ready(), [(3, 11)]);
    }
}
