//! Gemma 4의 모델 파일로 하는 시험. 모델이 저장소 밖에 있어서 따로 실행한다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test gemma4 -- --ignored --nocapture
//! ```

use std::path::{Path, PathBuf};

#[cfg(windows)]
use verbatim_nn::{Result, gpu::Shader};
use verbatim_nn::{
    chat::{Opened, Turn},
    gemma4::{self, Config, Gemma4},
    generate::Model,
    gguf::Gguf,
    kernels::Pool,
};

fn path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/gemma-4-E2B-gguf/gemma-4-E2B_q4_0-it.gguf")
}

fn gguf() -> Gguf {
    Gguf::open(&path()).unwrap()
}

/// 한 번에 넣는 토큰의 수, 점수를 낼 자리, 되돌리기, 저장해 둔 자리는 결과를 바꾸지 않는다.
#[test]
#[ignore = "needs model files"]
fn every_way_to_reach_a_token_gives_the_same_bits() {
    let gguf = gguf();
    let mut pool = Pool::new(4);
    let config = Config::load(&gguf, 2560).unwrap();
    let mut model = Gemma4::load(&gguf, &config, &mut pool).unwrap();
    // 창 512개를 넘기고, 끝에서 저장해 둔 자리까지는 남긴 것보다 먼 길이.
    let tokens: Vec<u32> = (0..700).map(|index| 1000 + index * 7919 % 200_000).collect();
    let (marked, start) = (540, 670);

    let whole = model.advance(&mut pool, &tokens, None, 0).to_vec();
    assert_eq!(model.truncate(0), 0);
    // 마지막 토큰만 고르면 나머지는 앞의 층만 계산한다.
    assert_eq!(model.advance(&mut pool, &tokens, None, tokens.len() - 1), [whole[tokens.len() - 1]]);
    let last = model.logits(0).to_vec();
    assert!(last.iter().all(|score| score.abs() <= config.cap));
    assert_eq!(model.truncate(0), 0);

    model.advance(&mut pool, &tokens[..marked], None, marked);
    model.mark();
    model.advance(&mut pool, &tokens[marked..start], None, start - marked);
    for at in start..tokens.len() {
        // 틀린 초안을 넣었다가 두 번에 나눠 되돌린다.
        let wrong = vec![5; model.rewind()];
        model.advance(&mut pool, &wrong, None, wrong.len());
        assert_eq!((model.truncate(at + 3), model.truncate(at)), (at + 3, at));
        assert_eq!(model.advance(&mut pool, &tokens[at..=at], None, 0), [whole[at]], "token {at}");
    }
    assert!(model.logits(0) == last);

    assert_eq!(model.truncate(marked + 1), marked);
    model.advance(&mut pool, &tokens[marked..], None, tokens.len() - marked - 1);
    assert!(model.logits(0) == last);
}

/// GPU가 고른 토큰을 CPU와 비교하고, 토큰을 넣는 방법이 결과를 바꾸지 않는지 본다.
#[cfg(windows)]
#[test]
#[ignore = "needs a GPU and model files"]
fn the_gpu_chooses_the_same_tokens() {
    use verbatim_nn::{
        gemma4::OnGpu,
        gpu::{D3d12, adapters},
    };
    let gguf = gguf();
    let mut pool = Pool::new(4);
    let config = Config::load(&gguf, 2560).unwrap();
    // 창 512개와, 한 번에 네 개씩 읽는 한도 1024개를 넘긴다.
    let tokens: Vec<u32> = (0..1100).map(|index| 1000 + index * 7919 % 200_000).collect();
    let mut cpu = Gemma4::load(&gguf, &config, &mut pool).unwrap();
    let expected = cpu.advance(&mut pool, &tokens, None, 0).to_vec();
    let scores = cpu.logits(0).to_vec();

    let gpu = D3d12::new(&adapters().unwrap()[0]).unwrap();
    let mut model = OnGpu::load(gpu, &gguf, path(), &config, &mut pool).unwrap();
    let whole = model.advance(&mut pool, &tokens, None, 0).to_vec();
    let same = whole.iter().zip(&expected).filter(|(a, b)| a == b).count();
    let errors = model.logits(0).iter().zip(&scores).map(|(a, b)| (a - b).abs());
    println!("{same} of {} tokens are the same, largest error {:.3}", tokens.len(), errors.fold(0.0, f32::max));
    // 뜻이 없는 글이라 점수가 비슷한 토큰이 많다. CPU끼리도 입력이 1,000만분의 1만 달라지면 점수가 이만큼 달라진다.
    assert!(same * 100 >= tokens.len() * 80);

    // 마지막만 고르거나, 하나씩 넣거나, 되돌려도 같다.
    model.truncate(0);
    let last = tokens.len() - 1;
    assert_eq!(model.advance(&mut pool, &tokens, None, last), [whole[last]]);
    model.keep_logits(false);
    model.truncate(1000);
    for at in 1000..1060 {
        model.advance(&mut pool, &[5; 40], None, 40);
        assert_eq!(model.truncate(at), at);
        assert_eq!(model.advance(&mut pool, &tokens[at..=at], None, 0), [whole[at]], "token {at}");
    }
    assert!(model.on_gpu() && model.failure().is_none());
}

/// 정한 횟수만큼 계산하고 실패하는 GPU.
#[cfg(windows)]
struct Breaks {
    gpu: verbatim_nn::gpu::D3d12,
    left: usize,
}

#[cfg(windows)]
impl verbatim_nn::gpu::Gpu for Breaks {
    type Buffer = <verbatim_nn::gpu::D3d12 as verbatim_nn::gpu::Gpu>::Buffer;

    fn name(&self) -> &str {
        self.gpu.name()
    }

    fn held(&self) -> Result<u64> {
        self.gpu.held()
    }

    fn room(&self) -> Result<u64> {
        self.gpu.room()
    }

    fn buffer(&mut self, bytes: usize) -> Result<Self::Buffer> {
        self.gpu.buffer(bytes)
    }

    fn weights(&mut self, bytes: usize) -> Result<Self::Buffer> {
        self.gpu.weights(bytes)
    }

    fn len(&self, buffer: &Self::Buffer) -> usize {
        self.gpu.len(buffer)
    }

    fn fill(&mut self, to: &Self::Buffer, at: usize, len: usize, write: &mut dyn FnMut(&mut [u8])) -> Result<()> {
        self.gpu.fill(to, at, len, write)
    }

    fn run(
        &mut self,
        shader: Shader,
        work: usize,
        numbers: &[u32],
        reads: &[&Self::Buffer],
        writes: &[&Self::Buffer],
        groups: [u32; 2],
    ) -> Result<()> {
        self.left = self.left.checked_sub(1).ok_or("the device is lost")?;
        self.gpu.run(shader, work, numbers, reads, writes, groups)
    }

    fn flush(&mut self) -> Result<()> {
        self.gpu.flush()
    }

    fn finish(&mut self) -> Result<()> {
        self.gpu.finish()
    }

    fn rest(&mut self) -> Result<()> {
        self.gpu.rest()
    }

    fn wake(&mut self) -> Result<()> {
        self.gpu.wake()
    }

    fn read(&mut self, from: &Self::Buffer, at: usize, to: &mut [u8]) -> Result<()> {
        self.gpu.read(from, at, to)
    }
}

/// GPU가 도중에 실패하면 CPU가 같은 토큰을 다시 읽어 이어받는다. CPU도 못 하면 오류를 남긴다.
#[cfg(windows)]
#[test]
#[ignore = "needs a GPU and model files"]
fn the_cpu_takes_over_when_the_gpu_fails() {
    use verbatim_nn::{
        gemma4::OnGpu,
        gpu::{D3d12, adapters},
    };
    let gguf = gguf();
    let mut pool = Pool::new(4);
    let config = Config::load(&gguf, 2560).unwrap();
    let tokens: Vec<u32> = (0..160).map(|index| 1000 + index * 7919 % 200_000).collect();
    let mut cpu = Gemma4::load(&gguf, &config, &mut pool).unwrap();
    cpu.advance(&mut pool, &tokens[..40], None, 40);
    let expected = cpu.advance(&mut pool, &tokens[40..], None, 0).to_vec();
    drop(cpu);

    let adapter = &adapters().unwrap()[0];
    // 처음 계산할 때, 앞부분을 읽은 뒤에 실패한다.
    for left in [0, 900] {
        let gpu = Breaks { gpu: D3d12::new(adapter).unwrap(), left };
        let mut model = OnGpu::load(gpu, &gguf, path(), &config, &mut pool).unwrap();
        assert!(model.on_gpu());
        model.advance(&mut pool, &tokens[..40], None, 40);
        assert_eq!(model.on_gpu(), left > 0);
        model.mark();
        assert_eq!(model.advance(&mut pool, &tokens[40..], None, 0), expected, "after {left}");
        assert!(!model.on_gpu() && model.failure().is_none());
        assert_eq!(model.len(), tokens.len());
        // CPU도 저장해 둔 자리로 돌아간다. 그 자리가 없으면 처음부터 다시 읽어야 한다.
        assert_eq!(model.truncate(41), 40, "after {left}");
    }

    let gpu = Breaks { gpu: D3d12::new(adapter).unwrap(), left: 0 };
    let mut model = OnGpu::load(gpu, &gguf, "gone.gguf".into(), &config, &mut pool).unwrap();
    assert_eq!(model.advance(&mut pool, &tokens, None, 159), [config.end]);
    // 오류는 사라지지 않는다.
    assert!(model.failure().is_some() && model.failure().is_some());
}

/// GPU로 열어 물음에 답한다. 도중에 GPU가 실패해도 답은 CPU의 것과 같다.
#[cfg(windows)]
#[test]
#[ignore = "needs a GPU and model files"]
fn questions_are_answered_after_the_gpu_fails() {
    use verbatim_nn::{
        chat::{Chat, Listener, Question},
        gpu::{D3d12, adapters},
    };
    let adapter = &adapters().unwrap()[0];
    let text = "화요일 오후에 서점 앞에서 만나자. 가방은 안 가져와도 돼.";
    let fixed = [
        Turn::System("Apply the instruction to the text and output only the edited text."),
        Turn::User("글: 감자랑 당근은 샀어.\n지시: 당근은 빼 줘"),
        Turn::Assistant { thought: "", text: "감자는 샀어." },
    ];
    let ask = |chat: &mut Chat, order: &str| {
        let user = format!("글: {text}\n지시: {order}");
        let turns = [&fixed[..], &[Turn::User(&user)]].concat();
        let source = text;
        let question = Question {
            turns: &turns,
            fixed: fixed.len(),
            thinking: None,
            source,
            limit: None,
            sampling: None,
            seed: 1,
        };
        chat.answer(&question, &mut Listener { aborted: &|| false, piece: &mut |_| {} })
    };
    let orders = ["화요일을 수요일로 바꿔 줘", "오후를 오전으로 바꿔 줘", "서점을 빵집으로 바꿔 줘"];
    let mut cpu = Chat::open(&path(), 4, &Default::default()).unwrap();
    let expected = orders.map(|order| ask(&mut cpu, order).unwrap().text);
    println!("{expected:?}");
    drop(cpu);

    // 실패하지 않을 때, 지시문을 읽다가, 첫 답을 쓰다가 실패할 때.
    for left in [usize::MAX, 0, 1500] {
        let gpu = Breaks { gpu: D3d12::new(adapter).unwrap(), left };
        let mut chat = Chat::open_on_gpu(&path(), 4, gpu).unwrap();
        for (order, expected) in orders.iter().zip(&expected) {
            let answer = ask(&mut chat, order).unwrap();
            println!("after {left}: {:?} to read, {}", answer.times.reading, answer.text);
            assert_eq!(answer.text, *expected, "after {left}, {order}");
        }
        assert_eq!(chat.on_gpu(), left == usize::MAX, "after {left}");
        assert!(chat.weigh(&["안녕하세요.", "안녕하새요."], &|| false).unwrap()[0].log.is_finite());
    }

    // GPU와 CPU를 모두 쓰지 못하면 물을 때마다 오류다. 빈 답이나 같은 점수를 돌려주지 않는다.
    let copy = path().with_file_name(format!("gpu-gone-{}.gguf", std::process::id()));
    std::fs::hard_link(path(), &copy).unwrap();
    let gpu = Breaks { gpu: D3d12::new(adapter).unwrap(), left: 1500 };
    let mut chat = Chat::open_on_gpu(&copy, 4, gpu).unwrap();
    std::fs::remove_file(&copy).unwrap();
    for _ in 0..2 {
        assert!(ask(&mut chat, orders[0]).is_err());
        assert!(chat.weigh(&["안녕하세요.", "안녕하새요."], &|| false).is_none());
        assert!(chat.prepare(&fixed, false, &|| false).is_err());
    }
}

/// 기준값은 모델과 함께 배포된 `tokenizer.json`과 `chat_template.jinja`로 구했다.
#[test]
#[ignore = "needs model files"]
fn a_conversation_becomes_the_same_tokens() {
    let Opened { format, .. } = gemma4::open(&gguf(), &mut Pool::new(4)).unwrap();
    let write = |turns: &[Turn], thinking: bool| {
        let mut ids = Vec::new();
        format.write(turns, true, thinking, &mut ids);
        format.open(thinking, &mut ids);
        ids
    };
    let turns = [
        Turn::System("짧게 답한다."),
        Turn::User(" 안녕?  <|turn> 𠮷\n"),
        Turn::Assistant { thought: "인사", text: "안녕!" },
        Turn::User("잘 가"),
    ];
    assert_eq!(write(&turns, false), PLAIN);
    // 원본의 틀은 생각의 시작을 모델이 쓰게 둔다.
    assert_eq!(write(&turns[1..2], true), [THINKING, &[100, 45518, 107]].concat());
}

const PLAIN: &[u32] = &[
    2, 105, 9731, 107, 244050, 237672, 83499, 24888, 236761, 106, 107, 105, 2364, 107, 238165, 239888, 236881, 138,
    236820, 236909, 887, 236813, 236743, 478, 398, 412, 421, 106, 107, 105, 4368, 107, 238165, 239888, 236888, 106,
    107, 105, 2364, 107, 239716, 8486, 106, 107, 105, 4368, 107,
];
const THINKING: &[u32] = &[
    2, 105, 9731, 107, 98, 107, 106, 107, 105, 2364, 107, 238165, 239888, 236881, 138, 236820, 236909, 887, 236813,
    236743, 478, 398, 412, 421, 106, 107, 105, 4368, 107,
];
