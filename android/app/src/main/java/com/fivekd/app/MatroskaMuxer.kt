package com.fivekd.app

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.OutputStream
import java.io.RandomAccessFile
import java.nio.ByteBuffer

/**
 * Remuxes MPEG-TS (plus optional separate HLS audio TS) into Matroska without re-encoding.
 * Android has no bundled ffmpeg, so this writes the EBML subset players need: header, one
 * segment, info, tracks, clusters. No Cues and no Duration: seeking is cluster-scan only.
 *
 * shortcut: no Cues/Duration in the MKV index, add them when seek quality matters.
 */
object MatroskaMuxer {

    private const val ID_EBML = 0x1A45DFA3L
    private const val ID_SEGMENT = 0x18538067L
    private const val ID_INFO = 0x1549A966L
    private const val ID_TIMECODE_SCALE = 0x2AD7B1L
    private const val ID_MUXING_APP = 0x4D80L
    private const val ID_WRITING_APP = 0x5741L
    private const val ID_TRACKS = 0x1654AE6BL
    private const val ID_TRACK_ENTRY = 0xAEL
    private const val ID_TRACK_NUMBER = 0xD7L
    private const val ID_TRACK_UID = 0x73C5L
    private const val ID_TRACK_TYPE = 0x83L
    private const val ID_CODEC_ID = 0x86L
    private const val ID_CODEC_PRIVATE = 0x63A2L
    private const val ID_DEFAULT_DURATION = 0x23E383L
    private const val ID_VIDEO = 0xE0L
    private const val ID_PIXEL_WIDTH = 0xB0L
    private const val ID_PIXEL_HEIGHT = 0xBAL
    private const val ID_AUDIO = 0xE1L
    private const val ID_SAMPLING_FREQUENCY = 0xB5L
    private const val ID_CHANNELS = 0x9FL
    private const val ID_CLUSTER = 0x1F43B675L
    private const val ID_CLUSTER_TIMECODE = 0xE7L
    private const val ID_SIMPLE_BLOCK = 0xA3L

    private const val TIMECODE_SCALE_NS = 1_000_000L
    private const val MAX_CLUSTER_MS = 30_000L
    private const val CLUSTER_SPLIT_MS = 1_000L

    private class Source(
        val extractor: MediaExtractor,
        val trackIndex: Int,
        val number: Int,
        val isVideo: Boolean,
        val codecId: String,
        val privateData: ByteArray?,
        val width: Int,
        val height: Int,
        val sampleRate: Int,
        val channels: Int,
        val frameRate: Float,
        val nalLengthSize: Int
    ) {
        var data: ByteArray? = null
            private set
        var ptsUs = 0L
            private set
        var keyFrame = false
            private set
        var hasSample = false
            private set

        fun advance(buffer: ByteBuffer) {
            while (true) {
                val size = extractor.readSampleData(buffer, 0)
                if (size < 0) {
                    hasSample = false
                    data = null
                    return
                }
                val flags = extractor.sampleFlags
                val config = (flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0
                if (size <= buffer.capacity() && !config) {
                    val bytes = ByteArray(size)
                    buffer.position(0)
                    buffer.get(bytes)
                    if (!isVideo || hasPicture(bytes)) {
                        data = bytes
                        ptsUs = extractor.sampleTime.coerceAtLeast(0L)
                        keyFrame = (flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0
                        hasSample = true
                        extractor.advance()
                        return
                    }
                }
                extractor.advance()
            }
        }

        /** AVCC access unit carries at least one coded slice (NAL type 1 or 5). */
        private fun hasPicture(data: ByteArray): Boolean {
            var offset = 0
            while (offset + nalLengthSize <= data.size) {
                var length = 0
                for (i in 0 until nalLengthSize) {
                    length = (length shl 8) or (data[offset + i].toInt() and 0xFF)
                }
                if (length <= 0 || offset + nalLengthSize + length > data.size) return true
                val nalType = data[offset + nalLengthSize].toInt() and 0x1F
                if (nalType == 1 || nalType == 5) return true
                offset += nalLengthSize + length
            }
            return false
        }
    }

    fun remux(tsFile: File, audioFile: File?, mkvFile: File, log: (String) -> Unit): Boolean {
        val extractors = mutableListOf<MediaExtractor>()
        val separateAudio = audioFile != null && audioFile.exists() && audioFile.length() > 0L
        return try {
            val sources = mutableListOf<Source>()

            // One extractor per track: MediaExtractor returns samples across all selected
            // tracks, which would otherwise mislabel an audio sample as video.
            fun openSource(file: File, wantVideo: Boolean): Source? {
                val extractor = MediaExtractor()
                extractors.add(extractor)
                extractor.setDataSource(file.absolutePath)
                for (i in 0 until extractor.trackCount) {
                    val format = extractor.getTrackFormat(i)
                    val mime = format.getString(MediaFormat.KEY_MIME) ?: continue
                    val isVideo = mime.startsWith("video/")
                    val isAudio = mime.startsWith("audio/")
                    if (if (wantVideo) !isVideo else !isAudio) continue
                    val source = buildSource(extractor, i, sources.size + 1, format, mime, isVideo) ?: continue
                    extractor.selectTrack(i)
                    return source
                }
                return null
            }

            openSource(tsFile, wantVideo = true)?.let { sources.add(it) }
            openSource(if (separateAudio) audioFile!! else tsFile, wantVideo = false)?.let { sources.add(it) }
            if (sources.isEmpty()) {
                log("[muxer] MKV skipped: no usable video or audio track")
                return false
            }

            val video = sources.firstOrNull { it.isVideo }

            FileOutputStream(mkvFile).use { raw ->
                val out = CountingStream(BufferedOutputStream(raw, 1 shl 20))
                val counter = out
                writeId(out, ID_EBML)
                val ebml = ByteArrayOutputStream().apply {
                    element(this, 0x4286, uint(1))
                    element(this, 0x42F7, uint(1))
                    element(this, 0x42F2, uint(4))
                    element(this, 0x42F3, uint(8))
                    element(this, 0x4282, "matroska".toByteArray())
                    element(this, 0x4287, uint(4))
                    element(this, 0x4285, uint(2))
                }
                writeSize(out, ebml.size().toLong())
                out.write(ebml.toByteArray())

                writeId(out, ID_SEGMENT)
                val segmentSizeOffset = counter.count
                out.write(ByteArray(8) { if (it == 0) 0x01 else 0x00 })
                val segmentDataStart = counter.count

                val info = ByteArrayOutputStream().apply {
                    element(this, ID_TIMECODE_SCALE, uint(TIMECODE_SCALE_NS))
                    element(this, 0x4489L, float(0f)) // Duration, patched once the last block is known
                    element(this, ID_MUXING_APP, "5KD".toByteArray())
                    element(this, ID_WRITING_APP, "5KD".toByteArray())
                }.toByteArray()
                writeId(out, ID_INFO)
                writeSize(out, info.size.toLong())
                val infoStart = counter.count
                out.write(info)
                val durationOffset = infoStart + indexOfDuration(info)

                val tracks = ByteArrayOutputStream().apply {
                    sources.forEach { source ->
                        val entry = ByteArrayOutputStream().apply {
                            element(this, ID_TRACK_NUMBER, uint(source.number.toLong()))
                            element(this, ID_TRACK_UID, uint(source.number.toLong()))
                            element(this, ID_TRACK_TYPE, uint(if (source.isVideo) 1 else 2))
                            element(this, ID_CODEC_ID, source.codecId.toByteArray())
                            source.privateData?.let { element(this, ID_CODEC_PRIVATE, it) }
                            if (source.isVideo) {
                                if (source.frameRate > 0f) {
                                    element(this, ID_DEFAULT_DURATION, uint((1_000_000_000.0 / source.frameRate).toLong()))
                                }
                                val video = ByteArrayOutputStream().apply {
                                    element(this, ID_PIXEL_WIDTH, uint(source.width.toLong()))
                                    element(this, ID_PIXEL_HEIGHT, uint(source.height.toLong()))
                                }
                                element(this, ID_VIDEO, video.toByteArray())
                            } else {
                                val audio = ByteArrayOutputStream().apply {
                                    element(this, ID_SAMPLING_FREQUENCY, float(source.sampleRate.toFloat()))
                                    element(this, ID_CHANNELS, uint(source.channels.toLong()))
                                }
                                element(this, ID_AUDIO, audio.toByteArray())
                            }
                        }
                        element(this, ID_TRACK_ENTRY, entry.toByteArray())
                    }
                }
                element(out, ID_TRACKS, tracks.toByteArray())

                val buffer = ByteBuffer.allocate(4 * 1024 * 1024)
                sources.forEach { it.advance(buffer) }
                val active = sources.filter { it.hasSample }
                if (active.isEmpty()) {
                    log("[muxer] MKV skipped: no samples decoded")
                    return false
                }
                val baseUs = active.minOf { it.ptsUs }

                var cluster = ByteArrayOutputStream()
                var clusterStartMs = 0L
                var lastEndMs = 0L

                fun flushCluster() {
                    if (cluster.size() == 0) return
                    val payload = ByteArrayOutputStream().apply {
                        element(this, ID_CLUSTER_TIMECODE, uint(clusterStartMs))
                        write(cluster.toByteArray())
                    }
                    element(out, ID_CLUSTER, payload.toByteArray())
                    cluster = ByteArrayOutputStream()
                }

                fun writeBlock(source: Source, ms: Long) {
                    val data = source.data ?: return
                    val relative = (ms - clusterStartMs).coerceIn(-32768L, 32767L)
                    val head = ByteArrayOutputStream().apply {
                        writeVint(this, source.number.toLong())
                        write(((relative shr 8) and 0xFF).toInt())
                        write((relative and 0xFF).toInt())
                        write(if (source.keyFrame || !source.isVideo) 0x80 else 0x00)
                    }
                    writeId(cluster, ID_SIMPLE_BLOCK)
                    writeSize(cluster, (head.size() + data.size).toLong())
                    cluster.write(head.toByteArray())
                    cluster.write(data)
                }

                while (true) {
                    val audio = sources.firstOrNull { !it.isVideo && it.hasSample }
                    val pick = when {
                        video?.hasSample == true && (audio == null || video.ptsUs <= audio.ptsUs) -> video
                        audio != null -> audio
                        video?.hasSample == true -> video
                        else -> break
                    }
                    val ms = ((pick.ptsUs - baseUs) / 1000).coerceAtLeast(0L)
                    lastEndMs = maxOf(lastEndMs, ms)

                    if (pick.isVideo) {
                        if (cluster.size() > 0 && pick.keyFrame && ms - clusterStartMs >= CLUSTER_SPLIT_MS) {
                            flushCluster()
                        }
                        if (cluster.size() == 0) clusterStartMs = ms
                        if (ms - clusterStartMs > MAX_CLUSTER_MS) {
                            flushCluster()
                            clusterStartMs = ms
                        }
                    } else {
                        if (cluster.size() == 0) clusterStartMs = ms
                        if (ms - clusterStartMs > MAX_CLUSTER_MS) {
                            flushCluster()
                            clusterStartMs = ms
                        }
                    }
                    writeBlock(pick, ms)
                    pick.advance(buffer)
                }
                flushCluster()
                out.flush()

                val segmentDataEnd = counter.count
                val segmentSize = segmentDataEnd - segmentDataStart
                RandomAccessFile(mkvFile, "rw").use { raf ->
                    raf.seek(segmentSizeOffset)
                    raf.write(byteArrayOf(0x01) + ByteArray(7) { i ->
                        ((segmentSize shr ((6 - i) * 8)) and 0xFF).toByte()
                    })
                    raf.seek(durationOffset.toLong())
                    raf.write(ByteBuffer.allocate(4).putFloat((lastEndMs + 40L).toFloat()).array())
                }
                log("[muxer] Muxed MKV: ${sources.size} track(s), $segmentSize bytes")
            }
            true
        } catch (e: Exception) {
            log("[muxer] MKV remux skipped (${e.message}), saving as .ts")
            mkvFile.delete()
            false
        } catch (t: Throwable) {
            log("[muxer] MKV remux failed (${t.javaClass.simpleName}), saving as .ts")
            mkvFile.delete()
            false
        } finally {
            extractors.forEach {
                try {
                    it.release()
                } catch (_: Exception) {
                }
            }
        }
    }

    private fun buildSource(
        extractor: MediaExtractor,
        trackIndex: Int,
        number: Int,
        format: MediaFormat,
        mime: String,
        isVideo: Boolean
    ): Source? {
        val privateData = format.getByteBuffer("csd-0")?.let { buffer ->
            ByteArray(buffer.remaining()).also { buffer.get(it) }
        }
        if (isVideo) {
            val width = format.intOr(MediaFormat.KEY_WIDTH, 0)
            val height = format.intOr(MediaFormat.KEY_HEIGHT, 0)
            if (width <= 0 || height <= 0) return null
            val codecId = when (mime) {
                "video/avc" -> "V_MPEG4/ISO/AVC"
                "video/hevc" -> "V_MPEGH/ISO/HEVC"
                else -> return null
            }
            if (privateData == null) return null
            return Source(
                extractor = extractor,
                trackIndex = trackIndex,
                number = number,
                isVideo = true,
                codecId = codecId,
                privateData = privateData,
                width = width,
                height = height,
                sampleRate = 0,
                channels = 0,
                frameRate = format.frameRateOrZero(),
                nalLengthSize = if (privateData.size > 4) (privateData[4].toInt() and 0x03) + 1 else 4
            )
        }
        val sampleRate = format.intOr(MediaFormat.KEY_SAMPLE_RATE, 48000)
        val channels = format.intOr(MediaFormat.KEY_CHANNEL_COUNT, 2)
        val codecId = when (mime) {
            "audio/mp4a-latm" -> "A_AAC"
            "audio/opus" -> "A_OPUS"
            else -> return null
        }
        val config = privateData ?: if (mime == "audio/mp4a-latm") aacConfig(sampleRate, channels) else null
        if (config == null) return null
        return Source(
            extractor = extractor,
            trackIndex = trackIndex,
            number = number,
            isVideo = false,
            codecId = codecId,
            privateData = config,
            width = 0,
            height = 0,
            sampleRate = sampleRate,
            channels = channels,
            frameRate = 0f,
            nalLengthSize = 0
        )
    }

    private fun MediaFormat.intOr(key: String, fallback: Int): Int =
        if (containsKey(key)) try {
            getInteger(key)
        } catch (_: Exception) {
            fallback
        } else {
            fallback
        }

    private fun MediaFormat.frameRateOrZero(): Float {
        if (!containsKey(MediaFormat.KEY_FRAME_RATE)) return 0f
        return try {
            getInteger(MediaFormat.KEY_FRAME_RATE).toFloat()
        } catch (_: Exception) {
            try {
                getFloat(MediaFormat.KEY_FRAME_RATE)
            } catch (_: Exception) {
                0f
            }
        }
    }

    /** AudioSpecificConfig for AAC-LC when the extractor omits csd-0. */
    private fun aacConfig(sampleRate: Int, channels: Int): ByteArray {
        val rates = intArrayOf(
            96000, 88200, 64000, 48000, 44100, 32000, 24000,
            22050, 16000, 12000, 11025, 8000, 7350
        )
        val frequencyIndex = rates.indexOf(sampleRate).takeIf { it >= 0 } ?: 4
        val value = (2 shl 11) or (frequencyIndex shl 7) or ((channels and 0x07) shl 3)
        return byteArrayOf(((value shr 8) and 0xFF).toByte(), (value and 0xFF).toByte())
    }

    private class CountingStream(private val delegate: OutputStream) : OutputStream() {
        var count = 0L
            private set

        override fun write(b: Int) {
            delegate.write(b)
            count++
        }

        override fun write(b: ByteArray, off: Int, len: Int) {
            delegate.write(b, off, len)
            count += len
        }

        override fun flush() = delegate.flush()
        override fun close() = delegate.close()
    }

    private fun element(out: OutputStream, id: Long, payload: ByteArray) {
        writeId(out, id)
        writeSize(out, payload.size.toLong())
        out.write(payload)
    }

    private fun writeId(out: OutputStream, id: Long) {
        var length = 1
        while (length < 4 && (id ushr (length * 8)) != 0L) length++
        for (i in length - 1 downTo 0) {
            out.write(((id ushr (i * 8)) and 0xFF).toInt())
        }
    }

    private fun writeVint(out: OutputStream, value: Long) {
        var length = 1
        while (length < 8 && value >= (1L shl (7 * length)) - 1) length++
        val marker = 1 shl (8 - length)
        val first = ((value ushr ((length - 1) * 8)) and (marker - 1).toLong()).toInt() or marker
        out.write(first)
        for (i in length - 2 downTo 0) {
            out.write(((value ushr (i * 8)) and 0xFF).toInt())
        }
    }

    private fun writeSize(out: OutputStream, size: Long) = writeVint(out, size)

    private fun indexOfDuration(info: ByteArray): Int {
        for (i in 0..info.size - 3) {
            if (info[i] == 0x44.toByte() && info[i + 1] == 0x89.toByte() && info[i + 2] == 0x84.toByte()) {
                return i + 3
            }
        }
        return 0
    }

    private fun uint(value: Long): ByteArray {
        if (value == 0L) return byteArrayOf(0)
        var length = 1
        while (length < 8 && (value ushr (length * 8)) != 0L) length++
        return ByteArray(length) { i -> ((value ushr ((length - 1 - i) * 8)) and 0xFF).toByte() }
    }

    private fun float(value: Float): ByteArray =
        ByteBuffer.allocate(4).putFloat(value).array()
}
