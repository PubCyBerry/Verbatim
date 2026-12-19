package dev.verbatim.demo.ui

import android.content.Context
import androidx.core.content.edit
import dev.verbatim.demo.model.ModelCatalog
import dev.verbatim.demo.vad.VadConfig

data class Settings(
    val modelId: String = ModelCatalog.default.id,
    /** 언어 코드. null이면 자동 감지. */
    val language: String? = "ko",
    /** true면 clean 모드(간투어와 반복 제거), false면 verbatim 모드. */
    val clean: Boolean = true,
    /** 말하는 도중에 중간 결과를 보여 줄지 여부. */
    val partials: Boolean = true,
    /** "줄바꿈" 같은 음성 명령을 편집 동작으로 처리할지 여부. */
    val voiceCommands: Boolean = true,
    val threads: Int = defaultThreads(),
    val vadThreshold: Float = 0.5f,
    /** 이만큼 침묵이 이어지면 구간을 닫는다. */
    val minSilenceMs: Int = 600,
) {
    fun vadConfig(): VadConfig = VadConfig(
        threshold = vadThreshold,
        negThreshold = (vadThreshold - 0.15f).coerceAtLeast(0.05f),
        minSilenceMs = minSilenceMs,
    )

    companion object {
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
        return Settings(
            modelId = prefs.getString(KEY_MODEL, null) ?: d.modelId,
            language = if (prefs.contains(KEY_LANGUAGE)) prefs.getString(KEY_LANGUAGE, null)?.takeIf { it != AUTO } else d.language,
            clean = prefs.getBoolean(KEY_CLEAN, d.clean),
            partials = prefs.getBoolean(KEY_PARTIALS, d.partials),
            voiceCommands = prefs.getBoolean(KEY_COMMANDS, d.voiceCommands),
            threads = prefs.getInt(KEY_THREADS, d.threads).coerceIn(1, Settings.maxThreads),
            vadThreshold = prefs.getFloat(KEY_VAD_THRESHOLD, d.vadThreshold),
            minSilenceMs = prefs.getInt(KEY_MIN_SILENCE, d.minSilenceMs),
        )
    }

    fun save(s: Settings) = prefs.edit {
        putString(KEY_MODEL, s.modelId)
        putString(KEY_LANGUAGE, s.language ?: AUTO)
        putBoolean(KEY_CLEAN, s.clean)
        putBoolean(KEY_PARTIALS, s.partials)
        putBoolean(KEY_COMMANDS, s.voiceCommands)
        putInt(KEY_THREADS, s.threads)
        putFloat(KEY_VAD_THRESHOLD, s.vadThreshold)
        putInt(KEY_MIN_SILENCE, s.minSilenceMs)
    }

    private companion object {
        const val AUTO = "auto"
        const val KEY_MODEL = "model"
        const val KEY_LANGUAGE = "language"
        const val KEY_CLEAN = "clean"
        const val KEY_PARTIALS = "partials"
        const val KEY_COMMANDS = "voice_commands"
        const val KEY_THREADS = "threads"
        const val KEY_VAD_THRESHOLD = "vad_threshold"
        const val KEY_MIN_SILENCE = "min_silence_ms"
    }
}
