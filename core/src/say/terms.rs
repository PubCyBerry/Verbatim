//! 용어표. 기능과 버튼의 이름은 여기에서만 정하고, 다른 글에서는 이 함수를 불러 쓴다.
//!
//! 영어, 일본어, 중국어는 원어민이 확인하지 않은 초안이다.

use super::words;

words! {
    // 화면
    home { ko: "홈", en: "Home", ja: "ホーム", zh: "首页" }
    records { ko: "기록", en: "Transcripts", ja: "記録", zh: "记录" }
    dictionary { ko: "사전", en: "Dictionary", ja: "辞書", zh: "词典" }
    settings { ko: "설정", en: "Settings", ja: "設定", zh: "设置" }
    models { ko: "모델", en: "Models", ja: "モデル", zh: "模型" }
    typing { ko: "자판 및 입력 옵션", en: "Layout and typing", ja: "キー配列と入力オプション", zh: "键盘布局和输入选项" }
    gestures { ko: "제스처 및 피드백", en: "Gestures and feedback", ja: "ジェスチャーとフィードバック", zh: "手势和反馈" }
    advanced { ko: "고급", en: "Advanced", ja: "詳細設定", zh: "高级" }

    // 받아쓰기. 영어의 Dictation처럼 직접 말하는 것만 뜻하는 언어에서는, 파일과 녹음을 받아쓸 때 "전사"의 낱말을 쓴다.
    dictation { ko: "받아쓰기", en: "Dictation", ja: "音声入力", zh: "听写" }
    transcription { ko: "전사", en: "Transcription", ja: "文字起こし", zh: "转写" }
    transcribe_file { ko: "파일 받아쓰기", en: "Transcribe a file", ja: "ファイルの文字起こし", zh: "转写文件" }
    transcribe_again { ko: "다시 받아쓰기", en: "Transcribe again", ja: "もう一度文字起こし", zh: "重新转写" }
    second_pass {
        ko: "말이 끝나면 다시 받아쓰기",
        en: "Transcribe again when you pause",
        ja: "話が途切れたらもう一度文字起こし",
        zh: "停顿后重新转写",
    }
    listening { ko: "듣는 중", en: "Listening", ja: "聞き取り中", zh: "正在聆听" }
    /// 받아쓰는 언어. 화면의 언어는 [`locale`]이다.
    language { ko: "말하는 언어", en: "Spoken language", ja: "話す言語", zh: "说话的语言" }
    /// 받아쓰는 언어를 고르지 않았을 때.
    korean_and_english { ko: "한국어와 영어", en: "Korean and English", ja: "韓国語と英語", zh: "韩语和英语" }
    /// 음성 판의 고리에 적는 [`korean_and_english`].
    korean_and_english_short { ko: "한영", en: "KO/EN", ja: "韓英", zh: "韩英" }

    // 글 정리
    tidying { ko: "글 정리", en: "Text cleanup", ja: "文章の整理", zh: "文字整理" }
    auto_format { ko: "자동 포맷", en: "Auto format", ja: "自動整形", zh: "自动调整格式" }
    tidy_again { ko: "다시 정리하기", en: "Clean up again", ja: "もう一度整理", zh: "重新整理" }
    tidied_text { ko: "다듬은 글", en: "Cleaned-up text", ja: "整えた文章", zh: "整理后的文字" }
    as_spoken { ko: "말한 그대로", en: "As spoken", ja: "話したまま", zh: "原话" }
    drop_stop { ko: "문장 끝 부호 빼기", en: "Omit final punctuation", ja: "文末の記号を省く", zh: "省略句末标点" }
    fix_by_voice { ko: "말로 고치기", en: "Edit by voice", ja: "声で修正", zh: "语音修改" }
    find_same { ko: "같은 말 찾기", en: "Find spelling variants", ja: "表記ゆれを探す", zh: "查找不同写法" }

    // 화자
    speaker { ko: "화자", en: "Speaker", ja: "話者", zh: "说话人" }
    new_speaker { ko: "새 화자", en: "New speaker", ja: "新しい話者", zh: "新说话人" }
    diarization { ko: "화자 구분", en: "Speaker labels", ja: "話者の区別", zh: "区分说话人" }
    divide_again { ko: "화자 다시 나누기", en: "Redo speaker labels", ja: "話者を分け直す", zh: "重新区分说话人" }

    // 녹음
    play_recording { ko: "녹음 듣기", en: "Play recording", ja: "録音を再生", zh: "播放录音" }
    save_recording { ko: "녹음도 저장", en: "Save recordings too", ja: "録音も保存", zh: "同时保存录音" }
    auto_stop { ko: "녹음 자동 종료", en: "Stop recording automatically", ja: "録音の自動終了", zh: "自动结束录音" }
    keep_for { ko: "이 기기에 두는 기간", en: "Keep on this device", ja: "この端末に残す期間", zh: "在本机保留的时间" }

    // 음성 키보드
    voice_keyboard { ko: "음성 키보드", en: "Voice keyboard", ja: "音声キーボード", zh: "语音键盘" }
    autofill {
        ko: "인증번호와 비밀번호 제안",
        en: "Code and password suggestions",
        ja: "確認コードとパスワードの候補",
        zh: "验证码和密码建议",
    }
    voice_panel { ko: "음성 판", en: "Voice panel", ja: "音声パネル", zh: "语音面板" }
    key_layout { ko: "자판", en: "Key layout", ja: "キー配列", zh: "键盘布局" }
    qwerty { ko: "쿼티", en: "QWERTY", ja: "QWERTY", zh: "QWERTY" }
    cheonjiin { ko: "천지인", en: "Cheonjiin", ja: "天地人", zh: "天地人" }
    korean_layout { ko: "한글 자판", en: "Korean layout", ja: "ハングルのキー配列", zh: "韩文键盘布局" }
    /// 받아쓰는 언어가 아니라 자판의 한글과 영문을 바꾸는 키.
    language_key { ko: "한/영 키", en: "Language key", ja: "韓/英キー", zh: "韩/英键" }
    space_bar { ko: "띄어쓰기 키", en: "Space bar", ja: "スペースキー", zh: "空格键" }
    switch_languages { ko: "언어 변경 방법", en: "Switch languages with", ja: "言語の切り替え方法", zh: "切换语言的方式" }
    erase_speed { ko: "지우기 속도", en: "Delete speed", ja: "削除の速さ", zh: "删除速度" }
    one_hand {
        ko: "한 손에 맞춰 버튼 옮기기",
        en: "One-handed layout",
        ja: "片手に合わせてボタンを移動",
        zh: "按单手使用移动按钮",
    }
    phrases { ko: "자주 쓰는 글", en: "Saved phrases", ja: "定型文", zh: "常用语" }
    trigger { ko: "부르는 말", en: "Trigger phrase", ja: "呼び出す言葉", zh: "触发词" }
    /// 자판이 제안하려고 배운 것.
    learned_words { ko: "배운 낱말", en: "Learned words", ja: "学習した単語", zh: "已学词语" }
    /// 사용자가 고친 낱말에서 배워 받아쓴 글을 고치는 데 쓰는 것.
    lessons { ko: "배운 말", en: "Learned corrections", ja: "学習した修正", zh: "已学更正" }

    // 모델과 기기
    speech_recognition { ko: "음성 인식", en: "Speech recognition", ja: "音声認識", zh: "语音识别" }
    npu_encoder { ko: "NPU용 encoder", en: "NPU encoder", ja: "NPU用encoder", zh: "NPU 用 encoder" }
    in_use { ko: "사용 중", en: "In use", ja: "使用中", zh: "使用中" }
    language_model { ko: "언어 모델", en: "Language model", ja: "言語モデル", zh: "语言模型" }
    compare_models { ko: "음성 모델 비교", en: "Compare speech models", ja: "音声モデルの比較", zh: "比较语音模型" }
    /// 모델을 CPU, GPU, NPU 가운데 어디에서 실행하는지.
    device { ko: "실행 장치", en: "Run on", ja: "実行デバイス", zh: "运行设备" }
    /// 화면의 글을 적는 언어. 받아쓰는 언어는 [`language`]다.
    locale { ko: "화면 언어", en: "App language", ja: "表示言語", zh: "界面语言" }
    /// 밝은 모드와 어두운 모드 가운데 쓸 것.
    appearance { ko: "화면 모드", en: "Appearance", ja: "外観モード", zh: "外观" }

    // 버튼
    download { ko: "받기", en: "Download", ja: "ダウンロード", zh: "下载" }
    cancel { ko: "취소", en: "Cancel", ja: "キャンセル", zh: "取消" }
    save { ko: "저장", en: "Save", ja: "保存", zh: "保存" }
    back { ko: "뒤로", en: "Back", ja: "戻る", zh: "返回" }
    /// 잘못 받아쓴 글을 바르게 고친다.
    fix { ko: "고치기", en: "Fix", ja: "直す", zh: "修正" }
    done { ko: "완료", en: "Done", ja: "完了", zh: "完成" }
    stop { ko: "멈추기", en: "Stop", ja: "停止", zh: "停止" }
    pause { ko: "일시정지", en: "Pause", ja: "一時停止", zh: "暂停" }
    /// 저장하지 않은 글을 버린다.
    discard { ko: "버리기", en: "Discard", ja: "破棄", zh: "放弃" }
    /// 저장한 것을 없앤다.
    delete { ko: "지우기", en: "Delete", ja: "削除", zh: "删除" }
    /// 사전이나 목록에서 하나를 뺀다.
    remove { ko: "빼기", en: "Remove", ja: "外す", zh: "移除" }
    undo { ko: "되돌리기", en: "Undo", ja: "元に戻す", zh: "撤销" }
}
