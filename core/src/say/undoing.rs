//! 바꾼 글을 되돌리거나 바꾸지 못했을 때의 글.

use super::{many, words};

words! {
    // 다시 정리하기를 되돌린 뒤
    nothing_to_undo {
        ko: "되돌릴 내용이 없습니다",
        en: "Nothing to undo",
        ja: "元に戻すものがありません",
        zh: "没有可撤销的内容",
    }
    all_changed_by_hand {
        ko: "직접 수정한 내용만 있어 되돌릴 수 없습니다",
        en: "Nothing to undo. You've edited everything since the cleanup",
        ja: "整理したあとにすべて手で直したため、元に戻すものがありません",
        zh: "整理后的内容都已手动修改，没有可撤销的内容",
    }
    tidying_undone {
        ko: "정리 전으로 되돌렸습니다",
        en: "Cleanup undone",
        ja: "整理する前に戻しました",
        zh: "已恢复到整理前",
    }
    /// `left`는 사용자가 직접 바꿔 되돌리지 않은 곳의 수다.
    tidying_undone_but(left: usize) {
        ko: format!("되돌렸습니다. 직접 수정한 {left}곳은 유지됩니다"),
        en: format!("Cleanup undone. Kept {} you edited", many(left, "place", "places")),
        ja: format!("元に戻しました。手で直した{left}か所はそのままです"),
        zh: format!("已撤销。手动修改的 {left} 处保持不变"),
    }

    // 입력란의 글을 바꾸지 못한 까닭
    text_moved {
        ko: "텍스트가 변경되어 수정하지 않았습니다",
        en: "The text has changed, so nothing was edited",
        ja: "文章が変わったため、そのままにしました",
        zh: "文字已变化，因此保持不变",
    }
    field_refused {
        ko: "이 입력란에는 적용할 수 없습니다",
        en: "Can't edit text in this field",
        ja: "入力欄が新しい文章を受け付けないため、そのままにしました",
        zh: "输入框不接受新文字，因此保持不变",
    }
    field_full {
        ko: "입력란의 글자 수 제한을 초과합니다",
        en: "The new text is too long for this field",
        ja: "文章が入力欄に収まらないため、そのままにしました",
        zh: "输入框放不下新文字，因此保持不变",
    }
    app_silent {
        ko: "앱이 응답하지 않습니다. 다시 시도하세요",
        en: "The app isn't responding. Try again",
        ja: "アプリが応答しません。もう一度押してください",
        zh: "应用没有响应。请重新点按",
    }
    unsure {
        ko: "텍스트가 변경되었는지 확인할 수 없습니다",
        en: "Couldn't check whether the text changed",
        ja: "文章が変わったか確認できませんでした",
        zh: "无法确认文字是否已更改",
    }

    /// `label`은 다시 받아쓴 언어의 이름이다.
    transcribed_again(label: &str) {
        ko: format!("다시 받아씀({label})"),
        en: format!("Transcribed again ({label})"),
        ja: format!("もう一度文字起こし({label})"),
        zh: format!("已重新转写（{label}）"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::{Locale, every_value_is_written, within};

    #[test]
    fn every_value_is_written_in_every_language() {
        every_value_is_written(&[(&["1"], || tidying_undone_but(1)), (&["7"], || tidying_undone_but(7))]);
        for locale in Locale::ALL {
            within(locale, || assert!(transcribed_again("X1").contains("X1"), "{locale:?}"));
        }
    }
}
