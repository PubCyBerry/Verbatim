//! 엑셀 97 형식(BIFF8)의 통합 문서에서 글과 수만 읽는다. 형식은 Microsoft의 [MS-CFB]와 [MS-XLS]에 있다.

use std::collections::BTreeMap;

/// 한 줄의 칸.
#[derive(Default)]
pub struct Row(BTreeMap<u16, Cell>);

enum Cell {
    Text(String),
    Number(f64),
}

impl Row {
    pub fn text(&self, column: u16) -> Option<&str> {
        if let Some(Cell::Text(text)) = self.0.get(&column) { Some(text) } else { None }
    }

    pub fn number(&self, column: u16) -> Option<f64> {
        if let Some(Cell::Number(number)) = self.0.get(&column) { Some(*number) } else { None }
    }
}

/// 시트의 이름과 줄.
pub fn read(file: &[u8]) -> Vec<(String, Vec<Row>)> {
    let book = workbook(file);
    let (mut sheets, mut shared, mut last) = (Vec::new(), Vec::new(), 0);
    for (kind, data) in records(&book, 0) {
        match kind {
            0x0085 => sheets.push((u32_at(data, 0) as usize, short_text(&data[6..]))),
            0x00fc => shared = vec![data],
            // 앞의 기록에 이어지는 것.
            0x003c if last == 0x00fc => shared.push(data),
            _ => {}
        }
        if kind != 0x003c {
            last = kind;
        }
    }
    let shared = strings(&shared);
    sheets.into_iter().map(|(at, name)| (name, rows(&book, at, &shared))).collect()
}

fn rows(book: &[u8], at: usize, shared: &[String]) -> Vec<Row> {
    let mut rows: BTreeMap<u16, Row> = BTreeMap::new();
    let mut put = |data: &[u8], column: u16, cell| {
        rows.entry(u16_at(data, 0)).or_default().0.insert(column, cell);
    };
    for (kind, data) in records(book, at) {
        match kind {
            0x00fd => put(data, u16_at(data, 2), Cell::Text(shared[u32_at(data, 6) as usize].clone())),
            0x0203 => put(data, u16_at(data, 2), Cell::Number(f64::from_le_bytes(data[6..14].try_into().unwrap()))),
            0x027e => put(data, u16_at(data, 2), Cell::Number(packed(u32_at(data, 6)))),
            0x00bd => {
                for (i, cell) in data[4..data.len() - 2].as_chunks::<6>().0.iter().enumerate() {
                    put(data, u16_at(data, 2) + i as u16, Cell::Number(packed(u32_at(cell, 2))));
                }
            }
            _ => {}
        }
    }
    rows.into_values().collect()
}

/// 시트나 전역 부분의 기록. 끝을 뜻하는 기록에서 멈춘다.
fn records(book: &[u8], mut at: usize) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let kind = u16_at(book, at);
        let end = at + 4 + usize::from(u16_at(book, at + 2));
        let data = &book[at + 4..end];
        at = end;
        (kind != 0x000a).then_some((kind, data))
    })
}

/// 여러 칸이 함께 쓰는 글. 글 하나가 두 기록에 걸치면 뒤의 기록은 글자의 크기를 다시 적고 시작한다.
fn strings(parts: &[&[u8]]) -> Vec<String> {
    let (mut part, mut at) = (0, 8);
    let count = u32_at(parts[0], 4);
    let mut strings = Vec::new();
    for _ in 0..count {
        if at == parts[part].len() {
            (part, at) = (part + 1, 0);
        }
        let mut left = usize::from(u16_at(parts[part], at));
        let flags = parts[part][at + 2];
        at += 3;
        let mut extra = 0;
        if flags & 8 != 0 {
            extra += 4 * usize::from(u16_at(parts[part], at));
            at += 2;
        }
        if flags & 4 != 0 {
            extra += u32_at(parts[part], at) as usize;
            at += 4;
        }
        let mut wide = flags & 1 != 0;
        let mut units = Vec::with_capacity(left);
        while left > 0 {
            if at == parts[part].len() {
                (part, at) = (part + 1, 1);
                wide = parts[part][0] & 1 != 0;
            }
            let size = if wide { 2 } else { 1 };
            let take = left.min((parts[part].len() - at) / size);
            units.extend(letters(&parts[part][at..at + take * size], wide));
            at += take * size;
            left -= take;
        }
        while extra > 0 {
            if at == parts[part].len() {
                (part, at) = (part + 1, 0);
            }
            let take = extra.min(parts[part].len() - at);
            at += take;
            extra -= take;
        }
        strings.push(String::from_utf16_lossy(&units));
    }
    strings
}

fn short_text(data: &[u8]) -> String {
    let wide = data[1] & 1 != 0;
    let size = usize::from(data[0]) * if wide { 2 } else { 1 };
    String::from_utf16_lossy(&letters(&data[2..2 + size], wide))
}

fn letters(bytes: &[u8], wide: bool) -> Vec<u16> {
    if wide {
        bytes.as_chunks().0.iter().map(|&unit| u16::from_le_bytes(unit)).collect()
    } else {
        bytes.iter().map(|&byte| byte.into()).collect()
    }
}

/// 네 바이트로 줄여 적은 수.
fn packed(value: u32) -> f64 {
    let number =
        if value & 2 != 0 { f64::from(value.cast_signed() >> 2) } else { f64::from_bits(u64::from(value & !3) << 32) };
    if value & 1 != 0 { number / 100.0 } else { number }
}

/// 복합 파일에서 통합 문서가 든 스트림을 꺼낸다.
fn workbook(file: &[u8]) -> Vec<u8> {
    let size = 1 << u16_at(file, 30);
    let sector = |n: u32| &file[(n as usize + 1) * size..(n as usize + 2) * size];
    let numbers =
        |bytes: &[u8]| bytes.as_chunks().0.iter().map(|&number| u32::from_le_bytes(number)).collect::<Vec<_>>();
    let real = |n: u32| n < 0xffff_fffa;
    let mut tables = numbers(&file[76..512]);
    let mut next = u32_at(file, 68);
    while real(next) {
        let mut more = numbers(sector(next));
        next = more.pop().unwrap();
        tables.extend(more);
    }
    let chain: Vec<u32> = tables.into_iter().filter(|&n| real(n)).flat_map(|n| numbers(sector(n))).collect();
    let stream = |mut n: u32| {
        let mut bytes = Vec::new();
        while real(n) {
            bytes.extend_from_slice(sector(n));
            n = chain[n as usize];
        }
        bytes
    };
    let folder = stream(u32_at(file, 48));
    let entry = folder.as_chunks::<128>().0.iter().find(|entry| {
        let name = usize::from(u16_at(&entry[..], 64)).saturating_sub(2);
        String::from_utf16_lossy(&letters(&entry[..name], true)) == "Workbook"
    });
    let entry = entry.expect("a workbook");
    let mut book = stream(u32_at(&entry[..], 116));
    book.truncate(u32_at(&entry[..], 120) as usize);
    book
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
