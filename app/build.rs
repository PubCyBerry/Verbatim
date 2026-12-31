//! Android용 라이브러리를 링크하는 방법을 정하고, Windows의 실행 파일에 아이콘과 manifest를 넣는다.

use std::{env, fs, path::Path};

const ICON: u16 = 3;
const GROUP_ICON: u16 = 14;
const MANIFEST: u16 = 24;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android") {
        // 링크하지 않은 함수가 있으면 앱을 실행할 때가 아니라 빌드할 때 알린다.
        println!("cargo::rustc-link-arg-cdylib=-Wl,-z,defs");
        // 재배치 표를 bit로 적는다. Android 11부터 읽을 수 있다.
        println!("cargo::rustc-link-arg-cdylib=-Wl,--pack-dyn-relocs=relr");
        // 내용이 같은 함수를 하나로 합친다.
        println!("cargo::rustc-link-arg-cdylib=-Wl,--icf=all,-O2");
    }
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=windows.manifest");
    let target = |name: &str| env::var(name).unwrap_or_default();
    // MSVC의 linker만 자료 파일을 그대로 받는다.
    if target("CARGO_CFG_TARGET_OS") != "windows" || target("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let path = Path::new(&env::var("OUT_DIR").unwrap()).join("app.res");
    let icon = fs::read("icons/icon.ico").expect("the icon is in the repository");
    let manifest = fs::read("windows.manifest").expect("the manifest is in the repository");
    fs::write(&path, resources(&icon, &manifest)).expect("the build folder is writable");
    println!("cargo:rustc-link-arg-bins={}", path.display());
    // linker가 따로 만드는 manifest와 겹치지 않게 한다.
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
}

/// linker에 넘기는 자료 파일(.res)을 만든다. `.ico`의 그림마다 번호를 붙이고, 그 목록을 번호 1의 아이콘으로 둔다.
fn resources(icon: &[u8], manifest: &[u8]) -> Vec<u8> {
    let half = |at: usize| u16::from_le_bytes([icon[at], icon[at + 1]]);
    let word = |at: usize| u32::from_le_bytes([icon[at], icon[at + 1], icon[at + 2], icon[at + 3]]) as usize;
    // 파일의 처음에는 빈 자료가 하나 있어야 한다.
    let mut out = Vec::new();
    push(&mut out, 0, 0, &[]);
    let count = half(4);
    let mut group = icon[..6].to_vec();
    for number in 1..=count {
        let entry = 6 + usize::from(number - 1) * 16;
        let (size, start) = (word(entry + 8), word(entry + 12));
        push(&mut out, ICON, number, &icon[start..start + size]);
        // 파일 안의 자리 대신 번호를 적는다.
        group.extend(&icon[entry..entry + 12]);
        group.extend(number.to_le_bytes());
    }
    push(&mut out, GROUP_ICON, 1, &group);
    push(&mut out, MANIFEST, 1, manifest);
    out
}

fn push(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    const HEADER: u32 = 32;
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(HEADER.to_le_bytes());
    for number in [kind, name] {
        out.extend([0xff, 0xff]);
        out.extend(number.to_le_bytes());
    }
    // 자료의 버전, 메모리의 성질, 언어(정하지 않음), 버전 둘.
    out.extend([0; 4]);
    out.extend(if kind == 0 { 0_u16 } else { 0x1030 }.to_le_bytes());
    out.extend([0; 2]);
    out.extend([0; 8]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}
