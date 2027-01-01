//! 음성 키보드의 자판이 배운 것과 낱말의 통계, 사용자가 고친 낱말에서 배운 것을 앱 내부 저장소에 저장한다.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use verbatim_core::{
    habits::{File, Habits, Old, Version},
    keyed::Key,
    keys::{Memory, Shared},
    lessons::Lessons,
};

use crate::{
    key,
    prefs::{read, save},
};

const LEARNED: &str = "learned.json";
const HABITS: &str = "habits.json";
const LESSONS: &str = "lessons.json";

pub struct Learned {
    pub memory: Shared,
    /// 파일을 쓰는 동안 잡는다. 지우기 전에 떼어 둔 사본이 지운 뒤에 저장되면 지운 낱말이 되살아난다.
    dir: Mutex<PathBuf>,
    lessons: Mutex<Lessons>,
    lessons_path: PathBuf,
    /// `lessons`와 통계의 해시에 섞는 값.
    pub key: Key,
}

/// 1970년부터 센 날수.
fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() / 86_400)
}

/// 저장한 통계를 읽는다. 없으면 `learned.json`에 있던 `old`를 옮긴다.
fn open_habits(dir: &Path, key: Key, old: Option<Old>) -> Habits {
    let path = dir.join(HABITS);
    if !path.exists() {
        return old.map_or_else(|| Habits::restore(File::default(), key), |old| Habits::migrate(old, key));
    }
    if read::<Version>(&path).is_some_and(Version::is_newer) {
        return Habits::frozen(key);
    }
    Habits::restore(read(&path).unwrap_or_default(), key)
}

impl Learned {
    /// `dir`은 앱 내부 저장소의 `files` 폴더.
    pub fn open(dir: &Path) -> Self {
        let key = key::open(dir);
        let mut memory = read::<Memory>(&dir.join(LEARNED)).unwrap_or_default();
        let old = memory.take_words();
        let moved = old.is_some();
        let memory = Shared::new(memory, open_habits(dir, key, old));
        if moved {
            // 낱말이 없는 파일로 바꾼다. `save`는 통계를 저장한 뒤에만 이 파일을 쓴다.
            memory.touch();
        }
        memory.habits.turn(today());
        let lessons_path = dir.join(LESSONS);
        let lessons = Mutex::new(read::<Lessons>(&lessons_path).unwrap_or_default().unlock(&key));
        Self { memory, dir: Mutex::new(dir.to_owned()), lessons, lessons_path, key }
    }

    /// lock을 잡은 채 panic이 나서 더 쓸 수 없는지 여부. 새 lock을 더하면 여기에도 넣는다.
    pub fn is_broken(&self) -> bool {
        self.memory.is_broken() || self.dir.is_poisoned() || self.lessons.is_poisoned()
    }

    /// 사용자가 고친 낱말에서 배운 것을 읽는다.
    pub fn lessons<R>(&self, read: impl FnOnce(&Lessons) -> R) -> R {
        read(&self.lessons.lock().unwrap())
    }

    /// 배운 것을 바꾸고, `true`를 돌려주면 저장한다. 저장하지 못하면 바꾸기 전으로 되돌린다.
    pub fn change_lessons(&self, change: impl FnOnce(&mut Lessons) -> bool) -> io::Result<()> {
        let mut lessons = self.lessons.lock().unwrap();
        let before = lessons.clone();
        if !change(&mut lessons) {
            return Ok(());
        }
        save(&self.lessons_path, &*lessons).inspect_err(|_| *lessons = before)
    }

    /// 바뀐 것이 있으면 저장한다. 저장하지 못한 것은 다음에 다시 저장한다.
    pub fn save(&self) -> io::Result<()> {
        let dir = self.dir.lock().unwrap();
        self.memory.habits.turn(today());
        // 옛 형식에서 옮긴 통계를 먼저 저장해야, 도중에 종료되어도 낱말이 어느 한쪽에 남는다.
        if let Some(habits) = self.memory.habits.take_changed() {
            save(&dir.join(HABITS), &habits).inspect_err(|_| self.memory.habits.touch())?;
        }
        let Some(memory) = self.memory.take_changed() else { return Ok(()) };
        save(&dir.join(LEARNED), &memory).inspect_err(|_| self.memory.touch())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;
    use verbatim_core::{
        habits::Permit,
        keys::{Code, Cursor, Editor, Keys, Language},
        record::Source,
    };

    use super::*;

    const PLAIN: i32 = 0x1;

    /// 자판에서 영어와 숫자를 손으로 적는다.
    fn type_by_hand(memory: &Shared, input_type: i32, ime_options: i32, text: &str) {
        let mut keys = Keys::new(memory.clone());
        keys.set_number_row(true);
        keys.open(Editor::from_editor(input_type, ime_options), "", Cursor { start: 0, end: 0, composed: -1 });
        let mut now = 0;
        let mut press = |keys: &mut Keys, code| {
            let (x, y) = keys.board().find(code).unwrap_or_else(|| panic!("{code:?}")).rect.center();
            keys.down(0, x, y, now);
            keys.up(0, x, y, now + 40);
            now += 1000;
        };
        if keys.language() == Language::Hangul && keys.board().find(Code::Language).is_some() {
            press(&mut keys, Code::Language);
        }
        for c in text.chars() {
            press(&mut keys, if c == ' ' { Code::Space } else { Code::Char(c) });
        }
        keys.finish();
        keys.leave();
    }

    /// 배운 것을 저장한 두 파일.
    fn files(dir: &Path) -> String {
        [LEARNED, HABITS].map(|name| fs::read_to_string(dir.join(name)).unwrap_or_default()).concat()
    }

    fn blank() -> serde_json::Value {
        serde_json::to_value(Memory::default()).unwrap()
    }

    fn say(memory: &Shared, id: u64, text: &str) {
        memory.hear(&Permit::said_in_app(), Source::App, id, text);
    }

    #[test]
    fn learned_words_survive_a_restart() {
        let dir = tempdir().unwrap();
        let learned = Learned::open(dir.path());
        type_by_hand(&learned.memory, PLAIN, 0, "hello ");
        learned.save().unwrap();
        assert!(!files(dir.path()).contains("hello"));
        // 한 번 적은 것은 앱을 다시 열어도 안다.
        let learned = Learned::open(dir.path());
        type_by_hand(&learned.memory, PLAIN, 0, "hello world ");
        learned.save().unwrap();
        assert!(files(dir.path()).contains("hello") && !files(dir.path()).contains("world"));
        let learned = Learned::open(dir.path());
        assert!(learned.memory.has_words());

        learned.memory.forget_words(0);
        learned.save().unwrap();
        assert!(!files(dir.path()).contains("hello") && !Learned::open(dir.path()).memory.has_words());
    }

    #[test]
    fn secrets_never_reach_the_file() {
        // 비밀번호, 보이는 비밀번호, 웹의 비밀번호, 이메일, 주소, 제안하지 말라는 곳, 배우지 말라는 곳.
        let fields = [(0x81, 0), (0x91, 0), (0xe1, 0), (0x21, 0), (0x11, 0), (0x8_0001, 0), (PLAIN, 0x0100_0000)];
        for (input_type, ime_options) in fields {
            let dir = tempdir().unwrap();
            let learned = Learned::open(dir.path());
            for text in ["correct horse ", "correct horse ", "correct horse ", "hunter2 482913 "] {
                type_by_hand(&learned.memory, input_type, ime_options, text);
            }
            learned.save().unwrap();
            let saved = files(dir.path());
            for secret in ["correct", "horse", "hunter", "482913"] {
                assert!(!saved.contains(secret), "{input_type:#x} {ime_options:#x} {saved}");
            }
            // 해시도 남지 않는다. 마지막에 쓴 자판의 언어 말고는 아무것도 배우지 않아, 이어 누른 글쇠의 횟수로도 짐작할 수 없다.
            assert!(!learned.memory.has_words());
            let mut left = read::<serde_json::Value>(&dir.path().join(LEARNED)).unwrap_or_else(blank);
            left["latin"] = false.into();
            assert_eq!(left, blank(), "{input_type:#x} {ime_options:#x}");
        }
    }

    #[test]
    fn a_password_typed_in_a_plain_field_never_reaches_the_file_until_the_third_time() {
        let dir = tempdir().unwrap();
        let learned = Learned::open(dir.path());
        for _ in 0..2 {
            type_by_hand(&learned.memory, PLAIN, 0, "correcthorse ");
            learned.save().unwrap();
            assert!(!files(dir.path()).contains("correct"));
            // 이어 누른 글쇠의 횟수에도 남지 않는다.
            let saved = read::<serde_json::Value>(&dir.path().join(LEARNED)).unwrap();
            assert_eq!(
                (&saved["aim"]["latin"], &saved["aim"]["hangul"]),
                (&blank()["aim"]["latin"], &blank()["aim"]["hangul"])
            );
        }
        type_by_hand(&learned.memory, PLAIN, 0, "correcthorse ");
        learned.save().unwrap();
        assert!(files(dir.path()).contains("correcthorse"));
    }

    #[test]
    fn codes_in_plain_text_never_reach_the_file() {
        let dir = tempdir().unwrap();
        let learned = Learned::open(dir.path());
        for id in 1..=3 {
            type_by_hand(&learned.memory, PLAIN, 0, "code 482913 and ab12cd ");
            say(
                &learned.memory,
                id,
                "인증 번호는 482913, 공일공 일이삼사 오육칠팔입니다. 구이 이사 삼일. hong@example.com",
            );
        }
        learned.save().unwrap();
        let saved = files(dir.path());
        assert!(saved.contains("code") && saved.contains("번호는"));
        for secret in ["482913", "ab12cd", "공일공", "일이삼사", "구이", "이사", "삼일", "hong", "example"]
        {
            assert!(!saved.contains(secret), "{secret} {saved}");
        }
    }

    #[test]
    fn words_that_could_not_be_saved_are_saved_later() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("files");
        let learned = Learned::open(&folder);
        say(&learned.memory, 1, "받아쓴 글");
        say(&learned.memory, 2, "받아쓴 글");
        learned.save().unwrap_err();
        fs::create_dir(&folder).unwrap();
        learned.save().unwrap();
        assert!(files(&folder).contains("받아쓴"));
    }

    const OLD: &str = r#"{"latin":true,"emoji":["👍"],"words":{"list":[
        {"word":"회의","count":9,"next":[["자료",3]]},{"word":"자료","count":4},{"word":"한번","count":2}],
        "once":[1],"hidden":["안녕하세요"],"salt":5}}"#;

    #[test]
    fn old_words_move_to_the_new_file() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(LEARNED), OLD).unwrap();
        Learned::open(dir.path()).save().unwrap();
        let read_file = |name| fs::read_to_string(dir.path().join(name)).unwrap();
        assert!(!read_file(LEARNED).contains("words") && read_file(LEARNED).contains("👍"));
        assert!(read_file(HABITS).contains("회의") && read_file(HABITS).contains("안녕하세요"));
        assert!(!read_file(HABITS).contains("한번"));
        // 한 번 더 말하면 돌아온다. 다시 옮기지 않는다.
        let learned = Learned::open(dir.path());
        say(&learned.memory, 1, "한번");
        learned.save().unwrap();
        assert!(read_file(HABITS).contains("한번") && read_file(HABITS).contains("회의"));
    }

    #[test]
    fn old_words_stay_until_the_new_file_is_written() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(LEARNED);
        fs::write(&path, OLD).unwrap();
        // 임시 파일의 자리에 폴더가 있어 통계를 쓰지 못한다.
        let block = dir.path().join("habits.tmp");
        fs::create_dir(&block).unwrap();
        let learned = Learned::open(dir.path());
        say(&learned.memory, 1, "새로 한 말");
        learned.save().unwrap_err();
        assert_eq!(fs::read_to_string(&path).unwrap(), OLD);
        fs::remove_dir(&block).unwrap();
        learned.save().unwrap();
        assert!(files(dir.path()).contains("회의") && !fs::read_to_string(&path).unwrap().contains("회의"));
        // 통계만 쓰고 앱이 끝났으면 통계에 있는 것을 쓰고 옛것은 지운다.
        fs::write(&path, OLD.replace("회의", "옛말")).unwrap();
        Learned::open(dir.path()).save().unwrap();
        assert!(files(dir.path()).contains("회의") && !files(dir.path()).contains("옛말"));
    }

    /// 두 파일을 쓰는 어느 때에 앱이 끝나도, 다음에 열면 낱말이 한쪽에서 나온다.
    #[test]
    fn old_words_are_found_wherever_the_move_stopped() {
        let whole = tempdir().unwrap();
        fs::write(whole.path().join(LEARNED), OLD).unwrap();
        Learned::open(whole.path()).save().unwrap();
        let new = |name| fs::read_to_string(whole.path().join(name)).unwrap();
        // 통계를 쓰는 도중에는 임시 파일에만 일부가 있다.
        let half = new(HABITS)[..new(HABITS).len() / 2].to_owned();
        let stops: [(&str, &[(&str, &str)]); 4] = [
            ("before writing", &[]),
            ("while writing the counts", &[("habits.tmp", &half)]),
            ("after writing the counts", &[(HABITS, &new(HABITS))]),
            ("while writing the rest", &[(HABITS, &new(HABITS)), ("learned.tmp", "{")]),
        ];
        for (stop, written) in stops {
            let dir = tempdir().unwrap();
            fs::write(dir.path().join(LEARNED), OLD).unwrap();
            fs::copy(whole.path().join("habits.key"), dir.path().join("habits.key")).unwrap();
            for (name, text) in written {
                fs::write(dir.path().join(name), text).unwrap();
            }
            Learned::open(dir.path()).save().unwrap();
            let read_file = |name| fs::read_to_string(dir.path().join(name)).unwrap();
            assert!(read_file(HABITS).contains("회의") && read_file(HABITS).contains("자료"), "{stop}");
            assert!(!read_file(LEARNED).contains("회의") && read_file(LEARNED).contains("👍"), "{stop}");
        }
    }

    #[test]
    fn a_file_of_a_newer_app_is_not_written_over() {
        let dir = tempdir().unwrap();
        let newer = r#"{"version":99,"words":{"changed":true}}"#;
        fs::write(dir.path().join(HABITS), newer).unwrap();
        let learned = Learned::open(dir.path());
        say(&learned.memory, 1, "받아쓴 글");
        learned.save().unwrap();
        assert_eq!(fs::read_to_string(dir.path().join(HABITS)).unwrap(), newer);
    }
}
