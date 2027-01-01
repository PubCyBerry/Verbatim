//! 설정 화면.

use super::words;

words! {
    // 설정. 다른 화면에도 나오는 이름은 용어표에 있다.
    /// 화면에 관한 것을 모은 묶음.
    display { ko: "화면", en: "Display", ja: "画面", zh: "显示" }
    follow_phone { ko: "휴대폰 설정 따르기", en: "Match phone", ja: "端末の設定に合わせる", zh: "跟随手机设置" }
    /// 지금 고른 음성 모델 하나. 페이지의 이름은 [`models`](super::terms::models)다.
    model { ko: "모델", en: "Model", ja: "モデル", zh: "模型" }
    no_second { ko: "하지 않음", en: "Off", ja: "しない", zh: "不使用" }
    diarization_note {
        ko: "두 명 이상 말하면 화자를 표시합니다",
        en: "Shows who is speaking when two or more people talk",
        ja: "2人以上が話すと話者を表示します",
        zh: "两人以上说话时显示说话人",
    }
    drop_stop_note {
        ko: "음성 키보드로 말한 글의 끝에 마침표와 느낌표를 넣지 않습니다",
        en: "Voice keyboard text ends without a period or exclamation point",
        ja: "音声キーボードで話した文章の最後に句点と感嘆符を入れません",
        zh: "用语音键盘说的文字末尾不加句号和感叹号",
    }
    keyboard { ko: "키보드", en: "Keyboard", ja: "キーボード", zh: "键盘" }
    keyboard_setup { ko: "기본 키보드 설정", en: "Keyboard setup", ja: "既定のキーボードの設定", zh: "默认键盘设置" }
    keyboard_on { ko: "켜짐", en: "On", ja: "オン", zh: "已开启" }
    keyboard_off { ko: "꺼짐", en: "Off", ja: "オフ", zh: "已关闭" }
    delete_all { ko: "모두 지우기", en: "Delete all", ja: "すべて削除", zh: "全部删除" }

    // 고급
    text { ko: "글", en: "Text", ja: "文章", zh: "文字" }
    partials { ko: "말하는 동안 보여 주기", en: "Show text while you speak", ja: "話している間に表示", zh: "说话时显示文字" }
    partials_note {
        ko: "끄면 말이 끊길 때마다 한 번에 보여 줍니다",
        en: "When off, text appears each time you pause",
        ja: "オフにすると、話が途切れるたびにまとめて表示します",
        zh: "关闭后，每次停顿时一起显示",
    }
    word_times { ko: "단어 타임스탬프", en: "Word timestamps", ja: "単語のタイムスタンプ", zh: "单词时间戳" }
    word_times_note {
        ko: "글을 누르면 단어마다 말한 시각이 보입니다",
        en: "Tap text to see when each word was said",
        ja: "文章をタップすると、単語ごとに話した時刻が見えます",
        zh: "点按文字可查看每个词的说话时间",
    }
    needs_aligner {
        ko: "지금 모델은 정렬 모델이 필요합니다",
        en: "The current model needs an alignment model",
        ja: "現在のモデルにはアラインメントモデルが必要です",
        zh: "当前模型需要对齐模型",
    }
    speech_detection { ko: "음성 판정", en: "Speech detection", ja: "音声の判定", zh: "语音判定" }
    speech_threshold {
        ko: "음성 판정 임계값",
        en: "Speech detection threshold",
        ja: "音声判定のしきい値",
        zh: "语音判定阈值",
    }
    closing_silence {
        ko: "구간을 닫는 침묵 길이",
        en: "Pause that ends a segment",
        ja: "区間を閉じる無音の長さ",
        zh: "结束片段的静音时长",
    }
    performance { ko: "실행", en: "Performance", ja: "実行", zh: "运行" }
    cpu_threads { ko: "CPU 스레드 수", en: "CPU threads", ja: "CPUスレッド数", zh: "CPU 线程数" }
    npu_blocked { ko: "NPU를 쓰지 않는 중", en: "NPU not in use", ja: "NPUを使っていません", zh: "未使用 NPU" }
    npu_blocked_note {
        ko: "NPU를 찾던 중 앱이 종료된 적이 있습니다",
        en: "The app once closed unexpectedly while looking for the NPU",
        ja: "NPUを探している間にアプリが終了したことがあります",
        zh: "应用曾在查找 NPU 时退出",
    }
    look_again { ko: "다시 찾기", en: "Try again", ja: "もう一度探す", zh: "重新查找" }
    no_npu {
        ko: "지원하는 NPU가 없어 CPU로 실행합니다",
        en: "No supported NPU, so models run on the CPU",
        ja: "対応するNPUがないため、CPUで実行します",
        zh: "没有支持的 NPU，因此用 CPU 运行",
    }
    full_license { ko: "라이선스 전문", en: "Full license text", ja: "ライセンス全文", zh: "许可证全文" }

    // 자판 및 입력 옵션
    number_row { ko: "숫자 줄", en: "Number row", ja: "数字の行", zh: "数字行" }
    number_row_note {
        ko: "쿼티의 맨 위에 숫자를 둡니다. 천지인은 글자를 길게 눌러 적습니다",
        en: "Adds numbers above QWERTY. On Cheonjiin, touch and hold a key for its number",
        ja: "QWERTYの一番上に数字を置きます。天地人では文字を長押しして入力します",
        zh: "在 QWERTY 最上方显示数字。天地人可长按按键输入数字",
    }
    emoji_button { ko: "이모지 버튼", en: "Emoji button", ja: "絵文字ボタン", zh: "表情符号按钮" }
    emoji_button_note {
        ko: "키보드의 위쪽 줄에 둡니다",
        en: "Shown in the row above the keys",
        ja: "キーボードの上の行に置きます",
        zh: "显示在键盘上方的一行",
    }
    split_tall {
        ko: "세로에서 자판 나누기",
        en: "Split keyboard in portrait",
        ja: "縦向きでキーボードを分割",
        zh: "竖屏时拆分键盘",
    }
    split_wide {
        ko: "가로에서 자판 나누기",
        en: "Split keyboard in landscape",
        ja: "横向きでキーボードを分割",
        zh: "横屏时拆分键盘",
    }
    split_note {
        ko: "자판을 둘로 나눠 화면의 양쪽 끝에 둡니다",
        en: "Puts half the keys on each side of the screen",
        ja: "キーボードを2つに分けて画面の両端に置きます",
        zh: "将键盘分成两半，放在屏幕两侧",
    }
    cheonjiin_left {
        ko: "나눈 천지인을 왼쪽에 두기",
        en: "Cheonjiin on the left when split",
        ja: "分割した天地人を左に置く",
        zh: "拆分时将天地人放在左侧",
    }
    cheonjiin_left_note {
        ko: "다른 쪽에는 숫자와 자주 쓰는 부호를 둡니다",
        en: "Numbers and common symbols go on the other side",
        ja: "反対側には数字とよく使う記号を置きます",
        zh: "另一侧放置数字和常用符号",
    }
    capitals { ko: "자동 대문자", en: "Auto-capitalization", ja: "自動で大文字にする", zh: "自动大写" }
    capitals_note {
        ko: "영어 문장의 첫 글자를 대문자로 적습니다",
        en: "Capitalizes the first letter of English sentences",
        ja: "英語の文の最初の文字を大文字にします",
        zh: "将英语句子的首字母大写",
    }
    double_space { ko: "띄어쓰기 두 번으로 마침표", en: "Double-space period", ja: "スペース2回でピリオド", zh: "双击空格输入句号" }
    double_space_note {
        ko: "띄어쓰기를 두 번 누르면 마침표를 적습니다",
        en: "Tap the space bar twice to type a period",
        ja: "スペースキーを2回押すとピリオドを入力します",
        zh: "按两次空格键即可输入句号",
    }
    save_screenshots {
        ko: "스크린샷을 클립보드에 저장",
        en: "Save screenshots to clipboard",
        ja: "スクリーンショットをクリップボードに保存",
        zh: "将截图保存到剪贴板",
    }
    delete_learned { ko: "배운 낱말 지우기", en: "Delete learned words", ja: "学習した単語を削除", zh: "删除已学词语" }
    more_typing { ko: "기타 입력 옵션", en: "More typing options", ja: "その他の入力オプション", zh: "其他输入选项" }

    // 제스처 및 피드백
    slide { ko: "키 위에서 밀기", en: "Slide across keys", ja: "キーの上でスライド", zh: "在按键上滑动" }
    hold_space {
        ko: "띄어쓰기 키를 길게 누르기",
        en: "Touch and hold the space bar",
        ja: "スペースキーを長押し",
        zh: "长按空格键",
    }
    /// 휴대폰을 옆으로 빠르게 돌려 음성 판의 고리를 그쪽 손으로 옮기는 스위치.
    flick {
        ko: "휴대폰을 휙 돌려 옮기기",
        en: "Flick phone to move buttons",
        ja: "端末をさっと回してボタンを移動",
        zh: "快速转动手机来移动按钮",
    }
    flick_note {
        ko: "옆으로 빠르게 돌렸다가 되돌리기",
        en: "Turn it quickly to one side and back",
        ja: "横にすばやく回して戻す",
        zh: "向一侧快速转动再转回",
    }
    hold_delay { ko: "길게 누르기 반응 시간", en: "Touch and hold delay", ja: "長押しの反応時間", zh: "长按响应时间" }
    keys { ko: "키보드의 키", en: "Keys", ja: "キーボードのキー", zh: "键盘按键" }
    hold_floor {
        ko: "띄어쓰기와 한/영 키는 0.3초보다 짧아지지 않습니다",
        en: "The space bar and language key always need at least 0.3\u{a0}s",
        ja: "スペースキーと韓/英キーは0.3秒より短くなりません",
        zh: "空格键和韩/英键不会短于0.3秒",
    }
    vibration { ko: "진동", en: "Vibration", ja: "振動", zh: "振动" }
    switch_both {
        ko: "한/영 키와 띄어쓰기 밀기",
        en: "Language key or space bar swipe",
        ja: "韓/英キーとスペースキーのスワイプ",
        zh: "韩/英键和滑动空格键",
    }
    switch_swipe { ko: "띄어쓰기 밀기", en: "Space bar swipe", ja: "スペースキーのスワイプ", zh: "滑动空格键" }
    switch_swipe_note {
        ko: "한/영 키를 길게 눌러 다른 키보드를 고를 수 없습니다",
        en: "You won't be able to hold the language key to choose another keyboard",
        ja: "韓/英キーを長押しして別のキーボードを選ぶことはできません",
        zh: "将无法长按韩/英键选择其他键盘",
    }
    grip_auto { ko: "자동", en: "Auto", ja: "自動", zh: "自动" }
    grip_left { ko: "왼쪽", en: "Left", ja: "左", zh: "左侧" }
    grip_right { ko: "오른쪽", en: "Right", ja: "右", zh: "右侧" }
    grip_center { ko: "가운데", en: "Center", ja: "中央", zh: "居中" }
    slow { ko: "느리게", en: "Slow", ja: "遅い", zh: "慢" }
    normal { ko: "보통", en: "Normal", ja: "標準", zh: "正常" }
    fast { ko: "빠르게", en: "Fast", ja: "速い", zh: "快" }
    moves_cursor { ko: "커서 이동", en: "Moves the cursor", ja: "カーソルを移動", zh: "移动光标" }
    gesture_off { ko: "쓰지 않음", en: "Off", ja: "使わない", zh: "不使用" }
    /// 예: "0.15초"
    hold_time(ms: u32) {
        ko: format!("{:.2}초", f64::from(ms) / 1000.0),
        en: format!("{:.2} s", f64::from(ms) / 1000.0),
        ja: format!("{:.2}秒", f64::from(ms) / 1000.0),
        zh: format!("{:.2}秒", f64::from(ms) / 1000.0),
    }
    buzz_off { ko: "끄기", en: "Off", ja: "オフ", zh: "关闭" }
    /// 진동의 세기. 예: "4단계"
    buzz_level(level: u32) {
        ko: format!("{level}단계"),
        en: format!("Level {level}"),
        ja: format!("レベル{level}"),
        zh: format!("{level} 级"),
    }

    // 인증번호와 비밀번호 제안
    autofill_show { ko: "키보드에 보이기", en: "Show on the keyboard", ja: "キーボードに表示", zh: "在键盘上显示" }
    autofill_service { ko: "자동 완성 서비스", en: "Autofill service", ja: "自動入力サービス", zh: "自动填充服务" }
    autofill_none { ko: "없음", en: "None", ja: "なし", zh: "无" }
    autofill_code {
        ko: "Google을 고르면 문자로 온 인증번호가 키보드에 나올 수 있습니다.",
        en: "With Google, codes sent by text message may appear on the keyboard.",
        ja: "Googleを選ぶと、SMSで届いた確認コードがキーボードに表示されることがあります。",
        zh: "选择 Google 后，短信中的验证码可能会显示在键盘上。",
    }
    autofill_passwords {
        ko: "바꾸면 비밀번호도 그 서비스에서 가져옵니다.",
        en: "Changing the service also changes where passwords come from.",
        ja: "変更すると、パスワードもそのサービスから取得します。",
        zh: "更改后，密码也会从该服务获取。",
    }

    // 고르는 창
    keep_records { ko: "기록을 두는 기간", en: "Keep transcripts", ja: "記録を残す期間", zh: "记录保留时间" }

    // 화면 모드
    follow_windows { ko: "Windows 설정 따르기", en: "Match Windows", ja: "Windowsの設定に合わせる", zh: "跟随 Windows 设置" }
    light { ko: "밝게", en: "Light", ja: "ライト", zh: "浅色" }
    dark { ko: "어둡게", en: "Dark", ja: "ダーク", zh: "深色" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::every_value_is_written;

    #[test]
    fn every_value_is_written_in_every_language() {
        every_value_is_written(&[(&["0.15"], || hold_time(150)), (&["7"], || buzz_level(7))]);
    }
}
