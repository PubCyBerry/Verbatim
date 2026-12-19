package dev.verbatim.demo.ui

import dev.verbatim.demo.model.ModelSpec

enum class SegmentState {
    /** VAD가 구간을 열었고 아직 말하는 중. */
    LISTENING,
    /** VAD가 구간을 닫았고 전사를 기다리거나 전사하는 중. */
    QUEUED,
    DONE,
    /** 음성 명령으로 처리됨. */
    COMMAND,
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
    /** 선택한 모델 파일이 기기에 없음. */
    data object NoModel : EngineUi
    data class Loading(val title: String) : EngineUi
    data class Ready(val title: String, val description: String, val loadMs: Long, val threads: Int) : EngineUi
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

data class VadUi(val prob: Float = 0f, val inSpeech: Boolean = false)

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
