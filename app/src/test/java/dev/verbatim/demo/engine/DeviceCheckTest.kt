package dev.verbatim.demo.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DeviceCheckTest {

    @Test
    fun `spacing and punctuation do not count`() {
        // 모델마다 띄어쓰기와 마침표가 다르다.
        assertEquals(1f, DeviceCheck.similarity("에어로 스미스는 투어 콘서트에 남아있는 공연들을 취소했다.", DeviceCheck.REFERENCE), 0f)
    }

    @Test
    fun `a small spelling difference still passes`() {
        val similarity = DeviceCheck.similarity("에어로스미스는 투어 콘서트에 남아 있는 공연을 취소했다", DeviceCheck.REFERENCE)
        assertTrue("similarity=$similarity", similarity >= DeviceCheck.PASS_SIMILARITY && similarity < 1f)
    }

    @Test
    fun `garbage from a broken GPU fails`() {
        // Galaxy S25의 Vulkan이 낸 결과
        assertTrue(DeviceCheck.similarity("=== === === === === === === ===", DeviceCheck.REFERENCE) < DeviceCheck.PASS_SIMILARITY)
        assertTrue(DeviceCheck.similarity("", DeviceCheck.REFERENCE) < DeviceCheck.PASS_SIMILARITY)
    }

    @Test
    fun `a repeated phrase fails`() {
        val repeated = "에어로스미스는 ".repeat(12)
        assertTrue(DeviceCheck.similarity(repeated, DeviceCheck.REFERENCE) < DeviceCheck.PASS_SIMILARITY)
    }

    @Test
    fun `rtf is wall time over audio length`() {
        assertEquals(0.5f, DeviceCheck(passed = true, reason = "", audioMs = 5400, wallMs = 2700).rtf, 1e-6f)
        assertEquals(0f, DeviceCheck(passed = false, reason = "x", audioMs = 0, wallMs = 0).rtf, 0f)
    }
}
