//! 기록 파일을 adb로 꺼낸다. 기록은 앱만 읽을 수 있는 내부 저장소에 있으므로, adb가 읽을 수 있는 자동 시험의 폴더에 복사한다.
//!
//! 기록은 읽기만 하고, 결과에 받아쓴 글을 적지 않는다. 제어부를 만들지 않으므로 화면과 마이크, 모델을 쓰지 않는다. 꺼내는 방송은 시험판에만
//! 있다(xtask/src/class.rs의 `TRIAL`). 복사본을 지우는 일은 공개한 앱에서도 한다. 시험판을 쓰다가 바꿨을 수 있다.

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    time::Duration,
};

use verbatim_core::{inflate::sha256, record::Source, speaker::Cast};

use crate::records;

/// 복사본을 두는 가장 긴 시간.
pub const KEPT: Duration = Duration::from_secs(10 * 60);

/// `list`는 기록의 목록을, 기록의 번호는 그 기록의 복사본을 만들고, `clear`는 복사본을 모두 지운다. 로그에 적을 줄을 돌려준다.
///
/// `files`는 앱 내부 저장소, `external`은 앱 전용 외부 저장소다.
pub fn run(files: &Path, external: &Path, what: &str) -> Result<Vec<String>, String> {
    let (folder, out) = (files.join("records"), external.join("autotest"));
    tidy(files, external);
    match what {
        "list" => Ok(list(files)),
        "clear" => clear(&out),
        // 숫자만 받으므로 다른 폴더의 파일을 가리킬 수 없다.
        id => copy(&folder, &out, id.parse().map_err(|_| "it takes list, clear, or the number of a record")?),
    }
}

/// [`KEPT`]가 지난 복사본과, 원래 기록이 없어진 복사본을 지운다. 지우지 못한 것은 다음에 다시 지운다.
pub fn tidy(files: &Path, external: &Path) {
    let folder = files.join("records");
    for (path, id) in copies(&external.join("autotest")) {
        let age = path.metadata().and_then(|file| file.modified()).ok().and_then(|at| at.elapsed().ok());
        if age.is_none_or(|age| age >= KEPT) || !original(&folder, &id).exists() {
            let _ = fs::remove_file(path);
        }
    }
}

/// 복사본과 그 기록의 번호. 같은 폴더에 있는 자동 시험의 음성은 넣지 않는다.
fn copies(out: &Path) -> Vec<(PathBuf, String)> {
    let id = |path: &Path| {
        let name = path.file_name()?.to_str()?;
        name.strip_prefix("export-")?.strip_suffix(".jsonl").map(str::to_owned)
    };
    let files = fs::read_dir(out).into_iter().flatten().flatten().map(|file| file.path());
    files.filter_map(|path| Some((id(&path)?, path))).map(|(id, path)| (path, id)).collect()
}

fn original(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.jsonl"))
}

/// 새것부터 한 줄씩. `files`는 앱 내부 저장소다.
fn list(files: &Path) -> Vec<String> {
    let texts = fs::read_dir(files.join("records")).into_iter().flatten().flatten().map(|file| file.path());
    let texts = texts.filter(|path| path.extension().is_some_and(|extension| extension == "jsonl"));
    let mut found: Vec<_> = texts.filter_map(|path| records::parse(&path)).collect();
    found.sort_unstable_by_key(|record| std::cmp::Reverse(record.id));
    let count = format!("EXPORT_LIST records={}", found.len());
    let line = |record: &verbatim_core::record::Record| {
        let summary = record.summary();
        let source = match summary.source {
            Source::App => "app",
            Source::Keyboard => "keyboard",
        };
        let speakers = Cast::of(&record.segments).len();
        format!(
            "EXPORT_RECORD id={} source={source} segments={} audioMs={} tapeMs={} speakers={speakers} chars={}",
            record.id,
            record.segments.len(),
            summary.audio_ms,
            records::tape_ms(files, record.id),
            summary.chars
        )
    };
    std::iter::once(count).chain(found.iter().map(line)).collect()
}

fn copy(folder: &Path, out: &Path, id: u64) -> Result<Vec<String>, String> {
    let from = original(folder, &id.to_string());
    let bytes = fs::read(&from).map_err(|e| format!("record {id}: {e}"))?;
    let (path, failed) = (out.join(format!("export-{id}.jsonl")), |e| format!("export-{id}.jsonl: {e}"));
    fs::create_dir_all(out).and_then(|()| fs::write(&path, &bytes)).map_err(failed)?;
    let sum = sha256(&bytes[..], || Ok(())).map_err(failed)?;
    // 외부 저장소는 다른 파일 시스템이다. 적힌 것을 다시 읽어 견준다.
    if File::open(&path).and_then(|file| sha256(file, || Ok(()))).map_err(failed)? != sum {
        return Err(format!("export-{id}.jsonl: it is not the same as the record"));
    }
    if !from.exists() {
        // 복사하는 사이에 앱에서 지웠다.
        fs::remove_file(&path).map_err(failed)?;
        return Err(format!("record {id}: it was deleted"));
    }
    Ok(vec![format!("EXPORT_DONE id={id} bytes={} sha256={sum}", bytes.len())])
}

fn clear(out: &Path) -> Result<Vec<String>, String> {
    let copies = copies(out);
    for (path, _) in &copies {
        fs::remove_file(path).map_err(|e| format!("could not delete a copy: {e}"))?;
    }
    Ok(vec![format!("EXPORT_CLEARED files={}", copies.len())])
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    const OLD: &str = concat!(
        r#"{"head":{"id":7,"source":"keyboard","names":[]}}"#,
        "\n",
        r#"{"segment":{"id":0,"state":"done","text":"비밀 이야기","audio_ms":900}}"#,
        "\n"
    );
    /// 쓰다가 끊긴 줄까지 그대로 꺼내야 한다.
    const NEW: &str = concat!(
        r#"{"head":{"id":12,"source":"app","names":[[1,"민지"]]}}"#,
        "\n",
        r#"{"segment":{"id":0,"state":"done","text":"네.","audio_ms":5000,"turns":[{"speaker":1,"start_ms":0,"end_ms":5000}]}}"#,
        "\n",
        r#"{"segment":{"id":1,"state":"done","text":"그래요.","audio_ms":7000,"turns":[{"speaker":2,"start_ms":0,"end_ms":7000}]}}"#,
        "\n",
        r#"{"segment":{"id":2,"#
    );

    #[test]
    fn a_record_is_copied_as_it_is_and_only_copies_are_deleted() {
        let dir = tempdir().unwrap();
        let (files, external) = (dir.path().join("files"), dir.path().join("external"));
        fs::create_dir_all(files.join("records")).unwrap();
        fs::create_dir_all(external.join("autotest")).unwrap();
        fs::write(files.join("records/7.jsonl"), OLD).unwrap();
        fs::write(files.join("records/12.jsonl"), NEW).unwrap();
        fs::write(files.join("records/9.trash"), OLD).unwrap();
        fs::create_dir_all(files.join("audio/12")).unwrap();
        fs::write(files.join("audio/12/1.wav"), [0; 44 + 3200]).unwrap();
        fs::write(external.join("autotest/talk.wav"), "wav").unwrap();
        let run = |what: &str| run(&files, &external, what);

        let lines = run("list").unwrap();
        assert_eq!(lines[0], "EXPORT_LIST records=2");
        assert_eq!(lines[1], "EXPORT_RECORD id=12 source=app segments=2 audioMs=12000 tapeMs=100 speakers=2 chars=6");
        assert!(
            lines[2].starts_with("EXPORT_RECORD id=7 source=keyboard segments=1 audioMs=900 tapeMs=0 "),
            "{lines:?}"
        );
        assert!(!lines.concat().contains("비밀") && !lines.concat().contains("민지"));

        let done = run("12").unwrap();
        assert!(done[0].starts_with(&format!("EXPORT_DONE id=12 bytes={} sha256=", NEW.len())), "{done:?}");
        assert_eq!(fs::read_to_string(external.join("autotest/export-12.jsonl")).unwrap(), NEW);
        assert_eq!(fs::read_to_string(files.join("records/12.jsonl")).unwrap(), NEW);

        for wrong in ["8", "", "../12", "12.jsonl", "-1"] {
            assert!(run(wrong).is_err(), "{wrong}");
        }
        assert_eq!(run("clear").unwrap(), ["EXPORT_CLEARED files=1"]);
        let left: Vec<_> = fs::read_dir(external.join("autotest")).unwrap().flatten().map(|f| f.file_name()).collect();
        assert_eq!(left, ["talk.wav"]);
        assert!(files.join("records/12.jsonl").exists() && files.join("records/7.jsonl").exists());
    }

    #[test]
    fn a_copy_goes_away_with_its_record_or_after_a_while() {
        let dir = tempdir().unwrap();
        let (files, external) = (dir.path().join("files"), dir.path().join("external"));
        fs::create_dir_all(files.join("records")).unwrap();
        for id in [7, 12] {
            fs::write(files.join(format!("records/{id}.jsonl")), OLD).unwrap();
            run(&files, &external, &id.to_string()).unwrap();
        }
        fs::write(external.join("autotest/talk.wav"), "wav").unwrap();
        let copy = |id: u64| external.join(format!("autotest/export-{id}.jsonl"));
        tidy(&files, &external);
        assert!(copy(7).exists() && copy(12).exists());

        // 앱에서 지운 기록은 되돌릴 수 있게 이름만 바꾼다.
        fs::rename(files.join("records/7.jsonl"), files.join("records/7.trash")).unwrap();
        tidy(&files, &external);
        assert!(!copy(7).exists() && copy(12).exists());

        let old = |path: &Path| {
            let at = std::time::SystemTime::now() - KEPT - Duration::from_secs(1);
            File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
        };
        old(&copy(12));
        old(&external.join("autotest/talk.wav"));
        // 무엇을 부탁하든 먼저 지운다.
        run(&files, &external, "list").unwrap();
        assert!(!copy(12).exists() && external.join("autotest/talk.wav").exists());
        assert!(files.join("records/12.jsonl").exists());
    }
}
