//! 설정의 "앱 정보".

use verbatim_core::say;

use crate::{
    data::Data,
    item::Act,
    page::{Page, Plan, Room, Window},
    widgets::{Living, Row, Stack},
};

/// 릴리스할 때 이 파일의 값이 바뀐다.
pub const VERSION: &str = include_str!("../../../version.txt").trim_ascii();

const NUMBER: u64 = 1;
const LICENSES: u64 = 2;
const NPU: u64 = 3;

#[derive(Default)]
pub struct About {
    living: Living,
}

impl Page for About {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let mut stack = Stack::new(room);
        stack.back(say::settings::about(), room);
        let mut rows = vec![Row::new(NUMBER, say::settings::version()).value(VERSION)];
        rows.extend(data.state.npu.as_ref().map(|npu| Row::new(NPU, "NPU").value(npu)));
        rows.push(Row::new(LICENSES, say::settings::licenses()).opens(Act::Show(Window::License)));
        stack.group("", rows, &mut self.living, room);
        stack.finish(room)
    }
}
