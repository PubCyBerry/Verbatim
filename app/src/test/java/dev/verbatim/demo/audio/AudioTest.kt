package dev.verbatim.demo.audio

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder

class AudioTest {

    private fun ramp(from: Int, n: Int) = FloatArray(n) { (from + it).toFloat() }

    @Test
    fun `buffer reads by absolute position`() {
        val b = AudioBuffer(initialCapacity = 4)
        b.append(ramp(0, 10))
        b.append(ramp(10, 10))
        assertEquals(20L, b.endSample)
        assertArrayEquals(ramp(5, 10), b.copyRange(5, 15), 0f)
    }

    @Test
    fun `dropped samples keep later positions stable`() {
        val b = AudioBuffer(initialCapacity = 4)
        b.append(ramp(0, 20))
        b.dropBefore(8)
        assertEquals(8L, b.startSample)
        assertEquals(20L, b.endSample)
        assertArrayEquals(ramp(10, 5), b.copyRange(10, 15), 0f)
        b.append(ramp(20, 5))
        assertArrayEquals(ramp(18, 7), b.copyRange(18, 25), 0f)
    }

    @Test
    fun `range outside the buffer is clipped`() {
        val b = AudioBuffer()
        b.append(ramp(0, 10))
        b.dropBefore(4)
        assertArrayEquals(ramp(4, 6), b.copyRange(0, 100), 0f)
        assertEquals(0, b.copyRange(50, 60).size)
        b.dropBefore(1000)
        assertEquals(10L, b.startSample)
        assertEquals(0, b.copyRange(0, 100).size)
    }

    private fun wav(sampleRate: Int, channels: Int, bits: Int, samples: ShortArray, extraChunk: Boolean = false): ByteArray {
        val dataLen = samples.size * 2
        val extra = if (extraChunk) 8 + 3 + 1 else 0
        val buf = ByteBuffer.allocate(44 + extra + dataLen).order(ByteOrder.LITTLE_ENDIAN)
        buf.put("RIFF".toByteArray()).putInt(36 + extra + dataLen).put("WAVE".toByteArray())
        buf.put("fmt ".toByteArray()).putInt(16).putShort(1).putShort(channels.toShort())
        buf.putInt(sampleRate).putInt(sampleRate * channels * bits / 8)
        buf.putShort((channels * bits / 8).toShort()).putShort(bits.toShort())
        if (extraChunk) {
            // 길이가 홀수인 chunk 뒤에는 padding 1바이트가 온다.
            buf.put("LIST".toByteArray()).putInt(3).put(byteArrayOf(1, 2, 3, 0))
        }
        buf.put("data".toByteArray()).putInt(dataLen)
        samples.forEach { buf.putShort(it) }
        return buf.array()
    }

    @Test
    fun `mono wav is decoded to floats`() {
        val pcm = decodeWav(wav(16_000, 1, 16, shortArrayOf(0, 16384, -16384, 32767, -32768)))
        assertArrayEquals(floatArrayOf(0f, 0.5f, -0.5f, 32767 / 32768f, -1f), pcm, 1e-6f)
    }

    @Test
    fun `stereo wav is averaged to mono`() {
        val pcm = decodeWav(wav(16_000, 2, 16, shortArrayOf(16384, 0, -16384, -16384)))
        assertArrayEquals(floatArrayOf(0.25f, -0.5f), pcm, 1e-6f)
    }

    @Test
    fun `chunks before data are skipped`() {
        val pcm = decodeWav(wav(16_000, 1, 16, shortArrayOf(16384, -16384), extraChunk = true))
        assertArrayEquals(floatArrayOf(0.5f, -0.5f), pcm, 1e-6f)
    }

    @Test
    fun `other sample rates are rejected`() {
        assertThrows(IOException::class.java) { decodeWav(wav(44_100, 1, 16, shortArrayOf(0, 0))) }
    }

    @Test
    fun `non wav data is rejected`() {
        assertThrows(IOException::class.java) { decodeWav(ByteArray(64)) }
    }
}
