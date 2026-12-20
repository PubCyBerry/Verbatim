package dev.verbatim.demo.audio

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Build
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Random

const val SAMPLE_RATE = 16_000

/** 입력 조각 하나. */
class AudioChunk(
    /** 16 kHz mono float 샘플. */
    val samples: FloatArray,
    /** 스테레오로 받은 입력이면 mono로 합치기 전 왼쪽, 오른쪽 채널의 peak. mono 입력이면 null. */
    val channelPeaks: FloatArray? = null,
)

/** 16 kHz mono float 샘플을 조각 단위로 내보내는 입력. */
fun interface AudioSource {
    fun chunks(): Flow<AudioChunk>
}

/**
 * 마이크 입력. 호출 전에 RECORD_AUDIO 권한이 있어야 한다.
 *
 * @param stereo true면 마이크 두 개로 녹음해 [StereoDownmix]로 합친다.
 * @param onNotice 녹음은 되지만 사용자에게 알릴 일이 있을 때 호출된다.
 */
class MicSource(
    private val stereo: Boolean = false,
    private val onNotice: (String) -> Unit = {},
    private val chunkSamples: Int = 512,
) : AudioSource {

    @SuppressLint("MissingPermission")
    override fun chunks(): Flow<AudioChunk> = flow {
        val channels = if (stereo) 2 else 1
        val channelMask = if (stereo) AudioFormat.CHANNEL_IN_STEREO else AudioFormat.CHANNEL_IN_MONO
        val minBytes = AudioRecord.getMinBufferSize(SAMPLE_RATE, channelMask, AudioFormat.ENCODING_PCM_FLOAT)
        if (minBytes <= 0) {
            throw IOException(
                if (stereo) "이 기기는 16 kHz 스테레오 녹음을 지원하지 않습니다" else "이 기기는 16 kHz float 녹음을 지원하지 않습니다",
            )
        }
        // 추론이 CPU를 점유해 읽기가 밀려도 샘플이 유실되지 않도록 2초 분량을 잡는다.
        val bufferBytes = maxOf(minBytes, SAMPLE_RATE * Float.SIZE_BYTES * 2 * channels)
        val record = AudioRecord(
            MediaRecorder.AudioSource.VOICE_RECOGNITION,
            SAMPLE_RATE,
            channelMask,
            AudioFormat.ENCODING_PCM_FLOAT,
            bufferBytes,
        )
        if (record.state != AudioRecord.STATE_INITIALIZED) {
            record.release()
            throw IOException("마이크를 열 수 없습니다")
        }
        try {
            record.startRecording()
            if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                throw IOException("녹음을 시작할 수 없습니다. 다른 앱이 마이크를 사용 중일 수 있습니다")
            }
            if (stereo) reportDeviceChannels(record)
            val downmix = if (stereo) StereoDownmix() else null
            val buf = FloatArray(chunkSamples * channels)
            while (true) {
                currentCoroutineContext().ensureActive()
                val n = record.read(buf, 0, buf.size, AudioRecord.READ_BLOCKING)
                if (n < 0) throw IOException("마이크 읽기 오류 ($n)")
                if (n == 0) continue
                if (downmix == null) {
                    emit(AudioChunk(buf.copyOf(n)))
                } else {
                    val mono = downmix.process(buf, n / 2)
                    emit(AudioChunk(mono, floatArrayOf(downmix.peakLeft, downmix.peakRight)))
                }
            }
        } finally {
            runCatching { record.stop() }
            record.release()
        }
    }.flowOn(Dispatchers.IO)

    /** 스테레오를 요청해도 기기가 마이크 하나로 녹음해 두 채널에 복사해 주는 경우가 있다. 그때 알린다. */
    private fun reportDeviceChannels(record: AudioRecord) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
        val deviceChannels = record.activeRecordingConfiguration?.format?.channelCount ?: return
        Log.i(TAG, "stereo capture: device records $deviceChannels channel(s)")
        if (deviceChannels < 2) onNotice("이 기기는 마이크 하나로 녹음해 두 채널에 같은 소리를 넣습니다")
    }

    private companion object {
        const val TAG = "Verbatim"
    }
}

/**
 * assets의 WAV 파일을 마이크처럼 흘려보내는 입력.
 *
 * @param realtime true면 실제 시간에 맞춰 조각을 내보내 마이크 입력과 같은 조건으로 만든다.
 * @param gainDb 음성 크기를 바꾸는 값. 작게 말한 상황을 시험할 때 음수를 준다.
 * @param noiseDb 이 크기(RMS, dBFS)의 백색 잡음을 더한다. 마이크의 바닥 잡음을 흉내 낸다. null이면 더하지 않는다.
 * @param stereoDelay null이 아니면 스테레오 입력을 흉내 낸다. 한 채널을 이 샘플 수만큼 늦추고 작게 만들어
 *   [StereoDownmix]로 합친다. 양수면 오른쪽 채널, 음수면 왼쪽 채널이 늦다.
 */
class WavAssetSource(
    private val context: Context,
    private val assetName: String,
    private val realtime: Boolean,
    /** null이 아니면 asset 대신 이 파일을 읽는다. 자동 시험에서 APK에 없는 음성을 넣을 때 쓴다. */
    private val file: File? = null,
    private val gainDb: Float = 0f,
    private val noiseDb: Float? = null,
    private val stereoDelay: Int? = null,
    private val chunkSamples: Int = 512,
) : AudioSource {

    override fun chunks(): Flow<AudioChunk> = flow {
        val pcm = decodeWav(file?.readBytes() ?: context.assets.open(assetName).use { it.readBytes() })
        // 마지막 발화가 VAD에서 닫히도록 끝에 침묵 1초를 덧붙인다.
        val total = pcm.size + SAMPLE_RATE
        val audio = pcm.copyOf(total)
        if (gainDb != 0f) {
            val gain = AudioLevel.fromDb(gainDb)
            for (i in pcm.indices) audio[i] *= gain
        }
        if (noiseDb != null) {
            val sigma = AudioLevel.fromDb(noiseDb)
            val random = Random(0)
            for (i in audio.indices) audio[i] = (audio[i] + random.nextGaussian().toFloat() * sigma).coerceIn(-1f, 1f)
        }
        val downmix = if (stereoDelay != null) StereoDownmix() else null
        val leftDelay = if (stereoDelay != null && stereoDelay < 0) -stereoDelay else 0
        val rightDelay = if (stereoDelay != null && stereoDelay > 0) stereoDelay else 0
        fun channel(index: Int, delay: Int): Float = when {
            index < delay -> 0f
            delay > 0 -> audio[index - delay] * FAR_MIC_GAIN
            else -> audio[index]
        }

        val chunkMs = chunkSamples * 1000L / SAMPLE_RATE
        var pos = 0
        val startNs = System.nanoTime()
        var emitted = 0L
        while (pos < audio.size) {
            val n = minOf(chunkSamples, audio.size - pos)
            if (downmix == null) {
                emit(AudioChunk(audio.copyOfRange(pos, pos + n)))
            } else {
                val interleaved = FloatArray(n * 2) { i ->
                    if (i % 2 == 0) channel(pos + i / 2, leftDelay) else channel(pos + i / 2, rightDelay)
                }
                val mono = downmix.process(interleaved, n)
                emit(AudioChunk(mono, floatArrayOf(downmix.peakLeft, downmix.peakRight)))
            }
            pos += n
            emitted++
            if (realtime) {
                val dueMs = emitted * chunkMs
                val elapsedMs = (System.nanoTime() - startNs) / 1_000_000
                if (dueMs > elapsedMs) delay(dueMs - elapsedMs)
            }
        }
    }.flowOn(Dispatchers.IO)

    private companion object {
        /** 흉내 내는 스테레오 입력에서 입에서 먼 쪽 마이크의 크기. */
        const val FAR_MIC_GAIN = 0.7f
    }
}

/** 16 kHz PCM 16-bit WAV를 mono float 샘플로 푼다. 다채널은 평균해서 mono로 만든다. */
fun decodeWav(bytes: ByteArray): FloatArray {
    val buf = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
    if (bytes.size < 12 || tag(buf, 0) != "RIFF" || tag(buf, 8) != "WAVE") throw IOException("WAV 파일이 아닙니다")

    var channels = 0
    var sampleRate = 0
    var bits = 0
    var format = 0
    var pos = 12
    while (pos + 8 <= bytes.size) {
        val id = tag(buf, pos)
        val len = buf.getInt(pos + 4)
        val body = pos + 8
        if (len < 0 || body > bytes.size) break
        when (id) {
            "fmt " -> {
                format = buf.getShort(body).toInt() and 0xFFFF
                channels = buf.getShort(body + 2).toInt()
                sampleRate = buf.getInt(body + 4)
                bits = buf.getShort(body + 14).toInt()
            }
            "data" -> {
                if (format != 1 || bits != 16) throw IOException("PCM 16-bit WAV만 지원합니다 (format=$format, bits=$bits)")
                if (sampleRate != SAMPLE_RATE) throw IOException("16 kHz WAV만 지원합니다 (입력 $sampleRate Hz)")
                if (channels < 1) throw IOException("채널 정보가 없습니다")
                val dataLen = minOf(len, bytes.size - body)
                val frames = dataLen / (2 * channels)
                val out = FloatArray(frames)
                var p = body
                for (i in 0 until frames) {
                    var acc = 0
                    repeat(channels) {
                        acc += buf.getShort(p)
                        p += 2
                    }
                    out[i] = acc / (32768f * channels)
                }
                return out
            }
        }
        pos = body + len + (len and 1)
    }
    throw IOException("WAV data chunk를 찾지 못했습니다")
}

private fun tag(buf: ByteBuffer, pos: Int): String =
    String(byteArrayOf(buf.get(pos), buf.get(pos + 1), buf.get(pos + 2), buf.get(pos + 3)), Charsets.US_ASCII)
