//! 글을 다듬는 모델을 fp32로 계산한 결과와 비교하는 시험. 모델이 저장소 밖에 있어서 따로 실행한다.
//!
//! ```text
//! cargo test -p verbatim-nn --release --test refine -- --ignored --nocapture
//! ```

use std::{fs, path::Path};

use serde_json::Value;
use verbatim_nn::{generate::Stop, refine::Refiner};

fn ids(value: &Value) -> Vec<u32> {
    value.as_array().unwrap().iter().map(|id| id.as_u64().unwrap() as u32).collect()
}

#[test]
#[ignore = "needs model files"]
fn the_refiner_gives_the_same_tokens() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/refine/out/preview");
    for kind in ["q8", "q4k"] {
        let path = dir.join(format!("refine-0.6b-preview-{kind}.gguf"));
        assert!(path.exists(), "no refinement model: {}", path.display());
        let mut refiner = Refiner::open(&path, 4, None).unwrap();
        let reference = fs::read_to_string(dir.join(format!("reference-{kind}.json"))).unwrap();
        let reference: Value = serde_json::from_str(&reference).unwrap();
        let (mut agreed, mut positions, mut same, mut passes, mut tokens) = (0, 0, 0, 0, 0);
        let cases = reference["cases"].as_array().unwrap();
        for case in cases {
            let dictionary: Vec<_> = case["dictionary"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
            let source = case["source"].as_str().unwrap();
            let prompt = ids(&case["prompt_ids"]);
            assert_eq!(refiner.prompt(&dictionary, source).0, prompt[..prompt.len() - 1], "{source}");

            let expected = ids(&case["argmax_each"]);
            let own = refiner.next_tokens(&prompt);
            agreed += own.iter().zip(&expected).filter(|(a, b)| a == b).count();
            positions += expected.len();

            let out = refiner.refine(&dictionary, source, &|| false).unwrap();
            // 앞부분을 미리 읽어도 결과가 같다.
            let half = source.char_indices().nth(source.chars().count() / 2).map_or(0, |(at, _)| at);
            refiner.prepare(&dictionary, &source[..half]);
            assert_eq!(refiner.refine(&dictionary, source, &|| false).unwrap().tokens, out.tokens);

            let mut own = out.tokens.clone();
            own.extend((out.stop == Stop::End).then(|| refiner.end()));
            let matches = own == ids(&case["output_ids"]);
            same += usize::from(matches);
            passes += out.passes;
            tokens += own.len();
            if !matches {
                println!("  source {source}\n  own    {}\n  fp32   {}", out.text, case["output"].as_str().unwrap());
            }
        }
        println!(
            "{kind}: {same} of {} texts, {agreed} of {positions} positions, {tokens} tokens in {passes} passes",
            cases.len()
        );
        assert!(agreed * 100 >= positions * 95);
    }
}
