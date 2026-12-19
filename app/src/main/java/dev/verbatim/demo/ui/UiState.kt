package dev.verbatim.demo.ui

import dev.verbatim.demo.model.ModelSpec

enum class SegmentState {
    /** VAD가 구간을 열었고 아직 말하는 중. */
    LISTENING,
    /** VAD가 구간을 닫았고 전사를 기다리거나 전사하는 중. */
    QUEUED,
    DONE,
    /** 전사 결과가 비어 있음. */
    EMPTY,
    FAILED,
}

data class SegmentUi(
    val id: Int,
    val state: SegmentState,
    val text: String = "",
    val audioMs: Long = 0,
    val wallMs: Long = 0,
    val note: String? = null,
) {
    val pending: Boolean get() = state == SegmentState.LISTENING || state == SegmentState.QUEUED
    val rtf: Float get() = if (audioMs > 0) wallMs.toFloat() / audioMs else 0f
}

sealed interface EngineUi {
    /** 기기에 받은 모델이 없음. */
    data object NoModel : EngineUi
    data class Loading(val title: String) : EngineUi
    data class Ready(
        val spec: ModelSpec,
        /** 런타임이 보고한 모델 구조, 이름, 연산 장치. */
        val description: String,
        val loadMs: Long,
        val threads: Int,
        /** clean과 verbatim 모드를 고를 수 있는 모델인지 여부. */
        val supportsStyle: Boolean,
    ) : EngineUi
    data class Failed(val message: String) : EngineUi
}

data class TransferUi(
    val doneBytes: Long,
    val totalBytes: Long,
    val bytesPerSec: Long,
    val verifying: Boolean,
)

data class ModelUi(
    val spec: ModelSpec,
    val installed: Boolean,
    /** 받다 만 파일의 크기. */
    val partialBytes: Long,
    val transfer: TransferUi? = null,
)

/**
 * 입력 크기 표시에 쓰는 값. 오디오 조각(32 ms)마다 새로 만든다.
 *
 * @param levels 최근 조각들의 입력 크기. 오래된 것부터 차례로 0(조용함)에서 1(최대) 사이 값.
 * @param speech [levels]의 각 조각이 VAD가 음성으로 본 구간에 속했는지 여부.
 */
class MeterUi(
    val prob: Float = 0f,
    val inSpeech: Boolean = false,
    /** 증폭하기 전 입력의 peak (dBFS). */
    val inputDb: Float = MIN_DB,
    /** 자동 증폭이 적용한 증폭량 (dB). */
    val gainDb: Float = 0f,
    val levels: FloatArray = FloatArray(0),
    val speech: BooleanArray = BooleanArray(0),
) {
    companion object {
        /** 막대 높이 0에 해당하는 입력 크기. */
        const val MIN_DB = -70f

        /** 화면에 남기는 조각 수. 조각 하나가 32 ms이므로 약 3.8초. */
        const val HISTORY = 120

        fun normalize(db: Float): Float = ((db - MIN_DB) / -MIN_DB).coerceIn(0f, 1f)
    }
}

data class UiState(
    val settings: Settings,
    val engine: EngineUi = EngineUi.NoModel,
    val models: List<ModelUi> = emptyList(),
    val modelsDir: String = "",
    val recording: Boolean = false,
    /** 재생 중인 샘플 이름. 마이크 입력이면 null. */
    val sampleTitle: String? = null,
    val transcript: String = "",
    val segments: List<SegmentUi> = emptyList(),
    /** 전사를 기다리거나 전사 중인 구간 수. */
    val pendingFinals: Int = 0,
    val totalAudioMs: Long = 0,
    val totalWallMs: Long = 0,
    /** 앱 프로세스가 지금 쓰는 메모리(RSS). 모델을 열거나 구간을 전사한 뒤에 다시 잰다. */
    val memoryBytes: Long = 0,
    val message: String? = null,
) {
    val ready: Boolean get() = engine is EngineUi.Ready
    val transferring: Boolean get() = models.any { it.transfer != null }
}

/** APK에 들어 있는 시험용 음성. FLEURS test split (CC BY 4.0). */
data class Sample(val key: String, val title: String, val asset: String, val language: String)

object Samples {
    val all: List<Sample> = listOf(
        Sample("ko-10s", "한국어 10초", "samples/ko_10s.wav", "ko"),
        Sample("ko-26s", "한국어 26초", "samples/ko_26s.wav", "ko"),
        Sample("en-26s", "English 26초", "samples/en_26s.wav", "en"),
    )

    fun byKey(key: String): Sample? = all.firstOrNull { it.key == key }
}
