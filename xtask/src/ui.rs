//! 화면(`ui`)을 WebView가 읽는 파일로 빌드한다.

use std::{fs, process::Command};

use anyhow::{Context, Result};
use wasm_bindgen_cli_support::Bindgen;

use crate::tool::{root, run};

/// WASM을 시작하는 JavaScript. 나머지 JavaScript는 wasm-bindgen이 만든다.
const BOOT: &str = r#"import init from "./verbatim_ui.js";
init({ module_or_path: "verbatim_ui_bg.wasm" });
"#;

/// 화면을 빌드해 `ui/dist`에 둔다. Tauri가 이 폴더를 앱에 넣는다.
pub fn build() -> Result<()> {
    let target = "wasm32-unknown-unknown";
    run(Command::new(env!("CARGO"))
        .args(["build", "--package", "verbatim-ui", "--profile", "wasm", "--target", target])
        .current_dir(root()))?;

    let dist = root().join("ui/dist");
    let _ = fs::remove_dir_all(&dist);
    fs::create_dir_all(&dist)?;
    Bindgen::new()
        .input_path(root().join("target").join(target).join("wasm/verbatim_ui.wasm"))
        .web(true)?
        .typescript(false)
        .remove_name_section(true)
        .remove_producers_section(true)
        .generate(&dist)
        .context("wasm-bindgen")?;
    fs::write(dist.join("boot.js"), BOOT)?;
    for file in ["index.html", "style.css"] {
        fs::copy(root().join("ui").join(file), dist.join(file))?;
    }
    Ok(())
}
