package dev.verbatim.demo.model

/** 내려받을 수 있는 GGUF 모델 하나. */
data class ModelSpec(
    val id: String,
    val title: String,
    val note: String,
    val fileName: String,
    val url: String,
    val sizeBytes: Long,
    val sha256: String,
)

/**
 * transcribe.cpp용 Cohere Transcribe 2 GGUF 목록.
 * 출처: https://huggingface.co/handy-computer (Apache-2.0, CohereLabs/cohere-transcribe-2.0 변환본)
 */
object ModelCatalog {

    private const val REPO_2B = "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/main"
    private const val REPO_NANO = "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/main"

    val Q8_0 = ModelSpec(
        id = "2b-q8_0",
        title = "Cohere Transcribe 2 Q8_0",
        note = "2B 모델, 2.35 GB. ARM CPU에서 가장 빨라 Galaxy S25에 권장",
        fileName = "cohere-transcribe-2.0-Q8_0.gguf",
        url = "$REPO_2B/cohere-transcribe-2.0-Q8_0.gguf",
        sizeBytes = 2_352_361_856,
        sha256 = "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",
    )

    val Q4_K_M = ModelSpec(
        id = "2b-q4_k_m",
        title = "Cohere Transcribe 2 Q4_K_M",
        note = "2B 모델, 1.40 GB. 저장 공간과 메모리가 적게 들지만 ARM CPU에서는 Q8_0보다 느림",
        fileName = "cohere-transcribe-2.0-Q4_K_M.gguf",
        url = "$REPO_2B/cohere-transcribe-2.0-Q4_K_M.gguf",
        sizeBytes = 1_404_711_296,
        sha256 = "27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890",
    )

    val NANO_Q8_0 = ModelSpec(
        id = "nano-q8_0",
        title = "Cohere Transcribe 2 Nano Q8_0",
        note = "450M 모델, 528 MB. 2B 모델과 속도와 정확도를 비교하는 용도",
        fileName = "cohere-transcribe-2.0-nano-Q8_0.gguf",
        url = "$REPO_NANO/cohere-transcribe-2.0-nano-Q8_0.gguf",
        sizeBytes = 527_797_280,
        sha256 = "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
    )

    val all: List<ModelSpec> = listOf(Q8_0, Q4_K_M, NANO_Q8_0)
    val default: ModelSpec = Q8_0

    fun byId(id: String?): ModelSpec? = all.firstOrNull { it.id == id }
}

/** Cohere Transcribe 2가 지원하는 언어. code가 null이면 자동 감지. */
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
