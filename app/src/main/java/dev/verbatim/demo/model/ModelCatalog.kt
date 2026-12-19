package dev.verbatim.demo.model

/** 내려받을 수 있는 모델 파일 하나. */
data class ModelSpec(
    val id: String,
    /** 모델 이름. 양자화 수준은 [quant]에 따로 둔다. */
    val name: String,
    /** 파라미터 수. */
    val params: Long,
    /** 양자화 수준. */
    val quant: String,
    /** 파일 포맷. */
    val format: String,
    val fileName: String,
    val url: String,
    val sizeBytes: Long,
    val sha256: String,
    /**
     * 모델을 열고 내장 샘플(한국어 26초)을 전사하는 동안 앱 프로세스가 쓴 메모리의 최댓값(peak RSS).
     * Android 15 x86_64 에뮬레이터에서 잰 값이다.
     */
    val memoryBytes: Long,
    /** 원본 모델의 모델 카드. */
    val cardUrl: String,
    /** 단어마다 발화 시각을 직접 내는 모델인지 여부. 아닌 모델은 [ModelCatalog.ALIGNER]로 단어 시각을 구한다. */
    val wordTimestamps: Boolean = false,
    /**
     * 음성 길이와 무관하게 전사 한 번에 같은 시간을 쓰는 모델인지 여부.
     * Whisper는 음성을 30초 길이로 채워 encoder에 넣으므로 2초짜리 음성도 30초짜리와 같은 시간이 걸린다.
     */
    val fixedCost: Boolean = false,
) {
    val title: String get() = "$name $quant"
}

/**
 * transcribe.cpp로 실행할 수 있는 GGUF 모델 목록.
 * 파일 출처: https://huggingface.co/handy-computer (각 원본 모델의 변환본)
 */
object ModelCatalog {

    private const val HF = "https://huggingface.co"
    private const val GGUF = "GGUF"
    private const val MIB = 1_048_576L

    private fun file(repo: String, name: String) = "$HF/handy-computer/$repo/resolve/main/$name"

    val Q8_0 = ModelSpec(
        id = "2b-q8_0",
        name = "Cohere Transcribe 2",
        params = 2_147_302_279,
        quant = "Q8_0",
        format = GGUF,
        fileName = "cohere-transcribe-2.0-Q8_0.gguf",
        url = file("cohere-transcribe-2.0-gguf", "cohere-transcribe-2.0-Q8_0.gguf"),
        sizeBytes = 2_352_361_856,
        sha256 = "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",
        memoryBytes = 2502 * MIB,
        cardUrl = "$HF/CohereLabs/cohere-transcribe-2.0",
        wordTimestamps = true,
    )

    val Q4_K_M = ModelSpec(
        id = "2b-q4_k_m",
        name = "Cohere Transcribe 2",
        params = 2_147_302_279,
        quant = "Q4_K_M",
        format = GGUF,
        fileName = "cohere-transcribe-2.0-Q4_K_M.gguf",
        url = file("cohere-transcribe-2.0-gguf", "cohere-transcribe-2.0-Q4_K_M.gguf"),
        sizeBytes = 1_404_711_296,
        sha256 = "27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890",
        memoryBytes = 1596 * MIB,
        cardUrl = "$HF/CohereLabs/cohere-transcribe-2.0",
        wordTimestamps = true,
    )

    val NANO_Q8_0 = ModelSpec(
        id = "nano-q8_0",
        name = "Cohere Transcribe 2 Nano",
        params = 456_018_823,
        quant = "Q8_0",
        format = GGUF,
        fileName = "cohere-transcribe-2.0-nano-Q8_0.gguf",
        url = file("cohere-transcribe-2.0-nano-gguf", "cohere-transcribe-2.0-nano-Q8_0.gguf"),
        sizeBytes = 527_797_280,
        sha256 = "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
        memoryBytes = 772 * MIB,
        cardUrl = "$HF/CohereLabs/cohere-transcribe-2.0-nano",
        wordTimestamps = true,
    )

    val QWEN3_ASR_1_7B = ModelSpec(
        id = "qwen3-asr-1.7b-q8_0",
        name = "Qwen3-ASR 1.7B",
        params = 2_038_078_608,
        quant = "Q8_0",
        format = GGUF,
        fileName = "Qwen3-ASR-1.7B-Q8_0.gguf",
        url = file("Qwen3-ASR-1.7B-gguf", "Qwen3-ASR-1.7B-Q8_0.gguf"),
        sizeBytes = 2_185_030_624,
        sha256 = "9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7",
        memoryBytes = 2819 * MIB,
        cardUrl = "$HF/Qwen/Qwen3-ASR-1.7B",
    )

    val QWEN3_ASR_1_7B_Q4_K_M = ModelSpec(
        id = "qwen3-asr-1.7b-q4_k_m",
        name = "Qwen3-ASR 1.7B",
        params = 2_038_078_608,
        quant = "Q4_K_M",
        format = GGUF,
        fileName = "Qwen3-ASR-1.7B-Q4_K_M.gguf",
        url = file("Qwen3-ASR-1.7B-gguf", "Qwen3-ASR-1.7B-Q4_K_M.gguf"),
        sizeBytes = 1_319_830_496,
        sha256 = "b7afe3674f653fa84f712ed2440353c6e7cf7f93697fef76b05a26538b24844e",
        memoryBytes = 2027 * MIB,
        cardUrl = "$HF/Qwen/Qwen3-ASR-1.7B",
    )

    val QWEN3_ASR_0_6B = ModelSpec(
        id = "qwen3-asr-0.6b-q8_0",
        name = "Qwen3-ASR 0.6B",
        params = 782_452_240,
        quant = "Q8_0",
        format = GGUF,
        fileName = "Qwen3-ASR-0.6B-Q8_0.gguf",
        url = file("Qwen3-ASR-0.6B-gguf", "Qwen3-ASR-0.6B-Q8_0.gguf"),
        sizeBytes = 850_423_456,
        sha256 = "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8",
        memoryBytes = 1543 * MIB,
        cardUrl = "$HF/Qwen/Qwen3-ASR-0.6B",
    )

    val WHISPER_LARGE_V3_TURBO = ModelSpec(
        id = "whisper-large-v3-turbo-q8_0",
        name = "Whisper large-v3-turbo",
        params = 808_904_208,
        quant = "Q8_0",
        format = GGUF,
        fileName = "whisper-large-v3-turbo-Q8_0.gguf",
        url = file("whisper-large-v3-turbo-gguf", "whisper-large-v3-turbo-Q8_0.gguf"),
        sizeBytes = 886_381_728,
        sha256 = "257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220",
        memoryBytes = 1151 * MIB,
        cardUrl = "$HF/openai/whisper-large-v3-turbo",
        fixedCost = true,
    )

    val all: List<ModelSpec> = listOf(
        Q8_0, Q4_K_M, NANO_Q8_0, QWEN3_ASR_1_7B, QWEN3_ASR_1_7B_Q4_K_M, QWEN3_ASR_0_6B, WHISPER_LARGE_V3_TURBO,
    )
    val default: ModelSpec = Q8_0

    /**
     * 단어 타임스탬프를 직접 내지 못하는 모델의 전사 결과를 음성에 맞춰 정렬하는 모델.
     * Cohere Transcribe 2 계열 가운데 가장 작은 것을 쓴다.
     */
    val ALIGNER: ModelSpec = NANO_Q8_0

    fun byId(id: String?): ModelSpec? = all.firstOrNull { it.id == id }
}

/** 받아쓰기 언어. 목록에 있는 모델이 모두 지원하는 언어만 둔다. code가 null이면 자동 감지. */
data class Language(val code: String?, val label: String)

object Languages {
    val all: List<Language> = listOf(
        Language(null, "자동 감지"),
        Language("ko", "한국어"),
        Language("en", "English"),
        Language("ja", "日本語"),
        Language("zh", "中文"),
        Language("es", "Español"),
        Language("fr", "Français"),
        Language("de", "Deutsch"),
        Language("it", "Italiano"),
        Language("pt", "Português"),
        Language("nl", "Nederlands"),
        Language("pl", "Polski"),
        Language("el", "Ελληνικά"),
        Language("vi", "Tiếng Việt"),
        Language("ar", "العربية"),
    )

    fun byCode(code: String?): Language = all.firstOrNull { it.code == code } ?: all[1]
}
