//! 화자 구분의 기준값에 있는 음성을 읽고 구간마다 화자를 구하는 방법.

use std::{fs, path::Path};

use verbatim_nn::{
    diar::{Diarizer, FRAME_MS},
    kernels::Pool,
};

/// 구간의 끝까지 확정되도록 뒤에 붙이는 침묵. 앱이 붙이는 것과 같다.
const PAD: usize = 3200;

/// `audio.wav`에서 `segments.txt`에 적힌 구간을 꺼낸다.
pub fn segments(folder: &Path) -> Vec<Vec<f32>> {
    let wav = fs::read(folder.join("audio.wav")).unwrap();
    let data = wav.windows(4).position(|name| name == b"data").unwrap() + 8;
    let pcm: Vec<f32> = wav[data..].as_chunks().0.iter().map(|&x| f32::from(i16::from_le_bytes(x)) / 32768.0).collect();
    let segment = |line: &str| {
        let (from, to) = line.split_once(' ').unwrap();
        pcm[from.parse().unwrap()..to.parse().unwrap()].to_vec()
    };
    fs::read_to_string(folder.join("segments.txt")).unwrap().lines().map(segment).collect()
}

/// 구간 하나를 이어 넣고 (화자, 시작, 끝)을 구한다. 화자는 1부터 세고, 시각은 구간의 처음부터 센 ms다.
pub fn label(diarizer: &mut Diarizer, pool: &mut Pool, segment: &[f32]) -> Vec<(usize, usize, usize)> {
    let start = diarizer.fed() / 16;
    let turns = diarizer.feed(pool, &[segment, &[0.0; PAD]].concat()).unwrap();
    let ms = |frame: usize| (FRAME_MS * frame).saturating_sub(start).min(segment.len() / 16);
    let turns = turns.iter().map(|turn| (turn.speaker + 1, ms(turn.start), ms(turn.end)));
    turns.filter(|(_, from, to)| from < to).collect()
}
