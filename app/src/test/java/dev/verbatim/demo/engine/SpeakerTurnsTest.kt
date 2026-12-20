package dev.verbatim.demo.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SpeakerTurnsTest {

    @Test
    fun `turns come out in order of start`() {
        // 모델은 화자 번호 순서로 낸다.
        val flat = longArrayOf(2600, 4900, 1, 200, 2150, 2, 5000, 5400, 2)
        assertEquals(
            listOf(SpeakerTurn(2, 200, 2150), SpeakerTurn(1, 2600, 4900), SpeakerTurn(2, 5000, 5400)),
            SpeakerTurns.fromSegments(flat),
        )
    }

    @Test
    fun `turns that start together are ordered by speaker`() {
        val flat = longArrayOf(0, 900, 3, 0, 700, 1)
        assertEquals(listOf(SpeakerTurn(1, 0, 700), SpeakerTurn(3, 0, 900)), SpeakerTurns.fromSegments(flat))
    }

    @Test
    fun `a turn shorter than the minimum is dropped`() {
        // 8명 샘플에서 본 값: 3번이 말하는 동안 2번이 30 ms 동안 잡혔다.
        val flat = longArrayOf(5180, 5210, 2, 4720, 10740, 3, 100, 300, 4)
        assertEquals(listOf(SpeakerTurn(4, 100, 300), SpeakerTurn(3, 4720, 10740)), SpeakerTurns.fromSegments(flat))
    }

    @Test
    fun `a segment with only a short turn has no speaker`() {
        assertTrue(SpeakerTurns.fromSegments(longArrayOf(1040, 1060, 2)).isEmpty())
        assertTrue(SpeakerTurns.fromSegments(LongArray(0)).isEmpty())
    }
}
