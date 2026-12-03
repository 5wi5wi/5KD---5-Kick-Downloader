package com.fivekd.downloader.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.fivekd.downloader.core.DownloadItem
import com.fivekd.downloader.ui.components.ConsoleCard
import com.fivekd.downloader.ui.theme.FiveKdColors

@Composable
fun CompletedScreen(
    completedDownloads: List<DownloadItem>,
    onOpen: (DownloadItem) -> Unit,
    onShare: (DownloadItem) -> Unit,
) {
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item(key = "completed_header") {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("Completed Downloads", style = MaterialTheme.typography.titleLarge)
                if (completedDownloads.isNotEmpty()) {
                    Text(
                        text = "· ${completedDownloads.size}",
                        style = MaterialTheme.typography.labelMedium.copy(
                            color = FiveKdColors.SlateMuted,
                            fontWeight = FontWeight.Normal,
                        ),
                    )
                }
            }
        }

        if (completedDownloads.isEmpty()) {
            item(key = "completed_empty") {
                ConsoleCard {
                    Text(
                        text = "No completed downloads yet.",
                        style = MaterialTheme.typography.bodyMedium.copy(color = FiveKdColors.SlateMuted),
                    )
                }
            }
        } else {
            items(completedDownloads, key = { "done_${it.id}" }) { item ->
                HistoryDownloadCard(
                    item = item,
                    onOpen = { onOpen(item) },
                    onShare = { onShare(item) },
                )
            }
        }
    }
}
