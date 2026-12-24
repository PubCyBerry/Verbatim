//! transcribe.cpp v0.6.0의 Unicode 표를 `nn/assets/unicode.bin`으로 바꾼다.
//!
//! ```text
//! pack_unicode <src/arch/cohere_v2/unicode_data.inc> <unicode.bin>
//! ```
//!
//! 표마다 값의 개수와 값을 little-endian u32로 이어 쓴다. 순서는 `nn/src/text/unicode.rs`의 `Tables`와 같다.

use std::{env, fs};

use verbatim_nn::Result;

const TABLES: [&str; 13] = [
    "kMajorStart",
    "kMajorClass",
    "kPySpace",
    "kPyDigit",
    "kCcc",
    "kNfkdIndex",
    "kNfkdData",
    "kCompose",
    "kFoldIndex",
    "kFoldData",
    "kGraphemeCat",
    "kInCBExtend",
    "kInCBLinker",
];

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [from, to] = &arguments[..] else { return Err("usage: pack_unicode <unicode_data.inc> <out.bin>".into()) };
    let source = fs::read_to_string(from)?;
    // 주석에도 괄호와 쉼표가 있다.
    let source: String = source.lines().map(|line| line.split("//").next().unwrap_or_default()).collect();
    let categories = between(&source, "enum GraphemeCat", "{", "}")?;
    let categories: Vec<&str> = categories.split(',').map(str::trim).collect();
    let mut out = Vec::new();
    for table in TABLES {
        let body = between(&source, &format!(" {table}["), "=", ";")?;
        let values = if body.contains('"') {
            // 글자를 이어 붙인 문자열.
            body.split('"').skip(1).step_by(2).flat_map(str::bytes).map(u32::from).collect()
        } else {
            let items = body.split(['{', '}', ',']).map(str::trim).filter(|item| !item.is_empty());
            items.map(|item| value(item, &categories)).collect::<Result<Vec<_>>>()?
        };
        println!("{table} {}", values.len());
        out.extend((values.len() as u32).to_le_bytes());
        out.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }
    Ok(fs::write(to, out)?)
}

/// `name`의 뒤에서 처음 나오는 `open`과 그다음 `close` 사이의 글.
fn between<'a>(source: &'a str, name: &str, open: &str, close: &str) -> Result<&'a str> {
    let find = || source.split_once(name)?.1.split_once(open)?.1.split_once(close);
    find().map(|(body, _)| body).ok_or_else(|| format!("no {name}").into())
}

/// 숫자, 분류의 이름, `위치 << 8 | 길이` 가운데 하나.
fn value(item: &str, categories: &[&str]) -> Result<u32> {
    if let Some((high, low)) = item.split_once("<< 8 |") {
        return Ok(value(high.trim(), categories)? << 8 | value(low.trim(), categories)?);
    }
    if let Some(index) = categories.iter().position(|name| *name == item) {
        return Ok(index as u32);
    }
    let digits = item.trim_end_matches('u');
    let number = digits.strip_prefix("0x").map_or_else(|| digits.parse(), |hex| u32::from_str_radix(hex, 16));
    number.map_err(|e| format!("{item}: {e}").into())
}
