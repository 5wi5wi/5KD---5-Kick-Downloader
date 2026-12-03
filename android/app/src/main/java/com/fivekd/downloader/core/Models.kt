package com.fivekd.downloader.core

import java.util.concurrent.atomic.AtomicBoolean

const val CHROME_UA =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

const val MAX_TERMINAL_LOGS = 1500
const val MAX_COMPLETED_DOWNLOADS = 200

enum class AppTab(val label: String) {
    DOWNLOADS("Downloads"),
    TERMINAL("Terminal"),
    COMPLETED("Completed"),
    ABOUT("About"),
}

enum class Resolution(
    val label: String,
    val shortLabel: String,
    val maxHeight: Int?,
    val maxFps: Double?,
) {
    R1080P60("1080p60 (Source)", "1080p60", 1080, 60.5),
    R1080P("1080p", "1080p", 1080, null),
    R720P60("720p60", "720p60", 720, 60.5),
    R720P("720p", "720p", 720, null),
    R480P("480p", "480p", 480, null),
    R360P("360p", "360p", 360, null),
    AUDIO_ONLY("Audio Only", "Audio", null, null);

    companion object {
        fun fromShortLabel(raw: String?): Resolution =
            entries.firstOrNull { it.shortLabel.equals(raw?.trim(), ignoreCase = true) }
                ?: R1080P60
    }
}

enum class ContainerExt(
    val ext: String,
    val dotUpper: String,
    val upper: String,
    val mimeType: String,
) {
    MP4("mp4", ".MP4", "MP4", "video/mp4"),
    MKV("mkv", ".MKV", "MKV", "video/x-matroska"),
    TS("ts", ".TS", "TS", "video/mp2t");

    fun effectiveExt(audioOnly: Boolean): String =
        if (audioOnly && this == MP4) "m4a" else ext

    fun effectiveMime(audioOnly: Boolean): String = when {
        audioOnly && this == MP4 -> "audio/mp4"
        audioOnly && this == MKV -> "audio/x-matroska"
        audioOnly && this == TS -> "video/mp2t"
        else -> mimeType
    }

    companion object {
        fun fromExt(raw: String?): ContainerExt =
            entries.firstOrNull { it.ext.equals(raw?.trim(), ignoreCase = true) }
                ?: MP4
    }
}

data class StreamVariantMeta(
    val label: String,
    val height: Int,
    val fps: Double?,
    val bandwidthBps: Long,
    val uri: String = "",
)

data class HlsSegmentEntry(
    val index: Int,
    val startSecs: Double,
    val durationSecs: Double,
    val url: String,
    val keyUri: String? = null,
    val keyIvHex: String? = null,
    val mediaSequence: Long = 0L,
)

data class ExtractedVodMeta(
    val m3u8Url: String,
    val channelSlug: String,
    val sessionTitle: String,
    val durationFormatted: String,
    val durationSecs: Double?,
    val sourceType: String,
    val thumbnailUrl: String? = null,
    val publishedAt: String? = null,
    val category: String? = null,
    val views: Long? = null,
    val isClip: Boolean = false,
    val variants: List<StreamVariantMeta> = emptyList(),
    val previewStreamUrl: String? = null,
    val previewSegments: List<HlsSegmentEntry> = emptyList(),
)

sealed interface VodPreviewState {
    data object Idle : VodPreviewState
    data class Loading(val url: String) : VodPreviewState
    data class Ready(val sourceUrl: String, val meta: ExtractedVodMeta) : VodPreviewState
    data class Error(val url: String, val message: String) : VodPreviewState
}

enum class DownloadStatus(val label: String) {
    ACTIVE("Downloading"),
    COMPLETED("Completed"),
    FAILED("Failed"),
    CANCELED("Canceled"),
}

data class DownloadItem(
    val id: Int,
    val title: String,
    val url: String,
    val outputDisplay: String,
    val savedUri: String? = null,
    val savedFilePath: String? = null,
    val mimeType: String = "video/mp4",
    val specs: String,
    val progress: Float = 0f,
    val statusText: String,
    val lastStatusText: String = statusText,
    val status: DownloadStatus = DownloadStatus.ACTIVE,
    val paused: Boolean = false,
    val pauseFlag: AtomicBoolean = AtomicBoolean(false),
    val cancelFlag: AtomicBoolean = AtomicBoolean(false),
)

data class UpdateReleaseInfo(
    val tagName: String,
    val assetName: String,
    val downloadUrl: String,
    val expectedSha256: String,
    val assetSize: Long,
    val releaseNotes: String,
)

sealed interface UpdateState {
    data object Idle : UpdateState
    data object Checking : UpdateState
    data class UpToDate(val version: String) : UpdateState
    data class Available(val info: UpdateReleaseInfo) : UpdateState
    data class Downloading(
        val tagName: String,
        val assetName: String,
        val downloaded: Long,
        val total: Long,
    ) : UpdateState
    data class ReadyToInstall(val tagName: String, val apkFilePath: String) : UpdateState
    data class Error(val message: String) : UpdateState
}
