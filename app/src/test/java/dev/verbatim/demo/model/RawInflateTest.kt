package dev.verbatim.demo.model

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.security.MessageDigest
import java.util.zip.Deflater
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class RawInflateTest {

    /** 압축이 잘 되는 부분과 안 되는 부분이 섞인 데이터. 버퍼 크기(64 KiB)보다 크다. */
    private val plain = ByteArray(300_000) { i -> if (i % 1000 < 500) (i / 1000).toByte() else (i * 31 + i / 7).toByte() }

    private fun deflateRaw(data: ByteArray): ByteArray {
        val deflater = Deflater(Deflater.DEFAULT_COMPRESSION, true)
        deflater.setInput(data)
        deflater.finish()
        val out = ByteArrayOutputStream()
        val buf = ByteArray(8192)
        while (!deflater.finished()) out.write(buf, 0, deflater.deflate(buf))
        deflater.end()
        return out.toByteArray()
    }

    private fun sha256(data: ByteArray) = MessageDigest.getInstance("SHA-256").digest(data).joinToString("") { "%02x".format(it) }

    @Test
    fun `inflates data and returns its hash`() {
        val out = ByteArrayOutputStream()
        val hash = inflateRaw(ByteArrayInputStream(deflateRaw(plain)), out, plain.size.toLong())
        assertArrayEquals(plain, out.toByteArray())
        assertEquals(sha256(plain), hash)
    }

    /** 앱은 zip 전체가 아니라 항목의 압축된 범위만 받는다. 그 범위가 [inflateRaw]의 입력과 같은 형식인지 확인한다. */
    @Test
    fun `inflates the compressed range of a zip entry`() {
        val zip = ByteArrayOutputStream().also { bytes ->
            ZipOutputStream(bytes).use { z ->
                z.putNextEntry(ZipEntry("encoder.bin"))
                z.write(plain)
                z.closeEntry()
            }
        }.toByteArray()
        // local file header: 고정 길이 30바이트 뒤에 파일 이름과 extra field가 온다.
        val nameLength = (zip[26].toInt() and 0xff) or ((zip[27].toInt() and 0xff) shl 8)
        val extraLength = (zip[28].toInt() and 0xff) or ((zip[29].toInt() and 0xff) shl 8)
        val start = 30 + nameLength + extraLength
        val compressed = deflateRaw(plain)
        val range = zip.copyOfRange(start, start + compressed.size)

        val out = ByteArrayOutputStream()
        inflateRaw(ByteArrayInputStream(range), out, plain.size.toLong())
        assertArrayEquals(plain, out.toByteArray())
    }

    @Test
    fun `rejects truncated data`() {
        val compressed = deflateRaw(plain)
        val truncated = compressed.copyOf(compressed.size / 2)
        assertThrows(IOException::class.java) {
            inflateRaw(ByteArrayInputStream(truncated), ByteArrayOutputStream(), plain.size.toLong())
        }
    }

    @Test
    fun `rejects data that is not deflate`() {
        val garbage = ByteArray(4096) { 0xff.toByte() }
        assertThrows(IOException::class.java) { inflateRaw(ByteArrayInputStream(garbage), ByteArrayOutputStream(), 1L shl 20) }
    }

    @Test
    fun `stops when the output is larger than expected`() {
        assertThrows(IOException::class.java) {
            inflateRaw(ByteArrayInputStream(deflateRaw(plain)), ByteArrayOutputStream(), plain.size - 1L)
        }
    }
}
