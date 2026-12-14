package com.fivekd.app

import android.content.Context
import androidx.compose.runtime.mutableStateOf
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * Screen state and in-flight work that must outlive a configuration change (rotation,
 * foldable resize, desktop-mode window resize). Extraction and update checks run on
 * [viewModelScope] so recreating the composition neither cancels nor restarts them.
 */
class MainViewModel : ViewModel() {
    val currentTab = mutableStateOf(AppTab.DOWNLOADS)
    val urlInput = mutableStateOf("")
    val startHms = mutableStateOf("")
    val endHms = mutableStateOf("")
    val previewState = mutableStateOf<VodPreviewState>(VodPreviewState.Idle)
    val updateState = mutableStateOf<UpdateCheckState>(UpdateCheckState.Idle)
    val updateBannerDismissed = mutableStateOf(false)
    val retryingIds = mutableStateOf<Set<Long>>(emptySet())

    /** Set right before a programmatic [urlInput] write so the debounce effect skips it. */
    var skipNextAutoDebounce = false

    private var previewRequestId = 0L

    /**
     * Retry outlives card scroll/tab switches and ignores duplicate taps. A failed
     * download usually carries an expired signed manifest, so re-extract first.
     */
    fun retryDownload(context: Context, item: DownloadTaskItem) {
        if (item.id in retryingIds.value) return
        retryingIds.value = retryingIds.value + item.id
        viewModelScope.launch {
            try {
                val freshStreamUrl = withContext(Dispatchers.IO) {
                    try {
                        val root = JSONObject(RustBridge.extractVodInfo(item.url))
                        if (root.optBoolean("ok", false)) {
                            root.optJSONObject("meta")
                                ?.optString("m3u8_url", "")
                                ?.takeIf { it.startsWith("http") }
                        } else {
                            null
                        }
                    } catch (_: Throwable) {
                        null
                    }
                }
                DownloadForegroundService.enqueueDownload(
                    context = context.applicationContext,
                    title = item.title,
                    url = item.url,
                    streamUrl = freshStreamUrl ?: item.streamUrl,
                    resolution = item.resolution,
                    containerExt = item.containerExt,
                    startSecs = item.startSecs,
                    endSecs = item.endSecs
                )
            } finally {
                retryingIds.value = retryingIds.value - item.id
            }
        }
    }

    fun dismissPreview() {
        previewRequestId++
        previewState.value = VodPreviewState.Idle
    }

    fun runExtract(targetUrl: String) = extractRequest(targetUrl, onReady = null)

    /**
     * Download pressed before the preview finished: extract, then start the download.
     * Owned here so a rotation between tap and extraction cannot drop the request.
     */
    fun startDownloadAfterExtract(
        context: Context,
        targetUrl: String,
        startSecs: Double,
        endSecs: Double,
        resolution: String,
        containerExt: String
    ) = extractRequest(targetUrl) { meta ->
        DownloadForegroundService.enqueueDownload(
            context = context.applicationContext,
            title = meta.sessionTitle,
            url = targetUrl.trim(),
            streamUrl = meta.m3u8Url,
            resolution = resolution,
            containerExt = containerExt,
            startSecs = startSecs,
            endSecs = endSecs
        )
        finishDownloadEntry()
    }

    /** Clears the URL/time inputs after a download is queued, skipping the auto-preview debounce. */
    fun finishDownloadEntry() {
        skipNextAutoDebounce = true
        urlInput.value = ""
        startHms.value = ""
        endHms.value = ""
        dismissPreview()
    }

    fun checkForUpdates(githubRepo: String, appVersion: String) {
        if (updateState.value is UpdateCheckState.Checking) return
        if (githubRepo.isBlank()) {
            updateState.value = UpdateCheckState.Error("GitHub repository is not embedded in this build.")
            return
        }
        updateState.value = UpdateCheckState.Checking
        updateBannerDismissed.value = false
        DownloadRepository.addLog("[updater] Checking GitHub ($githubRepo) for newer releases...")
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                RustBridge.fetchLatestGithubRelease(githubRepo, appVersion)
            }
            result.fold(
                onSuccess = { info ->
                    if (info != null) {
                        DownloadRepository.addLog("[updater] Update available: ${displayReleaseVersion(info.tagName)}")
                        updateState.value = UpdateCheckState.Available(info)
                    } else {
                        DownloadRepository.addLog("[updater] 5KD is up to date ($appVersion).")
                        updateState.value = UpdateCheckState.UpToDate(appVersion)
                    }
                },
                onFailure = { err ->
                    val msg = err.message ?: "Update check failed"
                    DownloadRepository.addLog("[updater error] $msg")
                    updateState.value = UpdateCheckState.Error(msg)
                }
            )
        }
    }

    /**
     * One extraction owner for every caller. [onReady] starts a download instead of
     * publishing the preview, so both paths share request-id and logging behavior.
     */
    private fun extractRequest(targetUrl: String, onReady: ((VodMetaUi) -> Unit)?) {
        val trimmed = targetUrl.trim()
        if (trimmed.isEmpty()) {
            dismissPreview()
            return
        }
        val reqId = ++previewRequestId
        previewState.value = VodPreviewState.Loading(trimmed)

        viewModelScope.launch {
            try {
                val jsonStr = withContext(Dispatchers.IO) {
                    RustBridge.extractVodInfo(trimmed)
                }
                if (reqId != previewRequestId) return@launch
                val root = JSONObject(jsonStr)
                val logsArr = root.optJSONArray("logs")
                if (logsArr != null) {
                    for (i in 0 until logsArr.length()) {
                        DownloadRepository.addLog(logsArr.getString(i))
                    }
                }
                if (!root.optBoolean("ok", false)) {
                    previewState.value = VodPreviewState.Error(
                        url = trimmed,
                        message = root.optString("error", "Extraction failed")
                    )
                    return@launch
                }
                val meta = parseVodMetaJson(root)
                if (onReady != null) {
                    onReady(meta)
                    return@launch
                }
                previewState.value = VodPreviewState.Ready(
                    sourceUrl = trimmed,
                    meta = meta,
                    thumbnail = null
                )
                val thumbUrl = meta.thumbnailUrl
                if (thumbUrl != null) {
                    val bmp = withContext(Dispatchers.IO) {
                        fetchThumbnailBitmap(thumbUrl)
                    }
                    if (reqId == previewRequestId && bmp != null) {
                        previewState.value = VodPreviewState.Ready(
                            sourceUrl = trimmed,
                            meta = meta,
                            thumbnail = bmp
                        )
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (reqId != previewRequestId) return@launch
                previewState.value = VodPreviewState.Error(
                    url = trimmed,
                    message = "Invalid response: ${e.message}"
                )
            }
        }
    }
}
