package dev.verbatim.demo.pipeline

import android.util.Log
import dev.verbatim.demo.engine.DiarEngine
import dev.verbatim.demo.engine.SpeakerTurn
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * 전사가 끝난 구간에서 누가 말했는지 구한다.
 *
 * 화자 구분 모델은 구간마다 한 번 실행한다. 전사와 다른 스레드에서 실행하므로 전사 결과는 화자를 기다리지 않고 먼저 전달된다.
 * 구간은 넣은 순서대로 처리하고, 모델은 앞선 구간의 화자를 기억한다.
 *
 * @param engine 화자 구분 모델. 이 객체가 소유하며 [close]에서 닫는다.
 */
class SpeakerLabeler(private val engine: DiarEngine, private val listener: Listener) : AutoCloseable {

    fun interface Listener {
        /** [turns]가 비어 있으면 화자를 구하지 못한 것이다. [wallMs]는 모델 실행에 걸린 시간. */
        fun onSpeakers(segmentId: Int, turns: List<SpeakerTurn>, wallMs: Long)
    }

    val maxSpeakers: Int = engine.maxSpeakers

    private val executor = Executors.newSingleThreadExecutor { Thread(it, "verbatim-diar") }

    /** [reset]이 호출될 때마다 올라간다. 그 전에 넣은 구간은 모델에 넣지 않는다. */
    private val generation = AtomicInteger()

    fun submit(segmentId: Int, pcm: FloatArray) {
        val submitted = generation.get()
        executor.execute {
            if (submitted != generation.get()) return@execute
            val t0 = System.nanoTime()
            val turns = try {
                engine.label(pcm)
            } catch (t: Throwable) {
                Log.e(TAG, "diarization failed", t)
                emptyList()
            }
            if (submitted == generation.get()) listener.onSpeakers(segmentId, turns, (System.nanoTime() - t0) / 1_000_000)
        }
    }

    /** 기다리는 구간을 버리고 화자 번호를 처음부터 다시 매긴다. 메시지를 모두 지울 때 부른다. */
    fun reset() {
        generation.incrementAndGet()
        executor.execute {
            runCatching { engine.reset() }.onFailure { Log.e(TAG, "diarization reset failed", it) }
        }
    }

    /** 실행 중인 구간이 끝날 때까지 기다린 뒤 모델을 닫는다. */
    override fun close() {
        generation.incrementAndGet()
        executor.shutdown()
        executor.awaitTermination(30, TimeUnit.SECONDS)
        engine.close()
    }

    private companion object {
        const val TAG = "Verbatim"
    }
}
