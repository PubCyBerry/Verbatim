//! 시스템의 파일 고르기에서 받은 파일을 앱으로 복사해 받아쓰기 시작한다.
//!
//! 클라우드에 있는 파일은 앞뒤로 옮겨 다니며 읽지 못할 수 있어 사본을 만든다. 사본은 받아쓰는 동안만 둔다. 도중에 앱이 끝나면 다음에 시작할 때
//! 지운다.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};

use verbatim_core::{
    fmt,
    import::{Importing, Origin, Step},
    record::Record,
};
use verbatim_engine::{error, info};

use super::{Controller, spawn};
use crate::platform::{self, Picked};

/// 사본을 두는 폴더. 받아쓰는 파일이 하나이므로 사본도 하나다.
const FOLDER: &str = "importing";

/// 사본을 만든 뒤에도 남겨 두는 공간. 글과 다른 앱이 쓸 자리다.
const SPARE: u64 = 500 << 20;

/// 한 번에 옮기는 크기. 이만큼 옮길 때마다 남은 공간과 멈추기를 본다.
const PIECE: usize = 1 << 20;

/// 사본의 최대 크기. 끝나지 않는 파일을 보내는 앱이 저장 공간을 다 쓰지 못하게 한다. WAV의 최대 크기에 가깝다.
const MOST: u64 = 4_000_000_000;

/// 보내는 앱이 아무것도 보내지 않을 때 멈추기를 보는 간격.
const GLANCE: Duration = Duration::from_millis(200);

/// 이름을 알려 주지 않은 파일의 이름.
const NAMELESS: &str = "음성 파일";

/// 사본을 만들지 못한 까닭.
#[derive(Debug)]
enum Failure {
    /// 이만큼(바이트) 더 비워야 한다.
    Full(u64),
    /// [`MOST`]보다 크다.
    Large,
    Stopped,
    Io(io::Error),
}

/// 보내는 앱이 아무것도 보내지 않아도 멈출 수 있게 조금씩만 기다리며 읽는다.
struct Patient(File);

impl Read for Patient {
    fn read(&mut self, piece: &mut [u8]) -> io::Result<usize> {
        if !platform::wait_readable(&self.0, GLANCE) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.0.read(piece)
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl Controller {
    /// 파일을 고르는 창을 연다. 이미 받아쓰고 있으면 알린다.
    pub(super) fn pick_file(&self) {
        if self.view.read(|s| s.importing.is_some()) {
            return self.view.notice("이미 받아쓰고 있는 파일이 있습니다");
        }
        platform::pick_file();
    }

    /// 고른 파일을 열기 시작했다. 클라우드에 있으면 여는 데 오래 걸린다. 돌려준 표를 연 뒤에 [`import`](Self::import)에 넘긴다.
    pub fn expect_import(&self) -> u64 {
        let ticket = {
            let mut opening = self.importer.opening.lock().unwrap();
            opening.last += 1;
            let ticket = opening.last;
            opening.tickets.push(ticket);
            ticket
        };
        if self.view.read(|s| s.importing.is_none()) {
            self.start_copying();
        }
        ticket
    }

    /// 고른 파일을 열었다. 열지 못했으면 `None`이다.
    ///
    /// 여는 동안 또 고를 수 있어, 먼저 열린 것만 받아쓴다.
    pub fn import(&'static self, ticket: u64, picked: Option<Picked>) {
        let others = {
            let mut opening = self.importer.opening.lock().unwrap();
            let Some(at) = opening.tickets.iter().position(|known| *known == ticket) else {
                // 여는 동안 멈췄다. 진행은 그때 없앴다.
                return;
            };
            opening.tickets.remove(at);
            !opening.tickets.is_empty()
        };
        let taken = self.importer.taken.load(Ordering::SeqCst);
        let Some(picked) = picked else {
            self.view.notice("고른 파일을 열지 못했습니다");
            if !others && !taken {
                self.view.update(|s| s.importing = None);
            }
            return;
        };
        if self.importer.taken.swap(true, Ordering::SeqCst) {
            return self.view.notice("이미 받아쓰고 있는 파일이 있습니다");
        }
        self.importer.stopped.store(false, Ordering::SeqCst);
        // 고를 때 정한 번호로 화면이 기록을 열어 두었다. 앞의 파일이 남긴 것이면 새로 정한다.
        if !self.view.read(|s| s.importing.as_ref().is_some_and(|file| file.step == Step::Copying)) {
            self.start_copying();
        }
        spawn("verbatim-copy", move || {
            // 이름은 로그에 적지 않는다.
            info!("Verbatim", "picked a file: named={} bytes={:?}", picked.name.is_some(), picked.bytes);
            let name = picked.name.clone().filter(|name| !name.trim().is_empty());
            let name = name.unwrap_or_else(|| NAMELESS.to_owned());
            // `picked`는 끝까지 읽은 뒤에 버린다. 먼저 버리면 보내던 앱이 더 보내지 않는다.
            if !self.copy_and_transcribe(name, picked.file.try_clone(), picked.bytes, &|| picked.is_whole()) {
                self.release_import();
            }
        });
    }

    /// 이 파일을 고른 것처럼 받아쓴다. 이미 받아쓰고 있으면 false. 자동 시험이 쓴다.
    pub fn import_file(&'static self, name: String, file: File) -> bool {
        if self.importer.taken.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.importer.stopped.store(false, Ordering::SeqCst);
        self.start_copying();
        spawn("verbatim-copy", move || {
            if !self.copy_and_transcribe(name, Ok(file), None, &|| true) {
                self.release_import();
            }
        });
        true
    }

    /// 파일을 아직 놓지 않아 다음 파일을 받아쓸 수 없는지 여부.
    pub fn holds_import(&self) -> bool {
        self.importer.taken.load(Ordering::SeqCst)
    }

    /// 가져오는 중으로 보인다. 화면은 이 번호로 기록을 열고 다 받아쓸 때까지 그대로 두므로, 받아쓰기 시작한 뒤에도 같은 번호를 쓴다.
    fn start_copying(&self) {
        let record = self.reserve_record();
        self.view.update(|s| s.importing = Some(Importing { record, step: Step::Copying, ..Importing::default() }));
    }

    /// 가져오고 있는 파일의 빈 기록. 아직 받아쓰기 시작하지 않아 `sessions`에 없다.
    pub(super) fn copying_record(&self, id: u64) -> Option<Record> {
        let name = self.view.read(|s| {
            let file = s.importing.as_ref().filter(|file| file.record == id && file.step == Step::Copying);
            file.map(|file| file.name.clone())
        })?;
        Some(Record { id, file: Some(Origin { name, ..Origin::default() }), ..Record::default() })
    }

    /// 파일을 가져오는 것을 그만둔다. 아직 여는 중이면 열린 뒤에 버린다.
    pub(super) fn cancel_copying(&self) {
        if !self.view.read(|s| s.importing.as_ref().is_some_and(|file| file.step == Step::Copying)) {
            return;
        }
        if !self.importer.taken.load(Ordering::SeqCst) {
            self.importer.opening.lock().unwrap().tickets.clear();
        }
        self.view.update(|s| s.importing = None);
    }

    /// 사본을 만들어 받아쓰기 시작한다. 시작했으면 true. `told`는 다른 앱이 알려 준 크기이고, `is_whole`은 다 읽은 뒤에 온전히 받았는지 묻는다.
    fn copy_and_transcribe(
        &'static self,
        name: String,
        file: io::Result<File>,
        told: Option<u64>,
        is_whole: &dyn Fn() -> bool,
    ) -> bool {
        // 가져오는 동안 멈추면 진행이 없어지므로 번호를 먼저 읽어 둔다.
        let record = self.view.update(|s| {
            s.importing.as_mut().map(|file| {
                file.name.clone_from(&name);
                file.record
            })
        });
        let Some(record) = record else { return false };
        let path = copy_path(&self.dirs.files);
        // 없는 경로를 물으면 0을 돌려주므로 이미 있는 폴더로 묻는다.
        let free = || platform::free_bytes(&self.dirs.files);
        let stopped = || self.importer.stopped.load(Ordering::SeqCst);
        let copied = file.map_err(Failure::Io).and_then(|file| copy(&mut Patient(file), &path, told, &free, &stopped));
        let notice = match copied {
            Ok(bytes) if !is_whole() || told.is_some_and(|told| bytes < told) => {
                error!("Verbatim", "the file ended early: bytes={bytes} told={told:?}");
                "파일을 끝까지 가져오지 못했습니다. 다시 골라 주세요".to_owned()
            }
            Ok(_) => match File::open(&path)
                .map_err(|e| e.to_string())
                .and_then(|file| platform::open_sound(file).map_err(|e| e.to_string()))
            {
                Ok(_) if stopped() => return false,
                Ok(source) => return self.transcribe_file(record, name, source),
                Err(why) => {
                    info!("Verbatim", "could not open the sound: {why}");
                    why
                }
            },
            Err(Failure::Stopped) => return false,
            Err(Failure::Full(short)) => format!("저장 공간이 부족합니다. {}를 더 비워 주세요", fmt::bytes(short)),
            Err(Failure::Large) => "4 GB보다 큰 파일은 받아쓸 수 없습니다".to_owned(),
            Err(Failure::Io(e)) => {
                error!("Verbatim", "could not copy the file: {e}");
                "파일을 가져오지 못했습니다".to_owned()
            }
        };
        self.view.notice(notice);
        false
    }

    /// 파일을 받아쓰는 일이 끝났다. 사본을 지우고 다음 파일을 고를 수 있게 한다.
    pub(super) fn release_import(&self) {
        drop_copy(&self.dirs.files);
        // 그 사이에 다음 파일을 골랐으면 그것을 가져오는 중으로 보인다.
        if self.importer.opening.lock().unwrap().tickets.is_empty() {
            self.view.update(|s| s.importing = None);
        }
        self.importer.taken.store(false, Ordering::SeqCst);
    }
}

fn copy_path(files: &Path) -> PathBuf {
    files.join(FOLDER).join("sound")
}

/// 사본이 있으면 지운다. 앱을 시작할 때도 부른다.
pub(super) fn drop_copy(files: &Path) {
    match fs::remove_dir_all(files.join(FOLDER)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => error!("Verbatim", "could not remove the copy: {e}"),
        _ => {}
    }
}

/// `from`을 `to`에 옮기고 크기를 돌려준다. `told`는 다른 앱이 알려 준 크기로, 틀릴 수 있다.
fn copy(
    from: &mut impl Read,
    to: &Path,
    told: Option<u64>,
    free: &dyn Fn() -> u64,
    stopped: &dyn Fn() -> bool,
) -> Result<u64, Failure> {
    if told.is_some_and(|told| told > MOST) {
        return Err(Failure::Large);
    }
    let room = |bytes: u64| match (bytes + SPARE).checked_sub(free()) {
        None | Some(0) => Ok(()),
        Some(short) => Err(Failure::Full(short)),
    };
    room(told.unwrap_or(0))?;
    fs::create_dir_all(to.parent().expect("the copy is in a folder"))?;
    let (mut file, mut copied, mut piece) = (File::create(to)?, 0, vec![0; PIECE]);
    loop {
        if stopped() {
            return Err(Failure::Stopped);
        }
        let read = match from.read(&mut piece) {
            Ok(0) => return Ok(copied),
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        // 알려 준 크기보다 클 수 있으므로 옮기면서도 본다.
        if copied / PIECE as u64 != (copied + read as u64) / PIECE as u64 {
            room(read as u64)?;
        }
        if copied + read as u64 > MOST {
            return Err(Failure::Large);
        }
        file.write_all(&piece[..read])?;
        copied += read as u64;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use tempfile::tempdir;

    use super::*;

    const GIB: u64 = 1 << 30;

    fn controller() -> (&'static Controller, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, external) = (folder("files"), folder("external"));
        let dirs = platform::Dirs { files, external, models: folder("models"), native_libs: folder("libs") };
        let controller = Controller::start(dirs, "1.0.0");
        controller.settle();
        (controller, dir)
    }

    fn importing(controller: &Controller) -> Option<(u64, Step)> {
        controller.view.read(|s| s.importing.as_ref().map(|file| (file.record, file.step)))
    }

    fn picked(dir: &Path, name: &str) -> Picked {
        let path = dir.join(name);
        // 침묵이라 받아쓸 말이 없다.
        let mut bytes = verbatim_core::audio::wav_header(16_000).to_vec();
        bytes.resize(bytes.len() + 32_000, 0);
        fs::write(&path, bytes).unwrap();
        Picked { file: File::open(path).unwrap(), name: Some(name.to_owned()), bytes: None }
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        for _ in 0..6000 {
            if done() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("not in time: {what}");
    }

    #[test]
    fn the_record_keeps_its_number_from_the_moment_a_file_is_picked() {
        let (controller, dir) = controller();
        // 모델이 열리기를 기다리게 해, 받아쓰는 중인 때를 볼 수 있게 한다.
        let loading =
            verbatim_core::state::Engine::Loading { model: controller.view.settings().model, checking: false };
        controller.view.update(|s| s.engine = loading);
        let ticket = controller.expect_import();
        let (record, step) = importing(controller).unwrap();
        assert!(record > 0 && step == Step::Copying);
        assert_eq!(controller.copying_record(record).unwrap().id, record);
        controller.import(ticket, Some(picked(dir.path(), "one.wav")));
        until("it starts", || importing(controller).is_some_and(|(_, step)| step == Step::Resting));
        assert_eq!(importing(controller).unwrap().0, record);
        assert_eq!(controller.imported(record).unwrap().file.unwrap().name, "one.wav");
        // 그 사이에 또 고른 것은 받지 않고, 하던 것을 그대로 둔다.
        let ticket = controller.expect_import();
        controller.import(ticket, Some(picked(dir.path(), "two.wav")));
        assert_eq!(importing(controller).unwrap().0, record);
        controller.stop_import();
        until("it ends", || importing(controller).is_none() && !controller.importer.taken.load(Ordering::SeqCst));
        assert!(controller.imported(record).is_none() && !copy_path(&controller.dirs.files).exists());
        // 다음 파일은 다른 번호를 받는다.
        let ticket = controller.expect_import();
        assert!(importing(controller).unwrap().0 > record);
        controller.import(ticket, None);
        assert_eq!(importing(controller), None);
    }

    #[test]
    fn a_file_stopped_before_its_first_words_says_that_it_was_stopped() {
        let (controller, dir) = controller();
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = told.clone();
        controller.view.attach(Box::new(move |event| {
            let told = match event {
                verbatim_core::ipc::Event::Notice(text) => Some(text),
                verbatim_core::ipc::Event::State(state) if state.importing.is_none() => Some("gone".to_owned()),
                _ => None,
            };
            sink.lock().unwrap().extend(told);
        }));
        controller.set_visible(true);
        let loading =
            verbatim_core::state::Engine::Loading { model: controller.view.settings().model, checking: false };
        controller.view.update(|s| s.engine = loading);
        // 여는 동안과, 받아쓰기 시작해 첫 글을 기다리는 동안이다.
        for opened in [false, true] {
            let ticket = controller.expect_import();
            if opened {
                controller.import(ticket, Some(picked(dir.path(), "one.wav")));
                until("it starts", || importing(controller).is_some_and(|(_, step)| step == Step::Resting));
            }
            told.lock().unwrap().clear();
            controller.stop_import();
            until("it ends", || importing(controller).is_none() && !controller.importer.taken.load(Ordering::SeqCst));
            let told = told.lock().unwrap();
            assert_eq!(told.first().map(String::as_str), Some("파일 받아쓰기를 멈췄습니다"), "{opened} {told:?}");
            assert_eq!(told.iter().filter(|text| *text != "gone").count(), 1, "{opened} {told:?}");
        }
    }

    #[test]
    fn stopping_while_a_file_is_opened_drops_it() {
        let (controller, dir) = controller();
        for delete in [false, true] {
            let ticket = controller.expect_import();
            let (record, _) = importing(controller).unwrap();
            if delete {
                controller.delete_record(record);
            } else {
                controller.stop_import();
            }
            assert_eq!(importing(controller), None);
            controller.import(ticket, Some(picked(dir.path(), "late.wav")));
            assert_eq!(importing(controller), None);
            assert!(!controller.importer.taken.load(Ordering::SeqCst) && controller.imported(record).is_none());
        }
        // 느린 파일을 멈추고 다른 파일을 고르면, 새로 고른 것이 먼저 열려도 그것을 받아쓴다.
        let slow = controller.expect_import();
        controller.stop_import();
        let next = controller.expect_import();
        let (record, _) = importing(controller).unwrap();
        let name = || controller.last_import().and_then(|record| record.file).map(|file| file.name);
        // 받아쓰는 중인 때를 볼 수 있게, 모델이 열리기를 기다리게 한다.
        let loading =
            verbatim_core::state::Engine::Loading { model: controller.view.settings().model, checking: false };
        controller.view.update(|s| s.engine = loading);
        controller.import(next, Some(picked(dir.path(), "next.wav")));
        until("it starts", || importing(controller).is_some_and(|(_, step)| step == Step::Resting));
        controller.import(slow, Some(picked(dir.path(), "slow.wav")));
        assert_eq!((importing(controller).unwrap().0, name()), (record, Some("next.wav".to_owned())));
        controller.stop_import();
        until("it ends", || !controller.importer.taken.load(Ordering::SeqCst));
    }

    #[test]
    fn a_file_is_copied_whole() {
        let dir = tempdir().unwrap();
        let (bytes, path) = ((0..3 * PIECE + 7).map(|i| i as u8).collect::<Vec<_>>(), copy_path(dir.path()));
        for told in [None, Some(bytes.len() as u64), Some(1)] {
            let copied = copy(&mut &bytes[..], &path, told, &|| 2 * GIB, &|| false).unwrap();
            assert!(copied == bytes.len() as u64 && fs::read(&path).unwrap() == bytes);
        }
        drop_copy(dir.path());
        assert!(!path.exists());
        drop_copy(dir.path());
    }

    #[test]
    fn a_copy_stops_before_the_storage_is_full() {
        let dir = tempdir().unwrap();
        let path = copy_path(dir.path());
        // 크기를 알면 시작하기 전에 안다.
        let copied = copy(&mut &[0; 10][..], &path, Some(GIB), &|| GIB, &|| false);
        assert!(matches!(copied, Err(Failure::Full(short)) if short == SPARE) && !path.exists());
        // 모르거나 틀리게 알려 주면 옮기다가 안다.
        let left = Cell::new(SPARE + 3 * PIECE as u64);
        let free = || left.replace(left.get().saturating_sub(PIECE as u64));
        let copied = copy(&mut io::repeat(1).take(GIB), &path, None, &free, &|| false);
        assert!(matches!(copied, Err(Failure::Full(short)) if short > 0));
        assert!(fs::metadata(&path).unwrap().len() <= 4 * PIECE as u64);
    }

    #[test]
    fn a_stopped_or_broken_copy_says_so() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("gone"))
            }
        }
        let dir = tempdir().unwrap();
        let path = copy_path(dir.path());
        assert!(matches!(copy(&mut Broken, &path, None, &|| GIB, &|| false), Err(Failure::Io(_))));
        assert!(matches!(copy(&mut io::repeat(1), &path, None, &|| GIB, &|| true), Err(Failure::Stopped)));
        // 보내는 앱이 아무것도 보내지 않아도 멈춘다.
        struct Silent;
        impl Read for Silent {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::Interrupted.into())
            }
        }
        let looks = Cell::new(0);
        let stopped = || looks.replace(looks.get() + 1) == 3;
        assert!(matches!(copy(&mut Silent, &path, None, &|| GIB, &stopped), Err(Failure::Stopped)));
    }

    #[test]
    fn a_file_told_to_be_too_large_is_refused_before_it_is_copied() {
        let dir = tempdir().unwrap();
        let path = copy_path(dir.path());
        let copied = copy(&mut &[0; 10][..], &path, Some(MOST + 1), &|| u64::MAX, &|| false);
        assert!(matches!(copied, Err(Failure::Large)) && !path.exists());
    }
}
