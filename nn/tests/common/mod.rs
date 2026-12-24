//! 기준값을 읽는 방법. 시험 파일마다 쓰는 부분이 다르다.

#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use verbatim_nn::cohere::Style;

/// 기준값 하나. `models/nn-ref/<이름>/`에 있다.
pub struct Case {
    pub dir: PathBuf,
    pub model: PathBuf,
    pub language: String,
    pub style: Style,
    /// 음성 파일과 그 가운데 쓰는 부분(ms).
    pub wav: Option<PathBuf>,
    pub range: Option<(usize, usize)>,
}

impl Case {
    /// 파일 이름이 `model`로 시작하는 모델의 기준값. 없으면 비교한 것이 없으므로 시험을 실패로 끝낸다.
    pub fn of(model: &str) -> Vec<Self> {
        let mut cases = Self::list("");
        cases.retain(|case| case.model_name().starts_with(model));
        assert!(!cases.is_empty(), "no reference values of {model} in models/nn-ref: run nn/tests/reference.sh first");
        cases
    }

    pub fn list(folder: &str) -> Vec<Self> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let models = root.join("models");
        let Ok(dirs) = fs::read_dir(models.join("nn-ref").join(folder)) else { return Vec::new() };
        let mut cases: Vec<_> = dirs
            .filter_map(|entry| {
                let dir = entry.ok()?.path();
                // 다른 시험의 기준값이 든 폴더에는 이 파일이 없다.
                let text = fs::read_to_string(dir.join("case.txt")).ok()?;
                if !dir.join("result.txt").exists() {
                    println!("skipped {}: no result.txt", dir.display());
                    return None;
                }
                let mut fields = text.split_whitespace();
                let model = models.join(fields.next()?);
                let language = fields.next()?.to_owned();
                let style = if fields.next()? == "clean" { Style::Clean } else { Style::Verbatim };
                let wav = fields.next().map(|path| root.join(path));
                let mut ms = || fields.next()?.parse::<usize>().ok();
                let range = ms().zip(ms());
                Some(Self { dir, model, language, style, wav, range })
            })
            .collect();
        cases.sort_by(|a, b| (&a.model, &a.dir).cmp(&(&b.model, &b.dir)));
        cases
    }

    pub fn model_name(&self) -> &str {
        self.model.file_name().unwrap().to_str().unwrap()
    }

    pub fn name(&self) -> &str {
        self.dir.file_name().unwrap().to_str().unwrap()
    }

    pub fn floats(&self, name: &str) -> Vec<f32> {
        let bytes = fs::read(self.dir.join(format!("{name}.f32"))).unwrap();
        bytes.as_chunks().0.iter().copied().map(f32::from_le_bytes).collect()
    }

    /// `[프레임][mel]`. 기준값은 `[mel][프레임]`이고 끝에 빈 프레임이 하나 더 있다.
    pub fn mel(&self, mels: usize) -> Vec<f32> {
        let mel = self.floats("enc.mel.in");
        let stride = mel.len() / mels;
        (0..stride - 1).flat_map(|frame| mel[frame..].iter().step_by(stride).copied()).collect()
    }

    pub fn pcm(&self) -> Vec<f32> {
        let bytes = fs::read(self.wav.as_ref().unwrap()).unwrap();
        let data = bytes.windows(4).position(|name| name == b"data").unwrap() + 8;
        let pcm = bytes[data..].as_chunks().0.iter().map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32768.0);
        let (start, end) = self.range.unwrap_or((0, usize::MAX / 16));
        pcm.skip(start * 16).take((end - start) * 16).collect()
    }

    /// 단어의 시작과 끝(ms)과 글자.
    pub fn words(&self) -> Vec<(usize, usize, String)> {
        let result = fs::read_to_string(self.dir.join("result.txt")).unwrap();
        let words = result.lines().skip(1).map(|line| {
            let mut fields = line.splitn(3, ' ');
            let mut time = || fields.next().unwrap().parse().unwrap();
            (time(), time(), fields.next().unwrap().to_owned())
        });
        words.collect()
    }

    pub fn text(&self) -> String {
        fs::read_to_string(self.dir.join("result.txt")).unwrap().lines().next().unwrap().to_owned()
    }
}

/// 프레임마다 구한 상대 오차의 중앙값. 말이 없는 프레임은 정규화 때문에 값이 불안정해서 평균을 쓰지 않는다.
///
/// 기준값의 끝에는 빈 프레임이 하나 더 있을 수 있다. 그 밖에 길이가 다르면 비교하지 않은 프레임이 있는 것이므로 실패한다.
pub fn relative_error(own: &[f32], reference: &[f32], width: usize) -> f64 {
    let extra = reference.len().checked_sub(own.len());
    assert!(extra == Some(0) || extra == Some(width), "{} values, {} in the reference", own.len(), reference.len());
    let square = |value: f32| f64::from(value) * f64::from(value);
    let mut errors: Vec<f64> = own
        .chunks_exact(width)
        .zip(reference.chunks_exact(width))
        .map(|(own, reference)| {
            let error: f64 = own.iter().zip(reference).map(|(a, b)| square(a - b)).sum();
            (error / reference.iter().map(|&value| square(value)).sum::<f64>()).sqrt()
        })
        .collect();
    errors.sort_by(f64::total_cmp);
    errors[errors.len() / 2]
}
