//! 설정 화면.

use super::words;

words! {
    // 설정. 다른 화면에도 나오는 이름은 용어표에 있다.
    general { ko: "일반", en: "General", ja: "一般", zh: "通用" }
    about { ko: "앱 정보", en: "About", ja: "アプリ情報", zh: "关于" }
    version(number: &str) {
        ko: format!("버전 {number}"),
        en: format!("Version {number}"),
        ja: format!("バージョン {number}"),
        zh: format!("版本 {number}"),
    }
    check_update { ko: "업데이트 확인", en: "Check for updates", ja: "アップデートを確認", zh: "检查更新" }
    update { ko: "업데이트", en: "Update", ja: "アップデート", zh: "更新" }
    checking_update { ko: "확인 중", en: "Checking", ja: "確認中", zh: "正在检查" }
    latest_version { ko: "최신 버전입니다", en: "You have the latest version", ja: "最新バージョンです", zh: "已是最新版本" }
    update_ready(number: &str, size: &str) {
        ko: format!("새 버전 {number}, {size}"),
        en: format!("New version {number}, {size}"),
        ja: format!("新しいバージョン {number}、{size}"),
        zh: format!("新版本 {number}，{size}"),
    }
    update_prepared(number: &str) {
        ko: format!("{number} 버전을 설치할 준비가 됐습니다"),
        en: format!("Version {number} is ready to install"),
        ja: format!("バージョン {number}をインストールできます"),
        zh: format!("版本 {number} 已准备好安装"),
    }
    installing_update {
        ko: "설치하는 중입니다. 끝나면 앱이 닫힙니다",
        en: "Installing. The app closes when it's done",
        ja: "インストール中です。終わるとアプリが閉じます",
        zh: "正在安装。完成后应用会关闭",
    }
    update_not_checked {
        ko: "업데이트를 확인하지 못했습니다",
        en: "Couldn't check for updates",
        ja: "アップデートを確認できませんでした",
        zh: "无法检查更新",
    }
    update_not_received {
        ko: "업데이트를 다운로드하지 못했습니다",
        en: "Couldn't download the update",
        ja: "アップデートをダウンロードできませんでした",
        zh: "无法下载更新",
    }
    update_no_space {
        ko: "저장 공간이 부족해 업데이트하지 못했습니다",
        en: "Not enough storage to update",
        ja: "空き容量が足りないため、アップデートできませんでした",
        zh: "存储空间不足，无法更新",
    }
    update_refused {
        ko: "다운로드한 파일이 올바르지 않아 설치하지 않았습니다",
        en: "The downloaded file wasn't valid, so it wasn't installed",
        ja: "ダウンロードしたファイルが正しくないため、インストールしませんでした",
        zh: "下载的文件无效，未安装",
    }
    update_not_installed {
        ko: "업데이트를 설치하지 못했습니다",
        en: "Couldn't install the update",
        ja: "アップデートをインストールできませんでした",
        zh: "无法安装更新",
    }
    update_waits {
        ko: "받아쓰거나 화자를 확인하는 중에는 설치하지 않습니다. 끝난 뒤 다시 누르세요",
        en: "Not installed while transcribing or checking speakers. Try again when it's done",
        ja: "文字起こし中や話者の確認中はインストールしません。終わってから、もう一度押してください",
        zh: "转写或确认说话人期间不会安装。请在结束后重试",
    }
    auto_update { ko: "자동 업데이트", en: "Auto-update", ja: "自動アップデート", zh: "自动更新" }
    auto_update_note {
        ko: "앱을 사용하지 않을 때 Wi-Fi로 다운로드해 설치합니다. 휴대폰이 물으면 한 번 눌러야 합니다",
        en: "Downloads over Wi-Fi and installs while you're not using the app. If your phone asks, you'll need to confirm",
        ja: "アプリを使っていないときに、Wi-Fiでダウンロードしてインストールします。端末が確認を求めたら、一度押す必要があります",
        zh: "在不使用应用时通过 Wi-Fi 下载并安装。如果手机询问，需要点按确认一次",
    }
    changes { ko: "변경 사항", en: "What's new", ja: "変更点", zh: "更新内容" }
    report { ko: "문제 신고", en: "Report a problem", ja: "問題を報告", zh: "反馈问题" }
    clean_note {
        ko: "'음', '어' 같은 말과 반복을 빼고 문장 부호를 정리합니다",
        en: "Removes filler words and repeats, and fixes punctuation",
        ja: "不要な言葉や繰り返しを省き、句読点を整えます",
        zh: "去除语气词和重复内容，并整理标点",
    }
    /// 지금 고른 음성 모델 하나. 페이지의 이름은 [`models`](super::terms::models)다.
    model { ko: "음성 모델", en: "Speech model", ja: "音声モデル", zh: "语音模型" }
    keyboard { ko: "키보드", en: "Keyboard", ja: "キーボード", zh: "键盘" }
    keyboard_setup { ko: "기본 키보드", en: "Default keyboard", ja: "既定のキーボードの設定", zh: "默认键盘设置" }
    keyboard_off { ko: "사용 안 함", en: "Not in use", ja: "オフ", zh: "已关闭" }
    delete_all { ko: "모든 기록 삭제", en: "Delete all transcripts", ja: "すべて削除", zh: "全部删除" }

    // 모델 화면의 안내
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
    emoji_button { ko: "이모지 버튼", en: "Emoji button", ja: "絵文字ボタン", zh: "表情符号按钮" }
    split { ko: "분할 키보드", en: "Split keyboard", ja: "キーボードを分割", zh: "拆分键盘" }
    split_never { ko: "사용 안 함", en: "Off", ja: "しない", zh: "不拆分" }
    split_tall { ko: "세로 모드", en: "Portrait", ja: "縦向き", zh: "竖屏" }
    split_wide { ko: "가로 모드", en: "Landscape", ja: "横向き", zh: "横屏" }
    split_both { ko: "항상", en: "Always", ja: "両方", zh: "两者" }
    capitals { ko: "자동 대문자 전환", en: "Auto capitalize", ja: "自動で大文字にする", zh: "自动大写" }
    double_space { ko: "스페이스 두 번 눌러 마침표", en: "Double-space period", ja: "スペース2回でピリオド", zh: "双击空格输入句号" }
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
    /// 위쪽 줄의 빈 곳을 두 번 누르면 버튼이 그쪽으로 간다.
    move_buttons {
        ko: "두 번 눌러 버튼 이동",
        en: "Double-tap to move buttons",
        ja: "2回タップでボタンを移動",
        zh: "双击移动按钮",
    }
    vibration { ko: "진동", en: "Vibration", ja: "振動", zh: "振动" }
    switch_both {
        ko: "언어 키와 스페이스 키 밀기",
        en: "Language key and space bar swipe",
        ja: "韓/英キーとスペースキーのスワイプ",
        zh: "韩/英键和滑动空格键",
    }
    switch_swipe { ko: "스페이스 키 살짝 밀기", en: "Space bar swipe", ja: "スペースキーのスワイプ", zh: "滑动空格键" }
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
        every_value_is_written(&[
            (&["0.15"], || hold_time(150)),
            (&["7"], || buzz_level(7)),
            (&["X1"], || version("X1")),
            (&["X1", "X2"], || update_ready("X1", "X2")),
            (&["X1"], || update_prepared("X1")),
        ]);
    }
}
