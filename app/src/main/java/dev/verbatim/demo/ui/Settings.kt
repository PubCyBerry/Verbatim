package dev.verbatim.demo.ui

import android.content.Context
import androidx.core.content.edit
import dev.verbatim.demo.engine.ComputeDevice
import dev.verbatim.demo.model.ModelCatalog
import dev.verbatim.demo.vad.VadConfig

data class Settings(
    val modelId: String = ModelCatalog.default.id,
    /** 언어 코드. null이면 자동 감지. */
    val language: String? = "ko",
    /** true면 clean 모드(간투어와 반복 제거), false면 verbatim 모드. 이 모드를 지원하는 모델에만 적용된다. */
    val clean: Boolean = true,
    /** 말하는 도중에 중간 결과를 보여 줄지 여부. */
    val partials: Boolean = true,
    /** 작은 입력을 자동으로 키울지 여부. */
    val autoGain: Boolean = true,
    /** 마이크 두 개로 녹음해 합칠지 여부. */
    val stereo: Boolean = false,
    /** 확정된 구간에서 단어 타임스탬프도 구할지 여부. */
    val wordTimestamps: Boolean = true,
    /** 확정된 구간에서 누가 말했는지도 구할지 여부. 화자 구분 모델이 기기에 있어야 동작한다. */
    val diarize: Boolean = false,
    /** 모델을 올릴 장치. [ComputeDevice.CPU_ID] 또는 [ComputeDevice.id]. */
    val device: String = ComputeDevice.CPU_ID,
    val threads: Int = defaultThreads(),
    /** VAD의 음성 확률(0~1)이 이 값 이상이면 음성으로 본다. */
    val vadThreshold: Float = DEFAULT_VAD_THRESHOLD,
    /** 이만큼 침묵이 이어지면 구간을 닫는다. */
    val minSilenceMs: Int = 600,
) {
    fun vadConfig(): VadConfig = VadConfig(
        threshold = vadThreshold,
        negThreshold = (vadThreshold - 0.15f).coerceAtLeast(0.05f),
        minSilenceMs = minSilenceMs,
    )

    companion object {
        const val DEFAULT_VAD_THRESHOLD = 0.4f

        val maxThreads: Int get() = Runtime.getRuntime().availableProcessors().coerceAtLeast(1)

        /**
         * 코어 두 개는 오디오 입력과 UI 몫으로 남긴다.
         * Galaxy S25(Snapdragon 8 Elite, 8코어)에서는 6이 된다.
         */
        fun defaultThreads(): Int {
            val cores = maxThreads
            return if (cores <= 4) cores else (cores - 2).coerceAtMost(8)
        }
    }
}

class SettingsStore(context: Context) {

    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    fun load(): Settings {
        val d = Settings()
        var threshold = prefs.getFloat(KEY_VAD_THRESHOLD, d.vadThreshold)
        // 0.1.0의 기본값 0.5가 그대로 저장돼 있으면 새 기본값으로 바꾼다. 직접 고른 다른 값은 그대로 둔다.
        if (prefs.getInt(KEY_VERSION, 1) < 2 && threshold == LEGACY_VAD_THRESHOLD) threshold = d.vadThreshold
        return Settings(
            modelId = prefs.getString(KEY_MODEL, null) ?: d.modelId,
            language = if (prefs.contains(KEY_LANGUAGE)) prefs.getString(KEY_LANGUAGE, null)?.takeIf { it != AUTO } else d.language,
            clean = prefs.getBoolean(KEY_CLEAN, d.clean),
            partials = prefs.getBoolean(KEY_PARTIALS, d.partials),
            autoGain = prefs.getBoolean(KEY_AUTO_GAIN, d.autoGain),
            stereo = prefs.getBoolean(KEY_STEREO, d.stereo),
            wordTimestamps = prefs.getBoolean(KEY_WORD_TIMESTAMPS, d.wordTimestamps),
            diarize = prefs.getBoolean(KEY_DIARIZE, d.diarize),
            device = prefs.getString(KEY_DEVICE, null) ?: d.device,
            threads = prefs.getInt(KEY_THREADS, d.threads).coerceIn(1, Settings.maxThreads),
            vadThreshold = threshold,
            minSilenceMs = prefs.getInt(KEY_MIN_SILENCE, d.minSilenceMs),
        )
    }

    fun save(s: Settings) = prefs.edit {
        putInt(KEY_VERSION, VERSION)
        putString(KEY_MODEL, s.modelId)
        putString(KEY_LANGUAGE, s.language ?: AUTO)
        putBoolean(KEY_CLEAN, s.clean)
        putBoolean(KEY_PARTIALS, s.partials)
        putBoolean(KEY_AUTO_GAIN, s.autoGain)
        putBoolean(KEY_STEREO, s.stereo)
        putBoolean(KEY_WORD_TIMESTAMPS, s.wordTimestamps)
        putBoolean(KEY_DIARIZE, s.diarize)
        putString(KEY_DEVICE, s.device)
        putInt(KEY_THREADS, s.threads)
        putFloat(KEY_VAD_THRESHOLD, s.vadThreshold)
        putInt(KEY_MIN_SILENCE, s.minSilenceMs)
    }

    private companion object {
        const val VERSION = 2
        const val LEGACY_VAD_THRESHOLD = 0.5f
        const val AUTO = "auto"
        const val KEY_VERSION = "version"
        const val KEY_MODEL = "model"
        const val KEY_LANGUAGE = "language"
        const val KEY_CLEAN = "clean"
        const val KEY_PARTIALS = "partials"
        const val KEY_AUTO_GAIN = "auto_gain"
        const val KEY_STEREO = "stereo"
        const val KEY_WORD_TIMESTAMPS = "word_timestamps"
        const val KEY_DIARIZE = "diarize"
        const val KEY_DEVICE = "device"
        const val KEY_THREADS = "threads"
        const val KEY_VAD_THRESHOLD = "vad_threshold"
        const val KEY_MIN_SILENCE = "min_silence_ms"
    }
}
