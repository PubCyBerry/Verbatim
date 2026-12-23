//! transcribe.cpp(C++)를 CMake로 빌드해 정적으로 링크하고, QNN header에서 Rust 정의를 만든다.

use std::{
    env,
    fs::{self, File},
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
    build_transcribe(&root, &os);
    if os == "android" || os == "linux" {
        generate_qnn_bindings(&root, &os);
    }
}

fn build_transcribe(root: &Path, os: &str) {
    let source = require(root.join("third_party/transcribe.cpp"));
    for part in ["CMakeLists.txt", "cmake", "ggml", "include", "src"] {
        println!("cargo::rerun-if-changed={}", source.join(part).display());
    }

    // OUT_DIR은 profile마다 달라지므로, 오래 걸리는 이 빌드는 target마다 하나인 폴더에서 한다.
    let out = root.join("target/native").join(var("TARGET"));
    fs::create_dir_all(&out).unwrap();
    let lock = File::create(out.join(".lock")).unwrap();
    lock.lock().unwrap();

    let sdk_cmake = PathBuf::from(var("ANDROID_HOME")).join("cmake/3.31.6/bin");
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let ninja = sdk_cmake.join(format!("ninja{exe}"));
    if sdk_cmake.is_dir() {
        // SAFETY: 빌드 스크립트에는 이 스레드 하나뿐이다.
        unsafe { env::set_var("CMAKE", sdk_cmake.join(format!("cmake{exe}"))) };
    }

    let mut config = cmake::Config::new(&source);
    config
        .out_dir(&out)
        .profile("Release")
        .generator("Ninja")
        .define("CMAKE_INSTALL_LIBDIR", "lib")
        .define("TRANSCRIBE_INSTALL", "ON")
        .define("TRANSCRIBE_BUILD_SHARED", "OFF")
        .define("TRANSCRIBE_BUILD_TESTS", "OFF")
        .define("TRANSCRIBE_BUILD_EXAMPLES", "OFF")
        .define("TRANSCRIBE_BUILD_TOOLS", "OFF")
        .define("TRANSCRIBE_USE_SYSTEM_BLAS", "OFF")
        .define("GGML_NATIVE", "OFF");
    if ninja.is_file() {
        config.define("CMAKE_MAKE_PROGRAM", &ninja);
    }

    match var("CARGO_CFG_TARGET_ARCH").as_str() {
        // Galaxy S25의 Snapdragon 8 Elite는 i8mm도 지원하지만 일부러 뺀다. __ARM_FEATURE_MATMUL_INT8이 정의되면
        // ggml이 tinyBLAS의 GEMM kernel을 쓰지 않아 Q8_0 추론이 느려진다.
        "aarch64" => {
            config.define("GGML_CPU_ARM_ARCH", "armv8.2-a+dotprod+fp16");
        }
        // 에뮬레이터와 PC. ggml은 GGML_NATIVE를 끄면 SIMD도 모두 끈다.
        "x86_64" => {
            for simd in ["SSE42", "AVX", "AVX2", "BMI2", "FMA", "F16C"] {
                config.define(format!("GGML_{simd}"), "ON");
            }
        }
        _ => {}
    }

    if os == "android" {
        let ndk = require(PathBuf::from(var("NDK_HOME")));
        let abi = if var("CARGO_CFG_TARGET_ARCH") == "aarch64" { "arm64-v8a" } else { "x86_64" };
        let hide_root = format!("\"-ffile-prefix-map={}/=\"", slashes(root));
        config
            .define("CMAKE_TOOLCHAIN_FILE", ndk.join("build/cmake/android.toolchain.cmake"))
            // cmake crate는 여기에 API 번호가 없는 --target을 넣는다. 그러면 toolchain 파일이 정한 target이 바뀌어
            // 링크할 때 crtbegin_dynamic.o를 찾지 못한다. 대신 소스의 경로에서 빌드한 PC의 폴더를 지우는 옵션만 넣는다.
            .define("CMAKE_C_FLAGS", &hide_root)
            .define("CMAKE_CXX_FLAGS", &hide_root)
            .define("CMAKE_ASM_FLAGS", "")
            .define("ANDROID_ABI", abi)
            .define("ANDROID_PLATFORM", format!("android-{ANDROID_API}"))
            .define("ANDROID_STL", "c++_static");
    }

    let prefix = config.build();
    println!("cargo::rustc-link-search=native={}", prefix.join("lib").display());
    for lib in ["transcribe", "ggml", "ggml-cpu", "ggml-base"] {
        println!("cargo::rustc-link-lib=static={lib}");
    }
    let system: &[&str] = match os {
        "android" => &["c++_static", "c++abi", "log"],
        "windows" => &["advapi32"],
        _ => &["stdc++", "m"],
    };
    for lib in system {
        println!("cargo::rustc-link-lib={lib}");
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
