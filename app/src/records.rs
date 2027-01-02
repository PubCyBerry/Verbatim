//! 받아쓰기의 기록과 사용량, 사전, 자주 쓰는 글을 앱 내부 저장소에 저장한다.
//!
//! 기록은 하나가 파일 하나이고, 한 줄에 JSON 값 하나를 적는다. 받아쓰는 도중에는 확정된 구간을 뒤에 덧붙이기만 하므로 길게
//! 받아써도 쓰는 양이 늘지 않고, 앱이 갑자기 끝나도 그때까지의 글이 남는다.
//!
//! 말한 소리는 `audio` 폴더에 기록마다 폴더를 하나씩 두고 저장한다. 같은 번호의 기록이 목록에 있거나, 그 기록을 받아쓰는 중이거나, 방금
//! 지워 되돌릴 수 있을 때만 있다. 글과 소리를 함께 지울 때는 소리부터 지우고, 지우지 못하면 글을 남긴다. 글이 목록에 있어야 사용자가 다시
//! 지울 수 있다. 소리가 있는지는 파일로만 판단하고 기록 파일에 적지 않는다.
//!
//! 말소리가 없던 소리는 받아쓰기가 끝날 때 지운다. 글이 하나도 없는 채로 앱이 끝났거나 받아쓰지 못했으면 소리만 있는 기록으로 목록에 둔다.
//!
//! 녹음을 다시 받아쓴 기록은 앞의 기록과 소리를 함께 쓴다. Android는 앱이 hard link를 만들지 못하게 하므로, 파일은 한 기록의 폴더에 두고 함께
//! 쓰는 기록에는 표식만 둔다. 파일을 가진 기록을 지울 때는 함께 쓰는 다른 기록의 폴더로 먼저 옮긴다.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{self, Read as _, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use verbatim_core::{
    audio::SAMPLE_RATE,
    catalog::Model,
    dictionary::Entry,
    divide::Divided,
    import::Origin,
    moves::Move,
    phrases::{Phrase, without_edge_lines},
    prose,
    record::{Keep, Record, Source, Summary, Usage, outdated, speaker_name},
    say::{self, Locale, within},
    speaker::Cast,
    state::{Said, Segment, SegmentState},
    trim::Rest,
};
use verbatim_engine::error;

use self::unknown::Lines;
use crate::{
    prefs::{read, read_kept, replace, save},
    tape,
};

mod unknown;

const USAGE: &str = "usage.json";
const DICTIONARY: &str = "dictionary.json";
const PHRASES: &str = "phrases.json";

/// 기록의 소리 폴더에 있는 녹음 파일의 이름.
const TAPE: &str = "1.wav";

/// 소리를 다른 기록과 함께 쓰는 기록의 소리 폴더에 있는 표식. 함께 쓰는 기록끼리 같은 번호를 적는다. 녹음 파일은 그 가운데 한 폴더에만 있다.
const SHARED: &str = "shared";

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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        own: Option<i32>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        moves: Vec<Move>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        apart: Vec<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<Box<Origin>>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "verbatim_core::settings::model_or_none"
        )]
        model: Option<Model>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ended: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        divided: Option<Box<Divided>>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        undivided: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owed: Option<u8>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        guessed: Vec<(i32, String)>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unguessed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        talk: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rest: Option<Box<Rest>>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        untaped: bool,
    },
    Segment(Box<std::borrow::Cow<'a, Segment>>),
}

/// 메모리에 두는 기록. 구간은 파일에만 있다.
struct Kept {
    summary: Summary,
    /// 찾기에 쓰는 소문자 글.
    text: String,
    sound: Sound,
    /// [`Record::owed`]와 같다.
    owed: Option<u8>,
    /// 이름을 붙였지만 아직 그 목소리에서 배운 적이 없는지 여부.
    unheard: bool,
    /// [`Record::talk`]와 같다.
    talk: Option<u64>,
}

/// 기록에 글이 있는지, 없으면 녹음을 받아써 보았는지.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sound {
    Written,
    /// 글이 없고 아직 받아써 보지 않았다.
    Waiting,
    /// 받아써 보았지만 글이 없거나, 받아쓰는 도중에 앱이 끝났다.
    Tried,
}

pub struct Records {
    /// `usage.json`과 `dictionary.json`, `phrases.json`이 있는 폴더.
    dir: PathBuf,
    /// 기록 파일이 있는 폴더.
    folder: PathBuf,
    /// 기록마다 소리의 폴더가 있는 폴더.
    sounds: PathBuf,
    kept: BTreeMap<u64, Kept>,
    /// 전사를 마친 구간이 없어 목록에 넣지 않은 파일. 받아쓰는 도중에 앱이 종료되면 남는다.
    unlisted: Vec<u64>,
    /// 이번 실행에서 [`Self::begin`]으로 머리만 적은 기록.
    begun: HashSet<u64>,
    /// [`Part::unsure`]인 기록. 소리를 지우지 않는다.
    unsure: Vec<u64>,
    /// 지난 실행이 글만 자르고 녹음은 아직 자르지 못한 기록.
    trimmed: Vec<u64>,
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
pub struct Reader {
    files: std::vec::IntoIter<PathBuf>,
    /// 폴더에 있는 파일을 모두 알아냈는지 여부.
    whole: bool,
}

/// 한 번에 읽은 것.
#[derive(Default)]
pub struct Part {
    kept: Vec<(u64, Kept)>,
    /// 전사를 마친 구간이 없는 기록.
    empty: Vec<u64>,
    /// `empty` 가운데 읽지 못한 줄이 있거나 아무 줄도 없는 기록. 구간이 정말 없는지 알 수 없다.
    unsure: Vec<u64>,
    /// 잘라 낸 뒷부분이 남아 있는 기록.
    trimmed: Vec<u64>,
    /// `empty`의 머리. 소리가 있으면 목록에 넣는다.
    heads: Vec<Record>,
    /// 기록이 아닌 파일. 지난 실행이 지웠거나 쓰다가 만 것이다.
    left: Vec<PathBuf>,
}

impl Reader {
    /// 한 번에 읽는 파일의 수.
    const PART: usize = 64;

    pub fn new(folder: &Path) -> Self {
        let listed =
            fs::read_dir(folder).and_then(|files| files.map(|file| Ok(file?.path())).collect::<io::Result<_>>());
        let listed: io::Result<Vec<_>> = listed.inspect_err(|e| error!("Verbatim", "could not list the records: {e}"));
        Self { whole: listed.is_ok(), files: listed.unwrap_or_default().into_iter() }
    }

    /// 폴더에 있는 파일을 모두 알아냈는지 여부. [`Records::end_reading`]에 넘긴다.
    pub fn is_whole(&self) -> bool {
        self.whole
    }
}

impl Iterator for Reader {
    type Item = Part;

    fn next(&mut self) -> Option<Part> {
        if self.files.len() == 0 {
            return None;
        }
        let mut part = Part::default();
        for path in self.files.by_ref().take(Self::PART) {
            if path.extension().is_none_or(|extension| extension != "jsonl") {
                part.left.push(path);
                continue;
            }
            match parse_all(&path) {
                Some((record, read)) if record.segments.is_empty() => {
                    part.empty.push(record.id);
                    part.unsure.extend((read != Read::Whole).then_some(record.id));
                    part.heads.extend((read != Read::Unknown).then_some(record));
                }
                Some((record, _)) => {
                    part.trimmed.extend(record.rest.is_some().then_some(record.id));
                    part.kept.push((record.id, Kept::of(&record)));
                }
                None => {}
            }
        }
        Some(part)
    }
}

impl Kept {
    fn of(record: &Record) -> Self {
        let names = record.shown_names();
        // 화면의 언어를 바꿔도 찾을 수 있게 모든 언어의 이름("화자 1 Speaker 1")을 적는다.
        let name = |speaker| Locale::ALL.map(|l| within(l, || speaker_name(&names, speaker))).join(" ");
        let text = prose::full_text(&record.segments, &Cast::of(&record.segments), name);
        // 다시 받아쓴 기록의 이름은 앞의 기록에서 가져온 것이다.
        let again = record.file.as_ref().is_some_and(|file| file.again.is_some()) && !record.is_filled();
        Self {
            summary: record.summary(),
            text: text.to_lowercase(),
            sound: Sound::Written,
            owed: record.owed,
            unheard: !record.names.is_empty() && record.talk.is_none() && record.source == Source::App && !again,
            talk: record.talk,
        }
    }

    /// 글이 없고 길이가 `tape_ms`인 소리만 있는 기록.
    fn sound_only(record: &Record, tape_ms: u64) -> Self {
        let summary = Summary {
            // 음성 파일은 받아쓰기 시작한 때를 쓴다. 소리의 길이를 더하면 앞날이 된다.
            spoken_at: if record.file.is_some() { record.id } else { record.id + tape_ms },
            audio_ms: tape_ms,
            ..record.summary()
        };
        let sound = if record.is_filled() { Sound::Tried } else { Sound::Waiting };
        Self { summary, text: String::new(), sound, owed: None, unheard: false, talk: None }
    }
}

impl Records {
    /// 지난 실행이 남긴 기록까지 모두 읽는다.
    #[cfg(test)]
    pub fn open(dir: &Path) -> Self {
        let mut records = Self::start(dir);
        let mut reader = Reader::new(records.folder());
        for part in reader.by_ref() {
            records.put(part);
        }
        records.end_reading(reader.is_whole());
        records
    }

    /// 파일만 본다. 지난 실행이 남긴 일을 마저 하지 않는다.
    #[cfg(test)]
    pub fn open_unsettled(dir: &Path) -> Self {
        Self::start(dir)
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
            sounds: dir.join("audio"),
            kept: BTreeMap::new(),
            unlisted: Vec::new(),
            begun: HashSet::new(),
            unsure: Vec::new(),
            trimmed: Vec::new(),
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
    pub fn put(&mut self, mut part: Part) -> bool {
        let Some(changed) = &self.reading else { return false };
        let heads = part.heads.into_iter().filter(|record| !changed.contains(&record.id));
        let heads = heads.map(|record| (self.tape_ms(record.id), record)).filter(|(tape_ms, _)| *tape_ms > 0);
        let heads: Vec<_> = heads.map(|(tape_ms, record)| (record.id, Kept::sound_only(&record, tape_ms))).collect();
        part.empty.retain(|id| heads.iter().all(|(listed, _)| listed != id));
        self.kept.extend(heads);
        self.kept.extend(part.kept.into_iter().filter(|(id, _)| !changed.contains(id)));
        self.unlisted.extend(part.empty.into_iter().filter(|id| !changed.contains(id)));
        self.unsure.extend(part.unsure);
        self.trimmed.extend(part.trimmed.into_iter().filter(|id| !changed.contains(id)));
        // 이번 실행에서 지운 기록은 되돌릴 수 있다.
        let trash = self.trashed.map(|(id, _)| self.trash(id));
        for path in part.left.into_iter().filter(|path| Some(path) != trash.as_ref()) {
            let _ = fs::remove_file(path);
        }
        true
    }

    /// 다 읽었다. 글의 파일이 없는 소리는 소리만 있는 기록으로 목록에 넣고, 지우다가 만 소리는 지운다. `whole`은 [`Reader::is_whole`]이다.
    ///
    /// 글을 읽지 못한 기록의 소리는 남긴다. 글은 다음에 다시 나올 수 있지만 소리는 되돌릴 수 없다. 이전 버전으로 되돌리면 새 버전이 적은
    /// 줄을 모두 읽지 못할 수도 있다.
    pub fn end_reading(&mut self, whole: bool) {
        for id in std::mem::take(&mut self.trimmed) {
            // 이번 실행에서 바꾼 기록은 되돌릴 수 있는 시간이 지나면 자른다.
            if self.reading.as_ref().is_some_and(|changed| !changed.contains(&id)) {
                let _ = self.settle_rest(id);
            }
        }
        self.settle_sounds(whole);
        let taped = self.taped();
        self.kept.iter_mut().for_each(|(id, kept)| kept.summary.taped = taped.contains(id));
    }

    /// 짝이 되는 글이 없는 소리를 지우고, 옮기다 만 소리를 제자리에 둔다.
    fn settle_sounds(&mut self, whole: bool) {
        let Some(changed) = self.reading.take().filter(|_| whole) else { return };
        let folders = fs::read_dir(&self.sounds).into_iter().flatten().flatten();
        let mut names: Vec<_> = folders.filter_map(|folder| folder.file_name().into_string().ok()).collect();
        // 파일을 하나씩 옮기다 끝나면 한 기록의 폴더가 둘이다. 휴지통의 것부터 제자리에 모은 뒤에 제자리의 것을 본다.
        names.sort_by_key(|name| !name.ends_with(".trash"));
        for name in names {
            let (number, is_trash) = name.strip_suffix(".trash").map_or((&*name, false), |number| (number, true));
            // 이번 실행에서 쓰거나 지운 것은 그때 맞춰 두었다.
            let Some(id) = number.parse().ok().filter(|id| !changed.contains(id)) else { continue };
            let wordless = self.unlisted.contains(&id) && !self.unsure.contains(&id);
            let textless = matches!(self.path(id).try_exists(), Ok(false));
            let folder = self.sounds.join(&name);
            // 글보다 소리를 먼저 지우므로, 글이 없는데 소리가 있으면 지운 것이 아니라 글을 적기 전에 앱이 끝난 것이다.
            let unwritten = textless && !is_trash && tape::length(&folder.join(TAPE)) > 0;
            if unwritten && self.begin(&Record { id, ..Record::default() }).is_ok() {
                self.list_again(id);
            } else if textless || wordless && !(is_trash && tape::length(&folder.join(TAPE)) > 0) {
                let _ = self.remove_sound(&folder);
            } else if is_trash {
                // 소리만 옮기고 앱이 끝났다. 글이 남아 있으므로 지우지 않은 기록이다.
                let _ = report(&folder, move_folder(&folder, &self.sound(id)));
                if wordless {
                    // 제자리의 폴더를 볼 때 방금 돌려놓은 소리를 지우지 않게 한다.
                    self.unlisted.retain(|&other| other != id);
                    self.list_again(id);
                }
            }
        }
    }

    /// 기록 `id`의 소리를 적을 파일. 폴더가 없으면 만든다.
    pub fn make_tape(&mut self, id: u64) -> io::Result<PathBuf> {
        // 앱을 켜자마자 말한 소리를 `end_reading`이 지우지 않게 한다.
        self.change(id);
        if self.shares_tape(id) {
            // 이어 적으면 함께 쓰는 기록에도 들린다. 부르는 쪽이 새 기록에 적는다.
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the recording is shared"));
        }
        let folder = self.sound(id);
        report(&folder, fs::create_dir_all(&folder))?;
        // 함께 쓰던 소리가 없어졌으면 표시만 남아 있다. 두면 새로 적는 소리가 다른 기록에서도 들린다.
        match fs::remove_file(folder.join(SHARED)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => report(&folder, Err(e))?,
            _ => {}
        }
        Ok(folder.join(TAPE))
    }

    /// 기록 `from`의 소리를 새 기록 `to`도 쓰게 한다. 복사하지 않으므로 바로 끝난다.
    pub fn share_tape(&mut self, from: u64, to: u64) -> io::Result<()> {
        self.change(to);
        if !self.tape_path(from).exists() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let (old, new) = (self.sound(from), self.sound(to));
        let mark = |folder: &Path, group: u64| {
            let path = folder.join(SHARED);
            report(&path, fs::write(&path, group.to_string()))
        };
        // 앞의 기록부터 표시한다. 도중에 앱이 끝나면 혼자 쓰는 묶음이 되어 달라지는 것이 없다.
        let group = match group(&old) {
            Some(group) => group,
            None => {
                // 앞서 이 번호로 묶었던 기록이 남아 있을 수 있다. 겹치면 남의 녹음을 함께 쓰는 것이 된다.
                let folders = fs::read_dir(&self.sounds)?.flatten();
                let used: HashSet<u64> = folders.filter_map(|folder| group(&folder.path())).collect();
                let new = (to..).find(|number| !used.contains(number)).expect("there are more numbers than records");
                mark(&old, new)?;
                new
            }
        };
        report(&new, fs::create_dir_all(&new))?;
        mark(&new, group)
    }

    /// 기록 `id`의 소리를 다른 기록도 쓰고 있는지 여부. 지웠지만 아직 되돌릴 수 있는 기록도 센다.
    pub fn shares_tape(&self, id: u64) -> bool {
        self.tape_path(id).exists() && !self.partners(&self.sound(id)).is_empty()
    }

    /// 지우지 않은 다른 기록도 기록 `id`의 소리를 쓰고 있는지 여부.
    pub fn shares_with_listed(&self, id: u64) -> bool {
        let partners = self.partners(&self.sound(id));
        self.tape_path(id).exists() && partners.iter().any(|folder| folder.extension().is_none())
    }

    /// `folder`와 소리를 함께 쓰는 다른 폴더. 지운 기록의 것은 뒤에 둔다.
    fn partners(&self, folder: &Path) -> Vec<PathBuf> {
        partners(&self.sounds, folder)
    }

    /// 기록 `id`의 소리가 있는 파일. 함께 쓰는 소리이면 다른 기록의 폴더에 있을 수 있다. 소리가 없으면 없는 파일이다.
    fn tape_path(&self, id: u64) -> PathBuf {
        tape_path(&self.sounds, id)
    }

    /// `folder`를 지우거나 되돌릴 수 있게 옮기기 전에, 함께 쓰는 녹음 파일을 다른 기록의 폴더로 옮긴다.
    fn hand_over(&self, folder: &Path) -> io::Result<()> {
        let path = folder.join(TAPE);
        if !path.exists() {
            return Ok(());
        }
        let partners = self.partners(folder);
        // 다른 폴더에도 파일이 있으면 옮기지 않는다. 옮기면 그 파일을 덮는다.
        match partners.first().filter(|_| !partners.iter().any(|other| other.join(TAPE).exists())) {
            Some(other) => report(&path, fs::rename(&path, other.join(TAPE))),
            None => Ok(()),
        }
    }

    /// 소리 폴더 하나를 지운다. 함께 쓰는 녹음은 남는다.
    fn remove_sound(&self, folder: &Path) -> io::Result<()> {
        self.hand_over(folder)?;
        remove_folder(folder)
    }

    /// 기록 `id`의 소리를 들을 파일. 없으면 `None`이다. 적다가 앱이 끝난 파일도 끝까지 들리게 고친다. 적고 있는 기록에는 부르지 않는다.
    pub fn tape(&self, id: u64) -> Option<PathBuf> {
        let path = self.tape_path(id);
        if !path.exists() {
            return None;
        }
        let samples = tape::mend(&path).inspect_err(|e| error!("Verbatim", "could not read a recording: {e}")).ok()?;
        (samples > 0).then_some(path)
    }

    /// 기록 `id`의 소리의 길이. 없으면 0이다.
    pub fn tape_ms(&self, id: u64) -> u64 {
        tape::length_ms(&self.tape_path(id))
    }

    /// 기록 `id`의 소리의 샘플 수. 없으면 0이다.
    pub fn tape_samples(&self, id: u64) -> u64 {
        tape::length(&self.tape_path(id))
    }

    /// 기록 `id`의 소리에서 앞의 `samples`개만 남긴다. 그보다 짧거나 소리가 없으면 그대로 둔다.
    pub fn cut_tape(&mut self, id: u64, samples: u64) -> io::Result<()> {
        if samples == 0 {
            return self.drop_sound(id);
        }
        // 함께 쓰는 소리는 자르지 않는다. 다른 기록의 글에 그 말이 있다.
        if self.tape_samples(id) <= samples || self.shares_tape(id) {
            return Ok(());
        }
        let path = self.sound(id).join(TAPE);
        report(&path, tape::cut(&path, samples))
    }

    /// 기록 `id`의 소리만 지운다.
    fn drop_sound(&mut self, id: u64) -> io::Result<()> {
        self.remove_sound(&self.sound(id))?;
        // 글도 소리도 없으면 목록에 둘 것이 없다.
        self.kept.retain(|&known, kept| known != id || kept.sound == Sound::Written);
        if let Some(kept) = self.kept.get_mut(&id) {
            kept.summary.taped = false;
        }
        Ok(())
    }

    /// 이 기록의 파일을 이번 실행에서 바꿨다.
    fn change(&mut self, id: u64) {
        self.reading.iter_mut().for_each(|changed| changed.extend([id]));
    }

    /// 새것부터 차례로.
    pub fn summaries(&self) -> Vec<Summary> {
        let summary = |kept: &Kept| {
            let mut summary = kept.summary.clone();
            if kept.sound != Sound::Written {
                // 화면의 언어를 바꾼 뒤에도 그 언어로 보이게 보낼 때 적는다.
                say::app::tape_only().clone_into(&mut summary.preview);
            }
            summary
        };
        self.kept.values().rev().map(summary).collect()
    }

    /// 녹음이 있는 기록. 폴더를 모두 훑으므로 앱을 켤 때 한 번만 부르고, 그 뒤에는 목록에 넣거나 녹음을 지울 때 그 기록만 고친다.
    fn taped(&self) -> HashSet<u64> {
        let folders = fs::read_dir(&self.sounds).into_iter().flatten().flatten().map(|entry| entry.path());
        let folders: Vec<_> =
            folders.map(|folder| (tape::length_ms(&folder.join(TAPE)) > 0, group(&folder), folder)).collect();
        let shared: HashSet<u64> = folders.iter().filter(|(own, ..)| *own).filter_map(|(_, group, _)| *group).collect();
        let heard = folders.iter().filter(|(own, group, _)| *own || group.is_some_and(|group| shared.contains(&group)));
        heard.filter_map(|(.., folder)| folder.file_name()?.to_str()?.parse().ok()).collect()
    }

    /// 번호가 `since`보다 뒤인 기록 가운데 사용자가 말한 최근의 글. 여러 명이 말한 것과 음성 파일의 글은 뺀다.
    pub fn recent_texts(&self, since: u64) -> Vec<String> {
        const MOST: usize = 300;
        const LONGEST: usize = 200_000;
        let own = |kept: &&Kept| kept.summary.speakers <= 1 && !kept.summary.file && !kept.summary.again;
        let recent = self.kept.range(since.saturating_add(1)..).rev().map(|(_, kept)| kept).filter(own).take(MOST);
        let mut length = 0;
        let within = |kept: &&Kept| {
            length += kept.text.len();
            length <= LONGEST
        };
        recent.take_while(within).map(|kept| kept.text.clone()).collect()
    }

    pub fn load(&self, id: u64) -> Option<Record> {
        let record = parse(&self.path(id))?;
        Some(Record { tape_ms: record.heard_ms(self.tape_ms(id)), ..record })
    }

    /// 이 번호를 이미 쓰는지 여부. 지웠지만 되돌릴 수 있는 기록과 소리만 남은 기록도 센다.
    pub fn has(&self, id: u64) -> bool {
        [self.path(id), self.trash(id), self.sound(id), self.sound_trash(id)].iter().any(|path| path.exists())
    }

    /// 글이 없고 소리만 있는 기록인지 여부.
    pub fn is_sound_only(&self, id: u64) -> bool {
        self.kept.get(&id).is_some_and(|kept| kept.sound != Sound::Written)
    }

    /// 소리만 있고 아직 받아써 보지 않은 기록. 새것부터 본다.
    pub fn waiting_sound(&self, except: impl Fn(u64) -> bool) -> Option<u64> {
        self.kept.iter().rev().find(|(id, kept)| kept.sound == Sound::Waiting && !except(**id)).map(|(id, _)| *id)
    }

    /// 화자를 다시 나누기를 기다리는 기록과 시작한 횟수.
    pub fn owing(&self) -> impl Iterator<Item = (u64, u8)> {
        self.kept.iter().filter_map(|(id, kept)| Some((*id, kept.owed?)))
    }

    /// 사용자가 이름을 붙였지만 아직 배운 적이 없고 녹음이 있는 기록. 새것부터.
    pub fn unheard(&self) -> Vec<u64> {
        let unheard = self.kept.iter().rev().filter(|(_, kept)| kept.unheard).map(|(id, _)| *id);
        unheard.filter(|id| self.tape_ms(*id) > 0).collect()
    }

    /// [`Record::talk`]가 `talk`이고 녹음이 있는 기록.
    pub fn taped_talk(&self, talk: u64) -> Option<u64> {
        let (id, _) = self.kept.iter().find(|(_, kept)| kept.talk == Some(talk))?;
        (self.tape_ms(*id) > 0).then_some(*id)
    }

    /// 파일에 있는 기록을 목록에 넣는다. 지우지 못한 기록도 목록에 있어야 사용자가 다시 지울 수 있다.
    pub fn list_again(&mut self, id: u64) {
        if let Some(record) = self.load(id) {
            self.keep(&record);
        }
    }

    /// 소리를 적기 시작한 기록의 머리를 저장한다. 첫 구간의 글이 나오기 전에 앱이 끝나도 어느 기록의 소리인지 알 수 있다.
    pub fn begin(&mut self, record: &Record) -> io::Result<()> {
        let path = self.path(record.id);
        if holds_something(&path) {
            return Ok(());
        }
        self.change(record.id);
        // 적다가 끊기거나 공간이 모자라면 파일이 생기지 않게 한꺼번에 바꾼다. 듣는 스레드에서 부르므로 저장 장치를 기다리지 않는다.
        replace(&path, head(record).as_bytes(), false)?;
        self.begun.insert(record.id);
        Ok(())
    }

    /// 글에 `query`가 들어 있는 기록. 새것부터 차례로.
    pub fn search(&self, query: &str) -> Vec<u64> {
        let query = query.trim().to_lowercase();
        self.kept.iter().rev().filter(|(_, kept)| kept.text.contains(&query)).map(|(&id, _)| id).collect()
    }

    /// 확정되었거나 그 뒤에 바뀐 구간을 저장한다. 처음 부르면 기록이 생긴다.
    pub fn append(&mut self, record: &Record, segment: &Segment) -> io::Result<()> {
        // 소리를 적기 시작할 때의 머리에는 그 뒤에 정한 것이 없다.
        let new = self.begun.remove(&record.id) || !holds_something(&self.path(record.id));
        let new = if new { head(record) } else { String::new() };
        self.write_more(record.id, &(new + &segment_line(segment)))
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

    /// 음성 파일을 받아쓴 기록을 저장한다. 사용량에는 더하지 않는다. `kept`가 false이거나 구간이 없으면 남기지 않는다.
    pub fn save_file(&mut self, record: &Record, kept: bool) -> io::Result<()> {
        if kept && !record.segments.is_empty() { self.rewrite(record) } else { self.remove(record.id) }
    }

    /// 기록은 남기지 않고 사용량만 더한다.
    pub fn count(&mut self, record: &Record) -> io::Result<()> {
        self.remove(record.id)?;
        self.add_usage(record)
    }

    /// 받아쓴 글이 없는 기록을 소리만 남긴다.
    pub fn save_sound_only(&mut self, record: &Record) -> io::Result<()> {
        self.rewrite(&Record { segments: Vec::new(), ..record.clone() })
    }

    /// 말한 시간이 늘었을 때만 바꾼다. 기록을 고치거나 잘라도 이미 말한 만큼은 그대로다.
    fn add_usage(&mut self, record: &Record) -> io::Result<()> {
        let usage = Usage::from(&record.summary());
        let counted = self.usage.iter().find(|u| u.at == record.id).map_or(0, |u| u.audio_ms);
        if usage.audio_ms <= counted {
            return Ok(());
        }
        self.usage.retain(|u| u.at != record.id && !outdated(u, record.id));
        self.usage.push(usage);
        save(&self.dir.join(USAGE), &self.usage)
    }

    /// 방금 한 말을 버리는 기록의 사용량을 지운다. 남는 글이 있으면 [`Self::save`]가 다시 센다.
    pub fn uncount(&mut self, id: u64) -> io::Result<()> {
        self.usage.retain(|u| u.at != id);
        save(&self.dir.join(USAGE), &self.usage)
    }

    fn remove(&mut self, id: u64) -> io::Result<()> {
        self.erase(id)?;
        self.change(id);
        self.kept.remove(&id);
        self.begun.remove(&id);
        Ok(())
    }

    /// 소리와 글의 파일을 지운다.
    fn erase(&self, id: u64) -> io::Result<()> {
        self.remove_sound(&self.sound(id))?;
        let path = self.path(id);
        report(&path, remove_if_exists(&path))
    }

    fn rewrite(&mut self, record: &Record) -> io::Result<()> {
        let path = self.path(record.id);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            // 읽지 못한 채로 쓰면 이 버전이 모르는 값을 잃는다.
            Err(e) => return report(&path, Err(e)),
        };
        let (old, _, lines) = parse_lines(record.id, &bytes);
        let known: HashMap<i32, &Segment> = old.segments.iter().map(|segment| (segment.id, segment)).collect();
        let mut text = unknown::keep_head(&lines, &old, record);
        for segment in &record.segments {
            text += &unknown::keep_segment(&lines, known.get(&segment.id).copied(), segment);
        }
        // 모르는 줄에도 고치거나 지우기 전의 글이 있을 수 있다.
        if !unknown::loses_text(&old, record) {
            lines.others.iter().for_each(|line| text += &String::from_utf8_lossy(line));
        }
        replace(&path, text.as_bytes(), true)?;
        self.change(record.id);
        self.keep(record);
        Ok(())
    }

    /// 목록에 넣는다. 글도 소리도 없으면 넣지 않는다.
    fn keep(&mut self, record: &Record) {
        // 부르는 쪽이 길이를 채우지 않은 기록도 있어 파일을 본다.
        let tape_ms = self.tape_ms(record.id);
        let mut kept = match (record.segments.is_empty(), tape_ms) {
            (false, _) => Kept::of(record),
            (true, 0) => return drop(self.kept.remove(&record.id)),
            (true, tape_ms) => Kept::sound_only(record, tape_ms),
        };
        kept.summary.taped = tape_ms > 0;
        self.kept.insert(record.id, kept);
    }

    /// `edit`로 바꿔 저장한 기록을 돌려준다. 목록에 없는 기록이면 `None`.
    pub fn edit(&mut self, id: u64, edit: impl FnOnce(&mut Record)) -> io::Result<Option<Record>> {
        let Some(mut record) = self.load(id).filter(|_| self.kept.contains_key(&id)) else { return Ok(None) };
        edit(&mut record);
        self.rewrite(&record)?;
        record.tape_ms = record.heard_ms(self.tape_ms(id));
        Ok(Some(record))
    }

    /// 기록 `id`에서 잘라 낸 뒷부분을 버리고 녹음도 자른다. 녹음부터 자르므로 도중에 앱이 끝나면 다음 실행이 다시 한다.
    pub fn settle_rest(&mut self, id: u64) -> io::Result<()> {
        let Some(mut record) = self.load(id).filter(|record| record.rest.is_some()) else { return Ok(()) };
        if let Some(ms) = record.rest.take().and_then(|rest| rest.tape_ms) {
            self.cut_tape(id, ms * SAMPLE_RATE as u64 / 1_000)?;
        }
        self.rewrite(&record)
    }

    /// 되돌릴 수 있게 지운다. 아직 받아쓰고 있어 목록에 없는 기록도 파일이 있으면 지운다. 되돌릴 수 있는지 돌려준다.
    pub fn delete(&mut self, id: u64) -> io::Result<bool> {
        self.empty_trash();
        let path = self.path(id);
        // 받아쓰지 못한 구간만 있는 기록은 되돌려도 목록에 나오지 않는다. 글도 소리도 사용자가 다시 지울 수 없으므로 바로 지운다.
        let restorable = self.kept.contains_key(&id) || parse(&path).is_some_and(|record| !record.segments.is_empty());
        if restorable {
            let (sound, trash) = (self.sound(id), self.sound_trash(id));
            let has_sound = sound.exists();
            if has_sound {
                self.hand_over(&sound)?;
                report(&sound, move_folder(&sound, &trash))?;
            }
            if let Err(e) = report(&path, fs::rename(&path, self.trash(id))) {
                if has_sound {
                    let _ = report(&sound, move_folder(&trash, &sound));
                }
                return Err(e);
            }
            self.change(id);
            self.trashed = Some((id, self.kept.get(&id).map_or(id, |kept| kept.summary.spoken_at)));
        }
        if !restorable {
            self.erase(id)?;
            self.change(id);
        }
        self.kept.remove(&id);
        self.begun.remove(&id);
        Ok(restorable)
    }

    /// 되돌리려고 둔 기록을 지운다.
    pub fn empty_trash(&mut self) {
        if let Some((old, _)) = self.trashed.take() {
            let _ = self.remove_sound(&self.sound_trash(old));
            let _ = fs::remove_file(self.trash(old));
        }
    }

    /// 마지막에 지운 기록을 되돌린다. 되돌릴 것이 없으면 false.
    pub fn restore(&mut self) -> io::Result<bool> {
        let Some((id, _)) = self.trashed else { return Ok(false) };
        let (path, sound, trash) = (self.path(id), self.sound(id), self.sound_trash(id));
        report(&path, fs::rename(self.trash(id), &path))?;
        if trash.exists()
            && let Err(e) = report(&sound, move_folder(&trash, &sound))
        {
            let _ = report(&path, fs::rename(&path, self.trash(id)));
            return Err(e);
        }
        self.trashed = None;
        self.list_again(id);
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
        let mut old: Vec<u64> = old.map(|summary| summary.id).collect();
        // 지우지 못한 것은 목록에 남긴다. 다음에 다시 지운다.
        old.retain(|id| self.erase(*id).is_ok());
        old.iter().for_each(|id| drop(self.kept.remove(id)));
        let expired = |id: &u64| keep.expired(*id, now) && !except.contains(id);
        let unlisted = std::mem::take(&mut self.unlisted);
        self.unlisted = unlisted.into_iter().filter(|id| !expired(id) || self.erase(*id).is_err()).collect();
        !old.is_empty()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        remove_folder(&self.sounds)?;
        let removed = fs::remove_dir_all(&self.folder);
        report(&self.folder, removed.and_then(|()| fs::create_dir_all(&self.folder)))?;
        self.kept.clear();
        self.unlisted.clear();
        self.begun.clear();
        self.unsure.clear();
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

    /// 기록 `id`의 소리가 있는 폴더.
    fn sound(&self, id: u64) -> PathBuf {
        self.sounds.join(id.to_string())
    }

    fn sound_trash(&self, id: u64) -> PathBuf {
        self.sounds.join(format!("{id}.trash"))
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
    let Record {
        id,
        source,
        names,
        own,
        moves,
        apart,
        file,
        model,
        ended,
        divided,
        undivided,
        owed,
        guessed,
        unguessed,
        talk,
        rest,
        untaped,
        ..
    } = record;
    line(&Line::Head {
        id: *id,
        source: *source,
        names: names.clone(),
        own: *own,
        moves: moves.clone(),
        apart: apart.clone(),
        file: file.clone().map(Box::new),
        model: *model,
        ended: *ended,
        divided: divided.clone(),
        undivided: *undivided,
        owed: *owed,
        guessed: guessed.clone(),
        unguessed: *unguessed,
        talk: *talk,
        rest: rest.clone().map(Box::new),
        untaped: *untaped,
    })
}

fn segment_line(segment: &Segment) -> String {
    line(&Line::Segment(Box::new(segment.kept())))
}

fn line(line: &Line) -> String {
    serde_json::to_string(line).expect("the value has only string keys") + "\n"
}

fn holds_something(path: &Path) -> bool {
    path.metadata().is_ok_and(|file| file.len() > 0)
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

fn partners(sounds: &Path, folder: &Path) -> Vec<PathBuf> {
    let Some(number) = group(folder) else { return Vec::new() };
    let folders = fs::read_dir(sounds).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut partners: Vec<_> = folders.filter(|other| other != folder && group(other) == Some(number)).collect();
    partners.sort_by_key(|other| other.extension().is_some());
    partners
}

fn tape_path(sounds: &Path, id: u64) -> PathBuf {
    let folder = sounds.join(id.to_string());
    let own = folder.join(TAPE);
    if own.exists() {
        return own;
    }
    let shared = partners(sounds, &folder).into_iter().map(|other| other.join(TAPE)).find(|path| path.exists());
    shared.unwrap_or(own)
}

/// 기록 `id`의 소리의 길이. `files`는 앱 내부 저장소다. 제어부 없이 물을 때 쓴다.
pub fn tape_ms(files: &Path, id: u64) -> u64 {
    tape::length_ms(&tape_path(&files.join("audio"), id))
}

/// 소리를 함께 쓰는 기록끼리 같은 번호. 함께 쓰지 않으면 `None`.
fn group(folder: &Path) -> Option<u64> {
    fs::read_to_string(folder.join(SHARED)).ok()?.trim().parse().ok()
}

/// 소리의 폴더를 옮긴다.
///
/// Windows에서는 안의 파일을 하나라도 열어 두었으면 폴더의 이름을 바꿀 수 없다. 마이크를 끈 뒤 파일을 디스크에 내리는 동안이나 다시 받아쓰는 동안이
/// 그렇다. 파일은 연 채로도 옮길 수 있으므로 하나씩 옮긴다. 도중에 앱이 끝나면 나뉜 채로 남고, 다음에 켤 때 다시 불러 한곳에 모은다.
fn move_folder(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => move_files(from, to),
        result => result,
    }
}

/// 폴더 안의 파일을 `to`로 옮기고 빈 폴더를 지운다. 하나라도 옮기지 못하면 옮긴 것을 되돌린다. 있던 파일은 덮지 않는다.
fn move_files(from: &Path, to: &Path) -> io::Result<()> {
    let made = !to.is_dir();
    fs::create_dir_all(to)?;
    let mut moved = Vec::new();
    let result = fs::read_dir(from)?.try_for_each(|file| {
        let old = file?.path();
        let new = to.join(old.file_name().unwrap_or_default());
        if new.exists() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(&old, &new)?;
        moved.push((old, new));
        Ok(())
    });
    if result.is_err() {
        for (old, new) in moved {
            let _ = fs::rename(new, old);
        }
        if made {
            let _ = fs::remove_dir(to);
        }
        return result;
    }
    // 다른 프로그램이 빈 폴더를 잡고 있어 지우지 못해도 옮긴 것은 맞다. 남은 폴더는 다음에 켤 때 지운다.
    let _ = fs::remove_dir(from);
    Ok(())
}

fn remove_folder(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => report(path, result),
    }
}

/// 기록에 남길 구간만 읽는다. 결과를 기다리던 구간은 앱이 끝나면 더 채워지지 않는다.
///
/// 쓰는 도중에 끊긴 줄은 버린다. 글자의 중간에서도 끊길 수 있으므로 줄로 나눈 뒤에 해석한다.
pub fn parse(path: &Path) -> Option<Record> {
    parse_all(path).map(|(record, _)| record)
}

/// 기록 파일을 얼마나 읽었는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Read {
    Whole,
    /// 쓰다가 끊긴 마지막 줄만 읽지 못했거나 파일이 비어 있다.
    Cut,
    /// 온전한 줄이 무엇인지 모른다. 새 버전이 적은 글일 수 있다. 아는 줄에 모르는 값만 있으면 그 값만 빼고 읽는다.
    Unknown,
}

/// [`parse`]와 같고, 얼마나 읽었는지도 돌려준다.
fn parse_all(path: &Path) -> Option<(Record, Read)> {
    let bytes = fs::read(path).ok()?;
    let id = path.file_stem()?.to_str()?.parse().ok()?;
    let (record, read, _) = parse_lines(id, &bytes);
    Some((record, read))
}

/// 기록 `id`의 파일에 든 것을 읽는다.
fn parse_lines(id: u64, bytes: &[u8]) -> (Record, Read, Lines<'_>) {
    let (mut record, mut lines) = (Record { id, ..Record::default() }, Lines::default());
    let mut read = if bytes.is_empty() { Read::Cut } else { Read::Whole };
    for line in bytes.split_inclusive(|&byte| byte == b'\n').filter(|line| *line != b"\n") {
        let Some(known) = serde_json::from_slice(line).ok().or_else(|| unknown::read(line)) else {
            read = if line.ends_with(b"\n") { Read::Unknown } else { read.max(Read::Cut) };
            if unknown::is_whole(line) {
                lines.others.push(line);
            }
            continue;
        };
        match &known {
            Line::Head { .. } => lines.head = Some(line),
            Line::Segment(segment) => drop(lines.segments.insert(segment.id, line)),
        }
        match known {
            Line::Head {
                source,
                names,
                own,
                moves,
                apart,
                file,
                model,
                ended,
                divided,
                undivided,
                owed,
                guessed,
                unguessed,
                talk,
                rest,
                untaped,
                ..
            } => {
                (record.source, record.names, record.moves) = (source, names, moves);
                (record.own, record.apart, record.file, record.model) = (own, apart, file.map(|file| *file), model);
                (record.ended, record.divided, record.rest) = (ended, divided, rest.map(|rest| *rest));
                (record.untaped, record.undivided, record.owed) = (untaped, undivided, owed);
                (record.guessed, record.unguessed, record.talk) = (guessed, unguessed, talk);
            }
            Line::Segment(segment) => match record.segments.iter_mut().rfind(|s| s.id == segment.id) {
                Some(known) => *known = (*segment).into_owned(),
                None => record.segments.push((*segment).into_owned()),
            },
        }
    }
    record.segments.retain(|s| s.state == SegmentState::Done);
    record.segments.iter_mut().for_each(|s| s.labeling = false);
    // 받아쓰는 도중에 화자를 바꾸면 머리만 다시 적는다. 앞서 적은 구간에는 바꾸기 전의 화자가 있다.
    record.place_all();
    let rest = record.rest.iter_mut().flat_map(|rest| &mut rest.segments);
    for segment in record.segments.iter_mut().chain(rest) {
        segment.said.iter_mut().for_each(fit);
        // 정리하기 전으로 되돌릴 때 쓴다.
        segment.before.iter_mut().filter_map(|before| before.said.as_mut()).for_each(fit);
    }
    (record, read, lines)
}

/// 글에 맞지 않는 자리를 뺀다. 고친 자리는 글의 바이트로, 앞에서부터 겹치지 않게 적는다. 그렇지 않은 자리로 글을 자르면 앱이 종료된다.
fn fit(said: &mut Said) {
    let mut end = 0;
    said.edits.retain(|edit| {
        let fits = edit.start >= end && said.text.get(edit.start..edit.end).is_some();
        end = if fits { edit.end } else { end };
        fits
    });
    let mut end = 0;
    said.fixes.retain(|fix| {
        let fits = fix.start >= end && said.text.get(fix.start..fix.end).is_some();
        end = if fits { fix.end } else { end };
        fits
    });
}

/// 실패했으면 로그를 남긴다. 사용자에게는 부른 쪽이 알린다.
fn report(path: &Path, result: io::Result<()>) -> io::Result<()> {
    result.inspect_err(|e| error!("Verbatim", "could not write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;
    use verbatim_core::{audio::decode_wav, shown::removed_words, speaker::SpeakerTurn, state::SegmentState};

    use super::*;
    use crate::tape::Tape;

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

    /// 기록 `id`의 소리를 `samples`개 적는다.
    fn say(records: &mut Records, id: u64, samples: usize) {
        let mut tape = Tape::open(&records.make_tape(id).unwrap(), || u64::MAX).unwrap();
        tape.append(&vec![0.5; samples]).unwrap();
        tape.finish().unwrap();
    }

    /// `records`와 `audio`에 있는 것의 이름. 기록 파일의 확장자는 뗀다. 소리가 글과 짝이 맞으면 둘이 같다.
    fn names(dir: &Path) -> [Vec<String>; 2] {
        ["records", "audio"].map(|folder| {
            let files = fs::read_dir(dir.join(folder)).into_iter().flatten();
            let mut names: Vec<_> = files.map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
            names.iter_mut().for_each(|name| *name = name.trim_end_matches(".jsonl").to_owned());
            names.sort();
            names
        })
    }

    #[test]
    fn the_sound_goes_wherever_its_text_goes() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        for id in 1..=3 {
            say(&mut records, id, 1600);
            records.save(&record(id, &["글"])).unwrap();
        }
        assert_eq!((records.tape_ms(1), records.load(1).unwrap().tape_ms, records.tape_ms(9)), (100, 100, 0));
        records.delete(1).unwrap();
        records.delete(2).unwrap();
        assert_eq!(names(dir.path()), [["2.trash", "3"], ["2.trash", "3"]]);
        assert!(records.restore().unwrap());
        assert_eq!((names(dir.path())[1].clone(), records.tape_ms(2)), (vec!["2".to_owned(), "3".to_owned()], 100));
        // 되돌리려고 둔 것까지 모두 지운다.
        records.delete(2).unwrap();
        records.empty_trash();
        assert_eq!(names(dir.path()), [["3"], ["3"]]);
        assert!(!records.restore().unwrap());
        // 글이 없는 기록은 되돌릴 수 없으므로 소리를 바로 지운다.
        say(&mut records, 4, 1600);
        assert!(!records.delete(4).unwrap());
        // 받아쓰지 못한 구간만 있으면 되돌려도 목록에 나오지 않는다.
        say(&mut records, 4, 1600);
        let failed = Segment { state: SegmentState::Failed, ..Segment::default() };
        records.append(&record(4, &[]), &failed).unwrap();
        assert!(!records.delete(4).unwrap() && !records.restore().unwrap());
        assert_eq!(names(dir.path()), [["3"], ["3"]]);
        // 말이 없었거나, 기록을 남기지 않는다.
        say(&mut records, 5, 1600);
        records.save(&record(5, &[])).unwrap();
        say(&mut records, 6, 1600);
        records.count(&record(6, &["글"])).unwrap();
        assert_eq!(names(dir.path()), [["3"], ["3"]]);
        records.clear().unwrap();
        assert_eq!(names(dir.path()), [[""; 0]; 2]);
    }

    #[test]
    fn only_what_was_added_to_the_sound_is_cut() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        say(&mut records, 1, 1600);
        say(&mut records, 1, 3200);
        assert_eq!(records.tape_ms(1), 300);
        records.cut_tape(1, 1600).unwrap();
        assert_eq!(records.tape_ms(1), 100);
        let taped = |records: &Records| records.summaries().iter().map(|s| s.taped).collect::<Vec<_>>();
        records.save(&record(1, &["글"])).unwrap();
        assert_eq!(taped(&records), [true]);
        records.cut_tape(1, 0).unwrap();
        assert_eq!((records.tape_ms(1), records.tape(1), taped(&records)), (0, None, vec![false]));
        assert!(names(dir.path())[1].is_empty());
    }

    /// `audio` 아래에 있는 녹음 파일의 수.
    fn tapes(dir: &Path) -> usize {
        let folders = fs::read_dir(dir.join("audio")).into_iter().flatten().flatten();
        folders.filter(|folder| folder.path().join(TAPE).exists()).count()
    }

    #[test]
    fn a_shared_sound_lives_as_long_as_one_of_its_records() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        say(&mut records, 1, 1600);
        records.save(&record(1, &["글"])).unwrap();
        assert!(!records.shares_tape(1) && records.share_tape(9, 10).is_err());
        records.share_tape(1, 2).unwrap();
        records.save(&record(2, &["다시"])).unwrap();
        assert_eq!((tapes(dir.path()), records.tape_ms(1), records.load(2).unwrap().tape_ms), (1, 100, 100));
        records.save(&record(7, &["소리 없음"])).unwrap();
        let taped = |records: &Records| records.summaries().iter().map(|s| (s.id, s.taped)).collect::<Vec<_>>();
        assert_eq!(taped(&records), [(7, false), (2, true), (1, true)]);
        assert_eq!(taped(&Records::open(dir.path())), taped(&records));
        records.delete(7).unwrap();
        // 함께 쓰는 소리에는 이어 적지 않고, 뒤를 자르지도 않는다.
        assert!(records.shares_tape(1) && records.shares_tape(2) && records.make_tape(1).is_err());
        records.cut_tape(1, 800).unwrap();
        assert_eq!(records.tape_ms(2), 100);

        // 파일을 가진 쪽을 지우고 되돌린다.
        records.delete(1).unwrap();
        assert_eq!((records.tape_ms(2), tapes(dir.path())), (100, 1));
        assert!(records.restore().unwrap());
        assert_eq!((records.tape_ms(1), records.tape_ms(2)), (100, 100));
        // 다시 받아쓴 것을 또 다시 받아쓴다.
        records.share_tape(2, 3).unwrap();
        records.save(&record(3, &["또"])).unwrap();
        records.delete(2).unwrap();
        records.empty_trash();
        assert_eq!((records.tape_ms(1), records.tape_ms(3)), (100, 100));
        // 혼자 남으면 다시 이어 적을 수 있다.
        records.delete(1).unwrap();
        assert!(records.make_tape(3).is_err(), "the other one can still be restored");
        records.empty_trash();
        say(&mut records, 3, 1600);
        assert_eq!((records.tape_ms(3), tapes(dir.path())), (200, 1));
        records.delete(3).unwrap();
        records.empty_trash();
        assert_eq!(names(dir.path()), [[""; 0]; 2]);
    }

    /// 함께 쓰는 기록을 아무 순서로나 만들고, 지우고, 되돌리고, 앱을 다시 켜도 남은 기록에서는 모두 들리고 마지막 것을 지우면 없어진다.
    #[test]
    fn sharing_survives_any_order_of_deleting() {
        for seed in 0..150u32 {
            let mut state = seed.wrapping_mul(2_654_435_761) + 1;
            let mut next = |most: u32| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (state >> 16) % most
            };
            let dir = tempdir().unwrap();
            let mut records = Records::open(dir.path());
            // 묶음이 둘이고 소리의 길이가 다르다. (번호, 묶음)
            let (mut kept, mut trash) = (Vec::new(), None);
            for group in 1..=2u64 {
                say(&mut records, group, 1600 * group as usize);
                records.save(&record(group, &["글"])).unwrap();
                kept.push((group, group));
            }
            let mut last = 2;
            let mut log = Vec::new();
            for _ in 0..25 {
                let act = next(10);
                let pick = next(100) as usize;
                log.push((act, pick));
                match act {
                    0..=2 if !kept.is_empty() => {
                        let (from, group) = kept[pick % kept.len()];
                        last += 1;
                        records.share_tape(from, last).unwrap();
                        records.save(&record(last, &["다시"])).unwrap();
                        kept.push((last, group));
                    }
                    3..=5 if !kept.is_empty() => {
                        let one = kept.remove(pick % kept.len());
                        assert!(records.delete(one.0).unwrap());
                        trash = Some(one);
                    }
                    6 => {
                        assert_eq!(records.restore().unwrap(), trash.is_some());
                        kept.extend(trash.take());
                    }
                    7 => {
                        records.empty_trash();
                        trash = None;
                    }
                    // 지우다가 앱이 끝났다. 녹음 파일만 넘겼거나 소리 폴더까지 옮겼다.
                    8 if !kept.is_empty() => {
                        let (id, _) = kept[pick % kept.len()];
                        records.hand_over(&records.sound(id)).unwrap();
                        if next(2) == 0 {
                            fs::rename(records.sound(id), records.sound_trash(id)).unwrap();
                        }
                        (records, trash) = (Records::open(dir.path()), None);
                    }
                    _ => (records, trash) = (Records::open(dir.path()), None),
                }
                for (id, group) in &kept {
                    assert_eq!(records.tape_ms(*id), 100 * group, "{seed} {log:?} {id}");
                }
                let listed: HashSet<u64> = records.summaries().iter().filter(|s| s.taped).map(|s| s.id).collect();
                assert_eq!(listed, kept.iter().map(|(id, _)| *id).collect(), "{seed} {log:?}");
                let mut groups: Vec<u64> = kept.iter().chain(&trash).map(|(_, group)| *group).collect();
                groups.sort_unstable();
                groups.dedup();
                assert_eq!(tapes(dir.path()), groups.len(), "{seed} {log:?}");
                let [texts, sounds] = names(dir.path());
                assert_eq!(texts, sounds, "{seed} {log:?}");
            }
        }
    }

    /// 없어진 새 기록의 번호로 묶은 표식이 앞의 기록에 남아 있어도, 그 번호를 다시 받은 기록과 섞이지 않는다.
    #[test]
    fn groups_never_share_a_number() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        for (id, samples) in [(1, 1600), (2, 800)] {
            say(&mut records, id, samples);
            records.save(&record(id, &["글"])).unwrap();
        }
        records.share_tape(1, 3).unwrap();
        records.save(&record(3, &[])).unwrap();
        records.share_tape(2, 3).unwrap();
        records.save(&record(3, &["다시"])).unwrap();
        assert!(!records.shares_tape(1) && records.shares_tape(2));
        records.delete(2).unwrap();
        records.empty_trash();
        assert_eq!((records.tape_ms(1), records.tape_ms(3)), (100, 50));
    }

    /// 녹음 파일은 이름만 바꿔 넘기므로 앱이 어디에서 끝나도 한 곳에 있다. 다른 까닭으로 없어지거나 둘이 되어도 다른 기록의 소리를 해치지 않는다.
    #[test]
    fn marks_without_a_sound_or_with_two_do_no_harm() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let pair = |records: &mut Records, first: u64| {
            say(records, first, 1600);
            records.save(&record(first, &["글"])).unwrap();
            records.share_tape(first, first + 1).unwrap();
            records.save(&record(first + 1, &["다시"])).unwrap();
        };
        // 둘 다 없다.
        pair(&mut records, 1);
        fs::remove_file(records.sound(1).join(TAPE)).unwrap();
        let mut records = Records::open(dir.path());
        assert_eq!((ids(&records), records.tape(1), records.tape_ms(2)), (vec![2, 1], None, 0));
        // 새로 적은 소리는 그 기록에서만 들린다.
        assert!(!records.shares_tape(1));
        say(&mut records, 1, 800);
        assert_eq!((records.tape_ms(1), records.tape_ms(2)), (50, 0));

        // 둘 다 있다. 하나를 지워도 남은 것의 파일을 덮지 않는다.
        pair(&mut records, 3);
        fs::write(records.sound(4).join(TAPE), fs::read(records.sound(1).join(TAPE)).unwrap()).unwrap();
        let mut records = Records::open(dir.path());
        assert_eq!((records.tape_ms(3), records.tape_ms(4)), (100, 50));
        records.delete(3).unwrap();
        records.empty_trash();
        assert_eq!(records.tape_ms(4), 50);
        // 앞의 기록만 표시하고 앱이 끝났다. 혼자 쓰는 소리다.
        say(&mut records, 5, 1600);
        records.save(&record(5, &["글"])).unwrap();
        fs::write(records.sound(5).join(SHARED), "6").unwrap();
        fs::create_dir(records.sound(6)).unwrap();
        let mut records = Records::open(dir.path());
        assert!(!records.shares_tape(5) && !records.sound(6).exists());
        say(&mut records, 5, 1600);
        assert_eq!(records.tape_ms(5), 200);
        for id in ids(&records) {
            records.delete(id).unwrap();
        }
        records.empty_trash();
        assert_eq!(names(dir.path()), [[""; 0]; 2]);
    }

    #[test]
    fn a_recording_cut_off_by_a_crash_is_heard_to_the_end() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&record(1, &["글"])).unwrap();
        assert_eq!(records.tape(1), None);
        for round in 1..=2 {
            let mut tape = Tape::open(&records.make_tape(1).unwrap(), || u64::MAX).unwrap();
            tape.append(&[0.5; 1600]).unwrap();
            drop(tape);
            let path = Records::open(dir.path()).tape(1).unwrap();
            assert_eq!(decode_wav(&fs::read(path).unwrap()).unwrap().len(), 1600 * round);
        }
    }

    #[test]
    fn a_sound_is_deleted_at_the_start_only_when_it_was_being_deleted() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        for id in 1..=7 {
            say(&mut records, id, 1600);
            records.save(&record(id, &["글"])).unwrap();
        }
        let (texts, sounds) = (dir.path().join("records"), dir.path().join("audio"));
        // 1: 글을 적기 전에 앱이 끝났다. 2: 확정된 글이 없다. 3: 읽을 수 없다. 4와 5: 지우다가 앱이 끝났다. 6: 지난번에 지웠다.
        fs::remove_file(texts.join("1.jsonl")).unwrap();
        fs::write(texts.join("2.jsonl"), head(&record(2, &[]))).unwrap();
        fs::remove_file(texts.join("3.jsonl")).unwrap();
        fs::create_dir(texts.join("3.jsonl")).unwrap();
        fs::rename(sounds.join("4"), sounds.join("4.trash")).unwrap();
        fs::rename(sounds.join("5"), sounds.join("5.trash")).unwrap();
        fs::rename(texts.join("5.jsonl"), texts.join("5.trash")).unwrap();
        fs::create_dir(sounds.join("other")).unwrap();
        records.delete(6).unwrap();

        // 목록을 읽지 못했으면 아무것도 지우지 않는다.
        let kept = names(dir.path())[1].clone();
        fs::rename(&texts, dir.path().join("moved")).unwrap();
        fs::write(&texts, "").unwrap();
        assert!(ids(&Records::open(dir.path())).is_empty());
        assert_eq!(names(&dir.path().join("none")), [[""; 0]; 2]);
        let left = || fs::read_dir(&sounds).unwrap().count();
        assert_eq!(left(), kept.len());
        fs::remove_file(&texts).unwrap();
        fs::rename(dir.path().join("moved"), &texts).unwrap();

        let records = Records::open(dir.path());
        assert_eq!(ids(&records), [7, 4, 2, 1]);
        assert_eq!(names(dir.path())[1], ["1", "2", "3", "4", "7", "other"]);
        assert_eq!(records.tape_ms(4), 100);
    }

    /// Windows에서는 안의 파일을 열어 둔 폴더의 이름을 바꿀 수 없다.
    #[test]
    fn a_sound_that_is_still_open_can_be_deleted_and_restored() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        say(&mut records, 1, 1600);
        records.save(&record(1, &["글"])).unwrap();
        let open = fs::File::open(records.tape(1).unwrap()).unwrap();
        assert!(records.delete(1).unwrap());
        assert_eq!(names(dir.path()), [["1.trash"]; 2]);
        assert!(records.restore().unwrap());
        assert_eq!((names(dir.path()), records.tape_ms(1)), ([vec!["1".to_owned()], vec!["1".to_owned()]], 100));
        records.delete(1).unwrap();
        records.empty_trash();
        assert_eq!(names(dir.path()), [[""; 0]; 2]);
        drop(open);
    }

    #[test]
    fn files_are_moved_together_or_not_at_all() {
        let dir = tempdir().unwrap();
        let (from, to) = (dir.path().join("from"), dir.path().join("to"));
        let files = |folder: &Path| {
            let files = fs::read_dir(folder).into_iter().flatten();
            let mut names: Vec<_> = files.map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        fs::create_dir(&from).unwrap();
        ["a", "b", "c"].iter().for_each(|name| fs::write(from.join(name), name).unwrap());
        move_files(&from, &to).unwrap();
        assert_eq!((from.exists(), files(&to)), (false, vec!["a".to_owned(), "b".to_owned(), "c".to_owned()]));
        // 같은 이름의 파일이 있으면 덮지 않고, 옮긴 것도 되돌린다.
        fs::create_dir(&from).unwrap();
        fs::write(from.join("b"), "있던 것").unwrap();
        assert!(move_files(&to, &from).is_err());
        assert_eq!((files(&from), files(&to).len()), (vec!["b".to_owned()], 3));
        assert_eq!(fs::read_to_string(from.join("b")).unwrap(), "있던 것");
    }

    /// 파일을 하나씩 옮기다가 앱이 끝나면 두 폴더에 나뉘어 있다.
    #[test]
    fn a_sound_left_in_two_folders_is_put_together_at_the_start() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        say(&mut records, 1, 1600);
        records.save(&record(1, &["글"])).unwrap();
        let (sound, trash) = (records.sound(1), records.sound_trash(1));
        fs::write(sound.join("other"), "").unwrap();
        fs::create_dir(&trash).unwrap();
        fs::rename(sound.join(TAPE), trash.join(TAPE)).unwrap();
        let records = Records::open(dir.path());
        assert_eq!((records.tape_ms(1), trash.exists(), sound.join("other").exists()), (100, false, true));
        assert!(records.summaries()[0].taped);
    }

    /// 폴더를 읽는 순서는 운영체제가 정하므로 여러 개로 본다.
    #[test]
    fn a_sound_without_text_left_in_two_folders_is_put_together() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        for id in 1..=40 {
            say(&mut records, id, 1600);
            records.begin(&record(id, &[])).unwrap();
            let (sound, trash) = (records.sound(id), records.sound_trash(id));
            fs::create_dir(&trash).unwrap();
            fs::rename(sound.join(TAPE), trash.join(TAPE)).unwrap();
            if id % 2 == 0 {
                fs::write(sound.join("other"), "").unwrap();
            }
        }
        let records = Records::open(dir.path());
        for id in 1..=40 {
            assert_eq!((records.tape_ms(id), records.sound_trash(id).exists()), (100, false), "{id}");
            assert_eq!(records.sound(id).join("other").exists(), id % 2 == 0, "{id}");
        }
        assert_eq!(ids(&records).len(), 40);
    }

    /// 글이 없는 녹음을 지우거나 되돌리는 도중에 앱이 끝나면, 글의 파일은 있고 소리는 휴지통에 있다.
    #[test]
    fn a_sound_without_text_is_not_lost_while_it_is_put_back() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        say(&mut records, 1, 1600);
        records.begin(&record(1, &[])).unwrap();
        fs::rename(records.sound(1), records.sound_trash(1)).unwrap();
        let mut records = Records::open(dir.path());
        assert_eq!((ids(&records), records.tape_ms(1), names(dir.path())[1].len()), (vec![1], 100, 1));
        assert!(records.summaries()[0].taped && records.delete(1).unwrap());
    }

    /// 다른 프로그램이 잡고 있어 지우지 못한 빈 폴더가 남아도 다시 지우고 되돌릴 수 있다.
    #[test]
    fn an_empty_folder_left_behind_changes_nothing() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        say(&mut records, 1, 1600);
        records.save(&record(1, &["글"])).unwrap();
        let (sound, trash) = (records.sound(1), records.sound_trash(1));
        fs::create_dir(&trash).unwrap();
        assert!(records.delete(1).unwrap());
        assert_eq!(tape::length_ms(&trash.join(TAPE)), 100);
        fs::create_dir(&sound).unwrap();
        assert!(records.restore().unwrap());
        assert_eq!(records.tape_ms(1), 100);
        // 켤 때 치운다.
        fs::create_dir_all(&trash).unwrap();
        let records = Records::open(dir.path());
        assert_eq!((ids(&records), records.tape_ms(1), trash.exists()), (vec![1], 100, false));
    }

    #[test]
    fn a_sound_without_text_is_a_record_that_can_be_heard_and_deleted() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        // 1: 머리만 적고 앱이 끝났다. 2: 머리도 적지 못했다. 3: 소리도 적지 못했다.
        say(&mut records, 1, 1600);
        records.begin(&record(1, &[])).unwrap();
        say(&mut records, 2, 3200);
        records.begin(&record(3, &[])).unwrap();
        for _ in 0..2 {
            let mut records = Records::open(dir.path());
            let shown = |records: &Records| -> Vec<_> {
                records.summaries().into_iter().map(|s| (s.id, s.preview, s.audio_ms)).collect()
            };
            let all = [(2, say::app::tape_only().to_owned(), 200), (1, say::app::tape_only().to_owned(), 100)];
            assert_eq!(shown(&records), all);
            assert!(records.tape(1).is_some() && records.search("녹음").is_empty());
            // 지웠다가 되돌릴 수 있다.
            assert!(records.delete(1).unwrap() && ids(&records) == [2]);
            assert!(records.restore().unwrap());
            assert_eq!(shown(&records), all);
        }
        // 다시 받아쓴 기록과 소리를 함께 쓴다.
        let mut records = Records::open(dir.path());
        records.share_tape(1, 4).unwrap();
        records.save_file(&record(4, &["글"]), true).unwrap();
        assert_eq!(ids(&Records::open(dir.path())), [4, 2, 1]);
        for id in [1, 2, 4] {
            records.delete(id).unwrap();
        }
        records.empty_trash();
        assert!(ids(&Records::open(dir.path())).is_empty());
        assert_eq!(names(dir.path())[1], [""; 0]);
    }

    /// 소리가 있는 기록의 글이 `text`일 때 앱이 끝났다. 목록에 있는 기록과, 소리를 들을 수 있는지 여부.
    fn after_crash(text: &[u8]) -> (Vec<u64>, bool) {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        say(&mut records, 1, 1600);
        fs::write(dir.path().join("records/1.jsonl"), text).unwrap();
        let records = Records::open(dir.path());
        (ids(&records), records.tape(1).is_some())
    }

    #[test]
    fn a_text_cut_off_while_it_was_written_does_not_hide_its_sound() {
        let known = record(1, &["첫 구간의 글"]);
        let head = head(&known);
        let whole = head.clone() + &line(&Line::Segment(Box::new(std::borrow::Cow::Borrowed(&known.segments[0]))));
        for length in 0..=whole.len() {
            assert_eq!(after_crash(&whole.as_bytes()[..length]), (vec![1], true), "{length}");
        }
        // 앱이 꺼진 뒤 저장 장치가 0으로 채운 파일.
        assert_eq!(after_crash(&[0; 300]), (vec![1], true));
    }

    #[test]
    fn a_head_that_could_not_be_written_comes_with_the_first_words() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        say(&mut records, 1, 1600);
        // 파일은 만들었지만 공간이 없어 아무것도 적지 못했다.
        fs::write(dir.path().join("records/1.jsonl"), b"").unwrap();
        let known = Record { source: Source::Keyboard, ended: Some(9), ..record(1, &["글"]) };
        records.append(&known, &known.segments[0]).unwrap();
        let read = Records::open(dir.path()).load(1).unwrap();
        assert_eq!((read.source, read.ended), (Source::Keyboard, Some(9)));
    }

    #[test]
    fn what_is_known_later_is_written_with_the_first_words() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        say(&mut records, 1, 1600);
        records.begin(&record(1, &[])).unwrap();
        let guessed = vec![(2, "민지".to_owned())];
        let known = Record { ended: Some(9), guessed, talk: Some(u64::MAX), ..record(1, &["글"]) };
        records.append(&known, &known.segments[0]).unwrap();
        let read = Records::open(dir.path()).load(1).unwrap();
        assert_eq!((read.ended, read.segments.len()), (Some(9), 1));
        assert_eq!((read.guessed, read.talk, read.names), (known.guessed, known.talk, Vec::new()));
    }

    #[test]
    fn a_text_that_cannot_be_understood_keeps_its_sound() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let head = head(&record(1, &[]));
        let texts = [
            // 새 버전이 적은 줄, 0으로 채워진 파일, 빈 파일, 쓰다가 끊긴 줄.
            format!("{head}{}\n", r#"{"someday":{"id":0,"text":"글"}}"#),
            "\0".repeat(300),
            String::new(),
            format!("{head}{}", r#"{"segment":{"id":0,"sta"#),
        ];
        for (id, text) in (1..).zip(&texts) {
            say(&mut records, id, 1600);
            fs::write(records.path(id), text).unwrap();
        }
        for _ in 0..2 {
            let records = Records::open(dir.path());
            // 온전한 줄을 읽지 못한 글만 목록에 넣지 않는다. 이전 버전으로 되돌린 앱이 새 버전의 글을 덮지 않게 한다.
            assert_eq!(ids(&records), [4, 3, 2]);
            assert_eq!(names(dir.path())[1], ["1", "2", "3", "4"]);
        }
        // 두는 기간이 지나거나 모두 지우면 함께 지운다.
        Records::open(dir.path()).expire(Keep::Never, u64::MAX, &[]);
        assert_eq!(names(dir.path()), [[""; 0]; 2]);
    }

    /// 기록 1의 파일에 `lines`를 적고 연다.
    fn written(lines: &[&str]) -> (Records, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join("records")).unwrap();
        fs::write(dir.path().join("records/1.jsonl"), lines.join("\n") + "\n").unwrap();
        (Records::open(dir.path()), dir)
    }

    /// 기록 1의 파일에 든 줄.
    fn lines(records: &Records) -> Vec<serde_json::Value> {
        let text = fs::read_to_string(records.path(1)).unwrap();
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    const NEW_HEAD: &str = r#"{"head":{"id":1,"source":"watch","names":[[1,"지수"],[2,"민호"]],"moves":[{"since":"start","from":1,"to":2},{"since":{"someday":3},"from":2,"to":1}],"model":"someday","mood":"calm"}}"#;
    const NEW_SEGMENT: &str = r#"{"segment":{"id":0,"state":"done","text":"내일 봐요","audio_ms":900,"said":{"text":"음 내일 봐요","edits":[{"start":0,"end":4,"kind":"someday","text":""}]},"stars":5}}"#;

    /// 새 버전이 적은 기록을 이 버전에서 고친 뒤에 새 버전으로 돌아간다.
    #[test]
    fn what_this_version_does_not_know_is_kept_when_the_record_changes() {
        let plain = r#"{"segment":{"id":1,"state":"someday","text":"네"}}"#;
        let other = r#"{"someday":{"id":7}}"#;
        let (mut records, _dir) = written(&[NEW_HEAD, NEW_SEGMENT, other, plain]);
        let record = records.load(1).unwrap();
        let texts: Vec<_> = record.segments.iter().map(|s| s.text.as_str()).collect();
        assert_eq!((texts, record.names.len(), record.source), (vec!["내일 봐요", "네"], 2, Source::App));
        assert_eq!(record.segments[0].said.as_ref().unwrap().text, "음 내일 봐요");

        records.edit(1, |record| set_name(&mut record.names, 1, "서연")).unwrap().unwrap();
        let [head, first, second, last] = &lines(&records)[..] else { panic!("{:?}", lines(&records)) };
        let was: Vec<serde_json::Value> =
            [NEW_HEAD, NEW_SEGMENT, plain, other].map(|line| serde_json::from_str(line).unwrap()).into();
        for (key, value) in was[0]["head"].as_object().unwrap().iter().filter(|(key, _)| *key != "names") {
            assert_eq!(&head["head"][key], value, "{key}");
        }
        assert_eq!(head["head"]["names"], serde_json::json!([[2, "민호"], [1, "서연"]]));
        assert_eq!((first, second, last), (&was[1], &was[2], &was[3]));
        // 다시 고쳐도 같다.
        records.edit(1, |_| ()).unwrap().unwrap();
        assert_eq!(lines(&records)[1..], was[1..]);
        assert_eq!(records.load(1).unwrap().names[1].1, "서연");
    }

    /// 화자를 더 바꿔도 이 버전이 모르는 방법으로 바꾼 것이 남는다.
    #[test]
    fn a_list_that_grows_keeps_what_was_not_known() {
        let (mut records, _dir) = written(&[NEW_HEAD, NEW_SEGMENT]);
        let known = records.load(1).unwrap().moves;
        assert_eq!(known.len(), 1);
        records.edit(1, |record| record.moves.push(known[0].clone())).unwrap().unwrap();
        let moves = lines(&records)[0]["head"]["moves"].as_array().unwrap().clone();
        assert_eq!((moves.len(), &moves[1]["since"]), (3, &serde_json::json!({ "someday": 3 })));
        assert_eq!((&moves[0]["from"], &moves[2]["to"]), (&moves[2]["from"], &moves[0]["to"]));
        // 되돌리면 아는 것만 뒤에서부터 빠진다.
        for left in [2, 1] {
            records.edit(1, |record| drop(record.moves.pop())).unwrap().unwrap();
            let moves = lines(&records)[0]["head"]["moves"].as_array().unwrap().clone();
            assert_eq!((moves.len(), &moves[left - 1]["since"]), (left, &serde_json::json!({ "someday": 3 })));
        }
    }

    /// 지우거나 고친 글은 이 버전이 모르는 값에도 남지 않는다.
    #[test]
    fn what_was_deleted_or_rewritten_is_gone_from_the_file() {
        let secret = r#"{"segment":{"id":0,"state":"done","text":"비밀이야","draft":"비밀이야"}}"#;
        let plain = r#"{"segment":{"id":1,"state":"done","text":"네"}}"#;
        let has_secret = |records: &Records| fs::read_to_string(records.path(1)).unwrap().contains("비밀");
        let (mut records, _dir) = written(&[NEW_HEAD, secret, plain]);
        records.edit(1, |record| record.segments[0].text = "안녕".to_owned()).unwrap().unwrap();
        assert!(!has_secret(&records));
        let (mut records, _dir) = written(&[NEW_HEAD, secret, plain]);
        records.edit(1, |record| drop(record.segments.remove(0))).unwrap().unwrap();
        assert!(!has_secret(&records));
        // 같은 구간을 뒤에 다시 적었으면 앞의 것은 남지 않는다.
        let (mut records, _dir) = written(&[NEW_HEAD, secret, &secret.replace("비밀이야", "안녕")]);
        records.edit(1, |_| ()).unwrap().unwrap();
        assert!(!has_secret(&records) && lines(&records)[1]["segment"]["draft"] == "안녕");
        // 기록을 지우면 무엇인지 모르는 줄까지 파일째 지운다.
        let (mut records, _dir) = written(&[NEW_HEAD, secret, r#"{"someday":"비밀"}"#]);
        assert!(records.delete(1).unwrap());
        records.empty_trash();
        assert!(!records.path(1).exists() && !records.trash(1).exists());
    }

    /// 뒷부분을 자르면 되돌릴 수 있는 동안만 남는다.
    #[test]
    fn a_trimmed_ending_is_gone_once_it_cannot_be_put_back() {
        let at = |id: i32, started_at: u64, text: &str| {
            format!(
                r#"{{"segment":{{"id":{id},"state":"done","text":"{text}","audio_ms":1000,"started_at":{started_at},"draft":"{text}"}}}}"#
            )
        };
        let head = r#"{"head":{"id":1,"source":"watch","ended":50000}}"#;
        let (mut records, dir) = written(&[head, &at(0, 1000, "회의"), &at(1, 90_000, "비밀")]);
        records.edit(1, |record| assert!(record.trim())).unwrap().unwrap();
        assert_eq!(records.load(1).unwrap().segments.len(), 1);
        records.edit(1, |record| assert!(record.untrim())).unwrap().unwrap();
        assert_eq!(records.load(1).unwrap().segments[1].text, "비밀");
        records.edit(1, |record| assert!(record.trim())).unwrap().unwrap();
        records.settle_rest(1).unwrap();
        let text = fs::read_to_string(records.path(1)).unwrap();
        assert!(!text.contains("비밀") && text.contains(r#""draft":"회의""#) && text.contains("watch"), "{text}");
        drop(dir);
    }

    /// 무엇인지 모르는 줄은 글을 고치거나 지우면 버린다.
    #[test]
    fn an_unknown_line_goes_with_the_text() {
        let (ending, other) = (
            r#"{"segment":{"id":1,"state":"done","text":"끝","audio_ms":1000,"started_at":90000}}"#,
            r#"{"someday":"끝"}"#,
        );
        let start = r#"{"segment":{"id":0,"state":"done","text":"처음","audio_ms":1000,"started_at":1000}}"#;
        let open = || written(&[r#"{"head":{"id":1,"ended":50000}}"#, start, ending, other]);
        let has = |records: &Records| lines(records).iter().any(|line| line.get("someday").is_some());
        let (mut records, _dir) = open();
        records.edit(1, |record| set_name(&mut record.names, 1, "지수")).unwrap();
        assert!(has(&records));
        records.edit(1, |record| record.segments[0].text = "다음".to_owned()).unwrap();
        assert!(!has(&records));
        let (mut records, _dir) = open();
        records.edit(1, |record| drop(record.segments.pop())).unwrap();
        assert!(!has(&records));
        // 잘라 낸 것을 되돌릴 수 있는 동안에는 남긴다.
        let (mut records, _dir) = open();
        records.edit(1, |record| assert!(record.trim())).unwrap();
        assert!(has(&records));
        records.settle_rest(1).unwrap();
        assert!(!has(&records) && lines(&records).len() == 2);
    }

    /// 잘라 낸 뒷부분에 모르는 값이 있어도 지울 때가 되면 지운다.
    #[test]
    fn a_trimmed_ending_with_unknown_values_is_deleted_too() {
        let start = r#"{"segment":{"id":0,"state":"done","text":"처음"}}"#;
        let rest = |segments: &str| {
            format!(r#"{{"head":{{"id":1,"rest":{{"ended":5,"segments":{segments},"tape_ms":null}}}}}}"#)
        };
        let ending = rest(r#"[{"id":1,"state":"someday","text":"비밀"}]"#);
        let read = parse_lines(1, ending.as_bytes()).0;
        assert_eq!(read.rest.unwrap().segments[0].text, "비밀");
        // 지난 실행이 자른 것은 켤 때 지운다.
        let (records, _dir) = written(&[&ending, start]);
        assert!(!fs::read_to_string(records.path(1)).unwrap().contains("비밀"));
        // 끝내 읽지 못하면 다음에 고칠 때 버린다.
        let (mut records, _dir) = written(&[&rest(r#""비밀""#), start]);
        records.edit(1, |_| ()).unwrap();
        assert!(!fs::read_to_string(records.path(1)).unwrap().contains("비밀"));
    }

    /// 쓰다가 끊긴 줄과 깨진 줄은 남기지 않는다.
    #[test]
    fn broken_lines_are_dropped_when_the_record_changes() {
        let (mut records, _dir) = written(&[NEW_HEAD, r#"{"segment":{"id":3,"te"#, "\0\0", "[1]", NEW_SEGMENT]);
        records.edit(1, |_| ()).unwrap().unwrap();
        assert_eq!(lines(&records).len(), 2);
    }

    /// 모르는 값이 없으면 파일은 전과 같다.
    #[test]
    fn a_record_of_this_version_is_written_as_before() {
        let (dir, whole) = (tempdir().unwrap(), record(1, &["하나", "둘"]));
        let mut records = Records::open(dir.path());
        records.save(&whole).unwrap();
        let text = fs::read_to_string(records.path(1)).unwrap();
        assert_eq!(text, head(&whole) + &segment_line(&whole.segments[0]) + &segment_line(&whole.segments[1]));
        records.edit(1, |_| ()).unwrap().unwrap();
        assert_eq!(fs::read_to_string(records.path(1)).unwrap(), text);
    }

    #[test]
    fn a_sound_that_cannot_be_deleted_keeps_its_text() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&record(1, &["글"])).unwrap();
        // 폴더의 자리에 파일이 있으면 지울 수 없다.
        let sound = dir.path().join("audio/1");
        fs::create_dir_all(dir.path().join("audio")).unwrap();
        fs::write(&sound, "").unwrap();
        assert!(records.save(&record(1, &[])).is_err());
        assert!(!records.expire(Keep::Never, u64::MAX, &[]));
        assert_eq!((ids(&records), records.load(1).unwrap().segments.len()), (vec![1], 1));
        fs::remove_file(&sound).unwrap();

        // 둘 가운데 하나만 옮겼으면 처음으로 되돌린다.
        say(&mut records, 1, 1600);
        let blocked = dir.path().join("records/1.trash");
        fs::create_dir_all(blocked.join("in the way")).unwrap();
        assert!(records.delete(1).is_err());
        assert_eq!((ids(&records), records.tape_ms(1)), (vec![1], 100));
        fs::remove_dir_all(&blocked).unwrap();
        records.delete(1).unwrap();
        fs::create_dir_all(sound.join(TAPE)).unwrap();
        assert!(records.restore().is_err());
        assert_eq!(names(dir.path())[0], ["1.trash"]);
        fs::remove_dir_all(&sound).unwrap();
        assert!(records.restore().unwrap());
        assert_eq!((ids(&records), records.tape_ms(1)), (vec![1], 100));

        // 버리지 못한 기록은 목록에 나와 다시 지울 수 있다.
        records.append(&record(2, &["글"]), &segment(0, "글")).unwrap();
        records.list_again(2);
        assert_eq!(ids(&records), [2, 1]);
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
    fn the_own_mark_is_kept_and_can_be_cleared() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&record(1, &["글"])).unwrap();
        for own in [Some(2), None] {
            records.edit(1, |record| record.own = own).unwrap();
            assert_eq!(Records::open(dir.path()).load(1).unwrap().own, own);
        }
    }

    #[test]
    fn the_file_of_a_record_is_kept_with_it() {
        let dir = tempdir().unwrap();
        let file = Origin {
            name: "회의.m4a".to_owned(),
            length_ms: 9000,
            done_ms: 4000,
            done: false,
            keep: true,
            again: None,
        };
        let mut records = Records::open(dir.path());
        records.save(&Record { file: Some(file.clone()), tape_ms: 9000, ..record(1, &["글"]) }).unwrap();
        records.save(&record(2, &["말"])).unwrap();
        let read = Records::open(dir.path()).load(1).unwrap();
        // 소리의 길이는 소리 파일이 정한다.
        assert_eq!((read.file, read.tape_ms), (Some(file), 0));
        let spoken = fs::read_to_string(dir.path().join("records/2.jsonl")).unwrap();
        assert!(!spoken.contains("file") && !spoken.contains("at_ms"), "{spoken}");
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
        records.append(&talk, &Segment { labeling: true, ..segment(0, "글") }).unwrap();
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
        assert!(records.edit(1, |record| set_name(&mut record.names, 1, "민지")).unwrap().is_none());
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
        // 잘라서 짧아져도 말한 만큼은 그대로다.
        records.save(&record(1, &["하나"])).unwrap();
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
    fn speakers_are_found_by_their_names_in_every_language() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        let mut spoken = record(1, &["네", "좋아요"]);
        for (segment, speaker) in spoken.segments.iter_mut().zip(1..) {
            segment.audio_ms = 5000;
            segment.turns = vec![SpeakerTurn { speaker, start_ms: 0, end_ms: 5000 }];
        }
        spoken.names = vec![(2, "Mina".to_owned())];
        records.save(&spoken).unwrap();
        let found = ["화자 1", "speaker 1", "mina", "speaker 2"].map(|query| records.search(query).len());
        assert_eq!(found, [1, 1, 1, 0]);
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
        let mut names = |name| records.edit(1, |record| set_name(&mut record.names, 2, name)).unwrap().unwrap().names;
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
        let sound = |records: &mut Records, id| fs::write(records.make_tape(id).unwrap(), "").unwrap();
        let acts = [Write, Save, Delete, Restore, Clear, Expire];
        // 하는 일 세 가지와, 읽은 것을 넣는 때. 앞의 수만큼 한 뒤에 읽고, 다시 그만큼 한 뒤에 넣는다.
        let orders: Vec<_> = (0..6 * 6 * 6).map(|at| [at / 36, at / 6 % 6, at % 6].map(|at: usize| acts[at])).collect();
        let check = |order: [Act; 3]| {
            for (listed, parsed, put) in
                (0..=3).flat_map(|a| (a..=3).flat_map(move |b| (b..=3).map(move |c| (a, b, c))))
            {
                let name = format!("{order:?} listed={listed} parsed={parsed} put={put}");
                let dir = tempdir().unwrap();
                let mut before = Records::open(dir.path());
                [DAY, 8 * DAY, 9 * DAY].iter().for_each(|&id| sound(&mut before, id));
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
                            sound(&mut records, 10 * DAY);
                            records.append(&record(10 * DAY, &["새"]), &segment(0, "새")).unwrap();
                            new = Some("새");
                        }
                        Save => {
                            sound(&mut records, 10 * DAY);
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
                records.end_reading(reader.unwrap().is_whole());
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
                let [texts, sounds] = names(dir.path());
                assert_eq!(texts, sounds, "{name}");
                assert_eq!(previews(&Records::open(dir.path())), expected(new), "{name}");
                let [texts, sounds] = names(dir.path());
                assert_eq!(texts, sounds, "{name}");
            }
        };
        // 순서마다 폴더가 따로 있다. 파일을 쓰기를 기다리는 시간이 길어 여러 스레드가 나눠 본다.
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        std::thread::scope(|scope| {
            for part in orders.chunks(orders.len().div_ceil(threads)) {
                scope.spawn(move || part.iter().copied().for_each(check));
            }
        });
    }
}
