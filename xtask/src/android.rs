//! APK 빌드.
//!
//! Tauri의 Android 프로젝트는 `cargo tauri android init`이 `app/gen/android`에 만든다. 이 폴더는 저장소에 두지 않고
//! 빌드할 때마다 필요하면 다시 만들어 `app/android`의 파일과 아래의 Gradle 설정을 더한다.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use verbatim_core::inflate;

use crate::{
    class,
    tool::{copy_dir, files, output, root, run, sha256},
    ui,
};

/// 앱이 맞춰 동작하는 Android 버전. Tauri의 template은 더 높은 값을 쓴다.
const SDK: &str = "36";
pub const BUILD_TOOLS: &str = "36.0.0";

/// Tauri가 만든 `app/build.gradle.kts`에 붙이는 설정.
const GRADLE: &str = r#"
android {
    packaging {
        jniLibs {
            // NPU 쪽 프로세서(DSP)가 libQnnHtpV79Skel.so를 파일 경로로 읽으므로 라이브러리를 설치할 때 풀어 둔다.
            useLegacyPackaging = true
            // QNN runtime에서 Snapdragon 8 Elite(Hexagon v79)의 NPU에 필요한 네 개만 남긴다.
            // 남기는 것: libQnnHtp.so, libQnnSystem.so, libQnnHtpV79Stub.so, libQnnHtpV79Skel.so
            excludes += listOf(
                "**/libQnnDsp*.so", "**/libQnnGpu.so", "**/libQnnHtpPrepare.so",
                "**/libQnnHtpV6*.so", "**/libQnnHtpV73*.so", "**/libQnnHtpV75*.so", "**/libQnnHtpV8*.so",
            )
            // Skel은 Hexagon용 바이너리라 NDK의 strip이 처리하지 못한다.
            keepDebugSymbols += "**/libQnn*.so"
        }
    }
}

dependencies {
    // Qualcomm AI Runtime의 QNN 라이브러리. arm64-v8a에만 있고, 앱은 실행 중에 dlopen으로 연다.
    implementation("com.qualcomm.qti:qnn-runtime:2.53.0")
    // xtask/src/class.rs가 만드는 클래스.
    implementation(files("libs/verbatim.jar"))
}
"#;

/// 빌드할 수 있는 ABI와 Tauri가 부르는 이름. 첫 번째만 배포하고, x86_64는 에뮬레이터 시험에 쓴다.
const ABIS: [(&str, &str); 2] = [("arm64-v8a", "aarch64"), ("x86_64", "x86_64")];

/// release APK를 빌드하고 서명해 `target/apk`에 둔다. `abis`가 비어 있으면 배포하는 ABI를 넣는다.
pub fn apk(abis: &[&str]) -> Result<()> {
    let mut targets = Vec::new();
    let wanted = if abis.is_empty() { &[ABIS[0].0] } else { abis };
    for (abi, target) in ABIS {
        if wanted.contains(&abi) {
            targets.extend(["--target", target]);
        }
    }
    if let Some(unknown) = abis.iter().find(|abi| !ABIS.iter().any(|(known, _)| known == *abi)) {
        bail!("unsupported ABI: {unknown}");
    }

    let version = fs::read_to_string(root().join("version.txt"))?.trim().to_owned();
    let config = serde_json::json!({
        "version": version,
        "bundle": { "android": { "versionCode": version_code(&version)? } },
    });
    ui::build()?;
    let project = project()?;
    run(tauri().args(["android", "build", "--ci", "--apk", "--config", &config.to_string()]).args(&targets))?;

    let built = project.join("app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk");
    let out = root().join("target/apk");
    fs::create_dir_all(&out)?;
    let suffix = if abis.is_empty() { String::new() } else { format!("-{}", abis.join("-")) };
    let apk = out.join(format!("verbatim-{version}-release{suffix}.apk"));
    sign(&built, &apk)?;
    println!("{}\nSHA-256 {}", apk.display(), sha256(&apk)?);
    Ok(())
}

/// 버전의 각 자리를 두 자리씩 이어 붙인 수. Android는 이 값이 커져야 앱을 덮어 설치한다.
fn version_code(version: &str) -> Result<u32> {
    let numbers = version.split('-').next().unwrap_or_default();
    let parts: Vec<u32> = numbers.split('.').map(str::parse).collect::<Result<_, _>>().context("version.txt")?;
    let [major, minor, patch] = parts[..] else { bail!("version.txt is not major.minor.patch: {version}") };
    Ok(major * 10_000 + minor * 100 + patch)
}

/// 환경 변수를 갖춘 `cargo tauri`.
fn tauri() -> Command {
    let mut command = Command::new(env!("CARGO"));
    let bin = root().join(".toolchain/cargo/bin");
    let path = env::var_os("PATH").unwrap_or_default();
    let path = env::join_paths(std::iter::once(bin).chain(env::split_paths(&path))).expect("PATH can be extended");
    command.arg("tauri").env("PATH", path).current_dir(root().join("app"));
    command
}

/// Android 프로젝트를 준비한다. 만드는 데 쓰는 것이 바뀌었으면 처음부터 다시 만든다.
fn project() -> Result<PathBuf> {
    let project = root().join("app/gen/android");
    let ours = root().join("app/android");
    let stamp = project.join(".verbatim");
    let wanted = fingerprint(&ours)?;
    if fs::read_to_string(&stamp).is_ok_and(|made| made == wanted) {
        return Ok(project);
    }
    if project.exists() {
        fs::remove_dir_all(&project).context("cannot remove the previous Android project")?;
    }
    run(tauri().args(["android", "init", "--ci", "--skip-targets-install"]))?;

    let main = project.join("app/src/main");
    for file in files(&main.join("res"))? {
        // Tauri의 아이콘. 우리 아이콘은 벡터 하나로 모든 해상도에 쓴다.
        if file.file_name().is_some_and(|name| name.to_string_lossy().starts_with("ic_launcher")) {
            fs::remove_file(file)?;
        }
    }
    copy_dir(&ours, &main)?;
    class::jar(&project.join("app/libs/verbatim.jar"))?;

    let gradle = project.join("app/build.gradle.kts");
    let mut text = fs::read_to_string(&gradle)?;
    for name in ["compileSdk", "targetSdk"] {
        let start = text.find(&format!("{name} = ")).with_context(|| format!("no {name} in build.gradle.kts"))?
            + name.len()
            + 3;
        let end = start + text[start..].find('\n').context("unterminated line in build.gradle.kts")?;
        text.replace_range(start..end, SDK);
    }
    fs::write(&gradle, text + GRADLE)?;
    fs::write(stamp, wanted)?;
    Ok(project)
}

/// Android 프로젝트를 만드는 데 쓰는 파일과 도구의 해시.
fn fingerprint(ours: &Path) -> Result<String> {
    let mut all = output(tauri().arg("--version"))?.into_bytes();
    all.extend_from_slice(include_bytes!("android.rs"));
    all.extend_from_slice(include_bytes!("class.rs"));
    for file in files(ours)?.iter().chain([&root().join("app/tauri.conf.json")]) {
        all.extend_from_slice(file.to_string_lossy().as_bytes());
        all.extend(fs::read(file)?);
    }
    Ok(inflate::sha256(&all[..], || Ok(()))?)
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

fn java_home() -> Result<PathBuf> {
    env::var_os("JAVA_HOME").map(PathBuf::from).context("JAVA_HOME is not set. Point it at a JDK 17")
}

/// Android SDK build-tools의 Java 프로그램.
fn java_tool(name: &str) -> Result<Command> {
    let sdk = env::var_os("ANDROID_HOME").map(PathBuf::from).context("ANDROID_HOME is not set")?;
    let jar = sdk.join("build-tools").join(BUILD_TOOLS).join("lib").join(format!("{name}.jar"));
    ensure!(jar.exists(), "not found: {}", jar.display());
    let mut command = Command::new(java_home()?.join("bin/java"));
    command.arg("-jar").arg(jar);
    Ok(command)
}
