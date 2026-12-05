package com.fivekd.app

import android.Manifest
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color as AndroidColor
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

class MainActivity : ComponentActivity() {

    private var sharedUrlState = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(AndroidColor.BLACK),
            navigationBarStyle = SystemBarStyle.dark(AndroidColor.BLACK)
        )
        RustBridge.init(applicationContext)
        DownloadRepository.init(applicationContext)
        handleShareIntent(intent)

        setContent {
            MaterialTheme(colorScheme = FiveKdColorScheme) {
                FiveKdRootScreen(
                    incomingUrl = sharedUrlState.value,
                    onConsumeIncomingUrl = { sharedUrlState.value = null }
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleShareIntent(intent)
    }

    private fun handleShareIntent(intent: Intent?) {
        if (intent?.action == Intent.ACTION_SEND && intent.type == "text/plain") {
            val shared = intent.getStringExtra(Intent.EXTRA_TEXT)?.trim()
            if (!shared.isNullOrEmpty()) {
                sharedUrlState.value = shared
            }
        }
    }
}

@Composable
fun FiveKdRootScreen(
    incomingUrl: String?,
    onConsumeIncomingUrl: () -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbarHostState = remember { SnackbarHostState() }

    val appVersion = remember {
        try {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: "1.0.0"
        } catch (_: Throwable) {
            "1.0.0"
        }
    }
    val githubRepo = remember {
        try {
            RustBridge.getGithubRepo().trim()
        } catch (_: Throwable) {
            ""
        }
    }

    var currentTab by remember { mutableStateOf(AppTab.DOWNLOADS) }
    var urlInput by remember { mutableStateOf("") }
    var startHms by remember { mutableStateOf("") }
    var endHms by remember { mutableStateOf("") }

    var previewState by remember { mutableStateOf<VodPreviewState>(VodPreviewState.Idle) }
    var previewRequestId by remember { mutableLongStateOf(0L) }
    var skipNextAutoDebounce by remember { mutableStateOf(false) }

    var updateState by remember { mutableStateOf<UpdateCheckState>(UpdateCheckState.Idle) }
    var updateBannerDismissed by remember { mutableStateOf(false) }

    val activeList by DownloadRepository.activeDownloads.collectAsState()
    val completedList by DownloadRepository.completedDownloads.collectAsState()
    val logsList by DownloadRepository.logs.collectAsState()
    val folderLabel by DownloadRepository.outputFolderLabel.collectAsState()
    val selectedRes by DownloadRepository.selectedResolution.collectAsState()
    val selectedContainer by DownloadRepository.selectedContainer.collectAsState()
    val checkUpdatesOnLaunch by DownloadRepository.checkUpdatesOnLaunch.collectAsState()

    BackHandler(enabled = currentTab != AppTab.DOWNLOADS) {
        currentTab = AppTab.DOWNLOADS
    }

    val notifLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { _ -> }

    val safLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocumentTree()
    ) { uri: Uri? ->
        if (uri != null) {
            try {
                context.contentResolver.takePersistableUriPermission(
                    uri,
                    Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                )
            } catch (_: Exception) {
            }
            DownloadRepository.setSafTreeUri(context, uri)
        }
    }

    fun checkForUpdates() {
        if (updateState is UpdateCheckState.Checking) return
        if (githubRepo.isBlank()) {
            updateState = UpdateCheckState.Error("GitHub repository is not embedded in this build.")
            return
        }
        updateState = UpdateCheckState.Checking
        updateBannerDismissed = false
        DownloadRepository.addLog("[updater] Checking GitHub ($githubRepo) for newer releases...")
        scope.launch {
            val result = withContext(Dispatchers.IO) {
                RustBridge.fetchLatestGithubRelease(githubRepo, appVersion)
            }
            result.fold(
                onSuccess = { info ->
                    if (info != null) {
                        DownloadRepository.addLog("[updater] Update available: ${displayReleaseVersion(info.tagName)}")
                        updateState = UpdateCheckState.Available(info)
                    } else {
                        DownloadRepository.addLog("[updater] 5KD is up to date ($appVersion).")
                        updateState = UpdateCheckState.UpToDate(appVersion)
                    }
                },
                onFailure = { err ->
                    val msg = err.message ?: "Update check failed"
                    DownloadRepository.addLog("[updater error] $msg")
                    updateState = UpdateCheckState.Error(msg)
                }
            )
        }
    }

    LaunchedEffect(Unit) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val granted = ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS
            ) == PackageManager.PERMISSION_GRANTED
            if (!granted) {
                notifLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }
        if (checkUpdatesOnLaunch && githubRepo.isNotBlank()) {
            checkForUpdates()
        }
    }

    fun dismissPreview() {
        previewRequestId++
        previewState = VodPreviewState.Idle
    }

    fun runExtract(targetUrl: String) {
        val trimmed = targetUrl.trim()
        if (trimmed.isEmpty()) {
            dismissPreview()
            return
        }
        val reqId = ++previewRequestId
        previewState = VodPreviewState.Loading(trimmed)

        scope.launch {
            val jsonStr = withContext(Dispatchers.IO) {
                RustBridge.extractVodInfo(trimmed)
            }
            if (reqId != previewRequestId) return@launch
            try {
                val root = JSONObject(jsonStr)
                val logsArr = root.optJSONArray("logs")
                if (logsArr != null) {
                    for (i in 0 until logsArr.length()) {
                        DownloadRepository.addLog(logsArr.getString(i))
                    }
                }
                if (root.optBoolean("ok", false)) {
                    val meta = parseVodMetaJson(root)
                    previewState = VodPreviewState.Ready(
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
                            previewState = VodPreviewState.Ready(
                                sourceUrl = trimmed,
                                meta = meta,
                                thumbnail = bmp
                            )
                        }
                    }
                } else {
                    previewState = VodPreviewState.Error(
                        url = trimmed,
                        message = root.optString("error", "Extraction failed")
                    )
                }
            } catch (e: Exception) {
                previewState = VodPreviewState.Error(
                    url = trimmed,
                    message = "Invalid response: ${e.message}"
                )
            }
        }
    }

    // Debounced auto-preview matching desktop `src/ui/mod.rs`
    LaunchedEffect(urlInput) {
        if (skipNextAutoDebounce) {
            skipNextAutoDebounce = false
            return@LaunchedEffect
        }
        val trimmed = urlInput.trim()
        if (trimmed.isEmpty()) {
            dismissPreview()
        } else if (looksLikeSupportedPreviewUrl(trimmed)) {
            delay(420)
            runExtract(trimmed)
        } else {
            dismissPreview()
        }
    }

    LaunchedEffect(incomingUrl) {
        if (!incomingUrl.isNullOrBlank()) {
            skipNextAutoDebounce = true
            urlInput = incomingUrl
            currentTab = AppTab.DOWNLOADS
            onConsumeIncomingUrl()
            runExtract(incomingUrl)
        }
    }

    fun startDownload() {
        val trimmed = urlInput.trim()
        if (trimmed.isEmpty()) return
        val startSecs = parseHmsToSecs(startHms) ?: -1.0
        val endSecs = parseHmsToSecs(endHms) ?: -1.0
        val ready = previewState as? VodPreviewState.Ready

        if (ready != null && ready.sourceUrl == trimmed) {
            DownloadForegroundService.enqueueDownload(
                context = context,
                title = ready.meta.sessionTitle,
                url = trimmed,
                streamUrl = ready.meta.m3u8Url,
                resolution = selectedRes,
                containerExt = selectedContainer,
                startSecs = startSecs,
                endSecs = endSecs
            )
            skipNextAutoDebounce = true
            urlInput = ""
            dismissPreview()
        } else {
            val reqId = ++previewRequestId
            previewState = VodPreviewState.Loading(trimmed)
            scope.launch {
                val jsonStr = withContext(Dispatchers.IO) {
                    RustBridge.extractVodInfo(trimmed)
                }
                if (reqId != previewRequestId) return@launch
                try {
                    val root = JSONObject(jsonStr)
                    val logsArr = root.optJSONArray("logs")
                    if (logsArr != null) {
                        for (i in 0 until logsArr.length()) {
                            DownloadRepository.addLog(logsArr.getString(i))
                        }
                    }
                    if (root.optBoolean("ok", false)) {
                        val meta = parseVodMetaJson(root)
                        DownloadForegroundService.enqueueDownload(
                            context = context,
                            title = meta.sessionTitle,
                            url = trimmed,
                            streamUrl = meta.m3u8Url,
                            resolution = selectedRes,
                            containerExt = selectedContainer,
                            startSecs = startSecs,
                            endSecs = endSecs
                        )
                        skipNextAutoDebounce = true
                        urlInput = ""
                        dismissPreview()
                    } else {
                        previewState = VodPreviewState.Error(
                            url = trimmed,
                            message = root.optString("error", "Extraction failed")
                        )
                    }
                } catch (e: Exception) {
                    previewState = VodPreviewState.Error(
                        url = trimmed,
                        message = e.message ?: "Extraction failed"
                    )
                }
            }
        }
    }

    fun badgeForTab(tab: AppTab): String? {
        fun cap(count: Int): String? = when {
            count <= 0 -> null
            count > 99 -> "99+"
            else -> count.toString()
        }
        return when (tab) {
            AppTab.DOWNLOADS -> cap(activeList.size)
            AppTab.TERMINAL -> null
            AppTab.COMPLETED -> cap(completedList.size)
            AppTab.ABOUT -> if (updateState is UpdateCheckState.Available) "1" else null
        }
    }

    BoxWithConstraints(
        modifier = Modifier
            .fillMaxSize()
            .background(BgCanvas)
    ) {
        val useSidebarRail = maxWidth >= 600.dp

        if (useSidebarRail) {
            Row(modifier = Modifier.fillMaxSize()) {
                DesktopSidebarRail(
                    currentTab = currentTab,
                    appVersion = appVersion,
                    badgeForTab = ::badgeForTab,
                    onSelectTab = { currentTab = it }
                )

                Scaffold(
                    modifier = Modifier.weight(1f),
                    containerColor = BgCanvas,
                    snackbarHost = { ConsoleSnackbarHost(snackbarHostState) },
                    contentWindowInsets = WindowInsets.safeDrawing.only(
                        WindowInsetsSides.Top + WindowInsetsSides.Right + WindowInsetsSides.Bottom
                    )
                ) { innerPadding ->
                    ConsoleMainContent(
                        currentTab = currentTab,
                        modifier = Modifier
                            .fillMaxSize()
                            .padding(innerPadding)
                            .imePadding()
                            .padding(horizontal = 24.dp, vertical = 20.dp),
                        updateState = updateState,
                        updateBannerDismissed = updateBannerDismissed,
                        onDismissUpdateBanner = { updateBannerDismissed = true },
                        onOpenRelease = { url -> openExternalUrl(context, url) },
                        urlInput = urlInput,
                        onUrlChange = { urlInput = it },
                        onClearUrl = {
                            urlInput = ""
                            dismissPreview()
                        },
                        onPaste = {
                            val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            val clip = cm.primaryClip?.getItemAt(0)?.text?.toString()?.trim()
                            if (!clip.isNullOrEmpty()) {
                                skipNextAutoDebounce = true
                                urlInput = clip
                                if (looksLikeSupportedPreviewUrl(clip)) {
                                    runExtract(clip)
                                } else {
                                    dismissPreview()
                                }
                            } else {
                                scope.launch { snackbarHostState.showSnackbar("Clipboard is empty") }
                            }
                        },
                        previewState = previewState,
                        onDismissPreview = ::dismissPreview,
                        onRefreshPreview = { runExtract(it) },
                        onCancelPreviewLoading = ::dismissPreview,
                        selectedRes = selectedRes,
                        onSelectRes = { DownloadRepository.setSelectedResolution(context, it) },
                        selectedContainer = selectedContainer,
                        onSelectContainer = { DownloadRepository.setSelectedContainer(context, it) },
                        startHms = startHms,
                        onStartHmsChange = { startHms = it },
                        endHms = endHms,
                        onEndHmsChange = { endHms = it },
                        folderLabel = folderLabel,
                        onPickFolder = { safLauncher.launch(null) },
                        onResetFolder = { DownloadRepository.setSafTreeUri(context, null) },
                        activeList = activeList,
                        completedList = completedList,
                        logsList = logsList,
                        onStartDownload = ::startDownload,
                        onPauseResume = { item ->
                            val act = if (item.status == DownloadStatus.PAUSED) {
                                DownloadForegroundService.ACTION_RESUME
                            } else {
                                DownloadForegroundService.ACTION_PAUSE
                            }
                            DownloadForegroundService.sendControlAction(context, act, item.id)
                        },
                        onCancelDownload = { item ->
                            DownloadForegroundService.sendControlAction(
                                context,
                                DownloadForegroundService.ACTION_CANCEL,
                                item.id
                            )
                        },
                        onOpenCompleted = { item ->
                            if (!openSavedDownload(context, item)) {
                                scope.launch {
                                    snackbarHostState.showSnackbar("Saved at ${item.savedLocation ?: "Downloads/5KD"}")
                                }
                            }
                        },
                        onClearLogs = { DownloadRepository.clearLogs() },
                        onClearCompleted = { DownloadRepository.clearCompleted() },
                        appVersion = appVersion,
                        checkUpdatesOnLaunch = checkUpdatesOnLaunch,
                        onToggleCheckUpdates = { DownloadRepository.setCheckUpdatesOnLaunch(context, it) },
                        onCheckForUpdates = ::checkForUpdates
                    )
                }
            }
        } else {
            Scaffold(
                containerColor = BgCanvas,
                snackbarHost = { ConsoleSnackbarHost(snackbarHostState) },
                topBar = {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(BgSurface)
                            .statusBarsPadding()
                    ) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            BrandFiveMark(modifier = Modifier.size(30.dp))
                            Spacer(Modifier.width(10.dp))
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = "5KD",
                                    color = TextPrimary,
                                    fontWeight = FontWeight.Bold,
                                    fontSize = 16.sp
                                )
                                Text(
                                    text = "Kick Downloader",
                                    color = TextMuted,
                                    fontSize = 11.sp
                                )
                            }
                            Box(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(6.dp))
                                    .background(BgElevated)
                                    .border(1.dp, BorderSubtle, RoundedCornerShape(6.dp))
                                    .padding(horizontal = 8.dp, vertical = 4.dp)
                            ) {
                                Text(
                                    text = "v$appVersion",
                                    style = TelemetryTextStyle,
                                    color = AccentGreen,
                                    fontSize = 11.sp,
                                    fontWeight = FontWeight.Bold
                                )
                            }
                        }
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(1.dp)
                                .background(BorderSubtle)
                        )
                    }
                },
                bottomBar = {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(BgSurface)
                    ) {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(1.dp)
                                .background(BorderSubtle)
                        )
                        NavigationBar(
                            containerColor = BgSurface,
                            tonalElevation = 0.dp,
                            windowInsets = WindowInsets.navigationBars
                        ) {
                            AppTab.entries.forEach { tab ->
                                val selected = currentTab == tab
                                val badgeText = when (tab) {
                                    AppTab.DOWNLOADS -> activeList.size.takeIf { it > 0 }?.let { if (it > 99) "99+" else "$it" }
                                    AppTab.TERMINAL -> null
                                    AppTab.COMPLETED -> completedList.size.takeIf { it > 0 }?.let { if (it > 99) "99+" else "$it" }
                                    AppTab.ABOUT -> null
                                }
                                val showUpdateDot = tab == AppTab.ABOUT && updateState is UpdateCheckState.Available
                                NavigationBarItem(
                                    selected = selected,
                                    onClick = { currentTab = tab },
                                    icon = {
                                        BadgedBox(
                                            badge = {
                                                if (badgeText != null) {
                                                    Badge(
                                                        containerColor = AccentGreen,
                                                        contentColor = Color.Black
                                                    ) {
                                                        Text(
                                                            text = badgeText,
                                                            style = TelemetryTextStyle,
                                                            fontSize = 9.5.sp,
                                                            fontWeight = FontWeight.Bold
                                                        )
                                                    }
                                                } else if (showUpdateDot) {
                                                    Badge(containerColor = AccentGreen)
                                                }
                                            }
                                        ) {
                                            DesktopNavIcon(
                                                tab = tab,
                                                color = if (selected) AccentGreen else TextMuted,
                                                size = 20.dp
                                            )
                                        }
                                    },
                                    label = {
                                        Text(
                                            text = tab.label,
                                            fontSize = 11.sp,
                                            fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
                                            maxLines = 1
                                        )
                                    },
                                    colors = NavigationBarItemDefaults.colors(
                                        selectedIconColor = AccentGreen,
                                        selectedTextColor = AccentGreen,
                                        unselectedIconColor = TextMuted,
                                        unselectedTextColor = TextMuted,
                                        indicatorColor = AccentTint
                                    )
                                )
                            }
                        }
                    }
                }
            ) { innerPadding ->
                ConsoleMainContent(
                    currentTab = currentTab,
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(innerPadding)
                        .imePadding()
                        .padding(horizontal = 14.dp, vertical = 14.dp),
                    updateState = updateState,
                    updateBannerDismissed = updateBannerDismissed,
                    onDismissUpdateBanner = { updateBannerDismissed = true },
                    onOpenRelease = { url -> openExternalUrl(context, url) },
                    urlInput = urlInput,
                    onUrlChange = { urlInput = it },
                    onClearUrl = {
                        urlInput = ""
                        dismissPreview()
                    },
                    onPaste = {
                        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                        val clip = cm.primaryClip?.getItemAt(0)?.text?.toString()?.trim()
                        if (!clip.isNullOrEmpty()) {
                            skipNextAutoDebounce = true
                            urlInput = clip
                            if (looksLikeSupportedPreviewUrl(clip)) {
                                runExtract(clip)
                            } else {
                                dismissPreview()
                            }
                        } else {
                            scope.launch { snackbarHostState.showSnackbar("Clipboard is empty") }
                        }
                    },
                    previewState = previewState,
                    onDismissPreview = ::dismissPreview,
                    onRefreshPreview = { runExtract(it) },
                    onCancelPreviewLoading = ::dismissPreview,
                    selectedRes = selectedRes,
                    onSelectRes = { DownloadRepository.setSelectedResolution(context, it) },
                    selectedContainer = selectedContainer,
                    onSelectContainer = { DownloadRepository.setSelectedContainer(context, it) },
                    startHms = startHms,
                    onStartHmsChange = { startHms = it },
                    endHms = endHms,
                    onEndHmsChange = { endHms = it },
                    folderLabel = folderLabel,
                    onPickFolder = { safLauncher.launch(null) },
                    onResetFolder = { DownloadRepository.setSafTreeUri(context, null) },
                    activeList = activeList,
                    completedList = completedList,
                    logsList = logsList,
                    onStartDownload = ::startDownload,
                    onPauseResume = { item ->
                        val act = if (item.status == DownloadStatus.PAUSED) {
                            DownloadForegroundService.ACTION_RESUME
                        } else {
                            DownloadForegroundService.ACTION_PAUSE
                        }
                        DownloadForegroundService.sendControlAction(context, act, item.id)
                    },
                    onCancelDownload = { item ->
                        DownloadForegroundService.sendControlAction(
                            context,
                            DownloadForegroundService.ACTION_CANCEL,
                            item.id
                        )
                    },
                    onOpenCompleted = { item ->
                        if (!openSavedDownload(context, item)) {
                            scope.launch {
                                snackbarHostState.showSnackbar("Saved at ${item.savedLocation ?: "Downloads/5KD"}")
                            }
                        }
                    },
                    onClearLogs = { DownloadRepository.clearLogs() },
                    onClearCompleted = { DownloadRepository.clearCompleted() },
                    appVersion = appVersion,
                    checkUpdatesOnLaunch = checkUpdatesOnLaunch,
                    onToggleCheckUpdates = { DownloadRepository.setCheckUpdatesOnLaunch(context, it) },
                    onCheckForUpdates = ::checkForUpdates
                )
            }
        }
    }
}

@Composable
private fun ConsoleSnackbarHost(hostState: SnackbarHostState) {
    SnackbarHost(hostState = hostState) { data ->
        Snackbar(
            snackbarData = data,
            containerColor = BgElevated,
            contentColor = TextPrimary,
            actionColor = AccentGreen,
            shape = RoundedCornerShape(RadiusControl)
        )
    }
}

@Composable
private fun DesktopSidebarRail(
    currentTab: AppTab,
    appVersion: String,
    badgeForTab: (AppTab) -> String?,
    onSelectTab: (AppTab) -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxHeight()
            .width(240.dp)
            .background(BgCanvas)
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxHeight()
                .statusBarsPadding()
                .navigationBarsPadding()
                .padding(horizontal = 14.dp, vertical = 18.dp)
        ) {
            // Header Brand Block matching desktop `render_sidebar`
            Row(verticalAlignment = Alignment.CenterVertically) {
                BrandFiveMark(modifier = Modifier.size(32.dp))
                Spacer(Modifier.width(10.dp))
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "5KD",
                        color = TextPrimary,
                        fontSize = 17.5.sp,
                        fontWeight = FontWeight.Bold
                    )
                    Text(
                        text = "Kick Downloader",
                        color = TextMuted,
                        fontSize = 10.5.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }

            Spacer(Modifier.height(22.dp))

            AppTab.entries.forEach { tab ->
                val isSelected = currentTab == tab
                val fg = if (isSelected) AccentGreen else TextMuted
                val bgFill = if (isSelected) AccentTint else Color.Transparent
                val badge = badgeForTab(tab)

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .defaultMinSize(minHeight = 44.dp)
                        .clip(RoundedCornerShape(topEnd = 7.dp, bottomEnd = 7.dp))
                        .background(bgFill)
                        .clickable { onSelectTab(tab) },
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Box(
                        modifier = Modifier
                            .width(2.5.dp)
                            .height(32.dp)
                            .background(if (isSelected) AccentGreen else Color.Transparent)
                    )
                    Row(
                        modifier = Modifier
                            .weight(1f)
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        DesktopNavIcon(tab = tab, color = fg, size = 17.dp)
                        Spacer(Modifier.width(10.dp))
                        Text(
                            text = tab.label,
                            color = fg,
                            fontSize = 13.5.sp,
                            fontWeight = if (isSelected) FontWeight.Bold else FontWeight.Normal,
                            modifier = Modifier.weight(1f)
                        )
                        if (badge != null) {
                            Text(
                                text = badge,
                                style = TelemetryTextStyle,
                                color = if (isSelected) AccentGreen else TextMuted,
                                fontSize = 11.sp
                            )
                        }
                    }
                }
                Spacer(Modifier.height(2.dp))
            }

            Spacer(Modifier.weight(1f))

            // Sidebar Footer Card matching desktop zoom/status card
            ConsoleCard(contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = "Build",
                        color = TextMuted,
                        fontSize = 12.sp,
                        modifier = Modifier.weight(1f)
                    )
                    Text(
                        text = "v$appVersion",
                        style = TelemetryTextStyle,
                        color = AccentGreen,
                        fontSize = 11.5.sp,
                        fontWeight = FontWeight.Bold
                    )
                }
            }
        }
        Box(
            modifier = Modifier
                .fillMaxHeight()
                .width(1.dp)
                .background(BorderSubtle)
        )
    }
}

@Composable
private fun ConsoleMainContent(
    currentTab: AppTab,
    modifier: Modifier = Modifier,
    updateState: UpdateCheckState,
    updateBannerDismissed: Boolean,
    onDismissUpdateBanner: () -> Unit,
    onOpenRelease: (String) -> Unit,
    urlInput: String,
    onUrlChange: (String) -> Unit,
    onClearUrl: () -> Unit,
    onPaste: () -> Unit,
    previewState: VodPreviewState,
    onDismissPreview: () -> Unit,
    onRefreshPreview: (String) -> Unit,
    onCancelPreviewLoading: () -> Unit,
    selectedRes: String,
    onSelectRes: (String) -> Unit,
    selectedContainer: String,
    onSelectContainer: (String) -> Unit,
    startHms: String,
    onStartHmsChange: (String) -> Unit,
    endHms: String,
    onEndHmsChange: (String) -> Unit,
    folderLabel: String,
    onPickFolder: () -> Unit,
    onResetFolder: () -> Unit,
    activeList: List<DownloadTaskItem>,
    completedList: List<DownloadTaskItem>,
    logsList: List<String>,
    onStartDownload: () -> Unit,
    onPauseResume: (DownloadTaskItem) -> Unit,
    onCancelDownload: (DownloadTaskItem) -> Unit,
    onOpenCompleted: (DownloadTaskItem) -> Unit,
    onClearLogs: () -> Unit,
    onClearCompleted: () -> Unit,
    appVersion: String,
    checkUpdatesOnLaunch: Boolean,
    onToggleCheckUpdates: (Boolean) -> Unit,
    onCheckForUpdates: () -> Unit
) {
    Box(modifier = modifier, contentAlignment = Alignment.TopCenter) {
        Column(
            modifier = Modifier
                .widthIn(max = 760.dp)
                .fillMaxWidth()
                .fillMaxHeight()
        ) {
        if (currentTab != AppTab.ABOUT && !updateBannerDismissed && updateState is UpdateCheckState.Available) {
            ConsoleCard(
                backgroundColor = AccentTint,
                borderColor = AccentGreen,
                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Update ${displayReleaseVersion(updateState.info.tagName)} available",
                            color = AccentGreen,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Bold
                        )
                        val note = updateState.info.releaseNotes
                            .lineSequence()
                            .map { it.trim().trimStart('-', '*', '>', '#').replace("`", "").trim() }
                            .firstOrNull { line ->
                                line.isNotBlank() &&
                                    !line.startsWith("|") &&
                                    !line.startsWith("```") &&
                                    line.count { it.isLetter() } >= 4
                            }
                            ?: "New build ready to install"
                        Text(
                            text = note,
                            color = TextMuted,
                            fontSize = 11.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                    Button(
                        onClick = { onOpenRelease(updateState.info.assetDownloadUrl ?: updateState.info.htmlUrl) },
                        colors = ButtonDefaults.buttonColors(
                            containerColor = AccentGreen,
                            contentColor = Color.Black
                        ),
                        shape = RoundedCornerShape(RadiusControl),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                        modifier = Modifier.defaultMinSize(minHeight = 48.dp)
                    ) {
                        Text("Get APK", fontSize = 12.sp, fontWeight = FontWeight.Bold)
                    }
                    ConsoleSecondaryButton(
                        text = "Later",
                        onClick = onDismissUpdateBanner,
                        textColor = TextMuted,
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp)
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
        }

        Box(modifier = Modifier.weight(1f).fillMaxWidth()) {
            when (currentTab) {
                AppTab.DOWNLOADS -> DownloadsTabContent(
                    urlInput = urlInput,
                    onUrlChange = onUrlChange,
                    onClearUrl = onClearUrl,
                    onPaste = onPaste,
                    previewState = previewState,
                    onDismissPreview = onDismissPreview,
                    onRefreshPreview = onRefreshPreview,
                    onCancelPreviewLoading = onCancelPreviewLoading,
                    selectedRes = selectedRes,
                    onSelectRes = onSelectRes,
                    selectedContainer = selectedContainer,
                    onSelectContainer = onSelectContainer,
                    startHms = startHms,
                    onStartHmsChange = onStartHmsChange,
                    endHms = endHms,
                    onEndHmsChange = onEndHmsChange,
                    folderLabel = folderLabel,
                    onPickFolder = onPickFolder,
                    onResetFolder = onResetFolder,
                    activeList = activeList,
                    completedList = completedList,
                    onStartDownload = onStartDownload,
                    onPauseResume = onPauseResume,
                    onCancel = onCancelDownload,
                    onOpenCompleted = onOpenCompleted
                )

                AppTab.TERMINAL -> TerminalTabContent(
                    logs = logsList,
                    onClear = onClearLogs
                )

                AppTab.COMPLETED -> CompletedTabContent(
                    items = completedList,
                    onClear = onClearCompleted,
                    onOpen = onOpenCompleted
                )

                AppTab.ABOUT -> AboutTabContent(
                    appVersion = appVersion,
                    folderLabel = folderLabel,
                    onPickFolder = onPickFolder,
                    onResetFolder = onResetFolder,
                    updateState = updateState,
                    checkUpdatesOnLaunch = checkUpdatesOnLaunch,
                    onToggleCheckUpdates = onToggleCheckUpdates,
                    onCheckForUpdates = onCheckForUpdates,
                    onOpenRelease = onOpenRelease
                )
            }
        }
        }
    }
}

@Composable
private fun DownloadsTabContent(
    urlInput: String,
    onUrlChange: (String) -> Unit,
    onClearUrl: () -> Unit,
    onPaste: () -> Unit,
    previewState: VodPreviewState,
    onDismissPreview: () -> Unit,
    onRefreshPreview: (String) -> Unit,
    onCancelPreviewLoading: () -> Unit,
    selectedRes: String,
    onSelectRes: (String) -> Unit,
    selectedContainer: String,
    onSelectContainer: (String) -> Unit,
    startHms: String,
    onStartHmsChange: (String) -> Unit,
    endHms: String,
    onEndHmsChange: (String) -> Unit,
    folderLabel: String,
    onPickFolder: () -> Unit,
    onResetFolder: () -> Unit,
    activeList: List<DownloadTaskItem>,
    completedList: List<DownloadTaskItem>,
    onStartDownload: () -> Unit,
    onPauseResume: (DownloadTaskItem) -> Unit,
    onCancel: (DownloadTaskItem) -> Unit,
    onOpenCompleted: (DownloadTaskItem) -> Unit
) {
    val canDownload = urlInput.isNotBlank() && previewState !is VodPreviewState.Loading
    val containers = listOf("MP4", "MKV", "TS")
    var qualityMenuExpanded by remember { mutableStateOf(false) }
    var optionsExpanded by remember { mutableStateOf(false) }
    var pendingCancel by remember { mutableStateOf<DownloadTaskItem?>(null) }
    val startError = startHms.isNotBlank() && parseHmsToSecs(startHms) == null
    val endError = endHms.isNotBlank() && parseHmsToSecs(endHms) == null
    val folderSummary = if (folderLabel == "Downloads/5KD") "" else folderLabel
    val folderDisplay = folderLabel.trimEnd('/').substringAfterLast('/').ifBlank { folderLabel }

    Box(modifier = Modifier.fillMaxSize()) {
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        // 1. Broadcast Console Control Card
        item {
            ConsoleCard(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp)) {
                BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
                    val isWideControlRow = maxWidth >= 520.dp
                    Column(modifier = Modifier.fillMaxWidth()) {
                    if (isWideControlRow) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            UrlTextField(
                                value = urlInput,
                                onValueChange = onUrlChange,
                                onClear = onClearUrl,
                                modifier = Modifier.weight(1f)
                            )
                            ConsoleSecondaryButton(
                                text = "Paste",
                                onClick = onPaste,
                                leadingIcon = {
                                    Icon(
                                        Icons.Default.ContentPaste,
                                        contentDescription = null,
                                        modifier = Modifier.size(15.dp)
                                    )
                                }
                            )
                            PrimaryDownloadButton(
                                enabled = canDownload,
                                onClick = onStartDownload
                            )
                        }
                    } else {
                        Column(
                            modifier = Modifier.fillMaxWidth(),
                            verticalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            UrlTextField(
                                value = urlInput,
                                onValueChange = onUrlChange,
                                onClear = onClearUrl,
                                modifier = Modifier.fillMaxWidth()
                            )
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp)
                            ) {
                                ConsoleSecondaryButton(
                                    text = "Paste",
                                    onClick = onPaste,
                                    modifier = Modifier.weight(1f),
                                    leadingIcon = {
                                        Icon(
                                            Icons.Default.ContentPaste,
                                            contentDescription = null,
                                            modifier = Modifier.size(15.dp)
                                        )
                                    }
                                )
                                PrimaryDownloadButton(
                                    enabled = canDownload,
                                    onClick = onStartDownload,
                                    modifier = Modifier.weight(1.35f)
                                )
                            }
                        }
                    }

                    Spacer(Modifier.height(10.dp))
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(1.dp)
                            .background(BorderSubtle)
                    )
                    Spacer(Modifier.height(10.dp))

                    if (!isWideControlRow) {
                        DownloadOptionsSummary(
                            summary = listOfNotNull(
                                resolutionDisplayLabel(selectedRes),
                                selectedContainer,
                                folderSummary.ifBlank { null }
                            ).joinToString(" · "),
                            expanded = optionsExpanded,
                            onToggle = { optionsExpanded = !optionsExpanded }
                        )
                        if (optionsExpanded) {
                            Spacer(Modifier.height(4.dp))
                        }
                    }

                    if (isWideControlRow || optionsExpanded) {
                    // Row 2: Start / End / Quality / Format
                    Column(
                    modifier = Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        TimeInputBox(
                            label = "Start",
                            value = startHms,
                            placeholder = "00:00:00",
                            isError = startError,
                            onValueChange = onStartHmsChange,
                            modifier = Modifier.weight(1f)
                        )
                        TimeInputBox(
                            label = "End",
                            value = endHms,
                            placeholder = "00:00:00",
                            isError = endError,
                            onValueChange = onEndHmsChange,
                            modifier = Modifier.weight(1f)
                        )
                    }

                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = "Quality",
                            color = TextMuted,
                            fontSize = 12.5.sp
                        )
                        Box(modifier = Modifier.weight(1f)) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .defaultMinSize(minHeight = 48.dp)
                                    .clip(RoundedCornerShape(RadiusControl))
                                    .background(BgElevated)
                                    .border(1.dp, BorderSubtle, RoundedCornerShape(RadiusControl))
                                    .clickable { qualityMenuExpanded = true }
                                    .semantics {
                                        role = Role.DropdownList
                                        stateDescription = if (qualityMenuExpanded) "Expanded" else "Collapsed"
                                        contentDescription = "Quality, ${resolutionDisplayLabel(selectedRes)}"
                                    }
                                    .padding(horizontal = 10.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Text(
                                    text = resolutionDisplayLabel(selectedRes),
                                    style = TelemetryTextStyle,
                                    color = AccentGreen,
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.Bold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f)
                                )
                                Icon(
                                    imageVector = Icons.Default.ArrowDropDown,
                                    contentDescription = "Select quality",
                                    tint = TextMuted,
                                    modifier = Modifier.size(18.dp)
                                )
                            }

                            if (qualityMenuExpanded) {
                                QualityPickerDialog(
                                    selected = selectedRes,
                                    onSelect = onSelectRes,
                                    onDismiss = { qualityMenuExpanded = false }
                                )
                            }
                        }
                    }

                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = "Format",
                            color = TextMuted,
                            fontSize = 12.5.sp
                        )
                        Row(
                            modifier = Modifier.weight(1f),
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            containers.forEach { ext ->
                                val selected = selectedContainer == ext
                                Box(
                                    modifier = Modifier
                                        .weight(1f)
                                        .defaultMinSize(minHeight = 48.dp)
                                        .clip(RoundedCornerShape(6.dp))
                                        .background(if (selected) AccentTint else BgElevated)
                                        .border(
                                            1.dp,
                                            if (selected) AccentGreen else BorderSubtle,
                                            RoundedCornerShape(6.dp)
                                        )
                                        .clickable { onSelectContainer(ext) }
                                        .semantics {
                                            role = Role.RadioButton
                                            contentDescription = when (ext) {
                                                "TS" -> "TS container, compatibility format"
                                                "MKV" -> "MKV container, Matroska format"
                                                else -> "MP4 container, standard format"
                                            }
                                            stateDescription = if (selected) "Selected" else "Not selected"
                                        }
                                        .padding(horizontal = 10.dp, vertical = 8.dp),
                                    contentAlignment = Alignment.Center
                                ) {
                                    Text(
                                        text = ext,
                                        style = TelemetryTextStyle,
                                        color = if (selected) AccentGreen else TextMuted,
                                        fontSize = 12.sp,
                                        fontWeight = FontWeight.Bold
                                    )
                                }
                            }
                        }
                    }
                }

                Spacer(Modifier.height(10.dp))
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(1.dp)
                        .background(BorderSubtle)
                )
                Spacer(Modifier.height(10.dp))

                // Row 3: Output Folder Row matching desktop
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Text(
                        text = "Folder",
                        color = TextMuted,
                        fontSize = 12.5.sp
                    )
                    Text(
                        text = folderDisplay,
                        style = TelemetryTextStyle,
                        color = TextPrimary,
                        fontSize = 12.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f)
                    )
                    if (folderLabel != "Downloads/5KD") {
                        ConsoleSecondaryButton(
                            text = "Reset",
                            onClick = onResetFolder,
                            textColor = TextMuted,
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp)
                        )
                    }
                    ConsoleSecondaryButton(
                        text = "Choose Folder",
                        onClick = onPickFolder,
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
                    )
                }
                    }
                    }
                }
            }
        }

        // 2. VOD Metadata & Trim Panel
        if (previewState !is VodPreviewState.Idle) {
            item {
                VodPreviewPanel(
                    state = previewState,
                    selectedRes = selectedRes,
                    selectedContainer = selectedContainer,
                    startHms = startHms,
                    endHms = endHms,
                    onStartHmsChange = onStartHmsChange,
                    onEndHmsChange = onEndHmsChange,
                    onDismiss = onDismissPreview,
                    onRefresh = onRefreshPreview,
                    onCancelLoading = onCancelPreviewLoading
                )
            }
        }

        // 3. Active Queue Section
        item {
            Spacer(Modifier.height(4.dp))
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text(
                    text = "Active Queue",
                    color = TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Bold
                )
                if (activeList.isNotEmpty()) {
                    Text(
                        text = "· ${activeList.size}",
                        style = TelemetryTextStyle,
                        color = AccentGreen,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Bold
                    )
                }
            }
        }

        if (activeList.isEmpty()) {
            item {
                ConsoleCard(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp)) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        Box(
                            modifier = Modifier
                                .size(34.dp)
                                .clip(RoundedCornerShape(RadiusControl))
                                .background(BgElevated)
                                .border(1.dp, BorderSubtle, RoundedCornerShape(RadiusControl)),
                            contentAlignment = Alignment.Center
                        ) {
                            DesktopNavIcon(tab = AppTab.DOWNLOADS, color = AccentGreen, size = 16.dp)
                        }
                        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(
                                text = "Queue is idle",
                                color = TextPrimary,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Bold
                            )
                            Text(
                                text = "Paste any Kick VOD, clip, or .m3u8 URL above to start.",
                                color = TextMuted,
                                fontSize = 12.sp
                            )
                        }
                    }
                }
            }
        } else {
            items(activeList, key = { it.id }) { item ->
                val isPaused = item.status == DownloadStatus.PAUSED
                ConsoleCard(contentPadding = PaddingValues(14.dp)) {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            Text(
                                text = item.title,
                                color = TextPrimary,
                                fontWeight = FontWeight.Bold,
                                fontSize = 13.5.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f)
                            )
                            ConsoleSecondaryButton(
                                text = if (isPaused) "Resume" else "Pause",
                                onClick = { onPauseResume(item) },
                                textColor = if (isPaused) AccentGreen else StatusCanceled,
                                borderColor = if (isPaused) AccentGreen else BorderHover,
                                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)
                            )
                            ConsoleSecondaryButton(
                                text = "Cancel",
                                onClick = { pendingCancel = item },
                                textColor = StatusFailed,
                                borderColor = StatusFailed,
                                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)
                            )
                        }

                        TelemetryProgressRow(
                            progress = item.progress,
                            fillColor = if (isPaused) StatusCanceled else AccentGreen
                        )

                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            Text(
                                text = "${item.resolution} · ${item.containerExt}",
                                style = TelemetryTextStyle,
                                color = AccentGreen,
                                fontSize = 11.5.sp,
                                maxLines = 1
                            )
                            if (isPaused) {
                                Text("·", color = TextMuted, fontSize = 11.5.sp)
                                Text(
                                    text = "Paused",
                                    style = TelemetryTextStyle,
                                    color = StatusCanceled,
                                    fontSize = 11.5.sp,
                                    fontWeight = FontWeight.Bold
                                )
                            }
                            Text("·", color = TextMuted, fontSize = 11.5.sp)
                            Text(
                                text = cleanDownloadStatus(item.statusText, item.resolution, item.containerExt),
                                style = TelemetryTextStyle,
                                color = TextMuted,
                                fontSize = 11.5.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f)
                            )
                        }
                    }
                }
            }
        }

        // 4. Recent Downloads Section (matching desktop up to 5 items)
        item {
            Spacer(Modifier.height(6.dp))
            Text(
                text = "Recent Downloads",
                color = TextPrimary,
                fontSize = 15.sp,
                fontWeight = FontWeight.Bold
            )
        }

        if (completedList.isEmpty()) {
            item {
                ConsoleCard(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp)) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        Box(
                            modifier = Modifier
                                .size(34.dp)
                                .clip(RoundedCornerShape(RadiusControl))
                                .background(BgElevated)
                                .border(1.dp, BorderSubtle, RoundedCornerShape(RadiusControl)),
                            contentAlignment = Alignment.Center
                        ) {
                            DesktopNavIcon(tab = AppTab.COMPLETED, color = TextMuted, size = 16.dp)
                        }
                        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(
                                text = "No recent downloads",
                                color = TextPrimary,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Bold
                            )
                            Text(
                                text = "Completed VODs and clips will appear here with quick open access.",
                                color = TextMuted,
                                fontSize = 12.sp
                            )
                        }
                    }
                }
            }
        } else {
            items(completedList.take(5), key = { "recent_${it.id}" }) { item ->
                HistoryDownloadCard(item = item, onOpen = onOpenCompleted)
            }
        }
    }

        pendingCancel?.let { item ->
            ConfirmDialog(
                title = "Cancel download?",
                message = "\"${item.title}\" will stop and any partial file will be removed.",
                confirmLabel = "Cancel download",
                dismissLabel = "Keep downloading",
                destructive = true,
                onConfirm = { onCancel(item) },
                onDismiss = { pendingCancel = null }
            )
        }
    }
}

@Composable
private fun DownloadOptionsSummary(
    summary: String,
    expanded: Boolean,
    onToggle: () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = 48.dp)
            .clip(RoundedCornerShape(RadiusControl))
            .clickable(onClick = onToggle)
            .semantics {
                role = Role.Button
                stateDescription = if (expanded) "Expanded" else "Collapsed"
                contentDescription = "Download options, $summary"
            }
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = "Options",
            color = TextPrimary,
            fontSize = 13.sp,
            fontWeight = FontWeight.Bold
        )
        Spacer(Modifier.width(8.dp))
        Text(
            text = summary,
            style = TelemetryTextStyle,
            color = TextMuted,
            fontSize = 12.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f)
        )
        Icon(
            imageVector = if (expanded) Icons.Default.KeyboardArrowUp else Icons.Default.KeyboardArrowDown,
            contentDescription = null,
            tint = TextMuted
        )
    }
}

@Composable
private fun UrlTextField(
    value: String,
    onValueChange: (String) -> Unit,
    onClear: () -> Unit,
    modifier: Modifier = Modifier
) {
    OutlinedTextField(
        value = value,
        onValueChange = onValueChange,
        placeholder = {
            Text(
                text = "Paste Kick VOD or clip URL here...",
                color = TextMuted,
                fontSize = 13.5.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        },
        trailingIcon = if (value.isNotEmpty()) {
            {
                IconButton(onClick = onClear) {
                    Icon(
                        imageVector = Icons.Default.Close,
                        contentDescription = "Clear URL",
                        tint = TextMuted,
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
        } else {
            null
        },
        singleLine = true,
        shape = RoundedCornerShape(RadiusControl),
        modifier = modifier,
        colors = OutlinedTextFieldDefaults.colors(
            focusedBorderColor = AccentGreen,
            unfocusedBorderColor = BorderSubtle,
            focusedTextColor = TextPrimary,
            unfocusedTextColor = TextPrimary,
            cursorColor = AccentGreen,
            focusedContainerColor = BgElevated,
            unfocusedContainerColor = BgElevated
        )
    )
}

@Composable
private fun PrimaryDownloadButton(
    enabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier.defaultMinSize(minHeight = 48.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = AccentGreen,
            contentColor = Color.Black,
            disabledContainerColor = BgElevated,
            disabledContentColor = TextMuted
        ),
        border = BorderStroke(
            width = if (enabled) 1.5.dp else 1.dp,
            color = if (enabled) PrimaryBorder else BorderSubtle
        ),
        shape = RoundedCornerShape(8.dp),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 10.dp)
    ) {
        Text(
            text = if (enabled) "▶ Download" else "Download",
            fontWeight = FontWeight.Bold,
            fontSize = 13.5.sp,
            maxLines = 1,
            softWrap = false
        )
    }
}

@Composable
private fun TimeInputBox(
    label: String,
    value: String,
    placeholder: String,
    isError: Boolean,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier
) {
    Row(
        modifier = modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        Text(
            text = label,
            color = TextMuted,
            fontSize = 12.5.sp
        )
        OutlinedTextField(
            value = value,
            onValueChange = onValueChange,
            placeholder = {
                Text(
                    text = placeholder,
                    style = TelemetryTextStyle,
                    color = TextMuted,
                    fontSize = 11.5.sp
                )
            },
            textStyle = TelemetryTextStyle.copy(fontSize = 12.sp, color = TextPrimary),
            singleLine = true,
            isError = isError,
            shape = RoundedCornerShape(6.dp),
            modifier = Modifier.weight(1f),
            colors = OutlinedTextFieldDefaults.colors(
                focusedBorderColor = AccentGreen,
                unfocusedBorderColor = BorderSubtle,
                errorBorderColor = StatusFailed,
                focusedTextColor = TextPrimary,
                unfocusedTextColor = TextPrimary,
                cursorColor = AccentGreen,
                focusedContainerColor = BgElevated,
                unfocusedContainerColor = BgElevated
            )
        )
    }
}

@Composable
private fun TerminalTabContent(logs: List<String>, onClear: () -> Unit) {
    val listState = rememberLazyListState()
    var confirmClear by remember { mutableStateOf(false) }
    LaunchedEffect(logs.size) {
        if (logs.isNotEmpty()) {
            val lastVisible = listState.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: -1
            // Only follow new lines when the reader is already near the bottom.
            if (logs.size <= 1 || lastVisible >= logs.lastIndex - 1) {
                listState.scrollToItem(logs.lastIndex)
            }
        }
    }

    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(
                modifier = Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text(
                    text = "Terminal Output",
                    color = TextPrimary,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.Bold
                )
                Text(
                    text = "· ${logs.size} lines",
                    style = TelemetryTextStyle,
                    color = TextMuted,
                    fontSize = 12.sp
                )
            }
            ConsoleSecondaryButton(
                text = "Clear Logs",
                onClick = { confirmClear = true },
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
            )
        }

        ConsoleCard(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(12.dp)
        ) {
            if (logs.isEmpty()) {
                Text(
                    text = "No logs yet.",
                    style = TelemetryTextStyle,
                    color = TextMuted,
                    fontSize = 12.sp
                )
            } else {
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxSize(),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    items(logs) { line ->
                        val lineColor = when {
                            line.contains("[error]") ||
                                line.contains("[extractor error]") ||
                                line.contains("[updater error]") ||
                                line.contains("[config error]") -> StatusFailed
                            line.contains("[cancel]") || line.contains("[pause]") -> StatusCanceled
                            line.startsWith(">>>") ||
                                line.contains("Extracted '") ||
                                line.contains("[resume]") ||
                                line.contains("[done]") ||
                                line.contains("[updater] Update available:") -> AccentGreen
                            else -> LogTextNormal
                        }
                        Text(
                            text = line,
                            style = TelemetryTextStyle,
                            color = lineColor,
                            fontSize = 11.5.sp
                        )
                    }
                }
            }
        }

        if (confirmClear) {
            ConfirmDialog(
                title = "Clear logs?",
                message = "This removes every line from the log view. Downloads and history are not affected.",
                confirmLabel = "Clear logs",
                onConfirm = onClear,
                onDismiss = { confirmClear = false }
            )
        }
    }
}

@Composable
private fun CompletedTabContent(
    items: List<DownloadTaskItem>,
    onClear: () -> Unit,
    onOpen: (DownloadTaskItem) -> Unit
) {
    var confirmClear by remember { mutableStateOf(false) }
    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(
                modifier = Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text(
                    text = "Completed Downloads",
                    color = TextPrimary,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.Bold
                )
                if (items.isNotEmpty()) {
                    Text(
                        text = "· ${items.size}",
                        style = TelemetryTextStyle,
                        color = TextMuted,
                        fontSize = 12.5.sp
                    )
                }
            }
            if (items.isNotEmpty()) {
                ConsoleSecondaryButton(
                    text = "Clear",
                    onClick = { confirmClear = true },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
                )
            }
        }

        if (items.isEmpty()) {
            ConsoleCard(contentPadding = PaddingValues(18.dp)) {
                Text(
                    text = "No completed downloads yet.",
                    color = TextMuted,
                    fontSize = 13.sp
                )
            }
        } else {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                items(items, key = { it.id }) { item ->
                    HistoryDownloadCard(item = item, onOpen = onOpen)
                }
            }
        }

        if (confirmClear) {
            ConfirmDialog(
                title = "Clear completed list?",
                message = "This removes the history entries. Download files on disk are not deleted.",
                confirmLabel = "Clear list",
                onConfirm = onClear,
                onDismiss = { confirmClear = false }
            )
        }
    }
}

@Composable
private fun AboutTabContent(
    appVersion: String,
    folderLabel: String,
    onPickFolder: () -> Unit,
    onResetFolder: () -> Unit,
    updateState: UpdateCheckState,
    checkUpdatesOnLaunch: Boolean,
    onToggleCheckUpdates: (Boolean) -> Unit,
    onCheckForUpdates: () -> Unit,
    onOpenRelease: (String) -> Unit
) {
    val context = LocalContext.current
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        // Brand Header matching desktop
        Row(verticalAlignment = Alignment.CenterVertically) {
            BrandFiveMark(modifier = Modifier.size(40.dp))
            Spacer(Modifier.width(12.dp))
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = "5wi's Kick Downloader",
                    color = TextPrimary,
                    fontWeight = FontWeight.Bold,
                    fontSize = 17.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    text = "Lightweight Kick.com VOD and clip downloader written in Rust.",
                    color = TextMuted,
                    fontSize = 12.5.sp
                )
            }
        }

        Spacer(Modifier.height(4.dp))

        // Quick help for first-run users
        ConsoleCard(contentPadding = PaddingValues(16.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = "How to download",
                    color = TextPrimary,
                    fontSize = 14.5.sp,
                    fontWeight = FontWeight.Bold
                )
                Text(
                    text = "1. Paste a Kick VOD, clip, or .m3u8 link. A preview appears automatically.",
                    color = TextMuted,
                    fontSize = 13.sp,
                    lineHeight = 19.sp
                )
                Text(
                    text = "2. Optional: open Options to trim or change quality and format. Defaults are fine.",
                    color = TextMuted,
                    fontSize = 13.sp,
                    lineHeight = 19.sp
                )
                Text(
                    text = "3. Tap Download. Progress and engine output live in the Logs tab.",
                    color = TextMuted,
                    fontSize = 13.sp,
                    lineHeight = 19.sp
                )
            }
        }

        // Storage Destination Card
        ConsoleCard(contentPadding = PaddingValues(16.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = "Output Destination",
                    color = TextPrimary,
                    fontSize = 14.5.sp,
                    fontWeight = FontWeight.Bold
                )
                Text(
                    text = folderLabel,
                    style = TelemetryTextStyle,
                    color = AccentGreen,
                    fontSize = 12.5.sp
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = onPickFolder,
                        colors = ButtonDefaults.buttonColors(
                            containerColor = AccentGreen,
                            contentColor = Color.Black
                        ),
                        shape = RoundedCornerShape(RadiusControl),
                        modifier = Modifier.defaultMinSize(minHeight = 40.dp)
                    ) {
                        Icon(
                            imageVector = Icons.Default.FolderOpen,
                            contentDescription = null,
                            modifier = Modifier.size(16.dp)
                        )
                        Spacer(Modifier.width(6.dp))
                        Text("Choose folder", fontWeight = FontWeight.Bold, fontSize = 12.sp)
                    }
                    ConsoleSecondaryButton(
                        text = "Default",
                        onClick = onResetFolder
                    )
                }
            }
        }

        // Software Updates Card matching desktop
        ConsoleCard(contentPadding = PaddingValues(16.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Software Updates",
                            color = TextPrimary,
                            fontSize = 14.5.sp,
                            fontWeight = FontWeight.Bold
                        )
                        Text(
                            text = "Installed: v$appVersion · Android APK",
                            style = TelemetryTextStyle,
                            color = TextMuted,
                            fontSize = 11.5.sp
                        )
                    }
                    val busy = updateState is UpdateCheckState.Checking
                    ConsoleSecondaryButton(
                        text = if (busy) "Checking..." else "Check for Updates",
                        onClick = onCheckForUpdates,
                        enabled = !busy,
                        textColor = if (busy) TextMuted else TextPrimary
                    )
                }

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(6.dp))
                        .clickable { onToggleCheckUpdates(!checkUpdatesOnLaunch) }
                        .padding(vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    Checkbox(
                        checked = checkUpdatesOnLaunch,
                        onCheckedChange = onToggleCheckUpdates,
                        colors = CheckboxDefaults.colors(
                            checkedColor = AccentGreen,
                            checkmarkColor = Color.Black,
                            uncheckedColor = BorderHover
                        )
                    )
                    Text(
                        text = "Check for updates when app launches",
                        color = TextPrimary,
                        fontSize = 13.sp
                    )
                }

                when (updateState) {
                    UpdateCheckState.Idle -> {}
                    UpdateCheckState.Checking -> {
                        Text(
                            text = "Checking GitHub Releases for a newer version...",
                            style = TelemetryTextStyle,
                            color = TextMuted,
                            fontSize = 12.sp
                        )
                    }
                    is UpdateCheckState.UpToDate -> {
                        Text(
                            text = "You are on the latest version (${updateState.version}).",
                            style = TelemetryTextStyle,
                            color = AccentGreen,
                            fontSize = 12.sp
                        )
                    }
                    is UpdateCheckState.Available -> {
                        val sizeSuffix = if (updateState.info.assetSize > 0L) {
                            " (${formatBytes(updateState.info.assetSize)})"
                        } else {
                            ""
                        }
                        Text(
                            text = "New release ${displayReleaseVersion(updateState.info.tagName)} ready$sizeSuffix",
                            style = TelemetryTextStyle,
                            color = AccentGreen,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Bold
                        )
                        if (updateState.info.releaseNotes.isNotEmpty()) {
                            Text(
                                text = updateState.info.releaseNotes,
                                color = TextMuted,
                                fontSize = 11.5.sp,
                                maxLines = 4,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        Text(
                            text = "Get APK opens the release page in your browser, then install it from there.",
                            color = TextMuted,
                            fontSize = 12.sp
                        )
                        Button(
                            onClick = {
                                onOpenRelease(updateState.info.assetDownloadUrl ?: updateState.info.htmlUrl)
                            },
                            colors = ButtonDefaults.buttonColors(
                                containerColor = AccentGreen,
                                contentColor = Color.Black
                            ),
                            shape = RoundedCornerShape(RadiusControl),
                            modifier = Modifier.defaultMinSize(minHeight = 48.dp)
                        ) {
                            Text("Get APK", fontWeight = FontWeight.Bold, fontSize = 12.5.sp)
                        }
                    }
                    is UpdateCheckState.Error -> {
                        Text(
                            text = updateState.message,
                            style = TelemetryTextStyle,
                            color = StatusFailed,
                            fontSize = 12.sp
                        )
                    }
                }
            }
        }

        // Architecture & Engine Card matching desktop
        ConsoleCard(contentPadding = PaddingValues(16.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = "Architecture & Engine",
                    color = TextPrimary,
                    fontSize = 14.5.sp,
                    fontWeight = FontWeight.Bold
                )
                Text(
                    text = "Built natively in Rust + Kotlin Jetpack Compose using reqwest (rustls), JNI, Android Foreground Service, Scoped Storage / SAF, and MediaMuxer for low-resource HLS stream downloading and time slicing.",
                    color = TextMuted,
                    fontSize = 13.sp,
                    lineHeight = 19.sp
                )
            }
        }

        // Credits & Acknowledgments Card matching desktop
        ConsoleCard(contentPadding = PaddingValues(16.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = "Credits & Acknowledgments",
                    color = TextPrimary,
                    fontSize = 14.5.sp,
                    fontWeight = FontWeight.Bold
                )
                Text(
                    text = "M3U8 URL Extractor logic powered by kickvod-extractor by mortyobnoxious:",
                    color = TextMuted,
                    fontSize = 13.sp
                )
                Text(
                    text = "https://github.com/mortyobnoxious/kickvod-extractor",
                    color = AccentGreen,
                    fontSize = 12.5.sp,
                    textDecoration = TextDecoration.Underline,
                    modifier = Modifier.clickable {
                        openExternalUrl(context, "https://github.com/mortyobnoxious/kickvod-extractor")
                    }
                )
            }
        }

        // License Card matching desktop
        ConsoleCard(contentPadding = PaddingValues(16.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    Text(
                        text = "License",
                        color = TextPrimary,
                        fontSize = 14.5.sp,
                        fontWeight = FontWeight.Bold
                    )
                    Text(
                        text = "· GNU GPL-3.0",
                        style = TelemetryTextStyle,
                        color = AccentGreen,
                        fontSize = 12.5.sp
                    )
                }
                Text(
                    text = "5KD - 5wi's Kick Downloader is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, version 3 of the License (GPL-3.0).",
                    color = TextMuted,
                    fontSize = 13.sp,
                    lineHeight = 19.sp
                )
                Text(
                    text = "https://www.gnu.org/licenses/gpl-3.0.en.html",
                    color = AccentGreen,
                    fontSize = 12.5.sp,
                    textDecoration = TextDecoration.Underline,
                    modifier = Modifier.clickable {
                        openExternalUrl(context, "https://www.gnu.org/licenses/gpl-3.0.en.html")
                    }
                )
            }
        }
    }
}
