use std::env;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android") {
        // 링크하지 않은 함수가 있으면 앱을 실행할 때가 아니라 빌드할 때 알린다.
        println!("cargo::rustc-link-arg-cdylib=-Wl,-z,defs");
    }
    tauri_build::build();
}
