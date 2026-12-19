package dev.verbatim.demo.text

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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
    fun `new line and paragraph are inserted without surrounding spaces`() {
        val t = TranscriptBuilder()
        t.appendText("첫 줄")
        t.newLine()
        t.appendText("둘째 줄")
        t.newParagraph()
        t.appendText("새 문단")
        assertEquals("첫 줄\n둘째 줄\n\n새 문단", t.text())
    }

    @Test
    fun `line break before any text is ignored`() {
        val t = TranscriptBuilder()
        t.newLine()
        t.newParagraph()
        t.appendText("본문")
        assertEquals("본문", t.text())
    }

    @Test
    fun `delete last removes the last sentence and trailing breaks`() {
        val t = TranscriptBuilder()
        t.appendText("하나")
        t.appendText("둘")
        t.newLine()
        t.deleteLast()
        assertEquals("하나", t.text())
        t.deleteLast()
        t.deleteLast()
        assertEquals("", t.text())
    }

    @Test
    fun `whole-segment phrases are parsed as commands`() {
        assertEquals(VoiceCommand.NEW_LINE, VoiceCommands.parse("줄바꿈."))
        assertEquals(VoiceCommand.NEW_LINE, VoiceCommands.parse("줄 바꿈"))
        assertEquals(VoiceCommand.NEW_LINE, VoiceCommands.parse("New line."))
        assertEquals(VoiceCommand.NEW_PARAGRAPH, VoiceCommands.parse("새 문단"))
        assertEquals(VoiceCommand.NEW_PARAGRAPH, VoiceCommands.parse("new paragraph"))
        assertEquals(VoiceCommand.DELETE_LAST, VoiceCommands.parse("방금 거 지워."))
        assertEquals(VoiceCommand.DELETE_LAST, VoiceCommands.parse("Scratch that!"))
    }

    @Test
    fun `phrases inside a sentence are not commands`() {
        assertNull(VoiceCommands.parse("여기서 줄바꿈을 하면 됩니다."))
        assertNull(VoiceCommands.parse("새 문단은 어떻게 시작하나요"))
        assertNull(VoiceCommands.parse(""))
    }
}
