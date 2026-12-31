//! 지금 입력을 받는 칸을 접근성 기능(UI Automation)으로 읽는다. 읽을 수 있는 칸에서만 이미 적은 글을 바꾼다.

use std::{
    ptr, slice, thread,
    time::{Duration, Instant},
};

use verbatim_core::{
    ghost::{Font, Place},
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
            UIA_FontNameAttributeId, UIA_FontSizeAttributeId, UIA_TextPatternId,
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
        if self.is_password() {
            return None;
        }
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

    /// 커서의 자리. `typed`는 이 앱이 적은 글이고, 그 끝의 낱말로 글꼴을 견준다. 적은 글이 없거나 자리를 알려 주지 않는 칸이면
    /// `None`.
    pub fn place(&self, typed: &str) -> Option<Place> {
        let sample = typed.split_whitespace().next_back().filter(|_| !typed.ends_with(char::is_whitespace))?;
        let (caret, range) = self.behind(sample.chars().count() as i32)?;
        // SAFETY: 받은 것은 모두 참조를 세는 COM 객체이고, 사각형은 `rects`가 옮긴 뒤 놓는다.
        unsafe {
            if range.GetText(-1).ok()? != sample {
                return None;
            }
            // 낱말이 두 줄에 걸치면 폭을 견줄 수 없다.
            let [word] = self.rects(&range)?[..] else { return None };
            let after = caret.Clone().ok()?;
            after.MoveEndpointByUnit(END, TextUnit_Character, 1).ok()?;
            let after = after.GetText(1).ok()?.to_string();
            let focused = self.automation.GetFocusedElement().ok()?;
            let font = Font {
                name: BSTR::try_from(&range.GetAttributeValue(UIA_FontNameAttributeId).ok()?)
                    .ok()
                    .map(|name| name.to_string()),
                size: f64::try_from(&range.GetAttributeValue(UIA_FontSizeAttributeId).ok()?)
                    .ok()
                    .map(|size| size as f32),
            };
            Some(Place {
                left: word.right as f32,
                top: word.top as f32,
                bottom: word.bottom as f32,
                end: focused.CurrentBoundingRectangle().ok()?.right as f32,
                last: after.chars().all(|c| matches!(c, '\r' | '\n' | '\u{b}')),
                sample: sample.to_owned(),
                shown: (word.right - word.left) as f32,
                font,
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
