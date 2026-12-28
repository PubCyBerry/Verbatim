//! 받아쓰기의 기록과 사용량, 사전, 자주 쓰는 글을 앱 내부 저장소에 저장한다.
//!
//! 기록은 하나가 파일 하나이고, 한 줄에 JSON 값 하나를 적는다. 받아쓰는 도중에는 확정된 구간을 뒤에 덧붙이기만 하므로 길게
//! 받아써도 쓰는 양이 늘지 않고, 앱이 갑자기 끝나도 그때까지의 글이 남는다.

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use verbatim_core::{
    dictionary::Entry,
    moves::Move,
    phrases::{Phrase, without_edge_lines},
    prose,
    record::{Keep, Record, Source, Summary, Usage, outdated, speaker_name},
    speaker::Cast,
    state::{Segment, SegmentState},
};
use verbatim_engine::error;

use crate::prefs::{read, read_kept, replace, save};

const USAGE: &str = "usage.json";
const DICTIONARY: &str = "dictionary.json";
const PHRASES: &str = "phrases.json";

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
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        moves: Vec<Move>,
    },
    Segment(Box<std::borrow::Cow<'a, Segment>>),
}

/// 메모리에 두는 기록. 구간은 파일에만 있다.
struct Kept {
    summary: Summary,
    /// 찾기에 쓰는 소문자 글.
    text: String,
}

pub struct Records {
    /// `usage.json`과 `dictionary.json`, `phrases.json`이 있는 폴더.
    dir: PathBuf,
    /// 기록 파일이 있는 폴더.
    folder: PathBuf,
    kept: BTreeMap<u64, Kept>,
    /// 전사를 마친 구간이 없어 목록에 넣지 않은 파일. 받아쓰는 도중에 앱이 종료되면 남는다.
    unlisted: Vec<u64>,
    /// 지난 실행이 남긴 기록을 아직 읽고 있으면, 그동안 쓰거나 지운 기록. 파일에서 먼저 읽어 둔 것으로 덮지 않는다.
    reading: Option<HashSet<u64>>,
    /// 다 읽으면 찾을 글.
    pub asked: Option<String>,
    /// 마지막에 지운 기록과 마지막으로 말한 시각. 파일은 다음에 다른 기록을 지울 때까지 남겨 둔다.
    trashed: Option<(u64, u64)>,
    pub usage: Vec<Usage>,
    pub dictionary: Vec<Entry>,
    pub phrases: Vec<Phrase>,
}

/// 기록 파일을 나눠 읽는다. 읽는 동안에는 [`Records`]를 잡지 않는다.
pub struct Reader(std::vec::IntoIter<PathBuf>);

/// 한 번에 읽은 것.
#[derive(Default)]
pub struct Part {
    kept: Vec<(u64, Kept)>,
    /// 전사를 마친 구간이 없는 기록.
    empty: Vec<u64>,
    /// 기록이 아닌 파일. 지난 실행이 지웠거나 쓰다가 만 것이다.
    left: Vec<PathBuf>,
}

impl Reader {
    /// 한 번에 읽는 파일의 수.
    const PART: usize = 64;

    pub fn new(folder: &Path) -> Self {
        let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path());
        Self(files.collect::<Vec<_>>().into_iter())
    }
}

impl Iterator for Reader {
    type Item = Part;

    fn next(&mut self) -> Option<Part> {
        if self.0.len() == 0 {
            return None;
        }
        let mut part = Part::default();
        for path in self.0.by_ref().take(Self::PART) {
            if path.extension().is_none_or(|extension| extension != "jsonl") {
                part.left.push(path);
                continue;
            }
            match parse(&path) {
                Some(record) if record.segments.is_empty() => part.empty.push(record.id),
                Some(record) => part.kept.push((record.id, Kept::of(&record))),
                None => {}
            }
        }
        Some(part)
    }
}

impl Kept {
    fn of(record: &Record) -> Self {
        let text = prose::full_text(&record.segments, &Cast::of(&record.segments), |s| speaker_name(&record.names, s));
        Self { summary: record.summary(), text: text.to_lowercase() }
    }
}

impl Records {
    /// 지난 실행이 남긴 기록까지 모두 읽는다.
    #[cfg(test)]
    pub fn open(dir: &Path) -> Self {
        let mut records = Self::start(dir);
        for part in Reader::new(records.folder()) {
            records.put(part);
        }
        records.end_reading();
        records
    }

    /// `dir`은 앱 내부 저장소의 `files` 폴더. 지난 실행이 남긴 기록은 많을 수 있으므로 여기에서 읽지 않는다. [`Reader`]로 읽어
    /// [`Self::put`]으로 넣고 [`Self::end_reading`]을 부른다.
    pub fn start(dir: &Path) -> Self {
        let folder = dir.join("records");
        if let Err(e) = fs::create_dir_all(&folder) {
            error!("Verbatim", "could not create {}: {e}", folder.display());
        }
        Self {
            usage: read(&dir.join(USAGE)).unwrap_or_default(),
            dictionary: read_kept(&dir.join(DICTIONARY)).unwrap_or_default(),
            phrases: read_kept(&dir.join(PHRASES)).unwrap_or_default(),
            dir: dir.to_owned(),
            folder,
            kept: BTreeMap::new(),
            unlisted: Vec::new(),
            reading: Some(HashSet::new()),
            asked: None,
            trashed: None,
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// 지난 실행이 남긴 기록을 아직 읽고 있는지 여부. 그동안에는 목록과 찾은 것이 온전하지 않다.
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// 읽은 것을 넣는다. 읽는 사이에 쓰거나 지운 기록은 넣지 않는다. 모두 지웠으면 `false`이고, 더 읽지 않는다.
    ///
    /// 기록이 아닌 파일은 지난 실행이 남긴 것으로 보고 지운다. 이 폴더에는 [`Records`]를 잡은 채로만 써야 한다.
    pub fn put(&mut self, part: Part) -> bool {
        let Some(changed) = &self.reading else { return false };
        self.kept.extend(part.kept.into_iter().filter(|(id, _)| !changed.contains(id)));
        self.unlisted.extend(part.empty.into_iter().filter(|id| !changed.contains(id)));
        // 이번 실행에서 지운 기록은 되돌릴 수 있다.
        let trash = self.trashed.map(|(id, _)| self.trash(id));
        for path in part.left.into_iter().filter(|path| Some(path) != trash.as_ref()) {
            let _ = fs::remove_file(path);
        }
        true
    }

    pub fn end_reading(&mut self) {
        self.reading = None;
    }

    /// 이 기록의 파일을 이번 실행에서 바꿨다.
    fn change(&mut self, id: u64) {
        self.reading.iter_mut().for_each(|changed| changed.extend([id]));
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
    pub fn append(&mut self, record: &Record, segment: &Segment) -> io::Result<()> {
        let new = if self.path(record.id).exists() { String::new() } else { head(record) };
        self.write_more(record.id, &(new + &line(&Line::Segment(Box::new(std::borrow::Cow::Borrowed(segment))))))
    }

    /// 받아쓰는 도중에 바뀐 머리를 저장한다. 아직 저장한 구간이 없으면 첫 구간과 함께 저장되므로 쓰지 않는다.
    pub fn append_head(&mut self, record: &Record) -> io::Result<()> {
        if !self.path(record.id).exists() {
            return Ok(());
        }
        self.write_more(record.id, &head(record))
    }

    /// 기록 파일의 뒤에 덧붙인다.
    fn write_more(&mut self, id: u64, lines: &str) -> io::Result<()> {
        self.change(id);
        let path = self.path(id);
        let mut text = String::new();
        if path.exists() && !ends_with_newline(&path)? {
            // 앞에서 쓰다가 끊긴 줄에 이어 쓰면 이 구간도 읽을 수 없다.
            text.push('\n');
        }
        text += lines;
        let written =
            File::options().create(true).append(true).open(&path).and_then(|mut f| f.write_all(text.as_bytes()));
        report(&path, written)
    }

    /// 받아쓰기를 마친 기록을 처음부터 다시 쓰고 목록과 사용량에 넣는다. 구간이 없으면 지운다. 쓰지 못하면 목록에 넣지 않는다.
    pub fn save(&mut self, record: &Record) -> io::Result<()> {
        if record.segments.is_empty() {
            self.remove(record.id)?;
        } else {
            self.rewrite(record)?;
        }
        self.add_usage(record)
    }

    /// 기록은 남기지 않고 사용량만 더한다.
    pub fn count(&mut self, record: &Record) -> io::Result<()> {
        self.remove(record.id)?;
        self.add_usage(record)
    }

    fn add_usage(&mut self, record: &Record) -> io::Result<()> {
        let usage = Usage::from(&record.summary());
        self.usage.retain(|u| u.at != record.id && !outdated(u, record.id));
        if usage.audio_ms > 0 {
            self.usage.push(usage);
        }
        save(&self.dir.join(USAGE), &self.usage)
    }

    fn remove(&mut self, id: u64) -> io::Result<()> {
        let path = self.path(id);
        report(&path, remove_if_exists(&path))?;
        self.change(id);
        self.kept.remove(&id);
        Ok(())
    }

    fn rewrite(&mut self, record: &Record) -> io::Result<()> {
        let path = self.path(record.id);
        let mut text = head(record);
        for segment in &record.segments {
            text += &line(&Line::Segment(Box::new(std::borrow::Cow::Borrowed(segment))));
        }
        replace(&path, text.as_bytes(), true)?;
        self.change(record.id);
        self.keep(record);
        Ok(())
    }

    fn keep(&mut self, record: &Record) {
        self.kept.insert(record.id, Kept::of(record));
    }

    /// 화자에게 이름을 붙인 기록을 돌려준다. 목록에 없는 기록이면 `None`.
    pub fn name_speaker(&mut self, id: u64, speaker: i32, name: &str) -> io::Result<Option<Record>> {
        self.edit(id, |record| set_name(&mut record.names, speaker, name))
    }

    /// `edit`로 바꿔 저장한 기록을 돌려준다. 목록에 없는 기록이면 `None`.
    pub fn edit(&mut self, id: u64, edit: impl FnOnce(&mut Record)) -> io::Result<Option<Record>> {
        let Some(mut record) = self.load(id).filter(|_| self.kept.contains_key(&id)) else { return Ok(None) };
        edit(&mut record);
        self.rewrite(&record)?;
        Ok(Some(record))
    }

    /// 되돌릴 수 있게 지운다. 아직 받아쓰고 있어 목록에 없는 기록도 파일이 있으면 지운다. 파일이 있었는지 돌려준다.
    pub fn delete(&mut self, id: u64) -> io::Result<bool> {
        self.empty_trash();
        let path = self.path(id);
        let exists = path.exists();
        if exists {
            report(&path, fs::rename(&path, self.trash(id)))?;
            self.change(id);
            self.trashed = Some((id, self.kept.get(&id).map_or(id, |kept| kept.summary.spoken_at)));
        }
        self.kept.remove(&id);
        Ok(exists)
    }

    fn empty_trash(&mut self) {
        if let Some((old, _)) = self.trashed.take() {
            let _ = fs::remove_file(self.trash(old));
        }
    }

    /// 마지막에 지운 기록을 되돌린다. 되돌릴 것이 없으면 false.
    pub fn restore(&mut self) -> io::Result<bool> {
        let Some((id, _)) = self.trashed else { return Ok(false) };
        report(&self.path(id), fs::rename(self.trash(id), self.path(id)))?;
        self.trashed = None;
        if let Some(record) = self.load(id).filter(|r| !r.segments.is_empty()) {
            self.keep(&record);
        }
        Ok(true)
    }

    /// 두는 기간이 지난 기록을 지운다. 아직 읽고 있으면 다 읽은 뒤에 다시 불러야 한다. `except`는 아직 받아쓰고 있는 기록. 목록에서 지운 것이 있으면 true.
    pub fn expire(&mut self, keep: Keep, now: u64, except: &[u64]) -> bool {
        if self.trashed.is_some_and(|(_, spoken_at)| keep.expired(spoken_at, now)) {
            self.empty_trash();
        }
        if self.is_reading() {
            return false;
        }
        let old = self.kept.values().map(|kept| &kept.summary);
        let old = old.filter(|summary| keep.expired(summary.spoken_at, now) && !except.contains(&summary.id));
        let old: Vec<u64> = old.map(|summary| summary.id).collect();
        for id in &old {
            let _ = fs::remove_file(self.path(*id));
            self.kept.remove(id);
        }
        let expired = |id: &u64| keep.expired(*id, now) && !except.contains(id);
        let unlisted = std::mem::take(&mut self.unlisted);
        self.unlisted =
            unlisted.into_iter().filter(|id| !expired(id) || remove_if_exists(&self.path(*id)).is_err()).collect();
        !old.is_empty()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        let removed = fs::remove_dir_all(&self.folder);
        report(&self.folder, removed.and_then(|()| fs::create_dir_all(&self.folder)))?;
        self.kept.clear();
        self.unlisted.clear();
        self.reading = None;
        self.trashed = None;
        self.usage.clear();
        save(&self.dir.join(USAGE), &self.usage)
    }

    /// 사전에 단어를 넣거나, 원래 `word`였던 단어를 고친다. 이미 있던 다른 항목과 단어가 같아지면 두 항목의 다른 표기를 합친다.
    pub fn save_word(&mut self, word: Option<&str>, mut entry: Entry) -> io::Result<()> {
        if word != Some(entry.word.as_str())
            && let Some(same) = self.dictionary.iter().find(|e| e.word == entry.word)
        {
            for heard in std::mem::replace(&mut entry.heard, same.heard.clone()) {
                if !entry.heard.contains(&heard) {
                    entry.heard.push(heard);
                }
            }
        }
        self.dictionary.retain(|e| Some(e.word.as_str()) != word && e.word != entry.word);
        self.dictionary.insert(0, entry);
        save(&self.dir.join(DICTIONARY), &self.dictionary)
    }

    pub fn delete_word(&mut self, word: &str) -> io::Result<()> {
        self.dictionary.retain(|e| e.word != word);
        save(&self.dir.join(DICTIONARY), &self.dictionary)
    }

    /// 자주 쓰는 글을 넣거나, 부르는 말이 원래 `call`이던 것을 고친다.
    pub fn save_phrase(&mut self, call: Option<&str>, mut phrase: Phrase) -> io::Result<()> {
        phrase.text = without_edge_lines(&phrase.text).to_owned();
        self.phrases.retain(|p| Some(p.call.as_str()) != call && p.call != phrase.call);
        self.phrases.insert(0, phrase);
        save(&self.dir.join(PHRASES), &self.phrases)
    }

    pub fn delete_phrase(&mut self, call: &str) -> io::Result<()> {
        self.phrases.retain(|p| p.call != call);
        save(&self.dir.join(PHRASES), &self.phrases)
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
    line(&Line::Head { id: record.id, source: record.source, names: record.names.clone(), moves: record.moves.clone() })
}

fn line(line: &Line) -> String {
    serde_json::to_string(line).expect("the value has only string keys") + "\n"
}

fn ends_with_newline(path: &Path) -> io::Result<bool> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Ok(true);
    }
    let mut last = [0];
    file.seek(SeekFrom::End(-1))?;
    file.read_exact(&mut last)?;
    Ok(last == *b"\n")
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// 기록에 남길 구간만 읽는다. 결과를 기다리던 구간은 앱이 끝나면 더 채워지지 않는다.
///
/// 쓰는 도중에 끊긴 줄은 버린다. 글자의 중간에서도 끊길 수 있으므로 줄로 나눈 뒤에 해석한다.
pub fn parse(path: &Path) -> Option<Record> {
    let bytes = fs::read(path).ok()?;
    let id = path.file_stem()?.to_str()?.parse().ok()?;
    let mut record = Record { id, ..Record::default() };
    for line in bytes.split(|&byte| byte == b'\n').filter_map(|line| serde_json::from_slice(line).ok()) {
        match line {
            Line::Head { source, names, moves, .. } => {
                (record.source, record.names, record.moves) = (source, names, moves);
            }
            Line::Segment(segment) => match record.segments.iter_mut().rfind(|s| s.id == segment.id) {
                Some(known) => *known = (*segment).into_owned(),
                None => record.segments.push((*segment).into_owned()),
            },
        }
    }
    record.segments.retain(|s| s.state == SegmentState::Done);
    record.segments.iter_mut().for_each(|s| (s.aligning, s.labeling) = (false, false));
    // 받아쓰는 도중에 화자를 바꾸면 머리만 다시 적는다. 앞서 적은 구간에는 바꾸기 전의 화자가 있다.
    record.place_all();
    for said in record.segments.iter_mut().filter_map(|s| s.said.as_mut()) {
        // 고친 자리는 글의 바이트로, 앞에서부터 겹치지 않게 적는다. 그렇지 않은 자리로 글을 자르면 앱이 종료된다.
        let mut end = 0;
        said.edits.retain(|edit| {
            let fits = edit.start >= end && said.text.get(edit.start..edit.end).is_some();
            end = if fits { edit.end } else { end };
            fits
        });
    }
    Some(record)
}

/// 실패했으면 로그를 남긴다. 사용자에게는 부른 쪽이 알린다.
fn report(path: &Path, result: io::Result<()>) -> io::Result<()> {
    result.inspect_err(|e| error!("Verbatim", "could not write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;
    use verbatim_core::{shown::removed_words, state::SegmentState};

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
        let mut records = Records::open(dir.path());
        let mut append = |head: &Record, segment: Segment| records.append(head, &segment).unwrap();
        let head = Record { id: 100, source: Source::Keyboard, ..Record::default() };
        append(&head, segment(0, "하나"));
        append(&head, segment(1, "두"));
        // 나중에 바뀐 구간은 뒤의 줄이 맞다.
        append(&head, segment(1, "둘"));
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
    fn edits_that_do_not_fit_the_text_are_left_out() {
        // 글자의 가운데, 글의 뒤, 앞뒤가 바뀐 자리, 겹치는 자리, 차례가 바뀐 자리다.
        for (edits, left) in [
            (vec![(0, 3), (5, 8)], 1),
            (vec![(0, 3), (4, 90)], 1),
            (vec![(0, 3), (8, 4)], 1),
            (vec![(0, 7), (4, 8)], 1),
            (vec![(4, 8), (0, 3)], 1),
            (vec![(0, 3), (4, 8)], 2),
        ] {
            let dir = tempdir().unwrap();
            let folder = dir.path().join("records");
            fs::create_dir_all(&folder).unwrap();
            let edits: Vec<_> = edits
                .into_iter()
                .map(|(start, end)| format!(r#"{{"start":{start},"end":{end},"text":"","kind":"filler"}}"#))
                .collect();
            let saved = format!(
                r#"{{"segment":{{"id":0,"state":"done","text":"내일","said":{{"text":"음 어 내일","edits":[{}]}}}}}}"#,
                edits.join(",")
            );
            fs::write(folder.join("100.jsonl"), saved).unwrap();
            let mut segment = Records::open(dir.path()).load(100).unwrap().segments.remove(0);
            assert_eq!(segment.said.as_ref().unwrap().edits.len(), left, "{edits:?}");
            // 뺀 말을 보이고, 말한 그대로 바꿨다가 되돌려도 종료되지 않는다.
            removed_words(&segment);
            segment.use_said(true);
            segment.use_said(false);
        }
    }

    #[test]
    fn a_line_cut_inside_a_letter_does_not_hide_the_others() {
        let dir = tempdir().unwrap();
        let head = Record { id: 100, source: Source::Keyboard, ..Record::default() };
        let mut records = Records::open(dir.path());
        records.append(&head, &segment(0, "하나")).unwrap();
        records.append(&head, &segment(1, "둘")).unwrap();
        // 저장 공간이 모자라 "둘"의 첫 바이트까지만 쓴 파일.
        let path = dir.path().join("records/100.jsonl");
        let mut bytes = fs::read(&path).unwrap();
        let letter = bytes.windows(3).rposition(|bytes| bytes == "둘".as_bytes()).unwrap();
        bytes.truncate(letter + 1);
        fs::write(&path, bytes).unwrap();
        assert_eq!(Records::open(dir.path()).summaries()[0].preview, "하나");

        // 끊긴 줄 뒤에 덧붙인 구간도 읽는다.
        records.append(&head, &segment(2, "셋")).unwrap();
        assert_eq!(Records::open(dir.path()).summaries()[0].preview, "하나 셋");
    }

    #[test]
    fn segments_that_were_never_finished_are_left_out() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let (noise, talk) = (Record { id: 1, ..Record::default() }, Record { id: 2, ..Record::default() });
        records.append(&noise, &Segment { state: SegmentState::Empty, ..Segment::default() }).unwrap();
        records.append(&talk, &Segment { labeling: true, aligning: true, ..segment(0, "글") }).unwrap();
        let records = Records::open(dir.path());
        assert_eq!(ids(&records), [2]);
        assert_eq!(records.load(2).unwrap().segments, [segment(0, "글")]);
    }

    #[test]
    fn a_file_without_finished_segments_expires_too() {
        let dir = tempdir().unwrap();
        let append = |id| {
            let head = Record { id, ..Record::default() };
            let empty = Segment { state: SegmentState::Empty, ..Segment::default() };
            Records::open(dir.path()).append(&head, &empty).unwrap();
        };
        let day = 24 * 60 * 60 * 1000;
        [day, 2 * day, 9 * day].into_iter().for_each(append);
        let mut records = Records::open(dir.path());
        assert!(records.summaries().is_empty());
        let left = || {
            let files = fs::read_dir(dir.path().join("records")).unwrap();
            let mut names: Vec<_> = files.map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            names.sort_by_key(|name| (name.len(), name.clone()));
            names
        };
        let names = |ids: &[u64]| ids.iter().map(|id| format!("{id}.jsonl")).collect::<Vec<_>>();
        records.expire(Keep::Forever, 10 * day, &[]);
        assert_eq!(left(), names(&[day, 2 * day, 9 * day]));
        // 받아쓰고 있는 기록과 기간이 남은 기록은 둔다. 목록은 달라지지 않는다.
        assert!(!records.expire(Keep::Week, 10 * day, &[2 * day]));
        assert_eq!(left(), names(&[2 * day, 9 * day]));
        records.expire(Keep::Never, 10 * day, &[]);
        assert!(left().is_empty());
    }

    #[test]
    fn a_record_that_cannot_be_written_is_not_listed() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let blocked = dir.path().join("records/1.tmp");
        fs::create_dir(&blocked).unwrap();
        assert!(records.save(&record(1, &["글"])).is_err() && ids(&records).is_empty());
        fs::remove_dir(&blocked).unwrap();
        records.save(&record(1, &["글"])).unwrap();
        assert_eq!(ids(&records), [1]);
    }

    #[test]
    fn a_record_keeps_its_old_text_when_the_new_one_cannot_be_written() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&record(1, &["하나"])).unwrap();
        fs::create_dir(dir.path().join("records/1.tmp")).unwrap();
        assert!(records.save(&record(1, &["하나", "둘"])).is_err());
        assert_eq!(records.load(1).unwrap().segments, [segment(0, "하나")]);
        assert_eq!(records.summaries()[0].preview, "하나");
    }

    #[test]
    fn a_record_that_cannot_be_removed_stays_listed() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&record(1, &["글"])).unwrap();
        // 파일의 자리에 폴더가 있으면 지울 수 없고, 폴더의 자리에 파일이 있으면 비울 수 없다.
        let (path, folder) = (dir.path().join("records/1.jsonl"), dir.path().join("records"));
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(records.save(&record(1, &[])).is_err());
        assert_eq!(ids(&records), [1]);
        fs::rename(&folder, dir.path().join("other")).unwrap();
        fs::write(&folder, "").unwrap();
        assert!(records.clear().is_err());
        assert_eq!((ids(&records), records.usage.len()), (vec![1], 1));
    }

    #[test]
    fn a_deleted_record_waits_until_it_can_be_restored() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let day = 24 * 60 * 60 * 1000;
        records.save(&record(9 * day, &["글"])).unwrap();
        records.delete(9 * day).unwrap();
        // 기간이 남았으면 되돌릴 수 있게 둔다.
        records.expire(Keep::Week, 10 * day, &[]);
        // 되돌리지 못했으면 다시 되돌릴 수 있다.
        let path = records.path(9 * day);
        fs::create_dir(&path).unwrap();
        assert!(records.restore().is_err() && ids(&records).is_empty());
        fs::remove_dir(&path).unwrap();
        records.restore().unwrap();
        assert_eq!(ids(&records), [9 * day]);
        assert_eq!(records.load(9 * day).unwrap().segments, [segment(0, "글")]);
    }

    #[test]
    fn a_record_being_written_is_not_changed_from_the_list() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let head = Record { id: 1, ..Record::default() };
        records.append(&head, &segment(0, "하나")).unwrap();
        // 받아쓰는 도중의 파일이다. 여기에서 다시 쓰면 목록에 미리 나온다.
        assert!(records.name_speaker(1, 1, "민지").unwrap().is_none());
        assert!(ids(&records).is_empty() && records.load(1).unwrap().names.is_empty());
    }

    #[test]
    fn usage_stays_when_records_are_deleted_or_not_kept() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&record(1, &["하나"])).unwrap();
        records.save(&record(1, &["하나", "둘"])).unwrap();
        records.count(&record(2, &["셋"])).unwrap();
        assert_eq!(ids(&records), [1]);
        records.delete(1).unwrap();
        let records = Records::open(dir.path());
        assert!(records.summaries().is_empty());
        assert_eq!(records.usage.iter().map(|u| (u.at, u.audio_ms)).collect::<Vec<_>>(), [(1, 2000), (2, 1000)]);
    }

    #[test]
    fn the_last_deleted_record_can_be_restored() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        for id in 1..=3 {
            records.save(&record(id, &["글"])).unwrap();
        }
        records.delete(1).unwrap();
        records.delete(2).unwrap();
        records.restore().unwrap();
        records.restore().unwrap();
        assert_eq!(ids(&records), [3, 2]);
        // 되돌리지 않은 기록의 파일은 남지 않는다.
        records.delete(3).unwrap();
        drop(records);
        assert_eq!(ids(&Records::open(dir.path())), [2]);
        assert_eq!(fs::read_dir(dir.path().join("records")).unwrap().count(), 1);
    }

    #[test]
    fn old_records_are_removed_and_text_is_searched() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let day = 24 * 60 * 60 * 1000;
        records.save(&record(day, &["회의는 세 시"])).unwrap();
        records.save(&record(9 * day, &["Hexagon NPU"])).unwrap();
        assert_eq!(
            (records.search("hexagon"), records.search("회의"), records.search("없음")),
            (vec![9 * day], vec![day], vec![])
        );
        assert!(!records.expire(Keep::Forever, 10 * day, &[]));
        assert!(!records.expire(Keep::Week, 10 * day, &[day]));
        assert!(records.expire(Keep::Week, 10 * day, &[]));
        assert_eq!(ids(&records), [9 * day]);
        // 되돌릴 수 있게 남겨 둔 파일도 기간이 지나면 지운다.
        records.delete(9 * day).unwrap();
        assert!(!records.expire(Keep::Never, 10 * day, &[]));
        assert_eq!(fs::read_dir(dir.path().join("records")).unwrap().count(), 0);
        records.clear().unwrap();
        assert!(records.usage.is_empty() && Records::open(dir.path()).summaries().is_empty());
    }

    #[test]
    fn phrases_are_added_changed_and_deleted() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let phrase = |call: &str, text: &str| Phrase { call: call.to_owned(), text: text.to_owned() };
        let lines = "  가온로 1\n\n  2층";
        records.save_phrase(None, phrase("집 주소", "예전 주소")).unwrap();
        records.save_phrase(None, phrase("인사", "안녕하세요")).unwrap();
        records.save_phrase(Some("집 주소"), phrase("우리 집", &format!("\n{lines}\n\n"))).unwrap();
        // 처음과 끝의 빈 줄은 뗀다. 다시 열어도 줄바꿈과 공백까지 남는다.
        let mut records = Records::open(dir.path());
        assert!(records.phrases == [phrase("우리 집", lines), phrase("인사", "안녕하세요")]);
        records.delete_phrase("우리 집").unwrap();
        assert!(Records::open(dir.path()).phrases == [phrase("인사", "안녕하세요")]);
    }

    #[test]
    fn a_word_put_in_again_keeps_its_other_spellings() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let entry = |word: &str, heard: &[&str]| Entry {
            word: word.to_owned(),
            heard: heard.iter().map(|&heard| heard.to_owned()).collect(),
        };
        records.save_word(None, entry("Hexagon", &["헥사곤"])).unwrap();
        records.save_word(None, entry("Hexagon", &["핵사곤", "헥사곤", "핵사곤"])).unwrap();
        assert_eq!(records.dictionary, [entry("Hexagon", &["헥사곤", "핵사곤"])]);
        // 다른 단어의 이름을 이미 있는 단어로 바꿔도 같다.
        records.save_word(None, entry("Hexagone", &["엑사곤"])).unwrap();
        records.save_word(Some("Hexagone"), entry("Hexagon", &["엑사곤"])).unwrap();
        assert_eq!(records.dictionary, [entry("Hexagon", &["헥사곤", "핵사곤", "엑사곤"])]);
        // 그 단어를 열어 고칠 때는 뺀 표기가 되살아나지 않는다.
        records.save_word(Some("Hexagon"), entry("Hexagon", &["헥사곤"])).unwrap();
        assert_eq!(records.dictionary, [entry("Hexagon", &["헥사곤"])]);
        assert_eq!(Records::open(dir.path()).dictionary, records.dictionary);
    }

    #[test]
    fn speakers_and_words_can_be_renamed() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&record(1, &["글"])).unwrap();
        let mut names = |name| records.name_speaker(1, 2, name).unwrap().unwrap().names;
        assert_eq!(names(" 민지 "), [(2, "민지".to_owned())]);
        assert!(names("").is_empty());

        let entry = |word: &str| Entry { word: word.to_owned(), heard: Vec::new() };
        records.save_word(None, entry("하나")).unwrap();
        records.save_word(None, entry("둘")).unwrap();
        records.save_word(Some("하나"), entry("셋")).unwrap();
        records.save_word(None, entry("둘")).unwrap();
        let words = |records: &Records| records.dictionary.iter().map(|e| e.word.clone()).collect::<Vec<_>>();
        assert_eq!(words(&records), ["둘", "셋"]);
        records.delete_word("둘").unwrap();
        assert_eq!(words(&Records::open(dir.path())), ["셋"]);
    }

    /// 파일을 읽는 사이에 저장하고 지우고 되돌린다. 일이 어느 때 끼어들어도 마지막에 한 일대로 남고, 다시 켜도 같다.
    #[test]
    fn nothing_done_while_reading_is_lost_or_brought_back() {
        const DAY: u64 = 24 * 60 * 60 * 1000;
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Act {
            Write,
            Save,
            Delete,
            Restore,
            Clear,
            Expire,
        }
        use Act::*;
        let acts = [Write, Save, Delete, Restore, Clear, Expire];
        // 하는 일 세 가지와, 읽은 것을 넣는 때. 앞의 수만큼 한 뒤에 읽고, 다시 그만큼 한 뒤에 넣는다.
        let orders = (0..6 * 6 * 6).map(|at| [at / 36, at / 6 % 6, at % 6].map(|at: usize| acts[at]));
        for order in orders {
            for (listed, parsed, put) in
                (0..=3).flat_map(|a| (a..=3).flat_map(move |b| (b..=3).map(move |c| (a, b, c))))
            {
                let name = format!("{order:?} listed={listed} parsed={parsed} put={put}");
                let dir = tempdir().unwrap();
                let mut before = Records::open(dir.path());
                before.save(&record(9 * DAY, &["옛글"])).unwrap();
                before.save(&record(DAY, &["오래된 글"])).unwrap();
                before.save(&record(8 * DAY, &["지난번에 지운 글"])).unwrap();
                before.delete(8 * DAY).unwrap();
                fs::write(dir.path().join("records/7.tmp"), "쓰다가 만 글").unwrap();

                let mut records = Records::start(dir.path());
                let (mut reader, mut part) = (None, None);
                // 옛 기록과 지금 받아쓰는 기록이 있어야 하는 모습. 지운 것은 되돌릴 수 있다.
                let (mut old, mut new, mut trash) = (Some("옛글"), None, None);
                let (mut saved, mut cleared, mut expires) = (None, false, false);
                for step in 0..=3 {
                    if step == listed {
                        reader = Some(Reader::new(records.folder()));
                    }
                    if step == parsed {
                        part = reader.as_mut().unwrap().next();
                    }
                    if step == put
                        && let Some(part) = part.take()
                    {
                        records.put(part);
                    }
                    let Some(act) = order.get(step) else { break };
                    match act {
                        Write => {
                            records.append(&record(10 * DAY, &["새"]), &segment(0, "새")).unwrap();
                            new = Some("새");
                        }
                        Save => {
                            records.save(&record(10 * DAY, &["새글"])).unwrap();
                            (new, saved) = (Some("새글"), Some("새글"));
                        }
                        Delete => {
                            let exists = records.delete(9 * DAY).unwrap();
                            assert_eq!(exists, old.is_some(), "{name}");
                            trash = old.take();
                        }
                        Restore => {
                            assert_eq!(records.restore().unwrap(), trash.is_some(), "{name}");
                            old = trash.take().or(old);
                        }
                        Clear => {
                            records.clear().unwrap();
                            (old, new, saved, trash, cleared) = (None, None, None, None, true);
                        }
                        Expire => {
                            records.expire(Keep::Week, 10 * DAY, &[]);
                            expires = true;
                        }
                    }
                }
                records.end_reading();
                if expires {
                    records.expire(Keep::Week, 10 * DAY, &[10 * DAY]);
                }
                let oldest = (!cleared && !expires).then_some("오래된 글");
                let expected = |new: Option<&str>| {
                    let all = [new, old, oldest];
                    all.into_iter().flatten().map(str::to_owned).collect::<Vec<_>>()
                };
                let previews =
                    |records: &Records| records.summaries().into_iter().map(|s| s.preview).collect::<Vec<_>>();
                // 받아쓰는 도중의 기록은 마친 만큼만 목록에 있다.
                assert_eq!(previews(&records), expected(saved), "{name}");
                assert_eq!(records.trash(9 * DAY).exists(), trash.is_some(), "{name}");
                let files = fs::read_dir(records.folder()).unwrap().count();
                assert_eq!(files, expected(new).len() + usize::from(trash.is_some()), "{name}");
                assert_eq!(previews(&Records::open(dir.path())), expected(new), "{name}");
            }
        }
    }
}
