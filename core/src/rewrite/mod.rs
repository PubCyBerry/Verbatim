//! 자동 정리([`polish`](crate::polish))가 답을 확인할 때 쓰는, 값과 문장을 읽는 방법.

pub(crate) mod check;
pub(crate) mod facts;
pub(crate) mod tongue;

pub use crate::writer::{Message, Role, Writer};
