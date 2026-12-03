package com.fivekd.downloader.core

import android.content.ContentValues
import android.content.Context
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import androidx.documentfile.provider.DocumentFile
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import okhttp3.Request
import java.io.BufferedOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.nio.ByteBuffer
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

data class SavedMediaResult(
    val displayPath: String,
    val contentUri: String?,
    val filePath: String?,
    val mimeType: String,
)

object DownloadEngine {

    private const val CONCURRENT_SEGMENTS = 8
    private const val MAX_SEGMENT_RETRIES = 3

    private suspend fun awaitWhilePaused(pauseFlag: AtomicBoolean, cancelFlag: AtomicBoolean) {
        while (pauseFlag.get() && !cancelFlag.get()) {
            delay(150L)
        }
    }

    suspend fun downloadStream(
        context: Context,
        extracted: ExtractedVodMeta,
        resolution: Resolution,
        containerExt: ContainerExt,
        startTimeStr: String,
        endTimeStr: String,
        outputTreeUri: String,
        pauseFlag: AtomicBoolean,
        cancelFlag: AtomicBoolean,
        onLog: (String) -> Unit,
        onProgress: (progress: Float, statusText: String) -> Unit,
    ): Result<SavedMediaResult> = withContext(Dispatchers.IO) {
        val workDir = File(context.cacheDir, "dl_${System.nanoTime()}").apply { mkdirs() }
        try {
            val audioOnly = resolution == Resolution.AUDIO_ONLY
            val startSecs = TimeUtils.parseHmsToSecs(startTimeStr)
            val endSecs = TimeUtils.parseHmsToSecs(endTimeStr)
            val fallbackName = if (extracted.channelSlug.isEmpty()) "Kick_VOD" else "${extracted.channelSlug}_VOD"
            val titleStem = KickExtractor.sanitizeFilename(extracted.sessionTitle, fallbackName)
            val isM3u8 = extracted.m3u8Url.lowercase(Locale.US).contains(".m3u8")

            val finalTempFile: File
            val actualContainer: ContainerExt

            if (isM3u8) {
                onLog("[hls] Resolving media playlist for ${resolution.label}...")
                val playlist = HlsParser.resolveMediaPlaylist(extracted.m3u8Url, resolution).getOrElse {
                    return@withContext Result.failure(it)
                }
                if (cancelFlag.get()) return@withContext Result.failure(IllegalStateException("Canceled"))

                // Slice HLS segments to exact [startSecs, endSecs] range without downloading the whole VOD
                val selectedSegments = playlist.segments.filter { seg ->
                    val segEnd = seg.startSecs + seg.durationSecs
                    val afterStart = startSecs == null || segEnd > startSecs
                    val beforeEnd = endSecs == null || seg.startSecs < endSecs
                    afterStart && beforeEnd
                }
                if (selectedSegments.isEmpty()) {
                    return@withContext Result.failure(
                        IllegalStateException("No stream segments fall within the specified Start/End range")
                    )
                }

                val targetDurationSecs = selectedSegments.sumOf { it.durationSecs }
                val sliceOriginSecs = selectedSegments.first().startSecs
                onLog(
                    "[hls] Variant ${playlist.selectedVariantLabel}: ${selectedSegments.size} segments " +
                        "(${TimeUtils.formatSecsHms(targetDurationSecs)}) · ${CONCURRENT_SEGMENTS}x parallel"
                )

                val keyCache = ConcurrentHashMap<String, ByteArray>()
                val segDir = File(workDir, "segs").apply { mkdirs() }

                val initFile: File? = playlist.initSegmentUrl?.let { initUrl ->
                    val dst = File(segDir, "init.bin")
                    downloadSingleFileWithRetry(initUrl, dst, pauseFlag, cancelFlag)
                    dst
                }

                val completedSegs = AtomicInteger(0)
                val completedBytes = AtomicLong(0L)
                val completedDurMs = AtomicLong(0L)
                val totalSegs = selectedSegments.size
                val startWallMs = System.currentTimeMillis()
                val lastEmitMs = AtomicLong(0L)
                val semaphore = Semaphore(CONCURRENT_SEGMENTS)

                val downloadPhaseWeight = if (containerExt == ContainerExt.TS && !audioOnly) 0.96f else 0.85f

                coroutineScope {
                    selectedSegments.mapIndexed { orderIdx, seg ->
                        async(Dispatchers.IO) {
                            semaphore.withPermit {
                                awaitWhilePaused(pauseFlag, cancelFlag)
                                if (cancelFlag.get()) throw IllegalStateException("Canceled")

                                val segFile = File(segDir, String.format(Locale.US, "seg_%07d.bin", orderIdx))
                                val rawBytes = downloadBytesWithRetry(seg.url, pauseFlag, cancelFlag)
                                val finalBytes = if (seg.keyUri != null) {
                                    val key = keyCache.getOrPut(seg.keyUri) {
                                        downloadBytesWithRetry(seg.keyUri, pauseFlag, cancelFlag)
                                    }
                                    decryptAes128(rawBytes, key, seg.keyIvHex, seg.mediaSequence)
                                } else {
                                    rawBytes
                                }
                                segFile.writeBytes(finalBytes)

                                val doneCount = completedSegs.incrementAndGet()
                                val bytesSoFar = completedBytes.addAndGet(finalBytes.size.toLong())
                                val durSoFarSecs = completedDurMs.addAndGet((seg.durationSecs * 1000.0).toLong()) / 1000.0

                                val now = System.currentTimeMillis()
                                val prev = lastEmitMs.get()
                                if (doneCount == totalSegs || (now - prev >= 120L && lastEmitMs.compareAndSet(prev, now))) {
                                    val elapsedSec = ((now - startWallMs).coerceAtLeast(1L)) / 1000.0
                                    val speed = bytesSoFar.toDouble() / elapsedSec
                                    val ratio = (doneCount.toFloat() / totalSegs.toFloat()).coerceIn(0f, 1f) * downloadPhaseWeight
                                    val status = "Seg $doneCount / $totalSegs · " +
                                        "${TimeUtils.formatSecsHms(durSoFarSecs)} / ${TimeUtils.formatSecsHms(targetDurationSecs)} · " +
                                        TimeUtils.formatSpeed(speed)
                                    onProgress(ratio, status)
                                }
                            }
                        }
                    }.awaitAll()
                }

                if (cancelFlag.get()) return@withContext Result.failure(IllegalStateException("Canceled"))

                // Assemble ordered segments into contiguous raw MPEG-TS/fMP4 stream file
                val assembledFile = File(workDir, "assembled.ts")
                onProgress(downloadPhaseWeight, "Assembling ${selectedSegments.size} segments...")
                BufferedOutputStream(FileOutputStream(assembledFile), 128 * 1024).use { out ->
                    initFile?.let { f ->
                        FileInputStream(f).use { it.copyTo(out) }
                        f.delete()
                    }
                    for (i in 0 until totalSegs) {
                        if (cancelFlag.get()) return@withContext Result.failure(IllegalStateException("Canceled"))
                        val f = File(segDir, String.format(Locale.US, "seg_%07d.bin", i))
                        FileInputStream(f).use { it.copyTo(out) }
                        f.delete()
                    }
                }
                segDir.deleteRecursively()

                // Local trim offsets relative to the first downloaded segment
                val localStartUs = startSecs?.let { s ->
                    ((s - sliceOriginSecs).coerceAtLeast(0.0) * 1_000_000.0).toLong()
                }?.takeIf { it > 100_000L }
                val localEndUs = endSecs?.let { e ->
                    ((e - sliceOriginSecs).coerceAtLeast(0.1) * 1_000_000.0).toLong()
                }

                when {
                    containerExt == ContainerExt.TS && !audioOnly -> {
                        finalTempFile = assembledFile
                        actualContainer = ContainerExt.TS
                    }
                    containerExt == ContainerExt.MKV -> {
                        onLog("[mux] Remuxing stream into Matroska (.mkv)...")
                        val mkvOut = File(workDir, "output.mkv")
                        val muxRes = MediaRemuxer.remuxToMkv(
                            inputFile = assembledFile,
                            outputFile = mkvOut,
                            audioOnly = audioOnly,
                            trimStartUs = localStartUs,
                            trimEndUs = localEndUs,
                            cancelFlag = cancelFlag,
                        ) { p ->
                            onProgress(0.85f + p * 0.13f, "Muxing .MKV (${(p * 100).toInt()}%)...")
                        }
                        if (muxRes.isSuccess) {
                            assembledFile.delete()
                            finalTempFile = mkvOut
                            actualContainer = ContainerExt.MKV
                        } else {
                            onLog("[mux] MKV remux fallback -> saving lossless .TS (${muxRes.exceptionOrNull()?.message})")
                            finalTempFile = assembledFile
                            actualContainer = ContainerExt.TS
                        }
                    }
                    else -> {
                        val label = if (audioOnly) ".M4A" else ".MP4"
                        onLog("[mux] Remuxing stream into $label...")
                        val mp4Out = File(workDir, "output.${containerExt.effectiveExt(audioOnly)}")
                        val muxRes = MediaRemuxer.remuxToMp4(
                            inputFile = assembledFile,
                            outputFile = mp4Out,
                            audioOnly = audioOnly,
                            trimStartUs = localStartUs,
                            trimEndUs = localEndUs,
                            cancelFlag = cancelFlag,
                        ) { p ->
                            onProgress(0.85f + p * 0.13f, "Muxing $label (${(p * 100).toInt()}%)...")
                        }
                        if (muxRes.isSuccess) {
                            assembledFile.delete()
                            finalTempFile = mp4Out
                            actualContainer = ContainerExt.MP4
                        } else {
                            onLog("[mux] MP4 remux fallback -> saving lossless .TS (${muxRes.exceptionOrNull()?.message})")
                            finalTempFile = assembledFile
                            actualContainer = ContainerExt.TS
                        }
                    }
                }
            } else {
                // Direct MP4 / media clip stream download
                onLog("[download] Streaming direct media clip...")
                val rawMp4 = File(workDir, "direct.mp4")
                downloadDirectStream(
                    url = extracted.m3u8Url,
                    dst = rawMp4,
                    pauseFlag = pauseFlag,
                    cancelFlag = cancelFlag,
                    onProgress = { ratio, status ->
                        onProgress(ratio * 0.90f, status)
                    },
                )
                if (cancelFlag.get()) return@withContext Result.failure(IllegalStateException("Canceled"))

                val needsRemux = startSecs != null || endSecs != null || audioOnly || containerExt == ContainerExt.MKV
                if (!needsRemux) {
                    finalTempFile = rawMp4
                    actualContainer = ContainerExt.MP4
                } else if (containerExt == ContainerExt.MKV) {
                    val mkvOut = File(workDir, "output.mkv")
                    val muxRes = MediaRemuxer.remuxToMkv(
                        inputFile = rawMp4,
                        outputFile = mkvOut,
                        audioOnly = audioOnly,
                        trimStartUs = startSecs?.let { (it * 1_000_000.0).toLong() },
                        trimEndUs = endSecs?.let { (it * 1_000_000.0).toLong() },
                        cancelFlag = cancelFlag,
                    ) { p ->
                        onProgress(0.90f + p * 0.08f, "Muxing .MKV (${(p * 100).toInt()}%)...")
                    }
                    if (muxRes.isSuccess) {
                        rawMp4.delete()
                        finalTempFile = mkvOut
                        actualContainer = ContainerExt.MKV
                    } else {
                        finalTempFile = rawMp4
                        actualContainer = ContainerExt.MP4
                    }
                } else {
                    val mp4Out = File(workDir, "trimmed.${containerExt.effectiveExt(audioOnly)}")
                    val muxRes = MediaRemuxer.remuxToMp4(
                        inputFile = rawMp4,
                        outputFile = mp4Out,
                        audioOnly = audioOnly,
                        trimStartUs = startSecs?.let { (it * 1_000_000.0).toLong() },
                        trimEndUs = endSecs?.let { (it * 1_000_000.0).toLong() },
                        cancelFlag = cancelFlag,
                    ) { p ->
                        onProgress(0.90f + p * 0.08f, "Trimming clip (${(p * 100).toInt()}%)...")
                    }
                    if (muxRes.isSuccess) {
                        rawMp4.delete()
                        finalTempFile = mp4Out
                        actualContainer = ContainerExt.MP4
                    } else {
                        finalTempFile = rawMp4
                        actualContainer = ContainerExt.MP4
                    }
                }
            }

            if (cancelFlag.get()) return@withContext Result.failure(IllegalStateException("Canceled"))

            val finalExt = actualContainer.effectiveExt(audioOnly)
            val mimeType = actualContainer.effectiveMime(audioOnly)
            onProgress(0.98f, "Saving to device storage...")

            val saved = exportToDestination(
                context = context,
                sourceFile = finalTempFile,
                titleStem = titleStem,
                ext = finalExt,
                mimeType = mimeType,
                audioOnly = audioOnly,
                outputTreeUri = outputTreeUri,
            )
            onLog(">>> Saved VOD/Clip -> ${saved.displayPath} (${TimeUtils.formatBytes(finalTempFile.length())})")
            Result.success(saved)
        } catch (e: Exception) {
            Result.failure(e)
        } finally {
            workDir.deleteRecursively()
        }
    }

    private suspend fun downloadBytesWithRetry(
        url: String,
        pauseFlag: AtomicBoolean,
        cancelFlag: AtomicBoolean,
    ): ByteArray {
        var lastErr: Exception? = null
        for (attempt in 1..MAX_SEGMENT_RETRIES) {
            awaitWhilePaused(pauseFlag, cancelFlag)
            if (cancelFlag.get()) throw IllegalStateException("Canceled")
            try {
                val req = Request.Builder()
                    .url(url)
                    .header("Origin", "https://kick.com")
                    .header("Referer", "https://kick.com/")
                    .build()
                KickExtractor.sharedHttpClient.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) {
                        throw IOException("Segment HTTP ${resp.code}")
                    }
                    return resp.body?.bytes() ?: throw IOException("Empty segment body")
                }
            } catch (e: Exception) {
                lastErr = e
                if (cancelFlag.get()) throw IllegalStateException("Canceled")
                if (attempt < MAX_SEGMENT_RETRIES) {
                    delay(250L * attempt)
                }
            }
        }
        throw lastErr ?: IOException("Failed to download segment")
    }

    private suspend fun downloadSingleFileWithRetry(
        url: String,
        dst: File,
        pauseFlag: AtomicBoolean,
        cancelFlag: AtomicBoolean,
    ) {
        val bytes = downloadBytesWithRetry(url, pauseFlag, cancelFlag)
        dst.writeBytes(bytes)
    }

    private suspend fun downloadDirectStream(
        url: String,
        dst: File,
        pauseFlag: AtomicBoolean,
        cancelFlag: AtomicBoolean,
        onProgress: (Float, String) -> Unit,
    ) {
        val req = Request.Builder()
            .url(url)
            .header("Origin", "https://kick.com")
            .header("Referer", "https://kick.com/")
            .build()
        KickExtractor.sharedHttpClient.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) {
                throw IOException("Direct download failed with HTTP ${resp.code}")
            }
            val body = resp.body ?: throw IOException("Empty direct media body")
            val total = body.contentLength()
            val startMs = System.currentTimeMillis()
            var downloaded = 0L
            var lastEmit = 0L

            body.byteStream().use { input ->
                FileOutputStream(dst).use { out ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        awaitWhilePaused(pauseFlag, cancelFlag)
                        if (cancelFlag.get()) throw IllegalStateException("Canceled")
                        val n = input.read(buf)
                        if (n <= 0) break
                        out.write(buf, 0, n)
                        downloaded += n.toLong()
                        val now = System.currentTimeMillis()
                        if (now - lastEmit >= 100L) {
                            lastEmit = now
                            val elapsedSec = ((now - startMs).coerceAtLeast(1L)) / 1000.0
                            val speed = downloaded.toDouble() / elapsedSec
                            val ratio = if (total > 0L) (downloaded.toFloat() / total.toFloat()).coerceIn(0f, 1f) else 0.25f
                            val sizeText = if (total > 0L) {
                                "${TimeUtils.formatBytes(downloaded)} / ${TimeUtils.formatBytes(total)}"
                            } else {
                                TimeUtils.formatBytes(downloaded)
                            }
                            onProgress(ratio, "$sizeText · ${TimeUtils.formatSpeed(speed)}")
                        }
                    }
                }
            }
        }
    }

    private fun decryptAes128(
        data: ByteArray,
        key: ByteArray,
        ivHex: String?,
        mediaSequence: Long,
    ): ByteArray {
        val iv = if (!ivHex.isNullOrBlank()) {
            val cleaned = ivHex.removePrefix("0x").removePrefix("0X").padStart(32, '0')
            ByteArray(16) { i ->
                cleaned.substring(i * 2, i * 2 + 2).toInt(16).toByte()
            }
        } else {
            ByteBuffer.allocate(16).putLong(0L).putLong(mediaSequence).array()
        }
        val cipher = Cipher.getInstance("AES/CBC/PKCS5Padding")
        cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), IvParameterSpec(iv))
        return cipher.doFinal(data)
    }

    private fun exportToDestination(
        context: Context,
        sourceFile: File,
        titleStem: String,
        ext: String,
        mimeType: String,
        audioOnly: Boolean,
        outputTreeUri: String,
    ): SavedMediaResult {
        // 1. User-selected SAF custom folder
        if (outputTreeUri.isNotBlank()) {
            val treeUri = Uri.parse(outputTreeUri)
            val treeDoc = DocumentFile.fromTreeUri(context, treeUri)
            if (treeDoc != null && treeDoc.canWrite()) {
                var fileName = "$titleStem.$ext"
                var idx = 1
                while (treeDoc.findFile(fileName) != null && idx < 1000) {
                    fileName = "$titleStem ($idx).$ext"
                    idx++
                }
                val outDoc = treeDoc.createFile(mimeType, fileName)
                    ?: throw IOException("Could not create '$fileName' in chosen output folder")
                context.contentResolver.openOutputStream(outDoc.uri)?.use { out ->
                    FileInputStream(sourceFile).use { it.copyTo(out) }
                } ?: throw IOException("Could not open output stream for '$fileName'")
                val folderName = treeDoc.name ?: "Custom Folder"
                return SavedMediaResult(
                    displayPath = "$folderName/$fileName",
                    contentUri = outDoc.uri.toString(),
                    filePath = null,
                    mimeType = mimeType,
                )
            }
        }

        // 2. Android 10+ MediaStore (Movies/5KD or Music/5KD — zero storage permission needed)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val baseDir = if (audioOnly) Environment.DIRECTORY_MUSIC else Environment.DIRECTORY_MOVIES
            val relPath = "$baseDir/5KD/"
            val collection = if (audioOnly) {
                MediaStore.Audio.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            } else {
                MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            }
            val fileName = "$titleStem.$ext"
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, fileName)
                put(MediaStore.MediaColumns.MIME_TYPE, mimeType)
                put(MediaStore.MediaColumns.RELATIVE_PATH, relPath)
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val resolver = context.contentResolver
            val insertedUri = resolver.insert(collection, values)
                ?: throw IOException("Failed to create MediaStore entry for $fileName")
            try {
                resolver.openOutputStream(insertedUri)?.use { out ->
                    FileInputStream(sourceFile).use { it.copyTo(out) }
                } ?: throw IOException("Failed to write to MediaStore URI")
                val doneValues = ContentValues().apply {
                    put(MediaStore.MediaColumns.IS_PENDING, 0)
                }
                resolver.update(insertedUri, doneValues, null, null)
                return SavedMediaResult(
                    displayPath = "$relPath$fileName",
                    contentUri = insertedUri.toString(),
                    filePath = null,
                    mimeType = mimeType,
                )
            } catch (e: Exception) {
                resolver.delete(insertedUri, null, null)
                throw e
            }
        }

        // 3. Android 8–9 fallback (public Movies/5KD or app external Movies/5KD)
        val type = if (audioOnly) Environment.DIRECTORY_MUSIC else Environment.DIRECTORY_MOVIES
        @Suppress("DEPRECATION")
        val publicDir = File(Environment.getExternalStoragePublicDirectory(type), "5KD")
        val targetDir = if ((publicDir.exists() || publicDir.mkdirs()) && publicDir.canWrite()) {
            publicDir
        } else {
            File(context.getExternalFilesDir(type) ?: context.filesDir, "5KD").apply { mkdirs() }
        }
        var targetFile = File(targetDir, "$titleStem.$ext")
        var idx = 1
        while (targetFile.exists() && idx < 1000) {
            targetFile = File(targetDir, "$titleStem ($idx).$ext")
            idx++
        }
        FileInputStream(sourceFile).use { input ->
            FileOutputStream(targetFile).use { output -> input.copyTo(output) }
        }
        MediaScannerConnection.scanFile(context, arrayOf(targetFile.absolutePath), arrayOf(mimeType), null)
        return SavedMediaResult(
            displayPath = targetFile.absolutePath,
            contentUri = null,
            filePath = targetFile.absolutePath,
            mimeType = mimeType,
        )
    }
}
