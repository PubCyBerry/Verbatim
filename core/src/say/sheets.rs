//! 창과 알림.

use super::{attach, josa, many, words};

words! {
    close { ko: "닫기", en: "Close", ja: "閉じる", zh: "关闭" }
    checking_file { ko: "파일 검증 중", en: "Checking file", ja: "ファイルを検証中", zh: "正在验证文件" }

    // 묻는 창
    finish { ko: "끝내기", en: "Stop", ja: "終了", zh: "结束" }
    /// 녹음을 끝내지 않는다.
    keep_recording { ko: "계속", en: "Keep recording", ja: "続ける", zh: "继续" }
    trim_title(length: &str) {
        ko: format!("{} 지울까요?", attach(length, "을")),
        en: format!("Delete the last {length}?"),
        ja: format!("最後の{length}を削除しますか？"),
        zh: format!("要删除最后{length}吗？"),
    }
    /// 지울 곳을 찾지 못했을 때.
    trim_rest_title { ko: "뒷부분을 지울까요?", en: "Delete the rest?", ja: "後ろの部分を削除しますか？", zh: "要删除后面的部分吗？" }
    trim_text(clock: &str) {
        ko: format!("{clock} 뒤의 글과 녹음입니다"),
        en: format!("Text and audio after {clock}"),
        ja: format!("{clock}より後の文章と録音です"),
        zh: format!("{clock} 之后的文字和录音"),
    }
    clear_title { ko: "기록을 모두 지울까요?", en: "Delete all transcripts?", ja: "記録をすべて削除しますか？", zh: "要删除所有记录吗？" }
    clear_text {
        ko: "받아쓴 글과 녹음, 사용량, 제안하는 낱말을 모두 지웁니다. 되돌릴 수 없습니다.",
        en: "This deletes all transcripts, recordings, usage data, and suggested words. It can't be undone.",
        ja: "文字起こしした文章、録音、使用量、候補に出す単語をすべて削除します。元に戻せません。",
        zh: "将删除所有转写的文字、录音、使用量和建议的词语。此操作无法撤销。",
    }
    forget_text {
        ko: "쓴 글에서 배워 제안하는 낱말과 사전의 내가 쓰는 말을 모두 지웁니다. 되돌릴 수 없습니다.",
        en: "This deletes all suggested words learned from your writing and your wording in the dictionary. It can't be undone.",
        ja: "入力した文章から学習し、候補に出す単語と、辞書の自分の言葉づかいをすべて削除します。元に戻せません。",
        zh: "将删除从您输入的文字中学习并用于建议的词语，以及词典中的我的用语。此操作无法撤销。",
    }
    allow { ko: "허용하기", en: "Allow", ja: "許可", zh: "允许" }
    /// "Q4_K_M"은 통째로 읽는 소리를 모르므로 조사는 마지막 조각에 맞춘다.
    delete_model_title(model: &str) {
        ko: format!("{model}{} 지울까요?", josa(model.rsplit([' ', '_']).next().unwrap_or(model), "을")),
        en: format!("Delete {model}?"),
        ja: format!("{model}を削除しますか？"),
        zh: format!("要删除 {model} 吗？"),
    }
    delete_npu_title {
        ko: "NPU용 encoder를 지울까요?",
        en: "Delete the NPU encoder?",
        ja: "NPU用encoderを削除しますか？",
        zh: "要删除 NPU 用 encoder 吗？",
    }

    // 기록 하나에 하는 일
    this_record { ko: "이 기록", en: "This transcript", ja: "この記録", zh: "此记录" }
    tidy_by_dictionary {
        ko: "지금의 사전으로 고칩니다. 자동 포맷은 꺼져 있습니다",
        en: "Uses your current dictionary. Auto format is off",
        ja: "現在の辞書で直します。自動整形はオフです",
        zh: "使用当前词典修改。自动调整格式已关闭",
    }
    tidy_by_both {
        ko: "지금의 사전과 자동 포맷으로 정리합니다",
        en: "Uses your current dictionary and auto format",
        ja: "現在の辞書と自動整形で整理します",
        zh: "使用当前词典和自动调整格式整理",
    }
    find_same_note {
        ko: "여러 가지로 적힌 이름과 용어를 찾습니다",
        en: "Finds names and terms spelled in different ways",
        ja: "いろいろな書き方をされた名前や用語を探します",
        zh: "查找写法不一致的名称和术语",
    }
    untidy { ko: "정리하기 전으로 되돌리기", en: "Undo cleanup", ja: "整理する前に戻す", zh: "恢复到整理前" }
    untidy_note {
        ko: "그 뒤에 직접 고친 곳은 그대로 둡니다",
        en: "Keeps the edits you made afterward",
        ja: "そのあとに手で直したところはそのまま残します",
        zh: "保留之后手动修改的地方",
    }
    transcribe_recording {
        ko: "녹음으로 다시 받아쓰기",
        en: "Transcribe the recording again",
        ja: "録音からもう一度文字起こし",
        zh: "用录音重新转写",
    }
    transcribe_recording_note {
        ko: "처음부터 다시 받아써 새 기록을 만듭니다",
        en: "Starts over and makes a new transcript",
        ja: "最初からやり直して新しい記録を作ります",
        zh: "从头转写并生成新记录",
    }
    divide_note {
        ko: "녹음을 처음부터 다시 듣습니다. 목소리가 비슷한 두 사람은 한 사람으로 남을 수 있습니다",
        en: "Goes through the whole recording again. Two people with similar voices may still count as one",
        ja: "録音を最初からもう一度聞きます。声が似ている2人は1人のままになることがあります",
        zh: "从头重新听录音。声音相似的两个人可能仍被视为一个人",
    }
    undivide {
        ko: "화자를 나누기 전으로 되돌리기",
        en: "Undo new speaker labels",
        ja: "話者を分ける前に戻す",
        zh: "恢复到区分说话人之前",
    }
    undivide_note {
        ko: "그 뒤에 바꾼 화자와 이름도 그전으로 돌아갑니다",
        en: "Speakers and names you changed afterward also go back",
        ja: "そのあとに変えた話者と名前も元に戻ります",
        zh: "之后更改的说话人和名字也会恢复",
    }
    copy_text { ko: "글 복사", en: "Copy text", ja: "文章をコピー", zh: "复制文字" }
    share_text { ko: "글 보내기", en: "Share text", ja: "文章を共有", zh: "分享文字" }
    share_text_note {
        ko: "메신저나 메일 같은 다른 앱으로 보냅니다",
        en: "Sends it to another app, such as messages or email",
        ja: "メッセージやメールなど、ほかのアプリに送ります",
        zh: "发送到信息或邮件等其他应用",
    }
    share_recording { ko: "녹음 보내기", en: "Share recording", ja: "録音を共有", zh: "分享录音" }
    share_recording_note { ko: "음성 파일로 보냅니다", en: "Sends it as an audio file", ja: "音声ファイルとして送ります", zh: "以音频文件发送" }
    untrim { ko: "지운 뒷부분 되돌리기", en: "Restore the deleted ending", ja: "削除した後ろの部分を戻す", zh: "恢复已删除的后半部分" }
    trim { ko: "여기까지만 남기기", en: "Keep only up to here", ja: "ここまでを残す", zh: "只保留到这里" }
    trim_note(clock: &str, length: &str) {
        ko: format!("{clock} 뒤의 {} 지웁니다", attach(length, "을")),
        en: format!("Deletes everything after {clock} ({length})"),
        ja: format!("{clock}より後の{length}を削除します"),
        zh: format!("删除 {clock} 之后的{length}"),
    }
    delete_record { ko: "기록 지우기", en: "Delete transcript", ja: "記録を削除", zh: "删除记录" }
    wait_for_file {
        ko: "받아쓰고 있는 파일이 끝난 뒤에 다시 눌러 주세요",
        en: "Try again after the current file is transcribed",
        ja: "現在のファイルの文字起こしが終わってからもう一度押してください",
        zh: "请在当前文件转写完成后重试",
    }
    record_deleted { ko: "기록을 지웠습니다", en: "Transcript deleted", ja: "記録を削除しました", zh: "已删除记录" }

    // 녹음으로 다시 받아쓰기
    already_writing {
        ko: "이미 받아쓰고 있는 파일이 있습니다",
        en: "Another file is already being transcribed",
        ja: "すでに文字起こし中のファイルがあります",
        zh: "已有文件正在转写",
    }
    again_title { ko: "녹음으로 다시 받아쓸까요?", en: "Transcribe the recording again?", ja: "録音からもう一度文字起こししますか？", zh: "要用录音重新转写吗？" }
    again_by_which {
        ko: "어느 모델로 녹음을 다시 받아쓸까요?",
        en: "Which model should transcribe it again?",
        ja: "どのモデルで録音をもう一度文字起こししますか？",
        zh: "要用哪个模型重新转写录音？",
    }
    again_kept {
        ko: "새 기록을 만들고 지금 기록은 그대로 둡니다.",
        en: "This makes a new transcript and keeps the current one.",
        ja: "新しい記録を作り、今の記録はそのまま残します。",
        zh: "将生成新记录，并保留当前记录。",
    }
    about(time: &str) {
        ko: format!("약 {time}"),
        en: format!("About {time}"),
        ja: format!("約{time}"),
        zh: format!("约{time}"),
    }
    /// 글이 없는 기록에서 [`again_kept`] 대신 적는다.
    again_fills {
        ko: "받아쓴 글을 이 기록에 채웁니다.",
        en: "This adds the text to this transcript.",
        ja: "文字起こしした文章をこの記録に入れます。",
        zh: "将把转写的文字填入此记录。",
    }
    /// 글이 없는 기록에서 [`transcribe_recording_note`] 대신 적는다.
    transcribe_recording_fills {
        ko: "받아쓴 글을 이 기록에 채웁니다",
        en: "Adds the text to this transcript",
        ja: "文字起こしした文章をこの記録に入れます",
        zh: "将转写的文字填入此记录",
    }
    /// 모델이 하나뿐일 때. `length`는 녹음의 길이이고, `after`는 [`again_kept`]나 [`again_fills`]다.
    again_note(model: &str, length: &str, after: &str) {
        ko: format!("{model}로 {length} 길이의 녹음을 처음부터 받아씁니다. {after}"),
        en: format!("{model} will transcribe the {length} recording from the beginning. {after}"),
        ja: format!("{model}で{length}の録音を最初から文字起こしします。{after}"),
        zh: format!("将用 {model} 从头转写{length}的录音。{after}"),
    }
    /// 걸리는 시간을 아는 [`again_note`].
    again_note_timed(model: &str, length: &str, time: &str, after: &str) {
        ko: format!("{model}로 {length} 길이의 녹음을 처음부터 받아씁니다. 약 {time} 걸립니다. {after}"),
        en: format!("{model} will transcribe the {length} recording from the beginning. It takes about {time}. {after}"),
        ja: format!("{model}で{length}の録音を最初から文字起こしします。約{time}かかります。{after}"),
        zh: format!("将用 {model} 从头转写{length}的录音，约需{time}。{after}"),
    }
    used_here { ko: "지금 기록을 받아쓴 모델", en: "Used for this transcript", ja: "この記録に使ったモデル", zh: "当前记录使用的模型" }

    // 글 고치기와 같은 말 찾기
    text_to_fix { ko: "고칠 글", en: "Text to fix", ja: "直す文章", zh: "要修改的文字" }
    also_in_dictionary { ko: "사전에도 넣기", en: "Also add to dictionary", ja: "辞書にも追加", zh: "同时加入词典" }
    places(count: usize) {
        ko: format!("{count}곳"),
        en: many(count, "place", "places"),
        ja: format!("{count}か所"),
        zh: format!("{count} 处"),
    }
    similar { ko: "비슷하게 적힌 곳", en: "Similar spellings", ja: "似た書き方の箇所", zh: "写法相近的地方" }
    /// `right`는 사용자가 고른 바른 말이다.
    fixed_together(right: &str) {
        ko: format!("\"{right}\"{} 함께 고칩니다", josa(right, "으로")),
        en: format!("These will change to \"{right}\""),
        ja: format!("まとめて「{right}」に直します"),
        zh: format!("将一起改为“{right}”"),
    }
    always_change(right: &str) {
        ko: format!("사전에 넣어 \"{right}\"{} 바꿀 말", josa(right, "으로")),
        en: format!("Always change to \"{right}\""),
        ja: format!("辞書に追加して「{right}」に変える言葉"),
        zh: format!("加入词典并改为“{right}”的词语"),
    }
    leave_as_is { ko: "그대로 두기", en: "Leave as is", ja: "そのままにする", zh: "保持不变" }
    fix_places(count: usize) {
        ko: format!("{count}곳 고치기"),
        en: format!("Fix {}", many(count, "place", "places")),
        ja: format!("{count}か所を直す"),
        zh: format!("修正 {count} 处"),
    }
    kept_apart {
        ko: "서로 다른 말로 두었습니다",
        en: "Kept as different words",
        ja: "別の言葉として残しました",
        zh: "已作为不同词语保留",
    }
    type_it { ko: "직접 적기", en: "Type it yourself", ja: "自分で入力", zh: "自行输入" }
    same_word { ko: "같은 말일까요?", en: "Are these the same word?", ja: "同じ言葉ですか？", zh: "是同一个词吗？" }
    right_word { ko: "바른 말", en: "Correct spelling", ja: "正しい言葉", zh: "正确写法" }
    pick_right(at: usize, all: usize) {
        ko: format!("{all}개 가운데 {at}번째. 바르게 적힌 것을 고르세요"),
        en: format!("{at} of {all}. Choose the correct spelling"),
        ja: format!("{all}件中{at}件目。正しく書かれたものを選んでください"),
        zh: format!("第 {at} 个，共 {all} 个。请选择正确的写法"),
    }
    name_or_term { ko: "이름이나 용어", en: "Name or term", ja: "名前や用語", zh: "名称或术语" }
    different_words { ko: "서로 다른 말", en: "Different words", ja: "別の言葉", zh: "不同的词" }
    next { ko: "다음", en: "Next", ja: "次へ", zh: "下一步" }

    // 구간 하나
    /// 앱이 잘못 들은 것으로 보고 바꾼 낱말의 묶음.
    corrected { ko: "바로잡은 말", en: "Corrected words", ja: "直した言葉", zh: "已更正的词语" }
    /// `said`는 바꾸기 전에 받아쓴 말이다.
    heard(said: &str) {
        ko: format!("들은 말: {said}"),
        en: format!("Heard: {said}"),
        ja: format!("聞こえた言葉: {said}"),
        zh: format!("听到的词语：{said}"),
    }
    /// 사전의 단어로도 들렸지만 바꾸지 않은 말의 묶음.
    similar_in_dictionary {
        ko: "사전에 있는 비슷한 말",
        en: "Similar in dictionary",
        ja: "辞書にある似た言葉",
        zh: "词典中的相似词语",
    }
    /// `said`는 지금 글에 적혀 있는 말이다.
    written(said: &str) {
        ko: format!("적힌 말: {said}"),
        en: format!("Written: {said}"),
        ja: format!("書かれた言葉: {said}"),
        zh: format!("当前文字：{said}"),
    }
    use_tidied { ko: "정리한 글 쓰기", en: "Use cleaned-up text", ja: "整理した文章を使う", zh: "使用整理后的文字" }
    use_as_spoken { ko: "말한 그대로 쓰기", en: "Use as spoken", ja: "話したまま使う", zh: "使用原话" }
    audio { ko: "음성", en: "Audio", ja: "音声", zh: "语音" }
    /// 전사에 걸린 시간. 예: "0.42초"
    spent(seconds: f64) {
        ko: format!("{seconds:.2}초"),
        en: format!("{seconds:.2} s"),
        ja: format!("{seconds:.2}秒"),
        zh: format!("{seconds:.2}秒"),
    }
    pause_here { ko: "잠시 멈추기", en: "Pause", ja: "一時停止", zh: "暂停" }
    play_from_here { ko: "여기부터 듣기", en: "Play from here", ja: "ここから再生", zh: "从这里播放" }
    change { ko: "바꾸기", en: "Change", ja: "変更", zh: "更改" }
    /// 낱말과 그것을 말한 시각. 화면 낭독기가 읽는다.
    word_at(word: &str, seconds: &str) {
        ko: format!("{word}, {seconds}초"),
        en: format!("{word}, {seconds} s"),
        ja: format!("{word}、{seconds}秒"),
        zh: format!("{word}，{seconds}秒"),
    }

    // 화자
    speaker_name { ko: "화자의 이름", en: "Speaker name", ja: "話者の名前", zh: "说话人名字" }
    name { ko: "이름", en: "Name", ja: "名前", zh: "名字" }
    merged_into(name: &str) {
        ko: format!("{name}의 글로 합쳤습니다"),
        en: format!("Merged into {name}"),
        ja: format!("{name}の文章にまとめました"),
        zh: format!("已合并到{name}"),
    }
    merge_with_whom(name: &str) {
        ko: format!("{name}, 누구와 합칠까요?"),
        en: format!("Merge {name} with whom?"),
        ja: format!("{name}を誰とまとめますか？"),
        zh: format!("要将{name}与谁合并？"),
    }
    name_taken {
        ko: "이 이름을 쓰는 화자가 이미 있습니다",
        en: "Another speaker already has this name",
        ja: "この名前の話者がすでにいます",
        zh: "已有说话人使用这个名字",
    }
    merge_into_one { ko: "한 사람으로 합치기", en: "Merge into one speaker", ja: "1人にまとめる", zh: "合并为一个人" }
    only_name { ko: "이름만 붙이기", en: "Just use the name", ja: "名前だけ付ける", zh: "仅使用这个名字" }
    mark_as_me { ko: "나로 표시", en: "This is me", ja: "自分として表示", zh: "标记为我" }
    mark_as_me_note { ko: "내 말은 오른쪽에 둡니다", en: "Puts your words on the right", ja: "自分の言葉を右側に置きます", zh: "我的话显示在右侧" }
    merge { ko: "다른 화자와 합치기", en: "Merge with another speaker", ja: "ほかの話者とまとめる", zh: "与其他说话人合并" }
    only_part { ko: "이 부분만", en: "Only this part", ja: "この部分だけ", zh: "仅这部分" }
    only_paragraph { ko: "이 문단만", en: "Only this paragraph", ja: "この段落だけ", zh: "仅这一段" }
    onward { ko: "여기부터 끝까지", en: "From here to the end", ja: "ここから最後まで", zh: "从这里到结尾" }
    all_of(name: &str) {
        ko: format!("{name}의 글 모두"),
        en: format!("Everything {name} said"),
        ja: format!("{name}の文章すべて"),
        zh: format!("{name}的所有文字"),
    }
    changed_to(name: &str) {
        ko: format!("{name}의 글로 바꿨습니다"),
        en: format!("Changed to {name}"),
        ja: format!("{name}の文章に変えました"),
        zh: format!("已改为{name}的文字"),
    }
    how_far { ko: "어디까지 바꿀까요?", en: "How much should change?", ja: "どこまで変えますか？", zh: "要更改到哪里？" }
    whose { ko: "누구의 말인가요?", en: "Who said this?", ja: "誰の言葉ですか？", zh: "这是谁说的？" }
    now_of(name: &str) {
        ko: format!("지금은 {name}"),
        en: format!("Currently {name}"),
        ja: format!("現在は{name}"),
        zh: format!("现在是{name}"),
    }
    change_to_new {
        ko: "새 화자의 글로 바꾸기",
        en: "Change to a new speaker",
        ja: "新しい話者の文章に変える",
        zh: "改为新说话人的文字",
    }
    paragraphs(count: usize) {
        ko: format!("{count}문단"),
        en: many(count, "paragraph", "paragraphs"),
        ja: format!("{count}段落"),
        zh: format!("{count} 段"),
    }

    // 알림
    fixed_more(count: usize) {
        ko: format!("{count}곳을 더 고쳤습니다"),
        en: format!("Fixed {}", many(count, "more place", "more places")),
        ja: format!("さらに{count}か所を直しました"),
        zh: format!("又修正了 {count} 处"),
    }
    text_fixed { ko: "글을 고쳤습니다", en: "Text fixed", ja: "文章を直しました", zh: "已修正文字" }
    fixed_places(count: usize) {
        ko: format!("{count}곳을 고쳤습니다"),
        en: format!("Fixed {}", many(count, "place", "places")),
        ja: format!("{count}か所を直しました"),
        zh: format!("已修正 {count} 处"),
    }
    no_variants {
        ko: "여러 가지로 적힌 말이 없습니다",
        en: "No inconsistent names or terms found",
        ja: "表記ゆれは見つかりませんでした",
        zh: "没有发现不同写法",
    }
    speakers_same {
        ko: "화자가 전과 같습니다",
        en: "The speakers are the same as before",
        ja: "話者は前と同じです",
        zh: "说话人与之前相同",
    }
    speakers_divided { ko: "화자를 다시 나눴습니다", en: "Speaker labels updated", ja: "話者を分け直しました", zh: "已重新区分说话人" }
    speakers_now(count: usize) {
        ko: format!("화자가 {count}명이 됐습니다"),
        en: format!("Now {}", many(count, "speaker", "speakers")),
        ja: format!("話者が{count}人になりました"),
        zh: format!("现在有 {count} 位说话人"),
    }
    nothing_changed { ko: "달라진 곳이 없습니다", en: "Nothing changed", ja: "変わったところはありません", zh: "没有变化" }
    places_changed(count: usize) {
        ko: format!("{count}곳이 달라졌습니다"),
        en: format!("Changed {}", many(count, "place", "places")),
        ja: format!("{count}か所が変わりました"),
        zh: format!("{count} 处有变化"),
    }
    trimmed_text_only {
        ko: "글만 잘랐습니다. 녹음은 다른 기록과 함께 씁니다",
        en: "Only the text was cut. Another transcript uses the same recording",
        ja: "文章だけを切り取りました。録音はほかの記録でも使っています",
        zh: "仅截去了文字。其他记录也在使用该录音",
    }
    trimmed { ko: "뒷부분을 지웠습니다", en: "Ending deleted", ja: "後ろの部分を削除しました", zh: "已删除后半部分" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::every_value_is_written;

    #[test]
    fn every_value_is_written_in_every_language() {
        every_value_is_written(&[
            (&["X"], || trim_title("X")),
            (&["X"], || heard("X")),
            (&["X"], || trim_text("X")),
            (&["X"], || delete_model_title("X")),
            (&["X"], || about("X")),
            (&["X"], || fixed_together("X")),
            (&["X"], || always_change("X")),
            (&["X"], || merged_into("X")),
            (&["X"], || merge_with_whom("X")),
            (&["X"], || all_of("X")),
            (&["X"], || changed_to("X")),
            (&["X"], || now_of("X")),
            (&["X", "Y"], || trim_note("X", "Y")),
            (&["X", "Y", "W"], || again_note("X", "Y", "W")),
            (&["X", "Y", "Z", "W"], || again_note_timed("X", "Y", "Z", "W")),
            (&["3", "7"], || pick_right(3, 7)),
            (&["0.42"], || spent(0.42)),
            (&["X", "1.5"], || word_at("X", "1.5")),
            (&["7"], || places(7)),
            (&["7"], || fix_places(7)),
            (&["7"], || paragraphs(7)),
            (&["7"], || fixed_more(7)),
            (&["7"], || fixed_places(7)),
            (&["7"], || speakers_now(7)),
            (&["7"], || places_changed(7)),
        ]);
    }
}
