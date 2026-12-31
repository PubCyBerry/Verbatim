//! 글과 녹음을 다른 앱으로 보낸다.

use std::{fs::File, io, thread};

use verbatim_core::{
    fmt, say,
    send::{LONG, Parcel},
    state::State,
};
use verbatim_engine::error;

use super::{Controller, spawn};
use crate::{
    platform::{self, Outgoing},
    sent::{self, Sent},
};

/// 복사본을 만든 뒤에도 남겨 두는 공간.
const SPARE: u64 = 500 << 20;

fn failed(e: &io::Error) -> String {
    error!("Verbatim", "could not make a copy to send: {e}");
    say::app::send_failed().to_owned()
}

impl Controller {
    /// 공유 창을 연다. 파일로 보내면 복사본을 만들고 [`sent::KEPT`] 뒤에 지운다.
    pub(super) fn send_out(&'static self, parcel: Parcel) {
        // 긴 녹음을 복사하는 동안 화면의 다른 명령이 기다리지 않게 한다.
        spawn("verbatim-send", move || {
            match self.pack(parcel) {
                Ok(outgoing) => platform::send(outgoing),
                Err(why) => return self.view.notice(why),
            }
            thread::sleep(sent::KEPT);
            sent::tidy(&self.dirs.external, sent::KEPT);
        });
    }

    /// 공유 창에 넘길 것을 만든다. 보낼 수 없으면 사용자에게 알릴 까닭을 돌려준다.
    fn pack(&self, parcel: Parcel) -> Result<Outgoing, String> {
        match parcel {
            Parcel::Text { text, .. } if text.chars().nth(LONG).is_none() => Ok(Outgoing::Text(text)),
            Parcel::Text { name, text } => {
                let made = sent::put(&self.dirs.external, &name, "txt", text.as_bytes(), u64::MAX);
                made.map(Outgoing::File).map_err(|e| failed(&e))
            }
            Parcel::Sound { record, name } => self.copy_sound(record, &name).map(Outgoing::File),
        }
    }

    /// 기록 `record`의 소리를 복사한다.
    fn copy_sound(&self, record: u64, name: &str) -> Result<Sent, String> {
        let writing = |s: &State| {
            s.taping && s.session.as_ref().is_some_and(|session| session.record == record)
                || s.importing.as_ref().is_some_and(|file| file.record == record)
        };
        if self.view.read(writing) {
            return Err(say::app::send_later().to_owned());
        }
        self.settle_trimmed(record)?;
        let tape = || self.records.lock().unwrap().tape(record).ok_or_else(say::app::no_tape_to_send);
        let file = File::open(tape()?).map_err(|e| failed(&e))?;
        let bytes = file.metadata().map_err(|e| failed(&e))?.len();
        if let Some(short @ 1..) = (bytes + SPARE).checked_sub(platform::free_bytes(&self.dirs.external)) {
            return Err(say::app::free_up(&fmt::bytes(short)));
        }
        // 그 사이에 이어서 말해도 지금까지의 소리만 보낸다.
        let made = sent::put(&self.dirs.external, name, "wav", file, bytes).map_err(|e| failed(&e))?;
        // 복사하는 동안 기록을 지웠으면 보내지 않는다.
        tape().inspect_err(|_| sent::clear(&self.dirs.external))?;
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;
    use verbatim_core::{
        audio::{encode_pcm, wav_header},
        import::Importing,
        ipc::Command,
        record::Record,
        state::{Segment, SegmentState},
    };

    use super::*;
    use crate::platform::Dirs;

    fn controller() -> (&'static Controller, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let (files, external) = (folder("files"), folder("external"));
        let dirs = Dirs { files, external, models: folder("models"), native_libs: folder("libs") };
        let controller = Controller::start(dirs, "1.0.0");
        controller.settle();
        (controller, dir)
    }

    fn sound(name: &str) -> Parcel {
        Parcel::Sound { record: 7, name: name.to_owned() }
    }

    #[test]
    fn only_long_text_becomes_a_file() {
        let (controller, _dir) = controller();
        let pack = |text: String| controller.pack(Parcel::Text { name: "요약".to_owned(), text }).unwrap();
        let short = "가".repeat(LONG);
        assert_eq!(pack(short.clone()), Outgoing::Text(short.clone()));
        let long = short + "나";
        let Outgoing::File(sent) = pack(long.clone()) else { panic!("it is too long") };
        assert_eq!(sent.name, "요약.txt");
        assert_eq!(fs::read_to_string(sent::find(&controller.dirs.external, &sent.token).unwrap()).unwrap(), long);
    }

    #[test]
    fn the_sound_of_a_record_is_copied_while_the_record_is_there() {
        let (controller, _dir) = controller();
        assert_eq!(controller.pack(sound("회의")), Err("녹음이 없습니다".to_owned()));
        let segment = Segment { id: 0, state: SegmentState::Done, text: "글".to_owned(), ..Segment::default() };
        let record = Record { id: 7, segments: vec![segment], ..Record::default() };
        controller.records.lock().unwrap().save(&record).unwrap();
        let path = controller.records.lock().unwrap().make_tape(7).unwrap();
        let mut bytes = wav_header(16_000).to_vec();
        encode_pcm(&vec![0.25; 16_000], &mut bytes);
        fs::write(&path, &bytes).unwrap();

        let Ok(Outgoing::File(sent)) = controller.pack(sound("회의 15:30")) else { panic!("there is a sound") };
        assert_eq!(sent.name, "회의 15 30.wav");
        assert_eq!(fs::read(sent::find(&controller.dirs.external, &sent.token).unwrap()).unwrap(), bytes);
        // 소리를 적고 있는 기록은 끝난 뒤에 보낸다.
        controller.view.update(|s| s.importing = Some(Importing { record: 7, ..Importing::default() }));
        assert!(controller.pack(sound("회의")).unwrap_err().contains("마친 뒤에"));
        controller.view.update(|s| s.importing = None);
        // 기록을 모두 지우면 보낸 복사본도 지운다.
        controller.act(Command::ClearRecords);
        assert_eq!(sent::find(&controller.dirs.external, &sent.token), None);
        assert_eq!(controller.pack(sound("회의")), Err("녹음이 없습니다".to_owned()));
    }

    /// 보낸 뒤 앱이 끝나면 지우던 스레드도 없어지므로, 다시 열 때 한 시간이 지난 복사본을 지운다.
    #[cfg(unix)]
    #[test]
    fn copies_older_than_an_hour_are_removed_when_the_app_opens() {
        let (first, dir) = controller();
        let external = &first.dirs.external;
        let [old, new] = ["옛것", "새것"].map(|name| sent::put(external, name, "txt", &b"a"[..], 1).unwrap());
        assert_eq!(sent::KEPT.as_secs(), 60 * 60);
        let folder = sent::find(external, &old.token).unwrap().parent().unwrap().to_owned();
        let past = std::time::SystemTime::now() - sent::KEPT;
        File::open(folder).unwrap().set_modified(past).unwrap();
        // 아직 열어 둔 앱에서는 그대로 있다.
        assert!(sent::find(external, &old.token).is_some());
        let dirs = Dirs { external: dir.path().join("external"), ..first.dirs.clone() };
        let again = Controller::start(dirs, "1.0.0");
        assert_eq!(sent::find(&again.dirs.external, &old.token), None);
        assert!(sent::find(&again.dirs.external, &new.token).is_some());
    }
}
