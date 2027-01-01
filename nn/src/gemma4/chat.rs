//! Gemma 4의 대화 형식.

use super::{Config, Gemma4};
use crate::{
    Result,
    chat::{Format, MAX_TOKENS, Opened, Sampling, Turn},
    gguf::Gguf,
    kernels::Pool,
    text::PieceTokenizer,
};

pub fn open(gguf: &Gguf, pool: &mut Pool) -> Result<Opened> {
    let (config, format) = format(gguf)?;
    Ok(Opened { model: Box::new(Gemma4::load(gguf, &config, pool)?), format })
}

/// [`open`]과 같고 GPU에서 실행한다. `path`는 `gguf`를 연 파일이다.
#[cfg(windows)]
pub fn open_on_gpu<G>(gpu: G, gguf: &Gguf, path: &std::path::Path, pool: &mut Pool) -> Result<Opened>
where
    G: crate::gpu::Gpu + Send + 'static,
    G::Buffer: Send,
{
    let config = Config::load(gguf, MAX_TOKENS)?;
    // 어휘를 읽는 데 가중치를 올리는 것만큼 걸려서 함께 한다.
    let (format, model) = std::thread::scope(|scope| {
        let reading = scope.spawn(|| format(gguf).map(|(_, format)| format));
        let model = super::OnGpu::load(gpu, gguf, path.to_owned(), &config, pool);
        (reading.join(), model)
    });
    let format = format.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    Ok(Opened { model: Box::new(model?), format })
}

fn format(gguf: &Gguf) -> Result<(Config, Box<dyn Format>)> {
    let config = Config::load(gguf, MAX_TOKENS)?;
    let tokenizer = PieceTokenizer::load(gguf)?;
    if tokenizer.len() != config.vocab {
        return Err(format!("{} tokens for a vocabulary of {}", tokenizer.len(), config.vocab).into());
    }
    let format = Turns {
        begin: tokenizer.control("<bos>")?,
        turn: tokenizer.control("<|turn>")?,
        think: tokenizer.control("<|think|>")?,
        channel: [tokenizer.control("<|channel>")?, tokenizer.control("<channel|>")?],
        ends: [tokenizer.control("<turn|>")?, tokenizer.control("<eos>")?, tokenizer.control("<|tool_response>")?],
        tokenizer,
    };
    Ok((config, Box::new(format)))
}

struct Turns {
    tokenizer: PieceTokenizer,
    begin: u32,
    turn: u32,
    /// 지시문의 맨 앞에 두면 생각을 켠다.
    think: u32,
    /// 생각의 앞과 뒤.
    channel: [u32; 2],
    /// 차례의 끝, 글의 끝, 도구를 부른 뒤.
    ends: [u32; 3],
}

impl Turns {
    fn text(&self, text: &str, out: &mut Vec<u32>) {
        out.extend(self.tokenizer.encode(text));
    }

    fn turn(&self, role: &str, thinking: bool, text: &str, out: &mut Vec<u32>) {
        out.push(self.turn);
        let text = text.trim();
        if thinking {
            self.text(&format!("{role}\n"), out);
            out.push(self.think);
            self.text(&format!("\n{text}"), out);
        } else {
            self.text(&format!("{role}\n{text}"), out);
        }
        out.push(self.ends[0]);
        self.text("\n", out);
    }
}

impl Format for Turns {
    /// 앞 차례의 생각은 읽지 않는다.
    fn write(&self, turns: &[Turn], first: bool, thinking: bool, out: &mut Vec<u32>) {
        if first {
            out.push(self.begin);
            // 생각은 지시문에서 켠다.
            if thinking && !matches!(turns.first(), Some(Turn::System(_))) {
                self.turn("system", true, "", out);
            }
        }
        for turn in turns {
            match turn {
                Turn::System(text) => self.turn("system", thinking, text, out),
                Turn::User(text) => self.turn("user", false, text, out),
                Turn::Assistant { text, .. } => self.turn("model", false, text, out),
            }
        }
    }

    fn open(&self, thinking: bool, out: &mut Vec<u32>) {
        out.push(self.turn);
        self.text("model\n", out);
        if thinking {
            out.push(self.channel[0]);
            self.text("thought\n", out);
        }
    }

    fn close(&self, _cut: bool, out: &mut Vec<u32>) {
        out.push(self.channel[1]);
    }

    fn thought_end(&self) -> Option<u32> {
        Some(self.channel[1])
    }

    fn ends(&self) -> &[u32] {
        &self.ends
    }

    /// 모델 카드가 권하는 값.
    fn sampling(&self, _thinking: bool) -> Sampling {
        Sampling { temperature: 1.0, top_k: 64, top_p: 0.95, penalty: 1.0, presence: 0.0 }
    }

    fn encode(&self, text: &str) -> Vec<u32> {
        self.tokenizer.encode(text)
    }

    fn bytes(&self, token: u32) -> &[u8] {
        self.tokenizer.bytes(token)
    }

    fn vocab(&self) -> usize {
        self.tokenizer.len()
    }
}
