package com.fivekd.downloader.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.fivekd.downloader.BuildConfig
import com.fivekd.downloader.core.TimeUtils
import com.fivekd.downloader.core.UpdateReleaseInfo
import com.fivekd.downloader.core.UpdateState
import com.fivekd.downloader.ui.FiveKdUiState
import com.fivekd.downloader.ui.components.ConsoleCard
import com.fivekd.downloader.ui.components.FiveKdBrandMark
import com.fivekd.downloader.ui.components.ProgressTelemetryRow
import com.fivekd.downloader.ui.theme.FiveKdColors

@Composable
fun AboutScreen(
    state: FiveKdUiState,
    onCheckUpdates: () -> Unit,
    onDownloadUpdate: (UpdateReleaseInfo) -> Unit,
    onInstallApk: (String) -> Unit,
    onToggleAutoCheck: (Boolean) -> Unit,
    onGithubRepoChanged: (String) -> Unit,
) {
    val uriHandler = LocalUriHandler.current
    val busy = state.updateState is UpdateState.Checking || state.updateState is UpdateState.Downloading

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // Brand Header
        item(key = "about_header") {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                FiveKdBrandMark(size = 44.dp)
                Column {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text("5KD — Kick Downloader", style = MaterialTheme.typography.titleLarge)
                        Text(
                            text = "· ${BuildConfig.APP_VERSION_TAG}",
                            style = MaterialTheme.typography.labelMedium.copy(color = FiveKdColors.KickGreen),
                        )
                    }
                    Text(
                        text = "Native Android Kick.com VOD & clip downloader.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }

        // Software Updates Card
        item(key = "about_updates") {
            ConsoleCard(paddingHorizontal = 16.dp, paddingVertical = 14.dp) {
                Text("Software Updates", style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.height(2.dp))
                Text(
                    text = "Installed: ${BuildConfig.APP_VERSION_TAG} · ${BuildConfig.APK_ASSET_NAME}",
                    style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
                )

                Spacer(Modifier.height(10.dp))

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedButton(
                        onClick = onCheckUpdates,
                        enabled = !busy,
                        modifier = Modifier
                            .weight(1f)
                            .heightIn(min = 46.dp),
                        shape = RoundedCornerShape(7.dp),
                        border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                        colors = ButtonDefaults.outlinedButtonColors(
                            containerColor = FiveKdColors.ElevatedPanel,
                            contentColor = FiveKdColors.CrispWhite,
                            disabledContentColor = FiveKdColors.SlateMuted,
                        ),
                    ) {
                        Text(
                            text = if (state.updateState is UpdateState.Checking) "Checking..." else "Check for Updates",
                            fontWeight = FontWeight.Bold,
                            fontSize = 12.5.sp,
                        )
                    }

                    when (val u = state.updateState) {
                        is UpdateState.Available -> {
                            Button(
                                onClick = { onDownloadUpdate(u.info) },
                                modifier = Modifier
                                    .weight(1f)
                                    .heightIn(min = 46.dp),
                                shape = RoundedCornerShape(7.dp),
                                colors = ButtonDefaults.buttonColors(
                                    containerColor = FiveKdColors.KickGreen,
                                    contentColor = FiveKdColors.VoidBlack,
                                ),
                            ) {
                                Text("Download APK", fontWeight = FontWeight.Bold, fontSize = 12.5.sp)
                            }
                        }
                        is UpdateState.ReadyToInstall -> {
                            Button(
                                onClick = { onInstallApk(u.apkFilePath) },
                                modifier = Modifier
                                    .weight(1f)
                                    .heightIn(min = 46.dp),
                                shape = RoundedCornerShape(7.dp),
                                colors = ButtonDefaults.buttonColors(
                                    containerColor = FiveKdColors.KickGreen,
                                    contentColor = FiveKdColors.VoidBlack,
                                ),
                            ) {
                                Text("Install APK", fontWeight = FontWeight.Bold, fontSize = 12.5.sp)
                            }
                        }
                        else -> {}
                    }
                }

                Spacer(Modifier.height(10.dp))

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = "Check for updates on launch",
                        style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.weight(1f),
                    )
                    Switch(
                        checked = state.checkUpdatesOnLaunch,
                        onCheckedChange = onToggleAutoCheck,
                        colors = SwitchDefaults.colors(
                            checkedThumbColor = FiveKdColors.VoidBlack,
                            checkedTrackColor = FiveKdColors.KickGreen,
                            uncheckedThumbColor = FiveKdColors.SlateMuted,
                            uncheckedTrackColor = FiveKdColors.ElevatedPanel,
                            uncheckedBorderColor = FiveKdColors.HairlineBorder,
                        ),
                    )
                }

                if (BuildConfig.GITHUB_REPO.isBlank()) {
                    Spacer(Modifier.height(8.dp))
                    OutlinedTextField(
                        value = state.githubRepo,
                        onValueChange = onGithubRepoChanged,
                        modifier = Modifier.fillMaxWidth(),
                        singleLine = true,
                        label = { Text("GitHub Repo (owner/repo)", fontSize = 11.5.sp) },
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

                // Live Updater Status
                when (val u = state.updateState) {
                    UpdateState.Idle -> {}
                    UpdateState.Checking -> {
                        Spacer(Modifier.height(10.dp))
                        Text(
                            text = "Checking GitHub Releases for a newer APK...",
                            style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
                        )
                    }
                    is UpdateState.UpToDate -> {
                        Spacer(Modifier.height(10.dp))
                        Text(
                            text = "You are on the latest version (${u.version}).",
                            style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.KickGreen),
                        )
                    }
                    is UpdateState.Available -> {
                        Spacer(Modifier.height(10.dp))
                        val sizePart = if (u.info.assetSize > 0L) " (${TimeUtils.formatBytes(u.info.assetSize)})" else ""
                        Text(
                            text = "New release ${u.info.tagName} ready — ${u.info.assetName}$sizePart",
                            style = MaterialTheme.typography.labelMedium.copy(color = FiveKdColors.KickGreen),
                        )
                        if (u.info.releaseNotes.isNotBlank()) {
                            Spacer(Modifier.height(4.dp))
                            Text(u.info.releaseNotes, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    is UpdateState.Downloading -> {
                        Spacer(Modifier.height(10.dp))
                        val progress = if (u.total > 0L) {
                            (u.downloaded.toFloat() / u.total.toFloat()).coerceIn(0f, 1f)
                        } else {
                            0.15f
                        }
                        ProgressTelemetryRow(progress = progress)
                        Spacer(Modifier.height(4.dp))
                        val status = if (u.total > 0L) {
                            "Downloading ${u.assetName} (${u.tagName}) — ${TimeUtils.formatBytes(u.downloaded)} / ${TimeUtils.formatBytes(u.total)}"
                        } else {
                            "Downloading ${u.assetName} (${u.tagName}) — ${TimeUtils.formatBytes(u.downloaded)}"
                        }
                        Text(
                            text = status,
                            style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SlateMuted),
                        )
                    }
                    is UpdateState.ReadyToInstall -> {
                        Spacer(Modifier.height(10.dp))
                        ProgressTelemetryRow(progress = 1f)
                        Spacer(Modifier.height(4.dp))
                        Text(
                            text = "SHA-256 verified for ${u.tagName}. Tap Install APK to finish upgrading.",
                            style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.KickGreen),
                        )
                    }
                    is UpdateState.Error -> {
                        Spacer(Modifier.height(10.dp))
                        Text(
                            text = u.message,
                            style = MaterialTheme.typography.labelSmall.copy(color = FiveKdColors.SignalFailed),
                        )
                    }
                }
            }
        }

        // Architecture Card
        item(key = "about_arch") {
            ConsoleCard(paddingHorizontal = 16.dp, paddingVertical = 14.dp) {
                Text("Architecture & Engine", style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.height(6.dp))
                Text(
                    text = "Built natively in Kotlin with Jetpack Compose, OkHttp, 8-thread concurrent HLS segment downloading, Android MediaExtractor/MediaMuxer (.MP4/.M4A), a built-in Matroska (.MKV) muxer, lossless .TS assembly, and Android Share Sheet + Foreground Service support — zero external binaries required.",
                    style = MaterialTheme.typography.bodySmall.copy(lineHeight = 18.sp),
                )
            }
        }

        // Credits Card
        item(key = "about_credits") {
            ConsoleCard(paddingHorizontal = 16.dp, paddingVertical = 14.dp) {
                Text("Credits & Acknowledgments", style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.height(6.dp))
                Text(
                    text = "M3U8 URL Extractor logic adapted from kickvod-extractor by mortyobnoxious:",
                    style = MaterialTheme.typography.bodySmall,
                )
                Spacer(Modifier.height(4.dp))
                Text(
                    text = "https://github.com/mortyobnoxious/kickvod-extractor",
                    fontFamily = FontFamily.Monospace,
                    fontSize = 12.sp,
                    color = FiveKdColors.KickGreen,
                    modifier = Modifier.clickable {
                        uriHandler.openUri("https://github.com/mortyobnoxious/kickvod-extractor")
                    },
                )
            }
        }

        // License Card
        item(key = "about_license") {
            ConsoleCard(paddingHorizontal = 16.dp, paddingVertical = 14.dp) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text("License", style = MaterialTheme.typography.titleMedium)
                    Text(
                        text = "· GNU GPL-3.0",
                        style = MaterialTheme.typography.labelMedium.copy(color = FiveKdColors.KickGreen),
                    )
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    text = "5KD - 5wi's Kick Downloader is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, version 3 of the License (GPL-3.0).",
                    style = MaterialTheme.typography.bodySmall.copy(lineHeight = 18.sp),
                )
                Spacer(Modifier.height(4.dp))
                Text(
                    text = "https://www.gnu.org/licenses/gpl-3.0.en.html",
                    fontFamily = FontFamily.Monospace,
                    fontSize = 12.sp,
                    color = FiveKdColors.KickGreen,
                    modifier = Modifier.clickable {
                        uriHandler.openUri("https://www.gnu.org/licenses/gpl-3.0.en.html")
                    },
                )
            }
        }
    }
}
