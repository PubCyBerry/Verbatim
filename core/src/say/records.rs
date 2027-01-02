//! 기록, 사전, 받아쓰기 화면.

use super::{many, words};

/// 1월부터의 영어 이름.
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// 일요일부터의 요일.
const DAYS: [[&str; 7]; 4] = [
    ["일요일", "월요일", "화요일", "수요일", "목요일", "금요일", "토요일"],
    ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
    ["日曜日", "月曜日", "火曜日", "水曜日", "木曜日", "金曜日", "土曜日"],
    ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"],
];

fn month_name(month: u32) -> &'static str {
    MONTHS[(month as usize + 11) % 12]
}

words! {
    // 날짜
    today { ko: "오늘", en: "Today", ja: "今日", zh: "今天" }
    yesterday { ko: "어제", en: "Yesterday", ja: "昨日", zh: "昨天" }
    date(month: u32, day: u32) {
        ko: format!("{month}월 {day}일"),
        en: format!("{} {day}", month_name(month)),
        ja: format!("{month}月{day}日"),
        zh: format!("{month}月{day}日"),
    }
    date_of(year: i32, month: u32, day: u32) {
        ko: format!("{year}년 {month}월 {day}일"),
        en: format!("{} {day}, {year}", month_name(month)),
        ja: format!("{year}年{month}月{day}日"),
        zh: format!("{year}年{month}月{day}日"),
    }
    /// `date`는 [`date`]나 [`date_of`]이고, `weekday`는 일요일이 0이다.
    on_weekday(date: &str, weekday: usize) {
        ko: format!("{date} {}", DAYS[0][weekday]),
        en: format!("{}, {date}", DAYS[1][weekday]),
        ja: format!("{date} {}", DAYS[2][weekday]),
        zh: format!("{date} {}", DAYS[3][weekday]),
    }
    /// 다른 앱으로 보내는 기록의 맨 위에 적는 줄. `length`는 녹음의 길이다.
    heading(date: &str, clock: &str, length: &str) {
        ko: format!("{date} {clock}, {length}"),
        en: format!("{date}, {clock}, {length}"),
        ja: format!("{date} {clock}、{length}"),
        zh: format!("{date} {clock}，{length}"),
    }

    // 기록의 목록
    none_found { ko: "검색 결과가 없습니다", en: "No results", ja: "検索結果がありません", zh: "没有搜索结果" }
    reading { ko: "기록을 불러오는 중입니다", en: "Loading transcripts", ja: "記録を読み込んでいます", zh: "正在读取记录" }
    none_yet { ko: "기록이 없습니다", en: "No transcripts", ja: "まだ記録がありません", zh: "还没有记录" }
    search_words { ko: "사전 검색", en: "Search dictionary", ja: "辞書を検索", zh: "搜索词典" }
    all_words { ko: "전체", en: "All", ja: "すべて", zh: "全部" }
    search_records { ko: "기록 검색", en: "Search transcripts", ja: "記録を検索", zh: "搜索记录" }
    search { ko: "검색", en: "Search", ja: "検索", zh: "搜索" }
    close_search { ko: "검색 닫기", en: "Close search", ja: "検索を閉じる", zh: "关闭搜索" }
    has_recording { ko: "녹음", en: "Recording", ja: "録音", zh: "录音" }
    speakers(count: usize) {
        ko: format!("화자 {count}명"),
        en: many(count, "speaker", "speakers"),
        ja: format!("話者{count}人"),
        zh: format!("{count} 位说话人"),
    }
    by_keyboard { ko: "키보드", en: "Keyboard", ja: "キーボード", zh: "键盘" }
    from_file { ko: "파일", en: "File", ja: "ファイル", zh: "文件" }
    done_again { ko: "다시 받아씀", en: "Transcribed again", ja: "再文字起こし", zh: "已重新转写" }

    // 받아쓰기와 기록 하나
    nothing_heard { ko: "인식된 음성이 없습니다", en: "No speech heard", ja: "音声が聞き取れませんでした", zh: "未听到语音" }
    copied_as_spoken { ko: "말한 그대로 복사했습니다", en: "Copied as spoken", ja: "話したままの文章をコピーしました", zh: "已复制原话" }
    copied_all { ko: "모두 복사했습니다", en: "Copied all text", ja: "すべてコピーしました", zh: "已全部复制" }
    copy_all { ko: "모두 복사", en: "Copy all", ja: "すべてコピー", zh: "全部复制" }
    /// 받아쓰기를 멈추지 않고 화면만 닫는다.
    minimize { ko: "최소화", en: "Minimize", ja: "たたむ", zh: "收起" }
    more { ko: "더 보기", en: "More options", ja: "その他", zh: "更多" }
    show_tidied { ko: "정리된 텍스트 보기", en: "Show cleaned-up text", ja: "整理した文章を表示", zh: "查看整理后的文字" }
    show_as_spoken { ko: "원문 보기", en: "Show original", ja: "話したまま表示", zh: "查看原话" }
    tidied_places(count: usize) {
        ko: format!("정리 {count}"),
        en: many(count, "edit", "edits"),
        ja: format!("修正 {count}"),
        zh: format!("整理 {count} 处"),
    }
    still_listening { ko: "듣는 중입니다", en: "Listening", ja: "聞いています", zh: "正在聆听" }
    /// 화자의 이름 옆에 적는, 사용자 자신.
    me { ko: "나", en: "Me", ja: "自分", zh: "我" }
    one_speaker_only {
        ko: "한 화자가 이어서 말한 내용만 수정할 수 있습니다",
        en: "Select text from one speaker at a time to edit",
        ja: "一度に修正できるのは、1人が続けて話した文章だけです",
        zh: "一次只能修改一个人连续说的文字",
    }
    select_again { ko: "수정할 텍스트를 다시 선택하세요", en: "Select the text again", ja: "直す文章を選び直してください", zh: "请重新选择要修改的文字" }
    fix_in_tidied {
        ko: "정리된 텍스트에서 수정할 수 있습니다",
        en: "Switch to the cleaned-up text to edit",
        ja: "整理した文章に戻すと直せます",
        zh: "返回整理后的文字后才能修改",
    }

    // 녹음
    dividing_again { ko: "화자 다시 구분 중", en: "Redoing speaker labels", ja: "話者を分け直しています", zh: "正在重新区分说话人" }
    transcribing_again { ko: "다시 받아쓰는 중", en: "Transcribing again", ja: "もう一度文字起こし中", zh: "正在重新转写" }
    keyboard_keeps_none {
        ko: "음성 키보드에서는 녹음이 저장되지 않습니다",
        en: "The voice keyboard doesn't save recordings",
        ja: "音声キーボードで話した内容は録音しません",
        zh: "用语音键盘说的内容不会录音",
    }
    recording_gone {
        ko: "녹음이 삭제되었거나 저장되지 않았습니다",
        en: "The recording was deleted or wasn't saved",
        ja: "録音は削除されたか、保存できませんでした",
        zh: "录音已删除或未能保存",
    }
    recording_was_off {
        ko: "녹음 저장이 꺼져 있었습니다",
        en: "Saving recordings was turned off",
        ja: "設定で録音の保存をオフにして話した内容です",
        zh: "说话时已在设置中关闭保存录音",
    }
    no_recording { ko: "녹음이 없습니다", en: "No recording", ja: "録音がありません", zh: "没有录音" }
    audio_file { ko: "음성 파일", en: "Audio file", ja: "音声ファイル", zh: "音频文件" }
    resting { ko: "일시정지됨", en: "Paused", ja: "一時停止中", zh: "已暂停" }
    opening_model { ko: "모델 불러오는 중", en: "Loading model", ja: "モデルを読み込み中", zh: "正在加载模型" }
    saving_recording { ko: "녹음 저장 중", en: "Saving recording", ja: "録音を保存中", zh: "正在保存录音" }
    /// 같은 녹음을 먼저 받아쓴 기록.
    earlier { ko: "이전 기록", en: "Earlier transcript", ja: "前の記録", zh: "之前的记录" }
    hears_again {
        ko: "녹음 전체를 다시 분석합니다",
        en: "Analyzes the whole recording again",
        ja: "録音を最初からもう一度聞きます",
        zh: "从头重新听录音",
    }
    /// 날짜의 옆에 작게 적는다.
    redividing { ko: "화자 확인 중", en: "Checking speakers", ja: "話者を整理中", zh: "正在整理说话人" }
    dividing_now { ko: "화자를 구분하는 중입니다", en: "Labeling speakers", ja: "話者を分けています", zh: "正在区分说话人" }
    divides_last {
        ko: "화자 구분은 마지막에 진행됩니다",
        en: "Speakers are labeled at the end",
        ja: "話者は終わったあとに分けます",
        zh: "结束后再区分说话人",
    }
    written_until(clock: &str) {
        ko: format!("{clock}까지 완료"),
        en: format!("Done up to {clock}"),
        ja: format!("{clock}まで文字起こし済み"),
        zh: format!("已转写到 {clock}"),
    }
    /// `name`은 파일의 이름이다.
    play(name: &str) {
        ko: format!("{name} 재생"),
        en: format!("Play {name}"),
        ja: format!("{name}を再生"),
        zh: format!("播放 {name}"),
    }
    stop_playing { ko: "일시정지", en: "Pause", ja: "再生を停止", zh: "停止播放" }

    // 사전
    add_word { ko: "단어 추가", en: "Add word", ja: "単語を追加", zh: "添加词语" }
    edit_word { ko: "단어 편집", en: "Edit word", ja: "単語を編集", zh: "编辑词语" }
    no_words {
        ko: "이름이나 전문 용어를 추가하면 정확하게 받아씁니다",
        en: "Add names and special terms so they're spelled correctly",
        ja: "名前や専門用語を追加すると、文字起こしした文章で正しく直します",
        zh: "添加人名或专业术语后，会在转写的文字中自动改正",
    }
    word { ko: "단어", en: "Word", ja: "単語", zh: "词语" }
    word_example { ko: "예: Hexagon", en: "Example: Hexagon", ja: "例: Hexagon", zh: "例如：Hexagon" }
    heard_as { ko: "잘못 인식되는 표기", en: "Often misheard as", ja: "間違って書かれる言葉", zh: "常被误写为" }
    /// 쉼표로 나눠 적는다.
    heard_example {
        ko: "예: 헥사곤, 핵사곤",
        en: "Example: hexa gone, hex a gun",
        ja: "例: ヘキサゴン, ヘクサゴン",
        zh: "例如：海克斯康, 赫克萨根",
    }
    word_removed { ko: "단어를 삭제했습니다", en: "Word deleted", ja: "単語を外しました", zh: "已移除词语" }

    // 자주 쓰는 글
    add_phrase { ko: "단축어 추가", en: "Add shortcut", ja: "定型文を追加", zh: "添加常用语" }
    edit_phrase { ko: "단축어 편집", en: "Edit shortcut", ja: "定型文を編集", zh: "编辑常用语" }
    no_phrases {
        ko: "단축어를 말하면 등록한 문구가 입력됩니다",
        en: "Say a shortcut to insert its phrase",
        ja: "呼び出す言葉だけを話すと、文章を入力します",
        zh: "只说触发词即可插入文字",
    }
    trigger { ko: "단축어", en: "Shortcut", ja: "呼び出す言葉", zh: "触发词" }
    trigger_example { ko: "예: 집 주소", en: "Example: home address", ja: "例: 自宅の住所", zh: "例如：家庭住址" }
    text_to_insert { ko: "문구", en: "Phrase", ja: "入力する文章", zh: "要插入的文字" }
    phrase_removed { ko: "단축어를 삭제했습니다", en: "Shortcut deleted", ja: "定型文を外しました", zh: "已移除常用语" }

    // 목소리를 아는 사람
    people { ko: "화자", en: "Speakers", ja: "話者", zh: "说话人" }
    people_count(count: usize) {
        ko: format!("{count}명"),
        en: count.to_string(),
        ja: format!("{count}人"),
        zh: format!("{count}人"),
    }
    /// 이 사람의 목소리를 배운 기록의 수와 그 길이. `time`은 "5분"처럼 적은 길이다.
    talks(count: usize, time: &str) {
        ko: format!("대화 {count}번, {time}"),
        en: format!("{}, {time}", many(count, "conversation", "conversations")),
        ja: format!("会話{count}回、{time}"),
        zh: format!("{count}次对话，{time}"),
    }
    person_removed { ko: "화자를 삭제했습니다", en: "Speaker deleted", ja: "話者を削除しました", zh: "已删除说话人" }
    no_people {
        ko: "저장된 화자가 없습니다",
        en: "No saved speakers",
        ja: "保存した話者はいません",
        zh: "没有保存的说话人",
    }

    // 내가 쓰는 말
    /// 고친 낱말과 메신저의 말투를 함께 배운다.
    learn_fixes { ko: "자동 학습", en: "Auto-learn", ja: "自動学習", zh: "自动学习" }
    learning_is_off { ko: "자동 학습이 꺼져 있습니다", en: "Auto-learn is off", ja: "自動学習はオフです", zh: "自动学习已关闭" }
    learn_fixes_note {
        ko: "자주 쓰는 단어와 말투를 학습해 받아쓰기에 적용합니다",
        en: "Learns the words and tone you often use and applies them to dictation",
        ja: "よく使う単語や話し方を学習し、音声入力に反映します",
        zh: "学习您常用的词语和语气，并应用于听写",
    }
    forget(word: &str) {
        ko: format!("{word} 삭제"),
        en: format!("Delete {word}"),
        ja: format!("{word}を忘れる"),
        zh: format!("忘记 {word}"),
    }
    lesson_forgotten { ko: "단어를 삭제했습니다", en: "Word deleted", ja: "単語を削除しました", zh: "已删除该词" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::every_value_is_written;

    #[test]
    fn every_value_is_written_in_every_language() {
        every_value_is_written(&[
            (&["7", "2027"], || date_of(2027, 1, 7)),
            (&["7"], || date(1, 7)),
            (&["X"], || on_weekday("X", 6)),
            (&["X", "7:05", "38"], || heading("X", "7:05", "38")),
            (&["1"], || speakers(1)),
            (&["7"], || speakers(7)),
            (&["7"], || tidied_places(7)),
            (&["7"], || people_count(7)),
            (&["1", "X"], || talks(1, "X")),
            (&["7", "X"], || talks(7, "X")),
            (&["7:05"], || written_until("7:05")),
            (&["X"], || play("X")),
            (&["X"], || forget("X")),
        ]);
    }
}
