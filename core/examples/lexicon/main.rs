//! 자판이 처음부터 제안하는 낱말 목록(`core/src/keys/lexicon/`)을 만드는 도구.
//!
//! `cargo run --example lexicon -- 폴더`처럼 원본 두 개를 받아 둔 폴더를 넘긴다. 원본은 저장소에 두지 않는다.
//!
//! - `en_US_wordlist.combined.gz`: AOSP LatinIME의 영어 낱말 목록.
//!   <https://android.googlesource.com/platform/packages/inputmethods/LatinIME/+/refs/heads/main/dictionaries/>
//! - `nikl-frequency-2002.xls`: 국립국어원 "현대 국어 사용 빈도 조사"의 `빈도자료.xls`.
//!   <https://korean.go.kr/front/etcData/etcDataView.do?etc_seq=60>
//!
//! 직접 적은 낱말과 빼는 낱말, 남기는 대문자 낱말은 `core/examples/lexicon/`에 있다.

mod xls;

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::Path,
};

use flate2::read::GzDecoder;
use verbatim_core::{
    inflate::sha256,
    keys::{Text, lexicon::strokes},
};

const ADDED: &str = include_str!("added.txt");
const REMOVED: &str = include_str!("removed.txt");
const CAPITALS: &str = include_str!("capitals.txt");

const AOSP: (&str, &str) =
    ("en_US_wordlist.combined.gz", "0f78dd455b532be169a23f233227b811fabced4b5bd7fc9c40cc05839793bcbd");
const NIKL: (&str, &str) =
    ("nikl-frequency-2002.xls", "79d93ae3843c8603d1b8151cef05e9c47dc70ca965e6a51e383ada30b051a59a");

/// 한국어에서 남기는 가장 적은 빈도와 나온 자료의 수. 자료 몇 개에서만 여러 번 나온 낱말을 뺀다.
const LEAST_COUNT: f64 = 8.0;
const LEAST_SOURCES: f64 = 5.0;
/// 제안할 만한 품사. 용언은 기본형으로만 실려 있어 쓰지 않는다. `접`은 접속 부사다.
const PARTS: &str = "명부감대관수접의";

/// 영어에서 남기는 가장 작은 값과 가장 큰 값.
const LEAST_F: i32 = 95;
const MOST_F: i32 = 222;
/// AOSP의 목록에 없는 대문자 낱말의 정도.
const CAPITAL: u8 = 20;
/// 소유격은 남기지 않는다. 여기에 적은 것은 "is"나 "us"를 줄인 말이다.
const SHORTENED: &[&str] = &[
    "it's",
    "that's",
    "what's",
    "he's",
    "she's",
    "who's",
    "here's",
    "there's",
    "where's",
    "how's",
    "let's",
    "one's",
    "everyone's",
    "everything's",
];

const MOST: u8 = 99;

type List = HashMap<Vec<u8>, (String, u8)>;

fn main() {
    let folder = std::env::args().nth(1).expect("usage: lexicon FOLDER");
    let removed: HashSet<String> = listed(REMOVED).map(str::to_lowercase).collect();
    for (name, mut list) in [("ko", korean(&folder)), ("en", english(&folder))] {
        list.retain(|_, (word, _)| !removed.contains(&word.to_lowercase()));
        for (word, level) in added().filter(|(word, _)| word.is_ascii() == (name == "en")) {
            put(&mut list, &word, level);
        }
        let mut lines: Vec<_> = list.into_iter().collect();
        lines.sort();
        let text: String = lines.iter().map(|(_, (word, level))| format!("{word}{level:02}\n")).collect();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("src/keys/lexicon/{name}.txt"));
        fs::write(&path, &text).expect("the list is written");
        println!("{} {} words, {} bytes", path.display(), lines.len(), text.len());
    }
}

/// 원본을 읽는다. 이 도구를 만들 때와 다른 파일이면 멈춘다.
fn source(folder: &str, (name, sum): (&str, &str)) -> Vec<u8> {
    let bytes = fs::read(Path::new(folder).join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(sha256(&bytes[..], || Ok(())).unwrap(), sum, "{name}");
    bytes
}

fn korean(folder: &str) -> List {
    let book = xls::read(&source(folder, NIKL));
    let rows = &book.iter().find(|(name, _)| name == "단어").expect("the sheet of words").1;
    // 열은 차례, 항목, 풀이, 품사, 빈도, 개수(나온 자료의 수)다. 동음이의어는 번호를 떼고 합친다.
    let mut words: HashMap<&str, (f64, f64)> = HashMap::new();
    for row in rows {
        let (Some(word), Some(part)) = (row.text(1), row.text(3)) else { continue };
        let (Some(count), Some(sources)) = (row.number(4), row.number(5)) else { continue };
        if PARTS.contains(part) {
            let known = words.entry(word.trim_end_matches(|c: char| c.is_ascii_digit())).or_default();
            *known = (known.0 + count, known.1.max(sources));
        }
    }
    let mut list = List::new();
    for (word, (count, sources)) in words {
        let hangul = word.chars().all(|c| ('가'..='힣').contains(&c));
        if hangul && word.chars().count() > 1 && count >= LEAST_COUNT && sources >= LEAST_SOURCES {
            put(&mut list, word, (20.0 * count.log10()).round().min(MOST.into()) as u8);
        }
    }
    list
}

fn english(folder: &str) -> List {
    let mut text = String::new();
    GzDecoder::new(&source(folder, AOSP)[..]).read_to_string(&mut text).expect("the list is UTF-8");
    let mut capitals: HashSet<&str> = listed(CAPITALS).collect();
    let mut list = List::new();
    // " word=the,f=222,flags=,originalFreq=222"
    for line in text.lines().filter_map(|line| line.strip_prefix(" word=")) {
        let mut fields = line.split(',');
        let word = fields.next().unwrap_or_default();
        let field = |name: &str| line.split(',').find_map(|field| field.strip_prefix(name)?.strip_prefix('='));
        let f: i32 = field("f").and_then(|f| f.parse().ok()).expect("a frequency");
        let flags = field("flags").unwrap_or_default();
        let level = ((f - LEAST_F).max(0) * i32::from(MOST) / (MOST_F - LEAST_F)) as u8;
        if capitals.remove(word) {
            put(&mut list, word, level);
            continue;
        }
        let odd = ["abbreviation", "offensive", "nonword", "babytalk", "drugs"].iter().any(|flag| flags.contains(flag));
        let marked = field("possibly_offensive").is_some() || field("not_a_word").is_some();
        let plain = word.chars().all(|c| c.is_ascii_lowercase() || c == '\'') && word.len() > 1;
        let owner = word.ends_with("'s") && !SHORTENED.contains(&word);
        if f >= LEAST_F && plain && !odd && !marked && !owner {
            put(&mut list, word, level);
        }
    }
    for word in capitals {
        put(&mut list, word, CAPITAL);
    }
    list
}

/// 글쇠가 같은 낱말은 자주 쓰는 것만 남긴다. 정도가 같으면 소문자로 적은 것을 남긴다.
fn put(list: &mut List, word: &str, level: u8) {
    let form = strokes(word).filter(|_| Text::new(word).is_some()).unwrap_or_else(|| panic!("{word} is too long"));
    let known = list.entry(form).or_insert_with(|| (word.to_owned(), level));
    if (level, word) > (known.1, &known.0) {
        *known = (word.to_owned(), level);
    }
}

fn added() -> impl Iterator<Item = (String, u8)> {
    ADDED.lines().filter(|line| !line.starts_with('#')).flat_map(|line| {
        let mut words = line.split_whitespace();
        let level = words.next().map_or(0, |level| level.parse().expect("a level"));
        words.map(move |word| (word.replace('_', " "), level))
    })
}

fn listed(text: &'static str) -> impl Iterator<Item = &'static str> {
    text.lines().filter(|line| !line.starts_with('#')).flat_map(str::split_whitespace)
}
