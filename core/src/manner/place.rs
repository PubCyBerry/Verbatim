//! 말투를 세고 바꿀 칸인지 정한다.

/// 글을 적는 곳의 종류. 앱의 이름은 여기에서만 보고 저장하지 않는다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// 아는 사람과 말하는 메신저의 대화 칸.
    Messenger,
    #[default]
    Other,
}

/// 아는 사람과 쓰는 메신저. 일에 쓰는 메신저(Slack, Teams, 네이버웍스 등)와 모르는 사람도 보는 댓글이 있는 앱은 넣지 않는다.
const MESSENGERS: [&str; 15] = [
    "com.kakao.talk",
    "com.samsung.android.messaging",
    "com.google.android.apps.messaging",
    "com.android.mms",
    "com.android.messaging",
    "jp.naver.line.android",
    "org.telegram.messenger",
    "org.telegram.messenger.web",
    "org.thunderdog.challegram",
    "com.whatsapp",
    "com.facebook.orca",
    "org.thoughtcrime.securesms",
    "com.viber.voip",
    "com.tencent.mm",
    "com.discord",
];

impl Place {
    /// `EditorInfo`의 `packageName`, `inputType`, `imeOptions`로 정한다.
    pub fn of(package: &str, input_type: i32, ime_options: i32) -> Self {
        // InputType.TYPE_MASK_CLASS, TYPE_CLASS_TEXT, TYPE_MASK_VARIATION
        const CLASS: i32 = 0x0f;
        const TEXT: i32 = 0x01;
        const VARIATION: i32 = 0xff0;
        // 이름, 이메일, 주소, 비밀번호, 웹, 찾기를 적는 칸이 아닌 것: NORMAL, SHORT_MESSAGE, LONG_MESSAGE
        const TALKS: [i32; 3] = [0x00, 0x40, 0x50];
        // EditorInfo.IME_MASK_ACTION. GO, SEARCH, NEXT, PREVIOUS이면 대화를 적는 칸이 아니다.
        const ACTION: i32 = 0xff;
        const ELSEWHERE: [i32; 4] = [2, 3, 5, 7];
        let talks = input_type & CLASS == TEXT && TALKS.contains(&(input_type & VARIATION));
        let leaves = ELSEWHERE.contains(&(ime_options & ACTION));
        if MESSENGERS.contains(&package) && talks && !leaves { Self::Messenger } else { Self::Other }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_field_where_people_talk_is_a_messenger() {
        const TALK: &str = "com.kakao.talk";
        // 여러 줄과 자동 고침의 표시(TYPE_TEXT_FLAG_*)는 상관없다.
        for (package, input_type, ime_options, place) in [
            (TALK, 0x1, 0, Place::Messenger),
            (TALK, 0x2_4001, 4, Place::Messenger),
            ("com.samsung.android.messaging", 0x41, 0, Place::Messenger),
            // 찾기, 이름, 비밀번호, 이메일, 번호를 적는 칸.
            (TALK, 0x1, 3, Place::Other),
            (TALK, 0x61, 0, Place::Other),
            (TALK, 0x81, 0, Place::Other),
            (TALK, 0x21, 0, Place::Other),
            (TALK, 0x2, 0, Place::Other),
            (TALK, 0, 0, Place::Other),
            // 일에 쓰는 메신저, 메일, 웹.
            ("com.Slack", 0x41, 0, Place::Other),
            ("com.google.android.gm", 0x1, 0, Place::Other),
            ("com.android.chrome", 0xa1, 0, Place::Other),
            ("", 0x1, 0, Place::Other),
        ] {
            assert_eq!(Place::of(package, input_type, ime_options), place, "{package} {input_type:#x} {ime_options}");
        }
    }
}
