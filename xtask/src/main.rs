//! 개발용 명령. `cargo xtask <명령>`으로 실행한다.

mod android;
mod class;
mod dex;
mod net;
mod qairt;
mod setup;
mod tool;
mod ui;

use std::env;

use anyhow::{Result, bail};

const USAGE: &str = "\
Usage: cargo xtask <command>

  setup [--sdk]    Download the sources and tools needed to build, and build the UI.
                   --sdk also installs the Android SDK in .toolchain
  model <id>...    Download models to models/, for tests on the PC or for copying to a device
  qairt            Download the QAIRT SDK, which converts encoders for the NPU (about 3.1 GB)
  ui               Build the UI as WASM in ui/dist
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
        ["ui"] => ui::build(),
        ["apk", ref abis @ ..] => android::apk(abis),
        [] | ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            Ok(())
        }
        _ => bail!("unknown command: {}\n\n{USAGE}", arguments.join(" ")),
    }
}
