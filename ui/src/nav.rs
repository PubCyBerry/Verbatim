//! 화면 사이의 이동과 뒤로 가기.

use leptos::prelude::*;
use verbatim_core::ipc::Command;

use crate::bridge;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    History,
    Dictionary,
    Settings,
    Models,
    /// 설정의 "고급".
    Tuning,
    /// 받아쓰고 있거나 방금 받아쓴 글.
    Dictation,
    /// 목록에서 연 기록.
    Record,
}

impl Page {
    /// 아래 막대에 표시할 탭.
    pub fn tab(self) -> Self {
        match self {
            Self::Models | Self::Tuning => Self::Settings,
            Self::Record | Self::Dictation => Self::History,
            tab => tab,
        }
    }
}

/// 지금 보고 있는 화면.
#[derive(Clone, Copy)]
pub struct Nav {
    /// 지나온 화면. 끝이 지금 화면이고 처음은 항상 홈이다.
    path: RwSignal<Vec<Page>>,
    /// 화면을 나가기 전에 먼저 닫을 것. 끝이 가장 나중에 연 것이다.
    layers: StoredValue<Vec<RwSignal<bool>>>,
}

impl Nav {
    pub fn new() -> Self {
        Self { path: RwSignal::new(vec![Page::Home]), layers: StoredValue::default() }
    }

    pub fn page(self) -> Page {
        self.path.with(|path| *path.last().expect("home is always there"))
    }

    /// `page`를 연다. 탭은 홈 바로 위에 열고 나머지는 지금 화면 위에 연다.
    pub fn open(self, page: Page) {
        self.path.update(|path| {
            if page.tab() == page {
                path.truncate(1);
            }
            if path.last() != Some(&page) {
                path.push(page);
            }
        });
    }

    /// 앞 화면으로 돌아간다.
    pub fn back(self) {
        self.path.update(|path| {
            if path.len() > 1 {
                path.pop();
            }
        });
    }

    /// 지금 컴포넌트가 화면에 있는 동안 뒤로 가기를 누르면 화면을 나가지 않고 `open`을 끈다.
    pub fn close_first(self, open: RwSignal<bool>) {
        self.layers.update_value(|layers| layers.push(open));
        on_cleanup(move || self.layers.update_value(|layers| layers.retain(|&layer| layer != open)));
    }

    /// 기기의 뒤로 가기. 홈에서는 앱을 끝내지 않고 홈 화면으로 나간다.
    pub fn press_back(self) {
        if let Some(open) = self.layers.with_value(|layers| layers.last().copied()) {
            open.set(false);
        } else if self.path.with_untracked(Vec::len) > 1 {
            self.back();
        } else {
            bridge::send(Command::Leave);
        }
    }
}

pub fn nav() -> Nav {
    expect_context()
}
