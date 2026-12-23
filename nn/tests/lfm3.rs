//! LFM3의 모델 파일로 하는 시험. 모델이 저장소 밖에 있어서 따로 실행한다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test lfm3 -- --ignored --nocapture
//! ```

use std::path::Path;

use verbatim_nn::{
    generate::Model,
    gguf::Gguf,
    kernels::Pool,
    lfm3::{Config, Lfm3},
};

/// 한 번에 넣는 토큰의 수, 되돌리기, 저장해 둔 자리는 결과를 바꾸지 않는다.
#[test]
#[ignore = "needs model files"]
fn every_way_to_reach_a_token_gives_the_same_bits() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/lfm3/LFM3-1.7B-QAD-Q4_0.gguf");
    let gguf = Gguf::open(&path).unwrap();
    let mut pool = Pool::new(4);
    let config = Config::load(&gguf, 2560).unwrap();
    let mut model = Lfm3::load(&gguf, &config, &mut pool).unwrap();
    // 창 256개를 넘기는 길이.
    let tokens: Vec<u32> = (0..340).map(|index| 1000 + index * 7919 % 90_000).collect();
    let (marked, start) = (290, 300);

    let whole = model.advance(&mut pool, &tokens, None, 0).to_vec();
    let last = model.logits(tokens.len() % 64 % 16 - 1).to_vec();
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
