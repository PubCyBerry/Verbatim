//! 설정 화면.

use super::words;

words! {
    // 설정. 다른 화면에도 나오는 이름은 용어표에 있다.
    /// 화면에 관한 것을 모은 묶음.
    display { ko: "화면", en: "Display", ja: "画面", zh: "显示" }
    /// 지금 고른 음성 모델 하나. 페이지의 이름은 [`models`](super::terms::models)다.
    model { ko: "음성 모델", en: "Speech model", ja: "音声モデル", zh: "语音模型" }
    drop_stop_note {
        ko: "음성 키보드에서 문장 끝의 마침표와 느낌표를 생략합니다",
        en: "Leaves out the final period or exclamation point in the voice keyboard",
        ja: "音声キーボードで話した文章の最後に句点と感嘆符を入れません",
        zh: "用语音键盘说的文字末尾不加句号和感叹号",
    }
    keyboard { ko: "키보드", en: "Keyboard", ja: "キーボード", zh: "键盘" }
    keyboard_setup { ko: "기본 키보드", en: "Default keyboard", ja: "既定のキーボードの設定", zh: "默认键盘设置" }
    keyboard_on { ko: "사용 중", en: "In use", ja: "オン", zh: "已开启" }
    keyboard_off { ko: "사용 안 함", en: "Not in use", ja: "オフ", zh: "已关闭" }
    delete_all { ko: "모든 기록 삭제", en: "Delete all transcripts", ja: "すべて削除", zh: "全部删除" }

    // 모델 화면의 안내
    needs_aligner {
        ko: "현재 모델에는 정렬 모델이 필요합니다",
        en: "The current model needs an alignment model",
        ja: "現在のモデルにはアラインメントモデルが必要です",
        zh: "当前模型需要对齐模型",
    }
    npu_blocked { ko: "NPU 사용 안 함", en: "NPU not in use", ja: "NPUを使っていません", zh: "未使用 NPU" }
    npu_blocked_note {
        ko: "NPU 확인 중 앱이 종료된 적이 있습니다",
        en: "The app once closed unexpectedly while looking for the NPU",
        ja: "NPUを探している間にアプリが終了したことがあります",
        zh: "应用曾在查找 NPU 时退出",
    }
    look_again { ko: "다시 시도", en: "Try again", ja: "もう一度探す", zh: "重新查找" }
    full_license { ko: "라이선스 전문", en: "Full license text", ja: "ライセンス全文", zh: "许可证全文" }

    // 자판 및 입력 옵션
    number_row { ko: "숫자 키", en: "Number row", ja: "数字の行", zh: "数字行" }
    number_row_note {
        ko: "쿼티 맨 위에 숫자 키를 표시합니다. 천지인에서는 키를 길게 눌러 입력합니다",
        en: "Shows number keys above QWERTY. On Cheonjiin, touch and hold a key for its number",
        ja: "QWERTYの一番上に数字を置きます。天地人では文字を長押しして入力します",
        zh: "在 QWERTY 最上方显示数字。天地人可长按按键输入数字",
    }
    emoji_button { ko: "이모지 버튼", en: "Emoji button", ja: "絵文字ボタン", zh: "表情符号按钮" }
    emoji_button_note {
        ko: "키보드 상단에 표시합니다",
        en: "Shown at the top of the keyboard",
        ja: "キーボードの上の行に置きます",
        zh: "显示在键盘上方的一行",
    }
    split { ko: "분할 키보드", en: "Split keyboard", ja: "キーボードを分割", zh: "拆分键盘" }
    split_never { ko: "사용 안 함", en: "Off", ja: "しない", zh: "不拆分" }
    split_tall { ko: "세로 모드", en: "Portrait", ja: "縦向き", zh: "竖屏" }
    split_wide { ko: "가로 모드", en: "Landscape", ja: "横向き", zh: "横屏" }
    split_both { ko: "항상", en: "Always", ja: "両方", zh: "两者" }
    split_note {
        ko: "키보드를 양쪽으로 나눕니다",
        en: "Splits the keyboard in two",
        ja: "キーボードを2つに分けて画面の両端に置きます",
        zh: "将键盘分成两半，放在屏幕两侧",
    }
    capitals { ko: "자동 대문자 전환", en: "Auto-capitalization", ja: "自動で大文字にする", zh: "自动大写" }
    capitals_note {
        ko: "영어 문장의 첫 글자를 대문자로 입력합니다",
        en: "Capitalizes the first letter of English sentences",
        ja: "英語の文の最初の文字を大文字にします",
        zh: "将英语句子的首字母大写",
    }
    double_space { ko: "스페이스 키를 두 번 눌러 마침표 입력", en: "Double-space period", ja: "スペース2回でピリオド", zh: "双击空格输入句号" }
    double_space_note {
        ko: "스페이스 키를 두 번 누르면 마침표가 입력됩니다",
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
    delete_learned { ko: "추천 단어 초기화", en: "Reset suggested words", ja: "候補に出す単語を削除", zh: "删除建议的词语" }
    more_typing { ko: "기타 입력 옵션", en: "More typing options", ja: "その他の入力オプション", zh: "其他输入选项" }

    // 제스처 및 피드백
    slide { ko: "키보드 스와이프", en: "Swipe across the keyboard", ja: "キーの上でスライド", zh: "在按键上滑动" }
    hold_space {
        ko: "스페이스 키 길게 누르기",
        en: "Touch and hold the space bar",
        ja: "スペースキーを長押し",
        zh: "长按空格键",
    }
    hold_delay { ko: "길게 누르기 반응 시간", en: "Touch and hold delay", ja: "長押しの反応時間", zh: "长按响应时间" }
    keys { ko: "키", en: "Keys", ja: "キーボードのキー", zh: "键盘按键" }
    hold_floor {
        ko: "스페이스 키와 언어 키는 0.3초보다 짧게 설정되지 않습니다",
        en: "The space bar and language key always need at least 0.3\u{a0}s",
        ja: "スペースキーと韓/英キーは0.3秒より短くなりません",
        zh: "空格键和韩/英键不会短于0.3秒",
    }
    move_buttons {
        ko: "키보드 상단의 빈 곳을 두 번 누르면 버튼이 그 자리로 이동합니다",
        en: "Double-tap an empty spot at the top of the keyboard to move the buttons there",
        ja: "キーボードの上の列の空いている所を2回タップすると、ボタンがそこに移ります",
        zh: "双击键盘上方一行的空白处，按钮会移到那里",
    }
    vibration { ko: "진동", en: "Vibration", ja: "振動", zh: "振动" }
    switch_both {
        ko: "언어 키와 스페이스 키 밀기",
        en: "Language key and space bar swipe",
        ja: "韓/英キーとスペースキーのスワイプ",
        zh: "韩/英键和滑动空格键",
    }
    switch_swipe { ko: "스페이스 키 살짝 밀기", en: "Space bar swipe", ja: "スペースキーのスワイプ", zh: "滑动空格键" }
    switch_swipe_note {
        ko: "언어 키를 길게 눌러 다른 키보드로 전환할 수 없습니다",
        en: "You can't hold the language key to switch to another keyboard",
        ja: "韓/英キーを長押しして別のキーボードを選ぶことはできません",
        zh: "将无法长按韩/英键选择其他键盘",
    }
    slow { ko: "느림", en: "Slow", ja: "遅い", zh: "慢" }
    normal { ko: "보통", en: "Normal", ja: "標準", zh: "正常" }
    fast { ko: "빠름", en: "Fast", ja: "速い", zh: "快" }
    moves_cursor { ko: "커서 이동", en: "Moves the cursor", ja: "カーソルを移動", zh: "移动光标" }
    gesture_off { ko: "사용 안 함", en: "Off", ja: "使わない", zh: "不使用" }
    /// 예: "0.15초"
    hold_time(ms: u32) {
        ko: format!("{:.2}초", f64::from(ms) / 1000.0),
        en: format!("{:.2} s", f64::from(ms) / 1000.0),
        ja: format!("{:.2}秒", f64::from(ms) / 1000.0),
        zh: format!("{:.2}秒", f64::from(ms) / 1000.0),
    }
    buzz_off { ko: "사용 안 함", en: "Off", ja: "オフ", zh: "关闭" }
    /// 진동의 세기. 예: "4단계"
    buzz_level(level: u32) {
        ko: format!("{level}단계"),
        en: format!("Level {level}"),
        ja: format!("レベル{level}"),
        zh: format!("{level} 级"),
    }

    // 인증번호와 비밀번호 제안
    autofill_show { ko: "키보드에 표시", en: "Show on the keyboard", ja: "キーボードに表示", zh: "在键盘上显示" }
    autofill_service { ko: "자동 완성 서비스", en: "Autofill service", ja: "自動入力サービス", zh: "自动填充服务" }
    autofill_none { ko: "없음", en: "None", ja: "なし", zh: "无" }
    autofill_code {
        ko: "Google을 선택하면 문자로 받은 인증번호가 키보드에 표시될 수 있습니다.",
        en: "With Google, codes sent by text message may appear on the keyboard.",
        ja: "Googleを選ぶと、SMSで届いた確認コードがキーボードに表示されることがあります。",
        zh: "选择 Google 后，短信中的验证码可能会显示在键盘上。",
    }
    autofill_passwords {
        ko: "서비스를 바꾸면 비밀번호도 새 서비스에서 가져옵니다.",
        en: "Changing the service also changes where passwords come from.",
        ja: "変更すると、パスワードもそのサービスから取得します。",
        zh: "更改后，密码也会从该服务获取。",
    }

    // 테마
    system_default { ko: "시스템 설정", en: "System default", ja: "システムの設定", zh: "系统设置" }
    light { ko: "라이트 모드", en: "Light", ja: "ライト", zh: "浅色" }
    dark { ko: "다크 모드", en: "Dark", ja: "ダーク", zh: "深色" }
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
