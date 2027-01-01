//! 시간의 길이, 상태, 기록처럼 여러 화면이 함께 쓰는 글.

use super::{many, words};

words! {
    // 단위. 영어는 복수로 바꾸지 않는다.
    /// 소수로 적은 초. 예: "1.3초"
    decimal_seconds(seconds: f64) {
        ko: format!("{seconds:.1}초"),
        en: format!("{seconds:.1} s"),
        ja: format!("{seconds:.1}秒"),
        zh: format!("{seconds:.1}秒"),
    }
    seconds(seconds: u64) {
        ko: format!("{seconds}초"),
        en: format!("{seconds} s"),
        ja: format!("{seconds}秒"),
        zh: format!("{seconds}秒"),
    }
    minutes(minutes: u64) {
        ko: format!("{minutes}분"),
        en: format!("{minutes} min"),
        ja: format!("{minutes}分"),
        zh: format!("{minutes}分钟"),
    }
    minutes_seconds(minutes: u64, seconds: u64) {
        ko: format!("{minutes}분 {seconds}초"),
        en: format!("{minutes} min {seconds} s"),
        ja: format!("{minutes}分{seconds}秒"),
        zh: format!("{minutes}分{seconds}秒"),
    }
    hours(hours: u64) {
        ko: format!("{hours}시간"),
        en: format!("{hours} h"),
        ja: format!("{hours}時間"),
        zh: format!("{hours}小时"),
    }
    hours_minutes(hours: u64, minutes: u64) {
        ko: format!("{hours}시간 {minutes}분"),
        en: format!("{hours} h {minutes} min"),
        ja: format!("{hours}時間{minutes}分"),
        zh: format!("{hours}小时{minutes}分"),
    }
    /// 다 받을 때까지 남은 시간. `time`은 "5분"처럼 적은 길이다.
    time_left(time: &str) {
        ko: format!("{time} 남음"),
        en: format!("{time} left"),
        ja: format!("残り{time}"),
        zh: format!("还剩{time}"),
    }
    ends_soon { ko: "1분 안에 끝남", en: "Less than 1 min left", ja: "残り1分以内", zh: "不到1分钟" }
    /// 1초에 받는 크기. 예: "12 MB/초"
    each_second(size: &str) {
        ko: format!("{size}/초"),
        en: format!("{size}/s"),
        ja: format!("{size}/秒"),
        zh: format!("{size}/秒"),
    }

    // 기록
    /// 기록 하나. 여럿이면 [`terms::records`](super::terms::records)다.
    transcript { ko: "기록", en: "Transcript", ja: "記録", zh: "记录" }
    /// 이름을 붙이지 않은 화자.
    speaker(number: i32) {
        ko: format!("화자 {number}"),
        en: format!("Speaker {number}"),
        ja: format!("話者{number}"),
        zh: format!("说话人{number}"),
    }
    /// 손으로 나눈 둘째부터의 화자.
    new_speaker(number: i32) {
        ko: format!("새 화자 {number}"),
        en: format!("New speaker {number}"),
        ja: format!("新しい話者{number}"),
        zh: format!("新说话人{number}"),
    }

    // 기록을 두는 기간
    keep_forever { ko: "계속", en: "Forever", ja: "無期限", zh: "永久" }
    keep_month { ko: "30일", en: "30 days", ja: "30日", zh: "30天" }
    keep_week { ko: "7일", en: "7 days", ja: "7日", zh: "7天" }
    keep_day { ko: "24시간", en: "24 hours", ja: "24時間", zh: "24小时" }
    keep_never { ko: "남기지 않음", en: "Never", ja: "残さない", zh: "不保留" }
    // "녹음도 저장"의 설명. 기록을 남길 때와 남기지 않을 때다.
    tape_kept {
        ko: "앱에서 말한 소리를 저장합니다. 다른 사람의 목소리도 이 기기에 남습니다",
        en: "Saves what you record in the app. Other people's voices stay on this device too",
        ja: "アプリで録音した音声を保存します。ほかの人の声もこの端末に残ります",
        zh: "保存在应用中录下的声音。其他人的声音也会留在本机",
    }
    tape_not_kept {
        ko: "기록을 남기지 않으면 녹음도 남지 않습니다",
        en: "Recordings aren't saved unless you keep transcripts",
        ja: "記録を残さない場合は録音も残りません",
        zh: "不保留记录时，录音也不会保留",
    }
    delete_records_title(count: usize) {
        ko: format!("기록 {count}개를 지울까요?"),
        en: format!("Delete {}?", many(count, "transcript", "transcripts")),
        ja: format!("記録{count}件を削除しますか？"),
        zh: format!("要删除 {count} 条记录吗？"),
    }
    delete_older_title {
        ko: "지난 기록을 지울까요?",
        en: "Delete older transcripts?",
        ja: "過去の記録を削除しますか？",
        zh: "要删除以前的记录吗？",
    }
    delete_learned_title {
        ko: "제안하는 낱말을 지울까요?",
        en: "Delete suggested words?",
        ja: "候補に出す単語を削除しますか？",
        zh: "要删除建议的词语吗？",
    }
    /// `period`는 기록을 두는 기간이다. 예: "30일"
    delete_older(period: &str) {
        ko: format!("{period}이 지난 기록과 녹음을 지웁니다. 되돌릴 수 없습니다."),
        en: format!("This deletes transcripts and recordings older than {period}. It can't be undone."),
        ja: format!("{period}を過ぎた記録と録音を削除します。元に戻せません。"),
        zh: format!("将删除超过{period}的记录和录音。此操作无法撤销。"),
    }
    delete_all {
        ko: "지금까지의 기록과 녹음을 모두 지웁니다. 되돌릴 수 없습니다.",
        en: "This deletes all your transcripts and recordings. It can't be undone.",
        ja: "これまでの記録と録音をすべて削除します。元に戻せません。",
        zh: "将删除至今的所有记录和录音。此操作无法撤销。",
    }
    delete_all_and_learned {
        ko: "지금까지의 기록과 녹음, 제안하는 낱말을 모두 지웁니다. 되돌릴 수 없습니다.",
        en: "This deletes all your transcripts, recordings, and suggested words. It can't be undone.",
        ja: "これまでの記録、録音、候補に出す単語をすべて削除します。元に戻せません。",
        zh: "将删除至今的所有记录、录音和建议的词语。此操作无法撤销。",
    }
    delete_learned {
        ko: "쓴 글에서 배워 제안하는 낱말을 모두 지웁니다. 되돌릴 수 없습니다.",
        en: "This deletes all suggested words learned from your writing. It can't be undone.",
        ja: "入力した文章から学習し、候補に出す単語をすべて削除します。元に戻せません。",
        zh: "将删除从您输入的文字中学习并用于建议的所有词语。此操作无法撤销。",
    }

    // 녹음 자동 종료
    // 말이 이만큼 없으면 끝낸다.
    ends_after_two { ko: "2분", en: "After 2 min", ja: "2分", zh: "2分钟" }
    ends_after_five { ko: "5분", en: "After 5 min", ja: "5分", zh: "5分钟" }
    ends_after_ten { ko: "10분", en: "After 10 min", ja: "10分", zh: "10分钟" }
    ends_never { ko: "하지 않음", en: "Never", ja: "しない", zh: "从不" }
    /// `hour`는 1부터 12까지다.
    stops_in_the_morning(hour: u32, minute: u32) {
        ko: format!("오전 {hour}:{minute:02}에 멈춥니다"),
        en: format!("Stops at {hour}:{minute:02} AM"),
        ja: format!("午前{hour}:{minute:02}に停止します"),
        zh: format!("将在上午{hour}:{minute:02}停止"),
    }
    stops_in_the_afternoon(hour: u32, minute: u32) {
        ko: format!("오후 {hour}:{minute:02}에 멈춥니다"),
        en: format!("Stops at {hour}:{minute:02} PM"),
        ja: format!("午後{hour}:{minute:02}に停止します"),
        zh: format!("将在下午{hour}:{minute:02}停止"),
    }
    stopped_quiet {
        ko: "말이 없어 녹음을 멈췄습니다",
        en: "Recording stopped because no one was speaking",
        ja: "発話がないため録音を停止しました",
        zh: "因无人说话，录音已停止",
    }
    stopped_walking {
        ko: "이동 중이라 녹음을 멈췄습니다",
        en: "Recording stopped because you were on the move",
        ja: "移動中のため録音を停止しました",
        zh: "因正在移动，录音已停止",
    }

    // 하고 있는 일
    ask_to_stop { ko: "녹음을 끝낼까요?", en: "Stop recording?", ja: "録音を終了しますか？", zh: "要结束录音吗？" }
    transcribing { ko: "전사 중", en: "Transcribing", ja: "文字起こし中", zh: "正在转写" }
    transcribing_file(percent: u8) {
        ko: format!("파일 받아쓰는 중 {percent}%"),
        en: format!("Transcribing file {percent}%"),
        ja: format!("ファイルを文字起こし中 {percent}%"),
        zh: format!("正在转写文件 {percent}%"),
    }
    downloading_model { ko: "모델 받는 중", en: "Downloading model", ja: "モデルをダウンロード中", zh: "正在下载模型" }

    received(name: &str) {
        ko: format!("{name} 받기를 마쳤습니다"),
        en: format!("Finished downloading {name}"),
        ja: format!("{name}のダウンロードが完了しました"),
        zh: format!("{name} 下载完成"),
    }

    // 데이터 요금이 드는 연결에서 받기
    ask_mobile_data {
        ko: "모바일 데이터로 받을까요?",
        en: "Download over mobile data?",
        ja: "モバイルデータでダウンロードしますか？",
        zh: "要使用移动数据下载吗？",
    }
    uses_data(size: &str) {
        ko: format!("{size}를 씁니다"),
        en: format!("This uses {size}"),
        ja: format!("{size}を使います"),
        zh: format!("将使用 {size}"),
    }
    on_wifi { ko: "Wi-Fi에서 받기", en: "Wait for Wi-Fi", ja: "Wi-Fiでダウンロード", zh: "等待 Wi-Fi" }
    download_now { ko: "지금 받기", en: "Download now", ja: "今すぐダウンロード", zh: "立即下载" }

    // 모델을 받지 못한 까닭
    download_offline {
        ko: "인터넷 연결이 끊겨 받기를 멈췄습니다. 앱을 열면 이어 받습니다",
        en: "Download stopped because the connection was lost. It resumes when you open the app",
        ja: "インターネット接続が切れたため停止しました。アプリを開くと再開します",
        zh: "网络连接已断开，下载已停止。打开应用后会继续下载",
    }
    download_metered {
        ko: "Wi-Fi가 없어 받기를 멈췄습니다. 앱을 열면 이어 받습니다",
        en: "No Wi-Fi, so the download stopped. It resumes when you open the app",
        ja: "Wi-Fiがないため停止しました。アプリを開くと再開します",
        zh: "没有 Wi-Fi，下载已停止。打开应用后会继续下载",
    }
    download_no_space {
        ko: "저장 공간이 부족해 받기를 멈췄습니다",
        en: "Download stopped. There isn't enough storage",
        ja: "空き容量が足りないため、ダウンロードを停止しました",
        zh: "存储空间不足，下载已停止",
    }
    download_server {
        ko: "서버에 문제가 있어 받지 못했습니다",
        en: "Couldn't download because of a server problem",
        ja: "サーバーに問題があり、ダウンロードできませんでした",
        zh: "服务器出现问题，无法下载",
    }
    download_changed {
        ko: "서버의 파일이 바뀌어 받지 못했습니다. 앱을 업데이트해 주세요",
        en: "Couldn't download because the file on the server has changed. Update the app",
        ja: "サーバーのファイルが変更されたため、ダウンロードできませんでした。アプリを更新してください",
        zh: "服务器上的文件已更改，无法下载。请更新应用",
    }
    download_damaged {
        ko: "받은 파일이 손상되어 지웠습니다",
        en: "The downloaded file was damaged, so it was deleted",
        ja: "ダウンロードしたファイルが破損していたため削除しました",
        zh: "下载的文件已损坏，已将其删除",
    }
    download_failed {
        ko: "파일을 받지 못했습니다",
        en: "Couldn't download the file",
        ja: "ファイルをダウンロードできませんでした",
        zh: "无法下载文件",
    }

    // 자주 쓰는 글
    trigger_short {
        ko: "두 글자부터 쓸 수 있습니다",
        en: "Use at least 2 characters",
        ja: "2文字以上で入力してください",
        zh: "至少需要两个字",
    }
    trigger_taken {
        ko: "이미 있는 말입니다",
        en: "This phrase is already in use",
        ja: "すでに使われている言葉です",
        zh: "该词已被使用",
    }

    // 스크린샷
    ask_for_images {
        ko: "모든 사진을 허용해야 찍은 화면을 알아차립니다. 다른 사진은 열지 않습니다.",
        en: "The app needs access to all photos to notice new screenshots. It doesn't open your other photos.",
        ja: "新しいスクリーンショットに気づくには、すべての写真へのアクセスが必要です。ほかの写真は開きません。",
        zh: "需要允许访问所有照片，才能发现新的截图。不会打开其他照片。",
    }
    screenshots_ready {
        ko: "화면을 찍고 바로 붙여넣을 수 있습니다",
        en: "Take a screenshot and paste it right away",
        ja: "スクリーンショットを撮ってすぐに貼り付けられます",
        zh: "截图后可以立即粘贴",
    }
    screenshots_blocked {
        ko: "모든 사진을 허용해야 합니다",
        en: "Needs access to all photos",
        ja: "すべての写真へのアクセスが必要です",
        zh: "需要允许访问所有照片",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::every_value_is_written;

    #[test]
    fn every_value_is_written_in_every_language() {
        every_value_is_written(&[
            (&["1.5"], || decimal_seconds(1.5)),
            (&["7"], || seconds(7)),
            (&["7"], || minutes(7)),
            (&["7", "38"], || minutes_seconds(7, 38)),
            (&["7"], || hours(7)),
            (&["7", "38"], || hours_minutes(7, 38)),
            (&["12 MB"], || each_second("12 MB")),
            (&["5 min"], || time_left("5 min")),
            (&["Nano"], || received("Nano")),
            (&["636 MB"], || uses_data("636 MB")),
            (&["7"], || speaker(7)),
            (&["7"], || new_speaker(7)),
            (&["1"], || delete_records_title(1)),
            (&["7"], || delete_records_title(7)),
            (&["7 days"], || delete_older("7 days")),
            (&["7:05"], || stops_in_the_morning(7, 5)),
            (&["7:05"], || stops_in_the_afternoon(7, 5)),
            (&["38"], || transcribing_file(38)),
        ]);
    }
}
