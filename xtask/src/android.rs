//! APK 빌드.
//!
//! Gradle을 쓰지 않고, cargo로 만든 라이브러리와 Android SDK의 aapt2가 만든 리소스, dex.rs가 만든 클래스를
//! 바로 묶는다.

use std::{
    env,
    fs::{self, File},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    thread,
};

use anyhow::{Context, Result, bail, ensure};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{
    class::{CLASSES, Class, TRIAL},
    dex, qairt,
    tool::{output, root, run, sha256},
};

/// 앱이 맞춰 동작하는 Android 버전과 설치할 수 있는 가장 낮은 버전. 가장 낮은 버전은 engine/build.rs에도 있다.
const SDK: &str = "36";
const MIN_SDK: &str = "33";
pub const BUILD_TOOLS: &str = "36.0.0";

/// 빌드할 수 있는 ABI와 Rust가 부르는 이름. 첫 번째만 배포하고, x86_64는 에뮬레이터 시험에 쓴다.
const ABIS: [(&str, &str); 2] = [("arm64-v8a", "aarch64"), ("x86_64", "x86_64")];

/// 시험판의 이름. 이 환경 변수가 있으면 시험판을 만든다. 공개하는 APK를 만들 때는 두지 않는다.
const LABEL: &str = "VERBATIM_LABEL";

/// 시험판의 manifest에만 넣는 것. adb로 기록을 꺼낸다. 받아쓴 글을 adb가 읽을 수 있는 곳에 복사하므로 `.Autotest`와 같은 권한을 요구한다.
const RECEIVER: &str = r#"<receiver
            android:name=".Export"
            android:exported="true"
            android:permission="android.permission.DUMP" />
    "#;

/// 앱에 넣은 것의 출처와 라이선스의 전문. Apache License 2.0은 전문을, 공공누리 제1유형은 출처를 함께 주라고 한다. 화면에서는 보여 주지 않으므로
/// 빼면 안 된다.
pub const LICENSES: [(&str, &str); 3] = [
    ("Apache-2.0.txt", "core/src/keys/lexicon/LICENSE-APACHE"),
    ("Pretendard-OFL-1.1.txt", "core/assets/pretendard/LICENSE"),
    ("NOTICE.txt", "xtask/src/notice.txt"),
];

/// release APK를 빌드하고 서명해 `target/apk`에 둔다. `abis`가 비어 있으면 배포하는 ABI를 넣는다.
pub fn apk(abis: &[&str]) -> Result<()> {
    if let Some(unknown) = abis.iter().find(|abi| !ABIS.iter().any(|(known, _)| known == *abi)) {
        bail!("unsupported ABI: {unknown}");
    }
    let wanted = if abis.is_empty() { &[ABIS[0].0] } else { abis };

    let version = fs::read_to_string(root().join("version.txt"))?.trim().to_owned();
    let trial = is_trial(env::var(LABEL).ok().as_deref());
    let mut parts = vec![("classes.dex".to_owned(), Source::Bytes(dex::write(&classes(trial))))];
    for (name, path) in LICENSES {
        parts.push((format!("assets/licenses/{name}"), Source::File(root().join(path))));
    }
    for (abi, arch) in ABIS.iter().filter(|(abi, _)| wanted.contains(abi)) {
        parts.push((format!("lib/{abi}/libverbatim.so"), Source::File(library(arch)?)));
        if *abi == qairt::RUNTIME_ABI {
            for path in qairt::runtime()? {
                let name = path.file_name().context("no file name")?.to_string_lossy().into_owned();
                parts.push((format!("lib/{abi}/{name}"), Source::File(path)));
            }
        }
    }
    let resources = resources(&version, trial)?;
    let unsigned = root().join("target/android/unsigned.apk");
    pack(&resources, parts, &unsigned)?;

    let out = root().join("target/apk");
    fs::create_dir_all(&out)?;
    let suffix = if abis.is_empty() { String::new() } else { format!("-{}", abis.join("-")) };
    let apk = out.join(format!("verbatim-{version}-release{suffix}.apk"));
    sign(&unsigned, &apk)?;
    println!("{}\nSHA-256 {}", apk.display(), sha256(&apk)?);
    if trial {
        println!("trial build: records can be taken out with adb. Do not publish it");
    }
    Ok(())
}

fn is_trial(label: Option<&str>) -> bool {
    label.is_some_and(|label| !label.trim().is_empty())
}

fn classes(trial: bool) -> Vec<Class> {
    CLASSES.into_iter().chain(TRIAL.into_iter().filter(|_| trial)).collect()
}

/// `source`는 `app/android`의 manifest다.
fn manifest(source: &str, trial: bool) -> Result<String> {
    const END: &str = "</application>";
    ensure!(source.matches(END).count() == 1, "AndroidManifest.xml has no single {END}");
    Ok(if trial { source.replace(END, &format!("    {RECEIVER}{END}")) } else { source.to_owned() })
}

/// 버전의 각 자리를 두 자리씩 이어 붙인 수. Android는 이 값이 커져야 앱을 덮어 설치한다.
fn version_code(version: &str) -> Result<u32> {
    let numbers = version.split('-').next().unwrap_or_default();
    let parts: Vec<u32> = numbers.split('.').map(str::parse).collect::<Result<_, _>>().context("version.txt")?;
    let [major, minor, patch] = parts[..] else { bail!("version.txt is not major.minor.patch: {version}") };
    Ok(major * 10_000 + minor * 100 + patch)
}

/// 앱을 `arch`용 라이브러리로 빌드한다.
fn library(arch: &str) -> Result<PathBuf> {
    let target = format!("{arch}-linux-android");
    let host = if cfg!(windows) { "windows-x86_64" } else { "linux-x86_64" };
    let bin = variable("NDK_HOME")?.join("toolchains/llvm/prebuilt").join(host).join("bin");
    let (script, program) = if cfg!(windows) { (".cmd", ".exe") } else { ("", "") };
    let compiler = bin.join(format!("{target}{MIN_SDK}-clang{script}"));
    ensure!(compiler.exists(), "not found: {}", compiler.display());
    let name = target.replace('-', "_");
    // panic 메시지에 들어가는 소스의 경로에서 빌드한 PC의 폴더를 지운다.
    let hidden = [(cargo_home()?, "cargo"), (root().to_owned(), "verbatim")];
    let flags = hidden.map(|(folder, name)| format!("--remap-path-prefix={}={name}", folder.display()));
    run(Command::new(env!("CARGO"))
        .args(["build", "--locked", "--release", "--package", "verbatim-app", "--lib"])
        .args(["--target", &target])
        .env(format!("CARGO_TARGET_{}_LINKER", name.to_uppercase()), &compiler)
        // 옵션을 공백이 아니라 이 문자로 나누므로 경로에 공백이 있어도 된다.
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        .env(format!("CC_{name}"), &compiler)
        .env(format!("AR_{name}"), bin.join(format!("llvm-ar{program}")))
        .current_dir(root()))?;
    let library = root().join("target").join(target).join("release/libverbatim.so");
    let folders = [env::home_dir().context("no home folder")?, root().to_owned()];
    if let Some(found) = mentioned(&fs::read(&library)?, &folders) {
        bail!("{} contains a path of this PC: {found}", library.display());
    }
    Ok(library)
}

pub fn cargo_home() -> Result<PathBuf> {
    let home = || env::home_dir().map(|home| home.join(".cargo"));
    env::var_os("CARGO_HOME").map(PathBuf::from).or_else(home).context("no home folder")
}

/// `content`에 경로가 들어 있는 폴더. 폴더를 나누는 기호는 `/`와 `\` 모두 찾는다.
///
/// 컨테이너에서는 홈 폴더가 `/`일 수 있다. 맨 위 폴더는 어느 경로에나 있어 PC를 드러내지 않으므로 찾지 않는다.
pub fn mentioned(content: &[u8], folders: &[PathBuf]) -> Option<String> {
    let forms = folders.iter().filter(|folder| folder.parent().is_some()).flat_map(|folder| {
        // 뒤의 기호까지 찾아야 `/root`가 `/rootless`에 걸리지 않는다.
        let path = folder.to_string_lossy().replace('\\', "/") + "/";
        [path.replace('/', "\\"), path]
    });
    // 어느 파일에서 왔는지 알 수 있게 뒤에 이어지는 이름까지 돌려준다.
    forms.into_iter().find_map(|form| {
        let at = content.windows(form.len()).position(|part| part.eq_ignore_ascii_case(form.as_bytes()))?;
        let rest = content[at..].iter().take(200).take_while(|byte| byte.is_ascii_graphic());
        Some(rest.map(|&byte| char::from(byte)).collect())
    })
}

/// `app/android`의 manifest와 리소스를 Android가 읽는 형식으로 바꿔 담은 APK.
fn resources(version: &str, trial: bool) -> Result<PathBuf> {
    let (ours, out) = (root().join("app/android"), root().join("target/android"));
    fs::create_dir_all(&out)?;
    let (compiled, linked) = (out.join("resources.zip"), out.join("resources.apk"));
    let ready = out.join("AndroidManifest.xml");
    fs::write(&ready, manifest(&fs::read_to_string(ours.join("AndroidManifest.xml"))?, trial)?)?;
    run(build_tool("aapt2")?.arg("compile").arg("--dir").arg(ours.join("res")).arg("-o").arg(&compiled))?;
    run(build_tool("aapt2")?
        .args(["link", "--min-sdk-version", MIN_SDK, "--target-sdk-version", SDK])
        .args(["--version-name", version, "--version-code", &version_code(version)?.to_string()])
        .arg("-I")
        .arg(variable("ANDROID_HOME")?.join(format!("platforms/android-{SDK}/android.jar")))
        .arg("--manifest")
        .arg(&ready)
        .arg("-o")
        .arg(&linked)
        .arg(&compiled))?;
    Ok(linked)
}

/// APK에 넣을 파일의 내용.
enum Source {
    Bytes(Vec<u8>),
    File(PathBuf),
}

/// `resources`의 파일과 `parts`를 APK 하나로 묶는다.
fn pack(resources: &Path, parts: Vec<(String, Source)>, apk: &Path) -> Result<()> {
    let mut files = Vec::new();
    let mut zip = ZipArchive::new(File::open(resources)?)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let mut content = Vec::new();
        entry.read_to_end(&mut content)?;
        files.push((entry.name()?.into_owned(), Source::Bytes(content)));
    }
    files.extend(parts);
    // 큰 라이브러리를 압축하는 데 가장 오래 걸리므로 파일마다 따로 압축해 이어 붙인다.
    let compressed: Vec<Vec<u8>> = thread::scope(|scope| {
        let running: Vec<_> = files.iter().map(|(name, source)| scope.spawn(|| compress(name, source))).collect();
        running.into_iter().map(|thread| thread.join().expect("the thread does not panic")).collect::<Result<_>>()
    })?;
    let mut out = ZipWriter::new(File::create(apk)?);
    for (part, (name, _)) in compressed.into_iter().zip(&files) {
        let mut part = ZipArchive::new(Cursor::new(part))?;
        if name == TABLE {
            // 시스템이 메모리에 바로 연결해 읽으므로 압축하지 않고 4바이트 경계에 두어야 한다.
            let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            out.start_file(name.as_str(), options.with_alignment(4))?;
            std::io::copy(&mut part.by_index(0)?, &mut out)?;
        } else {
            out.raw_copy_file(part.by_index_raw(0)?)?;
        }
    }
    out.finish()?;
    Ok(())
}

/// 리소스의 표.
const TABLE: &str = "resources.arsc";

/// 파일 하나를 압축해 담은 zip.
fn compress(name: &str, source: &Source) -> Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file(name, options.compression_level(Some(9)))?;
    match source {
        Source::Bytes(content) => zip.write_all(content)?,
        Source::File(path) => {
            zip.write_all(&fs::read(path).with_context(|| path.display().to_string())?)?;
        }
    }
    Ok(zip.finish()?.into_inner())
}

/// `.signing`의 키로 서명한다. 키가 없으면(저장소를 내려받아 빌드하는 경우) 시험용 키로 서명한다.
fn sign(unsigned: &Path, signed: &Path) -> Result<()> {
    let key = Key::release()?.map_or_else(Key::debug, Ok)?;
    run(java_tool("apksigner")?
        // v1 서명은 Android 7보다 낮은 버전에서만 쓰인다.
        // v4 서명은 adb의 incremental 설치에만 쓰이고 .idsig 파일을 따로 만든다.
        .args(["sign", "--v1-signing-enabled", "false", "--v4-signing-enabled", "false", "--ks"])
        .arg(&key.store)
        .args(["--ks-key-alias", &key.alias, "--ks-pass", "env:STORE_PASSWORD", "--key-pass", "env:KEY_PASSWORD"])
        .env("STORE_PASSWORD", &key.store_password)
        .env("KEY_PASSWORD", &key.password)
        .arg("--out")
        .arg(signed)
        .arg(unsigned))?;
    let certificates = output(java_tool("apksigner")?.args(["verify", "--print-certs"]).arg(signed))?;
    let line =
        certificates.lines().find(|line| line.contains("certificate SHA-256")).context("the APK is not signed")?;
    println!("{line}");
    Ok(())
}

struct Key {
    store: PathBuf,
    store_password: String,
    alias: String,
    password: String,
}

impl Key {
    /// 릴리스 서명 키. 없으면 `None`.
    fn release() -> Result<Option<Self>> {
        let dir = root().join(".signing");
        let Ok(text) = fs::read_to_string(dir.join("signing.properties")) else { return Ok(None) };
        let value = |name: &str| {
            let mut pairs = text.lines().filter_map(|line| line.split_once('='));
            let value = pairs.find_map(|(key, value)| (key.trim() == name).then(|| value.trim().to_owned()));
            value.with_context(|| format!("no {name} in signing.properties"))
        };
        Ok(Some(Self {
            store: dir.join(value("storeFile")?),
            store_password: value("storePassword")?,
            alias: value("keyAlias")?,
            password: value("keyPassword")?,
        }))
    }

    /// 시험용 키. 처음 쓸 때 만든다.
    fn debug() -> Result<Self> {
        let store = root().join("target/debug.keystore");
        let (alias, password) = ("androiddebugkey", "android");
        if !store.exists() {
            run(Command::new(java_home()?.join("bin/keytool"))
                .args(["-genkeypair", "-keyalg", "RSA", "-validity", "10000", "-dname", "CN=Android Debug"])
                .args(["-alias", alias, "-storepass", password, "-keypass", password, "-keystore"])
                .arg(&store))?;
        }
        println!("no release key in .signing: signed with a debug key");
        Ok(Self { store, store_password: password.to_owned(), alias: alias.to_owned(), password: password.to_owned() })
    }
}

fn variable(name: &str) -> Result<PathBuf> {
    env::var_os(name).map(PathBuf::from).with_context(|| format!("{name} is not set"))
}

fn java_home() -> Result<PathBuf> {
    variable("JAVA_HOME").context("Point JAVA_HOME at a JDK 17")
}

/// Android SDK build-tools의 프로그램.
fn build_tool(name: &str) -> Result<Command> {
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let path = variable("ANDROID_HOME")?.join("build-tools").join(BUILD_TOOLS).join(format!("{name}{exe}"));
    ensure!(path.exists(), "not found: {}", path.display());
    Ok(Command::new(path))
}

/// Android SDK build-tools의 Java 프로그램.
fn java_tool(name: &str) -> Result<Command> {
    let jar = variable("ANDROID_HOME")?.join("build-tools").join(BUILD_TOOLS).join("lib").join(format!("{name}.jar"));
    ensure!(jar.exists(), "not found: {}", jar.display());
    let mut command = Command::new(java_home()?.join("bin/java"));
    command.arg("-jar").arg(jar);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 공개하는 APK에 들어가면 adb로 받아쓴 글을 꺼낼 수 있다.
    #[test]
    fn only_a_trial_build_lets_adb_take_out_records() {
        let source = fs::read_to_string(root().join("app/android/AndroidManifest.xml")).unwrap();
        for (label, trial) in [(None, false), (Some(""), false), (Some(" "), false), (Some("시험판 23"), true)] {
            assert_eq!(is_trial(label), trial, "{label:?}");
            let (dex, manifest) = (dex::write(&classes(trial)), manifest(&source, trial).unwrap());
            for class in TRIAL {
                let kind = format!("L{};", class.name);
                assert_eq!(dex.windows(kind.len()).any(|part| part == kind.as_bytes()), trial, "{label:?} {kind}");
                let name = format!("\".{}\"", class.name.rsplit('/').next().unwrap());
                assert_eq!(manifest.contains(&name), trial, "{label:?} {name}");
            }
            assert_eq!(manifest.matches("</application>").count(), 1);
            assert!(!trial || manifest.find("<receiver") < manifest.find("</application>"));
        }
    }

    #[test]
    fn a_folder_is_found_with_either_separator() {
        let folders = [PathBuf::from("C:\\Users\\someone")];
        assert!(mentioned(b"\0at C:\\users\\someone\\.cargo\0", &folders).is_some());
        assert!(mentioned(b"\0at C:/Users/someone/x.rs\0", &folders).is_some());
        assert_eq!(mentioned(b"\0cargo\\registry\0", &folders), None);
    }

    #[test]
    fn the_top_folder_says_nothing_about_the_pc() {
        let content = b"\0/etc/hosts\0/rootless/x\0";
        assert_eq!(mentioned(content, &["/".into(), "/root".into()]), None);
        assert!(mentioned(b"\0/root/.cargo\0", &["/root".into()]).is_some());
    }
}
