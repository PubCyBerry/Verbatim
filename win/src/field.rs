//! 지금 입력을 받는 칸을 접근성 기능(UI Automation)으로 읽는다. 읽을 수 있는 칸에서만 이미 적은 글을 바꾼다.

use std::{
    ptr, slice, thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    ghost::{self, Font, Place},
    typist::{Step, ends_with, plain},
};
use windows::{
    Win32::{
        Foundation::RECT,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            Ole::SafeArrayDestroy,
        },
        UI::Accessibility::{
            CUIAutomation8, IUIAutomation2, IUIAutomationTextPattern, IUIAutomationTextRange,
            TextPatternRangeEndpoint_End as END, TextPatternRangeEndpoint_Start as START, TextUnit_Character,
            UIA_FontNameAttributeId, UIA_FontSizeAttributeId, UIA_FontWeightAttributeId,
            UIA_ForegroundColorAttributeId, UIA_IsItalicAttributeId, UIA_TextPatternId,
        },
    },
    core::{BSTR, Result},
};

use crate::{
    aim::Aim,
    com::Com,
    input::{self, Break},
};

/// 답하지 않는 앱을 기다리는 시간(ms).
const PATIENCE: u32 = 400;
/// 넣은 글이 칸에 나타나기를 기다리는 시간과 다시 보는 간격. 앱은 글쇠를 하나씩 받으므로 도중에 읽으면 글의 일부만 있다.
const ARRIVAL: Duration = Duration::from_millis(300);
/// 누르고 있는 Ctrl, Alt, Shift, Win을 떼기를 기다리는 시간.
const HELD: Duration = Duration::from_millis(400);
const AGAIN: Duration = Duration::from_millis(15);
/// 적은 글이 있는지 볼 때 그보다 더 읽는 글자의 수.
const AROUND: i32 = 8;

/// 칸을 읽는 것. 만든 스레드에서만 쓴다. 답이 늦을 수 있으므로 창을 그리는 스레드나 글쇠를 받는 스레드에서 쓰지 않는다.
pub struct Reader {
    automation: IUIAutomation2,
    _com: Com,
}

/// 칸에 글을 적지 못한 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// 바꿀 글이 커서 앞에 없다. 아무것도 넣지 않았다.
    Gone,
    /// 다른 칸으로 옮겼거나 사용자가 손댔다. 아무것도 넣지 않았다.
    Moved,
    Refused,
    /// 사용자가 Ctrl, Alt, Shift, Win 가운데 하나를 누르고 있다. 아무것도 넣지 않았으니 나중에 다시 하면 된다.
    Held,
    /// 비밀번호 칸이다.
    Password,
}

impl Reader {
    pub fn new() -> Result<Self> {
        let com = Com::open()?;
        // SAFETY: 받은 것은 참조를 세는 COM 객체다.
        unsafe {
            let automation: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            automation.SetConnectionTimeout(PATIENCE)?;
            automation.SetTransactionTimeout(PATIENCE)?;
            Ok(Self { automation, _com: com })
        }
    }

    /// 커서의 자리. 글을 골라 두었거나 글을 알려 주지 않는 칸이면 `None`.
    fn caret(&self) -> Option<IUIAutomationTextRange> {
        // SAFETY: 받은 것은 모두 참조를 세는 COM 객체다.
        unsafe {
            let focused = self.automation.GetFocusedElement().ok()?;
            // 웹페이지는 창을 바꾸지 않고 커서를 비밀번호 칸으로 옮길 수 있다. 그 칸의 글은 읽지 않는다.
            if focused.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            let text: IUIAutomationTextPattern = focused.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
            let selected = text.GetSelection().ok()?;
            if selected.Length().ok()? != 1 {
                return None;
            }
            let caret = selected.GetElement(0).ok()?;
            (caret.CompareEndpoints(START, &caret, END).ok()? == 0).then_some(caret)
        }
    }

    /// 커서와 그 앞의 `count`글자.
    fn behind(&self, count: i32) -> Option<(IUIAutomationTextRange, IUIAutomationTextRange)> {
        let caret = self.caret()?;
        // SAFETY: 위와 같다.
        unsafe {
            let range = caret.Clone().ok()?;
            range.MoveEndpointByUnit(START, TextUnit_Character, -count).ok()?;
            Some((caret, range))
        }
    }

    /// 비밀번호 칸인지 여부. 여기에는 말한 글을 적지 않는다. 시작할 때와 글을 적기 직전에 본다.
    pub fn is_password(&self) -> bool {
        // SAFETY: 받은 것은 모두 참조를 세는 COM 객체다.
        unsafe { self.automation.GetFocusedElement().and_then(|focused| focused.CurrentIsPassword()) }
            .is_ok_and(|password| password.as_bool())
    }

    /// 커서 앞의 글. 방금 넣은 `text`가 아직 다 나타나지 않았으면 잠시 기다린다. 읽을 수 없는 칸이면 `None`.
    pub fn before(&self, text: &str) -> Option<String> {
        let end = Instant::now() + ARRIVAL;
        loop {
            let before = self.read(text)?;
            if ends_with(&before, text) || Instant::now() >= end {
                return Some(before);
            }
            thread::sleep(AGAIN);
        }
    }

    /// 커서 앞의 글을 `count`글자까지 읽는다. 말한 글을 앞의 글에 맞춰 띄어 쓰는 데 쓴다. 비밀번호 칸은 읽지 않는다.
    pub fn context(&self, count: usize) -> Option<String> {
        let (_, range) = self.behind(count as i32)?;
        // SAFETY: 받은 것은 참조를 세는 COM 객체다.
        unsafe { range.GetText(-1).ok().map(|text| text.to_string()) }
    }

    fn read(&self, text: &str) -> Option<String> {
        let (_, range) = self.behind(text.chars().count() as i32 + AROUND)?;
        // SAFETY: 위와 같다.
        unsafe { range.GetText(-1).ok().map(|text| text.to_string()) }
    }

    /// 커서 바로 앞의 `text`를 고른다. 거기에 없으면 `false`이고 아무것도 바꾸지 않는다.
    fn pick(&self, text: &str) -> bool {
        let Some((caret, range)) = self.behind(text.chars().count() as i32) else { return false };
        let want = plain(text);
        // SAFETY: 위와 같다.
        unsafe {
            // 글자를 세는 방법이 앱마다 달라, 읽은 글이 바꿀 글과 같아질 때까지 앞을 한 글자씩 줄이거나 늘린다.
            for _ in 0..=want.len() {
                let Ok(read) = range.GetText(-1) else { return false };
                let read = plain(&read.to_string());
                if read == want {
                    return matches!(range.CompareEndpoints(END, &caret, START), Ok(0)) && range.Select().is_ok();
                }
                let step = match (read.ends_with(&want), want.ends_with(&read)) {
                    (true, _) => 1,
                    (_, true) => -1,
                    _ => return false,
                };
                if !matches!(range.MoveEndpointByUnit(START, TextUnit_Character, step), Ok(moved) if moved != 0) {
                    return false;
                }
            }
            false
        }
    }

    /// 커서 앞의 낱말이 놓인 자리. `text`는 커서 앞의 글이고 마지막 줄만 본다. 글이 없거나 자리를 알려 주지 않는 칸이면 `None`.
    pub fn place(&self, text: &str) -> Option<Place> {
        let text = plain(text);
        // 마지막 문단의 끝에 줄바꿈을 붙여 알려 주는 앱이 있다. 커서는 그 앞에 있다.
        let line = text.trim_end_matches('\n').rsplit('\n').next()?;
        let word = line.split_whitespace().next_back()?;
        let gap = &line[line.trim_end().len()..];
        let (caret, tail) = self.behind((word.chars().count() + gap.chars().count()) as i32)?;
        // SAFETY: 받은 것은 모두 참조를 세는 COM 객체이고, 사각형은 `rects`가 옮긴 뒤 놓는다.
        unsafe {
            if plain(&tail.GetText(-1).ok()?.to_string()) != plain(&format!("{word}{gap}")) {
                return None;
            }
            let range = tail;
            if !gap.is_empty() {
                range.MoveEndpointByUnit(END, TextUnit_Character, -(gap.chars().count() as i32)).ok()?;
            }
            // 낱말이 두 줄에 걸치면 폭을 견줄 수 없다.
            let [whole] = self.rects(&range)?[..] else { return None };
            let run = ghost::run(word);
            let past = word.chars().count() - run.end;
            range.MoveEndpointByUnit(START, TextUnit_Character, run.start as i32).ok()?;
            range.MoveEndpointByUnit(END, TextUnit_Character, -(past as i32)).ok()?;
            let [drawn] = self.rects(&range)?[..] else { return None };
            let after = caret.Clone().ok()?;
            after.MoveEndpointByUnit(END, TextUnit_Character, 1).ok()?;
            let after = after.GetText(1).ok()?.to_string();
            let focused = self.automation.GetFocusedElement().ok()?;
            let ask = |kind| range.GetAttributeValue(kind).ok();
            let number = |kind| ask(kind).and_then(|value| i32::try_from(&value).ok());
            let font = Font {
                name: ask(UIA_FontNameAttributeId)
                    .and_then(|name| BSTR::try_from(&name).ok())
                    .map(|name| name.to_string()),
                size: ask(UIA_FontSizeAttributeId).and_then(|size| f64::try_from(&size).ok()).map(|size| size as f32),
                weight: number(UIA_FontWeightAttributeId).and_then(|weight| u16::try_from(weight).ok()),
                italic: ask(UIA_IsItalicAttributeId).is_some_and(|value| bool::try_from(&value).unwrap_or(false)),
            };
            // 빨강이 가장 아래의 바이트다.
            let ink = number(UIA_ForegroundColorAttributeId).map(|color| {
                let [red, green, blue, _] = color.to_le_bytes();
                [red, green, blue]
            });
            Some(Place {
                sample: word.chars().skip(run.start).take(run.len()).collect(),
                left: drawn.left as f32,
                right: drawn.right as f32,
                edge: whole.right as f32,
                top: drawn.top as f32,
                bottom: drawn.bottom as f32,
                gap: gap.to_owned(),
                end: focused.CurrentBoundingRectangle().ok()?.right as f32,
                last: after.chars().all(|c| matches!(c, '\r' | '\n' | '\u{b}')),
                font,
                ink,
            })
        }
    }

    /// 글이 놓인 자리. 줄마다 하나다.
    fn rects(&self, range: &IUIAutomationTextRange) -> Option<Vec<RECT>> {
        // SAFETY: 시스템이 만든 배열을 옮겨 적고 한 번씩 놓는다.
        unsafe {
            let array = range.GetBoundingRectangles().ok()?;
            let mut rects = ptr::null_mut();
            let count = self.automation.SafeArrayToRectNativeArray(array, &mut rects);
            drop(SafeArrayDestroy(array));
            let count = usize::try_from(count.ok()?).ok().filter(|_| !rects.is_null())?;
            let copied = slice::from_raw_parts(rects, count).to_vec();
            CoTaskMemFree(Some(rects.cast()));
            Some(copied)
        }
    }

    /// `step`을 한다. 바꿀 글을 고르지 못하거나 `aim`이 아니면 넣지 않는다.
    pub fn apply(&self, step: &Step, line_break: Break, aim: &Aim) -> std::result::Result<(), Failed> {
        let Step::Write { over, text } = step else { return Ok(()) };
        if !aim.holds() {
            return Err(Failed::Moved);
        }
        if self.is_password() {
            return Err(Failed::Password);
        }
        // 글을 고르기 전에 기다린다. 고른 채 기다리면 그동안 누른 글쇠가 고른 글을 지운다.
        if !input::hands_off(HELD) {
            return Err(Failed::Held);
        }
        if !over.is_empty() && !self.pick(over) {
            return Err(Failed::Gone);
        }
        // 칸을 읽는 동안 옮겼을 수 있으므로 글쇠를 넣기 직전에 다시 본다.
        if !aim.holds() {
            return Err(Failed::Moved);
        }
        match (over.is_empty(), text.is_empty()) {
            // 고른 글을 지우기만 한다.
            (false, true) => input::erase(),
            _ => input::write(text, line_break),
        }
        .map_err(|_| Failed::Refused)
    }
}
