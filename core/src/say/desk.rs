//! Windows 앱의 작업 표시줄 메뉴와 알림, 말하는 동안의 작은 창.
//!
//! 영어는 Windows의 낱말을 쓴다. 예: 앱을 끝내는 것은 Exit, 로그인은 sign in, 마이크 권한은 Windows Settings.

use super::words;

words! {
    // 앱을 켠 때의 알림
    /// `keys`는 단축키의 이름이다.
    ready(keys: &str) {
        ko: format!("{keys} 키를 누르고 말하면 입력란에 바로 입력됩니다"),
        en: format!("Press {keys} and speak to type in any text box"),
        ja: format!("{keys}キーを押して話すと、使用中の欄に入力されます"),
        zh: format!("按 {keys} 后说话，文字会输入到当前输入框"),
    }
    /// 고른 키 `taken`을 다른 앱이 쓰고 있어 `used`를 대신 쓴다.
    other_keys(taken: &str, used: &str) {
        ko: format!("{taken} 키를 다른 앱에서 사용 중입니다. {used} 키를 사용하세요"),
        en: format!("Another app uses {taken}, so press {used} to start"),
        ja: format!("ほかのアプリが{taken}キーを使用しているため、{used}キーで開始します"),
        zh: format!("其他应用正在使用 {taken}，请按 {used} 开始"),
    }
    right_alt { ko: "오른쪽 Alt", en: "Right Alt", ja: "右Alt", zh: "右 Alt" }
    right_ctrl { ko: "오른쪽 Ctrl", en: "Right Ctrl", ja: "右Ctrl", zh: "右 Ctrl" }

    // 메뉴. 오른쪽에 단축키나 크기가 함께 나온다.
    stop_dictation { ko: "받아쓰기 종료", en: "Finish dictation", ja: "音声入力を完了", zh: "完成听写" }
    type_again { ko: "마지막 텍스트 다시 입력", en: "Type last text again", ja: "最後の文章をもう一度入力", zh: "重新输入上一段文字" }
    copy_last { ko: "마지막 텍스트 복사", en: "Copy last text", ja: "最後の文章をコピー", zh: "复制上一段文字" }
    sounds { ko: "시작 및 종료 효과음", en: "Start and stop sounds", ja: "開始と終了の音", zh: "开始和结束提示音" }
    ghost { ko: "입력 미리 보기", en: "Typing preview", ja: "カーソルの後ろに灰色の文字", zh: "光标后显示灰色文字" }
    open_at_sign_in { ko: "Windows 시작 시 자동 실행", en: "Run at startup", ja: "サインイン時に起動", zh: "登录时启动" }
    sign_in_unchanged {
        ko: "자동 실행 설정을 변경하지 못했습니다",
        en: "Couldn't change the startup setting",
        ja: "サインイン時に起動の設定を変更できませんでした",
        zh: "无法更改登录时启动的设置",
    }
    /// 모델을 실행할 장치를 앱이 고른다.
    any_device { ko: "자동", en: "Auto", ja: "自動", zh: "自动" }
    lost_gpu {
        ko: "선택한 GPU(연결 안 됨)",
        en: "Selected GPU (not connected)",
        ja: "選択したGPU (未接続)",
        zh: "所选 GPU（未连接）",
    }
    /// 새 버전을 받는 페이지를 연다.
    get_update(number: &str) {
        ko: format!("{number} 버전 다운로드"),
        en: format!("Download version {number}"),
        ja: format!("バージョン {number}をダウンロード"),
        zh: format!("下载版本 {number}"),
    }
    exit { ko: "종료", en: "Exit", ja: "終了", zh: "退出" }
    download_model { ko: "음성 모델 다운로드", en: "Download speech model", ja: "音声モデルをダウンロード", zh: "下载语音模型" }
    downloading_model {
        ko: "음성 모델 다운로드 중",
        en: "Downloading speech model",
        ja: "音声モデルをダウンロード中",
        zh: "正在下载语音模型",
    }
    /// 모델의 이름 오른쪽에 적는 글. 받는 중에 누르면 멈춘다.
    click_to_stop(percent: &str) {
        ko: format!("{percent}%, 클릭하여 중지"),
        en: format!("{percent}%, click to stop"),
        ja: format!("{percent}%、クリックして停止"),
        zh: format!("{percent}%，点击停止"),
    }
    click_to_download(size: &str) {
        ko: format!("다운로드, {size}"),
        en: format!("Download, {size}"),
        ja: format!("ダウンロード、{size}"),
        zh: format!("下载，{size}"),
    }
    /// 언어 모델을 처음 쓰기 전에 준비하고 있다.
    getting_ready { ko: "준비 중", en: "Getting ready", ja: "準備中", zh: "正在准备" }
    model_went_back {
        ko: "음성 모델을 불러오지 못해 이전 모델을 사용합니다",
        en: "Couldn't load the speech model, so the app will use the previous one",
        ja: "音声モデルを開けないため、前のモデルに戻します",
        zh: "无法打开语音模型，将改回之前的模型",
    }

    // 단축키를 고르는 창
    shortcut { ko: "단축키", en: "Shortcut", ja: "ショートカットキー", zh: "快捷键" }
    change_key { ko: "단축키 변경", en: "Change shortcut", ja: "別のキーに変更", zh: "更换按键" }
    press_key { ko: "사용할 키를 누르세요", en: "Press the key you want to use", ja: "使うキーを押してください", zh: "请按下要使用的键" }
    esc_to_cancel { ko: "취소하려면 Esc", en: "Esc to cancel", ja: "Escでキャンセル", zh: "按 Esc 取消" }
    key_unfit {
        ko: "단축키로 사용할 수 없는 키입니다",
        en: "This key can't be used as a shortcut",
        ja: "このキーはショートカットキーに使えません",
        zh: "此键不能用作快捷键",
    }
    key_taken_over {
        ko: "이 키는 다른 앱에서 동작하지 않습니다",
        en: "This key no longer works in other apps",
        ja: "このキーはほかのアプリで使えなくなります",
        zh: "此键将无法在其他应用中使用",
    }
    right_alt_is_hangul {
        ko: "오른쪽 Alt는 한/영 키로 사용 중입니다",
        en: "Right Alt is used as the language key",
        ja: "右Altは韓/英キーとして使われています",
        zh: "右 Alt 正用作韩/英键",
    }
    way_to_listen { ko: "녹음 방식", en: "Recording mode", ja: "聞き取り方", zh: "聆听方式" }
    listen_by_pressing {
        ko: "눌러서 시작, 다시 눌러 종료",
        en: "Press to start, press again to stop",
        ja: "押して開始し、もう一度押して終了",
        zh: "按一下开始，再按一下结束",
    }
    listen_while_held { ko: "누르는 동안 녹음", en: "Hold to record", ja: "押している間だけ聞き取る", zh: "按住时聆听" }
    other_shortcuts { ko: "다른 단축키", en: "Other shortcuts", ja: "その他のショートカットキー", zh: "其他快捷键" }
    erase_and_stop {
        ko: "입력한 텍스트 삭제 후 종료",
        en: "Delete the text and stop",
        ja: "入力した文章を消してやめる",
        zh: "删除已输入的文字并停止",
    }

    // 작은 창
    type_here { ko: "여기에 입력", en: "Type here", ja: "ここに入力", zh: "输入到此处" }
    copy { ko: "복사", en: "Copy", ja: "コピー", zh: "复制" }
    undo_missed {
        ko: "텍스트가 변경되어 되돌릴 수 없습니다",
        en: "The text changed, so it can't be undone",
        ja: "文章が変わったため、元に戻しませんでした",
        zh: "文字已更改，因此未撤销",
    }
    app_refuses {
        ko: "이 앱에는 입력할 수 없습니다",
        en: "Can't type in this app",
        ja: "このアプリには入力できません",
        zh: "无法在此应用中输入",
    }
    /// 말한 글은 다 적었지만, 정리한 글로 바꾸기 전에 사용자가 손댔다.
    not_cleaned_up {
        ko: "텍스트가 변경되어 정리하지 않았습니다",
        en: "The text changed, so it wasn't cleaned up",
        ja: "文章が変わったため、整理した文章に置き換えませんでした",
        zh: "文字已更改，因此未替换为整理后的文字",
    }
    cursor_moved {
        ko: "커서가 이동해 입력을 중지했습니다",
        en: "The cursor moved, so typing stopped",
        ja: "カーソルが移動したため、残りは入力していません",
        zh: "光标已移动，其余内容未输入",
    }
    app_silent {
        ko: "앱이 응답하지 않아 입력을 완료하지 못했습니다",
        en: "The app isn't responding, so the text wasn't finished",
        ja: "アプリが応答しないため、入力を完了できませんでした",
        zh: "应用没有响应，未能完成输入",
    }
    cannot_type_here {
        ko: "여기에는 입력할 수 없습니다. 메뉴에서 마지막 텍스트를 복사하세요",
        en: "Can't type here. Copy the last text from the menu",
        ja: "ここには入力できません。メニューから最後の文章をコピーできます",
        zh: "无法在此处输入。可从菜单复制上一段文字",
    }

    // 마이크
    no_microphone {
        ko: "연결된 마이크가 없습니다",
        en: "No microphone found",
        ja: "接続されたマイクがありません",
        zh: "未找到麦克风",
    }
    microphone_forbidden {
        ko: "Windows 설정에서 마이크 접근을 허용하세요",
        en: "Allow microphone access in Windows Settings",
        ja: "Windowsの設定でマイクの使用を許可してください",
        zh: "请在 Windows 设置中允许使用麦克风",
    }
    microphone_busy {
        ko: "다른 앱에서 마이크를 사용 중입니다",
        en: "Another app is using the microphone",
        ja: "ほかのアプリがマイクを使用しています",
        zh: "其他应用正在使用麦克风",
    }
    microphone_quiet {
        ko: "마이크 입력이 없습니다",
        en: "No microphone input",
        ja: "マイクから音が入っていません",
        zh: "麦克风没有声音输入",
    }
    microphone_failed(code: &str) {
        ko: format!("마이크를 켤 수 없습니다({code})"),
        en: format!("Couldn't turn on the microphone ({code})"),
        ja: format!("マイクをオンにできませんでした({code})"),
        zh: format!("无法开启麦克风（{code}）"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::every_value_is_written;

    #[test]
    fn every_value_is_written_in_every_language() {
        every_value_is_written(&[
            (&["X1"], || ready("X1")),
            (&["X1", "Y2"], || other_keys("X1", "Y2")),
            (&["37"], || click_to_stop("37")),
            (&["X1"], || click_to_download("X1")),
            (&["X1"], || get_update("X1")),
            (&["X1"], || microphone_failed("X1")),
        ]);
    }
}
