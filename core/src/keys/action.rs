//! 키보드가 입력란에 하는 일.

use std::{fmt, ops::Deref};

use super::Shortcut;

/// 할당하지 않고 넘기는 짧은 글.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Text {
    len: u8,
    bytes: [u8; Self::MAX],
}

impl Text {
    /// 담을 수 있는 UTF-8 길이.
    pub const MAX: usize = 63;

    pub const EMPTY: Self = Self { len: 0, bytes: [0; Self::MAX] };

    /// 길이가 [`Self::MAX`]를 넘으면 `None`.
    pub fn new(text: &str) -> Option<Self> {
        let mut bytes = [0; Self::MAX];
        bytes.get_mut(..text.len())?.copy_from_slice(text.as_bytes());
        Some(Self { len: text.len() as u8, bytes })
    }
}

impl From<char> for Text {
    fn from(c: char) -> Self {
        let mut bytes = [0; Self::MAX];
        let len = c.encode_utf8(&mut bytes).len() as u8;
        Self { len, bytes }
    }
}

impl FromIterator<char> for Text {
    /// 길이가 [`Self::MAX`]를 넘는 만큼은 버린다.
    fn from_iter<I: IntoIterator<Item = char>>(chars: I) -> Self {
        let mut text = Self::EMPTY;
        for c in chars {
            let start = usize::from(text.len);
            let Some(room) = text.bytes.get_mut(start..start + c.len_utf8()) else { break };
            text.len += c.encode_utf8(room).len() as u8;
        }
        text
    }
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or_default()
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

/// 입력란이나 앱에 하는 일. 한 번에 받은 것은 `beginBatchEdit`와 `endBatchEdit`로 묶어 순서대로 한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// 조합 중인 글을 없애고 확정된 글을 넣는다. `commitText(text, 1)`.
    Commit(Text),
    /// 조합 중인 글을 이 글로 바꾼다. 비어 있으면 없앤다. `setComposingText(text, 1)`.
    Compose(Text),
    /// 조합 중인 글을 그대로 확정한다. 커서는 옮기지 않는다. `finishComposingText()`.
    Finish,
    /// 커서 앞의 글을 UTF-16 단위로 이만큼 지운다. `deleteSurroundingText(before, 0)`.
    Delete(u16),
    /// 고른 글을 지운다. 고른 글이 없으면 커서 앞의 글자 하나를 지운다. `KEYCODE_DEL`을 보낸다.
    Erase,
    /// 커서를 글자 하나만큼 옮긴다. 양수면 오른쪽이다. 그쪽에 글이 있을 때만 `KEYCODE_DPAD_LEFT`나 `KEYCODE_DPAD_RIGHT`를
    /// 보낸다. 글이 없는데 보내면 초점이 다른 View로 넘어간다.
    Cursor(i8),
    /// 보내기나 찾기처럼 입력란이 정한 일을 한다.
    Submit,
    /// 고른 글을 지운다. 고른 글이 없으면 커서 뒤의 글자 하나를 지운다. `KEYCODE_FORWARD_DEL`을 보낸다.
    EraseNext,
    /// 모두 고르기, 복사, 잘라내기, 되돌리기, 다시 하기. 붙여넣기는 [`Self::Paste`]로 한다.
    Shortcut(Shortcut),
    /// 복사한 글을 붙여넣게 한다. 앱이 직접 읽어 넣으므로 키보드는 그 글을 읽지 않는다. `performContextMenuAction(paste)`.
    Paste,
    /// 받아쓰기를 시작한다. 이미 듣고 있으면 멈춘다. 마이크 키를 누른 순간에 나온다.
    Voice,
    /// 마이크 키를 누르고 있다가 뗐다. 누르는 동안만 받아쓴 것이므로 멈춘다.
    VoiceEnd,
    /// 다른 키보드를 고르는 창을 연다.
    Keyboards,
}
