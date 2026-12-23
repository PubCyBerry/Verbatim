//! 받아쓰기의 기록과 사용량, 사전을 앱 내부 저장소에 저장한다.
//!
//! 기록은 하나가 파일 하나이고, 한 줄에 JSON 값 하나를 적는다. 받아쓰는 도중에는 확정된 구간을 뒤에 덧붙이기만 하므로 길게
//! 받아써도 쓰는 양이 늘지 않고, 앱이 갑자기 끝나도 그때까지의 글이 남는다.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use verbatim_core::{
    dictionary::Entry,
    prose,
    record::{Keep, Record, Source, Summary, Usage, outdated, speaker_name},
    speaker::Cast,
    state::Segment,
};
use verbatim_engine::error;

use crate::prefs::{read, write};

const USAGE: &str = "usage.json";
const DICTIONARY: &str = "dictionary.json";

/// 기록 파일의 한 줄. 같은 것이 여러 번 나오면 뒤의 것이 맞다.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Line<'a> {
    Head {
        id: u64,
        #[serde(default)]
        source: Source,
        #[serde(default)]
        names: Vec<(i32, String)>,
    },
    Segment(std::borrow::Cow<'a, Segment>),
}

/// 메모리에 두는 기록. 구간은 파일에만 있다.
struct Kept {
    summary: Summary,
    /// 찾기에 쓰는 소문자 글.
    text: String,
}

pub struct Records {
    /// `usage.json`과 `dictionary.json`이 있는 폴더.
    dir: PathBuf,
    /// 기록 파일이 있는 폴더.
    folder: PathBuf,
    kept: BTreeMap<u64, Kept>,
    /// 마지막에 지운 기록. 파일은 다음에 다른 기록을 지울 때까지 남겨 둔다.
    trashed: Option<u64>,
    pub usage: Vec<Usage>,
    pub dictionary: Vec<Entry>,
}

impl Records {
    /// `dir`은 앱 내부 저장소의 `files` 폴더.
    pub fn open(dir: &Path) -> Self {
        let folder = dir.join("records");
        if let Err(e) = fs::create_dir_all(&folder) {
            error!("Verbatim", "could not create {}: {e}", folder.display());
        }
        let mut records = Self {
            usage: read(&dir.join(USAGE)).unwrap_or_default(),
            dictionary: read(&dir.join(DICTIONARY)).unwrap_or_default(),
            dir: dir.to_owned(),
            folder,
            kept: BTreeMap::new(),
            trashed: None,
        };
        for file in fs::read_dir(&records.folder).into_iter().flatten().flatten() {
            let path = file.path();
            match path.extension().and_then(|e| e.to_str()) {
                Some("jsonl") => {
                    if let Some(record) = parse(&path).filter(|r| !r.segments.is_empty()) {
                        records.keep(&record);
                    }
                }
                // 지난 실행에서 지운 기록.
                _ => drop(fs::remove_file(path)),
            }
        }
        records
    }

    /// 새것부터 차례로.
    pub fn summaries(&self) -> Vec<Summary> {
        self.kept.values().rev().map(|kept| kept.summary.clone()).collect()
    }

    pub fn load(&self, id: u64) -> Option<Record> {
        parse(&self.path(id))
    }

    /// 글에 `query`가 들어 있는 기록. 새것부터 차례로.
    pub fn search(&self, query: &str) -> Vec<u64> {
        let query = query.trim().to_lowercase();
        self.kept.iter().rev().filter(|(_, kept)| kept.text.contains(&query)).map(|(&id, _)| id).collect()
    }

    /// 확정되었거나 그 뒤에 바뀐 구간을 저장한다. 처음 부르면 기록이 생긴다.
    pub fn append(&self, record: &Record, segment: &Segment) {
        let path = self.path(record.id);
        let mut text = String::new();
        if !path.exists() {
            text += &head(record);
        }
        text += &line(&Line::Segment(std::borrow::Cow::Borrowed(segment)));
        let written =
            File::options().create(true).append(true).open(&path).and_then(|mut f| f.write_all(text.as_bytes()));
        report(&path, written);
    }

    /// 받아쓰기를 마친 기록을 처음부터 다시 쓰고 목록과 사용량에 넣는다. 구간이 없으면 지운다.
    pub fn save(&mut self, record: &Record) {
        let path = self.path(record.id);
        if record.segments.is_empty() {
            let _ = fs::remove_file(&path);
            self.kept.remove(&record.id);
        } else {
            self.rewrite(record);
        }
        let usage = Usage::from(&record.summary());
        self.usage.retain(|u| u.at != record.id && !outdated(u, record.id));
        if usage.audio_ms > 0 {
            self.usage.push(usage);
        }
        write(&self.dir.join(USAGE), &self.usage);
    }

    /// 기록은 남기지 않고 사용량만 더한다.
    pub fn count(&mut self, record: &Record) {
        self.save(record);
        let _ = fs::remove_file(self.path(record.id));
        self.kept.remove(&record.id);
    }

    fn rewrite(&mut self, record: &Record) {
        let path = self.path(record.id);
        let mut text = head(record);
        for segment in &record.segments {
            text += &line(&Line::Segment(std::borrow::Cow::Borrowed(segment)));
        }
        let new = path.with_extension("tmp");
        report(&path, fs::write(&new, text).and_then(|()| fs::rename(&new, &path)));
        self.keep(record);
    }

    fn keep(&mut self, record: &Record) {
        let text = prose::full_text(&record.segments, &Cast::of(&record.segments), |s| speaker_name(&record.names, s));
        self.kept.insert(record.id, Kept { summary: record.summary(), text: text.to_lowercase() });
    }

    /// 화자에게 이름을 붙인 기록을 돌려준다.
    pub fn name_speaker(&mut self, id: u64, speaker: i32, name: &str) -> Option<Record> {
        let mut record = self.load(id)?;
        set_name(&mut record.names, speaker, name);
        self.rewrite(&record);
        Some(record)
    }

    pub fn delete(&mut self, id: u64) {
        if self.kept.remove(&id).is_none() {
            return;
        }
        if let Some(old) = self.trashed.replace(id) {
            let _ = fs::remove_file(self.trash(old));
        }
        report(&self.path(id), fs::rename(self.path(id), self.trash(id)));
    }

    /// 마지막에 지운 기록을 되돌린다.
    pub fn restore(&mut self) {
        let Some(id) = self.trashed.take() else { return };
        report(&self.path(id), fs::rename(self.trash(id), self.path(id)));
        if let Some(record) = self.load(id) {
            self.keep(&record);
        }
    }

    /// 두는 기간이 지난 기록을 지운다. `except`는 지금 받아쓰고 있는 기록. 지운 것이 있으면 true.
    pub fn expire(&mut self, keep: Keep, now: u64, except: Option<u64>) -> bool {
        let old: Vec<u64> =
            self.kept.keys().copied().filter(|&id| keep.expired(id, now) && Some(id) != except).collect();
        for id in &old {
            let _ = fs::remove_file(self.path(*id));
            self.kept.remove(id);
        }
        !old.is_empty()
    }

    pub fn clear(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
        report(&self.folder, fs::create_dir_all(&self.folder));
        self.kept.clear();
        self.trashed = None;
        self.usage.clear();
        write(&self.dir.join(USAGE), &self.usage);
    }

    /// 사전에 단어를 넣거나, 원래 `word`였던 단어를 고친다.
    pub fn save_word(&mut self, word: Option<&str>, entry: Entry) {
        self.dictionary.retain(|e| Some(e.word.as_str()) != word && e.word != entry.word);
        self.dictionary.insert(0, entry);
        write(&self.dir.join(DICTIONARY), &self.dictionary);
    }

    pub fn delete_word(&mut self, word: &str) {
        self.dictionary.retain(|e| e.word != word);
        write(&self.dir.join(DICTIONARY), &self.dictionary);
    }

    fn path(&self, id: u64) -> PathBuf {
        self.folder.join(format!("{id}.jsonl"))
    }

    fn trash(&self, id: u64) -> PathBuf {
        self.folder.join(format!("{id}.trash"))
    }
}

/// 이름이 비어 있으면 붙인 이름을 지운다.
pub fn set_name(names: &mut Vec<(i32, String)>, speaker: i32, name: &str) {
    names.retain(|(number, _)| *number != speaker);
    if !name.trim().is_empty() {
        names.push((speaker, name.trim().to_owned()));
    }
}

fn head(record: &Record) -> String {
    line(&Line::Head { id: record.id, source: record.source, names: record.names.clone() })
}

fn line(line: &Line) -> String {
    serde_json::to_string(line).expect("the value has only string keys") + "\n"
}

/// 쓰는 도중에 끊긴 마지막 줄은 버린다.
fn parse(path: &Path) -> Option<Record> {
    let text = fs::read_to_string(path).ok()?;
    let mut record = Record::default();
    for line in text.lines().filter_map(|line| serde_json::from_str(line).ok()) {
        match line {
            Line::Head { id, source, names } => (record.id, record.source, record.names) = (id, source, names),
            Line::Segment(segment) => match record.segments.iter_mut().rfind(|s| s.id == segment.id) {
                Some(known) => *known = segment.into_owned(),
                None => record.segments.push(segment.into_owned()),
            },
        }
    }
    (record.id > 0).then_some(record)
}

fn report(path: &Path, result: io::Result<()>) {
    if let Err(e) = result {
        error!("Verbatim", "could not write {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;
    use verbatim_core::state::SegmentState;

    use super::*;

    fn segment(id: i32, text: &str) -> Segment {
        Segment { id, state: SegmentState::Done, text: text.to_owned(), audio_ms: 1000, ..Segment::default() }
    }

    fn record(id: u64, texts: &[&str]) -> Record {
        let segments = texts.iter().enumerate().map(|(i, text)| segment(i as i32, text)).collect();
        Record { id, segments, ..Record::default() }
    }

    fn ids(records: &Records) -> Vec<u64> {
        records.summaries().iter().map(|s| s.id).collect()
    }

    #[test]
    fn a_record_survives_even_if_the_app_ends_while_writing() {
        let dir = tempdir().unwrap();
        let records = Records::open(dir.path());
        let head = Record { id: 100, source: Source::Keyboard, ..Record::default() };
        records.append(&head, &segment(0, "하나"));
        records.append(&head, &segment(1, "두"));
        // 나중에 바뀐 구간은 뒤의 줄이 맞다.
        records.append(&head, &segment(1, "둘"));
        let path = dir.path().join("records/100.jsonl");
        let text = fs::read_to_string(&path).unwrap() + "{\"segment\":{\"id\":2,";
        fs::write(&path, text).unwrap();

        let records = Records::open(dir.path());
        assert_eq!(records.summaries()[0].preview, "하나 둘");
        assert_eq!((records.summaries()[0].source, records.load(100).unwrap().segments.len()), (Source::Keyboard, 2));
    }

    #[test]
    fn a_saved_file_is_read_even_if_its_fields_differ() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("records");
        fs::create_dir_all(&folder).unwrap();
        let saved = r#"{"head":{"id":100,"source":"keyboard","names":[[2,"민지"]]}}
{"segment":{"id":0,"state":"done","text":"하나","audio_ms":900,"wall_ms":40,"note":null,"started_at":100,"words":[{"text":"하나","start_ms":0,"end_ms":300}],"aligning":false,"turns":[{"speaker":1,"start_ms":0,"end_ms":800}],"labeling":false}}
"#;
        fs::write(folder.join("100.jsonl"), saved).unwrap();
        let other = r#"{"head":{"id":200,"new":1}}
{"segment":{"id":0,"state":"done","text":"둘","new":1}}
"#;
        fs::write(folder.join("200.jsonl"), other).unwrap();

        let records = Records::open(dir.path());
        let previews: Vec<_> = records.summaries().into_iter().map(|s| (s.preview, s.source)).collect();
        assert_eq!(previews, [("둘".to_owned(), Source::App), ("하나".to_owned(), Source::Keyboard)]);
        let record = records.load(100).unwrap();
        assert_eq!((record.names.len(), record.segments[0].words.len(), record.segments[0].turns.len()), (1, 1, 1));
    }

    #[test]
    fn usage_stays_when_records_are_deleted_or_not_kept() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&record(1, &["하나"]));
        records.save(&record(1, &["하나", "둘"]));
        records.count(&record(2, &["셋"]));
        assert_eq!(ids(&records), [1]);
        records.delete(1);
        let records = Records::open(dir.path());
        assert!(records.summaries().is_empty());
        assert_eq!(records.usage.iter().map(|u| (u.at, u.audio_ms)).collect::<Vec<_>>(), [(1, 2000), (2, 1000)]);
    }

    #[test]
    fn the_last_deleted_record_can_be_restored() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        for id in 1..=3 {
            records.save(&record(id, &["글"]));
        }
        records.delete(1);
        records.delete(2);
        records.restore();
        records.restore();
        assert_eq!(ids(&records), [3, 2]);
        // 되돌리지 않은 기록의 파일은 남지 않는다.
        records.delete(3);
        drop(records);
        assert_eq!(ids(&Records::open(dir.path())), [2]);
        assert_eq!(fs::read_dir(dir.path().join("records")).unwrap().count(), 1);
    }

    #[test]
    fn old_records_are_removed_and_text_is_searched() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let day = 24 * 60 * 60 * 1000;
        records.save(&record(day, &["회의는 세 시"]));
        records.save(&record(9 * day, &["Hexagon NPU"]));
        assert_eq!(
            (records.search("hexagon"), records.search("회의"), records.search("없음")),
            (vec![9 * day], vec![day], vec![])
        );
        assert!(!records.expire(Keep::Forever, 10 * day, None));
        assert!(!records.expire(Keep::Week, 10 * day, Some(day)));
        assert!(records.expire(Keep::Week, 10 * day, None));
        assert_eq!(ids(&records), [9 * day]);
        records.clear();
        assert!(records.usage.is_empty() && Records::open(dir.path()).summaries().is_empty());
    }

    #[test]
    fn speakers_and_words_can_be_renamed() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&record(1, &["글"]));
        assert_eq!(records.name_speaker(1, 2, " 민지 ").unwrap().names, [(2, "민지".to_owned())]);
        assert!(records.name_speaker(1, 2, "").unwrap().names.is_empty());

        let entry = |word: &str| Entry { word: word.to_owned(), heard: Vec::new() };
        records.save_word(None, entry("하나"));
        records.save_word(None, entry("둘"));
        records.save_word(Some("하나"), entry("셋"));
        records.save_word(None, entry("둘"));
        let words = |records: &Records| records.dictionary.iter().map(|e| e.word.clone()).collect::<Vec<_>>();
        assert_eq!(words(&records), ["둘", "셋"]);
        records.delete_word("둘");
        assert_eq!(words(&Records::open(dir.path())), ["셋"]);
    }
}
