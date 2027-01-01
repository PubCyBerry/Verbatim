//! 모델의 상태와 파일, 라이선스의 글.

use super::words;

words! {
    // 받는 중에 기다리는 까닭
    waits_for_connection { ko: "연결을 기다리는 중", en: "Waiting for a connection", ja: "接続を待機中", zh: "正在等待网络连接" }
    waits_for_wifi { ko: "Wi-Fi를 기다리는 중", en: "Waiting for Wi-Fi", ja: "Wi-Fiを待機中", zh: "正在等待 Wi-Fi" }
    waiting { ko: "기다리는 중", en: "Waiting", ja: "待機中", zh: "正在等待" }

    // 듣지 못하는 까닭
    microphone_opening { ko: "마이크 여는 중", en: "Opening microphone", ja: "マイクを起動中", zh: "正在打开麦克风" }
    microphone_taken {
        ko: "다른 앱이 마이크 쓰는 중",
        en: "Microphone in use by another app",
        ja: "ほかのアプリがマイクを使用中",
        zh: "其他应用正在使用麦克风",
    }
    microphone_blocked { ko: "마이크를 쓸 수 없음", en: "Microphone unavailable", ja: "マイクを使用できません", zh: "无法使用麦克风" }
    /// 받아쓴 구간의 뒤가 빠졌을 때 글에 붙인다.
    cut_short {
        ko: "뒤가 빠졌거나 틀렸을 수 있습니다",
        en: "The ending may be missing or wrong",
        ja: "終わりの部分が抜けているか、間違っている可能性があります",
        zh: "结尾可能缺失或有误",
    }

    // 말이 끝나면 다시 받아쓰는 모델
    second_ready {
        ko: "쉬지 않고 이어 말한 문장은 다시 받아쓰지 않을 수 있습니다",
        en: "Sentences spoken without a pause may not be transcribed again",
        ja: "間を空けずに話した文は、もう一度文字起こしされないことがあります",
        zh: "连续说出的句子可能不会重新转写",
    }
    second_opening { ko: "모델을 여는 중입니다", en: "Loading the model", ja: "モデルを読み込んでいます", zh: "正在加载模型" }
    second_short {
        ko: "메모리가 모자라 지금은 쓰지 않습니다",
        en: "Off for now because there isn't enough memory",
        ja: "メモリが足りないため、今は使用していません",
        zh: "内存不足，暂时不使用",
    }
    second_slow {
        ko: "너무 오래 걸려 지금은 쓰지 않습니다",
        en: "Off for now because it takes too long",
        ja: "時間がかかりすぎるため、今は使用していません",
        zh: "耗时过长，暂时不使用",
    }
    second_failed { ko: "모델을 열지 못했습니다", en: "Couldn't load the model", ja: "モデルを読み込めませんでした", zh: "无法加载模型" }

    // 언어 모델로 정리하기
    tidy_title { ko: "언어 모델로 더 정리하기", en: "More cleanup with a language model", ja: "言語モデルでさらに整理", zh: "用语言模型进一步整理" }
    tidy_detail {
        ko: "음성 키보드로 말한 글에만 씁니다",
        en: "Only for text from the voice keyboard",
        ja: "音声キーボードで話した文章にだけ使います",
        zh: "仅用于语音键盘输入的文字",
    }

    // 언어 모델이 답하지 못한 까닭
    writer_missing {
        ko: "글을 고치는 모델이 없습니다. 모델 화면에서 받아 주세요",
        en: "Editing needs a language model. Download one in Models",
        ja: "文章を直すモデルがありません。モデル画面でダウンロードしてください",
        zh: "没有用于修改文字的模型。请在模型页面下载",
    }
    writer_damaged {
        ko: "모델 파일이 깨져 지웠습니다. 모델 화면에서 다시 받아 주세요",
        en: "The model file was damaged and deleted. Download it again in Models",
        ja: "モデルファイルが破損していたため削除しました。モデル画面でもう一度ダウンロードしてください",
        zh: "模型文件已损坏并被删除。请在模型页面重新下载",
    }
    writer_suspect {
        ko: "언어 모델 파일이 상한 것 같습니다. 지우고 다시 받아 주세요",
        en: "The language model file may be damaged. Delete it and download it again",
        ja: "言語モデルのファイルが破損している可能性があります。削除してもう一度ダウンロードしてください",
        zh: "语言模型文件可能已损坏。请删除后重新下载",
    }
    writer_newer {
        ko: "모델 파일이 이 앱보다 새로운 앱에서 만든 것입니다. 앱을 업데이트해 주세요",
        en: "This model file is from a newer version of the app. Update the app",
        ja: "このモデルファイルは新しいバージョンのアプリで作られています。アプリを更新してください",
        zh: "该模型文件由更新版本的应用创建。请更新应用",
    }
    writer_outdated {
        ko: "이 앱에서 쓸 수 없는 모델 파일입니다. 모델 화면에서 지우고 다시 받아 주세요",
        en: "This model file doesn't work with the app. Delete it in Models and download it again",
        ja: "このアプリでは使えないモデルファイルです。モデル画面で削除し、もう一度ダウンロードしてください",
        zh: "此应用无法使用该模型文件。请在模型页面删除后重新下载",
    }
    writer_no_memory {
        ko: "메모리가 모자랍니다. 최근 앱에서 쓰지 않는 앱을 닫고 다시 해 주세요",
        en: "Not enough memory. Close apps you aren't using and try again",
        ja: "メモリが足りません。使っていないアプリを閉じて、もう一度お試しください",
        zh: "内存不足。请关闭不使用的应用后重试",
    }
    writer_stopped { ko: "고치기를 멈췄습니다", en: "Editing stopped", ja: "修正を停止しました", zh: "已停止修改" }
    writer_too_long {
        ko: "글이 길어 고치지 못했습니다. 나눠서 고쳐 주세요",
        en: "The text is too long to edit. Edit it in parts",
        ja: "文章が長いため直せませんでした。分けて直してください",
        zh: "文字过长，无法修改。请分段修改",
    }
    writer_broken { ko: "모델을 실행하지 못했습니다", en: "Couldn't run the model", ja: "モデルを実行できませんでした", zh: "无法运行模型" }
    thinking_note(least: u32, most: u32) {
        ko: format!("까다로운 지시를 더 잘 따릅니다. 세 문장을 고치는 데 보통 {least}~{most}초 걸립니다"),
        en: format!("Follows tricky instructions better. Editing three sentences usually takes {least} to {most} s"),
        ja: format!("難しい指示にもよく従います。3つの文を直すのに通常{least}~{most}秒かかります"),
        zh: format!("能更好地遵循复杂的指示。修改三句话通常需要{least}~{most}秒"),
    }

    // 파일
    no_npu_file {
        ko: "이 기기용 파일이 없어 CPU로 실행합니다",
        en: "No file for this device, so the model runs on the CPU",
        ja: "この端末用のファイルがないため、CPUで実行します",
        zh: "没有适用于本机的文件，将在 CPU 上运行",
    }
    part_name { ko: "받다 만 파일", en: "Unfinished download", ja: "ダウンロード途中のファイル", zh: "未下载完的文件" }
    part_note {
        ko: "지우면 다음에 처음부터 받습니다",
        en: "If you delete it, the next download starts over",
        ja: "削除すると、次は最初からダウンロードします",
        zh: "删除后，下次将从头下载",
    }
    packed_name { ko: "빨리 열기 위한 파일", en: "File for faster loading", ja: "すばやく開くためのファイル", zh: "用于快速加载的文件" }
    packed_note {
        ko: "지워도 다음에 모델을 열 때 다시 만들어집니다. 저장 공간이 모자랄 때만 지우세요",
        en: "It's made again the next time the model loads. Delete it only if you're low on storage",
        ja: "削除しても、次にモデルを開くときに作り直されます。空き容量が足りないときだけ削除してください",
        zh: "删除后，下次加载模型时会重新生成。仅在存储空间不足时删除",
    }
    delete_file(own: &str, again: &str) {
        ko: format!("파일 {own}를 기기에서 지웁니다. 다시 쓰려면 {again}를 새로 받아야 합니다."),
        en: format!("This deletes {own} from this device. To use the model again, you'll need to download {again}."),
        ja: format!("端末から{own}のファイルを削除します。もう一度使うには{again}のダウンロードが必要です。"),
        zh: format!("将从本机删除 {own} 的文件。再次使用时需要重新下载 {again}。"),
    }
    /// [`delete_file`]에 이어 적는 문장. `other`는 encoder를 함께 쓰는 모델이다.
    encoder_stays(other: &str) {
        ko: format!("NPU용 encoder는 {other}도 쓰므로 남깁니다."),
        en: format!("The NPU encoder stays because {other} uses it too."),
        ja: format!("NPU用encoderは{other}も使うため残します。"),
        zh: format!("NPU 用 encoder 也被 {other} 使用，因此会保留。"),
    }
    delete_file_and_encoder(own: &str, encoder: &str, again: &str) {
        ko: format!("파일 {own}와 NPU용 encoder {encoder}를 기기에서 지웁니다. 다시 쓰려면 {again}를 새로 받아야 합니다."),
        en: format!(
            "This deletes {own} and the {encoder} NPU encoder from this device. To use the model again, you'll need to download {again}."
        ),
        ja: format!("端末から{own}のファイルと{encoder}のNPU用encoderを削除します。もう一度使うには{again}のダウンロードが必要です。"),
        zh: format!("将从本机删除 {own} 的文件和 {encoder} 的 NPU 用 encoder。再次使用时需要重新下载 {again}。"),
    }
    delete_encoder(size: &str) {
        ko: format!("파일 {size}를 지웁니다."),
        en: format!("This deletes the {size} file."),
        ja: format!("{size}のファイルを削除します。"),
        zh: format!("将删除 {size} 的文件。"),
    }
    encoder_again(size: &str) {
        ko: format!("다시 쓰려면 {size}를 새로 받아야 합니다."),
        en: format!("To use it again, you'll need to download {size}."),
        ja: format!("もう一度使うには{size}のダウンロードが必要です。"),
        zh: format!("再次使用时需要重新下载 {size}。"),
    }
    encoder_from_pc {
        ko: "다시 쓰려면 PC에서 변환해 넣어야 합니다.",
        en: "To use it again, you'll need to convert it on a PC and copy it here.",
        ja: "もう一度使うには、PCで変換して入れる必要があります。",
        zh: "再次使用时需要在电脑上转换后放入。",
    }
    /// `others`는 쉼표로 이은 모델의 이름이다.
    also_on_cpu(others: &str) {
        ko: format!("함께 CPU로 바뀌는 모델: {others}."),
        en: format!("These models will also move to the CPU: {others}."),
        ja: format!("一緒にCPUに切り替わるモデル: {others}。"),
        zh: format!("以下模型也会改用 CPU：{others}。"),
    }
    encoder_unused(size: &str) {
        ko: format!("NPU를 쓰지 않아 CPU로 실행합니다. 용량 {size}"),
        en: format!("The NPU isn't in use, so the model runs on the CPU. Size {size}"),
        ja: format!("NPUを使わないため、CPUで実行します。サイズ {size}"),
        zh: format!("未使用 NPU，将在 CPU 上运行。大小 {size}"),
    }
    encoder_failed(size: &str) {
        ko: format!("검증에 실패해 CPU로 실행합니다. 용량 {size}"),
        en: format!("The check failed, so the model runs on the CPU. Size {size}"),
        ja: format!("検証に失敗したため、CPUで実行します。サイズ {size}"),
        zh: format!("验证失败，将在 CPU 上运行。大小 {size}"),
    }
    encoder_used(size: &str) {
        ko: format!("NPU로 실행합니다. 용량 {size}"),
        en: format!("Runs on the NPU. Size {size}"),
        ja: format!("NPUで実行します。サイズ {size}"),
        zh: format!("在 NPU 上运行。大小 {size}"),
    }
    room_to_shrink(room: &str, small: &str) {
        ko: format!("저장 공간 {room}를 더 비우면 이 모델이 {small}로 줄고 여는 시간도 짧아집니다"),
        en: format!("Free up {room} more to shrink this model to {small} and load it faster"),
        ja: format!("空き容量をあと{room}増やすと、このモデルが{small}に小さくなり、読み込みも速くなります"),
        zh: format!("再腾出 {room} 存储空间，此模型可缩小到 {small}，加载也会更快"),
    }
    room_to_hurry(room: &str) {
        ko: format!("저장 공간 {room}를 더 비우면 이 모델을 여는 시간이 짧아집니다"),
        en: format!("Free up {room} more to load this model faster"),
        ja: format!("空き容量をあと{room}増やすと、このモデルの読み込みが速くなります"),
        zh: format!("再腾出 {room} 存储空间，此模型的加载会更快"),
    }

    // NPU의 결과를 기준과 견준 까닭
    result_differs(head: &str) {
        ko: format!("결과가 기준과 다름: \"{head}\""),
        en: format!("Result doesn't match the reference: \"{head}\""),
        ja: format!("結果が基準と異なる: \"{head}\""),
        zh: format!("结果与基准不同：\"{head}\""),
    }
    later_result_differs(number: usize, head: &str) {
        ko: format!("{number}번째 전사 결과가 기준과 다름: \"{head}\""),
        en: format!("Transcription {number} doesn't match the reference: \"{head}\""),
        ja: format!("{number}番目の文字起こしが基準と異なる: \"{head}\""),
        zh: format!("第{number}个转写结果与基准不同：\"{head}\""),
    }

    // 라이선스와 출처
    apache_terms {
        ko: "상업적으로도 쓸 수 있습니다. 다시 배포할 때는 라이선스와 저작권 표시를 함께 넣어야 합니다.",
        en: "Commercial use is allowed. If you redistribute it, include the license and copyright notice.",
        ja: "商用利用もできます。再配布するときは、ライセンスと著作権表示を含める必要があります。",
        zh: "可用于商业用途。重新分发时必须附上许可证和版权声明。",
    }
    revenue_terms {
        ko: "연 매출이 1천만 달러 이상인 회사는 상업적으로 쓸 수 없습니다.",
        en: "Companies with annual revenue of $10 million or more can't use it commercially.",
        ja: "年間売上が1,000万ドル以上の企業は商用利用できません。",
        zh: "年收入达到或超过1000万美元的公司不得用于商业用途。",
    }
    lexicon_credit {
        ko: "자판의 낱말 목록은 국립국어원 \"현대 국어 사용 빈도 조사\"(2002, 공공누리 제1유형)와 AOSP LatinIME의 영어 낱말 목록(Copyright 2008 The Android Open Source Project, Apache License 2.0)을 고쳐 만들었습니다",
        en: "The keyboard's word lists are adapted from the National Institute of Korean Language's \"Survey of Modern Korean Usage Frequency\" (2002, KOGL Type 1) and the AOSP LatinIME English word list (Copyright 2008 The Android Open Source Project, Apache License 2.0)",
        ja: "キーボードの単語リストは、韓国国立国語院の「現代国語使用頻度調査」(2002、KOGL第1類型)とAOSP LatinIMEの英語単語リスト(Copyright 2008 The Android Open Source Project, Apache License 2.0)を加工して作成しました",
        zh: "键盘的词汇表改编自韩国国立国语院的“现代国语使用频率调查”(2002，KOGL 第1类型)和 AOSP LatinIME 的英语词汇表(Copyright 2008 The Android Open Source Project, Apache License 2.0)",
    }

    // 듣던 글을 버리기
    discard_title { ko: "받아쓴 글을 버릴까요?", en: "Discard this text?", ja: "文字起こしした文章を破棄しますか？", zh: "要放弃转写的文字吗？" }
    discard_new_title {
        ko: "이번에 말한 글을 버릴까요?",
        en: "Discard what you just said?",
        ja: "今回話した文章を破棄しますか？",
        zh: "要放弃刚才说的内容吗？",
    }
    discard_new_note {
        ko: "이어서 말하기 전의 글은 남습니다.",
        en: "The text from before you resumed stays.",
        ja: "続けて話す前の文章は残ります。",
        zh: "继续说话之前的文字会保留。",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::every_value_is_written;

    #[test]
    fn every_value_is_written_in_every_language() {
        every_value_is_written(&[
            (&["4", "9"], || thinking_note(4, 9)),
            (&["1 GB", "2 GB"], || delete_file("1 GB", "2 GB")),
            (&["Nano"], || encoder_stays("Nano")),
            (&["1 GB", "2 GB", "3 GB"], || delete_file_and_encoder("1 GB", "2 GB", "3 GB")),
            (&["1 GB"], || delete_encoder("1 GB")),
            (&["1 GB"], || encoder_again("1 GB")),
            (&["Nano, Turbo"], || also_on_cpu("Nano, Turbo")),
            (&["1 GB"], || encoder_unused("1 GB")),
            (&["1 GB"], || encoder_failed("1 GB")),
            (&["1 GB"], || encoder_used("1 GB")),
            (&["1 GB", "2 GB"], || room_to_shrink("1 GB", "2 GB")),
            (&["1 GB"], || room_to_hurry("1 GB")),
            (&["head"], || result_differs("head")),
            (&["3", "head"], || later_result_differs(3, "head")),
        ]);
    }
}
