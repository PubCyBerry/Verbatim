package dev.verbatim.demo.text

import dev.verbatim.demo.engine.SpeakerTurn
import dev.verbatim.demo.text.SpeakerRuns.Word
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SpeakerRunsTest {

    @Test
    fun `no turns give no runs`() {
        assertTrue(SpeakerRuns.split("안녕하세요.", emptyList(), emptyList()).isEmpty())
        assertNull(SpeakerRuns.dominant(emptyList()))
    }

    @Test
    fun `the speaker who talked longest is dominant`() {
        val turns = listOf(SpeakerTurn(1, 0, 900), SpeakerTurn(2, 1000, 1800), SpeakerTurn(2, 2000, 2400))
        assertEquals(2, SpeakerRuns.dominant(turns))
    }

    @Test
    fun `equal talk time goes to the earlier speaker`() {
        val turns = listOf(SpeakerTurn(2, 0, 1000), SpeakerTurn(1, 1000, 2000))
        assertEquals(2, SpeakerRuns.dominant(turns))
    }

    @Test
    fun `without word timestamps the whole text goes to the dominant speaker`() {
        val turns = listOf(SpeakerTurn(1, 0, 500), SpeakerTurn(2, 600, 3000))
        assertEquals(listOf(SpeakerRun(2, "네, 알겠습니다.")), SpeakerRuns.split("네, 알겠습니다.", emptyList(), turns))
    }

    @Test
    fun `text is split where the speaker changes and keeps its punctuation`() {
        val text = "회의는 세 시에 합니다. 네, 알겠습니다."
        val words = listOf(
            Word("회의는", 100, 500), Word("세", 520, 700), Word("시에", 700, 1000), Word("합니다.", 1000, 1500),
            Word("네,", 1900, 2100), Word("알겠습니다.", 2150, 2900),
        )
        val turns = listOf(SpeakerTurn(1, 50, 1550), SpeakerTurn(2, 1850, 3000))
        assertEquals(
            listOf(SpeakerRun(1, "회의는 세 시에 합니다."), SpeakerRun(2, "네, 알겠습니다.")),
            SpeakerRuns.split(text, words, turns),
        )
    }

    @Test
    fun `a word takes the speaker it overlaps most`() {
        val words = listOf(Word("하나", 0, 400), Word("둘", 400, 1000), Word("셋", 1000, 1500))
        // 둘째 단어는 1번과 200 ms, 2번과 400 ms 겹친다.
        val turns = listOf(SpeakerTurn(1, 0, 600), SpeakerTurn(2, 600, 1500))
        assertEquals(listOf(SpeakerRun(1, "하나"), SpeakerRun(2, "둘 셋")), SpeakerRuns.split("하나 둘 셋", words, turns))
    }

    @Test
    fun `a word outside every turn follows the nearest turn or the previous word`() {
        val words = listOf(Word("가", 0, 300), Word("나", 400, 600), Word("다", 2000, 2300), Word("라", 3000, 3400))
        // "나"는 1번의 끝에서 100 ms 떨어져 있고, "다"는 어느 발화와도 멀다.
        val turns = listOf(SpeakerTurn(1, 0, 300), SpeakerTurn(2, 2900, 3500))
        assertEquals(listOf(SpeakerRun(1, "가 나 다"), SpeakerRun(2, "라")), SpeakerRuns.split("가 나 다 라", words, turns))
    }

    @Test
    fun `leading words with no speaker follow the first known one`() {
        val words = listOf(Word("음", 0, 100), Word("네", 1000, 1400))
        val turns = listOf(SpeakerTurn(3, 900, 1500))
        assertEquals(listOf(SpeakerRun(3, "음 네")), SpeakerRuns.split("음 네", words, turns))
    }

    @Test
    fun `words that are not in the text are joined with spaces`() {
        val words = listOf(Word("hello", 0, 400), Word("world", 500, 900), Word("again", 1200, 1600))
        val turns = listOf(SpeakerTurn(1, 0, 1000), SpeakerTurn(2, 1100, 1700))
        // 글은 대문자로 시작하지만 단어는 소문자라 첫 단어의 위치를 찾지 못한다.
        assertEquals(
            listOf(SpeakerRun(1, "hello world"), SpeakerRun(2, "again")),
            SpeakerRuns.split("Hello world again", words, turns),
        )
    }

    @Test
    fun `text without spaces between words is kept as written`() {
        val words = listOf(Word("今日は", 0, 500), Word("晴れ", 500, 900), Word("です", 900, 1300), Word("はい", 1600, 1900))
        val turns = listOf(SpeakerTurn(1, 0, 1350), SpeakerTurn(2, 1500, 2000))
        assertEquals(
            listOf(SpeakerRun(1, "今日は晴れです。"), SpeakerRun(2, "はい。")),
            SpeakerRuns.split("今日は晴れです。はい。", words, turns),
        )
    }
}
