package dev.verbatim.demo.vad

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VadSegmenterTest {

    private val config = VadConfig()
    private val frame = config.frameSamples.toLong()
    private val events = ArrayList<VadEvent>()
    private val segmenter = VadSegmenter(config) { events += it }

    private fun feed(prob: Float, frames: Int) = repeat(frames) { segmenter.accept(prob) }

    private fun frames(ms: Int): Int = (config.msToSamples(ms) / frame).toInt()

    @Test
    fun `speech between silences becomes one segment with padding`() {
        feed(0f, 10)
        feed(0.9f, 30)
        feed(0f, 30)

        assertEquals(2, events.size)
        val start = events[0] as VadEvent.SpeechStart
        val end = events[1] as VadEvent.SpeechEnd
        val onset = 10 * frame
        val speechEnd = 40 * frame
        assertEquals(onset - config.msToSamples(config.preRollMs), start.startSample)
        assertEquals(start.startSample, end.startSample)
        assertEquals(speechEnd + config.msToSamples(config.postRollMs), end.endSample)
        assertFalse(end.forced)
        assertFalse(segmenter.inSpeech)
    }

    @Test
    fun `pre-roll is clamped to the start of the stream`() {
        feed(0.9f, 30)
        assertEquals(0L, (events[0] as VadEvent.SpeechStart).startSample)
    }

    @Test
    fun `segment closes only after min silence`() {
        feed(0.9f, 30)
        val needed = Math.ceil(config.msToSamples(config.minSilenceMs).toDouble() / frame).toInt()
        feed(0f, needed - 1)
        assertTrue(segmenter.inSpeech)
        feed(0f, 1)
        assertFalse(segmenter.inSpeech)
    }

    @Test
    fun `short blip is discarded`() {
        feed(0f, 10)
        feed(0.9f, 3)
        feed(0f, 40)

        assertEquals(2, events.size)
        assertTrue(events[0] is VadEvent.SpeechStart)
        assertTrue(events[1] is VadEvent.SpeechDiscard)
        assertEquals(events[0].segmentId, events[1].segmentId)
    }

    @Test
    fun `pause shorter than min silence does not split`() {
        feed(0.9f, 30)
        feed(0f, frames(config.minSilenceMs) - 2)
        feed(0.9f, 30)
        feed(0f, 40)

        assertEquals(1, events.count { it is VadEvent.SpeechEnd })
        val end = events.last() as VadEvent.SpeechEnd
        assertEquals(0L, end.startSample)
    }

    @Test
    fun `probability between the two thresholds keeps the segment open`() {
        feed(0.9f, 30)
        // negThreshold 이상이면 침묵으로 세지 않는다.
        feed(0.4f, 100)
        assertTrue(segmenter.inSpeech)
        assertEquals(1, events.size)
    }

    @Test
    fun `probability between the two thresholds does not start a segment`() {
        feed(0.4f, 100)
        assertTrue(events.isEmpty())
    }

    @Test
    fun `continuous speech is split at max length without gaps`() {
        val total = frames(70_000)
        feed(0.9f, total)
        segmenter.flush()

        val ends = events.filterIsInstance<VadEvent.SpeechEnd>()
        assertEquals(3, ends.size)
        val max = config.msToSamples(config.maxSpeechMs)
        // 최대 길이를 넘긴 첫 프레임의 끝에서 나뉜다.
        val firstEnd = Math.ceil(max.toDouble() / frame).toLong() * frame
        assertEquals(0L, ends[0].startSample)
        assertEquals(firstEnd, ends[0].endSample)
        assertTrue(ends[0].forced)
        // 다음 구간은 앞 구간이 끝난 자리에서 바로 시작한다.
        assertEquals(ends[0].endSample, ends[1].startSample)
        assertEquals(ends[1].endSample, ends[2].startSample)
        assertEquals(total * frame, ends[2].endSample)
        assertFalse(ends[2].forced)
        for (end in ends) assertTrue(end.endSample - end.startSample < max + frame)
    }

    @Test
    fun `pause that is too short right after soft max does not split`() {
        feed(0.9f, frames(config.softMaxSpeechMs) + 10)
        feed(0f, frames(config.minSilenceMs) / 2)
        assertTrue(segmenter.inSpeech)
    }

    @Test
    fun `long segment closes on a short pause near max length`() {
        feed(0.9f, frames(config.maxSpeechMs) - frames(1_000))
        // 최대 길이 1초 전에는 평소의 절반보다 짧은 침묵으로도 닫힌다.
        feed(0f, frames(config.minSilenceMs) / 2)

        assertFalse(segmenter.inSpeech)
        val end = events.last() as VadEvent.SpeechEnd
        assertFalse(end.forced)
        assertTrue(end.endSample - end.startSample < config.msToSamples(config.maxSpeechMs))
    }

    @Test
    fun `flush closes the open segment at the given position`() {
        feed(0f, 5)
        feed(0.9f, 20)
        val total = 25 * frame + 100
        segmenter.flush(total)

        val end = events.last() as VadEvent.SpeechEnd
        assertEquals(total, end.endSample)
        assertFalse(segmenter.inSpeech)
    }

    @Test
    fun `flush without speech emits nothing`() {
        feed(0f, 50)
        segmenter.flush()
        assertTrue(events.isEmpty())
    }

    @Test
    fun `segments never overlap`() {
        // 뒤 구간의 pre-roll이 앞 구간의 끝을 넘어가지 않아야 한다.
        feed(0.9f, 30)
        feed(0f, frames(config.minSilenceMs) + 1)
        feed(0.9f, 30)
        feed(0f, 40)

        val ends = events.filterIsInstance<VadEvent.SpeechEnd>()
        assertEquals(2, ends.size)
        assertTrue(ends[1].startSample >= ends[0].endSample)
        assertEquals(listOf(0, 1), ends.map { it.segmentId })
    }

    @Test
    fun `reset starts counting from zero again`() {
        feed(0.9f, 30)
        segmenter.reset()
        assertFalse(segmenter.inSpeech)
        assertEquals(0L, segmenter.processedSamples)
    }
}
