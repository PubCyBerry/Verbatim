//! Windows 앱의 작업 표시줄 메뉴와 알림, 말하는 동안의 작은 창.
//!
//! 영어는 Windows의 낱말을 쓴다. 예: 앱을 끝내는 것은 Exit, 로그인은 sign in, 마이크 권한은 Windows Settings.

use super::words;

words! {
    // 앱을 켠 때의 알림
    get_started {
        ko: "작업 표시줄의 아이콘을 눌러 음성 모델을 받으면 말로 글을 적을 수 있습니다",
        en: "To start dictating, click the taskbar icon and download a speech model",
        ja: "タスクバーのアイコンをクリックして音声モデルをダウンロードすると、声で入力できます",
        zh: "点击任务栏图标下载语音模型后，即可用语音输入",
    }
    /// `keys`는 단축키의 이름이다.
    ready(keys: &str) {
        ko: format!("{keys} 키를 누르고 말하면 쓰던 칸에 글이 적힙니다"),
        en: format!("Press {keys} and speak to type in any text box"),
        ja: format!("{keys}キーを押して話すと、使用中の欄に入力されます"),
        zh: format!("按 {keys} 后说话，文字会输入到当前输入框"),
    }
    /// 고른 키 `taken`을 다른 앱이 쓰고 있어 `used`를 대신 쓴다.
    other_keys(taken: &str, used: &str) {
        ko: format!("다른 앱이 {taken} 키를 쓰고 있어 {used} 키로 시작합니다"),
        en: format!("Another app uses {taken}, so press {used} to start"),
        ja: format!("ほかのアプリが{taken}キーを使用しているため、{used}キーで開始します"),
        zh: format!("其他应用正在使用 {taken}，请按 {used} 开始"),
    }
    right_alt { ko: "오른쪽 Alt", en: "Right Alt", ja: "右Alt", zh: "右 Alt" }
    right_ctrl { ko: "오른쪽 Ctrl", en: "Right Ctrl", ja: "右Ctrl", zh: "右 Ctrl" }

    // 메뉴. 오른쪽에 단축키나 크기가 함께 나온다.
    stop_dictation { ko: "받아쓰기 끝내기", en: "Stop dictation", ja: "音声入力を終了", zh: "结束听写" }
    type_again { ko: "마지막 글 다시 적기", en: "Type last text again", ja: "最後の文章をもう一度入力", zh: "重新输入上一段文字" }
    copy_last { ko: "마지막 글 복사", en: "Copy last text", ja: "最後の文章をコピー", zh: "复制上一段文字" }
    sounds { ko: "시작과 끝의 소리", en: "Start and stop sounds", ja: "開始と終了の音", zh: "开始和结束提示音" }
    ghost { ko: "커서 뒤에 회색 글", en: "Gray preview after the cursor", ja: "カーソルの後ろに灰色の文字", zh: "光标后显示灰色文字" }
    open_at_sign_in { ko: "로그인할 때 켜기", en: "Start when you sign in", ja: "サインイン時に起動", zh: "登录时启动" }
    sign_in_unchanged {
        ko: "로그인할 때 켜기를 바꾸지 못했습니다",
        en: "Couldn't change whether the app starts when you sign in",
        ja: "サインイン時に起動の設定を変更できませんでした",
        zh: "无法更改登录时启动的设置",
    }
    /// 모델을 실행할 장치를 앱이 고른다.
    any_device { ko: "자동", en: "Auto", ja: "自動", zh: "自动" }
    lost_gpu {
        ko: "고른 GPU (연결되지 않음)",
        en: "Selected GPU (not connected)",
        ja: "選択したGPU (未接続)",
        zh: "所选 GPU（未连接）",
    }
    exit { ko: "끝내기", en: "Exit", ja: "終了", zh: "退出" }
    download_model { ko: "음성 모델 받기", en: "Download speech model", ja: "音声モデルをダウンロード", zh: "下载语音模型" }
    downloading_model {
        ko: "음성 모델 받는 중",
        en: "Downloading speech model",
        ja: "音声モデルをダウンロード中",
        zh: "正在下载语音模型",
    }

    // 작은 창
    type_here { ko: "여기에 적기", en: "Type here", ja: "ここに入力", zh: "输入到此处" }
    copy { ko: "복사", en: "Copy", ja: "コピー", zh: "复制" }
    undo_missed {
        ko: "글이 바뀌어 되돌리지 않았습니다",
        en: "The text changed, so it wasn't undone",
        ja: "文章が変わったため、元に戻しませんでした",
        zh: "文字已更改，因此未撤销",
    }
    close { ko: "닫기", en: "Close", ja: "閉じる", zh: "关闭" }
    app_refuses {
        ko: "이 앱에는 글을 적을 수 없습니다",
        en: "Can't type in this app",
        ja: "このアプリには入力できません",
        zh: "无法在此应用中输入",
    }
    cursor_moved {
        ko: "커서가 옮겨져 나머지를 적지 않았습니다",
        en: "The cursor moved, so the rest wasn't typed",
        ja: "カーソルが移動したため、残りは入力していません",
        zh: "光标已移动，其余内容未输入",
    }
    app_silent {
        ko: "앱이 답하지 않아 글을 마무리하지 못했습니다",
        en: "The app stopped responding, so the text wasn't finished",
        ja: "アプリが応答しないため、入力を完了できませんでした",
        zh: "应用没有响应，未能完成输入",
    }
    cannot_type_here {
        ko: "여기에는 글을 적을 수 없습니다. 메뉴에서 마지막 글을 복사할 수 있습니다",
        en: "Can't type here. You can copy the last text from the menu",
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
        ko: "Windows 설정에서 마이크를 쓸 수 있게 허용해야 합니다",
        en: "Allow microphone access in Windows Settings",
        ja: "Windowsの設定でマイクの使用を許可してください",
        zh: "请在 Windows 设置中允许使用麦克风",
    }
    microphone_busy {
        ko: "다른 앱이 마이크를 쓰고 있습니다",
        en: "Another app is using the microphone",
        ja: "ほかのアプリがマイクを使用しています",
        zh: "其他应用正在使用麦克风",
    }
    microphone_quiet {
        ko: "마이크에서 소리가 들어오지 않습니다",
        en: "No sound from the microphone",
        ja: "マイクから音が入っていません",
        zh: "麦克风没有声音输入",
    }
    microphone_failed(code: &str) {
        ko: format!("마이크를 켜지 못했습니다({code})"),
        en: format!("Couldn't turn on the microphone ({code})"),
        ja: format!("マイクをオンにできませんでした({code})"),
        zh: format!("无法开启麦克风（{code}）"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::{Locale, within};

    #[test]
    fn values_are_written_in_every_language() {
        for locale in Locale::ALL {
            within(locale, || {
                let said = [ready("X1"), microphone_failed("X1")];
                let keys = other_keys("X1", "Y2");
                assert!(keys.contains("X1") && keys.contains("Y2"), "{locale:?}: {keys}");
                assert!(said.iter().all(|text| text.contains("X1")), "{locale:?}: {said:?}");
            });
        }
    }
}
