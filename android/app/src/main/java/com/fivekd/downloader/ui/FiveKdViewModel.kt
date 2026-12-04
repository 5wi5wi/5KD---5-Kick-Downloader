package com.fivekd.downloader.ui

import android.app.Application
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import androidx.documentfile.provider.DocumentFile
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.fivekd.downloader.BuildConfig
import com.fivekd.downloader.core.AppPreferences
import com.fivekd.downloader.core.AppTab
import com.fivekd.downloader.core.ConfigStore
import com.fivekd.downloader.core.ContainerExt
import com.fivekd.downloader.core.DownloadEngine
import com.fivekd.downloader.core.DownloadItem
import com.fivekd.downloader.core.DownloadStatus
import com.fivekd.downloader.core.ExtractedVodMeta
import com.fivekd.downloader.core.GitHubUpdater
import com.fivekd.downloader.core.HlsParser
import com.fivekd.downloader.core.KickExtractor
import com.fivekd.downloader.core.MAX_COMPLETED_DOWNLOADS
import com.fivekd.downloader.core.MAX_TERMINAL_LOGS
import com.fivekd.downloader.core.Resolution
import com.fivekd.downloader.core.TimeUtils
import com.fivekd.downloader.core.UpdateReleaseInfo
import com.fivekd.downloader.core.UpdateState
import com.fivekd.downloader.core.VodPreviewState
import com.fivekd.downloader.service.DownloadForegroundService
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

data class FiveKdUiState(
    val currentTab: AppTab = AppTab.DOWNLOADS,
    val urlInput: String = "",
    val startTime: String = "",
    val endTime: String = "",
    val resolution: Resolution = Resolution.R1080P60,
    val containerExt: ContainerExt = ContainerExt.MP4,
    val outputTreeUri: String = "",
    val outputFolderLabel: String = "Movies/5KD (Default)",
    val previewState: VodPreviewState = VodPreviewState.Idle,
    val activeDownloads: List<DownloadItem> = emptyList(),
    val completedDownloads: List<DownloadItem> = emptyList(),
    val terminalLogs: List<String> = emptyList(),
    val checkUpdatesOnLaunch: Boolean = true,
    val githubRepo: String = BuildConfig.GITHUB_REPO,
    val updateState: UpdateState = UpdateState.Idle,
    val updateBannerDismissed: Boolean = false,
    val snackbarMessage: String? = null,
)

class FiveKdViewModel(application: Application) : AndroidViewModel(application) {

    private val configStore = ConfigStore(application)
    private val nextDownloadId = AtomicInteger(1)
    private var previewDebounceJob: Job? = null
    private var previewFetchJob: Job? = null
    private var previewRequestSeq = 0L

    private val _uiState = MutableStateFlow(buildInitialState())
    val uiState: StateFlow<FiveKdUiState> = _uiState.asStateFlow()

    init {
        val state = _uiState.value
        if (state.checkUpdatesOnLaunch && state.githubRepo.isNotBlank()) {
            checkForUpdates()
        }
    }

    private fun buildInitialState(): FiveKdUiState {
        val prefs = configStore.load()
        val effectiveRepo = prefs.githubRepoOverride.ifBlank { BuildConfig.GITHUB_REPO }
        val folderLabel = if (prefs.outputTreeUri.isNotBlank() && prefs.outputFolderLabel.isNotBlank()) {
            prefs.outputFolderLabel
        } else {
            "Movies/5KD (Default)"
        }
        val initLogs = buildList {
            add("[info] 5KD - 5wi's Kick Downloader (${BuildConfig.APP_VERSION_TAG}) Android initialized.")
            add("[info] Native Kick VOD/Clip Extractor & 8-thread HLS Engine ready.")
            add("[config] Output destination: $folderLabel")
        }
        return FiveKdUiState(
            resolution = prefs.resolution,
            containerExt = prefs.containerExt,
            outputTreeUri = prefs.outputTreeUri,
            outputFolderLabel = folderLabel,
            checkUpdatesOnLaunch = prefs.checkUpdatesOnLaunch,
            githubRepo = effectiveRepo,
            terminalLogs = initLogs,
        )
    }

    private fun persistPrefs() {
        val s = _uiState.value
        configStore.save(
            AppPreferences(
                outputTreeUri = s.outputTreeUri,
                outputFolderLabel = if (s.outputTreeUri.isNotBlank()) s.outputFolderLabel else "",
                resolution = s.resolution,
                containerExt = s.containerExt,
                checkUpdatesOnLaunch = s.checkUpdatesOnLaunch,
                githubRepoOverride = if (s.githubRepo.trim() == BuildConfig.GITHUB_REPO) "" else s.githubRepo.trim(),
            )
        )
    }

    fun pushLog(line: String) {
        _uiState.update { state ->
            val next = if (state.terminalLogs.size >= MAX_TERMINAL_LOGS) {
                state.terminalLogs.drop(1) + line
            } else {
                state.terminalLogs + line
            }
            state.copy(terminalLogs = next)
        }
    }

    fun clearLogs() {
        _uiState.update { it.copy(terminalLogs = emptyList()) }
    }

    fun selectTab(tab: AppTab) {
        _uiState.update { it.copy(currentTab = tab) }
    }

    fun consumeSnackbar() {
        _uiState.update { it.copy(snackbarMessage = null) }
    }

    fun showMessage(msg: String) {
        _uiState.update { it.copy(snackbarMessage = msg) }
    }

    fun onUrlChanged(newUrl: String, immediatePreview: Boolean = false) {
        _uiState.update { it.copy(urlInput = newUrl) }
        val trimmed = newUrl.trim()
        previewDebounceJob?.cancel()
        if (trimmed.isEmpty() || !KickExtractor.looksLikeSupportedPreviewUrl(trimmed)) {
            dismissVodPreview()
            return
        }
        if (immediatePreview) {
            triggerVodPreview(trimmed)
        } else {
            previewDebounceJob = viewModelScope.launch {
                delay(420L)
                triggerVodPreview(trimmed)
            }
        }
    }

    fun onSharedUrlReceived(rawText: String) {
        val urlRegex = Regex("https?://\\S+")
        val extractedUrl = urlRegex.find(rawText)?.value?.trimEnd('.', ',', ')', ']') ?: rawText.trim()
        if (extractedUrl.isNotEmpty()) {
            _uiState.update { it.copy(currentTab = AppTab.DOWNLOADS) }
            onUrlChanged(extractedUrl, immediatePreview = true)
            pushLog("[share] Received URL from Android Share Sheet: $extractedUrl")
        }
    }

    fun onStartTimeChanged(value: String) {
        _uiState.update { it.copy(startTime = value) }
    }

    fun onEndTimeChanged(value: String) {
        _uiState.update { it.copy(endTime = value) }
    }

    fun applyTrimBounds(startSecs: Double, endSecs: Double, duration: Double) {
        val dur = duration.coerceAtLeast(0.5)
        val minGap = if (dur > 2.0) 1.0 else (dur * 0.1).coerceAtLeast(0.1)
        val s = startSecs.coerceIn(0.0, (dur - minGap).coerceAtLeast(0.0))
        val e = endSecs.coerceIn((s + minGap).coerceAtMost(dur), dur)
        val startStr = if (s <= 0.05) "" else TimeUtils.formatHmsInput(s)
        val endStr = if ((dur - e) <= 0.05) "" else TimeUtils.formatHmsInput(e)
        _uiState.update { it.copy(startTime = startStr, endTime = endStr) }
    }

    fun onResolutionChanged(res: Resolution) {
        _uiState.update { it.copy(resolution = res) }
        persistPrefs()
    }

    fun onContainerExtChanged(ext: ContainerExt) {
        _uiState.update { it.copy(containerExt = ext) }
        persistPrefs()
    }

    fun onCustomFolderSelected(uri: Uri) {
        val ctx = getApplication<Application>()
        try {
            val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
            ctx.contentResolver.takePersistableUriPermission(uri, flags)
        } catch (_: Exception) {
        }
        val doc = DocumentFile.fromTreeUri(ctx, uri)
        val label = doc?.name?.takeIf { it.isNotBlank() } ?: uri.lastPathSegment ?: "Custom Folder"
        _uiState.update {
            it.copy(
                outputTreeUri = uri.toString(),
                outputFolderLabel = label,
                snackbarMessage = "Output folder set to $label",
            )
        }
        persistPrefs()
        pushLog("[config] Saved SAF output folder: $label")
    }

    fun resetOutputFolderToDefault() {
        _uiState.update {
            it.copy(
                outputTreeUri = "",
                outputFolderLabel = "Movies/5KD (Default)",
                snackbarMessage = "Output reset to Movies/5KD",
            )
        }
        persistPrefs()
        pushLog("[config] Output destination reset to Movies/5KD (MediaStore)")
    }

    fun dismissVodPreview() {
        previewRequestSeq++
        previewFetchJob?.cancel()
        _uiState.update { it.copy(previewState = VodPreviewState.Idle) }
    }

    fun triggerVodPreview(rawUrl: String) {
        val trimmed = rawUrl.trim()
        if (!KickExtractor.looksLikeSupportedPreviewUrl(trimmed)) {
            dismissVodPreview()
            return
        }
        val reqId = ++previewRequestSeq
        previewFetchJob?.cancel()
        _uiState.update { it.copy(previewState = VodPreviewState.Loading(trimmed)) }

        previewFetchJob = viewModelScope.launch(Dispatchers.IO) {
            val result = KickExtractor.extractKickVod(trimmed) { msg ->
                if (reqId == previewRequestSeq) pushLog(msg)
            }
            if (reqId != previewRequestSeq) return@launch
            result.fold(
                onSuccess = { baseMeta ->
                    val probe = HlsParser.probeHlsVariantsForPreview(baseMeta.m3u8Url)
                    val mergedDur = baseMeta.durationSecs ?: probe.durationSecs
                    val mergedMeta = baseMeta.copy(
                        variants = probe.variants.ifEmpty { baseMeta.variants },
                        previewStreamUrl = probe.previewStreamUrl,
                        previewSegments = probe.previewSegments,
                        durationSecs = mergedDur,
                        durationFormatted = mergedDur?.let { TimeUtils.formatSecsHms(it) }
                            ?: baseMeta.durationFormatted,
                    )
                    if (reqId == previewRequestSeq) {
                        _uiState.update {
                            it.copy(previewState = VodPreviewState.Ready(trimmed, mergedMeta))
                        }
                    }
                },
                onFailure = { err ->
                    if (reqId == previewRequestSeq) {
                        _uiState.update {
                            it.copy(
                                previewState = VodPreviewState.Error(
                                    trimmed,
                                    err.message ?: "Could not load VOD metadata",
                                )
                            )
                        }
                    }
                },
            )
        }
    }

    fun startDownload() {
        val s = _uiState.value
        val rawUrl = s.urlInput.trim()
        if (rawUrl.isEmpty()) return

        val prefetched: ExtractedVodMeta? = (s.previewState as? VodPreviewState.Ready)
            ?.takeIf { it.sourceUrl == rawUrl }?.meta

        val id = nextDownloadId.getAndIncrement()
        val startT = s.startTime.trim()
        val endT = s.endTime.trim()
        val res = s.resolution
        val ext = s.containerExt
        val treeUri = s.outputTreeUri
        val folderLabel = s.outputFolderLabel

        val pauseFlag = AtomicBoolean(false)
        val cancelFlag = AtomicBoolean(false)

        val initialTitle = prefetched?.let { "${it.sessionTitle} (${it.durationFormatted})" }
            ?: "Extracting VOD: $rawUrl"
        val initialStatus = if (prefetched != null) {
            "Preparing HLS stream..."
        } else {
            "Extracting Master M3U8 URL from Kick..."
        }

        val item = DownloadItem(
            id = id,
            title = initialTitle,
            url = rawUrl,
            outputDisplay = folderLabel,
            specs = "${res.shortLabel} · ${ext.upper}",
            progress = 0f,
            statusText = initialStatus,
            lastStatusText = initialStatus,
            status = DownloadStatus.ACTIVE,
            paused = false,
            pauseFlag = pauseFlag,
            cancelFlag = cancelFlag,
        )

        _uiState.update { state ->
            state.copy(
                activeDownloads = listOf(item) + state.activeDownloads,
                urlInput = "",
                startTime = "",
                endTime = "",
            )
        }
        dismissVodPreview()
        syncForegroundNotification()

        viewModelScope.launch(Dispatchers.IO) {
            val extracted = if (prefetched != null) {
                pushLog("[extractor] Using prefetched metadata for '${prefetched.sessionTitle}' (${prefetched.sourceType})")
                prefetched
            } else {
                pushLog("[extractor] Analyzing URL: $rawUrl")
                val resExtract = KickExtractor.extractKickVod(rawUrl) { msg -> pushLog(msg) }
                resExtract.getOrElse { err ->
                    if (!cancelFlag.get()) {
                        pushLog("[extractor error] ${err.message}")
                        finishDownload(id, success = false, message = err.message ?: "Extraction failed")
                    }
                    return@launch
                }
            }

            if (cancelFlag.get()) return@launch

            updateActiveItem(id) { cur ->
                cur.copy(
                    title = "${extracted.sessionTitle} (${extracted.durationFormatted})",
                    url = extracted.m3u8Url,
                    statusText = if (cur.paused) cur.statusText else "Downloading stream...",
                    lastStatusText = "Downloading stream...",
                )
            }
            pushLog("[extractor] Extracted '${extracted.sessionTitle}' (${extracted.sourceType})")
            syncForegroundNotification()

            val dlResult = DownloadEngine.downloadStream(
                context = getApplication(),
                extracted = extracted,
                resolution = res,
                containerExt = ext,
                startTimeStr = startT,
                endTimeStr = endT,
                outputTreeUri = treeUri,
                pauseFlag = pauseFlag,
                cancelFlag = cancelFlag,
                onLog = { pushLog(it) },
                onProgress = { progress, statusText ->
                    updateActiveItem(id) { cur ->
                        cur.copy(
                            progress = maxOf(cur.progress, progress.coerceIn(0f, 0.999f)),
                            lastStatusText = statusText,
                            statusText = if (cur.paused) "Paused by user" else statusText,
                        )
                    }
                    syncForegroundNotification()
                },
            )

            if (cancelFlag.get()) return@launch

            dlResult.fold(
                onSuccess = { saved ->
                    finishDownload(
                        id = id,
                        success = true,
                        message = "Saved to ${saved.displayPath}",
                        savedUri = saved.contentUri,
                        savedFilePath = saved.filePath,
                        mimeType = saved.mimeType,
                    )
                },
                onFailure = { err ->
                    val errMsg = err.message ?: "Download failed"
                    pushLog("[error] Download #$id failed: $errMsg")
                    finishDownload(id = id, success = false, message = errMsg)
                },
            )
        }
    }

    fun togglePauseDownload(id: Int) {
        var logMsg: String? = null
        _uiState.update { state ->
            val updated = state.activeDownloads.map { item ->
                if (item.id != id) {
                    item
                } else {
                    val nextPaused = !item.paused
                    item.pauseFlag.set(nextPaused)
                    if (nextPaused) {
                        logMsg = "[pause] Download #$id paused by user: ${item.title}"
                        item.copy(
                            paused = true,
                            lastStatusText = if (item.statusText != "Paused by user") item.statusText else item.lastStatusText,
                            statusText = "Paused by user",
                        )
                    } else {
                        logMsg = "[resume] Download #$id resumed by user: ${item.title}"
                        item.copy(
                            paused = false,
                            statusText = item.lastStatusText.ifBlank { "Resuming stream..." },
                        )
                    }
                }
            }
            state.copy(activeDownloads = updated)
        }
        logMsg?.let { pushLog(it) }
        syncForegroundNotification()
    }

    fun cancelDownload(id: Int) {
        var canceledTitle: String? = null
        _uiState.update { state ->
            val target = state.activeDownloads.firstOrNull { it.id == id } ?: return@update state
            target.cancelFlag.set(true)
            target.pauseFlag.set(false)
            canceledTitle = target.title
            val completedEntry = target.copy(
                paused = false,
                status = DownloadStatus.CANCELED,
                statusText = "Canceled by user",
            )
            state.copy(
                activeDownloads = state.activeDownloads.filterNot { it.id == id },
                completedDownloads = (listOf(completedEntry) + state.completedDownloads)
                    .take(MAX_COMPLETED_DOWNLOADS),
            )
        }
        canceledTitle?.let { pushLog("[cancel] Download #$id canceled by user: $it") }
        syncForegroundNotification()
    }

    private fun updateActiveItem(id: Int, transform: (DownloadItem) -> DownloadItem) {
        _uiState.update { state ->
            state.copy(
                activeDownloads = state.activeDownloads.map { item ->
                    if (item.id == id) transform(item) else item
                }
            )
        }
    }

    private fun finishDownload(
        id: Int,
        success: Boolean,
        message: String,
        savedUri: String? = null,
        savedFilePath: String? = null,
        mimeType: String = "video/mp4",
    ) {
        _uiState.update { state ->
            val target = state.activeDownloads.firstOrNull { it.id == id } ?: return@update state
            val finished = target.copy(
                progress = if (success) 1f else target.progress,
                status = if (success) DownloadStatus.COMPLETED else DownloadStatus.FAILED,
                statusText = message,
                savedUri = savedUri,
                savedFilePath = savedFilePath,
                mimeType = mimeType,
            )
            state.copy(
                activeDownloads = state.activeDownloads.filterNot { it.id == id },
                completedDownloads = (listOf(finished) + state.completedDownloads)
                    .take(MAX_COMPLETED_DOWNLOADS),
            )
        }
        syncForegroundNotification()
    }

    private fun syncForegroundNotification() {
        val ctx = getApplication<Application>()
        val active = _uiState.value.activeDownloads
        if (active.isEmpty()) {
            DownloadForegroundService.stop(ctx)
        } else {
            val head = active.first()
            DownloadForegroundService.update(
                context = ctx,
                title = head.title,
                status = head.statusText,
                progress = head.progress,
                activeCount = active.size,
            )
        }
    }

    fun openCompletedItem(item: DownloadItem) {
        val ctx = getApplication<Application>()
        val uri = resolveShareableUri(item)
        if (uri == null) {
            showMessage("File location unavailable")
            return
        }
        try {
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, item.mimeType)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            ctx.startActivity(Intent.createChooser(intent, "Open with").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (e: Exception) {
            showMessage("No compatible media player found")
        }
    }

    fun shareCompletedItem(item: DownloadItem) {
        val ctx = getApplication<Application>()
        val uri = resolveShareableUri(item)
        if (uri == null) {
            showMessage("File location unavailable")
            return
        }
        try {
            val intent = Intent(Intent.ACTION_SEND).apply {
                type = item.mimeType
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            ctx.startActivity(Intent.createChooser(intent, "Share VOD/Clip").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (e: Exception) {
            showMessage("Unable to share file")
        }
    }

    private fun resolveShareableUri(item: DownloadItem): Uri? {
        if (!item.savedUri.isNullOrBlank()) return Uri.parse(item.savedUri)
        val path = item.savedFilePath ?: return null
        val file = File(path)
        if (!file.exists()) return null
        val ctx = getApplication<Application>()
        return FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", file)
    }

    // --- Software Updates ---

    fun setCheckUpdatesOnLaunch(enabled: Boolean) {
        _uiState.update { it.copy(checkUpdatesOnLaunch = enabled) }
        persistPrefs()
    }

    fun setGithubRepo(repo: String) {
        _uiState.update { it.copy(githubRepo = repo) }
        persistPrefs()
    }

    fun dismissUpdateBanner() {
        _uiState.update { it.copy(updateBannerDismissed = true) }
    }

    fun checkForUpdates() {
        val curState = _uiState.value.updateState
        if (curState is UpdateState.Checking || curState is UpdateState.Downloading) return

        val repo = _uiState.value.githubRepo.trim()
        if (repo.isEmpty()) {
            _uiState.update {
                it.copy(updateState = UpdateState.Error("GitHub repository not configured yet. Enter owner/repo below."))
            }
            return
        }

        _uiState.update { it.copy(updateState = UpdateState.Checking, updateBannerDismissed = false) }
        pushLog("[updater] Checking GitHub ($repo) for newer Android APK releases...")

        viewModelScope.launch(Dispatchers.IO) {
            val res = GitHubUpdater.checkLatestRelease(repo)
            res.fold(
                onSuccess = { info ->
                    if (info != null) {
                        pushLog("[updater] Update available: ${info.tagName} (${info.assetName})")
                        _uiState.update { it.copy(updateState = UpdateState.Available(info)) }
                    } else {
                        pushLog("[updater] 5KD is up to date (${BuildConfig.APP_VERSION_TAG}).")
                        _uiState.update { it.copy(updateState = UpdateState.UpToDate(BuildConfig.APP_VERSION_TAG)) }
                    }
                },
                onFailure = { err ->
                    val msg = err.message ?: "Failed checking for updates"
                    pushLog("[updater error] $msg")
                    _uiState.update { it.copy(updateState = UpdateState.Error(msg)) }
                },
            )
        }
    }

    fun downloadAndInstallUpdate(info: UpdateReleaseInfo) {
        if (_uiState.value.updateState is UpdateState.Downloading) return
        _uiState.update {
            it.copy(
                currentTab = AppTab.ABOUT,
                updateState = UpdateState.Downloading(
                    tagName = info.tagName,
                    assetName = info.assetName,
                    downloaded = 0L,
                    total = info.assetSize,
                ),
            )
        }
        pushLog("[updater] Downloading ${info.assetName} (${info.tagName}) with SHA-256 verification...")

        viewModelScope.launch(Dispatchers.IO) {
            val dl = GitHubUpdater.downloadVerifiedApk(
                context = getApplication(),
                info = info,
                onProgress = { downloaded, total ->
                    _uiState.update {
                        it.copy(
                            updateState = UpdateState.Downloading(
                                tagName = info.tagName,
                                assetName = info.assetName,
                                downloaded = downloaded,
                                total = total,
                            )
                        )
                    }
                },
            )
            dl.fold(
                onSuccess = { apkFile ->
                    pushLog("[updater] Verified SHA-256 for ${info.assetName}, launching Android installer...")
                    _uiState.update {
                        it.copy(updateState = UpdateState.ReadyToInstall(info.tagName, apkFile.absolutePath))
                    }
                    withContext(Dispatchers.Main) {
                        installDownloadedApk(apkFile.absolutePath)
                    }
                },
                onFailure = { err ->
                    val msg = err.message ?: "Update download failed"
                    pushLog("[updater error] $msg")
                    _uiState.update { it.copy(updateState = UpdateState.Error(msg)) }
                },
            )
        }
    }

    fun installDownloadedApk(apkPath: String) {
        val tagName = (_uiState.value.updateState as? UpdateState.ReadyToInstall)?.tagName
        viewModelScope.launch(Dispatchers.IO) {
            val res = GitHubUpdater.launchApkInstaller(getApplication(), File(apkPath), tagName)
            res.onFailure { err ->
                val msg = err.message ?: "Unable to launch installer"
                pushLog("[updater] $msg")
                _uiState.update { it.copy(updateState = UpdateState.Error(msg)) }
                showMessage(msg)
            }
        }
    }
}
