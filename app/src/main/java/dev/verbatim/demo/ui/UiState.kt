package dev.verbatim.demo.ui

import dev.verbatim.demo.engine.ComputeDevice
import dev.verbatim.demo.engine.DeviceCheck
import dev.verbatim.demo.engine.SpeakerTurn
import dev.verbatim.demo.model.ModelCatalog
import dev.verbatim.demo.model.ModelSpec
import java.io.File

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

/** 단어 하나와 그 단어가 발화된 시각. 시각은 구간의 시작을 0으로 센다. */
data class WordUi(val text: String, val startMs: Long, val endMs: Long)

/** VAD가 나눈 구간 하나. 화면에서는 메시지 하나가 된다. */
data class SegmentUi(
    val id: Int,
    val state: SegmentState,
    val text: String = "",
    val audioMs: Long = 0,
    val wallMs: Long = 0,
    val note: String? = null,
    /** 구간이 열린 시각 (epoch ms). */
    val startedAt: Long = 0,
    /** 단어 타임스탬프. 구하지 않았거나 구하지 못했으면 비어 있다. */
    val words: List<WordUi> = emptyList(),
    /** 정렬 모델이 단어 타임스탬프를 구하는 중. */
    val aligning: Boolean = false,
    /** 이 구간에서 누가 언제 말했는지. 화자 구분을 쓰지 않았거나 구하지 못했으면 비어 있다. */
    val turns: List<SpeakerTurn> = emptyList(),
    /** 화자 구분 모델이 화자를 구하는 중. */
    val labeling: Boolean = false,
    /** 화자 구분 모델을 실행했지만 화자를 정하지 못함. */
    val speakerUnknown: Boolean = false,
) {
    val pending: Boolean get() = state == SegmentState.LISTENING || state == SegmentState.QUEUED
    val rtf: Float get() = if (audioMs > 0) wallMs.toFloat() / audioMs else 0f
}

sealed interface EngineUi {
    /** 기기에 받은 모델이 없음. */
    data object NoModel : EngineUi
    /** @param checking GPU나 NPU가 올바른 결과를 내는지 확인하는 중 */
    data class Loading(val title: String, val checking: Boolean = false) : EngineUi
    data class Ready(
        val spec: ModelSpec,
        /** 런타임이 보고한 모델 구조, 이름, 연산 장치. */
        val description: String,
        /** 모델을 실행하는 백엔드의 이름. "CPU", "Vulkan", "NPU" 등. */
        val backend: String,
        /** GPU나 NPU를 쓰는지 여부. */
        val accelerated: Boolean,
        val loadMs: Long,
        val threads: Int,
        /** clean과 verbatim 모드를 고를 수 있는 모델인지 여부. */
        val supportsStyle: Boolean,
        /** 단어 타임스탬프를 구하는 방법. */
        val words: WordSource,
    ) : EngineUi
    data class Failed(val message: String) : EngineUi
}

/** 지금 연 모델에서 단어 타임스탬프를 구하는 방법. */
enum class WordSource {
    /** 설정에서 꺼 둠. */
    OFF,
    /** 전사 모델이 직접 낸다. */
    MODEL,
    /** 정렬 모델이 전사 결과를 음성에 맞춰 정렬한다. */
    ALIGNER,
    /** 정렬 모델이 필요한데 기기에 없다. */
    ALIGNER_MISSING,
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
    /** encoder를 NPU에서 실행할 수 있는 모델이면 그 파일의 상태. */
    val npu: NpuUi? = null,
)

/** 모델의 encoder를 NPU에서 실행하는 파일의 상태. */
data class NpuUi(
    val installed: Boolean,
    /** 받다 만 압축 파일의 크기. */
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
    /** 스테레오 입력일 때 왼쪽, 오른쪽 채널의 peak (dBFS). mono 입력이면 null. */
    val channelDb: FloatArray? = null,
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
    /** 화자 구분 모델 파일의 상태. */
    val diarizer: ModelUi = ModelUi(ModelCatalog.DIARIZER, installed = false, partialBytes = 0),
    val modelsDir: String = "",
    /** 모델을 실행할 수 있는 GPU 장치와 NPU. */
    val devices: List<ComputeDevice> = emptyList(),
    /** 장치를 확인하던 중 앱이 종료된 적이 있어 쓰지 않는 백엔드. */
    val blockedBackends: Set<String> = emptySet(),
    /** 지금 고른 모델을 각 장치가 올바르게 실행하는지 확인한 결과. key는 [ComputeDevice.id]. */
    val deviceChecks: Map<String, DeviceCheck> = emptyMap(),
    val recording: Boolean = false,
    /** adb로 실행한 성능 측정이 진행 중인지 여부. */
    val benchmarking: Boolean = false,
    /** 재생 중인 샘플 이름. 마이크 입력이면 null. */
    val sampleTitle: String? = null,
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
    val transferring: Boolean get() = models.any { it.transfer != null } || diarizer.transfer != null
}

/** APK에 들어 있는 시험용 음성. FLEURS test split (CC BY 4.0). */
/** @param file null이 아니면 [asset] 대신 읽는 기기의 파일. 자동 시험에서만 쓴다. */
data class Sample(val key: String, val title: String, val asset: String, val language: String, val file: File? = null)

object Samples {
    val all: List<Sample> = listOf(
        Sample("ko-10s", "한국어 10초", "samples/ko_10s.wav", "ko"),
        Sample("ko-26s", "한국어 26초", "samples/ko_26s.wav", "ko"),
        Sample("en-26s", "English 26초", "samples/en_26s.wav", "en"),
    )

    fun byKey(key: String): Sample? = all.firstOrNull { it.key == key }
}
