//! 말로 고치기와 다시 정리하기의 글.

use super::{attach, josa, many, words};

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

    // 말로 고치지 못한 까닭
    heard_nothing {
        ko: "인식된 음성이 없습니다",
        en: "No speech heard",
        ja: "話し声が聞こえませんでした",
        zh: "没有听到说话声",
    }
    say_it_like {
        ko: "'목요일을 금요일로'처럼 말해 주세요",
        en: "Say something like 'change Thursday to Friday'",
        ja: "「木曜日を金曜日に」のように話してください",
        zh: "请像“把星期四改成星期五”这样说",
    }
    not_found(what: &str) {
        ko: format!("'{what}'{} 찾을 수 없습니다", josa(what, "을")),
        en: format!("Couldn't find '{what}'"),
        ja: format!("「{what}」が見つかりませんでした"),
        zh: format!("找不到“{what}”"),
    }
    /// 고칠 말이 `count`곳에 있어 어느 것인지 알 수 없다.
    in_many_places(count: usize) {
        ko: format!("{count}곳에 있어 수정하지 않았습니다"),
        en: format!("Not changed because it appears in {}", many(count, "place", "places")),
        ja: format!("{count}か所にあるため、変更しませんでした"),
        zh: format!("有 {count} 处相同内容，未作更改"),
    }
    text_moved {
        ko: "텍스트가 변경되어 수정하지 않았습니다",
        en: "The text has changed, so nothing was edited",
        ja: "文章が変わったため、そのままにしました",
        zh: "文字已变化，因此保持不变",
    }
    no_text { ko: "수정할 텍스트가 없습니다", en: "No text to edit", ja: "修正する文章がありません", zh: "没有可修改的文字" }
    unreadable {
        ko: "이 텍스트는 수정할 수 없습니다",
        en: "This text can't be edited",
        ja: "この文章は修正できません",
        zh: "无法修改这段文字",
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
    screen_turned {
        ko: "화면이 바뀌어 취소되었습니다",
        en: "Canceled because the screen changed",
        ja: "画面が変わったため、指示を破棄しました",
        zh: "屏幕已变化，指令已放弃",
    }
    needs_writer {
        ko: "언어 모델을 다운로드하면 사용할 수 있습니다",
        en: "Download a language model to use this",
        ja: "このような指示には、アプリで言語モデルをダウンロードしてください",
        zh: "在应用中下载语言模型后即可使用这类指令",
    }
    too_long(most: usize) {
        ko: format!("최대 {most}자까지 수정할 수 있습니다"),
        en: format!("You can edit up to {most} characters"),
        ja: format!("{most}文字まで修正できます"),
        zh: format!("最多可修改 {most} 个字"),
    }
    nothing_to_change {
        ko: "수정할 내용이 없습니다",
        en: "Nothing to change",
        ja: "モデルは変更する箇所がないと答えました",
        zh: "模型认为没有需要更改的内容",
    }
    took_too_long {
        ko: "시간이 오래 걸려 중지했습니다",
        en: "Stopped because it took too long",
        ja: "時間がかかりすぎるため停止しました",
        zh: "耗时过长，已停止",
    }

    // 고친 뒤에 적는 짧은 글
    /// `count`는 바뀐 곳의 수다.
    changed_to(to: &str, count: usize) {
        ko: if count > 1 {
            format!("{} {count}곳 변경", attach(to, "로"))
        } else {
            format!("{} 변경", attach(to, "로"))
        },
        en: if count > 1 { format!("Changed {count} places to {to}") } else { format!("Changed to {to}") },
        ja: if count > 1 { format!("{to}に{count}か所変更") } else { format!("{to}に変更") },
        zh: if count > 1 { format!("已将 {count} 处改为{to}") } else { format!("已改为{to}") },
    }
    removed(what: &str, count: usize) {
        ko: if count > 1 { format!("{what} {count}곳 삭제") } else { format!("{what} 삭제") },
        en: if count > 1 { format!("Removed {what} in {count} places") } else { format!("Removed {what}") },
        ja: if count > 1 { format!("{what}を{count}か所削除") } else { format!("{what}を削除") },
        zh: if count > 1 { format!("已删除 {count} 处{what}") } else { format!("已删除{what}") },
    }
    changed_places(count: usize) {
        ko: format!("{count}곳 변경"),
        en: format!("Changed {}", many(count, "place", "places")),
        ja: format!("{count}か所変更"),
        zh: format!("已更改 {count} 处"),
    }
    cleared { ko: "삭제됨", en: "Cleared", ja: "削除しました", zh: "已清除" }
    undone { ko: "되돌림", en: "Undone", ja: "元に戻しました", zh: "已撤销" }
    /// `label`은 다시 받아쓴 언어의 이름이다.
    transcribed_again(label: &str) {
        ko: format!("다시 받아씀({label})"),
        en: format!("Transcribed again ({label})"),
        ja: format!("もう一度文字起こし({label})"),
        zh: format!("已重新转写（{label}）"),
    }

    // 언어 모델의 답을 넣지 않은 까닭
    blank_answer {
        ko: "결과가 없어 수정하지 않았습니다",
        en: "No result, so your text wasn't changed",
        ja: "モデルの文章が空のため、そのままにしました",
        zh: "模型没有写出文字，因此保持不变",
    }
    long_answer {
        ko: "결과가 너무 길어 수정하지 않았습니다",
        en: "The result was too long, so your text wasn't changed",
        ja: "モデルの文章が長すぎるため、そのままにしました",
        zh: "模型写得过长，因此保持不变",
    }
    foreign_answer(word: &str) {
        ko: format!("다른 언어가 섞여 수정하지 않았습니다: {word}"),
        en: format!("Languages got mixed, so your text wasn't changed: {word}"),
        ja: format!("別の言語の文字が混ざったため、そのままにしました: {word}"),
        zh: format!("混入了其他语言的文字，因此保持不变：{word}"),
    }
    tone_answer {
        ko: "말투가 달라져 수정하지 않았습니다",
        en: "The tone changed, so your text wasn't changed",
        ja: "モデルが口調を変えたため、そのままにしました",
        zh: "模型改变了语气，因此保持不变",
    }
    chatty_answer {
        ko: "결과가 올바르지 않아 수정하지 않았습니다",
        en: "The result wasn't right, so your text wasn't changed",
        ja: "文章以外の言葉が混ざったため、そのままにしました",
        zh: "混入了正文以外的内容，因此保持不变",
    }

    // 넣은 뒤에 적는 것
    /// `now`는 원래 글에도 지시에도 없던 값이다.
    value_new(now: &str) {
        ko: format!("추가됨: {now}"),
        en: format!("Added: {now}"),
        ja: format!("新しく入ったもの: {now}"),
        zh: format!("新增：{now}"),
    }
    tone { ko: "말투가 달라졌을 수 있습니다", en: "The tone may have changed", ja: "口調が変わった可能性があります", zh: "语气可能改变" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::{Locale, every_value_is_written, within};

    #[test]
    fn values_are_written_in_every_language() {
        let one: [fn(&str) -> String; 6] = [
            not_found,
            transcribed_again,
            foreign_answer,
            value_new,
            |word| changed_to(word, 1),
            |word| removed(word, 1),
        ];
        let count: [fn(usize) -> String; 5] =
            [in_many_places, too_long, changed_places, |count| changed_to("X1", count), |count| removed("X1", count)];
        for locale in Locale::ALL {
            within(locale, || {
                assert!(one.iter().all(|text| text("X1").contains("X1")), "{locale:?}");
                assert!(count.iter().all(|text| text(37).contains("37")), "{locale:?}");
            });
        }
    }

    #[test]
    fn every_value_is_written_in_every_language() {
        every_value_is_written(&[(&["1"], || tidying_undone_but(1)), (&["7"], || tidying_undone_but(7))]);
    }
}
