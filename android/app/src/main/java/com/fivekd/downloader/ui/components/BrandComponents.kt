package com.fivekd.downloader.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.fivekd.downloader.ui.theme.FiveKdColors
import java.util.Locale

/**
 * Geometric "#00E701" 5 brand mark matching desktop draw_brand_mark and public/assets/5kd-icon.svg.
 */
@Composable
fun FiveKdBrandMark(
    size: Dp = 32.dp,
    modifier: Modifier = Modifier,
) {
    Canvas(
        modifier = modifier
            .size(size)
            .semantics { contentDescription = "5KD Logo" }
    ) {
        val w = this.size.width
        val h = this.size.height
        val corner = w * 0.21875f
        val borderStroke = (w * 0.042f).coerceAtLeast(1.25.dp.toPx())
        val inset = borderStroke / 2f

        drawRoundRect(
            color = FiveKdColors.ConsoleSurface,
            topLeft = Offset(inset, inset),
            size = Size(w - borderStroke, h - borderStroke),
            cornerRadius = CornerRadius(corner, corner),
        )
        drawRoundRect(
            color = FiveKdColors.KickGreen,
            topLeft = Offset(inset, inset),
            size = Size(w - borderStroke, h - borderStroke),
            cornerRadius = CornerRadius(corner, corner),
            style = Stroke(width = borderStroke),
        )

        val path = Path().apply {
            moveTo(w * 0.69f, h * 0.27f)
            lineTo(w * 0.34f, h * 0.27f)
            lineTo(w * 0.34f, h * 0.49f)
            lineTo(w * 0.61f, h * 0.49f)
            lineTo(w * 0.69f, h * 0.56f)
            lineTo(w * 0.69f, h * 0.68f)
            lineTo(w * 0.61f, h * 0.74f)
            lineTo(w * 0.33f, h * 0.74f)
        }
        drawPath(
            path = path,
            color = FiveKdColors.KickGreen,
            style = Stroke(
                width = (w * 0.105f).coerceAtLeast(2.dp.toPx()),
                cap = StrokeCap.Round,
                join = StrokeJoin.Round,
            ),
        )
    }
}

/**
 * Pure flat tonal surface card with 1dp hairline border and zero drop shadows (DESIGN.md).
 */
@Composable
fun ConsoleCard(
    modifier: Modifier = Modifier,
    containerColor: Color = FiveKdColors.ConsoleSurface,
    borderColor: Color = FiveKdColors.HairlineBorder,
    paddingHorizontal: Dp = 14.dp,
    paddingVertical: Dp = 12.dp,
    content: @Composable ColumnScope.() -> Unit,
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(10.dp),
        color = containerColor,
        border = BorderStroke(1.dp, borderColor),
        shadowElevation = 0.dp,
        tonalElevation = 0.dp,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = paddingHorizontal, vertical = paddingVertical),
            content = content,
        )
    }
}

/**
 * 8dp-tall deterministic progress bar with 4dp corners and right-aligned tabular monospace percentage.
 */
@Composable
fun ProgressTelemetryRow(
    progress: Float,
    fillColor: Color = FiveKdColors.KickGreen,
    modifier: Modifier = Modifier,
) {
    val clamped = progress.coerceIn(0f, 1f)
    val pctVal = clamped * 100f
    val pctLabel = if (pctVal >= 99.95f) "100%" else String.format(Locale.US, "%5.1f%%", pctVal)
    val trackShape = RoundedCornerShape(4.dp)

    Row(
        modifier = modifier
            .fillMaxWidth()
            .semantics { contentDescription = "Download progress ${pctLabel.trim()}" },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            modifier = Modifier
                .weight(1f)
                .height(8.dp)
                .clip(trackShape)
                .background(FiveKdColors.ElevatedPanel)
                .border(1.dp, FiveKdColors.HairlineBorder, trackShape),
        ) {
            if (clamped > 0f) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth(clamped.coerceAtLeast(0.02f))
                        .fillMaxHeight()
                        .clip(trackShape)
                        .background(fillColor),
                )
            }
        }
        Text(
            text = pctLabel,
            modifier = Modifier.width(54.dp),
            textAlign = TextAlign.End,
            style = MaterialTheme.typography.labelMedium.copy(
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                fontSize = 12.sp,
                color = FiveKdColors.CrispWhite,
                fontFeatureSettings = "tnum",
            ),
            maxLines = 1,
        )
    }
}
