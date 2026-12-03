package com.fivekd.downloader.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.fivekd.downloader.ui.theme.FiveKdColors

@Composable
fun TerminalScreen(
    logs: List<String>,
    onClearLogs: () -> Unit,
) {
    val listState = rememberLazyListState()

    LaunchedEffect(logs.size) {
        if (logs.isNotEmpty()) {
            listState.animateScrollToItem(logs.lastIndex)
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 16.dp, vertical = 14.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("Terminal Output", style = MaterialTheme.typography.titleLarge)
                Text(
                    text = "· ${logs.size} lines",
                    style = MaterialTheme.typography.labelMedium.copy(
                        color = FiveKdColors.SlateMuted,
                        fontWeight = FontWeight.Normal,
                    ),
                )
            }
            OutlinedButton(
                onClick = onClearLogs,
                modifier = Modifier.heightIn(min = 44.dp),
                shape = RoundedCornerShape(7.dp),
                border = BorderStroke(1.dp, FiveKdColors.HoverBorder),
                colors = ButtonDefaults.outlinedButtonColors(
                    containerColor = FiveKdColors.ElevatedPanel,
                    contentColor = FiveKdColors.CrispWhite,
                ),
                contentPadding = PaddingValues(horizontal = 12.dp),
            ) {
                Icon(Icons.Rounded.DeleteOutline, contentDescription = null, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(5.dp))
                Text("Clear", fontSize = 12.5.sp, fontWeight = FontWeight.Bold)
            }
        }

        Spacer(Modifier.height(10.dp))

        Surface(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f),
            shape = RoundedCornerShape(10.dp),
            color = FiveKdColors.ConsoleSurface,
            border = BorderStroke(1.dp, FiveKdColors.HairlineBorder),
        ) {
            if (logs.isEmpty()) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(16.dp),
                    verticalArrangement = Arrangement.Center,
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        text = "Terminal buffer is empty.",
                        style = MaterialTheme.typography.labelMedium.copy(
                            color = FiveKdColors.SlateMuted,
                            fontWeight = FontWeight.Normal,
                        ),
                    )
                }
            } else {
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(12.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    itemsIndexed(logs) { _, line ->
                        val color = when {
                            line.contains("[error]") ||
                                line.contains("[extractor error]") ||
                                line.contains("[updater error]") ||
                                line.contains("[config error]") -> FiveKdColors.SignalFailed
                            line.contains("[cancel]") || line.contains("[pause]") -> FiveKdColors.SignalCanceled
                            line.startsWith(">>>") ||
                                line.contains("Extracted '") ||
                                line.contains("[resume]") ||
                                line.contains("[updater] Update available:") -> FiveKdColors.KickGreen
                            else -> FiveKdColors.TerminalText
                        }
                        Text(
                            text = line,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 11.5.sp,
                            lineHeight = 16.sp,
                            color = color,
                        )
                    }
                }
            }
        }
    }
}
