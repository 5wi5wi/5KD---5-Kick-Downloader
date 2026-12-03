package com.fivekd.downloader.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.Movie
import androidx.compose.material.icons.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Share
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.RangeSlider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.AsyncImage
import com.fivekd.downloader.core.ContainerExt
import com.fivekd.downloader.core.DownloadItem
import com.fivekd.downloader.core.DownloadStatus
import com.fivekd.downloader.core.ExtractedVodMeta
import com.fivekd.downloader.core.KickExtractor
import com.fivekd.downloader.core.Resolution
import com.fivekd.downloader.core.TimeUtils
import com.fivekd.downloader.core.UpdateReleaseInfo
import com.fivekd.downloader.core.UpdateState
import com.fivekd.downloader.core.VodPreviewState
import com.fivekd.downloader.ui.FiveKdUiState
import com.fivekd.downloader.ui.components.ConsoleCard
import com.fivekd.downloader.ui.components.ProgressTelemetryRow
import com.fivekd.downloader.ui.theme.FiveKdColors

@Composable
fun DownloadsScreen(
    state: FiveKdUiState,
    onUrlChange: (String, Boolean) -> Unit,
    onStartTimeChange: (String) -> Unit,
    onEndTimeChange: (String) -> Unit,
    onApplyTrimBounds: (Double, Double, Double) -> Unit,
    onResolutionChange: (Resolution) -> Unit,
    onContainerChange: (ContainerExt) -> Unit,
    onPickFolder: () -> Unit,
    onResetFolder: () -> Unit,
    onStartDownload: () -> Unit,
    onDismissPreview: () -> Unit,
    onRefreshPreview: (String) -> Unit,
    onTogglePause: (Int) -> Unit,
    onCancelDownload: (Int) -> Unit,
    onOpenCompleted: (DownloadItem) -> Unit,
    onShareCompleted: (DownloadItem) -> Unit,
    onDismissUpdateBanner: () -> Unit,
    onTriggerUpdate: (UpdateReleaseInfo) -> Unit,
    onShowMessage: (String) -> Unit,
) {
    val clipboard = LocalClipboardManager.current
    val canDownload = state.urlInput.trim().isNotEmpty()
    var qualityMenuOpen by remember { mutableStateOf(false) }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // Optional Update Banner
        val updateAvail = state.updateState as? UpdateState.Available
        if (updateAvail != null && !state.updateBannerDismissed) {
            item(key = "update_banner") {
                ConsoleCard(
                    containerColor = FiveKdColors.KickGreenTint,
                    borderColor = FiveKdColors.KickGreen,
                    paddingVertical = 10.dp,
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "Update ${updateAvail.info.tagName} available",
                                style = MaterialTheme.typography.titleSmall.copy(color = FiveKdColors.KickGreen),
                            )
                            Text(
                                text = updateAvail.info.assetName,
                                style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            OutlinedButton(
                                onClick = onDismissUpdateBanner,
                                shape = RoundedCornerShape(7.dp),
                                border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                                colors = ButtonDefaults.outlinedButtonColors(
                                    containerColor = FiveKdColors.ElevatedPanel,
                                    contentColor = FiveKdColors.SlateMuted,
                                ),
                                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                                modifier = Modifier.heightIn(min = 40.dp),
                            ) {
                                Text("Later", fontSize = 12.sp)
                            }
                            Button(
                                onClick = { onTriggerUpdate(updateAvail.info) },
                                shape = RoundedCornerShape(7.dp),
                                colors = ButtonDefaults.buttonColors(
                                    containerColor = FiveKdColors.KickGreen,
                                    contentColor = FiveKdColors.VoidBlack,
                                ),
                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                                modifier = Modifier.heightIn(min = 40.dp),
                            ) {
                                Text("Update", fontWeight = FontWeight.Bold, fontSize = 12.sp)
                            }
                        }
                    }
                }
            }
        }

        // 1. Cohesive Broadcast Console Control Card
        item(key = "broadcast_console") {
            ConsoleCard(paddingHorizontal = 14.dp, paddingVertical = 12.dp) {
                // URL Input
                OutlinedTextField(
                    value = state.urlInput,
                    onValueChange = { onUrlChange(it, false) },
                    modifier = Modifier.fillMaxWidth(),
                    singleLine = true,
                    placeholder = {
                        Text(
                            text = "Paste Kick VOD, clip, or .m3u8 URL...",
                            color = FiveKdColors.SlateMuted,
                            fontSize = 13.5.sp,
                        )
                    },
                    trailingIcon = {
                        if (state.urlInput.isNotEmpty()) {
                            IconButton(onClick = { onUrlChange("", false) }) {
                                Icon(
                                    imageVector = Icons.Rounded.Close,
                                    contentDescription = "Clear URL",
                                    tint = FiveKdColors.SlateMuted,
                                )
                            }
                        }
                    },
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(
                        onDone = { if (canDownload) onStartDownload() }
                    ),
                    shape = RoundedCornerShape(7.dp),
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedContainerColor = FiveKdColors.ElevatedPanel,
                        unfocusedContainerColor = FiveKdColors.ElevatedPanel,
                        focusedBorderColor = FiveKdColors.KickGreen,
                        unfocusedBorderColor = FiveKdColors.HairlineBorder,
                        focusedTextColor = FiveKdColors.CrispWhite,
                        unfocusedTextColor = FiveKdColors.CrispWhite,
                        cursorColor = FiveKdColors.KickGreen,
                    ),
                )

                Spacer(Modifier.height(10.dp))

                // Paste + Primary Download CTA (48dp touch targets)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedButton(
                        onClick = {
                            val clipText = clipboard.getText()?.text?.trim().orEmpty()
                            if (clipText.isNotEmpty()) {
                                onUrlChange(clipText, true)
                            } else {
                                onShowMessage("Clipboard is empty")
                            }
                        },
                        modifier = Modifier
                            .weight(0.38f)
                            .heightIn(min = 48.dp),
                        shape = RoundedCornerShape(7.dp),
                        border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                        colors = ButtonDefaults.outlinedButtonColors(
                            containerColor = FiveKdColors.ElevatedPanel,
                            contentColor = FiveKdColors.CrispWhite,
                        ),
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.ContentPaste,
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                        )
                        Spacer(Modifier.width(6.dp))
                        Text("Paste", fontWeight = FontWeight.Bold, fontSize = 13.sp)
                    }

                    Button(
                        onClick = onStartDownload,
                        enabled = canDownload,
                        modifier = Modifier
                            .weight(0.62f)
                            .heightIn(min = 48.dp),
                        shape = RoundedCornerShape(7.dp),
                        border = BorderStroke(
                            width = if (canDownload) 1.5.dp else 1.dp,
                            color = if (canDownload) FiveKdColors.KickGreenStroke else FiveKdColors.HairlineBorder,
                        ),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = FiveKdColors.KickGreen,
                            contentColor = FiveKdColors.VoidBlack,
                            disabledContainerColor = FiveKdColors.ElevatedPanel,
                            disabledContentColor = FiveKdColors.SlateMuted,
                        ),
                    ) {
                        if (canDownload) {
                            Icon(
                                imageVector = Icons.Rounded.PlayArrow,
                                contentDescription = null,
                                modifier = Modifier.size(18.dp),
                            )
                            Spacer(Modifier.width(4.dp))
                        }
                        Text(
                            text = "Download",
                            fontWeight = FontWeight.Bold,
                            fontSize = 14.sp,
                        )
                    }
                }

                Spacer(Modifier.height(12.dp))
                HorizontalDivider(color = FiveKdColors.HairlineBorder, thickness = 1.dp)
                Spacer(Modifier.height(10.dp))

                // Time Slicing: Start (-ss) & End (-to)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = state.startTime,
                        onValueChange = onStartTimeChange,
                        modifier = Modifier.weight(1f),
                        singleLine = true,
                        label = { Text("Start (-ss)", fontSize = 11.sp) },
                        placeholder = {
                            Text(
                                "00:00:00",
                                fontFamily = FontFamily.Monospace,
                                color = FiveKdColors.SlateMuted,
                                fontSize = 12.sp,
                            )
                        },
                        textStyle = MaterialTheme.typography.labelMedium.copy(
                            color = FiveKdColors.CrispWhite,
                            fontWeight = FontWeight.Normal,
                        ),
                        shape = RoundedCornerShape(7.dp),
                        colors = OutlinedTextFieldDefaults.colors(
                            focusedContainerColor = FiveKdColors.ElevatedPanel,
                            unfocusedContainerColor = FiveKdColors.ElevatedPanel,
                            focusedBorderColor = FiveKdColors.KickGreen,
                            unfocusedBorderColor = FiveKdColors.HairlineBorder,
                            focusedLabelColor = FiveKdColors.KickGreen,
                            unfocusedLabelColor = FiveKdColors.SlateMuted,
                            cursorColor = FiveKdColors.KickGreen,
                        ),
                    )
                    OutlinedTextField(
                        value = state.endTime,
                        onValueChange = onEndTimeChange,
                        modifier = Modifier.weight(1f),
                        singleLine = true,
                        label = { Text("End (-to)", fontSize = 11.sp) },
                        placeholder = {
                            Text(
                                "HH:MM:SS",
                                fontFamily = FontFamily.Monospace,
                                color = FiveKdColors.SlateMuted,
                                fontSize = 12.sp,
                            )
                        },
                        textStyle = MaterialTheme.typography.labelMedium.copy(
                            color = FiveKdColors.CrispWhite,
                            fontWeight = FontWeight.Normal,
                        ),
                        shape = RoundedCornerShape(7.dp),
                        colors = OutlinedTextFieldDefaults.colors(
                            focusedContainerColor = FiveKdColors.ElevatedPanel,
                            unfocusedContainerColor = FiveKdColors.ElevatedPanel,
                            focusedBorderColor = FiveKdColors.KickGreen,
                            unfocusedBorderColor = FiveKdColors.HairlineBorder,
                            focusedLabelColor = FiveKdColors.KickGreen,
                            unfocusedLabelColor = FiveKdColors.SlateMuted,
                            cursorColor = FiveKdColors.KickGreen,
                        ),
                    )
                }

                Spacer(Modifier.height(10.dp))

                // Quality Dropdown & Format Toggle Chips
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Box(modifier = Modifier.weight(1f)) {
                        OutlinedButton(
                            onClick = { qualityMenuOpen = true },
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp),
                            shape = RoundedCornerShape(7.dp),
                            border = BorderStroke(1.dp, FiveKdColors.HairlineBorder),
                            colors = ButtonDefaults.outlinedButtonColors(
                                containerColor = FiveKdColors.ElevatedPanel,
                                contentColor = FiveKdColors.KickGreen,
                            ),
                            contentPadding = PaddingValues(horizontal = 10.dp),
                        ) {
                            Text(
                                text = state.resolution.label,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = FontWeight.Bold,
                                fontSize = 12.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        DropdownMenu(
                            expanded = qualityMenuOpen,
                            onDismissRequest = { qualityMenuOpen = false },
                            modifier = Modifier
                                .background(FiveKdColors.ConsoleSurface)
                                .border(1.dp, FiveKdColors.HoverBorder, RoundedCornerShape(7.dp)),
                        ) {
                            Resolution.entries.forEach { res ->
                                val selected = res == state.resolution
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            text = res.label,
                                            fontFamily = FontFamily.Monospace,
                                            fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
                                            color = if (selected) FiveKdColors.KickGreen else FiveKdColors.CrispWhite,
                                            fontSize = 12.5.sp,
                                        )
                                    },
                                    onClick = {
                                        qualityMenuOpen = false
                                        onResolutionChange(res)
                                    },
                                    modifier = Modifier.background(
                                        if (selected) FiveKdColors.KickGreenTint else Color.Transparent
                                    ),
                                )
                            }
                        }
                    }

                    Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                        ContainerExt.entries.forEach { ext ->
                            val selected = state.containerExt == ext
                            Surface(
                                modifier = Modifier
                                    .heightIn(min = 48.dp)
                                    .clip(RoundedCornerShape(7.dp))
                                    .clickable { onContainerChange(ext) },
                                shape = RoundedCornerShape(7.dp),
                                color = if (selected) FiveKdColors.KickGreenTint else FiveKdColors.ElevatedPanel,
                                border = BorderStroke(
                                    1.dp,
                                    if (selected) FiveKdColors.KickGreen else FiveKdColors.HairlineBorder,
                                ),
                            ) {
                                Box(
                                    contentAlignment = Alignment.Center,
                                    modifier = Modifier.padding(horizontal = 10.dp),
                                ) {
                                    Text(
                                        text = ext.dotUpper,
                                        fontFamily = FontFamily.Monospace,
                                        fontWeight = FontWeight.Bold,
                                        fontSize = 11.5.sp,
                                        color = if (selected) FiveKdColors.KickGreen else FiveKdColors.SlateMuted,
                                    )
                                }
                            }
                        }
                    }
                }

                Spacer(Modifier.height(10.dp))
                HorizontalDivider(color = FiveKdColors.HairlineBorder, thickness = 1.dp)
                Spacer(Modifier.height(10.dp))

                // Output Destination Row
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .padding(end = 8.dp),
                    ) {
                        Text(
                            text = "Output Folder",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        Text(
                            text = state.outputFolderLabel,
                            style = MaterialTheme.typography.labelMedium.copy(
                                color = FiveKdColors.CrispWhite,
                                fontWeight = FontWeight.Normal,
                            ),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        if (state.outputTreeUri.isNotBlank()) {
                            OutlinedButton(
                                onClick = onResetFolder,
                                modifier = Modifier.heightIn(min = 44.dp),
                                shape = RoundedCornerShape(7.dp),
                                border = BorderStroke(1.dp, FiveKdColors.HairlineBorder),
                                colors = ButtonDefaults.outlinedButtonColors(
                                    containerColor = FiveKdColors.ElevatedPanel,
                                    contentColor = FiveKdColors.SlateMuted,
                                ),
                                contentPadding = PaddingValues(horizontal = 10.dp),
                            ) {
                                Text("Default", fontSize = 12.sp)
                            }
                        }
                        OutlinedButton(
                            onClick = onPickFolder,
                            modifier = Modifier.heightIn(min = 44.dp),
                            shape = RoundedCornerShape(7.dp),
                            border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                            colors = ButtonDefaults.outlinedButtonColors(
                                containerColor = FiveKdColors.ElevatedPanel,
                                contentColor = FiveKdColors.CrispWhite,
                            ),
                            contentPadding = PaddingValues(horizontal = 10.dp),
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.FolderOpen,
                                contentDescription = null,
                                modifier = Modifier.size(16.dp),
                            )
                            Spacer(Modifier.width(5.dp))
                            Text("Folder", fontSize = 12.sp, fontWeight = FontWeight.Bold)
                        }
                    }
                }
            }
        }

        // 2. VOD Metadata & Interactive Trim Panel
        when (val preview = state.previewState) {
            VodPreviewState.Idle -> {}
            is VodPreviewState.Loading -> {
                item(key = "preview_loading") {
                    ConsoleCard {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = "Fetching VOD metadata...",
                                    style = MaterialTheme.typography.titleSmall.copy(color = FiveKdColors.KickGreen),
                                )
                                Text(
                                    text = preview.url,
                                    style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            OutlinedButton(
                                onClick = onDismissPreview,
                                shape = RoundedCornerShape(7.dp),
                                border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                                colors = ButtonDefaults.outlinedButtonColors(
                                    containerColor = FiveKdColors.ElevatedPanel,
                                    contentColor = FiveKdColors.SlateMuted,
                                ),
                                modifier = Modifier.heightIn(min = 40.dp),
                            ) {
                                Text("Cancel", fontSize = 12.sp)
                            }
                        }
                    }
                }
            }
            is VodPreviewState.Error -> {
                item(key = "preview_error") {
                    ConsoleCard {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                                Text(
                                    text = "Preview unavailable",
                                    style = MaterialTheme.typography.titleSmall.copy(color = FiveKdColors.SignalCanceled),
                                )
                                Text(
                                    text = preview.message,
                                    style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                OutlinedButton(
                                    onClick = { onRefreshPreview(preview.url) },
                                    shape = RoundedCornerShape(7.dp),
                                    border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                                    colors = ButtonDefaults.outlinedButtonColors(
                                        containerColor = FiveKdColors.ElevatedPanel,
                                        contentColor = FiveKdColors.CrispWhite,
                                    ),
                                    contentPadding = PaddingValues(horizontal = 10.dp),
                                    modifier = Modifier.heightIn(min = 40.dp),
                                ) {
                                    Text("Retry", fontSize = 12.sp)
                                }
                                IconButton(onClick = onDismissPreview) {
                                    Icon(
                                        Icons.Rounded.Close,
                                        contentDescription = "Dismiss preview error",
                                        tint = FiveKdColors.SlateMuted,
                                    )
                                }
                            }
                        }
                    }
                }
            }
            is VodPreviewState.Ready -> {
                item(key = "preview_ready") {
                    VodPreviewCard(
                        sourceUrl = preview.sourceUrl,
                        meta = preview.meta,
                        startTime = state.startTime,
                        endTime = state.endTime,
                        resolution = state.resolution,
                        containerExt = state.containerExt,
                        onApplyTrimBounds = onApplyTrimBounds,
                        onRefresh = { onRefreshPreview(preview.sourceUrl) },
                        onDismiss = onDismissPreview,
                    )
                }
            }
        }

        // 3. Active Queue Section Header
        item(key = "active_header") {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text("Active Queue", style = MaterialTheme.typography.titleMedium)
                if (state.activeDownloads.isNotEmpty()) {
                    Text(
                        text = "· ${state.activeDownloads.size}",
                        style = MaterialTheme.typography.labelMedium.copy(color = FiveKdColors.KickGreen),
                    )
                }
            }
        }

        if (state.activeDownloads.isEmpty()) {
            item(key = "active_empty") {
                ConsoleCard {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(38.dp)
                                .clip(RoundedCornerShape(7.dp))
                                .background(FiveKdColors.ElevatedPanel)
                                .border(1.dp, FiveKdColors.HairlineBorder, RoundedCornerShape(7.dp)),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.Download,
                                contentDescription = null,
                                tint = FiveKdColors.KickGreen,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                        Column {
                            Text("Queue is idle", style = MaterialTheme.typography.titleSmall)
                            Text(
                                "Paste or share any Kick VOD, clip, or .m3u8 URL above to start.",
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                    }
                }
            }
        } else {
            items(state.activeDownloads, key = { "active_${it.id}" }) { item ->
                ActiveDownloadCard(
                    item = item,
                    onTogglePause = { onTogglePause(item.id) },
                    onCancel = { onCancelDownload(item.id) },
                )
            }
        }

        // 4. Recent Downloads Header
        item(key = "recent_header") {
            Spacer(Modifier.height(4.dp))
            Text("Recent Downloads", style = MaterialTheme.typography.titleMedium)
        }

        if (state.completedDownloads.isEmpty()) {
            item(key = "recent_empty") {
                ConsoleCard {
                    Text("No recent downloads", style = MaterialTheme.typography.titleSmall)
                    Spacer(Modifier.height(2.dp))
                    Text(
                        "Completed VODs and clips will appear here with quick Open & Share access.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        } else {
            items(state.completedDownloads.take(5), key = { "recent_${it.id}" }) { item ->
                HistoryDownloadCard(
                    item = item,
                    onOpen = { onOpenCompleted(item) },
                    onShare = { onShareCompleted(item) },
                )
            }
        }
    }
}

@Composable
private fun VodPreviewCard(
    sourceUrl: String,
    meta: ExtractedVodMeta,
    startTime: String,
    endTime: String,
    resolution: Resolution,
    containerExt: ContainerExt,
    onApplyTrimBounds: (Double, Double, Double) -> Unit,
    onRefresh: () -> Unit,
    onDismiss: () -> Unit,
) {
    val (effectiveSecs, isSliced) = TimeUtils.computeEffectiveSliceSecs(meta.durationSecs, startTime, endTime)
    val estBytes = TimeUtils.estimateDownloadSizeBytes(meta, resolution, startTime, endTime)
    val fallbackStem = if (meta.channelSlug.isEmpty()) "Kick_VOD" else "${meta.channelSlug}_VOD"
    val savePreviewName = "${KickExtractor.sanitizeFilename(meta.sessionTitle, fallbackStem)}.${
        containerExt.effectiveExt(resolution == Resolution.AUDIO_ONLY)
    }"

    ConsoleCard {
        // 16:9 Thumbnail + Duration Badge
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .aspectRatio(16f / 9f)
                .clip(RoundedCornerShape(7.dp))
                .background(FiveKdColors.ElevatedPanel)
                .border(1.dp, FiveKdColors.HairlineBorder, RoundedCornerShape(7.dp)),
        ) {
            if (!meta.thumbnailUrl.isNullOrBlank()) {
                AsyncImage(
                    model = meta.thumbnailUrl,
                    contentDescription = meta.sessionTitle,
                    contentScale = ContentScale.Crop,
                    modifier = Modifier.fillMaxSize(),
                )
            } else {
                Icon(
                    imageVector = Icons.Rounded.Movie,
                    contentDescription = null,
                    tint = FiveKdColors.SlateMuted,
                    modifier = Modifier
                        .size(36.dp)
                        .align(Alignment.Center),
                )
            }

            if (meta.durationSecs != null) {
                Box(
                    modifier = Modifier
                        .align(Alignment.BottomEnd)
                        .padding(8.dp)
                        .clip(RoundedCornerShape(4.dp))
                        .background(Color.Black.copy(alpha = 0.85f))
                        .padding(horizontal = 6.dp, vertical = 3.dp),
                ) {
                    Text(
                        text = meta.durationFormatted,
                        style = MaterialTheme.typography.labelSmall.copy(
                            color = FiveKdColors.CrispWhite,
                            fontWeight = FontWeight.Bold,
                        ),
                    )
                }
            }
        }

        Spacer(Modifier.height(10.dp))

        // Title + Refresh/Dismiss
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = meta.sessionTitle,
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.titleSmall,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            IconButton(onClick = onRefresh) {
                Icon(
                    imageVector = Icons.Rounded.Refresh,
                    contentDescription = "Refresh metadata",
                    tint = FiveKdColors.SlateMuted,
                )
            }
            IconButton(onClick = onDismiss) {
                Icon(
                    imageVector = Icons.Rounded.Close,
                    contentDescription = "Hide metadata preview",
                    tint = FiveKdColors.SlateMuted,
                )
            }
        }

        // Channel · Type · Category · Date · Views
        val kindLabel = when {
            meta.isClip -> "Clip"
            meta.sourceType == "Direct M3U8 URL" -> "HLS"
            else -> "VOD"
        }
        val metaLine = buildList {
            add(kindLabel)
            meta.category?.let { add(it) }
            meta.publishedAt?.let { add(it) }
            meta.views?.let { add("${TimeUtils.formatWithCommas(it)} views") }
        }.joinToString(" · ")

        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = meta.channelSlug,
                style = MaterialTheme.typography.bodySmall.copy(
                    color = FiveKdColors.KickGreen,
                    fontWeight = FontWeight.Bold,
                ),
            )
            Text(
                text = " · $metaLine",
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }

        Spacer(Modifier.height(4.dp))

        // Duration/Slice · Qualities · Est. Size
        val specParts = buildList {
            if (isSliced && effectiveSecs != null) {
                add("Slice ${TimeUtils.formatSecsHms(effectiveSecs)}")
            } else {
                add(meta.durationFormatted)
            }
            if (meta.variants.isNotEmpty()) {
                add(meta.variants.take(4).joinToString(" / ") { it.label })
            } else {
                add(meta.sourceType)
            }
            if (estBytes != null) {
                add("Est. ~${TimeUtils.formatBytes(estBytes)}")
            }
        }.joinToString(" · ")

        Text(
            text = specParts,
            style = MaterialTheme.typography.labelSmall.copy(
                color = if (isSliced) FiveKdColors.KickGreen else FiveKdColors.SlateMuted,
            ),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )

        Spacer(Modifier.height(3.dp))
        Text(
            text = "Saves as: $savePreviewName",
            style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )

        // Interactive Dual-Handle Trim Seek Bar
        val dur = meta.durationSecs?.takeIf { it.isFinite() && it > 0.5 }
        if (dur != null) {
            Spacer(Modifier.height(10.dp))
            HorizontalDivider(color = FiveKdColors.HairlineBorder, thickness = 1.dp)
            Spacer(Modifier.height(10.dp))

            val minGap = if (dur > 2.0) 1.0 else (dur * 0.1).coerceAtLeast(0.1)
            val startS = (TimeUtils.parseHmsToSecs(startTime) ?: 0.0).coerceIn(0.0, (dur - minGap).coerceAtLeast(0.0))
            val endS = (TimeUtils.parseHmsToSecs(endTime) ?: dur).coerceIn((startS + minGap).coerceAtMost(dur), dur)
            var activeHandleIsStart by remember(sourceUrl) { mutableStateOf(true) }

            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("Trim", style = MaterialTheme.typography.titleSmall)
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    TimePill(
                        secs = startS,
                        isActive = activeHandleIsStart,
                        onClick = { activeHandleIsStart = true },
                    )
                    Text("→", fontFamily = FontFamily.Monospace, color = FiveKdColors.SlateMuted, fontSize = 12.sp)
                    TimePill(
                        secs = endS,
                        isActive = !activeHandleIsStart,
                        onClick = { activeHandleIsStart = false },
                    )
                }
            }

            RangeSlider(
                value = (startS / dur).toFloat()..(endS / dur).toFloat(),
                onValueChange = { range ->
                    val newStart = range.start.toDouble() * dur
                    val newEnd = range.endInclusive.toDouble() * dur
                    onApplyTrimBounds(newStart, newEnd, dur)
                },
                valueRange = 0f..1f,
                colors = SliderDefaults.colors(
                    thumbColor = FiveKdColors.KickGreen,
                    activeTrackColor = FiveKdColors.KickGreen,
                    inactiveTrackColor = FiveKdColors.ElevatedPanel,
                ),
            )

            // Precision 1s / 10s touch nudge buttons (mobile equivalent of desktop arrow keys)
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = if (activeHandleIsStart) "Nudge Start" else "Nudge End",
                    style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    NudgeButton(label = "-10s") {
                        if (activeHandleIsStart) onApplyTrimBounds(startS - 10.0, endS, dur)
                        else onApplyTrimBounds(startS, endS - 10.0, dur)
                    }
                    NudgeButton(label = "-1s") {
                        if (activeHandleIsStart) onApplyTrimBounds(startS - 1.0, endS, dur)
                        else onApplyTrimBounds(startS, endS - 1.0, dur)
                    }
                    NudgeButton(label = "+1s") {
                        if (activeHandleIsStart) onApplyTrimBounds(startS + 1.0, endS, dur)
                        else onApplyTrimBounds(startS, endS + 1.0, dur)
                    }
                    NudgeButton(label = "+10s") {
                        if (activeHandleIsStart) onApplyTrimBounds(startS + 10.0, endS, dur)
                        else onApplyTrimBounds(startS, endS + 10.0, dur)
                    }
                }
            }
        }
    }
}

@Composable
private fun TimePill(
    secs: Double,
    isActive: Boolean,
    onClick: () -> Unit,
) {
    val (hh, mm, ss) = TimeUtils.formatTrimHmsParts(secs)
    Surface(
        modifier = Modifier
            .clip(RoundedCornerShape(7.dp))
            .clickable(onClick = onClick),
        shape = RoundedCornerShape(7.dp),
        color = FiveKdColors.ElevatedPanel,
        border = BorderStroke(1.dp, if (isActive) FiveKdColors.KickGreen else FiveKdColors.HairlineBorder),
    ) {
        Text(
            text = "$hh:$mm:$ss",
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 5.dp),
            style = MaterialTheme.typography.labelMedium.copy(
                color = FiveKdColors.CrispWhite,
                fontSize = 11.5.sp,
            ),
        )
    }
}

@Composable
private fun NudgeButton(label: String, onClick: () -> Unit) {
    Surface(
        modifier = Modifier
            .heightIn(min = 36.dp)
            .clip(RoundedCornerShape(6.dp))
            .clickable(onClick = onClick),
        shape = RoundedCornerShape(6.dp),
        color = FiveKdColors.ElevatedPanel,
        border = BorderStroke(1.dp, FiveKdColors.HairlineBorder),
    ) {
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier.padding(horizontal = 8.dp),
        ) {
            Text(
                text = label,
                style = MaterialTheme.typography.labelSmall.copy(
                    color = FiveKdColors.CrispWhite,
                    fontWeight = FontWeight.Bold,
                ),
            )
        }
    }
}

@Composable
fun ActiveDownloadCard(
    item: DownloadItem,
    onTogglePause: () -> Unit,
    onCancel: () -> Unit,
) {
    ConsoleCard {
        Text(
            text = item.title,
            style = MaterialTheme.typography.titleSmall,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        Spacer(Modifier.height(8.dp))
        ProgressTelemetryRow(
            progress = item.progress,
            fillColor = if (item.paused) FiveKdColors.SignalCanceled else FiveKdColors.KickGreen,
        )
        Spacer(Modifier.height(6.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = item.specs,
                style = MaterialTheme.typography.labelSmall.copy(
                    color = FiveKdColors.KickGreen,
                    fontWeight = FontWeight.Bold,
                ),
            )
            if (item.paused) {
                Text(" · ", style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted))
                Text(
                    text = "Paused",
                    style = MaterialTheme.typography.labelSmall.copy(
                        color = FiveKdColors.SignalCanceled,
                        fontWeight = FontWeight.Bold,
                    ),
                )
            }
            Text(" · ", style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted))
            Text(
                text = item.statusText,
                style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
        }
        Spacer(Modifier.height(10.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            OutlinedButton(
                onClick = onTogglePause,
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 44.dp),
                shape = RoundedCornerShape(7.dp),
                border = BorderStroke(
                    1.dp,
                    if (item.paused) FiveKdColors.KickGreen else FiveKdColors.HoverBorder,
                ),
                colors = ButtonDefaults.outlinedButtonColors(
                    containerColor = FiveKdColors.ElevatedPanel,
                    contentColor = if (item.paused) FiveKdColors.KickGreen else FiveKdColors.SignalCanceled,
                ),
            ) {
                Icon(
                    imageVector = if (item.paused) Icons.Rounded.PlayArrow else Icons.Rounded.Pause,
                    contentDescription = null,
                    modifier = Modifier.size(16.dp),
                )
                Spacer(Modifier.width(5.dp))
                Text(if (item.paused) "Resume" else "Pause", fontWeight = FontWeight.Bold, fontSize = 12.5.sp)
            }

            OutlinedButton(
                onClick = onCancel,
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 44.dp),
                shape = RoundedCornerShape(7.dp),
                border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                colors = ButtonDefaults.outlinedButtonColors(
                    containerColor = FiveKdColors.ElevatedPanel,
                    contentColor = FiveKdColors.SignalFailed,
                ),
            ) {
                Icon(
                    imageVector = Icons.Rounded.Close,
                    contentDescription = null,
                    modifier = Modifier.size(16.dp),
                )
                Spacer(Modifier.width(5.dp))
                Text("Cancel", fontWeight = FontWeight.Bold, fontSize = 12.5.sp)
            }
        }
    }
}

@Composable
fun HistoryDownloadCard(
    item: DownloadItem,
    onOpen: () -> Unit,
    onShare: () -> Unit,
) {
    val statusColor = when (item.status) {
        DownloadStatus.ACTIVE, DownloadStatus.COMPLETED -> FiveKdColors.KickGreen
        DownloadStatus.FAILED -> FiveKdColors.SignalFailed
        DownloadStatus.CANCELED -> FiveKdColors.SignalCanceled
    }
    ConsoleCard {
        Text(
            text = item.title,
            style = MaterialTheme.typography.titleSmall,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        Spacer(Modifier.height(4.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = item.status.label,
                style = MaterialTheme.typography.bodySmall.copy(
                    color = statusColor,
                    fontWeight = FontWeight.Bold,
                ),
            )
            Text(" · ", style = MaterialTheme.typography.bodySmall)
            Text(
                text = item.specs,
                style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
            )
        }
        Spacer(Modifier.height(2.dp))
        Text(
            text = item.statusText,
            style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )

        if (item.status == DownloadStatus.COMPLETED) {
            Spacer(Modifier.height(10.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedButton(
                    onClick = onOpen,
                    modifier = Modifier
                        .weight(1f)
                        .heightIn(min = 44.dp),
                    shape = RoundedCornerShape(7.dp),
                    border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                    colors = ButtonDefaults.outlinedButtonColors(
                        containerColor = FiveKdColors.ElevatedPanel,
                        contentColor = FiveKdColors.CrispWhite,
                    ),
                ) {
                    Icon(Icons.Rounded.OpenInNew, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(5.dp))
                    Text("Open", fontWeight = FontWeight.Bold, fontSize = 12.5.sp)
                }
                OutlinedButton(
                    onClick = onShare,
                    modifier = Modifier
                        .weight(1f)
                        .heightIn(min = 44.dp),
                    shape = RoundedCornerShape(7.dp),
                    border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                    colors = ButtonDefaults.outlinedButtonColors(
                        containerColor = FiveKdColors.ElevatedPanel,
                        contentColor = FiveKdColors.CrispWhite,
                    ),
                ) {
                    Icon(Icons.Rounded.Share, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(5.dp))
                    Text("Share", fontWeight = FontWeight.Bold, fontSize = 12.5.sp)
                }
            }
        }
    }
}
