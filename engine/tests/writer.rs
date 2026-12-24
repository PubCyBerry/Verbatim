//! 글을 고치는 언어 모델 네 개로 하는 시험. 모델이 저장소 밖에 있어서 따로 실행한다.
//!
//! ```text
//! cargo test -p verbatim-engine --release --test writer -- --ignored --nocapture --test-threads 1
//! ```

use std::path::{Path, PathBuf};

use verbatim_core::rewrite::{self, LONGEST, Order, Role, Turn as Before, Writer as Kind};
use verbatim_engine::writer::Writer;
use verbatim_nn::chat::{Chat, Keep, Question, TooLong, Turn};

const MODELS: [(Kind, &str); 4] = [
    (Kind::Lfm3, "lfm3/LFM3-1.7B-QAD-Q4_0.gguf"),
    (Kind::Qwen3, "qwen3-1.7b-gguf/Qwen3-1.7B-Q4_K_M.gguf"),
    (Kind::Gemma4, "gemma-4-E2B-gguf/gemma-4-E2B_q4_0-it.gguf"),
    (Kind::Raon1, "raon-1-nano-gguf/raon-1-nano-Q4_K_M.gguf"),
];

const KOREAN: &str = "다음 주 화요일 오전 10시에 3층 회의실에서 분기 점검을 합니다. 지난달 매출은 1,240만 원이고 반품은 37건이었어요. \
                      민수 씨는 고객 문의를 정리해 주시고, 지영 씨는 새 포장 상자의 견적을 받아 주세요. 주차는 건물 뒤쪽만 됩니다. ";
const ENGLISH: &str = "The review is on Tuesday at 10 a.m. in room 302. Sales were $12,400 last month and 37 orders came back. \
                       Please bring the new quote for the boxes, and park behind the building. ";

fn path(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../models").join(file)
}

/// `text`를 되풀이한 `length`글자.
fn long(text: &str, length: usize) -> String {
    let text: String = text.chars().cycle().take(length - 1).collect();
    format!("{}.", text.trim_end())
}

fn before(target: &str) -> [Before; 1] {
    // 고친 글은 처음의 글과 길이가 같다.
    [Before {
        target: target.replacen("10", "11", 1),
        said: "11시를 10시로 바꿔 줘".to_owned(),
        result: target.to_owned(),
    }]
}

fn order<'a>(target: &'a str, before: &'a [Before], writer: Kind, think: bool) -> Order<'a> {
    Order { target, said: "더 공손하게 바꿔 줘", before, dictionary: &[], writer, think, masks: false }
}

/// 맡길 수 있는 가장 긴 글은 어느 모델에나 들어가고, 처음 고칠 때는 생각할 자리도 남는다.
#[test]
#[ignore = "needs model files"]
fn the_longest_text_fits_in_every_model() {
    for (kind, file) in MODELS {
        let chat = Chat::open_in(&path(file), 4, None).unwrap();
        for (name, text) in [("Korean", KOREAN), ("English", ENGLISH)] {
            for length in [275, LONGEST] {
                let target = long(text, length);
                let earlier = before(&target);
                for before in [&[][..], &earlier] {
                    let mut left = Vec::new();
                    for think in [false, true] {
                        let ask = rewrite::ask(order(&target, before, kind, think)).unwrap();
                        let turns: Vec<Turn> = ask.messages.iter().map(turn).collect();
                        let question = Question {
                            turns: &turns,
                            fixed: ask.fixed,
                            thinking: ask.thought,
                            source: ask.source(),
                            limit: None,
                            sampling: None,
                            seed: 0,
                        };
                        let room = chat.room(&question);
                        let tokens = chat.prompt(&turns, think).len();
                        assert!(before.len() == 1 || room.is_ok(), "{kind:?} {name} {length}: {room:?}");
                        assert!(before.len() == 1 || !think || room.as_ref().is_ok_and(|room| *room >= Some(256)));
                        left.push(match room {
                            Ok(room) => format!("{tokens} tokens, room {room:?}"),
                            Err(e) => format!("{tokens} tokens, needs {}", e.downcast::<TooLong>().unwrap().needed),
                        });
                    }
                    println!("{kind:?} {name} {length} before {}: {}", before.len(), left.join("; thinking: "));
                }
            }
        }
    }
}

/// 이어 고치는 가장 긴 글에도 답한다. 들어가지 않는 모델은 앞의 지시를 빼고 답한다.
#[test]
#[ignore = "needs model files"]
fn the_longest_text_is_answered_after_an_earlier_order() {
    for (kind, file) in MODELS {
        let mut writer = Writer::open(&path(file), 4, &Keep::default()).unwrap();
        let target = long(KOREAN, LONGEST);
        let ask = rewrite::ask(order(&target, &before(&target), kind, true)).unwrap();
        let done = writer.answer(&ask, &|| false, &mut |_| {}).unwrap().unwrap();
        println!("{kind:?}: thought for {} ms of {} ms, {:?}", done.thinking_ms, done.total_ms, done.text);
        assert!(!done.text.is_empty());
    }
}

fn turn(message: &rewrite::Message) -> Turn<'_> {
    match message.role {
        Role::System => Turn::System(&message.text),
        Role::User => Turn::User(&message.text),
        Role::Assistant => Turn::Assistant { thought: message.thought, text: &message.text },
    }
}
