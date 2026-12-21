//! 배터리 전류와 전압을 일정한 간격으로 읽는다. 성능 측정에서 전사에 든 전력을 잴 때 쓴다.
//!
//! 기기 전체가 배터리에서 꺼내 쓰는 전력이므로 화면과 통신이 쓰는 몫도 들어 있다.
//! 충전 중에는 충전 전류가 섞이므로 값을 쓸 수 없다.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use verbatim_core::power::PowerSample;

use crate::platform;

const INTERVAL: Duration = Duration::from_millis(100);

/// 전류를 이 횟수만큼 읽을 때마다 전압을 한 번 읽는다. 전압은 전류보다 드물게 바뀐다.
const VOLTAGE_EVERY: usize = 10;

pub struct PowerSampler {
    running: Arc<AtomicBool>,
    thread: JoinHandle<Vec<PowerSample>>,
}

impl PowerSampler {
    pub fn start() -> Self {
        let running = Arc::new(AtomicBool::new(true));
        let keep_going = running.clone();
        let thread = thread::spawn(move || {
            let mut samples = Vec::new();
            let mut milli_volts = 0;
            while keep_going.load(Ordering::Relaxed) {
                if samples.len() % VOLTAGE_EVERY == 0 {
                    milli_volts = platform::battery_status().milli_volts;
                }
                let battery = platform::battery();
                samples.push(PowerSample {
                    time_ms: platform::uptime_ms(),
                    micro_amps: battery.micro_amps,
                    milli_volts,
                    micro_amp_hours: battery.micro_amp_hours,
                });
                thread::sleep(INTERVAL);
            }
            samples
        });
        Self { running, thread }
    }

    /// 읽기를 멈추고 지금까지 읽은 값을 돌려준다.
    pub fn stop(self) -> Vec<PowerSample> {
        self.running.store(false, Ordering::Relaxed);
        self.thread.join().unwrap_or_default()
    }
}
