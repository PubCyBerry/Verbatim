//! 모델의 목록. 줄을 누르면 그 모델을 받고, 고르고, 지우는 패널이 열린다.

use verbatim_core::{
    catalog::{self, Model},
    paint::{Face, Icon, Rect, Style},
};

use crate::{
    data::Data,
    item::{Act, Id, Item, Look, Press, Role},
    page::{Page, PageName, Plan, Room, Window},
    pages::compare,
    sheet::model::{in_use, specs},
    widgets::{CAPTION, Facts, Living, OUT, Row, Side, Stack, Words, text},
};

/// 줄의 위와 아래, 이름에서 값 칸과 진행 막대까지, 이름과 표지 사이의 폭(dp).
const PAD: f32 = 20.0;
const BOTTOM: f32 = 16.0;
const APART: f32 = 15.0;
const ABOVE_BAR: f32 = 8.0;
const BETWEEN: f32 = 8.0;

const ICON: f32 = 24.0;

/// 음성 파일이나 녹음을 받아쓰는 동안 음성 모델의 목록 위에 적는 글.
const LATER: &str = "모델을 바꾸면 지금 하는 받아쓰기가 끝난 뒤에 바뀝니다";

/// 글 고치기의 모델을 고르는 데 도움이 되는 글.
const LIGHTER: &str = "메모리가 모자라 Gemma 4 E2B를 열지 못하면 Raon-1 nano를 쓰세요. 메모리를 덜 쓰지만 더 느리고, 자동 포맷에는 쓰이지 않습니다.";

#[derive(Default)]
pub struct Models {
    living: Living,
}

impl Page for Models {
    fn lay(&mut self, data: &Data, room: &mut Room) -> Plan {
        let mut stack = Stack::new(room);
        stack.back("모델", room);
        // 견줄 것이 있어야 한다.
        if compare::models(data).nth(1).is_some() {
            let row = Row::new(0, "음성 모델 비교").opens(Act::Open(PageName::Compare));
            stack.space(16.0, room);
            stack.block(vec![row], &mut self.living, room);
        }
        let mut number = 0;
        for (title, models) in
            [("음성 인식", &catalog::ALL[..]), ("화자 구분", &[catalog::DIARIZER]), ("글 고치기", &catalog::WRITERS)]
        {
            stack.space(32.0, room);
            let (at, color) = ((stack.left, stack.y), room.colors.ink_2);
            let item = text(Id("section", number), title, at, CAPTION, color, room).node(Role::Heading, title);
            stack.y += item.rect.h + room.dp(8.0);
            stack.items.push(item);
            // 받아쓰는 도중에 모델을 바꾸면 앞뒤의 글이 달라지므로 앱이 끝날 때까지 미룬다.
            if number == 0 && data.state.importing.is_some() {
                stack.words(Id::one("later"), LATER, CAPTION, room.colors.ink_2, room);
            }
            if models[0] == catalog::DEFAULT_WRITER {
                stack.words(Id::one("lighter"), LIGHTER, CAPTION, room.colors.ink_2, room);
            }
            for (i, &model) in models.iter().enumerate() {
                self.row(model, number, i + 1 < models.len(), data, &mut stack, room);
                number += 1;
            }
        }
        stack.space(16.0, room);
        let note = "전사 시간은 Galaxy S25에서 음성 1분을 전사하는 데 걸린 시간입니다.";
        stack.words(Id::one("note"), note, CAPTION, room.colors.ink_3, room);
        stack.finish(room)
    }
}

/// `model`의 줄.
pub fn row_of(model: Model) -> Id {
    Id("model", catalog::every().position(|one| one == model).expect("every model is listed") as u64)
}

impl Models {
    /// 모델 하나의 줄. `lined`면 아래에 선을 긋는다.
    fn row(&mut self, model: Model, number: u64, lined: bool, data: &Data, stack: &mut Stack, room: &mut Room) {
        let (state, width) = (&data.state, stack.width);
        let file = state.model(model).file;
        let used = in_use(state, model);
        let (out, pad, thin, colors) = (room.dp(OUT), room.dp(PAD), room.dp(1.0).max(1.0), room.colors);
        let (glyph, between, inset) = (room.dp(ICON), room.dp(BETWEEN), room.dp(2.0));

        let mut tags = vec![(Words::single(model.quant, CAPTION, room), colors.fill, colors.ink_2)];
        let recommended = if model == catalog::DEFAULT_WRITER { ", 추천" } else { "" };
        if !recommended.is_empty() {
            tags.push((Words::single("추천", CAPTION, room), colors.accent_soft, colors.accent));
        }
        // 표지를 모두 나란히 놓은 크기.
        let wide: f32 = tags.iter().map(|(words, ..)| words.width() + between * 2.0).sum();
        let badge = (wide + between * (tags.len() - 1) as f32, tags[0].0.height() + inset * 2.0);
        let room_for_name = width - glyph - between;
        let name = Words::new(model.name, Face::new(Style::Head), room_for_name, room);
        // 이름 옆에 자리가 없으면 표지를 다음 줄에 둔다.
        let beside = name.width() + between + badge.0 <= room_for_name;
        let line = if beside { name.height().max(badge.1) } else { name.height() + inset * 2.0 + badge.1 };
        let below = pad + line + room.dp(if file.transfer.is_some() { ABOVE_BAR } else { APART });
        let facts = Facts::new(specs(state, model), width, room);
        let detail = file.transfer.map_or(facts.height(), |transfer| Living::progress_height(transfer, width, room));
        let height = below + detail + room.dp(BOTTOM);

        let icon = match file {
            _ if file.transfer.is_some() => None,
            _ if used => Some((Icon::Check, colors.accent)),
            _ if file.installed => None,
            _ => Some((Icon::Download, colors.ink_3)),
        };
        let look = Look::paint(|painter| {
            let top = if beside { pad + (line - name.height()) / 2.0 } else { pad };
            name.draw(painter, (out, top), room_for_name, Side::Start, colors.ink);
            let mut at = if beside {
                (out + name.width() + between, pad + (line - badge.1) / 2.0)
            } else {
                (out, pad + name.height() + inset * 2.0)
            };
            for (words, back, ink) in &tags {
                let width = words.width() + between * 2.0;
                painter.fill(Rect::new(at.0, at.1, width, badge.1), badge.1 / 2.0, *back);
                words.draw(painter, (at.0 + between, at.1 + inset), words.width(), Side::Start, *ink);
                at.0 += width + between;
            }
            if let Some((icon, color)) = icon {
                let center = (out + width - glyph / 2.0, pad + name.height().min(line) / 2.0);
                painter.icon(icon, center, glyph, 0.0, color);
            }
            if file.transfer.is_none() {
                facts.draw(painter, (out, below), &colors);
            }
            if lined {
                painter.fill(Rect::new(out, height - thin, width, thin), 0.0, colors.line);
            }
        });
        let status = match file {
            _ if file.transfer.is_some() => "받는 중",
            _ if used => "사용 중",
            _ if file.installed => "받음",
            _ => "받지 않음",
        };
        let rect = Rect::new(stack.left - out, stack.y, width + out * 2.0, height);
        let item = Item::new(Id("model", number), rect, look)
            .act(Act::Show(Window::Model(model)), Press::Wide)
            .node(Role::Button, format!("{}{recommended}, {status}, {}", model.title(), facts.read()));
        stack.items.push(item);
        if let Some(transfer) = file.transfer {
            let bar = self.living.progress(number, transfer, (stack.left, stack.y + below), width, room);
            stack.items.extend(bar.into_iter().map(|item| item.on(Id("model", number))));
        }
        stack.y += height;
    }
}

#[cfg(test)]
mod tests {
    use verbatim_core::{
        import::Importing,
        ipc::Event,
        settings::Settings,
        state::{State, Transfer},
    };

    use super::*;
    use crate::{
        PageName, Screen, Shape, Time,
        fake::{FakeCalendar, FakeStage},
    };

    fn shown(state: State, width: f32) -> Screen {
        let shape = Shape {
            width,
            height: 4_000.0,
            density: 1.0,
            insets: [24.0, 0.0, 16.0, 0.0],
            typing: false,
            dark: false,
            reduced: true,
        };
        let (mut screen, mut stage) = (Screen::new(Box::new(FakeCalendar), shape), FakeStage::new());
        screen.apply(Event::State(Box::new(state)), Time::ZERO);
        screen.go(Act::Open(PageName::Models), Time::ZERO);
        screen.frame(Time::ZERO, &mut stage);
        screen
    }

    #[test]
    fn models_can_be_compared_when_there_are_two() {
        let mut state = State::new(Settings::default());
        // 화자 구분 모델과 언어 모델은 세지 않는다.
        for model in [catalog::ALL[0], catalog::DIARIZER, catalog::WRITERS[0]] {
            state.model_mut(model).file.installed = true;
        }
        let offers = |state: &State| {
            shown(state.clone(), 360.0).nodes().iter().any(|placed| placed.node.name == "음성 모델 비교")
        };
        assert!(!offers(&state));
        state.model_mut(catalog::ALL[1]).file.installed = true;
        assert!(offers(&state));
    }

    #[test]
    fn a_file_being_transcribed_puts_off_the_change() {
        let mut state = State::new(Settings::default());
        let told = |state: &State| shown(state.clone(), 360.0).nodes().iter().any(|placed| placed.node.name == LATER);
        assert!(!told(&state));
        state.importing = Some(Importing::default());
        assert!(told(&state));
    }

    #[test]
    fn every_model_is_listed_with_its_state() {
        let mut state = State::new(Settings::default());
        let writer = catalog::WRITERS[1];
        state.settings.writer = writer;
        state.model_mut(writer).file.installed = true;
        let moving = catalog::WRITERS[2];
        let transfer = Transfer { done_bytes: 1, total_bytes: moving.size_bytes, ..Transfer::default() };
        state.model_mut(moving).file.transfer = Some(transfer);
        // 좁으면 표지가 이름의 아래로 내려간다.
        for width in [360.0, 200.0] {
            let screen = shown(state.clone(), width);
            let nodes = screen.nodes();
            let named = |start: String| {
                let found = nodes.iter().find(|placed| placed.node.name.starts_with(&start));
                found.unwrap_or_else(|| panic!("{start}"))
            };
            for model in catalog::every() {
                assert!(named(model.title()).clicks, "{}", model.title());
            }
            named(format!("{}, 사용 중", writer.title()));
            named(format!("{}, 받는 중", moving.title()));
            named(format!("{}, 추천, 받지 않음", catalog::DEFAULT_WRITER.title()));
            named(format!("{}, 받지 않음", catalog::DIARIZER.title()));
            assert_eq!(nodes.iter().filter(|placed| placed.node.role == Role::Progress).count(), 1);
        }
    }
}
