//! Android가 읽는 클래스의 묶음(DEX) 쓰기.
//!
//! 클래스에는 생성자와 `native` 메서드만 있으므로 형식 전체가 아니라 그 둘에 필요한 부분만 쓴다. 형식은
//! <https://source.android.com/docs/core/runtime/dex-format>에 있다.

use std::collections::BTreeSet;

use crate::class::Class;

/// 앱의 네이티브 라이브러리. 클래스가 처음 쓰일 때 연다.
const LIBRARY: &str = "verbatim";

/// 이 annotation이 붙은 메서드만 웹 페이지가 부를 수 있다.
const CALLABLE: &str = "Landroid/webkit/JavascriptInterface;";

const PUBLIC: u32 = 0x1;
const STATIC: u32 = 0x8;
const NATIVE: u32 = 0x100;
const CONSTRUCTOR: u32 = 0x1_0000;

const HEADER_BYTES: usize = 0x70;
const NO_INDEX: u32 = u32::MAX;

/// 반환값의 형식과 인자의 형식.
type Proto = (String, Vec<String>);
/// 클래스, 이름, 형식.
type Method = (String, String, Proto);
type Field = (String, String, String);

/// 번호로 가리키는 이름들. DEX는 이름순으로 번호를 매기고, 이 모음의 순서가 그 순서와 같다.
#[derive(Default)]
struct Names {
    strings: BTreeSet<String>,
    types: BTreeSet<String>,
    protos: BTreeSet<Proto>,
    fields: BTreeSet<Field>,
    methods: BTreeSet<Method>,
}

impl Names {
    fn of(classes: &[Class]) -> Self {
        let mut names = Self::default();
        names.strings.insert(LIBRARY.to_owned());
        names.method(load_library());
        for class in classes {
            let this = object(class.name);
            names.kind(&object(class.parent));
            class.interfaces.iter().for_each(|name| names.kind(&object(name)));
            names.method(method(&this, "<clinit>", "()V"));
            names.method(method(&this, "<init>", class.new.0));
            names.method(method(&object(class.parent), "<init>", class.new.1));
            class.methods.iter().for_each(|(name, form)| names.method(method(&this, name, form)));
            for (name, form) in class.fields {
                names.kind(form);
                names.strings.insert((*name).to_owned());
                names.fields.insert(field(&this, name, form));
            }
            if class.callable.is_some() {
                names.kind(CALLABLE);
            }
        }
        names
    }

    fn kind(&mut self, name: &str) {
        self.strings.insert(name.to_owned());
        self.types.insert(name.to_owned());
    }

    fn method(&mut self, method: Method) {
        let (class, name, proto) = &method;
        self.kind(class);
        self.strings.extend([name.clone(), shorty(proto)]);
        self.kind(&proto.0);
        proto.1.iter().for_each(|kind| self.kind(kind));
        self.protos.insert(proto.clone());
        self.methods.insert(method);
    }
}

/// 이름의 번호. 쓰는 이름은 [`Names::of`]가 모두 모아 두었다.
fn index<T: Ord>(names: &BTreeSet<T>, name: &T) -> u32 {
    assert!(names.contains(name), "the name is not collected");
    names.range(..name).count() as u32
}

fn object(name: &str) -> String {
    format!("L{name};")
}

fn field(class: &str, name: &str, form: &str) -> Field {
    (class.to_owned(), name.to_owned(), form.to_owned())
}

fn method(class: &str, name: &str, form: &str) -> Method {
    (class.to_owned(), name.to_owned(), proto(form))
}

fn load_library() -> Method {
    method("Ljava/lang/System;", "loadLibrary", "(Ljava/lang/String;)V")
}

/// `(I[Ljava/lang/String;)V` 같은 형식을 나눈다.
fn proto(form: &str) -> Proto {
    let (mut taken, returned) = form.strip_prefix('(').and_then(|form| form.split_once(')')).expect("a method form");
    let mut kinds = Vec::new();
    while !taken.is_empty() {
        let element = taken.trim_start_matches('[');
        let end = if element.starts_with('L') { element.find(';').expect("an object ends with ;") + 1 } else { 1 };
        let (kind, rest) = taken.split_at(taken.len() - element.len() + end);
        kinds.push(kind.to_owned());
        taken = rest;
    }
    (returned.to_owned(), kinds)
}

/// 형식을 한 글자씩 줄인 이름. 배열도 객체로 적는다.
fn shorty((returned, taken): &Proto) -> String {
    let short = |kind: &String| if kind.starts_with('[') { 'L' } else { kind.chars().next().expect("a type") };
    std::iter::once(returned).chain(taken).map(short).collect()
}

/// 파일의 뒷부분. 앞부분의 표는 여기에 쓴 것의 위치를 가리킨다.
struct Data {
    bytes: Vec<u8>,
    /// 항목의 종류, 수, 처음 위치. 한 종류는 이어서 써야 한다.
    map: Vec<(u16, u32, u32)>,
}

impl Data {
    /// 항목을 쓰고 위치를 돌려준다.
    fn add(&mut self, kind: u16, content: &[u8]) -> u32 {
        // 문자열, 클래스의 내용, annotation을 뺀 항목은 4바이트 경계에서 시작해야 한다.
        if kind & 0x2000 == 0 || kind == CODE {
            self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        }
        let at = self.bytes.len() as u32;
        self.bytes.extend(content);
        match self.map.last_mut() {
            Some((last, count, _)) if *last == kind => *count += 1,
            _ => self.map.push((kind, 1, at)),
        }
        at
    }
}

const TYPE_LIST: u16 = 0x1001;
const ANNOTATION_SET: u16 = 0x1003;
const CLASS_DATA: u16 = 0x2000;
const CODE: u16 = 0x2001;
const STRING: u16 = 0x2002;
const ANNOTATION: u16 = 0x2004;
const ANNOTATIONS: u16 = 0x2006;
const MAP: u16 = 0x1000;

/// `classes`를 DEX 파일로 만든다. 부모가 `classes`에 있으면 부모를 먼저 적어야 한다.
pub fn write(classes: &[Class]) -> Vec<u8> {
    let names = Names::of(classes);
    let kind = |name: &str| index(&names.types, &name.to_owned());
    let text = |text: &str| index(&names.strings, &text.to_owned());

    // 표의 위치. 표마다 항목 하나의 크기가 정해져 있다.
    let sizes = [
        (names.strings.len(), 4),
        (names.types.len(), 4),
        (names.protos.len(), 12),
        (names.fields.len(), 8),
        (names.methods.len(), 8),
        (classes.len(), 32),
    ];
    let mut end = HEADER_BYTES;
    let tables = sizes.map(|(count, bytes)| {
        let start = end;
        end += count * bytes;
        // 비어 있는 표의 위치는 0이다.
        (count as u32, if count == 0 { 0 } else { start as u32 })
    });
    let mut data = Data { bytes: vec![0; end], map: vec![(0, 1, 0)] };
    data.map.extend((1u16..).zip(tables).filter(|(_, (count, _))| *count > 0).map(|(kind, (n, at))| (kind, n, at)));

    let mut type_list = |kinds: &[String]| {
        if kinds.is_empty() {
            return 0;
        }
        let mut list = (kinds.len() as u32).to_le_bytes().to_vec();
        list.extend(kinds.iter().flat_map(|name| (kind(name) as u16).to_le_bytes()));
        data.add(TYPE_LIST, &list)
    };
    let taken: Vec<u32> = names.protos.iter().map(|(_, taken)| type_list(taken)).collect();
    let interfaces: Vec<u32> = classes
        .iter()
        .map(|class| type_list(&class.interfaces.iter().map(|name| object(name)).collect::<Vec<_>>()))
        .collect();

    // static { System.loadLibrary("verbatim"); }
    let load = index(&names.methods, &load_library()) as u16;
    let load = data.add(CODE, &code(1, 0, &[CONST_STRING, text(LIBRARY) as u16, INVOKE_STATIC | 1 << 12, load, 0]));
    let new: Vec<u32> = classes
        .iter()
        .map(|class| {
            // 받은 인자는 this부터 차례로 레지스터에 들어 있다.
            let parent = method(&object(class.parent), "<init>", class.new.1);
            let (own, passed) = (1 + proto(class.new.0).1.len() as u16, 1 + parent.2.1.len() as u16);
            assert!(passed <= 4, "too many arguments for the parent");
            let registers = (0..passed).fold(0, |all, i| all | i << (4 * i));
            let parent = index(&names.methods, &parent) as u16;
            data.add(CODE, &code(own, own, &[INVOKE_DIRECT | passed << 12, parent, registers]))
        })
        .collect();

    let annotations: Vec<u32> = if classes.iter().any(|class| class.callable.is_some()) {
        // 실행 중에 읽을 수 있고 값이 없는 annotation.
        const RUNTIME: u8 = 1;
        let mut annotation = vec![RUNTIME];
        annotation.extend(leb(kind(CALLABLE)));
        annotation.push(0);
        let annotation = data.add(ANNOTATION, &annotation);
        let set = data.add(ANNOTATION_SET, &words(&[1, annotation]));
        let mut mark = |class: &Class| {
            let Some((name, form)) = class.callable else { return 0 };
            let method = index(&names.methods, &method(&object(class.name), name, form));
            data.add(ANNOTATIONS, &words(&[0, 0, 1, 0, method, set]))
        };
        classes.iter().map(&mut mark).collect()
    } else {
        vec![0; classes.len()]
    };

    let strings: Vec<u32> = names
        .strings
        .iter()
        .map(|text| {
            assert!(text.is_ascii(), "only ASCII names are supported");
            data.add(STRING, &[&leb(text.len() as u32), text.as_bytes(), &[0]].concat())
        })
        .collect();

    let contents: Vec<u32> = classes
        .iter()
        .zip(new)
        .map(|(class, new)| {
            let this = object(class.name);
            let own = |name: &str, form: &str| index(&names.methods, &method(&this, name, form));
            let counts = [0, class.fields.len() as u32, 2, class.methods.len() as u32];
            let mut content = counts.map(leb).concat();
            let fields = class.fields.iter().map(|(name, form)| index(&names.fields, &field(&this, name, form)));
            content.extend(list(fields.map(|i| (i, vec![PUBLIC])).collect()));
            content.extend(list(vec![
                (own("<clinit>", "()V"), vec![STATIC | CONSTRUCTOR, load]),
                (own("<init>", class.new.0), vec![PUBLIC | CONSTRUCTOR, new]),
            ]));
            let natives = class.methods.iter().map(|(name, form)| (own(name, form), vec![PUBLIC | NATIVE, 0]));
            content.extend(list(natives.collect()));
            data.add(CLASS_DATA, &content)
        })
        .collect();

    let map = data.bytes.len().next_multiple_of(4) as u32;
    data.map.push((MAP, 1, map));
    let mut content = (data.map.len() as u32).to_le_bytes().to_vec();
    for &(kind, count, at) in &data.map {
        content.extend(words(&[kind.into(), count, at]));
    }
    data.bytes.resize(map as usize, 0);
    data.bytes.extend(content);

    let mut ids = words(&strings);
    ids.extend(names.types.iter().flat_map(|name| text(name).to_le_bytes()));
    for (proto, taken) in names.protos.iter().zip(taken) {
        ids.extend(words(&[text(&shorty(proto)), kind(&proto.0), taken]));
    }
    // 클래스와 형식의 번호는 2바이트씩이다.
    for (class, name, form) in &names.fields {
        ids.extend(words(&[kind(class) | kind(form) << 16, text(name)]));
    }
    for (class, name, proto) in &names.methods {
        ids.extend(words(&[kind(class) | index(&names.protos, proto) << 16, text(name)]));
    }
    for (i, class) in classes.iter().enumerate() {
        let (this, parent) = (kind(&object(class.name)), kind(&object(class.parent)));
        ids.extend(words(&[this, PUBLIC, parent, interfaces[i], NO_INDEX, annotations[i], contents[i], 0]));
    }
    data.bytes[HEADER_BYTES..end].copy_from_slice(&ids);

    let mut dex = data.bytes;
    let size = dex.len() as u32;
    const LITTLE_ENDIAN: u32 = 0x1234_5678;
    let mut rest = vec![size, HEADER_BYTES as u32, LITTLE_ENDIAN, 0, 0, map];
    rest.extend(tables.iter().flat_map(|&(count, at)| [count, at]));
    rest.extend([size - end as u32, end as u32]);
    dex[..8].copy_from_slice(b"dex\n039\0");
    dex[32..HEADER_BYTES].copy_from_slice(&words(&rest));
    let signature = sha1(&dex[32..]);
    dex[12..32].copy_from_slice(&signature);
    let checksum = adler32(&dex[12..]);
    dex[8..12].copy_from_slice(&checksum.to_le_bytes());
    dex
}

const CONST_STRING: u16 = 0x1a;
const RETURN: u16 = 0x0e;
const INVOKE_DIRECT: u16 = 0x70;
const INVOKE_STATIC: u16 = 0x71;

/// 메서드의 코드. 레지스터를 `registers`개 쓰고 그 가운데 뒤의 `taken`개에 인자를 받는다.
fn code(registers: u16, taken: u16, body: &[u16]) -> Vec<u8> {
    // 부르는 메서드에 넘기는 인자의 수는 받은 수를 넘지 않는다.
    let passed = taken.max(1);
    let mut code: Vec<u8> = [registers, taken, passed, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
    code.extend(words(&[0, body.len() as u32 + 1]));
    code.extend(body.iter().chain([&RETURN]).flat_map(|unit| unit.to_le_bytes()));
    code
}

/// 번호순으로 정렬하고, 번호는 앞 항목과의 차이로 적는다.
fn list(mut items: Vec<(u32, Vec<u32>)>) -> Vec<u8> {
    items.sort();
    let mut before = 0;
    let mut bytes = Vec::new();
    for (index, values) in items {
        bytes.extend(leb(index - before));
        bytes.extend(values.into_iter().flat_map(leb));
        before = index;
    }
    bytes
}

/// 7비트씩 나눠 적는 정수(unsigned LEB128).
fn leb(mut value: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value >= 0x80 {
        bytes.push(value as u8 | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
    bytes
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn adler32(bytes: &[u8]) -> u32 {
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65521;
        (a, (b + a) % 65521)
    });
    b << 16 | a
}

fn sha1(bytes: &[u8]) -> [u8; 20] {
    let mut state = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
    let mut padded = bytes.to_vec();
    padded.push(0x80);
    padded.resize((padded.len() + 8).next_multiple_of(64) - 8, 0);
    padded.extend((bytes.len() as u64 * 8).to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut w: Vec<u32> = block.as_chunks::<4>().0.iter().map(|b| u32::from_be_bytes(*b)).collect();
        for i in 16..80 {
            w.push((w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1));
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (i, w) in w.into_iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => (b & c | !b & d, 0x5a82_7999),
                1 => (b ^ c ^ d, 0x6ed9_eba1),
                2 => (b & c | b & d | c & d, 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let next = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(w);
            (a, b, c, d, e) = (next, a, b.rotate_left(30), c, d);
        }
        for (all, one) in state.iter_mut().zip([a, b, c, d, e]) {
            *all = all.wrapping_add(one);
        }
    }
    state.map(u32::to_be_bytes).concat().try_into().expect("5 words")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_known_values() {
        assert_eq!(sha1(b"abc")[..4], [0xa9, 0x99, 0x3e, 0x36]);
        assert_eq!(sha1(&[b'a'; 119])[..4], [0xee, 0x97, 0x10, 0x65]);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn forms_are_split_into_types() {
        let (returned, taken) = proto("(I[[J[Ljava/lang/String;Landroid/view/View;Z)V");
        assert_eq!(returned, "V");
        assert_eq!(taken, ["I", "[[J", "[Ljava/lang/String;", "Landroid/view/View;", "Z"]);
        assert_eq!(shorty(&(returned, taken)), "VILLLZ");
    }

    #[test]
    fn the_header_describes_the_file() {
        let dex = write(&[Class {
            name: "a/B",
            parent: "android/view/View",
            new: ("(Landroid/content/Context;I)V", "(Landroid/content/Context;)V"),
            fields: &[("id", "I")],
            methods: &[("onDraw", "(Landroid/graphics/Canvas;)V")],
            ..Class::PLAIN
        }]);
        let word = |at: usize| u32::from_le_bytes(dex[at..at + 4].try_into().unwrap());
        assert_eq!(word(32) as usize, dex.len());
        assert_eq!(word(8), adler32(&dex[12..]));
        // 필드, 메서드(생성자 둘, 부모의 생성자, onDraw, loadLibrary), 클래스의 수.
        assert_eq!([word(80), word(88), word(96)], [1, 5, 1]);
        // map은 파일의 끝에 있고 자기 위치를 마지막에 적는다.
        assert_eq!(word(dex.len() - 4), word(52));
    }
}
