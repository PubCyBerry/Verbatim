//! transcribe.cpp(C++)를 빌드하고, QNN header에서 Rust 정의를 만든다.

#[path = "build/transcribe.rs"]
mod transcribe;

use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// 앱이 지원하는 가장 낮은 Android API. xtask/src/android.rs의 MIN_SDK와 같다.
const ANDROID_API: &str = "33";

const HOST_TAG: &str = if cfg!(windows) { "windows-x86_64" } else { "linux-x86_64" };

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(qnn)");
    let root = PathBuf::from(var("CARGO_MANIFEST_DIR")).parent().unwrap().to_owned();
    let os = var("CARGO_CFG_TARGET_OS");
    transcribe::build(&root, &os);
    if os == "android" {
        // logcat에 쓰는 함수.
        println!("cargo::rustc-link-lib=log");
    }
    if os == "android" || os == "linux" {
        generate_qnn_bindings(&root, &os);
    }
}

/// QNN header는 Qualcomm의 비공개 저작물이라 저장소에 넣지 않으므로 Rust 정의도 빌드할 때 만든다.
fn generate_qnn_bindings(root: &Path, os: &str) {
    let include = root.join(".toolchain/qnn/include/QNN");
    println!("cargo::rerun-if-changed={}", include.display());
    if os != "android" && !include.is_dir() {
        // PC에서 NPU를 흉내 내어 시험할 때만 필요하다.
        return;
    }
    require(include.clone());
    println!("cargo::rustc-cfg=qnn");

    let libclang = root.join(".toolchain/libclang");
    if libclang.is_dir() && env::var_os("LIBCLANG_PATH").is_none() {
        // SAFETY: 빌드 스크립트에는 이 스레드 하나뿐이다.
        unsafe { env::set_var("LIBCLANG_PATH", libclang) };
    }
    let mut builder = bindgen::builder()
        .header_contents(
            "qnn.h",
            // Qualcomm의 header는 bool과 static_assert를 정의 없이 쓴다.
            "#include <assert.h>\n\
             #include <stdbool.h>\n\
             #include \"QnnInterface.h\"\n\
             #include \"System/QnnSystemInterface.h\"\n\
             #include \"HTP/QnnHtpDevice.h\"\n\
             #include \"HTP/QnnHtpPerfInfrastructure.h\"\n",
        )
        .clang_arg(format!("-I{}", slashes(&include)))
        .allowlist_type("Qnn.*")
        .allowlist_var("(QNN|DCVS)_.*")
        .prepend_enum_name(false)
        .generate_comments(false)
        .layout_tests(false);
    if os == "android" {
        let llvm = PathBuf::from(var("NDK_HOME")).join("toolchains/llvm/prebuilt").join(HOST_TAG);
        // stdint.h 같은 clang의 header를 NDK에서만 읽게 한다. PC에 clang이 설치돼 있으면 bindgen이 그 clang의 header 폴더도
        // 넣는데, 두 폴더의 stdint.h가 같은 include guard를 써서 uint32_t 같은 형식이 정의되지 않는다.
        let resources = fs::read_dir(llvm.join("lib/clang")).unwrap().next().unwrap().unwrap().path();
        builder = builder
            .clang_arg(format!("--target={}-linux-android{ANDROID_API}", var("CARGO_CFG_TARGET_ARCH")))
            .clang_arg(format!("--sysroot={}", slashes(&llvm.join("sysroot"))))
            .clang_arg(format!("-resource-dir={}", slashes(&resources)));
    }
    let bindings = builder.generate().expect("cannot parse the QNN headers");
    bindings.write_to_file(PathBuf::from(var("OUT_DIR")).join("qnn.rs")).unwrap();
}

fn var(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

/// CMake 파일과 clang 인자에 쓰는 형식의 경로.
fn slashes(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

fn require(path: PathBuf) -> PathBuf {
    assert!(path.exists(), "not found: {}. Run `cargo xtask setup` first", path.display());
    path
}
