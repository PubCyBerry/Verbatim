//! Android용 라이브러리를 링크하는 방법을 정하고, Windows의 실행 파일에 아이콘, 버전 정보, manifest를 넣는다.

use std::{env, fs, path::Path};

const ICON: u16 = 3;
const GROUP_ICON: u16 = 14;
const VERSION: u16 = 16;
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
    println!("cargo:rerun-if-changed=../version.txt");
    let target = |name: &str| env::var(name).unwrap_or_default();
    // MSVC의 linker만 자료 파일을 그대로 받는다.
    if target("CARGO_CFG_TARGET_OS") != "windows" || target("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let path = Path::new(&env::var("OUT_DIR").unwrap()).join("app.res");
    let icon = fs::read("icons/icon.ico").expect("the icon is in the repository");
    let manifest = fs::read("windows.manifest").expect("the manifest is in the repository");
    let version = fs::read_to_string("../version.txt").expect("the version is in the repository");
    fs::write(&path, resources(&icon, &details(version.trim()), &manifest)).expect("the build folder is writable");
    println!("cargo:rustc-link-arg-bins={}", path.display());
    // linker가 따로 만드는 manifest와 겹치지 않게 한다.
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
}

/// linker에 넘기는 자료 파일(.res)을 만든다. `.ico`의 그림마다 번호를 붙이고, 그 목록을 번호 1의 아이콘으로 둔다.
fn resources(icon: &[u8], details: &[u8], manifest: &[u8]) -> Vec<u8> {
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
    push(&mut out, VERSION, 1, details);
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

/// 파일의 속성에 보이는 이름과 버전(VS_VERSIONINFO).
fn details(version: &str) -> Vec<u8> {
    let mut numbers = version.split(['.', '-']).map(|part| part.parse::<u32>().unwrap_or(0));
    let mut next = || numbers.next().unwrap_or(0);
    let (high, low) = (next() << 16 | next(), next() << 16);
    // 표시, 이 구조의 버전, 파일과 제품의 버전, 성질, 운영체제(NT), 종류(앱), 날짜.
    let fixed = [0xfeef_04bd, 0x1_0000, high, low, high, low, 0x3f, 0, 0x4_0004, 1, 0, 0, 0];
    let fixed: Vec<u8> = fixed.into_iter().flat_map(u32::to_le_bytes).collect();
    let texts = [
        ("CompanyName", "Verbatim"),
        ("FileDescription", "Verbatim"),
        ("FileVersion", version),
        ("InternalName", "Verbatim"),
        ("OriginalFilename", "Verbatim.exe"),
        ("ProductName", "Verbatim"),
        ("ProductVersion", version),
    ];
    let texts = texts.map(|(name, text)| {
        let text: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        block(name, true, &text, &[])
    });
    // 한국어, UTF-16.
    let strings = block("StringFileInfo", true, &[], &[block("041204b0", true, &[], &texts)]);
    let language = block("Translation", false, &[0x12, 0x04, 0xb0, 0x04], &[]);
    block("VS_VERSION_INFO", false, &fixed, &[strings, block("VarFileInfo", true, &[], &[language])])
}

/// 버전 정보의 한 묶음. 길이, 값의 길이(글이면 글자 수), 종류, 이름, 값, 안의 묶음을 4바이트 경계에 맞춰 적는다.
fn block(name: &str, is_text: bool, value: &[u8], inner: &[Vec<u8>]) -> Vec<u8> {
    let length = if is_text { value.len() / 2 } else { value.len() };
    let mut out = vec![0; 2];
    out.extend((length as u16).to_le_bytes());
    out.extend(u16::from(is_text).to_le_bytes());
    out.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    for part in [value].into_iter().chain(inner.iter().map(Vec::as_slice)) {
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(part);
    }
    let size = out.len() as u16;
    out[..2].copy_from_slice(&size.to_le_bytes());
    out
}
