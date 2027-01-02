//! 입력란이 바라는 글의 종류.

use crate::keyboard::Field;

/// 입력란에 적는 글의 종류. 처음 여는 판과 맨 아랫줄의 키를 정한다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Text,
    Email,
    Url,
    Password,
    /// 숫자로만 된 비밀번호.
    Pin,
    Number,
    Phone,
    /// 날짜와 시각.
    Date,
}

impl Kind {
    /// 숫자판으로 적는지 여부.
    pub fn numeric(self) -> bool {
        matches!(self, Self::Pin | Self::Number | Self::Phone | Self::Date)
    }
}

/// 영어의 대문자를 자동으로 적는 방식.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Caps {
    #[default]
    Never,
    Sentences,
    Words,
    Always,
}

/// 글을 적을 입력란.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Editor {
    pub field: Field,
    pub kind: Kind,
    pub caps: Caps,
    /// 낱말을 제안해도 되는지 여부.
    pub suggest: bool,
    /// 기기가 잠겨 있는 동안 열었는지 여부. 다른 사람이 볼 수 있어 사용자의 말에서 나온 것을 제안하지 않는다.
    pub locked: bool,
    /// 적은 낱말과 누른 자리를 배워도 되는지 여부.
    pub learns: bool,
    /// 메신저의 대화 칸인지 여부. 앱의 이름을 아는 쪽이 정한다.
    pub talks: bool,
    /// 엔터가 줄바꿈이 아니라 보내기나 찾기인지 여부.
    pub submits: bool,
    /// 글을 읽을 수 없고 키 입력만 받는 곳인지 여부. 터미널이 여기에 든다.
    pub raw: bool,
    /// 앱이 영문 자판을 바라는지 여부.
    pub latin: bool,
}

impl Editor {
    /// Android의 `EditorInfo`에 있는 `inputType`과 `imeOptions`를 읽는다.
    pub fn from_editor(input_type: i32, ime_options: i32) -> Self {
        // InputType.TYPE_CLASS_*
        const CLASS: i32 = 0x0f;
        const TEXT: i32 = 1;
        const NUMBER: i32 = 2;
        const PHONE: i32 = 3;
        const DATETIME: i32 = 4;
        // TYPE_TEXT_VARIATION_*, TYPE_NUMBER_VARIATION_PASSWORD
        const VARIATION: i32 = 0xff0;
        const URI: i32 = 0x10;
        const EMAIL: i32 = 0x20;
        const WEB_EMAIL: i32 = 0xd0;
        const PASSWORD: i32 = 0x80;
        const VISIBLE_PASSWORD: i32 = 0x90;
        const WEB_PASSWORD: i32 = 0xe0;
        const NUMBER_PASSWORD: i32 = 0x10;
        // TYPE_TEXT_FLAG_*
        const CAP_CHARACTERS: i32 = 0x1000;
        const CAP_WORDS: i32 = 0x2000;
        const CAP_SENTENCES: i32 = 0x4000;
        const NO_SUGGESTIONS: i32 = 0x8_0000;
        // EditorInfo.IME_MASK_ACTION, IME_ACTION_GO, IME_ACTION_PREVIOUS, IME_FLAG_*
        const ACTION: i32 = 0xff;
        const GO: i32 = 2;
        const PREVIOUS: i32 = 7;
        const NO_ENTER_ACTION: i32 = 0x4000_0000;
        const FORCE_ASCII: i32 = i32::MIN;

        let field = Field::from_editor(input_type, ime_options);
        let (class, variation) = (input_type & CLASS, input_type & VARIATION);
        let kind = match (class, variation) {
            (TEXT, URI) => Kind::Url,
            (TEXT, EMAIL | WEB_EMAIL) => Kind::Email,
            (TEXT, PASSWORD | VISIBLE_PASSWORD | WEB_PASSWORD) => Kind::Password,
            (NUMBER, NUMBER_PASSWORD) => Kind::Pin,
            (NUMBER, _) => Kind::Number,
            (PHONE, _) => Kind::Phone,
            (DATETIME, _) => Kind::Date,
            _ => Kind::Text,
        };
        let has = |flag| class == TEXT && input_type & flag != 0;
        let caps = match kind {
            Kind::Text if has(CAP_CHARACTERS) => Caps::Always,
            Kind::Text if has(CAP_WORDS) => Caps::Words,
            Kind::Text if has(CAP_SENTENCES) => Caps::Sentences,
            _ => Caps::Never,
        };
        let suggest = class == TEXT && kind == Kind::Text && !has(NO_SUGGESTIONS);
        Self {
            field,
            kind,
            caps,
            suggest,
            locked: false,
            learns: suggest && !field.secret,
            talks: false,
            submits: ime_options & NO_ENTER_ACTION == 0 && (GO..=PREVIOUS).contains(&(ime_options & ACTION)),
            raw: class == 0,
            latin: ime_options & FORCE_ASCII != 0 || matches!(kind, Kind::Url | Kind::Email | Kind::Password),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_input_type_chooses_the_kind() {
        let kinds = [
            (0x0001, Kind::Text),
            (0x0011, Kind::Url),
            (0x0021, Kind::Email),
            (0x00d1, Kind::Email),
            (0x0081, Kind::Password),
            (0x0091, Kind::Password),
            (0x00e1, Kind::Password),
            (0x0012, Kind::Pin),
            (0x3002, Kind::Number),
            (0x0003, Kind::Phone),
            (0x0024, Kind::Date),
            (0x0000, Kind::Text),
        ];
        for (input_type, kind) in kinds {
            assert_eq!(Editor::from_editor(input_type, 0).kind, kind, "{input_type:#x}");
        }
    }

    #[test]
    fn capitals_follow_the_flags_of_a_text_field() {
        let caps = |input_type| Editor::from_editor(input_type, 0).caps;
        assert_eq!(caps(0x4001), Caps::Sentences);
        assert_eq!(caps(0x2001), Caps::Words);
        assert_eq!(caps(0x1001), Caps::Always);
        assert_eq!(caps(0x1), Caps::Never);
        // 숫자 입력란에서 같은 비트는 부호와 소수점을 뜻한다.
        assert_eq!(caps(0x3002), Caps::Never);
        assert_eq!(caps(0x4081), Caps::Never);
    }

    #[test]
    fn words_are_kept_only_from_plain_text() {
        let suggest = |input_type, ime_options| Editor::from_editor(input_type, ime_options).suggest;
        assert!(suggest(0x1, 0));
        assert!(suggest(0x1, 3));
        for (input_type, ime_options) in [(0x81, 0), (0x12, 0), (0x8_0001, 0), (0x11, 0), (0, 0)] {
            assert!(!suggest(input_type, ime_options), "{input_type:#x} {ime_options:#x}");
        }
        // 기록하지 말라는 칸에서는 제안하되 배우지 않는다.
        let editor = |ime_options| Editor::from_editor(0x1, ime_options);
        assert!(editor(0).learns && editor(0x0100_0000).suggest && !editor(0x0100_0000).learns);
    }

    #[test]
    fn enter_submits_unless_the_field_wants_new_lines() {
        let submits = |ime_options| Editor::from_editor(0x2_0001, ime_options).submits;
        assert!(submits(4) && submits(6) && submits(7));
        assert!(!submits(0) && !submits(1) && !submits(0x4000_0004));
    }
}
