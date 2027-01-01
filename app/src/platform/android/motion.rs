//! 휴대폰의 움직임을 재는 센서를 읽고, 흔들리는 크기를 잰다. 가속도계와 자이로는 권한 없이 읽을 수 있다.
//!
//! 앱이 가려지면 시스템이 센서의 값을 주지 않지만 foreground service가 있는 동안에는 준다. 화면이 꺼져도 서비스가 CPU를 깨워 두므로 이어서
//! 받는다. 값은 센서에 모아 두었다가 한꺼번에 받아 CPU를 덜 깨운다.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use verbatim_core::ending::Shakes;
use verbatim_engine::{error, info};

use super::with_env;

/// `ASENSOR_TYPE_ACCELEROMETER`
pub const ACCELEROMETER: c_int = 1;
/// `ASENSOR_TYPE_GYROSCOPE`
pub const GYROSCOPE: c_int = 4;

/// 값을 받는 간격과, 모아 두었다가 주는 가장 긴 시간(µs). 5 ms보다 자주 받으려면 권한이 필요하다.
#[derive(Clone, Copy)]
pub struct Rate {
    pub period: i32,
    pub batch: i64,
}

/// 흔들리는 크기를 잴 때. 받아쓰는 내내 재므로 CPU를 덜 깨운다.
const SHAKES: Rate = Rate { period: 50_000, batch: 5_000_000 };

/// 값을 기다리는 가장 긴 시간(ms). 그만 재라고 하면 바로 깨운다.
const GLANCE: c_int = 10_000;

/// `ALOOPER_PREPARE_ALLOW_NON_CALLBACKS`
const NON_CALLBACKS: c_int = 1;

/// NDK의 `ASensorEvent`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Sample {
    version: i32,
    sensor: i32,
    kind: i32,
    reserved: i32,
    /// 켠 뒤 흐른 시간(ns). 잠든 시간도 센다.
    timestamp: i64,
    data: [f32; 16],
    flags: u32,
    more: [i32; 3],
}

#[link(name = "android")]
unsafe extern "C" {
    fn ALooper_prepare(options: c_int) -> *mut c_void;
    fn ALooper_acquire(looper: *mut c_void);
    fn ALooper_release(looper: *mut c_void);
    fn ALooper_wake(looper: *mut c_void);
    fn ALooper_pollOnce(timeout: c_int, fd: *mut c_int, events: *mut c_int, data: *mut *mut c_void) -> c_int;
    fn ASensorManager_getInstanceForPackage(package: *const c_char) -> *mut c_void;
    fn ASensorManager_getDefaultSensor(manager: *mut c_void, kind: c_int) -> *const c_void;
    fn ASensorManager_createEventQueue(
        manager: *mut c_void,
        looper: *mut c_void,
        ident: c_int,
        callback: *const c_void,
        data: *mut c_void,
    ) -> *mut c_void;
    fn ASensorManager_destroyEventQueue(manager: *mut c_void, queue: *mut c_void) -> c_int;
    fn ASensorEventQueue_registerSensor(queue: *mut c_void, sensor: *const c_void, period: i32, batch: i64) -> c_int;
    fn ASensorEventQueue_disableSensor(queue: *mut c_void, sensor: *const c_void) -> c_int;
    fn ASensorEventQueue_getEvents(queue: *mut c_void, events: *mut Sample, count: usize) -> isize;
    fn ASensor_getName(sensor: *const c_void) -> *const c_char;
    fn ASensor_getFifoMaxEventCount(sensor: *const c_void) -> c_int;
}

/// 버리면 그만 잰다.
pub struct Motion {
    signal: Arc<Signal>,
    thread: Option<JoinHandle<()>>,
}

/// 재는 스레드에 그만 재라고 알리는 길.
#[derive(Default)]
struct Signal {
    stop: AtomicBool,
    /// 재는 스레드의 looper. 아직 만들지 않았으면 null이다. 스레드가 끝나도 쓸 수 있게 잡아 둔다.
    looper: AtomicPtr<c_void>,
}

impl Signal {
    fn stop(&self) {
        // 재는 스레드는 looper를 적은 뒤에 stop을 본다. 차례가 반대이므로 적어도 한쪽은 상대가 적은 것을 본다.
        self.stop.store(true, Ordering::SeqCst);
        let looper = self.looper.load(Ordering::SeqCst);
        if !looper.is_null() {
            // SAFETY: looper는 이 값이 사라질 때까지 잡아 둔다. wake는 어느 스레드에서나 부를 수 있다.
            unsafe { ALooper_wake(looper) };
        }
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        let looper = *self.looper.get_mut();
        if !looper.is_null() {
            // SAFETY: 재는 스레드가 적기 전에 잡은 것을 한 번 놓는다.
            unsafe { ALooper_release(looper) };
        }
    }
}

impl Drop for Motion {
    fn drop(&mut self) {
        self.signal.stop();
        // 재는 스레드가 스스로 버릴 때는 기다리지 않는다.
        if let Some(thread) = self.thread.take().filter(|thread| thread.thread().id() != thread::current().id()) {
            let _ = thread.join();
        }
    }
}

/// 1초마다 흔들림을 `tell`에 준다. 가속도계가 없으면 `None`.
pub fn watch_motion(tell: impl Fn(Instant, f32) + Send + 'static) -> Option<Motion> {
    let mut shakes = Shakes::default();
    watch_sensors(&[ACCELEROMETER], SHAKES, move |_, at, values| {
        if let Some((at, shake)) = shakes.feed(at / 1_000_000, values) {
            // 모아 두었다가 받으므로 잰 때는 받은 때보다 앞이다.
            let (now, past) = (Instant::now(), Duration::from_millis(since_boot().saturating_sub(at)));
            tell(now.checked_sub(past).unwrap_or(now), shake);
        }
    })
}

/// `kinds`의 센서를 읽어 종류, 켠 뒤 흐른 시간(ns), 값을 `tell`에 준다. 하나라도 없으면 `None`.
pub fn watch_sensors(
    kinds: &'static [c_int],
    rate: Rate,
    tell: impl FnMut(c_int, u64, [f32; 3]) + Send + 'static,
) -> Option<Motion> {
    let package = with_env(|env, context| {
        let name = env.call_method(context, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
        super::to_text(env, &name)
    });
    let package = CString::new(package.ok()?).ok()?;
    // SAFETY: package는 0으로 끝나는 문자열이다. 시스템은 프로세스가 끝날 때까지 같은 manager와 sensor를 준다.
    let missing = unsafe {
        let manager = ASensorManager_getInstanceForPackage(package.as_ptr());
        kinds.iter().any(|&kind| ASensorManager_getDefaultSensor(manager, kind).is_null())
    };
    if missing {
        return None;
    }
    let signal = Arc::new(Signal::default());
    let told = signal.clone();
    let thread = thread::Builder::new().name("verbatim-motion".to_owned()).spawn(move || {
        measure(&package, &told, kinds, rate, tell);
    });
    Some(Motion { signal, thread: Some(thread.ok()?) })
}

fn measure(package: &CStr, signal: &Signal, kinds: &[c_int], rate: Rate, mut tell: impl FnMut(c_int, u64, [f32; 3])) {
    const EMPTY: Sample =
        Sample { version: 0, sensor: 0, kind: 0, reserved: 0, timestamp: 0, data: [0.0; 16], flags: 0, more: [0; 3] };
    // SAFETY: 이 스레드의 looper로 queue를 만들고 이 스레드에서만 쓴다. queue는 돌아가기 전에 없앤다. `Sample`의 모양은 NDK의
    // `ASensorEvent`와 같고, getEvents는 넘긴 수까지만 쓴다.
    unsafe {
        let manager = ASensorManager_getInstanceForPackage(package.as_ptr());
        let looper = ALooper_prepare(NON_CALLBACKS);
        ALooper_acquire(looper);
        signal.looper.store(looper, Ordering::SeqCst);
        let queue = ASensorManager_createEventQueue(manager, looper, 1, ptr::null(), ptr::null_mut());
        if queue.is_null() {
            return error!("Verbatim", "motion: no event queue");
        }
        let mut heard = Vec::new();
        for &kind in kinds {
            let sensor = ASensorManager_getDefaultSensor(manager, kind);
            let registered = ASensorEventQueue_registerSensor(queue, sensor, rate.period, rate.batch);
            if registered < 0 {
                error!("Verbatim", "motion: could not listen to the sensor: {registered}");
                continue;
            }
            heard.push(sensor);
            let name = CStr::from_ptr(ASensor_getName(sensor)).to_string_lossy();
            info!("Verbatim", "motion: {name}, fifo={}", ASensor_getFifoMaxEventCount(sensor));
        }
        if !heard.is_empty() {
            let mut samples = [EMPTY; 64];
            while !signal.stop.load(Ordering::SeqCst) {
                ALooper_pollOnce(GLANCE, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
                loop {
                    let count = ASensorEventQueue_getEvents(queue, samples.as_mut_ptr(), samples.len());
                    let Some(count) = usize::try_from(count).ok().filter(|&count| count > 0) else { break };
                    for Sample { kind, timestamp, data: [x, y, z, ..], .. } in &samples[..count] {
                        tell(*kind, *timestamp as u64, [*x, *y, *z]);
                    }
                }
            }
            for sensor in heard {
                ASensorEventQueue_disableSensor(queue, sensor);
            }
        }
        ASensorManager_destroyEventQueue(manager, queue);
    }
}

/// 켠 뒤 흐른 시간(ms). 센서의 시각과 같은 시계다.
fn since_boot() -> u64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: now는 쓸 수 있는 timespec이다. 이 시계는 언제나 있다.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) };
    now.tv_sec as u64 * 1_000 + now.tv_nsec as u64 / 1_000_000
}
