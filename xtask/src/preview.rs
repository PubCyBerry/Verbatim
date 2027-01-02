//! 앱의 화면(`screen`)을 PC의 Chrome에서 여는 HTML 파일을 만든다.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use verbatim_core::font::{FAMILY, FILE};
use wasm_bindgen_cli_support::Bindgen;

use crate::tool::{output, root, run};

/// WASM과 JavaScript까지 담은 파일 하나를 만들고 그 경로를 돌려준다. 서버 없이 파일을 바로 열 수 있다.
pub fn build() -> Result<PathBuf> {
    let target = "wasm32-unknown-unknown";
    run(Command::new(env!("CARGO"))
        .args(["build", "--package", "verbatim-preview", "--profile", "wasm", "--target", target])
        .current_dir(root()))?;

    let made = root().join("target/preview");
    let _ = fs::remove_dir_all(&made);
    fs::create_dir_all(&made)?;
    Bindgen::new()
        .input_path(root().join("target").join(target).join("wasm/verbatim_preview.wasm"))
        .no_modules(true)?
        .typescript(false)
        .generate(&made)
        .context("wasm-bindgen")?;
    let script = fs::read_to_string(made.join("verbatim_preview.js"))?;
    ensure!(!script.contains("</script"), "the generated JavaScript would end its own element");
    let wasm = base64(&fs::read(made.join("verbatim_preview_bg.wasm"))?);
    // 페이지를 다 읽기 전에 실행을 마친다. Chrome은 페이지를 다 읽은 때의 내용을 돌려준다(`shots`).
    // 글꼴도 같은 까닭으로 바이트에서 바로 연다. 주소로 적으면 첫 그림을 그릴 때까지 읽지 못한다.
    let font = base64(FILE);
    let start = format!(
        "const bytes = text => Uint8Array.from(atob(text), c => c.charCodeAt(0));\n\
         document.fonts.add(new FontFace('{FAMILY}', bytes('{font}'), {{ weight: '45 930' }}));\n\
         wasm_bindgen.initSync({{ module: bytes('{wasm}') }});"
    );

    let page = fs::read_to_string(root().join("tools/preview/index.html"))?;
    let mark = "<!-- code -->";
    ensure!(page.contains(mark), "tools/preview/index.html has no {mark}");
    let path = root().join("target/preview.html");
    fs::write(&path, page.replace(mark, &format!("<script>{script}\n{start}</script>")))?;
    println!("{}", path.display());
    Ok(path)
}

/// 만든 파일을 기본 브라우저로 연다.
pub fn open() -> Result<()> {
    let path = build()?;
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/c", "start", ""]);
        command
    } else {
        Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
    };
    run(command.arg(path))
}

/// 모든 페이지와 창을 색, 글자 크기, 방향마다 PNG로 `dir`에 저장한다.
pub fn shots(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    draw("", |name| dir.join(format!("{name}.png")))
}

/// 안내 문서의 그림을 지금의 화면으로 바꾼다. 움직이는 그림은 바꾸지 않는다.
pub fn docs() -> Result<()> {
    const PAGES: [(&str, &str); 5] = [
        ("home", "home"),
        ("dictionary", "dictionary"),
        ("models", "models"),
        ("settings", "settings"),
        ("record", "speakers"),
    ];
    const KEYBOARD: [(&str, &str); 2] = [("듣는 중 5000 ms", "voice"), ("한글 9000 ms", "typing")];
    let docs = root().join("docs");
    let drawn = |page: &str| format!("{page}-light-1.0-tall");
    draw(&PAGES.map(|(page, _)| drawn(page)).join(","), |name| {
        let (_, picture) = PAGES.iter().find(|(page, _)| drawn(page) == name).expect("only these were asked for");
        docs.join(format!("screen-{picture}.png"))
    })?;
    let path = root().join("target/preview/keyboard.html");
    run(Command::new(env!("CARGO"))
        .args(["run", "--package", "verbatim-core", "--example", "keyboard", "--"])
        .arg(&path)
        .current_dir(root()))?;
    let sheet = fs::read_to_string(&path)?;
    for (caption, picture) in KEYBOARD {
        let (_, rest) = sheet.split_once(&format!("<figcaption>{caption}</figcaption>")).context(caption)?;
        let (svg, _) = rest.split_once("</figure>").context(caption)?;
        let style = format!("margin:0;font-family:'{FAMILY}',sans-serif");
        // 글꼴은 도구가 만든 파일의 첫 `<style>`이 읽는다.
        let (head, _) = sheet.split_once("body{").context("the sheet has no font")?;
        fs::write(&path, format!("{head}</style><body style=\"{style}\">{svg}"))?;
        let image = docs.join(format!("keyboard-{picture}.png"));
        output(
            chrome()?
                .args(["--window-size=360,750", "--force-device-scale-factor=1.5", "--hide-scrollbars"])
                .arg(format!("--screenshot={}", image.display()))
                .arg(address(&path)),
        )?;
    }
    Ok(())
}

/// `only`에 쉼표로 나눠 적은 그림을 `place`가 정한 파일로 저장한다. 비어 있으면 모두 그린다.
fn draw(only: &str, place: impl Fn(&str) -> PathBuf) -> Result<()> {
    let page = build()?;
    let content = output(chrome()?.arg("--dump-dom").arg(format!("{}#shots={only}", address(&page))))?;
    let (images, faults) = read(&content);
    ensure!(!images.is_empty(), "Chrome drew nothing");
    // 페이지의 이름이 바뀌었으면 그 그림만 옛것으로 남는다.
    let asked = only.split(',').filter(|name| !name.is_empty()).count();
    ensure!(asked == 0 || images.len() == asked, "only {} of {asked} pictures were drawn: {only}", images.len());
    for (name, png) in &images {
        fs::write(place(name), unbase64(png).with_context(|| format!("{name} is broken"))?)?;
    }
    println!("{} images", images.len());
    ensure!(faults.is_empty(), "the screen broke the rules of Stage:\n{}", faults.join("\n"));
    Ok(())
}

/// 브라우저에서 `path`를 여는 주소.
fn address(path: &Path) -> String {
    format!("file:///{}", path.display().to_string().replace('\\', "/").trim_start_matches('/'))
}

/// 창을 띄우지 않는 Chrome. GPU로 그리면 같은 글자도 실행할 때마다 색이 조금씩 다르다.
fn chrome() -> Result<Command> {
    let mut command = Command::new(installed()?);
    command.args(["--headless=new", "--disable-gpu", "--no-first-run"]);
    command.arg(format!("--user-data-dir={}", root().join("target/preview/chrome").display()));
    Ok(command)
}

/// 설치된 Chrome. `CHROME`에 적은 경로가 먼저다.
fn installed() -> Result<PathBuf> {
    if let Some(path) = env::var_os("CHROME") {
        return Ok(path.into());
    }
    let known = [
        "C:/Program Files/Google/Chrome/Application/chrome.exe",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
    ];
    match known.iter().map(PathBuf::from).find(|path| path.exists()) {
        Some(path) => Ok(path),
        None => bail!("Chrome is not installed. Set CHROME to its path"),
    }
}

/// 페이지에 늘어놓은 그림의 이름과 내용, 화면이 어긴 약속.
fn read(content: &str) -> (Vec<(&str, &str)>, Vec<&str>) {
    let between = |text: &'static str, end: &'static str| {
        content.split(text).skip(1).filter_map(move |rest| rest.split_once(end)).map(|(found, _)| found)
    };
    let images = between("<img alt=\"", "\">").filter_map(|image| image.split_once("\" src=\"data:image/png;base64,"));
    (images.collect(), between("<p class=\"fault\">", "</p>").collect())
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for group in text.trim_end_matches('=').as_bytes().chunks(4) {
        let digit = |byte: &u8| DIGITS.iter().position(|digit| digit == byte);
        let bits = group.iter().try_fold(0, |bits, byte| Some(bits << 6 | digit(byte)? as u32))?;
        let bits = bits << (6 * (4 - group.len()));
        out.extend(&bits.to_be_bytes()[1..group.len()]);
    }
    Some(out)
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let bits = group.iter().fold(0, |bits, byte| bits << 8 | u32::from(*byte)) << (8 * (3 - group.len()));
        for i in 0..4 {
            let digit = DIGITS[(bits >> (18 - 6 * i) & 63) as usize];
            out.push(if i <= group.len() { digit.into() } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{base64, read, unbase64};

    #[test]
    fn bytes_are_written_as_base64() {
        for (bytes, expected) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(bytes.as_bytes()), expected);
            assert_eq!(unbase64(expected).as_deref(), Some(bytes.as_bytes()));
        }
        assert_eq!(unbase64("Zm9v!"), None);
    }

    #[test]
    fn images_and_faults_are_read_from_the_page() {
        let page = r#"<figure><img alt="home" src="data:image/png;base64,Zm8="></figure><p class="fault">a</p>"#;
        assert_eq!(read(page), (vec![("home", "Zm8=")], vec!["a"]));
    }
}
