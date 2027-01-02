//! 켜져 있는 에뮬레이터에 x86_64 APK를 설치하고, 시스템과 만나는 곳을 숫자로 확인한다.
//!
//! 화면의 그림이 아니라 시스템이 아는 창의 자리, 키보드가 가린 높이, 입력란의 자리를 읽는다. 기기의 상태를 바꾸므로 시험용 에뮬레이터에서만 쓴다.
//!
//! `cargo run -p verbatim-device -- <일련번호> <APK> [크기의 이름]`
//!
//! 실제 기기에서는 `--read <일련번호>`로 지금 열려 있는 키보드를 재기만 한다. 설치하거나 누르거나 설정을 바꾸지 않고, 화면의 글은 읽지 않는다.

mod adb;
mod checks;

use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};

use adb::{Bars, Device, Reader};
use checks::Screen;

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (serial, apk, only) = match &arguments[..] {
        [option, serial] if option == "--read" => return read(serial),
        [serial, apk] => (serial, apk, None),
        [serial, apk, only] => (serial, apk, Some(only)),
        _ => bail!("usage: verbatim-device <serial> <apk> [name of a screen], or verbatim-device --read <serial>"),
    };
    let screens: Vec<Screen> =
        checks::SCREENS.into_iter().filter(|screen| only.is_none_or(|only| screen.name == only)).collect();
    ensure!(
        !screens.is_empty(),
        "no screen has that name. The names are {:?}",
        checks::SCREENS.map(|screen| screen.name)
    );
    let device = Device::new(serial)?;
    device.install(Path::new(apk))?;
    let version: u32 = device.shell("getprop ro.build.version.sdk")?.trim().parse().context("the SDK version")?;
    let mut failures = 0;
    let mut note = |case: String, found: Result<Vec<String>>| {
        for wrong in found.unwrap_or_else(|e| vec![format!("{e:#}")]) {
            failures += 1;
            println!("FAILED {failures}. Android API {version}, {case}: {wrong}");
            if let Err(e) = device.picture(&format!("failed-{failures}.png")) {
                println!("no picture: {e:#}");
            }
        }
    };
    // 뒤로 가기를 앱에 알리는 방식이 둘인 것은 Android 13뿐이다. 기기를 만든 회사에 따라 다르다.
    for new in if version == 33 { &[false, true][..] } else { &[true] } {
        let ready = if version == 33 { device.use_new_back(*new) } else { Ok(()) };
        let found = ready.and_then(|()| checks::leaving(&device));
        println!(
            "API {version} new back {new}: {}",
            if matches!(&found, Ok(wrong) if wrong.is_empty()) { "every page came back" } else { "wrong" }
        );
        note(format!("new back {new}, leaving the app"), found);
        note(format!("new back {new}, switching keyboards"), checks::switching(&device));
    }
    for bars in [Bars::Gestures, Bars::Buttons] {
        note(format!("{bars:?}, the last row"), checks::last_row(&device, bars));
    }
    device.restore_bars()?;
    for screen in screens {
        device.resize(screen)?;
        for (what, check) in checks::ALL {
            let found = device.turn(screen, 0).and_then(|()| check(&device, version, screen));
            note(format!("{}, {what}", screen.name), found);
        }
    }
    if failures > 0 {
        bail!("{failures} checks failed");
    }
    println!("all checks passed");
    Ok(())
}

/// 기기의 지금 상태에서 키보드와 입력란의 자리를 재고 맞는지 본다. 사람이 입력란을 열어 둔 뒤에 부른다.
fn read(serial: &str) -> Result<()> {
    let device = Reader::new(serial);
    let [width, height, density] = device.screen()?;
    let seen = device.measure()?;
    println!("screen={width}x{height} density={density} {seen:?}");
    let wrong = seen.wrong(Screen { name: "as it is", width, height, density }, height);
    wrong.iter().for_each(|one| println!("FAILED {one}"));
    if !wrong.is_empty() {
        bail!("{} checks failed", wrong.len());
    }
    println!("all checks passed");
    Ok(())
}
