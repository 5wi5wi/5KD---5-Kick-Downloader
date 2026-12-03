package com.fivekd.downloader

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Terminal
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.NavigationRailItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.fivekd.downloader.core.AppTab
import com.fivekd.downloader.core.UpdateState
import com.fivekd.downloader.ui.FiveKdViewModel
import com.fivekd.downloader.ui.components.FiveKdBrandMark
import com.fivekd.downloader.ui.screens.AboutScreen
import com.fivekd.downloader.ui.screens.CompletedScreen
import com.fivekd.downloader.ui.screens.DownloadsScreen
import com.fivekd.downloader.ui.screens.TerminalScreen
import com.fivekd.downloader.ui.theme.FiveKdColors
import com.fivekd.downloader.ui.theme.FiveKdTheme

class MainActivity : ComponentActivity() {

    private val viewModel: FiveKdViewModel by viewModels()

    private val notificationPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { /* Permission result handled gracefully by ForegroundService */ }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )

        requestNotificationPermissionIfNeeded()
        handleIncomingIntent(intent)

        setContent {
            FiveKdTheme {
                FiveKdRootApp(viewModel = viewModel)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIncomingIntent(intent)
    }

    private fun requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val granted = ContextCompat.checkSelfPermission(
                this,
                Manifest.permission.POST_NOTIFICATIONS,
            ) == PackageManager.PERMISSION_GRANTED
            if (!granted) {
                notificationPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }
    }

    private fun handleIncomingIntent(intent: Intent?) {
        if (intent == null) return
        when (intent.action) {
            Intent.ACTION_SEND -> {
                val sharedText = intent.getStringExtra(Intent.EXTRA_TEXT)
                if (!sharedText.isNullOrBlank()) {
                    viewModel.onSharedUrlReceived(sharedText)
                }
            }
            Intent.ACTION_VIEW -> {
                val dataUri = intent.dataString
                if (!dataUri.isNullOrBlank()) {
                    viewModel.onSharedUrlReceived(dataUri)
                }
            }
        }
    }
}

private fun AppTab.icon(): ImageVector = when (this) {
    AppTab.DOWNLOADS -> Icons.Rounded.Download
    AppTab.TERMINAL -> Icons.Rounded.Terminal
    AppTab.COMPLETED -> Icons.Rounded.CheckCircle
    AppTab.ABOUT -> Icons.Rounded.Info
}

@Composable
private fun FiveKdRootApp(viewModel: FiveKdViewModel) {
    val state by viewModel.uiState.collectAsStateWithLifecycle()
    val snackbarHostState = remember { SnackbarHostState() }
    val config = LocalConfiguration.current
    val useNavigationRail = config.screenWidthDp >= 600

    val folderPickerLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocumentTree()
    ) { uri ->
        if (uri != null) {
            viewModel.onCustomFolderSelected(uri)
        }
    }

    LaunchedEffect(state.snackbarMessage) {
        val msg = state.snackbarMessage ?: return@LaunchedEffect
        snackbarHostState.showSnackbar(msg)
        viewModel.consumeSnackbar()
    }

    fun badgeFor(tab: AppTab): String? = when (tab) {
        AppTab.DOWNLOADS -> state.activeDownloads.size.takeIf { it > 0 }?.toString()
        AppTab.TERMINAL -> null
        AppTab.COMPLETED -> state.completedDownloads.size.takeIf { it > 0 }?.toString()
        AppTab.ABOUT -> if (state.updateState is UpdateState.Available || state.updateState is UpdateState.Downloading) "1" else null
    }

    Scaffold(
        modifier = Modifier
            .fillMaxSize()
            .background(FiveKdColors.VoidBlack)
            .imePadding(),
        containerColor = FiveKdColors.VoidBlack,
        contentWindowInsets = WindowInsets.safeDrawing,
        snackbarHost = {
            SnackbarHost(hostState = snackbarHostState) { data ->
                Snackbar(
                    snackbarData = data,
                    containerColor = FiveKdColors.ElevatedPanel,
                    contentColor = FiveKdColors.CrispWhite,
                    actionColor = FiveKdColors.KickGreen,
                )
            }
        },
        topBar = {
            if (!useNavigationRail) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(FiveKdColors.VoidBlack)
                        .statusBarsPadding(),
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            FiveKdBrandMark(size = 30.dp)
                            Column {
                                Text(
                                    text = "5KD",
                                    style = MaterialTheme.typography.titleMedium.copy(
                                        fontSize = 16.sp,
                                        fontWeight = FontWeight.Bold,
                                    ),
                                )
                                Text(
                                    text = "Kick Downloader",
                                    style = MaterialTheme.typography.bodySmall.copy(fontSize = 11.sp),
                                )
                            }
                        }
                        Text(
                            text = BuildConfig.APP_VERSION_TAG,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 11.5.sp,
                            color = FiveKdColors.KickGreen,
                            fontWeight = FontWeight.Bold,
                        )
                    }
                    HorizontalDivider(color = FiveKdColors.HairlineBorder, thickness = 1.dp)
                }
            }
        },
        bottomBar = {
            if (!useNavigationRail) {
                Column(modifier = Modifier.background(FiveKdColors.VoidBlack)) {
                    HorizontalDivider(color = FiveKdColors.HairlineBorder, thickness = 1.dp)
                    NavigationBar(
                        containerColor = FiveKdColors.VoidBlack,
                        tonalElevation = 0.dp,
                    ) {
                        AppTab.entries.forEach { tab ->
                            val selected = state.currentTab == tab
                            val badge = badgeFor(tab)
                            NavigationBarItem(
                                selected = selected,
                                onClick = { viewModel.selectTab(tab) },
                                icon = {
                                    BadgedBox(
                                        badge = {
                                            if (badge != null) {
                                                Badge(
                                                    containerColor = FiveKdColors.KickGreen,
                                                    contentColor = FiveKdColors.VoidBlack,
                                                ) {
                                                    Text(
                                                        text = badge,
                                                        fontFamily = FontFamily.Monospace,
                                                        fontWeight = FontWeight.Bold,
                                                        fontSize = 10.sp,
                                                    )
                                                }
                                            }
                                        }
                                    ) {
                                        Icon(tab.icon(), contentDescription = tab.label)
                                    }
                                },
                                label = {
                                    Text(
                                        text = tab.label,
                                        fontSize = 11.sp,
                                        fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
                                    )
                                },
                                colors = NavigationBarItemDefaults.colors(
                                    selectedIconColor = FiveKdColors.KickGreen,
                                    selectedTextColor = FiveKdColors.KickGreen,
                                    indicatorColor = FiveKdColors.KickGreenTint,
                                    unselectedIconColor = FiveKdColors.SlateMuted,
                                    unselectedTextColor = FiveKdColors.SlateMuted,
                                ),
                            )
                        }
                    }
                }
            }
        },
    ) { innerPadding ->
        Row(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .background(FiveKdColors.VoidBlack),
        ) {
            if (useNavigationRail) {
                NavigationRail(
                    containerColor = FiveKdColors.VoidBlack,
                    header = {
                        Column(
                            horizontalAlignment = Alignment.CenterHorizontally,
                            modifier = Modifier.padding(vertical = 12.dp),
                        ) {
                            FiveKdBrandMark(size = 34.dp)
                            Spacer(Modifier.width(4.dp))
                            Text(
                                text = "5KD",
                                fontWeight = FontWeight.Bold,
                                fontSize = 13.sp,
                                color = FiveKdColors.CrispWhite,
                            )
                        }
                    },
                ) {
                    AppTab.entries.forEach { tab ->
                        val selected = state.currentTab == tab
                        val badge = badgeFor(tab)
                        NavigationRailItem(
                            selected = selected,
                            onClick = { viewModel.selectTab(tab) },
                            icon = {
                                BadgedBox(
                                    badge = {
                                        if (badge != null) {
                                            Badge(
                                                containerColor = FiveKdColors.KickGreen,
                                                contentColor = FiveKdColors.VoidBlack,
                                            ) {
                                                Text(badge, fontFamily = FontFamily.Monospace, fontSize = 10.sp)
                                            }
                                        }
                                    }
                                ) {
                                    Icon(tab.icon(), contentDescription = tab.label)
                                }
                            },
                            label = { Text(tab.label, fontSize = 11.sp) },
                            colors = NavigationRailItemDefaults.colors(
                                selectedIconColor = FiveKdColors.KickGreen,
                                selectedTextColor = FiveKdColors.KickGreen,
                                indicatorColor = FiveKdColors.KickGreenTint,
                                unselectedIconColor = FiveKdColors.SlateMuted,
                                unselectedTextColor = FiveKdColors.SlateMuted,
                            ),
                        )
                    }
                }
                VerticalDivider(
                    modifier = Modifier.fillMaxHeight(),
                    thickness = 1.dp,
                    color = FiveKdColors.HairlineBorder,
                )
            }

            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight(),
            ) {
                when (state.currentTab) {
                    AppTab.DOWNLOADS -> DownloadsScreen(
                        state = state,
                        onUrlChange = viewModel::onUrlChanged,
                        onStartTimeChange = viewModel::onStartTimeChanged,
                        onEndTimeChange = viewModel::onEndTimeChanged,
                        onApplyTrimBounds = viewModel::applyTrimBounds,
                        onResolutionChange = viewModel::onResolutionChanged,
                        onContainerChange = viewModel::onContainerExtChanged,
                        onPickFolder = { folderPickerLauncher.launch(null) },
                        onResetFolder = viewModel::resetOutputFolderToDefault,
                        onStartDownload = viewModel::startDownload,
                        onDismissPreview = viewModel::dismissVodPreview,
                        onRefreshPreview = viewModel::triggerVodPreview,
                        onTogglePause = viewModel::togglePauseDownload,
                        onCancelDownload = viewModel::cancelDownload,
                        onOpenCompleted = viewModel::openCompletedItem,
                        onShareCompleted = viewModel::shareCompletedItem,
                        onDismissUpdateBanner = viewModel::dismissUpdateBanner,
                        onTriggerUpdate = viewModel::downloadAndInstallUpdate,
                        onShowMessage = viewModel::showMessage,
                    )
                    AppTab.TERMINAL -> TerminalScreen(
                        logs = state.terminalLogs,
                        onClearLogs = viewModel::clearLogs,
                    )
                    AppTab.COMPLETED -> CompletedScreen(
                        completedDownloads = state.completedDownloads,
                        onOpen = viewModel::openCompletedItem,
                        onShare = viewModel::shareCompletedItem,
                    )
                    AppTab.ABOUT -> AboutScreen(
                        state = state,
                        onCheckUpdates = viewModel::checkForUpdates,
                        onDownloadUpdate = viewModel::downloadAndInstallUpdate,
                        onInstallApk = viewModel::installDownloadedApk,
                        onToggleAutoCheck = viewModel::setCheckUpdatesOnLaunch,
                        onGithubRepoChanged = viewModel::setGithubRepo,
                    )
                }
            }
        }
    }
}
