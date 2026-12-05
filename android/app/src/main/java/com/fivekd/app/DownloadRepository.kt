package com.fivekd.app

import android.content.ContentValues
import android.content.Context
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import androidx.documentfile.provider.DocumentFile
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import java.io.File
import java.io.FileInputStream
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicLong

enum class DownloadStatus {
    ACTIVE,
    PAUSED,
    COMPLETED,
    FAILED,
    CANCELED
}

data class DownloadTaskItem(
    val id: Long,
    val title: String,
    val url: String,
    val streamUrl: String,
    val resolution: String,
    val containerExt: String,
    val startSecs: Double,
    val endSecs: Double,
    val progress: Float = 0f,
    val statusText: String = "Queued...",
    val status: DownloadStatus = DownloadStatus.ACTIVE,
    val savedLocation: String? = null,
    val savedUri: String? = null,
    val savedMimeType: String? = null
)

data class ExportedMediaResult(
    val displayLocation: String,
    val contentUri: String?,
    val mimeType: String
)

object DownloadRepository {
    private const val MAX_LOGS = 1500
    private const val MAX_COMPLETED = 200
    private const val PREFS_NAME = "fivekd_prefs"
    private const val KEY_SAF_URI = "saf_tree_uri"
    private const val KEY_SAF_LABEL = "saf_tree_label"
    private const val KEY_RESOLUTION = "selected_resolution"
    private const val KEY_CONTAINER = "selected_container"
    private const val KEY_CHECK_UPDATES = "check_updates_on_launch"

    private val nextId = AtomicLong(1L)
    @Volatile
    private var initialized = false

    private val _activeDownloads = MutableStateFlow<List<DownloadTaskItem>>(emptyList())
    val activeDownloads: StateFlow<List<DownloadTaskItem>> = _activeDownloads.asStateFlow()

    private val _completedDownloads = MutableStateFlow<List<DownloadTaskItem>>(emptyList())
    val completedDownloads: StateFlow<List<DownloadTaskItem>> = _completedDownloads.asStateFlow()

    private val _logs = MutableStateFlow<List<String>>(emptyList())
    val logs: StateFlow<List<String>> = _logs.asStateFlow()

    private val _outputFolderLabel = MutableStateFlow("Downloads/5KD")
    val outputFolderLabel: StateFlow<String> = _outputFolderLabel.asStateFlow()

    private val _selectedResolution = MutableStateFlow("1080p60")
    val selectedResolution: StateFlow<String> = _selectedResolution.asStateFlow()

    private val _selectedContainer = MutableStateFlow("MP4")
    val selectedContainer: StateFlow<String> = _selectedContainer.asStateFlow()

    private val _checkUpdatesOnLaunch = MutableStateFlow(true)
    val checkUpdatesOnLaunch: StateFlow<Boolean> = _checkUpdatesOnLaunch.asStateFlow()

    private var safTreeUri: Uri? = null

    fun init(context: Context) {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val uriStr = prefs.getString(KEY_SAF_URI, null)
        val label = prefs.getString(KEY_SAF_LABEL, null)
        if (!uriStr.isNullOrBlank()) {
            safTreeUri = Uri.parse(uriStr)
            _outputFolderLabel.value = label ?: "Custom Folder (SAF)"
        } else {
            safTreeUri = null
            _outputFolderLabel.value = "Downloads/5KD"
        }

        prefs.getString(KEY_RESOLUTION, null)?.takeIf { it.isNotBlank() }?.let {
            _selectedResolution.value = it
        }
        prefs.getString(KEY_CONTAINER, null)?.takeIf { it == "MP4" || it == "MKV" || it == "TS" }?.let {
            _selectedContainer.value = it
        }
        _checkUpdatesOnLaunch.value = prefs.getBoolean(KEY_CHECK_UPDATES, true)

        if (!initialized) {
            initialized = true
            val ver = try {
                context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: "1.0.0"
            } catch (_: Throwable) {
                "1.0.0"
            }
            addLog("[info] 5KD - 5wi's Kick Downloader ($ver) initialized.")
            addLog("[info] Integrated Kick VOD Extractor ready.")
            addLog("[config] Output destination: ${_outputFolderLabel.value}")
        }
    }

    fun setSelectedResolution(context: Context, res: String) {
        _selectedResolution.value = res
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_RESOLUTION, res)
            .apply()
    }

    fun setSelectedContainer(context: Context, container: String) {
        _selectedContainer.value = container
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_CONTAINER, container)
            .apply()
    }

    fun setCheckUpdatesOnLaunch(context: Context, enabled: Boolean) {
        _checkUpdatesOnLaunch.value = enabled
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(KEY_CHECK_UPDATES, enabled)
            .apply()
    }

    fun setSafTreeUri(context: Context, uri: Uri?) {
        safTreeUri = uri
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        if (uri == null) {
            prefs.edit().remove(KEY_SAF_URI).remove(KEY_SAF_LABEL).apply()
            _outputFolderLabel.value = "Downloads/5KD"
            addLog("[config] Reset output destination to Downloads/5KD")
        } else {
            val doc = DocumentFile.fromTreeUri(context, uri)
            val label = doc?.name?.let { "SAF: $it" } ?: "Custom Folder (SAF)"
            prefs.edit()
                .putString(KEY_SAF_URI, uri.toString())
                .putString(KEY_SAF_LABEL, label)
                .apply()
            _outputFolderLabel.value = label
            addLog("[config] Saved output destination: $label")
        }
    }

    fun allocateId(): Long = nextId.getAndIncrement()

    fun addLog(line: String) {
        _logs.update { current ->
            val next = current + line
            if (next.size > MAX_LOGS) next.drop(next.size - MAX_LOGS) else next
        }
    }

    fun clearLogs() {
        _logs.value = emptyList()
    }

    fun addActive(item: DownloadTaskItem) {
        _activeDownloads.update { listOf(item) + it }
    }

    fun updateProgress(id: Long, progress: Float, statusText: String) {
        _activeDownloads.update { list ->
            list.map { item ->
                if (item.id == id) item.copy(progress = progress, statusText = statusText) else item
            }
        }
    }

    fun setPaused(id: Long, paused: Boolean) {
        _activeDownloads.update { list ->
            list.map { item ->
                if (item.id == id) {
                    item.copy(
                        status = if (paused) DownloadStatus.PAUSED else DownloadStatus.ACTIVE,
                        statusText = if (paused) "Paused" else item.statusText
                    )
                } else {
                    item
                }
            }
        }
    }

    fun finishItem(
        id: Long,
        status: DownloadStatus,
        message: String,
        savedLocation: String?,
        savedUri: String? = null,
        savedMimeType: String? = null
    ) {
        var finished: DownloadTaskItem? = null
        _activeDownloads.update { list ->
            val remaining = mutableListOf<DownloadTaskItem>()
            for (item in list) {
                if (item.id == id) {
                    finished = item.copy(
                        progress = if (status == DownloadStatus.COMPLETED) 1f else item.progress,
                        status = status,
                        statusText = message,
                        savedLocation = savedLocation,
                        savedUri = savedUri,
                        savedMimeType = savedMimeType
                    )
                } else {
                    remaining.add(item)
                }
            }
            remaining
        }
        finished?.let { item ->
            _completedDownloads.update { (listOf(item) + it).take(MAX_COMPLETED) }
        }
    }

    fun clearCompleted() {
        _completedDownloads.value = emptyList()
    }

    fun sanitizeFilename(name: String): String {
        val cleaned = name.replace(Regex("[^a-zA-Z0-9._\\- ]"), "_").trim()
        return cleaned.ifEmpty { "kick_vod_${System.currentTimeMillis()}" }.take(80)
    }

    /**
     * Remuxes an MPEG-TS file (plus optional separate HLS audio track) to MP4 using Android's
     * built-in MediaExtractor + MediaMuxer.
     */
    fun tryRemuxTsToMp4(tsFile: File, audioFile: File?, mp4File: File): Boolean {
        val extractorV = MediaExtractor()
        val extractorA = if (audioFile != null && audioFile.exists() && audioFile.length() > 0L) {
            MediaExtractor()
        } else {
            null
        }
        var muxer: MediaMuxer? = null
        return try {
            extractorV.setDataSource(tsFile.absolutePath)
            muxer = MediaMuxer(mp4File.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)

            val trackMapV = HashMap<Int, Int>()
            val isAudioTrackV = HashSet<Int>()
            for (i in 0 until extractorV.trackCount) {
                val format = extractorV.getTrackFormat(i)
                val mime = format.getString(MediaFormat.KEY_MIME) ?: continue
                addLog("[muxer] Primary track $i: $mime")
                if (mime.startsWith("video/") || (extractorA == null && mime.startsWith("audio/"))) {
                    extractorV.selectTrack(i)
                    val mTrack = muxer.addTrack(format)
                    trackMapV[i] = mTrack
                    if (mime.startsWith("audio/")) isAudioTrackV.add(mTrack)
                }
            }

            val trackMapA = HashMap<Int, Int>()
            if (extractorA != null) {
                extractorA.setDataSource(audioFile!!.absolutePath)
                for (i in 0 until extractorA.trackCount) {
                    val format = extractorA.getTrackFormat(i)
                    val mime = format.getString(MediaFormat.KEY_MIME) ?: continue
                    addLog("[muxer] Audio track $i: $mime")
                    if (mime.startsWith("audio/")) {
                        extractorA.selectTrack(i)
                        trackMapA[i] = muxer.addTrack(format)
                    }
                }
            }

            if (trackMapV.isEmpty() && trackMapA.isEmpty()) return false

            muxer.start()
            val buffer = ByteBuffer.allocate(1024 * 1024)
            val info = MediaCodec.BufferInfo()
            val lastPtsMap = HashMap<Int, Long>()
            var videoSamples = 0
            var audioSamples = 0

            fun drainExtractor(ext: MediaExtractor, map: Map<Int, Int>, forceAudio: Boolean) {
                while (true) {
                    info.offset = 0
                    val sampleSize = ext.readSampleData(buffer, 0)
                    if (sampleSize < 0) break
                    val trackIndex = ext.sampleTrackIndex
                    val muxerTrack = map[trackIndex]
                    val flags = ext.sampleFlags
                    if (muxerTrack != null && (flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) == 0) {
                        val rawPts = ext.sampleTime.coerceAtLeast(0L)
                        val prev = lastPtsMap[muxerTrack]
                        val pts = if (prev != null && rawPts <= prev) prev + 1L else rawPts
                        lastPtsMap[muxerTrack] = pts
                        info.size = sampleSize
                        info.presentationTimeUs = pts
                        info.flags = flags and MediaCodec.BUFFER_FLAG_KEY_FRAME
                        muxer.writeSampleData(muxerTrack, buffer, info)
                        if (forceAudio || isAudioTrackV.contains(muxerTrack)) {
                            audioSamples++
                        } else {
                            videoSamples++
                        }
                    }
                    ext.advance()
                }
            }

            drainExtractor(extractorV, trackMapV, false)
            if (extractorA != null && trackMapA.isNotEmpty()) {
                drainExtractor(extractorA, trackMapA, true)
            }

            muxer.stop()
            addLog("[muxer] Muxed MP4: video=$videoSamples audio=$audioSamples samples")
            true
        } catch (e: Exception) {
            addLog("[muxer] MP4 remux skipped (${e.message}), saving as .ts")
            mp4File.delete()
            false
        } finally {
            try {
                muxer?.release()
            } catch (_: Exception) {
            }
            try {
                extractorV.release()
            } catch (_: Exception) {
            }
            try {
                extractorA?.release()
            } catch (_: Exception) {
            }
        }
    }

    /** Remuxes MPEG-TS (plus optional separate HLS audio) to Matroska. */
    fun tryRemuxTsToMkv(tsFile: File, audioFile: File?, mkvFile: File): Boolean =
        MatroskaMuxer.remux(tsFile, audioFile, mkvFile, ::addLog)

    /**
     * Saves a downloaded local file into Android Scoped Storage (user-picked SAF folder or MediaStore Downloads/5KD).
     */
    fun exportToScopedStorage(
        context: Context,
        sourceFile: File,
        displayName: String,
        mimeType: String
    ): ExportedMediaResult {
        val treeUri = safTreeUri
        if (treeUri != null) {
            val dir = DocumentFile.fromTreeUri(context, treeUri)
            if (dir != null && dir.canWrite()) {
                val target = dir.createFile(mimeType, displayName)
                if (target != null) {
                    context.contentResolver.openOutputStream(target.uri)?.use { out ->
                        FileInputStream(sourceFile).use { input ->
                            input.copyTo(out)
                        }
                    }
                    val folderName = dir.name ?: "SAF"
                    return ExportedMediaResult(
                        displayLocation = "$folderName/$displayName",
                        contentUri = target.uri.toString(),
                        mimeType = mimeType
                    )
                }
            }
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            try {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, displayName)
                    put(MediaStore.Downloads.MIME_TYPE, mimeType)
                    put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/5KD")
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val resolver = context.contentResolver
                val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                if (uri != null) {
                    resolver.openOutputStream(uri)?.use { out ->
                        FileInputStream(sourceFile).use { input ->
                            input.copyTo(out)
                        }
                    }
                    values.clear()
                    values.put(MediaStore.Downloads.IS_PENDING, 0)
                    resolver.update(uri, values, null, null)
                    return ExportedMediaResult(
                        displayLocation = "Downloads/5KD/$displayName",
                        contentUri = uri.toString(),
                        mimeType = mimeType
                    )
                }
            } catch (e: Exception) {
                addLog("[storage] MediaStore fallback: ${e.message}")
            }
        }

        val fallbackDir = File(
            context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS),
            "5KD"
        ).apply { mkdirs() }
        val dest = File(fallbackDir, displayName)
        sourceFile.copyTo(dest, overwrite = true)
        return ExportedMediaResult(
            displayLocation = dest.absolutePath,
            contentUri = null,
            mimeType = mimeType
        )
    }
}
