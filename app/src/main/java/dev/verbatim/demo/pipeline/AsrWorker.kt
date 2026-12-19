package dev.verbatim.demo.pipeline

import android.util.Log
import dev.verbatim.demo.engine.AsrEngine
import dev.verbatim.demo.engine.AsrResult
import java.util.ArrayDeque
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * 전사 작업을 스레드 하나에서 순서대로 실행한다.
 *
 * 작업은 두 종류다.
 * - final: VAD가 닫은 구간. 들어온 순서대로 빠짐없이 실행한다.
 * - partial: 말하는 중인 구간의 중간 결과. 최신 것 하나만 유지하고, final이 들어오면 실행 중이던 partial을 중단한다.
 */
class AsrWorker(private val asr: AsrEngine, private val listener: Listener) : AutoCloseable {

    interface Listener {
        fun onPartial(segmentId: Int, result: AsrResult)
        fun onFinal(segmentId: Int, result: AsrResult)
        /** 남은 final 개수가 바뀌었다. 최신 값은 [AsrWorker.pendingFinals]에서 읽는다. */
        fun onQueueChanged()
    }

    private class Job(
        val segmentId: Int,
        val pcm: FloatArray,
        val language: String?,
        val clean: Boolean,
        /** 단어 타임스탬프도 구할지 여부. */
        val words: Boolean,
        val isPartial: Boolean,
    )

    private val executor = Executors.newSingleThreadExecutor { Thread(it, "verbatim-asr") }
    private val lock = Any()
    private val finals = ArrayDeque<Job>()
    private var partial: Job? = null
    private var draining = false
    private var running: Job? = null
    private var discardRunning = false
    private var closed = false

    val isIdle: Boolean
        get() = synchronized(lock) { running == null && finals.isEmpty() && partial == null }

    /** 대기 중인 final과 실행 중인 final의 개수. 결과가 [Listener.onFinal]로 전달된 뒤에 줄어든다. */
    val pendingFinals: Int
        get() = synchronized(lock) { finals.size + if (running?.isPartial == false) 1 else 0 }

    fun submitFinal(segmentId: Int, pcm: FloatArray, language: String?, clean: Boolean, words: Boolean) {
        synchronized(lock) {
            if (closed) return
            finals.addLast(Job(segmentId, pcm, language, clean, words, isPartial = false))
            partial = null
            if (running?.isPartial == true) asr.abort(true)
            ensureDrainingLocked()
        }
        listener.onQueueChanged()
    }

    /** final이 없고 엔진이 쉬고 있을 때만 받아들인다. 받아들였으면 true. */
    fun offerPartial(segmentId: Int, pcm: FloatArray, language: String?, clean: Boolean): Boolean {
        synchronized(lock) {
            if (closed || running != null || finals.isNotEmpty()) return false
            // 중간 결과에서는 단어 타임스탬프를 구하지 않는다.
            partial = Job(segmentId, pcm, language, clean, words = false, isPartial = true)
            ensureDrainingLocked()
            return true
        }
    }

    /** 대기 중인 작업을 모두 버리고 실행 중인 작업을 중단한다. 버려진 작업의 결과는 전달하지 않는다. */
    fun cancelAll() {
        synchronized(lock) {
            finals.clear()
            partial = null
            if (running != null) {
                discardRunning = true
                asr.abort(true)
            }
        }
        listener.onQueueChanged()
    }

    private fun ensureDrainingLocked() {
        if (!draining) {
            draining = true
            executor.execute(::drain)
        }
    }

    private fun drain() {
        while (true) {
            val job: Job
            synchronized(lock) {
                val next = finals.pollFirst() ?: partial.also { partial = null }
                if (next == null) {
                    draining = false
                    return
                }
                job = next
                running = next
                discardRunning = false
                // abort 플래그 해제와 running 갱신을 같은 lock 안에서 해야 final이 잘못 중단되지 않는다.
                asr.abort(false)
            }

            val result = try {
                asr.transcribe(job.pcm, job.pcm.size, job.language, job.clean, job.words)
            } catch (t: Throwable) {
                Log.e(TAG, "transcribe failed", t)
                AsrResult("", STATUS_EXCEPTION, job.pcm.size * 1000L / AsrEngine.SAMPLE_RATE, 0, 0f, 0f, 0f)
            }

            val deliver = synchronized(lock) { !discardRunning && !closed }
            if (deliver) {
                if (job.isPartial) {
                    if (result.usable) listener.onPartial(job.segmentId, result)
                } else {
                    listener.onFinal(job.segmentId, result)
                }
            }
            // 결과를 전달한 뒤에 running을 비워야 pendingFinals가 0일 때 모든 결과가 전달된 상태가 된다.
            synchronized(lock) {
                running = null
                discardRunning = false
            }
            if (!job.isPartial) listener.onQueueChanged()
        }
    }

    /** 실행 중인 작업이 끝날 때까지 기다린 뒤 반환한다. 이후에 엔진을 닫아도 안전하다. */
    override fun close() {
        synchronized(lock) {
            closed = true
            finals.clear()
            partial = null
            if (running != null) asr.abort(true)
        }
        executor.shutdown()
        executor.awaitTermination(30, TimeUnit.SECONDS)
    }

    companion object {
        private const val TAG = "Verbatim"

        /** 전사 호출 자체가 예외로 끝났을 때 [AsrResult.status]에 넣는 값. */
        const val STATUS_EXCEPTION = -1
    }
}
