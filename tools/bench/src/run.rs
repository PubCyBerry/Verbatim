//! 기기에서 조합마다 앱의 성능 측정을 실행하고 결과 파일을 받아 온다.
//!
//! 앱은 쉬면서 전력을 재고, 내장 음성 두 개를 쉬지 않고 번갈아 전사한다. 조합 하나의 결과는 파일 세 개다.
//! `<조합>.txt`는 앱이 적은 측정 결과, `<조합>.pwr`은 여기서 읽은 배터리 전압, `<조합>.log`는 앱의 logcat이다.

use std::{
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{
    charging_allowed,
    condition::{self, Condition},
    setting,
};

const REPORT: &str = "/sdcard/Android/data/dev.verbatim.demo/files/bench/last.txt";

/// 측정이 끝났는지 확인하는 간격과 횟수.
const POLL: Duration = Duration::from_secs(3);
const POLLS: usize = 170;

/// 측정에 영향을 주는 설정을 모든 조합에서 같게 둔다.
const SETTINGS: &str = "--ez words false --ez diarize false --ez partials false --es language ko --ez clean true";

pub fn run(serial: &str, out: &Path, model: &str, backends: &[&str]) -> Result<()> {
    let device = Device::new(serial);
    fs::create_dir_all(out)?;
    let mut index = File::options().create(true).append(true).open(out.join("index.txt"))?;
    let mut note = |line: String| {
        println!("{line}");
        writeln!(index, "{line}")
    };
    for backend in backends {
        let tag = format!("{model}__{}", backend.replace(':', "-"));
        device.stop_app();
        let waited = device.prepare()?;
        note(format!("{tag} start waited={}s {}", waited.as_secs(), device.condition()?))?;
        let result = device.measure(&out.join(&tag), model, backend)?;
        let locked = device.locked();
        note(format!("{tag} end result={result} {} locked={}", device.condition()?, u8::from(locked)))?;
        device.stop_app();
        ensure!(!locked, "the device was locked during the benchmark");
    }
    Ok(())
}

/// adb로 연결한 기기.
struct Device {
    adb: PathBuf,
    serial: String,
}

impl Device {
    fn new(serial: &str) -> Self {
        let installed = concat!(env!("CARGO_MANIFEST_DIR"), "/../../.toolchain/android-sdk/platform-tools/adb");
        Self { adb: env::var_os("ADB").map_or(installed.into(), PathBuf::from), serial: serial.to_owned() }
    }

    /// 실행한 결과. 무선 연결은 잠깐 끊길 수 있으므로 실패하면 빈 글로 본다.
    fn adb(&self, arguments: &[&str]) -> String {
        let output = Command::new(&self.adb).args(["-s", &self.serial]).args(arguments).output();
        output.map(|o| String::from_utf8_lossy(&o.stdout).replace('\r', "")).unwrap_or_default()
    }

    fn shell(&self, command: &str) -> String {
        self.adb(&["shell", command])
    }

    fn stop_app(&self) {
        self.shell("am force-stop dev.verbatim.demo");
    }

    fn condition(&self) -> Result<Condition> {
        Condition::from_dumpsys(&self.shell(condition::COMMAND)).context("cannot reach the device")
    }

    /// 화면이 오래 꺼져 있으면 기기가 잠기므로 이따금 깨운다.
    fn wake(&self) {
        self.shell("cmd input keyevent 224");
    }

    fn locked(&self) -> bool {
        self.shell("dumpsys window | grep -m1 isKeyguardShowing").contains("isKeyguardShowing=true")
    }

    /// 전력을 잴 수 있는 상태인지 확인하고 기기가 식기를 기다린다. 기다린 시간을 돌려준다.
    fn prepare(&self) -> Result<Duration> {
        let before = self.condition()?;
        ensure!(before.level >= setting("MINLEVEL", 20), "the battery is at {}%", before.level);
        ensure!(!before.plugged || charging_allowed(), "the device is charging, so its power cannot be measured");

        let gate = setting("GATE", 36.5);
        let (least, most) = (setting("MINWAIT", 0), setting("MAXWAIT", 480));
        let started = Instant::now();
        loop {
            let cool = self.condition().is_ok_and(|now| now.skin.is_none_or(|skin| skin <= gate));
            let waited = started.elapsed().as_secs();
            if (cool && waited >= least) || waited >= most {
                break;
            }
            thread::sleep(Duration::from_secs(20));
            self.wake();
        }
        self.wake();
        // 잠금 화면 뒤에서는 앱이 제한된 상태로 실행된다.
        ensure!(!self.locked(), "the device is locked");
        Ok(started.elapsed())
    }

    /// 조합 하나를 재고 결과를 `<path>.txt`, `<path>.pwr`, `<path>.log`에 둔다. 성공하면 "ok"를 돌려준다.
    fn measure(&self, path: &Path, model: &str, backend: &str) -> Result<String> {
        let (min_sec, idle_sec) = (setting("MINSEC", 60), setting("IDLESEC", 15));
        let recheck = setting("RECHECK", 0) == 1 && backend != "cpu";
        let threads: u32 = setting("THREADS", 8);
        self.shell(&format!("rm -f {REPORT}; logcat -c"));
        self.shell(&format!(
            "am start -n dev.verbatim.demo/.MainActivity --ei bench {min_sec} --ei benchIdle {idle_sec} \
             --es model {model} --es device {backend} --ei threads {threads} --ez recheck {recheck} {SETTINGS}"
        ));

        // 앱이 받는 전압은 늦게 바뀌므로 여기서 함께 읽는다. 시각은 부팅 뒤 흐른 초다.
        let poll = format!(
            "cmd input keyevent 224; echo PWR $(cut -d' ' -f1 /proc/uptime) $(dumpsys battery | grep -m1 '^  voltage:' | tr -dc 0-9); \
             [ -f {REPORT} ] && echo DONE; \
             logcat -d -s Verbatim:E AndroidRuntime:E libc:F | grep -m1 -oE 'AUTOTEST_FAIL.*|FATAL EXCEPTION|Fatal signal'"
        );
        let mut power = File::create(path.with_added_extension("pwr"))?;
        let mut result = "timeout".to_owned();
        for _ in 0..POLLS {
            thread::sleep(POLL);
            let output = self.shell(&poll);
            let mut lines = output.lines();
            if let Some(line) = lines.next().filter(|line| line.starts_with("PWR")) {
                writeln!(power, "{line}")?;
            }
            match lines.next() {
                Some("DONE") => result = "ok".to_owned(),
                Some(failure) => result = format!("fail {failure}"),
                None => continue,
            }
            break;
        }
        fs::write(path.with_added_extension("txt"), self.shell(&format!("cat {REPORT}")))?;
        let tags = ["Verbatim", "verbatim-npu", "verbatim-native", "transcribe.cpp"].map(|tag| format!("{tag}:V"));
        let tags: Vec<&str> = tags.iter().map(String::as_str).chain(["AndroidRuntime:E", "libc:F"]).collect();
        let log = self.adb(&[&["logcat", "-d", "-s"], &tags[..]].concat());
        let log: Vec<&str> = log.lines().filter(|line| !line.contains("BENCH_SAMPLES")).collect();
        fs::write(path.with_added_extension("log"), log.join("\n"))?;
        Ok(result)
    }
}
