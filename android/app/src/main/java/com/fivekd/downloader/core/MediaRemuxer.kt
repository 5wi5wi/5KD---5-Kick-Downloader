package com.fivekd.downloader.core

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.OutputStream
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Self-contained native Android media remuxer and trimmer.
 * - MP4 / M4A: Uses Android's MediaExtractor + MediaMuxer with exact PTS normalization and trim clipping.
 * - MKV: Uses Android's MediaExtractor + built-in spec-compliant Matroska (EBML) muxer (H.264 AVC + AAC).
 * - TS: Lossless direct stream copy.
 */
object MediaRemuxer {

    fun remuxToMp4(
        inputFile: File,
        outputFile: File,
        audioOnly: Boolean,
        trimStartUs: Long?,
        trimEndUs: Long?,
        cancelFlag: AtomicBoolean,
        onProgress: (Float) -> Unit = {},
    ): Result<File> {
        val extractor = MediaExtractor()
        var muxer: MediaMuxer? = null
        return try {
            extractor.setDataSource(inputFile.absolutePath)
            muxer = MediaMuxer(outputFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)

            val trackMap = LinkedHashMap<Int, Int>()
            var maxDurationUs = 0L

            for (i in 0 until extractor.trackCount) {
                val format = extractor.getTrackFormat(i)
                val mime = format.getString(MediaFormat.KEY_MIME).orEmpty()
                val isVideo = mime.startsWith("video/")
                val isAudio = mime.startsWith("audio/")
                val include = if (audioOnly) isAudio else (isVideo || isAudio)
                if (include) {
                    extractor.selectTrack(i)
                    val outTrack = muxer.addTrack(format)
                    trackMap[i] = outTrack
                    if (format.containsKey(MediaFormat.KEY_DURATION)) {
                        val d = format.getLong(MediaFormat.KEY_DURATION)
                        if (d > maxDurationUs) maxDurationUs = d
                    }
                }
            }

            if (trackMap.isEmpty()) {
                return Result.failure(IllegalStateException("No compatible media tracks found for MP4 remux"))
            }

            muxer.start()

            if (trimStartUs != null && trimStartUs > 0L) {
                extractor.seekTo(trimStartUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
            }

            val buffer = ByteBuffer.allocate(1024 * 1024)
            val info = MediaCodec.BufferInfo()
            var basePtsUs: Long? = null
            val lastTrackPts = HashMap<Int, Long>()
            val effectiveDurUs = when {
                trimStartUs != null && trimEndUs != null && trimEndUs > trimStartUs -> trimEndUs - trimStartUs
                trimEndUs != null && trimEndUs > 0L -> trimEndUs
                trimStartUs != null && maxDurationUs > trimStartUs -> maxDurationUs - trimStartUs
                else -> maxDurationUs
            }.coerceAtLeast(1L)

            var samplesWritten = 0L
            while (!cancelFlag.get()) {
                info.offset = 0
                info.size = extractor.readSampleData(buffer, 0)
                if (info.size < 0) break

                val srcTrack = extractor.sampleTrackIndex
                val dstTrack = trackMap[srcTrack]
                val sampleTimeUs = extractor.sampleTime

                if (dstTrack != null && sampleTimeUs >= 0L) {
                    if (trimEndUs != null && sampleTimeUs > trimEndUs) {
                        break
                    }
                    if (trimStartUs == null || sampleTimeUs >= trimStartUs) {
                        val base = basePtsUs ?: sampleTimeUs.also { basePtsUs = it }
                        var normalizedPts = (sampleTimeUs - base).coerceAtLeast(0L)
                        val prevPts = lastTrackPts[dstTrack]
                        if (prevPts != null && normalizedPts <= prevPts) {
                            normalizedPts = prevPts + 1L
                        }
                        lastTrackPts[dstTrack] = normalizedPts

                        info.presentationTimeUs = normalizedPts
                        info.flags = mapSampleFlags(extractor.sampleFlags)
                        buffer.position(0)
                        buffer.limit(info.size)
                        muxer.writeSampleData(dstTrack, buffer, info)
                        samplesWritten++

                        if (samplesWritten % 120L == 0L) {
                            val ratio = (normalizedPts.toDouble() / effectiveDurUs.toDouble())
                                .toFloat().coerceIn(0f, 0.99f)
                            onProgress(ratio)
                        }
                    }
                }
                extractor.advance()
            }

            if (cancelFlag.get()) {
                outputFile.delete()
                return Result.failure(IllegalStateException("Canceled"))
            }
            if (samplesWritten == 0L) {
                return Result.failure(IllegalStateException("No media samples written during MP4 remux"))
            }

            onProgress(1f)
            Result.success(outputFile)
        } catch (e: Exception) {
            outputFile.delete()
            Result.failure(e)
        } finally {
            try {
                muxer?.stop()
            } catch (_: Exception) {
            }
            try {
                muxer?.release()
            } catch (_: Exception) {
            }
            try {
                extractor.release()
            } catch (_: Exception) {
            }
        }
    }

    fun remuxToMkv(
        inputFile: File,
        outputFile: File,
        audioOnly: Boolean,
        trimStartUs: Long?,
        trimEndUs: Long?,
        cancelFlag: AtomicBoolean,
        onProgress: (Float) -> Unit = {},
    ): Result<File> {
        val extractor = MediaExtractor()
        return try {
            extractor.setDataSource(inputFile.absolutePath)

            val trackInfos = mutableListOf<MkvTrack>()
            val srcToMkvNum = HashMap<Int, Int>()
            val srcIsAvc = HashMap<Int, Boolean>()
            var maxDurationUs = 0L

            for (i in 0 until extractor.trackCount) {
                val format = extractor.getTrackFormat(i)
                val mime = format.getString(MediaFormat.KEY_MIME).orEmpty()
                val isVideo = mime.startsWith("video/")
                val isAudio = mime.startsWith("audio/")
                val include = if (audioOnly) isAudio else (isVideo || isAudio)
                if (!include) continue

                val trackNumber = trackInfos.size + 1
                if (isVideo && (mime == MediaFormat.MIMETYPE_VIDEO_AVC || mime == MediaFormat.MIMETYPE_VIDEO_HEVC)) {
                    val width = format.getInteger(MediaFormat.KEY_WIDTH)
                    val height = format.getInteger(MediaFormat.KEY_HEIGHT)
                    val codecId = if (mime == MediaFormat.MIMETYPE_VIDEO_HEVC) {
                        "V_MPEGH/ISO/HEVC"
                    } else {
                        "V_MPEG4/ISO/AVC"
                    }
                    val csd0 = format.getByteBuffer("csd-0")?.toByteArray()
                    val csd1 = format.getByteBuffer("csd-1")?.toByteArray()
                    val codecPrivate = if (mime == MediaFormat.MIMETYPE_VIDEO_AVC) {
                        buildAvccCodecPrivate(csd0, csd1)
                    } else {
                        csd0 ?: ByteArray(0)
                    }
                    trackInfos.add(
                        MkvTrack.Video(
                            trackNumber = trackNumber,
                            codecId = codecId,
                            width = width,
                            height = height,
                            codecPrivate = codecPrivate,
                        )
                    )
                    srcToMkvNum[i] = trackNumber
                    srcIsAvc[i] = mime == MediaFormat.MIMETYPE_VIDEO_AVC
                    extractor.selectTrack(i)
                } else if (isAudio) {
                    val sampleRate = format.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                    val channels = format.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                    val csd0 = format.getByteBuffer("csd-0")?.toByteArray() ?: ByteArray(0)
                    val codecId = when (mime) {
                        MediaFormat.MIMETYPE_AUDIO_AAC -> "A_AAC"
                        MediaFormat.MIMETYPE_AUDIO_OPUS -> "A_OPUS"
                        MediaFormat.MIMETYPE_AUDIO_MPEG -> "A_MPEG/L3"
                        else -> "A_AAC"
                    }
                    trackInfos.add(
                        MkvTrack.Audio(
                            trackNumber = trackNumber,
                            codecId = codecId,
                            sampleRate = sampleRate.toDouble(),
                            channels = channels,
                            codecPrivate = csd0,
                        )
                    )
                    srcToMkvNum[i] = trackNumber
                    srcIsAvc[i] = false
                    extractor.selectTrack(i)
                }

                if (format.containsKey(MediaFormat.KEY_DURATION)) {
                    val d = format.getLong(MediaFormat.KEY_DURATION)
                    if (d > maxDurationUs) maxDurationUs = d
                }
            }

            if (trackInfos.isEmpty()) {
                return Result.failure(IllegalStateException("No compatible tracks found for MKV mux"))
            }

            if (trimStartUs != null && trimStartUs > 0L) {
                extractor.seekTo(trimStartUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
            }

            val effectiveDurUs = when {
                trimStartUs != null && trimEndUs != null && trimEndUs > trimStartUs -> trimEndUs - trimStartUs
                trimEndUs != null && trimEndUs > 0L -> trimEndUs
                trimStartUs != null && maxDurationUs > trimStartUs -> maxDurationUs - trimStartUs
                else -> maxDurationUs
            }.coerceAtLeast(1L)

            BufferedOutputStream(FileOutputStream(outputFile), 64 * 1024).use { out ->
                val writer = MatroskaStreamWriter(out)
                writer.writeHeader(trackInfos)

                val buffer = ByteBuffer.allocate(1024 * 1024)
                var basePtsUs: Long? = null
                var samplesWritten = 0L

                while (!cancelFlag.get()) {
                    val size = extractor.readSampleData(buffer, 0)
                    if (size < 0) break

                    val srcTrack = extractor.sampleTrackIndex
                    val mkvTrackNum = srcToMkvNum[srcTrack]
                    val sampleTimeUs = extractor.sampleTime

                    if (mkvTrackNum != null && sampleTimeUs >= 0L) {
                        if (trimEndUs != null && sampleTimeUs > trimEndUs) break
                        if (trimStartUs == null || sampleTimeUs >= trimStartUs) {
                            val base = basePtsUs ?: sampleTimeUs.also { basePtsUs = it }
                            val relMs = ((sampleTimeUs - base).coerceAtLeast(0L)) / 1000L
                            val isKey = (extractor.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC) != 0

                            val raw = ByteArray(size)
                            buffer.position(0)
                            buffer.get(raw, 0, size)
                            val payload = if (srcIsAvc[srcTrack] == true) {
                                annexBToAvcc(raw)
                            } else {
                                raw
                            }

                            if (payload.isNotEmpty()) {
                                writer.writeSample(mkvTrackNum, relMs, isKey, payload)
                                samplesWritten++
                                if (samplesWritten % 120L == 0L) {
                                    val ratio = ((sampleTimeUs - base).toDouble() / effectiveDurUs.toDouble())
                                        .toFloat().coerceIn(0f, 0.99f)
                                    onProgress(ratio)
                                }
                            }
                        }
                    }
                    extractor.advance()
                }

                writer.flush()
                if (cancelFlag.get()) {
                    outputFile.delete()
                    return Result.failure(IllegalStateException("Canceled"))
                }
                if (samplesWritten == 0L) {
                    outputFile.delete()
                    return Result.failure(IllegalStateException("No samples written during MKV mux"))
                }
            }

            onProgress(1f)
            Result.success(outputFile)
        } catch (e: Exception) {
            outputFile.delete()
            Result.failure(e)
        } finally {
            try {
                extractor.release()
            } catch (_: Exception) {
            }
        }
    }

    private fun mapSampleFlags(extractorFlags: Int): Int {
        var flags = 0
        if ((extractorFlags and MediaExtractor.SAMPLE_FLAG_SYNC) != 0) {
            flags = flags or MediaCodec.BUFFER_FLAG_KEY_FRAME
        }
        return flags
    }

    private fun ByteBuffer.toByteArray(): ByteArray {
        val dup = duplicate()
        val arr = ByteArray(dup.remaining())
        dup.get(arr)
        return arr
    }

    private fun extractAnnexBNalus(data: ByteArray): List<ByteArray> {
        val nalus = mutableListOf<ByteArray>()
        var i = 0
        val n = data.size
        while (i < n) {
            // Find next start code 0x000001 or 0x00000001
            var startCodeLen = 0
            while (i + 2 < n) {
                if (data[i] == 0.toByte() && data[i + 1] == 0.toByte()) {
                    if (data[i + 2] == 1.toByte()) {
                        startCodeLen = 3
                        break
                    } else if (i + 3 < n && data[i + 2] == 0.toByte() && data[i + 3] == 1.toByte()) {
                        startCodeLen = 4
                        break
                    }
                }
                i++
            }
            if (startCodeLen == 0) break
            val naluStart = i + startCodeLen
            var next = naluStart
            while (next + 2 < n) {
                if (data[next] == 0.toByte() && data[next + 1] == 0.toByte() &&
                    (data[next + 2] == 1.toByte() ||
                        (next + 3 < n && data[next + 2] == 0.toByte() && data[next + 3] == 1.toByte()))
                ) {
                    break
                }
                next++
            }
            val naluEnd = if (next + 2 >= n) n else next
            if (naluEnd > naluStart) {
                nalus.add(data.copyOfRange(naluStart, naluEnd))
            }
            i = naluEnd
        }
        return nalus
    }

    private fun buildAvccCodecPrivate(csd0: ByteArray?, csd1: ByteArray?): ByteArray {
        val spsList = mutableListOf<ByteArray>()
        val ppsList = mutableListOf<ByteArray>()

        fun classify(buf: ByteArray?) {
            if (buf == null || buf.isEmpty()) return
            val nalus = extractAnnexBNalus(buf).ifEmpty { listOf(buf) }
            for (nalu in nalus) {
                if (nalu.isEmpty()) continue
                val naluType = nalu[0].toInt() and 0x1F
                when (naluType) {
                    7 -> spsList.add(nalu)
                    8 -> ppsList.add(nalu)
                }
            }
        }
        classify(csd0)
        classify(csd1)
        if (spsList.isEmpty()) return csd0 ?: ByteArray(0)

        val sps0 = spsList.first()
        val profile = if (sps0.size > 1) sps0[1].toInt() and 0xFF else 0x64
        val compat = if (sps0.size > 2) sps0[2].toInt() and 0xFF else 0x00
        val level = if (sps0.size > 3) sps0[3].toInt() and 0xFF else 0x2A

        val out = ByteArrayOutputStream()
        out.write(1) // configurationVersion
        out.write(profile)
        out.write(compat)
        out.write(level)
        out.write(0xFF) // 4-byte NALU length prefix (lengthSizeMinusOne = 3)
        out.write(0xE0 or (spsList.size and 0x1F))
        for (sps in spsList) {
            out.write((sps.size shr 8) and 0xFF)
            out.write(sps.size and 0xFF)
            out.write(sps)
        }
        out.write(ppsList.size and 0xFF)
        for (pps in ppsList) {
            out.write((pps.size shr 8) and 0xFF)
            out.write(pps.size and 0xFF)
            out.write(pps)
        }
        return out.toByteArray()
    }

    private fun annexBToAvcc(data: ByteArray): ByteArray {
        val nalus = extractAnnexBNalus(data)
        if (nalus.isEmpty()) {
            // Already AVCC or raw frame
            return data
        }
        val out = ByteArrayOutputStream(data.size + nalus.size * 4)
        for (nalu in nalus) {
            val naluType = nalu[0].toInt() and 0x1F
            // Skip AUD / SPS / PPS inside frame payload if duplicated, keep slices & SEI
            if (naluType == 9) continue
            val len = nalu.size
            out.write((len ushr 24) and 0xFF)
            out.write((len ushr 16) and 0xFF)
            out.write((len ushr 8) and 0xFF)
            out.write(len and 0xFF)
            out.write(nalu)
        }
        return out.toByteArray()
    }

    private sealed interface MkvTrack {
        val trackNumber: Int
        val codecId: String
        val codecPrivate: ByteArray

        data class Video(
            override val trackNumber: Int,
            override val codecId: String,
            val width: Int,
            val height: Int,
            override val codecPrivate: ByteArray,
        ) : MkvTrack

        data class Audio(
            override val trackNumber: Int,
            override val codecId: String,
            val sampleRate: Double,
            val channels: Int,
            override val codecPrivate: ByteArray,
        ) : MkvTrack
    }

    /**
     * Minimal, spec-compliant streaming Matroska (EBML v1 / DocType "matroska" v4) muxer.
     */
    private class MatroskaStreamWriter(private val out: OutputStream) {
        private var clusterStartMs: Long = -1L
        private val clusterBuf = ByteArrayOutputStream(256 * 1024)

        fun writeHeader(tracks: List<MkvTrack>) {
            // EBML Header (0x1A45DFA3)
            val ebml = ByteArrayOutputStream().apply {
                writeUIntElement(0x4286, 1) // EBMLVersion
                writeUIntElement(0x42F7, 1) // EBMLReadVersion
                writeUIntElement(0x42F2, 4) // EBMLMaxIDLength
                writeUIntElement(0x42F3, 8) // EBMLMaxSizeLength
                writeStringElement(0x4282, "matroska") // DocType
                writeUIntElement(0x4287, 4) // DocTypeVersion
                writeUIntElement(0x4285, 2) // DocTypeReadVersion
            }.toByteArray()
            writeElement(out, 0x1A45DFA3, ebml)

            // Segment (0x18538067) with unknown-size VINT (0x01FFFFFFFFFFFFFF) for streaming
            writeId(out, 0x18538067)
            out.write(byteArrayOf(0x01, 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte()))

            // Info (0x1549A966)
            val info = ByteArrayOutputStream().apply {
                writeUIntElement(0x2AD7B1, 1_000_000L) // TimecodeScale = 1ms
                writeStringElement(0x4D80, "5KD Android") // MuxingApp
                writeStringElement(0x5741, "5KD — 5wi's Kick Downloader") // WritingApp
            }.toByteArray()
            writeElement(out, 0x1549A966, info)

            // Tracks (0x1654AE6B)
            val tracksContent = ByteArrayOutputStream()
            for (t in tracks) {
                val entry = ByteArrayOutputStream().apply {
                    writeUIntElement(0xD7, t.trackNumber.toLong()) // TrackNumber
                    writeUIntElement(0x73C5, t.trackNumber.toLong()) // TrackUID
                    writeUIntElement(0x83, if (t is MkvTrack.Video) 1L else 2L) // TrackType
                    writeStringElement(0x86, t.codecId) // CodecID
                    if (t.codecPrivate.isNotEmpty()) {
                        writeElement(this, 0x63A2, t.codecPrivate) // CodecPrivate
                    }
                    when (t) {
                        is MkvTrack.Video -> {
                            val video = ByteArrayOutputStream().apply {
                                writeUIntElement(0xB0, t.width.toLong()) // PixelWidth
                                writeUIntElement(0xBA, t.height.toLong()) // PixelHeight
                            }.toByteArray()
                            writeElement(this, 0xE0, video) // Video
                        }
                        is MkvTrack.Audio -> {
                            val audio = ByteArrayOutputStream().apply {
                                writeFloat64Element(0xB5, t.sampleRate) // SamplingFrequency
                                writeUIntElement(0x9F, t.channels.toLong()) // Channels
                            }.toByteArray()
                            writeElement(this, 0xE1, audio) // Audio
                        }
                    }
                }.toByteArray()
                writeElement(tracksContent, 0xAE, entry) // TrackEntry
            }
            writeElement(out, 0x1654AE6B, tracksContent.toByteArray())
        }

        fun writeSample(trackNumber: Int, timeMs: Long, isKeyframe: Boolean, payload: ByteArray) {
            val needNewCluster = clusterStartMs < 0L ||
                (timeMs - clusterStartMs) >= 4000L ||
                (isKeyframe && trackNumber == 1 && (timeMs - clusterStartMs) >= 1000L) ||
                (timeMs - clusterStartMs) < -32000L ||
                (timeMs - clusterStartMs) > 32000L

            if (needNewCluster) {
                flushCluster()
                clusterStartMs = timeMs
                clusterBuf.writeUIntElement(0xE7, clusterStartMs) // Cluster Timecode
            }

            val relTc = (timeMs - clusterStartMs).coerceIn(-32768L, 32767L).toInt()
            val block = ByteArrayOutputStream(4 + payload.size)
            writeVint(block, trackNumber.toLong())
            block.write((relTc shr 8) and 0xFF)
            block.write(relTc and 0xFF)
            block.write(if (isKeyframe) 0x80 else 0x00)
            block.write(payload)

            writeElement(clusterBuf, 0xA3, block.toByteArray()) // SimpleBlock
        }

        fun flush() {
            flushCluster()
            out.flush()
        }

        private fun flushCluster() {
            if (clusterBuf.size() > 0) {
                writeElement(out, 0x1F43B675, clusterBuf.toByteArray()) // Cluster
                clusterBuf.reset()
            }
        }

        private fun writeId(dst: OutputStream, id: Int) {
            when {
                id <= 0xFF -> dst.write(id)
                id <= 0xFFFF -> {
                    dst.write((id ushr 8) and 0xFF)
                    dst.write(id and 0xFF)
                }
                id <= 0xFFFFFF -> {
                    dst.write((id ushr 16) and 0xFF)
                    dst.write((id ushr 8) and 0xFF)
                    dst.write(id and 0xFF)
                }
                else -> {
                    dst.write((id ushr 24) and 0xFF)
                    dst.write((id ushr 16) and 0xFF)
                    dst.write((id ushr 8) and 0xFF)
                    dst.write(id and 0xFF)
                }
            }
        }

        private fun writeVint(dst: OutputStream, value: Long) {
            when {
                value < 0x7FL -> dst.write((value.toInt() or 0x80))
                value < 0x3FFFL -> {
                    dst.write(((value ushr 8).toInt() and 0x3F) or 0x40)
                    dst.write(value.toInt() and 0xFF)
                }
                value < 0x1FFFFFL -> {
                    dst.write(((value ushr 16).toInt() and 0x1F) or 0x20)
                    dst.write((value ushr 8).toInt() and 0xFF)
                    dst.write(value.toInt() and 0xFF)
                }
                value < 0x0FFFFFFFL -> {
                    dst.write(((value ushr 24).toInt() and 0x0F) or 0x10)
                    dst.write((value ushr 16).toInt() and 0xFF)
                    dst.write((value ushr 8).toInt() and 0xFF)
                    dst.write(value.toInt() and 0xFF)
                }
                else -> {
                    dst.write(0x01)
                    for (shift in 48 downTo 0 step 8) {
                        dst.write(((value ushr shift) and 0xFFL).toInt())
                    }
                }
            }
        }

        private fun writeElement(dst: OutputStream, id: Int, payload: ByteArray) {
            writeId(dst, id)
            writeVint(dst, payload.size.toLong())
            dst.write(payload)
        }

        private fun ByteArrayOutputStream.writeUIntElement(id: Int, value: Long) {
            val bytes = when {
                value == 0L -> byteArrayOf(0)
                value <= 0xFFL -> byteArrayOf(value.toByte())
                value <= 0xFFFFL -> byteArrayOf((value ushr 8).toByte(), value.toByte())
                value <= 0xFFFFFFL -> byteArrayOf((value ushr 16).toByte(), (value ushr 8).toByte(), value.toByte())
                value <= 0xFFFFFFFFL -> byteArrayOf(
                    (value ushr 24).toByte(), (value ushr 16).toByte(), (value ushr 8).toByte(), value.toByte()
                )
                else -> ByteArray(8) { idx -> (value ushr (56 - idx * 8)).toByte() }
            }
            writeElement(this, id, bytes)
        }

        private fun ByteArrayOutputStream.writeStringElement(id: Int, value: String) {
            writeElement(this, id, value.toByteArray(Charsets.UTF_8))
        }

        private fun ByteArrayOutputStream.writeFloat64Element(id: Int, value: Double) {
            val bits = java.lang.Double.doubleToRawLongBits(value)
            val bytes = ByteArray(8) { idx -> (bits ushr (56 - idx * 8)).toByte() }
            writeElement(this, id, bytes)
        }
    }
}
