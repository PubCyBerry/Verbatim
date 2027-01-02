//! 언어 모델로 받아쓴 글을 저절로 다듬는다.
//!
//! 모델은 말한 낱말을 차례대로 옮겨 적거나 건너뛸 수만 있다([`Copy`]). 말하지 않은 말은 처음부터 나올 수 없으므로, 받은 답에서는 뺀 낱말에
//! 까닭이 있는지만 본다([`check`]). 까닭이 없으면 말한 글을 그대로 둔다.

mod copy;
mod cue;
mod drops;
mod finish;
mod marks;
pub(crate) mod mend;
mod parts;
mod prompt;
mod spare;
mod tok;
mod trim;
mod unlist;
mod wide;
mod worth;

pub use copy::Copy;
pub use drops::{When, check, unasked};
pub use finish::finished;
pub(crate) use marks::is_question;
pub use mend::mend;
pub use prompt::{Tongue, opening, order};
pub(crate) use unlist::relink;
pub use unlist::{is_led_by_task, is_short_list, unlist};
pub use worth::{hangs, worth};

/// 다듬을 가장 긴 글의 낱말과 글자의 수. 말 한 번에 이보다 길게 이어지는 일은 드물고, 길면 확인에 시간이 걸린다.
const LONGEST: usize = 100;
const LONGEST_TEXT: usize = 1000;

fn is_long(text: &str) -> bool {
    text.split_whitespace().count() > LONGEST || text.chars().count() > LONGEST_TEXT
}

/// 일본어와 중국어는 띄어 쓰지 않으므로 쉼표에서 나눈다. 전각 물음표도 같은 물음표로 본다.
fn split(text: &str) -> String {
    ['、', '。', '，'].iter().fold(text.replace('？', "?"), |text, c| text.replace(*c, &format!("{c} ")))
}
