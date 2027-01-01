//! 앱의 오류와 알림.

use super::{attach, terms, words};

words! {
    // 음성 모델을 열고 실행하기
    not_ready {
        ko: "모델이 준비되지 않았습니다",
        en: "The model isn't ready yet",
        ja: "モデルの準備ができていません",
        zh: "模型尚未就绪",
    }
    no_model {
        ko: "받은 모델이 없어 받아쓰지 못했습니다",
        en: "Couldn't transcribe. Download a speech model first",
        ja: "ダウンロードしたモデルがないため、文字起こしできませんでした",
        zh: "没有已下载的模型，无法转写",
    }
    /// 받아쓰려는데 모델을 열지 못했다. `why`는 모델을 여는 쪽이 적은 까닭이다.
    model_failed(why: &str) {
        ko: format!("모델을 열지 못해 받아쓰지 못했습니다: {why}"),
        en: format!("Couldn't load the model: {why}"),
        ja: format!("モデルを開けず、文字起こしできませんでした: {why}"),
        zh: format!("无法打开模型，未能转写：{why}"),
    }
    opening_too_long {
        ko: "모델을 여느라 듣기를 멈췄습니다. 지금까지 한 말은 받아씁니다",
        en: "Listening stopped, but your words will be transcribed",
        ja: "モデルを開くのに時間がかかり、聞き取りを停止しました。ここまでの話は文字にします",
        zh: "打开模型耗时过长，已停止聆听。此前说的话仍会转写",
    }
    /// 앞에서 한 말이 모델을 기다리고 있어 새로 듣지 못한다.
    still_transcribing {
        ko: "앞에서 한 말을 받아쓰는 중입니다. 잠시 뒤에 눌러 주세요",
        en: "Still transcribing. Try again in a moment",
        ja: "先ほどの話を文字にしています。少し待ってから、もう一度押してください",
        zh: "正在转写之前说的话。请稍后重新点按",
    }
    speakers_failed {
        ko: "화자 구분 모델을 열지 못했습니다",
        en: "Couldn't load the speaker label model",
        ja: "話者を区別するモデルを開けませんでした",
        zh: "无法打开区分说话人的模型",
    }
    chosen_missing {
        ko: "고른 음성 모델이 기기에 없습니다",
        en: "The speech model you chose isn't on this device",
        ja: "選んだ音声モデルがこの端末にありません",
        zh: "所选语音模型不在本机上",
    }
    chosen_failed {
        ko: "고른 음성 모델을 열지 못해 다시 받아쓰지 못했습니다",
        en: "Couldn't transcribe again because the speech model you chose didn't load",
        ja: "選んだ音声モデルを開けず、もう一度文字起こしできませんでした",
        zh: "无法打开所选语音模型，未能重新转写",
    }
    chosen_too_big {
        ko: "메모리가 모자라 고른 음성 모델을 열지 못했습니다",
        en: "Not enough memory to load the speech model you chose",
        ja: "メモリが足りず、選んだ音声モデルを開けませんでした",
        zh: "内存不足，无法打开所选语音模型",
    }

    // NPU
    npu_search_crashed {
        ko: "NPU를 찾던 중 앱이 종료되어 NPU를 쓰지 않습니다",
        en: "The app closed unexpectedly while looking for the NPU, so the NPU won't be used",
        ja: "NPUを探している間にアプリが終了したため、NPUを使いません",
        zh: "查找 NPU 时应用意外退出，因此不使用 NPU",
    }
    npu_run_crashed {
        ko: "NPU로 실행하던 중 앱이 종료되어 모델을 CPU로 엽니다",
        en: "The app closed unexpectedly while using the NPU, so the model will use the CPU",
        ja: "NPUで実行している間にアプリが終了したため、モデルをCPUで開きます",
        zh: "使用 NPU 运行时应用意外退出，因此改用 CPU 打开模型",
    }
    npu_after_restart {
        ko: "앱을 다시 시작하면 NPU를 다시 찾습니다",
        en: "Restart the app to look for the NPU again",
        ja: "アプリを再起動すると、NPUをもう一度探します",
        zh: "重启应用后会重新查找 NPU",
    }
    npu_wrong {
        ko: "NPU가 올바른 결과를 내지 못해 CPU로 열었습니다",
        en: "The NPU gave wrong results, so the model uses the CPU",
        ja: "NPUが正しい結果を出せなかったため、CPUで開きました",
        zh: "NPU 的结果不正确，已改用 CPU 打开",
    }
    npu_failed {
        ko: "NPU로 모델을 열지 못해 CPU로 열었습니다",
        en: "The NPU failed, so the model uses the CPU",
        ja: "NPUでモデルを開けなかったため、CPUで開きました",
        zh: "无法用 NPU 打开模型，已改用 CPU 打开",
    }
    npu_failed_once {
        ko: "이번에는 NPU로 모델을 열지 못해 CPU로 열었습니다",
        en: "The NPU failed this time, so the model uses the CPU",
        ja: "今回はNPUでモデルを開けなかったため、CPUで開きました",
        zh: "这次无法用 NPU 打开模型，已改用 CPU 打开",
    }
    npu_given_up {
        ko: "세 번 열지 못해 NPU를 쓰지 않습니다. 모델 목록에서 다시 검증하세요",
        en: "The NPU failed 3 times, so it won't be used. Check it again in the model list",
        ja: "3回開けなかったため、NPUを使いません。モデルの一覧でもう一度検証してください",
        zh: "三次未能打开，因此不再使用 NPU。可在模型列表中重新验证",
    }

    model_left {
        ko: "모델 파일을 지우지 못했습니다. 앱을 다시 켠 뒤 지워 보세요",
        en: "The model file couldn't be deleted. Restart the app and try again",
        ja: "モデルのファイルを削除できませんでした。アプリを再起動してからもう一度お試しください",
        zh: "无法删除模型文件。请重启应用后再试",
    }

    // GPU. PC에만 있다.
    gpu_crashed {
        ko: "GPU로 실행하던 중 앱이 종료되어 CPU로 받아씁니다",
        en: "The app closed unexpectedly while using the GPU, so the model will use the CPU",
        ja: "GPUで実行している間にアプリが終了したため、CPUで文字にします",
        zh: "使用 GPU 运行时应用意外退出，因此改用 CPU 转写",
    }
    gpu_wrong {
        ko: "GPU가 올바른 결과를 내지 못해 CPU로 받아씁니다",
        en: "The GPU gave wrong results, so the model uses the CPU",
        ja: "GPUが正しい結果を出せなかったため、CPUで文字にします",
        zh: "GPU 的结果不正确，因此改用 CPU 转写",
    }
    gpu_failed {
        ko: "GPU로 실행하지 못해 CPU로 받아씁니다",
        en: "The GPU failed, so the model uses the CPU",
        ja: "GPUで実行できなかったため、CPUで文字にします",
        zh: "无法用 GPU 运行，因此改用 CPU 转写",
    }

    // 모델을 확인하거나 비교한 결과의 까닭. 모델의 이름 가까이에 짧게 적는다.
    cannot_run {
        ko: "모델을 실행하지 못함",
        en: "Couldn't run the model",
        ja: "モデルを実行できません",
        zh: "无法运行模型",
    }
    cannot_open { ko: "모델을 열지 못함", en: "Couldn't load the model", ja: "モデルを開けません", zh: "无法打开模型" }
    interrupted { ko: "중단됨", en: "Stopped", ja: "中断", zh: "已中断" }
    crashed {
        ko: "실행 중 앱이 종료됨",
        en: "App closed unexpectedly",
        ja: "実行中にアプリが終了",
        zh: "运行时应用意外退出",
    }
    gpu_error { ko: "실행 오류 (GPU)", en: "Run error (GPU)", ja: "実行エラー (GPU)", zh: "运行错误 (GPU)" }
    npu_error { ko: "실행 오류 (NPU)", en: "Run error (NPU)", ja: "実行エラー (NPU)", zh: "运行错误 (NPU)" }
    wrong_times {
        ko: "단어의 시각이 올바르지 않음",
        en: "Word times are wrong",
        ja: "単語の時刻が不正",
        zh: "词语时间不正确",
    }
    deleted_model { ko: "지운 모델", en: "Deleted model", ja: "削除したモデル", zh: "已删除的模型" }
    low_memory { ko: "메모리가 모자람", en: "Not enough memory", ja: "メモリ不足", zh: "内存不足" }
    compare_later {
        ko: "받아쓰기가 끝난 뒤에 견줄 수 있습니다",
        en: "You can compare after dictation ends",
        ja: "音声入力が終わると比較できます",
        zh: "听写结束后即可比较",
    }
    heard_nothing {
        ko: "들린 말이 없습니다",
        en: "No speech heard",
        ja: "話し声が聞こえませんでした",
        zh: "没有听到说话声",
    }

    // 받아쓴 구간
    cut_short {
        ko: "출력이 중간에 끊김",
        en: "Output cut off partway",
        ja: "出力が途中で途切れました",
        zh: "输出中途中断",
    }
    part_failed {
        ko: "전사하지 못한 구간이 있습니다",
        en: "Some parts couldn't be transcribed",
        ja: "文字起こしできなかった部分があります",
        zh: "有部分内容未能转写",
    }
    part_failed_because(why: &str) {
        ko: format!("전사하지 못한 구간이 있습니다: {why}"),
        en: format!("Some parts couldn't be transcribed: {why}"),
        ja: format!("文字起こしできなかった部分があります: {why}"),
        zh: format!("有部分内容未能转写：{why}"),
    }

    // 음성 파일을 받아쓰거나 녹음을 다시 받아쓰기
    file_busy {
        ko: "이미 받아쓰고 있는 파일이 있습니다",
        en: "Another file is already being transcribed",
        ja: "すでに文字起こし中のファイルがあります",
        zh: "已有文件正在转写",
    }
    /// 이름을 알려 주지 않은 파일의 이름.
    unnamed_file { ko: "음성 파일", en: "Audio file", ja: "音声ファイル", zh: "音频文件" }
    picker_failed {
        ko: "파일을 고르는 화면을 열 수 없습니다",
        en: "Couldn't open the file picker",
        ja: "ファイルを選ぶ画面を開けません",
        zh: "无法打开文件选择界面",
    }
    picked_unopened {
        ko: "고른 파일을 열지 못했습니다",
        en: "Couldn't open the file you chose",
        ja: "選んだファイルを開けませんでした",
        zh: "无法打开所选文件",
    }
    shared_unopened {
        ko: "공유한 파일을 열 수 없습니다",
        en: "Couldn't open the shared file",
        ja: "共有されたファイルを開けません",
        zh: "无法打开共享的文件",
    }
    one_file_at_once {
        ko: "음성 파일은 한 번에 하나만 받아쓸 수 있습니다",
        en: "Share one audio file at a time",
        ja: "音声ファイルは一度に1つだけ文字起こしできます",
        zh: "一次只能转写一个音频文件",
    }
    copy_cut {
        ko: "파일을 끝까지 가져오지 못했습니다. 다시 골라 주세요",
        en: "Couldn't import the whole file. Choose it again",
        ja: "ファイルを最後まで取り込めませんでした。もう一度選んでください",
        zh: "未能完整获取文件。请重新选择",
    }
    copy_failed {
        ko: "파일을 가져오지 못했습니다",
        en: "Couldn't import the file",
        ja: "ファイルを取り込めませんでした",
        zh: "无法获取文件",
    }
    file_too_large {
        ko: "4 GB보다 큰 파일은 받아쓸 수 없습니다",
        en: "Files over 4 GB can't be transcribed",
        ja: "4 GBを超えるファイルは文字起こしできません",
        zh: "无法转写大于 4 GB 的文件",
    }
    not_sound {
        ko: "음성 파일이 아니거나 이 기기가 모르는 형식입니다",
        en: "This isn't an audio file, or this device doesn't support its format",
        ja: "音声ファイルではないか、この端末が対応していない形式です",
        zh: "这不是音频文件，或本机不支持该格式",
    }
    no_track {
        ko: "파일에 소리가 들어 있지 않습니다",
        en: "This file has no audio",
        ja: "ファイルに音声が入っていません",
        zh: "文件中没有声音",
    }
    /// `kind`는 `audio/ac4` 같은 형식의 이름이다.
    no_decoder(kind: &str) {
        ko: format!("이 기기에서 풀 수 없는 소리 형식입니다({kind})"),
        en: format!("This device can't read this audio format ({kind})"),
        ja: format!("この端末では読み取れない音声形式です({kind})"),
        zh: format!("本机无法解码此音频格式（{kind}）"),
    }
    broken_file {
        ko: "파일이 깨져서 소리를 풀 수 없습니다",
        en: "The file is damaged, so its audio can't be read",
        ja: "ファイルが壊れていて、音声を読み取れません",
        zh: "文件已损坏，无法读取声音",
    }
    unread_file(why: &str) {
        ko: format!("파일을 읽지 못했습니다: {why}"),
        en: format!("Couldn't read the file: {why}"),
        ja: format!("ファイルを読み取れませんでした: {why}"),
        zh: format!("无法读取文件：{why}"),
    }
    file_no_model {
        ko: "모델을 열지 못해 파일을 받아쓰지 못했습니다",
        en: "Couldn't transcribe the file because the model didn't load",
        ja: "モデルを開けず、ファイルを文字起こしできませんでした",
        zh: "无法打开模型，未能转写文件",
    }
    /// 글이 없던 녹음을 받아쓰려는데 기록에 적을 자리가 없다.
    fill_full {
        ko: "저장 공간이 부족해 받아쓰지 못합니다",
        en: "Not enough storage to transcribe",
        ja: "ストレージの空き容量が足りず、文字起こしできません",
        zh: "存储空间不足，无法转写",
    }
    again_cut {
        ko: "메모리가 모자라 여기까지만 다시 받아썼습니다",
        en: "Ran out of memory. Only part of it was transcribed again",
        ja: "メモリが足りず、もう一度の文字起こしはここまでです",
        zh: "内存不足，重新转写到此为止",
    }
    file_cut {
        ko: "파일이 도중에 끊겨 그 앞까지 받아썼습니다",
        en: "The file ends early. Everything before that point was transcribed",
        ja: "ファイルが途中で切れているため、その手前まで文字起こししました",
        zh: "文件中途中断，已转写中断前的内容",
    }
    file_unsure {
        ko: "파일이 온전한지 알 수 없어 뒷부분이 빠졌을 수 있습니다",
        en: "The file may be incomplete, so the ending could be missing",
        ja: "ファイルが完全か確認できず、後半が抜けている可能性があります",
        zh: "无法确认文件是否完整，结尾可能有缺失",
    }
    file_stopped {
        ko: "파일 받아쓰기를 멈췄습니다",
        en: "Stopped transcribing the file",
        ja: "ファイルの文字起こしを停止しました",
        zh: "已停止转写文件",
    }
    no_speakers {
        ko: "메모리가 모자라 화자는 나누지 않습니다",
        en: "Not enough memory to label speakers",
        ja: "メモリが足りないため、話者は区別しません",
        zh: "内存不足，不区分说话人",
    }
    divide_stopped {
        ko: "화자 나누기를 멈췄습니다. 화자는 전과 같습니다",
        en: "Stopped redoing speaker labels. The speakers haven't changed",
        ja: "話者の分け直しを停止しました。話者は前のままです",
        zh: "已停止重新区分说话人。说话人保持不变",
    }
    divide_failed {
        ko: "화자를 나누지 못했습니다",
        en: "Couldn't label the speakers",
        ja: "話者を分けられませんでした",
        zh: "无法区分说话人",
    }
    divide_low_memory {
        ko: "메모리가 모자라 화자를 나누지 못했습니다",
        en: "Not enough memory to label the speakers",
        ja: "メモリが足りず、話者を分けられませんでした",
        zh: "内存不足，无法区分说话人",
    }
    tape_cut {
        ko: "녹음을 끝까지 읽지 못했습니다",
        en: "Couldn't read the whole recording",
        ja: "録音を最後まで読み取れませんでした",
        zh: "未能完整读取录音",
    }
    again_later {
        ko: "다 받아쓴 뒤에 다시 받아쓸 수 있습니다",
        en: "You can transcribe again once this transcript is finished",
        ja: "文字起こしが終わると、もう一度文字起こしできます",
        zh: "转写完成后即可重新转写",
    }

    // 녹음
    no_tape {
        ko: "이 기록에는 녹음이 없습니다",
        en: "This transcript has no recording",
        ja: "この記録には録音がありません",
        zh: "此记录没有录音",
    }
    no_tape_to_send { ko: "녹음이 없습니다", en: "There's no recording", ja: "録音がありません", zh: "没有录音" }
    unread_tape {
        ko: "녹음을 읽지 못했습니다",
        en: "Couldn't read the recording",
        ja: "録音を読み取れませんでした",
        zh: "无法读取录音",
    }
    tape_saved {
        ko: "녹음도 함께 저장했습니다. 설정에서 끌 수 있습니다",
        en: "The recording was saved too. You can turn this off in Settings",
        ja: "録音も一緒に保存しました。設定でオフにできます",
        zh: "录音也已保存。可在设置中关闭",
    }
    words_failed {
        ko: "말을 받아쓰지 못했습니다",
        en: "Couldn't transcribe what was said",
        ja: "話した内容を文字にできませんでした",
        zh: "未能转写所说的内容",
    }
    /// 글은 없지만 녹음은 남았다.
    tape_kept_too(why: &str) {
        ko: format!("{why}. 녹음은 {}에 남겼습니다", terms::records()),
        en: format!("{why}. The recording is in {}", terms::records()),
        ja: format!("{why}。録音は{}に残しました", terms::records()),
        zh: format!("{why}。录音已保留在{}中", terms::records()),
    }
    tape_only {
        ko: "받아쓴 글이 없는 녹음",
        en: "Recording without text",
        ja: "文字のない録音",
        zh: "没有文字的录音",
    }
    tape_lost_too(why: &str) {
        ko: format!("{why}. 녹음도 남지 않았습니다"),
        en: format!("{why}. The recording wasn't kept either"),
        ja: format!("{why}。録音も残っていません"),
        zh: format!("{why}。录音也未保留"),
    }
    tape_full {
        ko: "저장 공간이 부족해 녹음은 더 저장하지 않습니다. 글은 계속 받아씁니다",
        en: "Not enough storage. Audio is no longer being saved, but dictation continues",
        ja: "空き容量が足りず、録音の保存を終了しました。音声入力は続きます",
        zh: "存储空间不足，不再保存录音。听写会继续",
    }
    tape_failed {
        ko: "녹음을 저장하지 못했습니다. 글은 계속 받아씁니다",
        en: "Couldn't save the recording. Dictation continues",
        ja: "録音を保存できませんでした。音声入力は続きます",
        zh: "无法保存录音。听写会继续",
    }
    /// 음성 파일의 소리를 기록과 함께 저장하다가 멈췄다.
    sound_full {
        ko: "저장 공간이 부족해 소리는 더 저장하지 않습니다. 글은 계속 받아씁니다",
        en: "Not enough storage. Audio is no longer being saved, but transcription continues",
        ja: "空き容量が足りず、音声の保存を終了しました。文字起こしは続きます",
        zh: "存储空间不足，不再保存声音。转写会继续",
    }
    sound_failed {
        ko: "소리를 저장하지 못했습니다. 글은 계속 받아씁니다",
        en: "Couldn't save the audio. Transcription continues",
        ja: "音声を保存できませんでした。文字起こしは続きます",
        zh: "无法保存声音。转写会继续",
    }
    tape_shared {
        ko: "녹음을 함께 쓰는 기록이 있어 새 기록에 적습니다",
        en: "This will be a new transcript, because another one uses the same recording",
        ja: "同じ録音を使う記録があるため、新しい記録に書きます",
        zh: "另有记录使用同一录音，因此写入新记录",
    }
    words_kept_in_tape {
        ko: "이 말의 소리는 다시 받아쓴 기록과 함께 쓰는 녹음에 남아 있습니다",
        en: "The recording still includes these words, because another transcript uses it",
        ja: "この話の音声は、もう一度文字起こしした記録と共有する録音に残っています",
        zh: "这段话的声音仍保留在与重新转写的记录共用的录音中",
    }
    play_failed {
        ko: "소리를 듣지 못했습니다",
        en: "Couldn't play the audio",
        ja: "再生できませんでした",
        zh: "无法播放声音",
    }
    no_sound {
        ko: "이 기록에는 소리가 없습니다",
        en: "This transcript has no audio",
        ja: "この記録には音声がありません",
        zh: "此记录没有声音",
    }
    in_call {
        ko: "통화 중에는 소리를 들을 수 없습니다",
        en: "You can't play audio during a call",
        ja: "通話中は再生できません",
        zh: "通话期间无法播放声音",
    }
    send_failed {
        ko: "보낼 파일을 만들지 못했습니다",
        en: "Couldn't create the file to share",
        ja: "送るファイルを作成できませんでした",
        zh: "无法创建要发送的文件",
    }
    send_later {
        ko: "받아쓰기를 마친 뒤에 녹음을 보낼 수 있습니다",
        en: "You can share the recording when transcription ends",
        ja: "文字起こしが終わると録音を送れます",
        zh: "转写结束后即可发送录音",
    }

    // 저장. `what`은 아래에 적은 이름이고, `remedy`는 그 뒤에 할 수 있는 일이다.
    cannot_save(what: &str, remedy: &str) {
        ko: format!("{} 저장하지 못했습니다. {remedy}", attach(what, "을")),
        en: format!("Couldn't save {what}. {remedy}"),
        ja: format!("{what}を保存できませんでした。{remedy}"),
        zh: format!("无法保存{what}。{remedy}"),
    }
    cannot_save_full(what: &str, remedy: &str) {
        ko: format!("저장 공간이 부족해 {} 저장하지 못했습니다. {remedy}", attach(what, "을")),
        en: format!("Not enough storage to save {what}. {remedy}"),
        ja: format!("空き容量が足りず、{what}を保存できませんでした。{remedy}"),
        zh: format!("存储空间不足，无法保存{what}。{remedy}"),
    }
    the_record { ko: "기록", en: "the transcript", ja: "記録", zh: "记录" }
    the_trimmed_record { ko: "자른 기록", en: "the trimmed transcript", ja: "切り取った記録", zh: "裁剪后的记录" }
    the_changed_text { ko: "바꾼 글", en: "the changed text", ja: "変更した文章", zh: "更改后的文字" }
    the_changed_speaker { ko: "바꾼 화자", en: "the speaker change", ja: "変更した話者", zh: "更改后的说话人" }
    the_speaker_name { ko: "화자의 이름", en: "the speaker's name", ja: "話者の名前", zh: "说话人的名字" }
    the_own_mark { ko: "나로 표시한 것", en: "which speaker is you", ja: "自分の印", zh: "“我”的标记" }
    /// 같은 말 찾기에서 다른 말이라고 답한 것.
    the_difference {
        ko: "서로 다른 말이라는 것",
        en: "that these are different words",
        ja: "別の言葉だという答え",
        zh: "“不是同一个词”的选择",
    }
    the_dictionary { ko: "사전", en: "the dictionary", ja: "辞書", zh: "词典" }
    /// 고친 낱말에서 배운 것. 기능의 이름은 [`lessons`](super::terms::lessons)다.
    the_lessons { ko: "내가 쓰는 말", en: "your wording", ja: "自分の言葉づかい", zh: "我的用语" }
    the_phrases { ko: "자주 쓰는 글", en: "your saved phrases", ja: "定型文", zh: "常用语" }
    the_settings { ko: "설정", en: "your settings", ja: "設定", zh: "设置" }
    then_save {
        ko: "공간을 비운 뒤 다시 저장해 주세요",
        en: "Free up space, then save again",
        ja: "空き容量を増やして、もう一度保存してください",
        zh: "请腾出空间后重新保存",
    }
    then_delete {
        ko: "공간을 비운 뒤 다시 지워 주세요",
        en: "Free up space, then delete again",
        ja: "空き容量を増やして、もう一度削除してください",
        zh: "请腾出空间后重新删除",
    }
    then_change {
        ko: "공간을 비운 뒤 다시 바꿔 주세요",
        en: "Free up space, then make the change again",
        ja: "空き容量を増やして、もう一度変更してください",
        zh: "请腾出空间后重新更改",
    }
    then_repeat {
        ko: "공간을 비운 뒤 다시 해 주세요",
        en: "Free up space, then try again",
        ja: "空き容量を増やして、もう一度お試しください",
        zh: "请腾出空间后重试",
    }
    then_press {
        ko: "공간을 비운 뒤 다시 눌러 주세요",
        en: "Free up space, then tap again",
        ja: "空き容量を増やして、もう一度押してください",
        zh: "请腾出空间后重新点按",
    }
    then_name {
        ko: "공간을 비운 뒤 다시 적어 주세요",
        en: "Free up space, then enter it again",
        ja: "空き容量を増やして、もう一度入力してください",
        zh: "请腾出空间后重新输入",
    }
    then_mark {
        ko: "공간을 비운 뒤 다시 표시해 주세요",
        en: "Free up space, then mark it again",
        ja: "空き容量を増やして、もう一度印を付けてください",
        zh: "请腾出空间后重新标记",
    }
    saves_on_return {
        ko: "앱으로 돌아오면 다시 저장합니다",
        en: "The app will try again when you come back",
        ja: "アプリに戻ると、もう一度保存します",
        zh: "返回应用时会重新保存",
    }
    /// `room`은 더 비워야 하는 크기다. 예: "1.2 GB"
    free_up(room: &str) {
        ko: format!("저장 공간이 부족합니다. {room}를 더 비워 주세요"),
        en: format!("Not enough storage. Free up {room} more"),
        ja: format!("空き容量が足りません。あと{room}空けてください"),
        zh: format!("存储空间不足。请再腾出 {room}"),
    }
    model_in_use {
        ko: "쓰고 있는 모델의 파일은 지울 수 없습니다",
        en: "You can't delete files of a model in use",
        ja: "使用中のモデルのファイルは削除できません",
        zh: "无法删除正在使用的模型的文件",
    }

    // 기록과 글을 고치기
    not_deleted {
        ko: "기록을 지우지 못했습니다. 다시 지워 주세요",
        en: "Couldn't delete the transcript. Delete it again",
        ja: "記録を削除できませんでした。もう一度削除してください",
        zh: "无法删除记录。请重新删除",
    }
    not_restored {
        ko: "기록을 되돌리지 못했습니다",
        en: "Couldn't restore the transcript",
        ja: "記録を元に戻せませんでした",
        zh: "无法恢复记录",
    }
    not_forgotten {
        ko: "제안하는 낱말을 지우지 못했습니다. 다시 지워 주세요",
        en: "Couldn't delete the suggested words. Delete them again",
        ja: "候補に出す単語を削除できませんでした。もう一度削除してください",
        zh: "无法删除建议的词语。请重新删除",
    }
    ending_left {
        ko: "지운 뒷부분을 녹음에서 빼지 못했습니다",
        en: "Couldn't remove the deleted ending from the recording",
        ja: "削除した後半を録音から取り除けませんでした",
        zh: "无法从录音中去除已删除的结尾",
    }
    too_late {
        ko: "이제 되돌릴 수 없습니다",
        en: "It's too late to undo this",
        ja: "もう元に戻せません",
        zh: "现在已无法撤销",
    }
    press_later {
        ko: "받아쓰기가 끝난 뒤에 다시 눌러 주세요",
        en: "Tap again after dictation ends",
        ja: "音声入力が終わってから、もう一度押してください",
        zh: "请在听写结束后重新点按",
    }
    text_moved {
        ko: "글이 바뀌어 고치지 못했습니다. 다시 골라 주세요",
        en: "The text has changed, so nothing was fixed. Select it again",
        ja: "文章が変わったため、直せませんでした。もう一度選んでください",
        zh: "文字已变化，未能修正。请重新选择",
    }
    speaker_moved {
        ko: "글이 바뀌어 화자를 바꾸지 못했습니다",
        en: "The text has changed, so the speaker wasn't changed",
        ja: "文章が変わったため、話者を変更できませんでした",
        zh: "文字已变化，未能更改说话人",
    }

    // 권한과 마이크
    open_settings { ko: "설정 열기", en: "Open settings", ja: "設定を開く", zh: "打开设置" }
    ask_notifications {
        ko: "알림을 허용할까요?",
        en: "Allow notifications?",
        ja: "通知を許可しますか？",
        zh: "要允许通知吗？",
    }
    notify_received {
        ko: "앱을 닫아도 다 받으면 알려 줍니다",
        en: "You'll be told when the download finishes, even if the app is closed",
        ja: "アプリを閉じていても、ダウンロードが終わるとお知らせします",
        zh: "即使关闭应用，下载完成后也会通知",
    }
    notify_hidden {
        ko: "앱을 가려도 듣는 중인지 보고 멈출 수 있습니다",
        en: "See when the app is listening and stop it from any screen",
        ja: "ほかの画面でも、聞き取り中かどうかを確認して停止できます",
        zh: "在其他界面也能看到是否正在聆听并随时停止",
    }
    allow_all_photos {
        ko: "모든 사진을 허용해야 스크린샷을 넣을 수 있습니다",
        en: "Allow access to all photos to insert screenshots",
        ja: "スクリーンショットを入れるには、すべての写真を許可してください",
        zh: "需要允许访问所有照片才能插入屏幕截图",
    }
    no_microphone {
        ko: "마이크 권한이 없어 받아쓰기를 시작할 수 없습니다",
        en: "Allow microphone access to start dictation",
        ja: "マイクの権限がないため、音声入力を始められません",
        zh: "没有麦克风权限，无法开始听写",
    }
    microphone_unfit {
        ko: "이 기기는 16 kHz float 녹음을 지원하지 않습니다",
        en: "This device doesn't support 16 kHz float recording",
        ja: "この端末は16 kHz floatの録音に対応していません",
        zh: "本机不支持 16 kHz float 录音",
    }
    microphone_closed {
        ko: "마이크를 열 수 없습니다",
        en: "Couldn't open the microphone",
        ja: "マイクを開けません",
        zh: "无法打开麦克风",
    }
    microphone_taken {
        ko: "녹음할 수 없습니다. 다른 앱이 마이크를 사용 중일 수 있습니다",
        en: "Microphone unavailable. Another app may be using it",
        ja: "録音を始められません。ほかのアプリがマイクを使用している可能性があります",
        zh: "无法开始录音。其他应用可能正在使用麦克风",
    }
    microphone_error(code: i32) {
        ko: format!("마이크 읽기 오류 ({code})"),
        en: format!("Microphone read error ({code})"),
        ja: format!("マイクの読み取りエラー ({code})"),
        zh: format!("麦克风读取错误 ({code})"),
    }
    no_desktop_microphone {
        ko: "PC에서는 마이크를 쓰지 않습니다",
        en: "The microphone isn't used on a PC",
        ja: "PCではマイクを使いません",
        zh: "电脑上不使用麦克风",
    }

    // 알림
    /// 시스템의 알림 설정에 나오는 종류의 이름.
    channel {
        ko: "받아쓰기와 모델 받기",
        en: "Dictation and model downloads",
        ja: "音声入力とモデルのダウンロード",
        zh: "听写和模型下载",
    }
    /// 멈춰 있는 상태. 버튼은 [`pause`](super::terms::pause)다.
    paused { ko: "일시정지", en: "Paused", ja: "一時停止中", zh: "已暂停" }
    /// 녹음을 끝낼지 묻는 알림의 두 버튼.
    end { ko: "끝내기", en: "Stop", ja: "終了", zh: "结束" }
    go_on { ko: "계속", en: "Keep recording", ja: "続ける", zh: "继续" }
    resume { ko: "이어서 말하기", en: "Resume", ja: "続けて話す", zh: "继续说" }
    cancel_download { ko: "받기 취소", en: "Cancel download", ja: "ダウンロードを中止", zh: "取消下载" }
    stop_file { ko: "파일 멈추기", en: "Stop transcribing", ja: "ファイルを停止", zh: "停止转写文件" }

    /// 클립보드에 넣는 그림의 이름.
    screenshot { ko: "스크린샷", en: "Screenshot", ja: "スクリーンショット", zh: "屏幕截图" }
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
                    model_failed("X1"),
                    part_failed_because("X1"),
                    no_decoder("X1"),
                    unread_file("X1"),
                    tape_lost_too("X1"),
                    tape_kept_too("X1"),
                    free_up("X1"),
                ];
                assert!(one.iter().all(|text| text.contains("X1")), "{locale:?}: {one:?}");
                assert!(microphone_error(-3).contains("-3"), "{locale:?}");
                let two = [cannot_save("X1", "Y2"), cannot_save_full("X1", "Y2")];
                assert!(two.iter().all(|text| text.contains("X1") && text.contains("Y2")), "{locale:?}: {two:?}");
            });
        }
    }

    #[test]
    fn what_was_not_saved_takes_its_own_particle() {
        let said = |locale| within(locale, || cannot_save_full(the_changed_speaker(), then_change()));
        let korean = "저장 공간이 부족해 바꾼 화자를 저장하지 못했습니다. 공간을 비운 뒤 다시 바꿔 주세요";
        assert_eq!(said(Locale::Korean), korean);
        let english = "Not enough storage to save the speaker change. Free up space, then make the change again";
        assert_eq!(said(Locale::English), english);
        assert!(cannot_save(the_record(), saves_on_return()).starts_with("기록을 저장하지"));
    }
}
