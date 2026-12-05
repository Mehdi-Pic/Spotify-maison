package com.mediadrop.music.data

import android.content.Context
import android.media.AudioFormat
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.yield
import org.json.JSONObject
import java.io.File
import java.nio.ByteOrder
import kotlin.math.log10
import kotlin.math.pow
import kotlin.math.tan

/**
 * Loudness of each song (LUFS, per song key), measured on the phone and cached, so every song
 * can play at the same level: louder songs are turned down to [TARGET_LUFS].
 */
class Loudness(context: Context, private val scope: CoroutineScope) {
    private val file = File(context.filesDir, "loudness.json")
    private val _values = MutableStateFlow(load())
    /** Song key -> integrated loudness in LUFS (NaN: could not be measured). */
    val values: StateFlow<Map<String, Float>> = _values.asStateFlow()
    private val lock = Mutex()
    private var job: Job? = null
    private var dirty = 0

    /** Volume (0..1) for [track]; null when not measured yet. */
    fun volumeFor(track: Track): Float? {
        val lufs = _values.value[track.key] ?: return null
        if (lufs.isNaN()) return 1f
        val db = (TARGET_LUFS - lufs).coerceAtMost(0f).coerceAtLeast(-18f)
        return 10f.pow(db / 20f)
    }

    /** Measures [track] now (the song about to play), then calls [done] on the main thread. */
    fun measureNow(track: Track, done: () -> Unit) {
        scope.launch {
            measure(track)
            withContext(Dispatchers.Main) { done() }
        }
    }

    /** Measures every song not measured yet, a few at a time, in the background. */
    fun measureLibrary(lib: Library) {
        if (job?.isActive == true) return
        job = scope.launch(Dispatchers.IO) {
            val todo = lib.tracks.values.filter { it.key !in _values.value }
            for (t in todo) {
                if (!isActive) break
                measure(t)
                yield()
            }
            flush()
        }
    }

    private suspend fun measure(track: Track) = withContext(Dispatchers.IO) {
        if (track.key in _values.value) return@withContext
        val lufs = lock.withLock {
            if (track.key in _values.value) return@withContext
            try {
                analyze(track.path, track.durationMs)
            } catch (t: Throwable) {
                Log.w(TAG, "Could not measure ${track.path}: ${t.message}")
                Float.NaN
            }
        }
        _values.value = _values.value + (track.key to lufs)
        if (++dirty >= 10) flush()
    }

    @Synchronized
    private fun flush() {
        dirty = 0
        try {
            val o = JSONObject()
            _values.value.forEach { (k, v) -> o.put(k, if (v.isNaN()) "nan" else v.toString()) }
            file.writeText(o.toString())
        } catch (e: Exception) {
            Log.w(TAG, "Could not save loudness", e)
        }
    }

    private fun load(): Map<String, Float> = try {
        if (!file.exists()) emptyMap() else {
            val o = JSONObject(file.readText())
            o.keys().asSequence().associateWith { o.getString(it).toFloatOrNull() ?: Float.NaN }
        }
    } catch (e: Exception) {
        emptyMap()
    }

    companion object {
        private const val TAG = "Loudness"
        /** Same level as Spotify's "Normal" setting. */
        const val TARGET_LUFS = -14f
        private const val SEGMENT_US = 15_000_000L

        /**
         * Integrated loudness (ITU-R BS.1770: K-weighting, 400 ms blocks, absolute and relative
         * gates) of three 15-second parts of the file, or all of it when it is short.
         */
        fun analyze(path: String, durationMs: Long): Float {
            val ex = MediaExtractor()
            try {
                ex.setDataSource(path)
                val trackIndex = (0 until ex.trackCount).firstOrNull {
                    ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true
                } ?: return Float.NaN
                ex.selectTrack(trackIndex)
                val format = ex.getTrackFormat(trackIndex)
                val durUs = if (format.containsKey(MediaFormat.KEY_DURATION)) format.getLong(MediaFormat.KEY_DURATION)
                else durationMs * 1000
                val starts = if (durUs < 4 * SEGMENT_US) listOf(0L)
                else listOf(0.2, 0.5, 0.75).map { (durUs * it).toLong() }
                val segLen = if (starts.size == 1) Long.MAX_VALUE else SEGMENT_US

                val codec = MediaCodec.createDecoderByType(format.getString(MediaFormat.KEY_MIME)!!)
                codec.configure(format, null, null, 0)
                codec.start()
                val meter = Meter()
                try {
                    for (start in starts) {
                        ex.seekTo(start, MediaExtractor.SEEK_TO_CLOSEST_SYNC)
                        codec.flush()
                        meter.newSegment()
                        decode(ex, codec, start + segLen, meter)
                    }
                } finally {
                    runCatching { codec.stop() }
                    codec.release()
                }
                return meter.loudness()
            } finally {
                ex.release()
            }
        }

        private fun decode(ex: MediaExtractor, codec: MediaCodec, endUs: Long, meter: Meter) {
            val info = MediaCodec.BufferInfo()
            var inputDone = false
            while (true) {
                if (!inputDone) {
                    val inIdx = codec.dequeueInputBuffer(10_000)
                    if (inIdx >= 0) {
                        val buf = codec.getInputBuffer(inIdx)!!
                        val n = ex.readSampleData(buf, 0)
                        if (n < 0 || ex.sampleTime > endUs) {
                            codec.queueInputBuffer(inIdx, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            inputDone = true
                        } else {
                            codec.queueInputBuffer(inIdx, 0, n, ex.sampleTime, 0)
                            ex.advance()
                        }
                    }
                }
                val outIdx = codec.dequeueOutputBuffer(info, 10_000)
                if (outIdx >= 0) {
                    if (info.size > 0) {
                        val out = codec.getOutputBuffer(outIdx)!!
                        out.position(info.offset); out.limit(info.offset + info.size)
                        val fmt = codec.outputFormat
                        val channels = fmt.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                        val rate = fmt.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                        val enc = if (fmt.containsKey(MediaFormat.KEY_PCM_ENCODING)) fmt.getInteger(MediaFormat.KEY_PCM_ENCODING)
                        else AudioFormat.ENCODING_PCM_16BIT
                        meter.feed(out.order(ByteOrder.nativeOrder()), enc, channels, rate)
                    }
                    codec.releaseOutputBuffer(outIdx, false)
                    if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) return
                }
            }
        }
    }

    /** K-weighted mean square in 100 ms steps, gated as BS.1770 says. */
    private class Meter {
        private var rate = 0
        private var channels = 0
        private var f1 = DoubleArray(5); private var f2 = DoubleArray(5)
        private var state = Array(0) { DoubleArray(4) }
        private var sum = 0.0
        private var count = 0
        private var stepLen = 0
        /** Mean square (summed over channels) of each 100 ms step of the current segment. */
        private var steps = ArrayList<Double>()
        private val blocks = ArrayList<Double>()

        fun newSegment() {
            closeSegment()
            state.forEach { it.fill(0.0) }
            sum = 0.0; count = 0
        }

        private fun closeSegment() {
            // 400 ms blocks overlapping by 75 %.
            for (i in 0..steps.size - 4) blocks.add((steps[i] + steps[i + 1] + steps[i + 2] + steps[i + 3]) / 4)
            steps = ArrayList()
        }

        private fun setup(rate: Int, channels: Int) {
            this.rate = rate; this.channels = channels
            stepLen = rate / 10
            state = Array(channels) { DoubleArray(4) }
            var k = tan(Math.PI * 1681.974450955533 / rate)
            val vh = 10.0.pow(3.999843853973347 / 20); val vb = vh.pow(0.4996667741545416)
            var q = 0.7071752369554196
            var a0 = 1 + k / q + k * k
            f1 = doubleArrayOf(
                (vh + vb * k / q + k * k) / a0, 2 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0,
                2 * (k * k - 1) / a0, (1 - k / q + k * k) / a0,
            )
            k = tan(Math.PI * 38.13547087602444 / rate)
            q = 0.5003270373238773
            a0 = 1 + k / q + k * k
            f2 = doubleArrayOf(1.0, -2.0, 1.0, 2 * (k * k - 1) / a0, (1 - k / q + k * k) / a0)
        }

        fun feed(buf: java.nio.ByteBuffer, encoding: Int, ch: Int, sr: Int) {
            if (sr != rate || ch != channels) setup(sr, ch)
            val float = encoding == AudioFormat.ENCODING_PCM_FLOAT
            val frames = buf.remaining() / (ch * if (float) 4 else 2)
            for (i in 0 until frames) {
                var frameSum = 0.0
                for (c in 0 until ch) {
                    val x = if (float) buf.getFloat().toDouble() else buf.getShort() / 32768.0
                    val s = state[c]
                    // Direct form II transposed, two stages.
                    val y1 = f1[0] * x + s[0]
                    s[0] = f1[1] * x - f1[3] * y1 + s[1]
                    s[1] = f1[2] * x - f1[4] * y1
                    val y2 = f2[0] * y1 + s[2]
                    s[2] = f2[1] * y1 - f2[3] * y2 + s[3]
                    s[3] = f2[2] * y1 - f2[4] * y2
                    frameSum += y2 * y2
                }
                sum += frameSum
                if (++count == stepLen) {
                    steps.add(sum / stepLen)
                    sum = 0.0; count = 0
                }
            }
        }

        fun loudness(): Float {
            closeSegment()
            fun lufs(ms: Double) = -0.691 + 10 * log10(ms)
            val abs = blocks.filter { it > 0 && lufs(it) > -70 }
            if (abs.isEmpty()) return Float.NaN
            val relGate = lufs(abs.average()) - 10
            val rel = abs.filter { lufs(it) > relGate }
            return lufs((rel.ifEmpty { abs }).average()).toFloat()
        }
    }
}
