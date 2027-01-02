//! 설정의 "앱 정보". 새 버전을 확인하고 설치하며, 달라진 것과 문제를 적는 페이지를 연다.

use verbatim_core::{
    fmt,
    ipc::Command,
    keyboard::Setup,
    say::{self, terms},
    settings::Change,
    update::{RELEASES, Status, Trouble, report},
};

use crate::{
    data::Data,
    item::{Act, Order},
    page::{Page, Plan, Room},
    stage::Time,
    widgets::{Living, Row, Stack, flip},
};

/// 릴리스할 때 이 파일의 값이 바뀐다.
pub const VERSION: &str = include_str!("../../../version.txt").trim_ascii();

const NUMBER: u64 = 1;
const AUTO: u64 = 2;
const GITHUB: u64 = 3;

#[derive(Default)]
pub struct About {
    living: Living,
}

fn ask(command: Command) -> Act {
    Act::Do(Order::Ask(command))
}

fn version(status: Status) -> Row {
    let row = Row::new(NUMBER, say::settings::version(VERSION));
    let check = |row: Row| row.button(say::settings::check_update(), ask(Command::CheckUpdate));
    let install = |row: Row| row.button(say::settings::update(), ask(Command::Update));
    match status {
        Status::Unknown => check(row),
        Status::Asking => check(row.detail(say::settings::checking_update())).enabled(false),
        Status::Latest => check(row.detail(say::settings::latest_version())),
        Status::Ready { version, bytes } => {
            install(row.detail(say::settings::update_ready(&version.to_string(), &fmt::bytes(bytes))))
        }
        Status::Prepared { version } => install(row.detail(say::settings::update_prepared(&version.to_string()))),
        Status::Receiving(transfer) => row.below(transfer).button(terms::cancel(), ask(Command::CancelUpdate)),
        // 시스템이 묻는 창을 닫고 돌아왔을 수 있어 다시 누를 수 있게 둔다.
        Status::Installing => install(row.detail(say::settings::installing_update())),
        Status::Failed(Trouble::Ask) => check(row.failed(say::settings::update_not_checked())),
        Status::Failed(trouble) => install(row.failed(match trouble {
            Trouble::Ask | Trouble::Receive => say::settings::update_not_received(),
            Trouble::Space => say::settings::update_no_space(),
            Trouble::Refused => say::settings::update_refused(),
            Trouble::Install => say::settings::update_not_installed(),
            Trouble::Busy => say::settings::update_waits(),
        })),
    }
}

impl Page for About {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let mut stack = Stack::new(room);
        stack.back(say::settings::about(), room);
        let mut rows = vec![version(data.state.update)];
        // 저절로 설치하는 것은 휴대폰에서만 한다.
        if data.state.keyboard != Setup::Unsupported {
            let auto = Row::new(AUTO, say::settings::auto_update()).detail(say::settings::auto_update_note());
            rows.push(auto.switch(data.state.settings.updates));
        }
        let pages = [(say::settings::changes(), RELEASES.to_owned()), (say::settings::report(), report(VERSION))];
        let pages = pages.map(|(name, page)| (name.to_owned(), ask(Command::OpenUrl(page))));
        rows.push(Row::new(GITHUB, "GitHub").buttons(pages));
        stack.group("", rows, &mut self.living, room);
        stack.finish(room)
    }

    fn act(&mut self, _: &'static str, number: u64, data: &Data, _: Time) -> Vec<Act> {
        let on = data.state.settings.updates;
        if number == AUTO { flip(!on, Command::Change(Change::Updates(!on))) } else { Vec::new() }
    }
}

#[cfg(test)]
mod tests;
