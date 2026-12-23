//! Gemma 4의 모델 파일로 하는 시험. 모델이 저장소 밖에 있어서 따로 실행한다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test gemma4 -- --ignored --nocapture
//! ```

use std::path::Path;

use verbatim_nn::{
    chat::{Opened, Turn},
    gemma4::{self, Config, Gemma4},
    generate::Model,
    gguf::Gguf,
    kernels::Pool,
};

fn gguf() -> Gguf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/gemma-4-E2B-gguf/gemma-4-E2B_q4_0-it.gguf");
    Gguf::open(&path).unwrap()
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
