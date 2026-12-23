//! 앱에 넣은 음성.

use verbatim_core::{
    audio::{SAMPLE_RATE, decode_wav},
    check::Clip,
    sample::Sample,
};

/// 16 kHz mono로 읽은 음성.
pub fn pcm(sample: Sample) -> Vec<f32> {
    let wav: &[u8] = match sample {
        Sample::Ko10 => include_bytes!("../assets/samples/ko_10s.wav"),
        Sample::Ko26 => include_bytes!("../assets/samples/ko_26s.wav"),
        #[cfg(not(target_os = "android"))]
        Sample::En26 => include_bytes!("../assets/samples/en_26s.wav"),
    };
    decode_wav(wav).expect("the bundled samples are 16 kHz WAV files")
}

/// 음성에서 `clip`이 가리키는 부분.
pub fn clip(clip: &Clip) -> Vec<f32> {
    let at = |ms: usize| ms * SAMPLE_RATE / 1000;
    pcm(clip.sample)[at(clip.start_ms)..at(clip.end_ms)].to_vec()
}
