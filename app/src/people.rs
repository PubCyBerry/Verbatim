//! 이름을 붙인 사람의 목소리([`People`])를 앱 내부 저장소에 저장한다.
//!
//! 기록과 다른 파일에 두므로 기록을 지워도 남는다. 새 휴대폰으로 옮기지 않는다(`app/android/res/xml/data_extraction.xml`).

use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use verbatim_core::{
    keyed::Key,
    people::{People, Removed},
};

use crate::prefs::{read, save};

const FILE: &str = "people.json";

pub struct Voices {
    path: PathBuf,
    people: Mutex<People>,
    /// 마지막에 목록에서 지운 사람. 되돌릴 때까지 메모리에만 있다.
    removed: Mutex<Option<Removed>>,
}

impl Voices {
    /// `dir`은 앱 내부 저장소의 `files` 폴더.
    pub fn open(dir: &Path, key: Key) -> Self {
        let path = dir.join(FILE);
        let people = Mutex::new(read::<People>(&path).unwrap_or_default().unlock(key));
        Self { path, people, removed: Mutex::default() }
    }

    pub fn is_broken(&self) -> bool {
        self.people.is_poisoned() || self.removed.is_poisoned()
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        let removed = self.change(|people| people.remove(name))?;
        *self.removed.lock().unwrap() = removed;
        Ok(())
    }

    /// 마지막에 지운 사람을 되돌린다.
    pub fn restore(&self) -> io::Result<()> {
        let mut removed = self.removed.lock().unwrap();
        let Some(person) = removed.clone() else { return Ok(()) };
        self.change(|people| people.restore(person))?;
        *removed = None;
        Ok(())
    }

    /// 되돌릴 수 없게 한다.
    pub fn forget_removed(&self) {
        *self.removed.lock().unwrap() = None;
    }

    pub fn read<R>(&self, read: impl FnOnce(&People) -> R) -> R {
        read(&self.people.lock().unwrap())
    }

    /// 바꾸고 저장한다. 저장하지 못하면 바꾸기 전으로 되돌린다.
    pub fn change<R>(&self, change: impl FnOnce(&mut People) -> R) -> io::Result<R> {
        let mut people = self.people.lock().unwrap();
        let before = people.clone();
        let result = change(&mut people);
        if *people != before {
            save(&self.path, &*people).inspect_err(|_| *people = before)?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;
    use verbatim_core::{
        people::{By, Voice},
        record::Record,
    };

    use super::*;
    use crate::records::Records;

    /// 다시 열어도 같은 열쇠.
    fn key() -> Key {
        Key::from_bytes(&[7; Key::LEN]).unwrap()
    }

    fn name(voices: &Voices, talk: u64, name: &str) {
        let voice = Voice { model: "ears".to_owned(), traits: vec![0.25, -1.5], ms: 1_000 };
        assert!(voices.change(|people| people.name(talk, 1, name, By::User, Some(voice))).unwrap());
    }

    fn known(voices: &Voices) -> Vec<String> {
        voices.read(|people| people.known().into_iter().map(|person| person.name).collect())
    }

    #[test]
    fn prints_outlive_the_records_and_restarts_but_not_a_removal() {
        let dir = tempdir().unwrap();
        let mut records = Records::open(dir.path());
        records.save(&Record { id: 1_234_567, talk: Some(7), ..Record::default() }).unwrap();
        let voices = Voices::open(dir.path(), key());
        name(&voices, 7, "서연");
        name(&voices, 7, "준호");
        let file = || fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!file().contains("1234567"), "the time of the talk must not be kept");
        records.clear().unwrap();
        let voices = Voices::open(dir.path(), key());
        assert_eq!(known(&voices), ["준호"]);
        assert_eq!(voices.read(|people| people.voices("ears")[0].1[0].traits.clone()), [0.25, -1.5]);

        voices.remove("준호").unwrap();
        assert!(!file().contains("준호") && !file().contains("0.25"));
        assert!(known(&Voices::open(dir.path(), key())).is_empty());
        voices.restore().unwrap();
        voices.restore().unwrap();
        assert_eq!(known(&Voices::open(dir.path(), key())), ["준호"]);
        voices.remove("준호").unwrap();
        voices.forget_removed();
        voices.restore().unwrap();
        assert!(known(&voices).is_empty());
    }

    #[test]
    fn a_change_that_cannot_be_saved_is_taken_back() {
        let dir = tempdir().unwrap();
        let voices = Voices::open(&dir.path().join("missing"), key());
        let voice = Voice { model: String::new(), traits: Vec::new(), ms: 0 };
        assert!(voices.change(|people| people.name(1, 1, "서연", By::User, Some(voice))).is_err());
        assert!(known(&voices).is_empty());
    }

    #[test]
    fn prints_are_not_moved_to_a_new_phone() {
        let rules = include_str!("../android/res/xml/data_extraction.xml");
        let (_, moved) = rules.split_once("<device-transfer>").unwrap();
        assert!(moved.contains(&format!("path=\"{FILE}\"")));
        // 저장하다가 앱이 끝나면 남는 파일.
        assert!(moved.contains("path=\"people.tmp\""));
    }
}
