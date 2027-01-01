//! 홈과 모델 화면.

use super::words;

words! {
    // 아래쪽 막대
    speak_on { ko: "이어서 말하기", en: "Resume", ja: "続けて話す", zh: "继续说" }
    speak_again { ko: "다시 말하기", en: "Speak again", ja: "もう一度話す", zh: "再说一次" }
    speak { ko: "말하기", en: "Speak", ja: "話す", zh: "说话" }
    start_dictation { ko: "받아쓰기 시작", en: "Start dictation", ja: "音声入力を開始", zh: "开始听写" }
    open_dictation { ko: "받아쓰는 화면 열기", en: "Open dictation", ja: "音声入力の画面を開く", zh: "打开听写界面" }

    // 처음 열었을 때
    welcome_top { ko: "음성을 이 기기에서", en: "Speech to text,", ja: "音声をこの端末で", zh: "语音在本机" }
    /// [`welcome_top`]의 다음 줄.
    welcome_bottom { ko: "글로 받아씁니다", en: "right on this device", ja: "文字にします", zh: "转成文字" }
    welcome_note(model: &str) {
        ko: format!("먼저 음성 모델 {model}를 받습니다. 말한 내용은 기기 밖으로 나가지 않습니다."),
        en: format!("First, download the {model} speech model. What you say never leaves this device."),
        ja: format!("まず音声モデル{model}をダウンロードします。話した内容が端末の外に出ることはありません。"),
        zh: format!("首先下载语音模型 {model}。说话内容不会离开本机。"),
    }
    cancel_download { ko: "받기 취소", en: "Cancel download", ja: "ダウンロードをキャンセル", zh: "取消下载" }
    other_models { ko: "다른 모델 보기", en: "See other models", ja: "ほかのモデルを見る", zh: "查看其他模型" }
    invite_top { ko: "마이크를 누르고", en: "Tap the mic", ja: "マイクをタップして", zh: "点按麦克风" }
    /// [`invite_top`]의 다음 줄.
    invite_bottom { ko: "말해 보세요", en: "and start talking", ja: "話してみましょう", zh: "开始说话" }

    // 처음 쓰는 사람에게 다음에 누를 것을 짚어 줄 때
    guide_model {
        ko: "받는 동안 음성 키보드를 켤 수 있습니다",
        en: "You can turn on the voice keyboard meanwhile",
        ja: "その間に音声キーボードをオンにできます",
        zh: "下载时可以启用语音键盘",
    }
    guide_microphone {
        ko: "누르고 말해 보세요",
        en: "Tap and start talking",
        ja: "タップして話してみましょう",
        zh: "点按后开始说话",
    }
    guide_keyboard {
        ko: "다른 앱에서도 말로 적을 수 있습니다",
        en: "Type with your voice in other apps too",
        ja: "ほかのアプリでも声で入力できます",
        zh: "在其他应用中也能用语音输入",
    }
    guide_writer(size: &str) {
        ko: format!("{size}라 오래 걸립니다. 받는 동안 다른 일을 해도 됩니다"),
        en: format!("It's {size} and takes a while. You can do other things meanwhile"),
        ja: format!("{size}あるため時間がかかります。その間にほかの操作もできます"),
        zh: format!("大小为 {size}，需要较长时间。下载时可以做其他事"),
    }
    guide_stop { ko: "그만 보기", en: "Skip these tips", ja: "今後表示しない", zh: "不再显示" }

    // 사용량
    week { ko: "지난 7일 동안 받아쓴 시간", en: "Transcribed in the last 7 days", ja: "過去7日間に文字起こしした時間", zh: "过去7天的转写时长" }
    days {
        ko: "지난 14일 동안 하루에 받아쓴 시간",
        en: "Time transcribed each day for the last 14 days",
        ja: "過去14日間に1日ごとに文字起こしした時間",
        zh: "过去14天每天的转写时长",
    }
    /// 막대마다 적는 요일. 일요일부터 한 글자씩이다.
    weekdays { ko: "일월화수목금토", en: "SMTWTFS", ja: "日月火水木金土", zh: "日一二三四五六" }
    letters { ko: "받아쓴 글자", en: "Characters", ja: "文字数", zh: "转写字数" }
    letters_per_minute { ko: "1분에 말한 글자", en: "Characters per minute", ja: "1分あたりの文字数", zh: "每分钟字数" }
    average_rtfx { ko: "평균 RTFx", en: "Average RTFx", ja: "平均RTFx", zh: "平均 RTFx" }

    // 음성 파일
    copying { ko: "가져오는 중", en: "Importing", ja: "読み込み中", zh: "正在导入" }
    opening_model { ko: "모델 여는 중", en: "Loading model", ja: "モデルを読み込み中", zh: "正在加载模型" }
    dividing { ko: "화자 나누는 중", en: "Labeling speakers", ja: "話者を分けています", zh: "正在区分说话人" }
    dividing_at(percent: u8) {
        ko: format!("화자 나누는 중 {percent}%"),
        en: format!("Labeling speakers {percent}%"),
        ja: format!("話者を分けています {percent}%"),
        zh: format!("正在区分说话人 {percent}%"),
    }
    writing_at(percent: u8) {
        ko: format!("받아쓰는 중 {percent}%"),
        en: format!("Transcribing {percent}%"),
        ja: format!("文字起こし中 {percent}%"),
        zh: format!("正在转写 {percent}%"),
    }
    open_last_file {
        ko: "방금 받아쓴 파일 보기",
        en: "Open the last transcribed file",
        ja: "文字起こししたばかりのファイルを見る",
        zh: "查看刚转写的文件",
    }

    // 사용 중인 모델
    turn_on_keyboard {
        ko: "음성 키보드 켜기",
        en: "Turn on the voice keyboard",
        ja: "音声キーボードをオンにする",
        zh: "启用语音键盘",
    }
    loaded_in(time: &str) {
        ko: format!("로드 {time}"),
        en: format!("Loaded in {time}"),
        ja: format!("読み込み {time}"),
        zh: format!("加载 {time}"),
    }
    memory_used(size: &str) {
        ko: format!("메모리 {size}"),
        en: format!("Memory {size}"),
        ja: format!("メモリ {size}"),
        zh: format!("内存 {size}"),
    }
    checking_npu { ko: "NPU 검증 중", en: "Checking NPU", ja: "NPUを検証中", zh: "正在验证 NPU" }
    opening { ko: "여는 중", en: "Loading", ja: "読み込み中", zh: "正在加载" }
    model_failed {
        ko: "모델을 열지 못했습니다",
        en: "Couldn't load the model",
        ja: "モデルを読み込めませんでした",
        zh: "无法加载模型",
    }
    recent { ko: "최근 기록", en: "Recent transcripts", ja: "最近の記録", zh: "最近记录" }

    // 모델의 목록
    /// 음성 파일이나 녹음을 받아쓰는 동안 음성 모델의 목록 위에 적는다.
    model_later {
        ko: "모델을 바꾸면 지금 하는 받아쓰기가 끝난 뒤에 바뀝니다",
        en: "A new model takes over after the current transcription ends",
        ja: "モデルを変えると、今の文字起こしが終わってから切り替わります",
        zh: "更换模型后，将在当前转写结束后生效",
    }
    /// 언어 모델의 묶음.
    language_models { ko: "언어 모델", en: "Language models", ja: "言語モデル", zh: "语言模型" }
    measured_on {
        ko: "전사 시간은 Galaxy S25에서 음성 1분을 전사하는 데 걸린 시간입니다.",
        en: "Transcription time is how long a Galaxy S25 took to transcribe 1 minute of audio.",
        ja: "文字起こし時間は、Galaxy S25で1分の音声を文字起こしするのにかかった時間です。",
        zh: "转写时间是 Galaxy S25 转写1分钟语音所用的时间。",
    }
    recommended { ko: "추천", en: "Recommended", ja: "おすすめ", zh: "推荐" }
    downloading { ko: "받는 중", en: "Downloading", ja: "ダウンロード中", zh: "正在下载" }
    downloaded { ko: "받음", en: "Downloaded", ja: "ダウンロード済み", zh: "已下载" }
    not_downloaded { ko: "받지 않음", en: "Not downloaded", ja: "未ダウンロード", zh: "未下载" }

    // 모델 하나
    size { ko: "용량", en: "Size", ja: "容量", zh: "大小" }
    told_apart { ko: "구분하는 화자", en: "Speakers", ja: "区別できる話者", zh: "可区分的说话人" }
    up_to(people: usize) {
        ko: format!("{people}명까지"),
        en: format!("Up to {people}"),
        ja: format!("{people}人まで"),
        zh: format!("最多 {people} 人"),
    }
    /// `device`는 CPU나 NPU다.
    time_on(device: &str) {
        ko: format!("{device} 전사 시간"),
        en: format!("{device} transcription time"),
        ja: format!("{device}での文字起こし時間"),
        zh: format!("{device} 转写时间"),
    }
    not_measured { ko: "재지 않음", en: "Not measured", ja: "未計測", zh: "未测量" }
    error_rate { ko: "글자 오류율", en: "Character error rate", ja: "文字誤り率", zh: "字错误率" }
    /// 한국어만 받아쓰는 TinyASR의 이름.
    tiny_korean { ko: "TinyASR 한국어", en: "TinyASR Korean", ja: "TinyASR 韓国語", zh: "TinyASR 韩语" }
    /// TinyASR을 고를 때 알아야 할 것.
    tiny_note {
        ko: "아주 작습니다. 한국어로만 말할 때 알맞습니다. 영어를 섞으면 많이 틀리고, 짧은 말에서는 글이 나오지 않을 때가 있습니다",
        en: "A very small model, best when you speak only Korean. It makes many mistakes when English is mixed in, and short phrases may produce no text",
        ja: "とても小さいモデルです。韓国語だけで話すときに向いています。英語が混ざると誤りが多く、短い発話では文字が出ないことがあります",
        zh: "非常小的模型，适合只说韩语时使用。夹杂英语时错误较多，语句较短时可能不会输出文字",
    }
    /// 영어만 받아쓰는 TinyASR의 이름.
    tiny_english { ko: "TinyASR 영어", en: "TinyASR English", ja: "TinyASR 英語", zh: "TinyASR 英语" }
    /// 영어만 받아쓰는 TinyASR을 고를 때 알아야 할 것.
    tiny_english_note {
        ko: "영어로만 말할 때 알맞습니다. 한국어는 받아쓰지 못합니다. 한국어 억양이 있으면 많이 틀리므로 Cohere Transcribe 2 Nano가 낫습니다",
        en: "Best when you speak only English. It can't transcribe Korean. It makes many mistakes with a Korean accent, so Cohere Transcribe 2 Nano is a better choice for that",
        ja: "英語だけで話すときに向いています。韓国語は文字起こしできません。韓国語なまりがあると誤りが多いため、その場合はCohere Transcribe 2 Nanoのほうが向いています",
        zh: "适合只说英语时使用。无法转写韩语。带韩语口音时错误较多，这种情况更适合使用 Cohere Transcribe 2 Nano",
    }
    download_size(size: &str) {
        ko: format!("받기 {size}"),
        en: format!("Download {size}"),
        ja: format!("ダウンロード {size}"),
        zh: format!("下载 {size}"),
    }
    /// 받다 만 파일의 남은 크기.
    resume_size(size: &str) {
        ko: format!("이어 받기 {size}"),
        en: format!("Resume {size}"),
        ja: format!("再開 {size}"),
        zh: format!("继续下载 {size}"),
    }
    delete_size(size: &str) {
        ko: format!("지우기 {size}"),
        en: format!("Delete {size}"),
        ja: format!("削除 {size}"),
        zh: format!("删除 {size}"),
    }
    npu_failed { ko: "NPU 결과 검증 실패", en: "NPU check failed", ja: "NPUの結果の検証に失敗", zh: "NPU 结果验证失败" }
    check_again { ko: "다시 검증", en: "Check again", ja: "もう一度検証", zh: "重新验证" }
    no_encoder {
        ko: "없어서 CPU로 실행합니다",
        en: "Not downloaded, so the model runs on the CPU",
        ja: "ないため、CPUで実行します",
        zh: "未下载，因此用 CPU 运行",
    }
    use_model { ko: "사용하기", en: "Use this model", ja: "使用する", zh: "使用" }
    /// 말하는 동안에는 지금 모델로 보여 주고, 끝난 말은 더 정확한 모델로 한 번 더 듣는다.
    settle_with {
        ko: "확정은 더 정확한 모델로",
        en: "Finalize with a more accurate model",
        ja: "確定はより正確なモデルで",
        zh: "用更准确的模型定稿",
    }
    settle_note {
        ko: "말하는 동안에는 고른 모델로 보여 주고, 말이 끝나면 받아 둔 더 정확한 모델로 한 번 더 듣습니다",
        en: "Your model shows text as you speak. When you pause, the more accurate one you downloaded listens again",
        ja: "話している間は選んだモデルで表示し、話し終わるとダウンロード済みのより正確なモデルでもう一度聞き取ります",
        zh: "说话时用所选模型显示，说完后用已下载的更准确的模型再听一遍",
    }
    parameters { ko: "파라미터", en: "Parameters", ja: "パラメータ", zh: "参数" }
    memory { ko: "메모리", en: "Memory", ja: "メモリ", zh: "内存" }
    model_card { ko: "모델 카드", en: "Model card", ja: "モデルカード", zh: "模型卡" }

    // 음성 모델 비교
    right(right: u32, said: u32) {
        ko: format!("맞음 {right}/{said}"),
        en: format!("Correct {right}/{said}"),
        ja: format!("正解 {right}/{said}"),
        zh: format!("正确 {right}/{said}"),
    }
    waiting { ko: "기다리는 중", en: "Waiting", ja: "待機中", zh: "正在等待" }
    writing { ko: "받아쓰는 중", en: "Transcribing", ja: "文字起こし中", zh: "正在转写" }
    nothing_heard { ko: "들린 말이 없음", en: "No speech heard", ja: "音声が聞き取れませんでした", zh: "未听到语音" }
    tap_right {
        ko: "맞게 적은 것을 누르세요",
        en: "Tap the ones that got it right",
        ja: "正しく書かれたものをタップしてください",
        zh: "点按写对的结果",
    }
    speak_once {
        ko: "한 번 말하면 모델마다 받아씁니다",
        en: "Speak once, and every model transcribes it",
        ja: "一度話すと、モデルごとに文字起こしします",
        zh: "说一次，每个模型都会转写",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::every_value_is_written;

    #[test]
    fn every_value_is_written_in_every_language() {
        every_value_is_written(&[
            (&["Nano"], || welcome_note("Nano")),
            (&["3.35 GB"], || guide_writer("3.35 GB")),
            (&["38%"], || dividing_at(38)),
            (&["38%"], || writing_at(38)),
            (&["1.5 s"], || loaded_in("1.5 s")),
            (&["12 MB"], || memory_used("12 MB")),
            (&["7"], || up_to(7)),
            (&["NPU"], || time_on("NPU")),
            (&["12 MB"], || download_size("12 MB")),
            (&["12 MB"], || resume_size("12 MB")),
            (&["12 MB"], || delete_size("12 MB")),
            (&["3/7"], || right(3, 7)),
        ]);
    }
}
