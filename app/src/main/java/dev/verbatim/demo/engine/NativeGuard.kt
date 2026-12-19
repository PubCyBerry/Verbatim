package dev.verbatim.demo.engine

import android.content.Context
import androidx.core.content.edit

/**
 * GPU 드라이버 코드를 실행하는 호출의 앞뒤를 저장소에 기록한다.
 *
 * 드라이버 안에서 프로세스가 죽으면 예외로 잡을 수 없고, 같은 설정으로 다시 시작하면 또 죽는다.
 * 호출 전에 [enter]로 단계를 적고 끝나면 [exit]로 지우면, 다음 실행에서 [takeUnfinished]로
 * 지난 실행이 어느 단계에서 끝났는지 알 수 있다.
 */
class NativeGuard(context: Context) {

    private val prefs = context.getSharedPreferences("native_guard", Context.MODE_PRIVATE)

    /** GPU 장치를 확인하던 중 앱이 종료된 적이 있어 GPU 백엔드를 등록하지 않는 상태. */
    var gpuBlocked: Boolean
        get() = prefs.getBoolean(KEY_BLOCKED, false)
        set(value) = prefs.edit(commit = true) { putBoolean(KEY_BLOCKED, value) }

    /** 지난 실행이 끝내지 못한 단계([PROBE], [LOAD], [RUN]). 읽으면서 지운다. 정상적으로 끝났으면 null. */
    fun takeUnfinished(): String? {
        val phase = prefs.getString(KEY_PHASE, null) ?: return null
        prefs.edit(commit = true) { remove(KEY_PHASE) }
        return phase
    }

    /** 프로세스가 바로 죽어도 남도록 동기 방식(commit)으로 쓴다. */
    fun enter(phase: String) = prefs.edit(commit = true) { putString(KEY_PHASE, phase) }

    fun exit() = prefs.edit(commit = true) { remove(KEY_PHASE) }

    companion object {
        /** GPU 백엔드를 등록하고 장치 목록을 읽는 단계. */
        const val PROBE = "probe"
        /** 모델을 GPU에 올리는 단계. */
        const val LOAD = "load"
        /** GPU에서 첫 전사를 실행하는 단계. */
        const val RUN = "run"

        private const val KEY_PHASE = "phase"
        private const val KEY_BLOCKED = "gpu_blocked"
    }
}
