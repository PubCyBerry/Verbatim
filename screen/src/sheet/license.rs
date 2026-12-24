//! 자판의 낱말 목록이 따르는 라이선스의 전문.

use verbatim_core::keys::lexicon;

use super::Body;
use crate::{
    data::Data,
    item::{Id, Item},
    page::Room,
    widgets::{CAPTION, Stack},
};

pub struct License;

impl Body for License {
    fn title(&self, _: &Data) -> String {
        "Apache License 2.0".to_owned()
    }

    fn lay(&mut self, _: &Data, width: f32, room: &mut Room) -> (Vec<Item>, f32) {
        let (mut stack, color) = (Stack::within(width), room.colors.ink_2);
        for (i, paragraph) in lexicon::license().enumerate() {
            stack.space(12.0, room);
            stack.words(Id("paragraph", i as u64), &paragraph, CAPTION, color, room);
        }
        (stack.items, stack.y)
    }
}
