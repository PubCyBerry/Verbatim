use std::env;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android") {
        // 링크하지 않은 함수가 있으면 앱을 실행할 때가 아니라 빌드할 때 알린다.
        println!("cargo::rustc-link-arg-cdylib=-Wl,-z,defs");
        // 재배치 표를 bit로 적는다. Android 11부터 읽을 수 있다.
        println!("cargo::rustc-link-arg-cdylib=-Wl,--pack-dyn-relocs=relr");
        // 내용이 같은 함수를 하나로 합친다.
        println!("cargo::rustc-link-arg-cdylib=-Wl,--icf=all,-O2");
    }
    tauri_build::build();
}
