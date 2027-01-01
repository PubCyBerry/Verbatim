//! 앱의 화면(`verbatim_screen`)을 Windows에서 Direct2D와 DirectWrite로 그린다.
//!
//! 무엇을 어디에 놓을지는 화면이 정한다. 말한 글은 오류나 로그에 적지 않는다.
#![cfg(windows)]
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]

mod canvas;
mod field;
mod fonts;
mod glass;
mod gpu;
mod pen;
mod system;
mod window;

pub use canvas::Canvas;
pub use fonts::{Extent, FieldFont, Fonts, family};
pub use glass::{Glass, Sketch};
pub use gpu::{Gpu, Sheet};
pub use pen::Pen;
pub use system::{Taste, WindowsCalendar};
pub use window::{Host, Window};
