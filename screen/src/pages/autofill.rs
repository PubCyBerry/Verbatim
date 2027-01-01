//! 설정의 "인증번호와 비밀번호 제안". 자동 완성 서비스의 제안을 키보드에 보일지와, 어느 서비스를 쓰는지다.

use verbatim_core::{
    ipc::Command,
    say::{self, terms},
    settings::Change,
};

use crate::{
    data::Data,
    item::{Act, Id, Order},
    page::{Page, Plan, Room},
    stage::Time,
    widgets::{CAPTION, Living, Row, Stack, flip},
};

const SHOW: u64 = 1;
const SERVICE: u64 = 2;

#[derive(Default)]
pub struct Autofill {
    living: Living,
}

impl Page for Autofill {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let mut stack = Stack::new(room);
        stack.back(terms::autofill(), room);
        let service =
            Row::new(SERVICE, say::settings::autofill_service()).opens(Act::Do(Order::Ask(Command::OpenAutofill)));
        let rows = vec![
            Row::new(SHOW, say::settings::autofill_show()).switch(data.state.settings.offers),
            match &data.state.autofill {
                Some(name) => service.value(name),
                None => service,
            },
        ];
        stack.group("", rows, &mut self.living, room);
        stack.space(16.0, room);
        // 서비스를 바꾸면 달라지는 것.
        let notes = [("code", say::settings::autofill_code()), ("passwords", say::settings::autofill_passwords())];
        for (id, note) in notes {
            stack.words(Id::one(id), note, CAPTION, room.colors.ink_3, room);
            stack.space(4.0, room);
        }
        stack.finish(room)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let on = data.state.settings.offers;
        if number == SHOW { flip(!on, Command::Change(Change::Offers(!on))) } else { Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeCalendar;

    #[test]
    fn the_offers_can_be_turned_off() {
        let mut data = Data::new(Box::new(FakeCalendar));
        for on in [true, false] {
            data.state.settings.offers = on;
            let acts = Autofill::default().act("row", SHOW, &data, Time::ZERO);
            assert_eq!(acts, flip(!on, Command::Change(Change::Offers(!on))));
        }
    }
}
