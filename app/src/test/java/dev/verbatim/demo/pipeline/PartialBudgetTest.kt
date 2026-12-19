package dev.verbatim.demo.pipeline

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PartialBudgetTest {

    private fun fits(fixedCost: Boolean, lastAudioMs: Long, lastWallMs: Long, audioMs: Long) =
        AsrWorker.partialFits(fixedCost, lastAudioMs, lastWallMs, audioMs)

    @Test
    fun `before any measurement only a model whose cost follows the audio length runs`() {
        assertTrue(fits(fixedCost = false, lastAudioMs = 0, lastWallMs = 0, audioMs = 1000))
        assertFalse(fits(fixedCost = true, lastAudioMs = 0, lastWallMs = 0, audioMs = 1000))
    }

    @Test
    fun `a fast model keeps its partial results at any length`() {
        // Galaxy S25, Cohere Transcribe 2 Q8_0, CPU 8스레드: RTF 약 0.15
        for (audioMs in listOf(800L, 3000L, 10_000L, 28_000L)) {
            assertTrue("audio=$audioMs", fits(fixedCost = false, lastAudioMs = 5000, lastWallMs = 750, audioMs = audioMs))
        }
    }

    @Test
    fun `a slow model skips them`() {
        // RTF 2.2: 깨진 GPU 결과가 나오던 상태
        assertFalse(fits(fixedCost = false, lastAudioMs = 3300, lastWallMs = 7300, audioMs = 2000))
    }

    @Test
    fun `a fixed-cost model skips short audio and keeps long audio`() {
        // Whisper large-v3-turbo, CPU: 음성 길이와 무관하게 약 6초
        assertFalse(fits(fixedCost = true, lastAudioMs = 2400, lastWallMs = 6000, audioMs = 3000))
        assertTrue(fits(fixedCost = true, lastAudioMs = 2400, lastWallMs = 6000, audioMs = 12_000))
        // 같은 모델이 0.5초에 끝나는 장치에서는 짧은 음성에도 중간 결과를 낸다.
        assertTrue(fits(fixedCost = true, lastAudioMs = 2400, lastWallMs = 500, audioMs = 1000))
    }

    @Test
    fun `a fixed-cost model seeded with the GPU check time runs from the first segment`() {
        // GPU 결과 검증: 음성 5.4초를 0.5초에 전사
        assertTrue(fits(fixedCost = true, lastAudioMs = 5400, lastWallMs = 500, audioMs = 800))
        // 검증이 3초 걸린 장치에서는 음성이 6초를 넘은 뒤부터 낸다.
        assertFalse(fits(fixedCost = true, lastAudioMs = 5400, lastWallMs = 3000, audioMs = 4000))
        assertTrue(fits(fixedCost = true, lastAudioMs = 5400, lastWallMs = 3000, audioMs = 6000))
    }
}
