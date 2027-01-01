//! 개발용 명령. `cargo xtask <명령>`으로 실행한다.

mod android;
mod class;
mod dex;
mod net;
mod preview;
mod qairt;
mod setup;
mod tool;
mod windows;

use std::{env, path::Path};

use anyhow::{Result, bail};

const USAGE: &str = "\
Usage: cargo xtask <command>

  setup [--sdk]    Download the sources and tools needed to build.
                   --sdk also installs the Android SDK in .toolchain
  model <id>...    Download models to models/, for tests on the PC or for copying to a device
  qairt            Download the QAIRT SDK, which converts encoders for the NPU (about 3.1 GB)
  preview [--build | --shots <folder> | --docs]
                   Build the screen as one HTML file, target/preview.html, and open it in
                   the browser. --build only builds it. --shots saves every page
                   and window as PNG. --docs draws the pictures in docs/ again
  windows          Build Verbatim.exe for x64 and pack it in target/windows. Runs on Windows
  gpu-check        Build verbatim-gpu-check.exe in target/windows, which checks the GPUs of a PC
  apk [ABI...]     Build and sign the release APK in target/apk. ABI: arm64-v8a (default),
                   x86_64 (for the emulator)
";

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["setup"] => setup::setup(false),
        ["setup", "--sdk"] => setup::setup(true),
        ["model", ref ids @ ..] if !ids.is_empty() => ids.iter().try_for_each(|id| setup::model(id)),
        ["qairt"] => qairt::sdk(),
        ["windows"] => windows::archive(),
        ["gpu-check"] => windows::gpu_check(),
        ["preview"] => preview::open(),
        ["preview", "--build"] => preview::build().map(drop),
        ["preview", "--shots", dir] => preview::shots(Path::new(dir)),
        ["preview", "--docs"] => preview::docs(),
        ["apk", ref abis @ ..] => android::apk(abis),
        [] | ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            Ok(())
        }
        _ => bail!("unknown command: {}\n\n{USAGE}", arguments.join(" ")),
    }
}
