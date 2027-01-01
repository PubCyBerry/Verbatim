//! 앱의 화면. 무엇을 어디에 놓고 어떻게 움직일지 정하며, 운영체제와 그리는 방법은 모른다.
//!
//! 페이지([`Page`])는 보이는 것([`Item`])을 적기만 한다. 그리기, 누르기, 움직이기, 화면 낭독기는 [`Screen`]이 같은 목록을 읽어 한다.
//! 그리는 곳은 [`Stage`]를, 앱은 [`Screen`]의 함수와 [`Order`]를 쓴다. 자리와 크기의 단위는 px이고, 디자인의 값은 [`Room::dp`]로
//! 바꾼다.

// 말한 글과 모델의 답이 시스템의 기록에 남지 않게, 로그는 verbatim_engine의 info!와 error!로만 적는다.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]

pub mod avatar;
pub mod cover;
pub mod data;
pub mod dock;
pub mod fake;
mod guide;
pub mod item;
pub mod nav;
pub mod page;
pub mod pages;
mod reach;
pub mod reading;
pub mod sample;
pub mod screen;
pub mod scroll;
pub mod sheet;
pub mod toast;
mod trail;
mod veil;
pub mod widgets;

pub use cover::{At, Cover, Row};
pub use data::{Calendar, Data, Local};
pub use item::{
    Act, Drag, Enter, Field, Grab, Id, Item, Keys, Live, Look, Node, Order, Press, Role, Selection, TextBlock,
};
pub use mark::{Mark, record};
pub use page::{Chosen, Line, Page, PageName, Plan, Room, Window, most_text};
pub use reach::reach;
pub use screen::{Gesture, Laid, Placed, Screen, Shape, Shown, Touch, TouchKind, Widths};
pub use stage::{Next, ROOT, Stage, Time};
pub use trail::Trail;
pub use veil::veil;
pub use verbatim_core::surface::{mark, stage};
