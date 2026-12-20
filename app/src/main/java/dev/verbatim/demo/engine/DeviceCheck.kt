package dev.verbatim.demo.engine

import android.content.Context
import androidx.core.content.edit

/**
 * GPU 장치나 NPU가 어떤 모델을 올바르게 실행하는지 확인한 결과.
 *
 * 드라이버에 따라 연산 결과가 틀리거나 실행 도중 오류가 날 수 있다. 그런 장치에서는 전사 결과가
 * 깨진 글로 나오므로, 모델을 그 장치로 연 직후 내용을 아는 음성을 전사해 보고 기준 글과 비교한다.
 */
data class DeviceCheck(
    val passed: Boolean,
    /** 실패한 이유. 통과했으면 빈 문자열. */
    val reason: String,
    /** 확인에 쓴 음성의 길이와 그 음성을 전사하는 데 걸린 시간. 실행하지 못했으면 0. */
    val audioMs: Long,
    val wallMs: Long,
) {
    val rtf: Float get() = if (audioMs > 0) wallMs.toFloat() / audioMs else 0f

    companion object {
        /** 확인에 쓰는 음성(assets의 한국어 10초 샘플에서 말소리가 있는 부분)의 내용. */
        const val REFERENCE = "에어로스미스는 투어 콘서트에 남아 있는 공연들을 취소했다"

        /** 기준 글과 이만큼 이상 같으면 통과. 모델마다 띄어쓰기와 표기가 조금씩 달라서 1로 두지 않는다. */
        const val PASS_SIMILARITY = 0.8f

        /** 확인에 쓰는 구간. 샘플의 앞뒤 침묵을 뺀다. */
        const val CLIP_START_MS = 2000
        const val CLIP_END_MS = 7400

        /** [asr]로 [pcm]을 전사하고 기준 글과 비교한다. [pcm]은 [REFERENCE]를 말한 음성이어야 한다. */
        fun run(asr: AsrEngine, pcm: FloatArray): DeviceCheck {
            val result = asr.transcribe(pcm, pcm.size, language = "ko", clean = true)
            val similarity = similarity(result.text, REFERENCE)
            return when {
                !result.usable -> DeviceCheck(false, "실행 오류 (${AsrEngine.statusString(result.status)})", result.audioMs, result.wallMs)
                similarity < PASS_SIMILARITY ->
                    DeviceCheck(false, "결과가 기준과 다름: \"${result.text.take(40)}\"", result.audioMs, result.wallMs)
                else -> DeviceCheck(true, "", result.audioMs, result.wallMs)
            }
        }

        /** 글자와 숫자만 남겨 비교한 유사도. 같으면 1, 전혀 다르면 0. */
        fun similarity(a: String, b: String): Float {
            val x = a.filter(Char::isLetterOrDigit)
            val y = b.filter(Char::isLetterOrDigit)
            val longest = maxOf(x.length, y.length)
            if (longest == 0) return 1f
            return 1f - editDistance(x, y).toFloat() / longest
        }

        private fun editDistance(x: String, y: String): Int {
            var previous = IntArray(y.length + 1) { it }
            var current = IntArray(y.length + 1)
            for (i in 1..x.length) {
                current[0] = i
                for (j in 1..y.length) {
                    val substitution = previous[j - 1] + if (x[i - 1] == y[j - 1]) 0 else 1
                    current[j] = minOf(substitution, previous[j] + 1, current[j - 1] + 1)
                }
                previous = current.also { current = previous }
            }
            return previous[y.length]
        }
    }
}

/** [DeviceCheck]를 기기에 저장한다. 같은 모델과 장치는 앱 버전이 바뀔 때까지 다시 확인하지 않는다. */
class DeviceCheckStore(context: Context, private val appVersion: Int) {

    private val prefs = context.getSharedPreferences("device_check", Context.MODE_PRIVATE)

    fun get(modelId: String, device: ComputeDevice): DeviceCheck? {
        val fields = prefs.getString(key(modelId, device), null)?.split('\t') ?: return null
        if (fields.size < 4) return null
        return DeviceCheck(
            passed = fields[0] == PASSED,
            reason = fields[3],
            audioMs = fields[1].toLongOrNull() ?: 0,
            wallMs = fields[2].toLongOrNull() ?: 0,
        )
    }

    /** 프로세스가 바로 죽어도 남도록 동기 방식(commit)으로 쓴다. */
    fun put(modelId: String, device: ComputeDevice, check: DeviceCheck) = prefs.edit(commit = true) {
        val reason = check.reason.replace('\t', ' ').replace('\n', ' ')
        putString(key(modelId, device), listOf(if (check.passed) PASSED else FAILED, check.audioMs, check.wallMs, reason).joinToString("\t"))
    }

    /** [deviceId]는 [ComputeDevice.id]. 장치 목록을 읽기 전에 지난 실행의 결과를 적을 때 쓴다. */
    fun putFailure(modelId: String, deviceId: String, reason: String) = prefs.edit(commit = true) {
        putString("$appVersion|$modelId|$deviceId", listOf(FAILED, 0, 0, reason).joinToString("\t"))
    }

    fun remove(modelId: String, device: ComputeDevice) = prefs.edit { remove(key(modelId, device)) }

    private fun key(modelId: String, device: ComputeDevice) = "$appVersion|$modelId|${device.id}"

    private companion object {
        const val PASSED = "ok"
        const val FAILED = "fail"
    }
}
