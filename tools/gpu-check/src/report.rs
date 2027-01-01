//! 결과를 화면과 파일에 함께 적는다.

use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};

/// 한 줄마다 파일에 다 적어, 도중에 PC가 멈춰도 어디까지 했는지 남는다.
pub struct Report {
    file: File,
    pub path: PathBuf,
    /// 적지 않는 폴더. Windows의 사용자 이름이 들어 있을 수 있다.
    hidden: Vec<String>,
}

impl Report {
    /// `folders` 가운데 처음으로 쓸 수 있는 곳에 새 파일을 만든다. 전에 만든 파일은 덮어쓰지 않는다.
    pub fn create(folders: &[PathBuf], hidden: &[PathBuf]) -> Option<Self> {
        let names = (1..1000).map(|n| match n {
            1 => "verbatim-gpu.txt".to_owned(),
            n => format!("verbatim-gpu-{n}.txt"),
        });
        let names: Vec<_> = names.collect();
        let mut paths = folders.iter().flat_map(|folder| names.iter().map(move |name| folder.join(name)));
        let (path, mut file) = paths.find_map(|path| Some((path.clone(), File::create_new(&path).ok()?)))?;
        // 메모장의 옛 판도 한국어로 읽게 한다.
        file.write_all("\u{feff}".as_bytes()).ok()?;
        let mut hidden: Vec<String> = hidden.iter().map(|folder| folder.display().to_string()).collect();
        hidden.retain(|folder| folder.len() > 3);
        // 긴 것부터 지워야 안쪽 폴더의 이름이 남지 않는다.
        hidden.sort_by_key(|folder| std::cmp::Reverse(folder.len()));
        Some(Self { file, path, hidden })
    }

    pub fn line(&mut self, text: impl AsRef<str>) {
        let text = hide(text.as_ref(), &self.hidden);
        println!("{text}");
        // 파일에 적지 못해도 화면에는 남는다.
        _ = write!(self.file, "{}\r\n", text.replace('\n', "\r\n")).and_then(|()| self.file.sync_data());
    }
}

fn hide(text: &str, folders: &[String]) -> String {
    folders.iter().fold(text.to_owned(), |mut text, folder| {
        // 경로는 대소문자를 가리지 않는다. ASCII만 바꾸면 자리가 그대로다.
        let folder = folder.to_ascii_lowercase();
        while let Some(at) = text.to_ascii_lowercase().find(&folder) {
            text.replace_range(at..at + folder.len(), "<folder>");
        }
        text
    })
}

/// 파일의 이름만. 폴더는 적지 않는다.
pub fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_not_written() {
        let folders = [r"D:\Data\사용자\models".to_owned(), r"D:\Data\사용자".to_owned()];
        let text = r"cannot open d:\data\사용자\models\a.gguf or D:\Data\사용자\b";
        assert_eq!(hide(text, &folders), r"cannot open <folder>\a.gguf or <folder>\b");
    }

    #[test]
    fn earlier_results_are_kept() {
        let folder = std::env::temp_dir().join(format!("verbatim-gpu-check-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let folders = [folder.join("missing"), folder.clone()];
        let mut first = Report::create(&folders, std::slice::from_ref(&folder)).unwrap();
        first.line(format!("in {}", folder.display()));
        let second = Report::create(&folders, &[]).unwrap();
        assert_ne!(first.path, second.path);
        assert_eq!(std::fs::read_to_string(&first.path).unwrap(), "\u{feff}in <folder>\r\n");
        drop((first, second));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
