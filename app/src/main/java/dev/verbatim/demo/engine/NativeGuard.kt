package dev.verbatim.demo.engine

import android.content.Context
import androidx.core.content.edit

/**
 * GPU나 NPU의 드라이버 코드를 실행하는 호출의 앞뒤를 저장소에 기록한다.
 *
 * 드라이버 안에서 프로세스가 죽으면 예외로 잡을 수 없고, 같은 설정으로 다시 시작하면 또 죽는다.
 * 호출 전에 [enter]로 단계를 적고 끝나면 [exit]로 지우면, 다음 실행에서 [takeUnfinished]로
 * 지난 실행이 어느 단계에서 끝났는지 알 수 있다.
 */
class NativeGuard(context: Context) {

    private val prefs = context.getSharedPreferences("native_guard", Context.MODE_PRIVATE)

    /** 지난 실행이 끝내지 못한 단계와 그때 쓰던 모델, 장치. */
    data class Unfinished(val phase: String, val modelId: String?, val deviceId: String?)

    /**
     * 장치를 확인하던 중 앱이 종료된 적이 있어 쓰지 않는 백엔드.
     * [ComputeDevice.VULKAN], [ComputeDevice.OPENCL], [ComputeDevice.NPU]
     */
    var blockedBackends: Set<String>
        get() {
            // 0.3.0은 GPU 전체를 막는 값 하나만 저장했다.
            if (prefs.getBoolean(KEY_BLOCKED_LEGACY, false)) return GPU_BACKENDS
            return prefs.getStringSet(KEY_BLOCKED, emptySet()).orEmpty().toSet()
        }
        set(value) = prefs.edit(commit = true) {
            remove(KEY_BLOCKED_LEGACY)
            putStringSet(KEY_BLOCKED, value)
        }

    /**
     * GPU 장치를 확인하던 중 앱이 종료됐을 때 다음으로 막을 GPU 백엔드를 [blockedBackends]에 더한다.
     * 어느 백엔드에서 종료됐는지는 알 수 없으므로 나중에 추가한 OpenCL부터 막는다.
     *
     * @return 막혀 있는 GPU 백엔드
     */
    fun blockNext(): Set<String> {
        val blocked = blockedBackends
        val next = when {
            ComputeDevice.OPENCL !in blocked -> blocked + ComputeDevice.OPENCL
            else -> blocked + GPU_BACKENDS
        }
        blockedBackends = next
        return next intersect GPU_BACKENDS
    }

    /** NPU를 확인하던 중 앱이 종료됐을 때 NPU를 [blockedBackends]에 더한다. */
    fun blockNpu() {
        blockedBackends = blockedBackends + ComputeDevice.NPU
    }

    /** 지난 실행이 끝내지 못한 단계([PROBE], [PROBE_NPU], [LOAD], [RUN]). 읽으면서 지운다. 정상적으로 끝났으면 null. */
    fun takeUnfinished(): Unfinished? {
        val phase = prefs.getString(KEY_PHASE, null) ?: return null
        val unfinished = Unfinished(phase, prefs.getString(KEY_MODEL, null), prefs.getString(KEY_DEVICE, null))
        exit()
        return unfinished
    }

    /** 프로세스가 바로 죽어도 남도록 동기 방식(commit)으로 쓴다. */
    fun enter(phase: String, modelId: String? = null, deviceId: String? = null) = prefs.edit(commit = true) {
        putString(KEY_PHASE, phase)
        putString(KEY_MODEL, modelId)
        putString(KEY_DEVICE, deviceId)
    }

    fun exit() = prefs.edit(commit = true) {
        remove(KEY_PHASE)
        remove(KEY_MODEL)
        remove(KEY_DEVICE)
    }

    companion object {
        /** GPU 백엔드를 등록하고 장치 목록을 읽는 단계. */
        const val PROBE = "probe"
        /** QNN 라이브러리를 열고 NPU 드라이버에 연결하는 단계. */
        const val PROBE_NPU = "probe_npu"
        /** 모델을 GPU에 올리거나 NPU에서 실행할 encoder를 여는 단계. */
        const val LOAD = "load"
        /** GPU나 NPU로 전사를 실행하는 단계. */
        const val RUN = "run"

        val GPU_BACKENDS: Set<String> = setOf(ComputeDevice.VULKAN, ComputeDevice.OPENCL)

        private const val KEY_PHASE = "phase"
        private const val KEY_MODEL = "model"
        private const val KEY_DEVICE = "device"
        private const val KEY_BLOCKED = "blocked_backends"
        private const val KEY_BLOCKED_LEGACY = "gpu_blocked"
    }
}
