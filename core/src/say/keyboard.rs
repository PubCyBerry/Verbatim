//! 음성 키보드.

use super::words;

words! {
    // 받아쓸 수 없는 까닭
    app_listens {
        ko: "앱에서 받아쓰는 중입니다",
        en: "Dictation is already running in the app",
        ja: "アプリで音声入力中です",
        zh: "应用正在听写",
    }
    app_transcribes {
        ko: "앱에서 한 말을 받아쓰는 중입니다",
        en: "Still transcribing what you said in the app",
        ja: "アプリで話した内容を文字にしています",
        zh: "正在转写在应用中说的话",
    }
    needs_microphone {
        ko: "마이크 권한이 필요합니다",
        en: "Microphone access needed",
        ja: "マイクの権限が必要です",
        zh: "需要麦克风权限",
    }
    needs_model {
        ko: "음성 모델이 필요합니다",
        en: "Speech model needed",
        ja: "音声モデルが必要です",
        zh: "需要语音模型",
    }
    model_unopened {
        ko: "모델을 열지 못했습니다",
        en: "The model didn't load",
        ja: "モデルを開けませんでした",
        zh: "无法打开模型",
    }
    recovered {
        ko: "문제가 생겨 받아쓰기를 끝냈습니다",
        en: "Something went wrong, so dictation ended",
        ja: "問題が発生したため、音声入力を終了しました",
        zh: "出现问题，听写已结束",
    }

    // 위의 줄
    paste { ko: "붙여넣기", en: "Paste", ja: "貼り付け", zh: "粘贴" }
    paste_line(line: &str) {
        ko: format!("붙여넣기, {line}"),
        en: format!("Paste, {line}"),
        ja: format!("貼り付け、{line}"),
        zh: format!("粘贴，{line}"),
    }
    paste_hidden {
        ko: "붙여넣기, 가려진 내용",
        en: "Paste, hidden content",
        ja: "貼り付け、非表示の内容",
        zh: "粘贴，已隐藏的内容",
    }
    /// 받아쓴 말을 사전의 단어로 바꾸는 알약을 화면 낭독기가 읽는 이름과, 누른 뒤에 알리는 글.
    swap_word(from: &str, to: &str) {
        ko: format!("바꾸기, {from}, {to}"),
        en: format!("Replace {from} with {to}"),
        ja: format!("置き換え、{from}、{to}"),
        zh: format!("替换，{from}，{to}"),
    }
    word_swapped(to: &str) {
        ko: format!("바꿨습니다. {to}"),
        en: format!("Replaced with {to}"),
        ja: format!("置き換えました。{to}"),
        zh: format!("已替换为{to}"),
    }
    /// 확정한 글을 언어 모델이 정리하는 동안 적는 글.
    arranging { ko: "정리하는 중", en: "Cleaning up", ja: "整理中", zh: "正在整理" }
    /// 말하는 언어를 바꿔 앞의 말을 다시 받아쓰는 동안 적는 글.
    rehearing { ko: "언어를 바꾸는 중", en: "Switching language", ja: "言語を切り替え中", zh: "正在切换语言" }

    // 말로 고치기
    thinking { ko: "생각하는 중", en: "Thinking", ja: "考え中", zh: "正在思考" }
    opening { ko: "모델 여는 중", en: "Loading model", ja: "モデルを開いています", zh: "正在打开模型" }
    unchecked {
        ko: "답을 확인하지 못했습니다",
        en: "Couldn't check the answer",
        ja: "回答を確認できませんでした",
        zh: "无法检查回答",
    }
    /// 화면 낭독기가 읽는 고친 글. `note`는 함께 보이는 주의다.
    edited(text: &str) {
        ko: format!("고친 글, {text}"),
        en: format!("Edited text, {text}"),
        ja: format!("修正した文章、{text}"),
        zh: format!("修改后的文字，{text}"),
    }
    edited_with_note(note: &str, text: &str) {
        ko: format!("고친 글, {note}, {text}"),
        en: format!("Edited text, {note}, {text}"),
        ja: format!("修正した文章、{note}、{text}"),
        zh: format!("修改后的文字，{note}，{text}"),
    }

    // 자판
    /// 천지인에서 같은 키를 이어서 누르지 않고 다음 글자로 가는 키에 적는 글.
    next_letter { ko: "다음", en: "Next", ja: "次へ", zh: "下一个" }
    switch_language {
        ko: "한/영 바꾸기",
        en: "Switch between Korean and English",
        ja: "韓国語と英語を切り替え",
        zh: "切换韩语和英语",
    }

    // 엔터 키
    enter_line { ko: "줄바꿈", en: "New line", ja: "改行", zh: "换行" }
    enter_go { ko: "이동", en: "Go", ja: "移動", zh: "前往" }
    enter_search { ko: "찾기", en: "Search", ja: "検索", zh: "搜索" }
    enter_send { ko: "보내기", en: "Send", ja: "送信", zh: "发送" }
    enter_next { ko: "다음", en: "Next", ja: "次へ", zh: "下一项" }

    // 알림
    suggestion_forgotten {
        ko: "낱말을 제안에서 지웠습니다",
        en: "Removed the word from suggestions",
        ja: "単語を候補から削除しました",
        zh: "已从建议中删除该词",
    }
    tap_to_open(why: &str) {
        ko: format!("{why}. 눌러서 앱 열기"),
        en: format!("{why}. Tap to open the app"),
        ja: format!("{why}。押してアプリを開く"),
        zh: format!("{why}。点按打开应用"),
    }

    /// 자동 완성 서비스의 제안이 나왔음을 화면 낭독기로 알린다.
    has_offers {
        ko: "자동 완성 제안이 있습니다",
        en: "Autofill suggestions available",
        ja: "自動入力の候補があります",
        zh: "有自动填充建议",
    }

    // 화면 낭독기가 읽는 이름
    /// 음성 판에서 자판을 여는 버튼. 배열을 고르는 [`key_layout`](super::terms::key_layout)과 영어가 다르다.
    open_keys { ko: "자판", en: "Keyboard", ja: "キーボード", zh: "键盘" }
    recent_emoji { ko: "최근에 쓴 이모지", en: "Recent emoji", ja: "最近使った絵文字", zh: "最近使用的表情" }
    close_emoji { ko: "이모지 닫기", en: "Close emoji", ja: "絵文字を閉じる", zh: "关闭表情" }
    emoji { ko: "이모지", en: "Emoji", ja: "絵文字", zh: "表情" }
    undo_edit { ko: "고친 글 되돌리기", en: "Undo edit", ja: "修正を元に戻す", zh: "撤销修改" }
    undo_tidying {
        ko: "정리하기 전으로 되돌리기",
        en: "Undo cleanup",
        ja: "整理する前に戻す",
        zh: "恢复到整理前",
    }
    delete_dictated { ko: "받아쓴 글 지우기", en: "Delete dictated text", ja: "音声入力した文章を削除", zh: "删除听写的文字" }
    spoken_language(name: &str) {
        ko: format!("말하는 언어, {name}"),
        en: format!("Spoken language, {name}"),
        ja: format!("話す言語、{name}"),
        zh: format!("说话的语言，{name}"),
    }
    no_passwords {
        ko: "비밀번호는 받아쓰지 않습니다",
        en: "Passwords can't be dictated",
        ja: "パスワードは音声入力できません",
        zh: "密码不支持听写",
    }
    start_dictation { ko: "받아쓰기 시작", en: "Start dictation", ja: "音声入力を開始", zh: "开始听写" }
    stop_thinking { ko: "생각하는 중. 멈추기", en: "Thinking. Stop", ja: "考え中。停止", zh: "正在思考。停止" }
    expand { ko: "크게 보기", en: "Expand", ja: "拡大", zh: "放大" }
    order_done { ko: "지시 완료", en: "Finish instruction", ja: "指示を完了", zh: "完成指令" }
    dictation_done { ko: "받아쓰기 완료", en: "Finish dictation", ja: "音声入力を完了", zh: "完成听写" }
    done_though(why: &str, name: &str) {
        ko: format!("{why}. {name}"),
        en: format!("{why}. {name}"),
        ja: format!("{why}。{name}"),
        zh: format!("{why}。{name}"),
    }
    transcribing { ko: "전사 중", en: "Transcribing", ja: "文字起こし中", zh: "正在转写" }
    open_app(why: &str) {
        ko: format!("{why}. 앱 열기"),
        en: format!("{why}. Open the app"),
        ja: format!("{why}。アプリを開く"),
        zh: format!("{why}。打开应用"),
    }

    // 화면 낭독기가 읽는 키
    period { ko: "마침표", en: "Period", ja: "ピリオド", zh: "句点" }
    comma { ko: "쉼표", en: "Comma", ja: "コンマ", zh: "逗号" }
    question_mark { ko: "물음표", en: "Question mark", ja: "疑問符", zh: "问号" }
    exclamation_mark { ko: "느낌표", en: "Exclamation point", ja: "感嘆符", zh: "感叹号" }
    tilde { ko: "물결표", en: "Tilde", ja: "チルダ", zh: "波浪号" }
    shift_off { ko: "shift", en: "Shift", ja: "shift", zh: "shift" }
    shift_on { ko: "shift, 켜짐", en: "Shift, on", ja: "shift、オン", zh: "shift，已开启" }
    shift_locked { ko: "shift, 고정됨", en: "Shift, locked", ja: "shift、固定", zh: "shift，已锁定" }
    to_next_letter { ko: "다음 글자로", en: "Next letter", ja: "次の文字へ", zh: "下一个字" }
    dot_com { ko: "닷컴", en: "Dot com", ja: "ドットコム", zh: "点 com" }
    cursor_left { ko: "커서를 왼쪽으로", en: "Move cursor left", ja: "カーソルを左へ", zh: "光标左移" }
    cursor_right { ko: "커서를 오른쪽으로", en: "Move cursor right", ja: "カーソルを右へ", zh: "光标右移" }
    space { ko: "띄어쓰기", en: "Space", ja: "スペース", zh: "空格" }
    number_pad { ko: "숫자판", en: "Number pad", ja: "テンキー", zh: "数字键盘" }
    more_symbols { ko: "기호 더 보기", en: "More symbols", ja: "その他の記号", zh: "更多符号" }
    symbols { ko: "기호", en: "Symbols", ja: "記号", zh: "符号" }
    letters { ko: "글자 판", en: "Letters", ja: "文字", zh: "字母" }

    // 한 일을 알리는 글과 붙여넣기
    reverted { ko: "되돌렸습니다", en: "Undone", ja: "元に戻しました", zh: "已撤销" }
    image { ko: "이미지", en: "Image", ja: "画像", zh: "图片" }
    /// 그림을 받는 앱에 알리는 이름.
    picture { ko: "그림", en: "Image", ja: "画像", zh: "图片" }
    selection_kept {
        ko: "고른 글 대신 넣을 수 없습니다",
        en: "Can't replace the selected text with this",
        ja: "選択した文章と置き換えられません",
        zh: "无法替换所选文字",
    }
    no_pictures_here {
        ko: "이 칸에는 그림을 넣을 수 없습니다",
        en: "Images can't go in this field",
        ja: "この欄には画像を入れられません",
        zh: "此输入框不能插入图片",
    }
    /// 말하는 도중에 언어를 바꿨다. `label`은 바꾼 언어의 이름이다.
    will_rehear(label: &str) {
        ko: format!("말을 마치면 앞의 말도 바꾼 언어로 다시 적습니다({label})"),
        en: format!("Your earlier words will be redone ({label})"),
        ja: format!("話し終わると、前の話も選んだ言語で書き直します({label})"),
        zh: format!("说完后，前面的话也会用所选语言重写（{label}）"),
    }
    rehear_failed {
        ko: "앞의 말은 언어를 바꾸지 못했습니다",
        en: "Couldn't redo your earlier words",
        ja: "前の話の言語を切り替えられませんでした",
        zh: "前面的话未能切换语言",
    }
    rehear_same {
        ko: "언어를 바꿔도 글이 같습니다",
        en: "Switched language, but the text is the same",
        ja: "言語を切り替えても文章は同じです",
        zh: "切换语言后文字相同",
    }
    /// 말하는 도중에 칸을 떠나 입력란에 넣지 못한 말이 있다.
    left_out {
        ko: "넣지 못한 말이 있습니다. 앱의 기록에서 볼 수 있습니다",
        en: "Some words weren't added. See Transcripts in the app",
        ja: "入力できなかった話があります。アプリの記録で確認できます",
        zh: "有些话未能插入。可在应用的记录中查看",
    }
    may_not_take_pictures {
        ko: "들어가지 않으면 그림을 받지 않는 앱입니다",
        en: "If nothing appears, this app doesn't accept images",
        ja: "入らない場合、このアプリは画像に対応していません",
        zh: "如果没有插入，说明该应用不接受图片",
    }
    allow_photos {
        ko: "찍은 화면을 붙여넣으려면 눌러서 사진을 허용해 주세요",
        en: "Tap to allow photos so you can paste screenshots",
        ja: "スクリーンショットを貼り付けるには、押して写真を許可してください",
        zh: "如需粘贴屏幕截图，请点按并允许访问照片",
    }
    /// 말하는 도중에 엔터 키를 눌러, 받아쓰기가 끝나면 입력란의 글을 보낸다.
    will_send {
        ko: "말이 끝나면 보냅니다",
        en: "Will send when you finish speaking",
        ja: "話し終わると送信します",
        zh: "说完后发送",
    }
    /// 말한 글을 사용자의 말투로 바꿨다.
    in_my_manner {
        ko: "평소 말투로 적었습니다",
        en: "Written the way you type",
        ja: "いつもの書き方で入力しました",
        zh: "已按您的习惯书写",
    }
    tidied { ko: "정리했습니다", en: "Cleaned up", ja: "整理しました", zh: "已整理" }
    fixed { ko: "고쳤습니다", en: "Edited", ja: "修正しました", zh: "已修改" }
    answer_cut {
        ko: "답이 도중에 끊겼습니다",
        en: "The answer was cut off",
        ja: "回答が途中で途切れました",
        zh: "回答中途中断",
    }
    phrase_inserted {
        ko: "자주 쓰는 글을 넣었습니다",
        en: "Inserted the saved phrase",
        ja: "定型文を入れました",
        zh: "已插入常用语",
    }
    dictation_ended { ko: "받아쓰기를 마쳤습니다", en: "Dictation finished", ja: "音声入力が終わりました", zh: "听写已完成" }

    // 이모지 묶음의 이름
    emoji_faces { ko: "표정", en: "Faces", ja: "表情", zh: "表情" }
    emoji_people { ko: "손과 사람", en: "Hands and people", ja: "手と人", zh: "手势和人物" }
    emoji_hearts { ko: "마음과 기호", en: "Hearts and symbols", ja: "ハートと記号", zh: "爱心和符号" }
    emoji_nature { ko: "동물과 자연", en: "Animals and nature", ja: "動物と自然", zh: "动物和自然" }
    emoji_food { ko: "음식", en: "Food", ja: "食べ物", zh: "食物" }
    emoji_things { ko: "활동과 물건", en: "Activities and objects", ja: "活動と物", zh: "活动和物品" }
    emoji_places { ko: "장소와 이동", en: "Places and travel", ja: "場所と移動", zh: "地点和出行" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::{Locale, within};

    #[test]
    fn values_are_written_in_every_language() {
        for locale in Locale::ALL {
            within(locale, || {
                let one = [
                    paste_line("X1"),
                    swap_word("Y2", "X1"),
                    word_swapped("X1"),
                    edited("X1"),
                    edited_with_note("Y2", "X1"),
                    done_though("Y2", "X1"),
                    tap_to_open("X1"),
                    open_app("X1"),
                    spoken_language("X1"),
                    will_rehear("X1"),
                ];
                assert!(one.iter().all(|text| text.contains("X1")), "{locale:?}: {one:?}");
                assert!(
                    [1, 4, 5].into_iter().map(|at| &one[at]).all(|text| text.contains("Y2")),
                    "{locale:?}: {one:?}"
                );
            });
        }
    }
}
