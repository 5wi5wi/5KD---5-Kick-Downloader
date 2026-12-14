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
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicLong
import org.json.JSONArray
import org.json.JSONObject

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
    private const val HISTORY_FILE = "download_history.json"

    private val nextId = AtomicLong(1L)
    @Volatile
    private var initialized = false
    @Volatile
    private var historyFile: File? = null
    @Volatile
    private var historyLoaded = false
    private val historyWriter = Executors.newSingleThreadExecutor()

    private val _activeDownloads = MutableStateFlow<List<DownloadTaskItem>>(emptyList())
    val activeDownloads: StateFlow<List<DownloadTaskItem>> = _activeDownloads.asStateFlow()

    private val _completedDownloads = MutableStateFlow<List<DownloadTaskItem>>(emptyList())
    val completedDownloads: StateFlow<List<DownloadTaskItem>> = _completedDownloads.asStateFlow()

    private val _logs = MutableStateFlow<List<String>>(emptyList())
    val logs: StateFlow<List<String>> = _logs.asStateFlow()

    private val _logSequence = MutableStateFlow(0L)
    val logSequence: StateFlow<Long> = _logSequence.asStateFlow()

    private val _outputFolderLabel = MutableStateFlow("Downloads/5KD")
    val outputFolderLabel: StateFlow<String> = _outputFolderLabel.asStateFlow()

    private val _selectedResolution = MutableStateFlow("1080p60")
    val selectedResolution: StateFlow<String> = _selectedResolution.asStateFlow()

    private val _selectedContainer = MutableStateFlow("MP4")
    val selectedContainer: StateFlow<String> = _selectedContainer.asStateFlow()

    private val _checkUpdatesOnLaunch = MutableStateFlow(true)
    val checkUpdatesOnLaunch: StateFlow<Boolean> = _checkUpdatesOnLaunch.asStateFlow()

    @Volatile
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
            loadHistory(context)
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
        _logSequence.update { it + 1 }
    }

    fun clearLogs() {
        _logs.value = emptyList()
        _logSequence.update { it + 1 }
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
            persistHistory()
        }
    }

    fun clearCompleted() {
        _completedDownloads.value = emptyList()
        persistHistory()
    }

    /**
     * Restores the completed list and the id counter from `filesDir`, so history survives
     * process death and not just configuration changes.
     */
    private fun loadHistory(context: Context) {
        val file = File(context.filesDir, HISTORY_FILE)
        historyFile = file
        historyLoaded = true
        if (!file.exists()) return
        val root = try {
            JSONObject(file.readText())
        } catch (_: Throwable) {
            return
        }
        val restored = parseHistory(root)
        if (restored.completed.isNotEmpty()) {
            _completedDownloads.value = restored.completed
        }
        nextId.set(maxOf(nextId.get(), restored.nextId))
    }

    /** Writes history off the main thread; the temp file keeps a torn write from corrupting it. */
    private fun persistHistory() {
        // Never write before init() has had a chance to read the existing file.
        if (!historyLoaded) return
        val file = historyFile ?: return
        val snapshot = _completedDownloads.value
        val next = nextId.get()
        historyWriter.execute {
            try {
                val temp = File(file.parentFile, file.name + ".tmp")
                temp.writeText(historyToJson(snapshot, next).toString())
                if (!temp.renameTo(file)) {
                    file.delete()
                    temp.renameTo(file)
                }
            } catch (_: Throwable) {
                // History is best-effort; a failed write must never break a download.
            }
        }
    }

    internal data class RestoredHistory(
        val completed: List<DownloadTaskItem>,
        val nextId: Long
    )

    internal fun historyToJson(items: List<DownloadTaskItem>, nextId: Long): JSONObject {
        val array = JSONArray()
        for (item in items) {
            array.put(itemToJson(item))
        }
        return JSONObject().apply {
            put("nextId", nextId)
            put("completed", array)
        }
    }

    internal fun parseHistory(root: JSONObject): RestoredHistory {
        val array = root.optJSONArray("completed") ?: JSONArray()
        val completed = ArrayList<DownloadTaskItem>(array.length())
        for (index in 0 until array.length()) {
            val entry = array.optJSONObject(index) ?: continue
            completed.add(itemFromJson(entry))
        }
        val bounded = completed.take(MAX_COMPLETED)
        val highestId = bounded.maxOfOrNull { it.id } ?: 0L
        return RestoredHistory(
            completed = bounded,
            nextId = maxOf(root.optLong("nextId", 1L), highestId + 1L)
        )
    }

    private fun itemToJson(item: DownloadTaskItem): JSONObject = JSONObject().apply {
        put("id", item.id)
        put("title", item.title)
        put("url", item.url)
        put("streamUrl", item.streamUrl)
        put("resolution", item.resolution)
        put("containerExt", item.containerExt)
        put("startSecs", item.startSecs)
        put("endSecs", item.endSecs)
        put("progress", item.progress.toDouble())
        put("statusText", item.statusText)
        put("status", item.status.name)
        put("savedLocation", item.savedLocation ?: JSONObject.NULL)
        put("savedUri", item.savedUri ?: JSONObject.NULL)
        put("savedMimeType", item.savedMimeType ?: JSONObject.NULL)
    }

    private fun itemFromJson(entry: JSONObject): DownloadTaskItem = DownloadTaskItem(
        id = entry.optLong("id"),
        title = entry.optString("title"),
        url = entry.optString("url"),
        streamUrl = entry.optString("streamUrl"),
        resolution = entry.optString("resolution", "1080p60"),
        containerExt = entry.optString("containerExt", "MP4"),
        startSecs = entry.optDouble("startSecs", -1.0),
        endSecs = entry.optDouble("endSecs", -1.0),
        progress = entry.optDouble("progress", 0.0).toFloat(),
        statusText = entry.optString("statusText", "Completed"),
        status = runCatching { DownloadStatus.valueOf(entry.optString("status")) }
            .getOrDefault(DownloadStatus.COMPLETED),
        savedLocation = entry.stringOrNull("savedLocation"),
        savedUri = entry.stringOrNull("savedUri"),
        savedMimeType = entry.stringOrNull("savedMimeType")
    )

    private fun JSONObject.stringOrNull(key: String): String? =
        if (isNull(key)) null else optString(key).takeIf { it.isNotEmpty() }

    private val unsafeFilenameChars = Regex("[\\\\/:*?\"<>|\\p{Cntrl}]")
    private val windowsReservedNames = setOf(
        "CON", "PRN", "AUX", "NUL",
        "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
        "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"
    )

    /** Keeps Unicode letters/digits (Arabic, CJK, ...) but strips path-unsafe and Windows-hostile characters. */
    fun sanitizeFilename(name: String): String {
        val cleaned = name
            .replace(unsafeFilenameChars, "_")
            .replace(Regex("\\s+"), " ")
            .trim()
            .take(80)
            .trim('.', ' ')
        if (cleaned.isEmpty()) return "kick_vod_${System.currentTimeMillis()}"
        val stem = cleaned.substringBefore('.').uppercase()
        return if (stem in windowsReservedNames) "_$cleaned" else cleaned
    }

    private fun MediaFormat.intOr(key: String): Int =
        try {
            if (containsKey(key)) getInteger(key) else 0
        } catch (_: Exception) {
            0
        }

    /**
     * Rebases a sample time on [baseUs] for MediaMuxer. Audio PTS are additionally forced
     * strictly increasing because MPEG-TS segment boundaries repeat AAC timestamps, and
     * MediaMuxer throws on non-increasing audio. Video is never clamped: that would reorder
     * B-frames, so it only loses its negative lead-in.
     */
    internal fun muxerPts(timeUs: Long, baseUs: Long, isAudio: Boolean, prevAudioPts: Long?): Long {
        val rebased = (timeUs - baseUs).coerceAtLeast(0L)
        if (!isAudio) return rebased
        return if (prevAudioPts != null && rebased <= prevAudioPts) prevAudioPts + 1L else rebased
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
            val mux = MediaMuxer(mp4File.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            muxer = mux

            // One access unit must fit the buffer; TS samples blow past a fixed 1 MB.
            var maxInputSize = 4 * 1024 * 1024
            val trackMapV = HashMap<Int, Int>()
            val isAudioTrackV = HashSet<Int>()
            for (i in 0 until extractorV.trackCount) {
                val format = extractorV.getTrackFormat(i)
                val mime = format.getString(MediaFormat.KEY_MIME) ?: continue
                addLog("[muxer] Primary track $i: $mime")
                maxInputSize = maxOf(maxInputSize, format.intOr(MediaFormat.KEY_MAX_INPUT_SIZE))
                if (mime.startsWith("video/") || (extractorA == null && mime.startsWith("audio/"))) {
                    extractorV.selectTrack(i)
                    val mTrack = mux.addTrack(format)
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
                    maxInputSize = maxOf(maxInputSize, format.intOr(MediaFormat.KEY_MAX_INPUT_SIZE))
                    if (mime.startsWith("audio/")) {
                        extractorA.selectTrack(i)
                        trackMapA[i] = mux.addTrack(format)
                    }
                }
            }

            if (trackMapV.isEmpty() && trackMapA.isEmpty()) return false

            val audioTracks = isAudioTrackV.toMutableSet()
            audioTracks.addAll(trackMapA.values)

            mux.start()
            val info = MediaCodec.BufferInfo()
            var videoSamples = 0
            var audioSamples = 0

            // Hold one pending sample per extractor so both tracks interleave by PTS.
            class PendingSource(val extractor: MediaExtractor, val trackMap: Map<Int, Int>) {
                val buffer: ByteBuffer = ByteBuffer.allocate(maxInputSize)
                var hasSample = false
                var trackIndex = -1
                var size = 0
                var timeUs = 0L
                var flags = 0

                fun advance() {
                    hasSample = false
                    while (true) {
                        buffer.clear()
                        val read = extractor.readSampleData(buffer, 0)
                        if (read < 0) return
                        val track = extractor.sampleTrackIndex
                        val sampleFlags = extractor.sampleFlags
                        val time = extractor.sampleTime
                        extractor.advance()
                        if (trackMap[track] == null) continue
                        if ((sampleFlags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0) continue
                        trackIndex = track
                        size = read
                        timeUs = time
                        flags = sampleFlags
                        buffer.position(0)
                        buffer.limit(read)
                        hasSample = true
                        return
                    }
                }
            }

            val sources = mutableListOf(PendingSource(extractorV, trackMapV))
            if (extractorA != null && trackMapA.isNotEmpty()) {
                sources.add(PendingSource(extractorA, trackMapA))
            }
            sources.forEach { it.advance() }

            // MediaMuxer rejects negative PTS: rebase every track on the earliest sample.
            val baseUs = sources.filter { it.hasSample }.minOfOrNull { it.timeUs } ?: 0L

            val videoSource = sources[0]
            val audioSource = sources.getOrNull(1)
            val lastAudioPts = HashMap<Int, Long>()
            while (true) {
                val pick = when {
                    videoSource.hasSample && (audioSource == null || !audioSource.hasSample ||
                        videoSource.timeUs <= audioSource.timeUs) -> videoSource
                    audioSource?.hasSample == true -> audioSource
                    else -> break
                }
                val muxerTrack = pick.trackMap[pick.trackIndex]
                if (muxerTrack == null) {
                    pick.advance()
                    continue
                }
                info.offset = 0
                info.size = pick.size
                val isAudio = audioTracks.contains(muxerTrack)
                val pts = muxerPts(pick.timeUs, baseUs, isAudio, lastAudioPts[muxerTrack])
                if (isAudio) lastAudioPts[muxerTrack] = pts
                info.presentationTimeUs = pts
                info.flags = pick.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME
                mux.writeSampleData(muxerTrack, pick.buffer, info)
                if (isAudio) audioSamples++ else videoSamples++
                pick.advance()
            }

            mux.stop()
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
                    try {
                        val out = context.contentResolver.openOutputStream(target.uri)
                            ?: throw IOException("Cannot open $displayName for writing")
                        out.use { o ->
                            FileInputStream(sourceFile).use { input ->
                                input.copyTo(o)
                            }
                        }
                    } catch (e: Exception) {
                        runCatching { target.delete() }
                        throw e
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
            val resolver = context.contentResolver
            var pendingUri: Uri? = null
            try {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, displayName)
                    put(MediaStore.Downloads.MIME_TYPE, mimeType)
                    put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/5KD")
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                if (uri != null) {
                    pendingUri = uri
                    val out = resolver.openOutputStream(uri)
                        ?: throw IOException("Cannot open $displayName for writing")
                    out.use { o ->
                        FileInputStream(sourceFile).use { input ->
                            input.copyTo(o)
                        }
                    }
                    values.clear()
                    values.put(MediaStore.Downloads.IS_PENDING, 0)
                    resolver.update(uri, values, null, null)
                    pendingUri = null
                    return ExportedMediaResult(
                        displayLocation = "Downloads/5KD/$displayName",
                        contentUri = uri.toString(),
                        mimeType = mimeType
                    )
                }
            } catch (e: Exception) {
                // Roll back the IS_PENDING=1 row so a failed write does not leak a 0-byte entry.
                pendingUri?.let { runCatching { resolver.delete(it, null, null) } }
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
