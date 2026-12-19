package dev.verbatim.demo.text

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TranscriptTest {

    @Test
    fun `segments are joined with a space`() {
        val t = TranscriptBuilder()
        t.appendText(" 안녕하세요. ")
        t.appendText("반갑습니다.")
        assertEquals("안녕하세요. 반갑습니다.", t.text())
    }

    @Test
    fun `chinese and japanese are joined without a space`() {
        val t = TranscriptBuilder()
        t.appendText("今天天气很好。")
        t.appendText("我们去公园吧。")
        assertEquals("今天天气很好。我们去公园吧。", t.text())
    }

    @Test
    fun `blank text is ignored`() {
        val t = TranscriptBuilder()
        t.appendText("   ")
        assertTrue(t.isEmpty)
        assertEquals("", t.text())
    }

    @Test
    fun `clear removes everything`() {
        val t = TranscriptBuilder()
        t.appendText("하나")
        t.appendText("둘")
        t.clear()
        assertTrue(t.isEmpty)
        assertEquals("", t.text())
    }
}
