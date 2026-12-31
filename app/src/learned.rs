//! 음성 키보드의 자판이 배운 것과, 사용자가 고친 낱말에서 배운 것을 앱 내부 저장소에 저장한다.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use verbatim_core::{
    keyed::Key,
    keys::{Memory, Shared},
    lessons::Lessons,
};

use crate::{
    key,
    prefs::{read, save},
};

const LEARNED: &str = "learned.json";
const LESSONS: &str = "lessons.json";

pub struct Learned {
    pub memory: Shared,
    /// 파일을 쓰는 동안 잡는다. 지우기 전에 떼어 둔 사본이 지운 뒤에 저장되면 지운 낱말이 되살아난다.
    path: Mutex<PathBuf>,
    lessons: Mutex<Lessons>,
    lessons_path: PathBuf,
    /// `lessons`의 해시에 섞는 값.
    pub key: Key,
}

impl Learned {
    /// `dir`은 앱 내부 저장소의 `files` 폴더.
    pub fn open(dir: &Path) -> Self {
        let path = dir.join(LEARNED);
        let memory = read::<Memory>(&path).unwrap_or_default().into();
        let lessons_path = dir.join(LESSONS);
        let key = key::open(dir);
        let lessons = Mutex::new(read::<Lessons>(&lessons_path).unwrap_or_default().unlock(&key));
        Self { memory, path: Mutex::new(path), lessons, lessons_path, key }
    }

    /// lock을 잡은 채 panic이 나서 더 쓸 수 없는지 여부. 새 lock을 더하면 여기에도 넣는다.
    pub fn is_broken(&self) -> bool {
        self.memory.is_broken() || self.path.is_poisoned() || self.lessons.is_poisoned()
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
        let path = self.path.lock().unwrap();
        let Some(memory) = self.memory.take_changed() else { return Ok(()) };
        save(&path, &memory).inspect_err(|_| self.memory.touch())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;
    use verbatim_core::keys::{Code, Cursor, Editor, Keys, Language};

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

    fn file(dir: &Path) -> String {
        fs::read_to_string(dir.join(LEARNED)).unwrap_or_default()
    }

    fn blank() -> serde_json::Value {
        serde_json::to_value(Memory::default()).unwrap()
    }

    #[test]
    fn learned_words_survive_a_restart() {
        let dir = tempdir().unwrap();
        let learned = Learned::open(dir.path());
        type_by_hand(&learned.memory, PLAIN, 0, "hello ");
        type_by_hand(&learned.memory, PLAIN, 0, "hello world ");
        learned.save().unwrap();
        assert!(file(dir.path()).contains("hello"));
        let learned = Learned::open(dir.path());
        assert!(learned.memory.has_words());

        learned.memory.forget_words();
        learned.save().unwrap();
        assert!(!file(dir.path()).contains("hello") && !Learned::open(dir.path()).memory.has_words());
    }

    #[test]
    fn secrets_never_reach_the_file() {
        // 비밀번호, 보이는 비밀번호, 웹의 비밀번호, 이메일, 주소, 제안하지 말라는 곳, 배우지 말라는 곳.
        let fields = [(0x81, 0), (0x91, 0), (0xe1, 0), (0x21, 0), (0x11, 0), (0x8_0001, 0), (PLAIN, 0x0100_0000)];
        for (input_type, ime_options) in fields {
            let dir = tempdir().unwrap();
            let learned = Learned::open(dir.path());
            type_by_hand(&learned.memory, input_type, ime_options, "correct horse ");
            type_by_hand(&learned.memory, input_type, ime_options, "correct horse ");
            type_by_hand(&learned.memory, input_type, ime_options, "hunter2 482913 ");
            learned.save().unwrap();
            let saved = file(dir.path());
            for secret in ["correct", "horse", "hunter", "482913"] {
                assert!(!saved.contains(secret), "{input_type:#x} {ime_options:#x} {saved}");
            }
            // 마지막에 쓴 자판의 언어 말고는 아무것도 배우지 않아, 이어 누른 글쇠의 횟수로도 짐작할 수 없다.
            let mut left = read::<serde_json::Value>(&dir.path().join(LEARNED)).unwrap_or_else(blank);
            left["latin"] = false.into();
            assert_eq!(left, blank(), "{input_type:#x} {ime_options:#x}");
        }
    }

    #[test]
    fn a_password_typed_once_in_a_plain_field_never_reaches_the_file() {
        let dir = tempdir().unwrap();
        let learned = Learned::open(dir.path());
        learned.memory.learn("the password");
        learned.save().unwrap();
        let before = read::<serde_json::Value>(&dir.path().join(LEARNED)).unwrap();
        type_by_hand(&learned.memory, PLAIN, 0, "the correcthorse ");
        learned.save().unwrap();
        assert!(!file(dir.path()).contains("correct"));
        // "the"를 다시 적은 것 말고는 글에서 배운 것이 같다.
        let blank = Learned::open(&dir.path().join("blank"));
        blank.memory.learn("the password");
        type_by_hand(&blank.memory, PLAIN, 0, "the ");
        let expected = serde_json::to_value(blank.memory.take_changed().unwrap()).unwrap();
        let after = read::<serde_json::Value>(&dir.path().join(LEARNED)).unwrap();
        assert_eq!(after["words"]["list"], expected["words"]["list"]);
        assert_eq!(
            (&after["aim"]["latin"], &after["aim"]["hangul"]),
            (&expected["aim"]["latin"], &before["aim"]["hangul"])
        );

        type_by_hand(&learned.memory, PLAIN, 0, "correcthorse ");
        learned.save().unwrap();
        assert!(file(dir.path()).contains("correcthorse"));
    }

    #[test]
    fn codes_in_plain_text_never_reach_the_file() {
        let dir = tempdir().unwrap();
        let learned = Learned::open(dir.path());
        type_by_hand(&learned.memory, PLAIN, 0, "code ");
        type_by_hand(&learned.memory, PLAIN, 0, "code 482913 and ab12cd ");
        learned.memory.learn("인증 번호는 482913, 공일공 일이삼사 오육칠팔입니다. 구이 이사 삼일.");
        learned.save().unwrap();
        let saved = file(dir.path());
        assert!(saved.contains("code") && saved.contains("번호는"));
        for secret in ["482913", "ab12cd", "공일공", "일이삼사", "구이", "이사", "삼일"] {
            assert!(!saved.contains(secret), "{secret} {saved}");
        }
    }

    #[test]
    fn words_that_could_not_be_saved_are_saved_later() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("files");
        let learned = Learned::open(&folder);
        learned.memory.learn("받아쓴 글");
        learned.save().unwrap_err();
        fs::create_dir(&folder).unwrap();
        learned.save().unwrap();
        assert!(file(&folder).contains("받아쓴"));
    }
}
