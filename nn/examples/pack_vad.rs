//! Silero VAD의 GGUF 파일을 앱에 넣는 가중치(`nn/assets/silero-vad-v6.2.bin`)로 바꾼다. 형식은 `nn/src/audio/vad.rs`에 있다.
//!
//! ```text
//! pack_vad <silero-vad-v6.2-F32.gguf> <silero-vad-v6.2.bin>
//! ```

use std::{env, fs, path::Path};

use verbatim_nn::{Result, gguf::Gguf};

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [from, to] = &arguments[..] else { return Err("usage: pack_vad <model.gguf> <out.bin>".into()) };
    let gguf = Gguf::open(Path::new(from))?;
    let mut values: Vec<f32> = Vec::new();
    // basis는 창을 곱한 cos과 sin이다. 주파수 0의 cos은 1이므로 첫 줄이 창이고, 나머지는 FFT로 계산하므로 쓰지 않는다.
    values.extend(&gguf.floats("frontend.stft_basis", &[256, 258])?[..256]);
    for (layer, shape) in [[3, 129, 128], [3, 128, 64], [3, 64, 64], [3, 64, 128]].into_iter().enumerate() {
        values.extend(gguf.floats(&format!("enc.{layer}.conv.weight"), &shape)?);
        values.extend(gguf.floats(&format!("enc.{layer}.conv.bias"), &shape[2..])?);
    }
    for (name, shape) in [
        ("lstm.weight_ih", &[128, 512][..]),
        ("lstm.weight_hh", &[128, 512]),
        ("lstm.bias_ih", &[512]),
        ("lstm.bias_hh", &[512]),
        ("head.weight", &[128]),
        ("head.bias", &[1]),
    ] {
        values.extend(gguf.floats(name, shape)?);
    }
    let planes: Vec<u8> = (0..4).flat_map(|byte| values.iter().map(move |value| value.to_le_bytes()[byte])).collect();
    Ok(fs::write(to, planes)?)
}
