package com.fivekd.app

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlin.math.roundToInt

enum class TrimHandle {
    START,
    END
}

@Composable
fun VodPreviewPanel(
    state: VodPreviewState,
    selectedRes: String,
    selectedContainer: String,
    startHms: String,
    endHms: String,
    onStartHmsChange: (String) -> Unit,
    onEndHmsChange: (String) -> Unit,
    onDismiss: () -> Unit,
    onRefresh: (String) -> Unit,
    onCancelLoading: () -> Unit
) {
    when (state) {
        VodPreviewState.Idle -> return
        is VodPreviewState.Loading -> {
            ConsoleCard(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 11.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    Row(
                        modifier = Modifier.weight(1f),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        Text(
                            text = "Fetching VOD metadata...",
                            color = AccentGreen,
                            fontSize = 12.5.sp,
                            fontWeight = FontWeight.Bold,
                            maxLines = 1
                        )
                        Text("·", color = TextMuted, fontSize = 12.sp)
                        Text(
                            text = state.url,
                            style = TelemetryTextStyle,
                            color = TextMuted,
                            fontSize = 12.5.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                    ConsoleSecondaryButton(
                        text = "Cancel",
                        onClick = onCancelLoading,
                        textColor = TextMuted,
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp)
                    )
                }
            }
        }
        is VodPreviewState.Error -> {
            ConsoleCard(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 11.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Column(
                        modifier = Modifier.weight(1f),
                        verticalArrangement = Arrangement.spacedBy(2.dp)
                    ) {
                        Text(
                            text = "Preview unavailable",
                            color = StatusCanceled,
                            fontSize = 12.5.sp,
                            fontWeight = FontWeight.Bold
                        )
                        Text(
                            text = state.message,
                            style = TelemetryTextStyle,
                            color = TextMuted,
                            fontSize = 12.5.sp,
                            maxLines = 3,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                    ConsoleSecondaryButton(
                        text = "Retry",
                        onClick = { onRefresh(state.url) },
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)
                    )
                    ConsoleSecondaryButton(
                        text = "×",
                        onClick = onDismiss,
                        textColor = TextMuted,
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)
                    )
                }
            }
        }
        is VodPreviewState.Ready -> {
            val meta = state.meta
            val hasDurationLabel = meta.durationSecs != null && meta.durationFormatted.any { it.isDigit() }
            val (effectiveSecs, isSliced) = computeEffectiveSliceSecs(
                meta.durationSecs,
                startHms,
                endHms
            )
            val estBytes = estimateDownloadSizeBytes(meta, selectedRes, startHms, endHms)
            val savePreviewName = "${DownloadRepository.sanitizeFilename(meta.sessionTitle)}.${selectedContainer.lowercase()}"

            ConsoleCard(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp)) {
                BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
                    val isWide = maxWidth >= 460.dp
                    if (isWide) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(14.dp),
                            verticalAlignment = Alignment.Top
                        ) {
                            VodThumbnailBox(
                                thumbnail = state.thumbnail,
                                durationFormatted = meta.durationFormatted,
                                hasDuration = hasDurationLabel,
                                modifier = Modifier
                                    .width(164.dp)
                                    .aspectRatio(16f / 9f)
                            )
                            VodMetadataColumn(
                                meta = meta,
                                sourceUrl = state.sourceUrl,
                                effectiveSecs = effectiveSecs,
                                isSliced = isSliced,
                                estBytes = estBytes,
                                savePreviewName = savePreviewName,
                                onRefresh = onRefresh,
                                onDismiss = onDismiss,
                                modifier = Modifier.weight(1f)
                            )
                        }
                    } else {
                        Column(
                            modifier = Modifier.fillMaxWidth(),
                            verticalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            VodThumbnailBox(
                                thumbnail = state.thumbnail,
                                durationFormatted = meta.durationFormatted,
                                hasDuration = hasDurationLabel,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .aspectRatio(16f / 9f)
                            )
                            VodMetadataColumn(
                                meta = meta,
                                sourceUrl = state.sourceUrl,
                                effectiveSecs = effectiveSecs,
                                isSliced = isSliced,
                                estBytes = estBytes,
                                savePreviewName = savePreviewName,
                                onRefresh = onRefresh,
                                onDismiss = onDismiss,
                                modifier = Modifier.fillMaxWidth()
                            )
                        }
                    }
                }

                val dur = meta.durationSecs?.takeIf { it.isFinite() && it > 0.5 }
                if (dur != null) {
                    Spacer(Modifier.height(10.dp))
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(1.dp)
                            .background(BorderSubtle)
                    )
                    Spacer(Modifier.height(10.dp))

                    TrimSeekSection(
                        durationSecs = dur,
                        startHms = startHms,
                        endHms = endHms,
                        onStartHmsChange = onStartHmsChange,
                        onEndHmsChange = onEndHmsChange
                    )
                }
            }
        }
    }
}

@Composable
private fun VodThumbnailBox(
    thumbnail: ImageBitmap?,
    durationFormatted: String,
    hasDuration: Boolean,
    modifier: Modifier = Modifier
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(6.dp))
            .background(BgElevated)
            .border(1.dp, BorderSubtle, RoundedCornerShape(6.dp))
    ) {
        if (thumbnail != null) {
            Image(
                bitmap = thumbnail,
                contentDescription = "VOD Thumbnail",
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize()
            )
        } else {
            Canvas(modifier = Modifier.fillMaxSize()) {
                val cx = size.width / 2f
                val cy = size.height / 2f
                val tri = Path().apply {
                    moveTo(cx - 10f, cy - 14f)
                    lineTo(cx - 10f, cy + 14f)
                    lineTo(cx + 14f, cy)
                    close()
                }
                drawPath(tri, color = TextMuted)
            }
        }

        if (hasDuration) {
            Box(
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(5.dp)
                    .clip(RoundedCornerShape(4.dp))
                    .background(ThumbBadgeBg)
                    .padding(horizontal = 6.dp, vertical = 2.dp)
            ) {
                Text(
                    text = durationFormatted,
                    style = TelemetryTextStyle,
                    color = TextPrimary,
                    fontSize = 10.5.sp,
                    fontWeight = FontWeight.Bold
                )
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun VodMetadataColumn(
    meta: VodMetaUi,
    sourceUrl: String,
    effectiveSecs: Double?,
    isSliced: Boolean,
    estBytes: Long?,
    savePreviewName: String,
    onRefresh: (String) -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier
) {
    Column(
        modifier = modifier,
        verticalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        // Row 1: Title + Refresh / Dismiss actions
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Text(
                text = meta.sessionTitle,
                color = TextPrimary,
                fontSize = 14.sp,
                fontWeight = FontWeight.Bold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            ConsoleSecondaryButton(
                text = "Refresh",
                onClick = { onRefresh(sourceUrl) },
                textColor = TextMuted,
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)
            )
            ConsoleSecondaryButton(
                text = "×",
                onClick = onDismiss,
                textColor = TextMuted,
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)
            )
        }

        // Row 2: Channel · Type · Category · Date · Views
        val kindLabel = when {
            meta.isClip -> "Clip"
            meta.sourceType == "Direct M3U8 URL" -> "Stream"
            else -> "VOD"
        }
        val metaParts = buildList {
            if (meta.channelSlug.isNotBlank() && meta.channelSlug != "kick_stream") {
                add(meta.channelSlug to true)
            }
            add(kindLabel to false)
            meta.category?.let { add(it to false) }
            meta.publishedAt?.let { add(it to false) }
            meta.views?.let { add("${formatWithCommas(it)} views" to false) }
        }
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            metaParts.forEachIndexed { index, (text, isChannel) ->
                if (index > 0) {
                    Text("·", color = TextMuted, fontSize = 12.sp)
                }
                Text(
                    text = text,
                    color = if (isChannel) AccentGreen else if (index == 0) TextPrimary else TextMuted,
                    fontSize = 12.sp,
                    fontWeight = if (isChannel) FontWeight.Bold else FontWeight.Normal
                )
            }
        }

        // Row 3: Duration/Slice · Available Qualities · Est. Size
        val durationLabel = when {
            isSliced && effectiveSecs != null -> "Slice ${formatSecsToHms(effectiveSecs)}"
            meta.durationFormatted.any { it.isDigit() } -> meta.durationFormatted
            meta.durationSecs != null -> formatSecsToHms(meta.durationSecs)
            else -> meta.durationFormatted
        }
        val tailParts = buildList {
            if (meta.variants.isNotEmpty()) {
                add(meta.variants.take(5).joinToString(" / ") { it.label })
            } else {
                add(meta.sourceType)
            }
            if (estBytes != null) {
                add("Est. ~${formatBytes(estBytes)}")
            }
        }
        Text(
            text = (listOf(durationLabel) + tailParts).joinToString(" · "),
            style = TelemetryTextStyle,
            color = if (isSliced) AccentGreen else TextMuted,
            fontSize = 12.5.sp,
            fontWeight = if (isSliced) FontWeight.Bold else FontWeight.Normal,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis
        )

        // Row 4: Live output filename preview
        Text(
            text = "Saves as: $savePreviewName",
            style = TelemetryTextStyle,
            color = TextMuted,
            fontSize = 12.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun TrimSeekSection(
    durationSecs: Double,
    startHms: String,
    endHms: String,
    onStartHmsChange: (String) -> Unit,
    onEndHmsChange: (String) -> Unit
) {
    val dur = durationSecs.coerceAtLeast(0.5)
    val minGap = if (dur > 2.0) 1.0 else (dur * 0.1).coerceAtLeast(0.1)

    var activeHandle by remember { mutableStateOf(TrimHandle.START) }
    var draggingHandle by remember { mutableStateOf<TrimHandle?>(null) }

    fun resolveBounds(): Pair<Double, Double> {
        val s = (parseHmsToSecs(startHms) ?: 0.0).coerceIn(0.0, (dur - minGap).coerceAtLeast(0.0))
        val e = (parseHmsToSecs(endHms) ?: dur).coerceIn(minOf(s + minGap, dur), dur)
        return s to e
    }

    fun applyBounds(startS: Double, endS: Double) {
        val s = startS.coerceIn(0.0, (dur - minGap).coerceAtLeast(0.0))
        val e = endS.coerceIn(minOf(s + minGap, dur), dur)
        onStartHmsChange(if (s <= 0.05) "" else formatHmsInput(s))
        onEndHmsChange(if (dur - e <= 0.05) "" else formatHmsInput(e))
    }

    fun nudgeActive(deltaSecs: Double) {
        val (s, e) = resolveBounds()
        when (activeHandle) {
            TrimHandle.START -> {
                val nextS = (s + deltaSecs).coerceIn(0.0, (e - minGap).coerceAtLeast(0.0))
                applyBounds(nextS, e)
            }
            TrimHandle.END -> {
                val nextE = (e + deltaSecs).coerceIn(minOf(s + minGap, dur), dur)
                applyBounds(s, nextE)
            }
        }
    }

    val (startS, endS) = resolveBounds()
    val clickStep = if (dur < 60.0) 0.5 else 1.0

    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        // Row 1: "Trim" header + linked [HH : MM : SS] -> [HH : MM : SS] pills
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                text = "Trim",
                color = TextPrimary,
                fontSize = 14.5.sp,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f)
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                TrimTimePill(
                    secs = startS,
                    isActive = activeHandle == TrimHandle.START,
                    onClick = { activeHandle = TrimHandle.START }
                )
                Text(
                    text = "→",
                    style = TelemetryTextStyle,
                    color = TextMuted,
                    fontSize = 13.sp
                )
                TrimTimePill(
                    secs = endS,
                    isActive = activeHandle == TrimHandle.END,
                    onClick = { activeHandle = TrimHandle.END }
                )
            }
        }

        // Row 2: Custom Canvas Dual-Handle Kick Green Range Seek Track
        val latestBounds = rememberUpdatedState(startS to endS)
        val density = LocalDensity.current
        BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
            val totalWidthPx = with(density) { maxWidth.toPx() }
            val handleRPx = with(density) { 10.5.dp.toPx() }
            val trackBarHPx = with(density) { 16.dp.toPx() }
            val usableLeft = handleRPx
            val usableRight = (totalWidthPx - handleRPx).coerceAtLeast(usableLeft + 1f)
            val usableW = (usableRight - usableLeft).coerceAtLeast(1f)

            fun secsToX(s: Double): Float {
                val frac = (s / dur).coerceIn(0.0, 1.0).toFloat()
                return usableLeft + frac * usableW
            }

            fun xToSecs(x: Float): Double {
                val frac = ((x - usableLeft) / usableW).coerceIn(0f, 1f).toDouble()
                return frac * dur
            }

            // Floating callout pill while dragging
            val dragH = draggingHandle
            if (dragH != null) {
                val targetSecs = if (dragH == TrimHandle.START) startS else endS
                val anchorX = secsToX(targetSecs)
                val tag = if (dragH == TrimHandle.START) "START" else "END"
                val pillHalfPx = with(density) { 58.dp.toPx() }
                val offsetX = (anchorX - pillHalfPx).coerceIn(0f, (totalWidthPx - pillHalfPx * 2f).coerceAtLeast(0f))
                Box(
                    modifier = Modifier
                        .offset { IntOffset(offsetX.roundToInt(), with(density) { (-30).dp.roundToPx() }) }
                        .clip(RoundedCornerShape(6.dp))
                        .background(BgElevated)
                        .border(1.dp, AccentGreen, RoundedCornerShape(6.dp))
                        .padding(horizontal = 8.dp, vertical = 3.dp)
                ) {
                    Text(
                        text = "$tag ${formatSecsToHms(targetSecs)}",
                        style = TelemetryTextStyle,
                        color = AccentGreen,
                        fontSize = 10.5.sp,
                        fontWeight = FontWeight.Bold
                    )
                }
            }

            Canvas(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp)
                    .semantics {
                        contentDescription = "Trim range"
                        stateDescription = "Start ${formatTrimPrecise(startS)}, end ${formatTrimPrecise(endS)}"
                        customActions = listOf(
                            CustomAccessibilityAction("Move start earlier") {
                                applyBounds((startS - clickStep).coerceAtLeast(0.0), endS)
                                true
                            },
                            CustomAccessibilityAction("Move start later") {
                                applyBounds(
                                    (startS + clickStep).coerceAtMost((endS - minGap).coerceAtLeast(0.0)),
                                    endS
                                )
                                true
                            },
                            CustomAccessibilityAction("Move end earlier") {
                                applyBounds(startS, (endS - clickStep).coerceAtLeast(startS + minGap))
                                true
                            },
                            CustomAccessibilityAction("Move end later") {
                                applyBounds(startS, (endS + clickStep).coerceAtMost(dur))
                                true
                            }
                        )
                    }
                    .pointerInput(dur, totalWidthPx) {
                        detectTapGestures { offset ->
                            val (curS, curE) = latestBounds.value
                            val sx = secsToX(curS)
                            val ex = secsToX(curE)
                            val chosen = if (abs(offset.x - sx) <= abs(offset.x - ex)) {
                                TrimHandle.START
                            } else {
                                TrimHandle.END
                            }
                            activeHandle = chosen
                            val target = xToSecs(offset.x)
                            when (chosen) {
                                TrimHandle.START -> applyBounds(target.coerceIn(0.0, (curE - minGap).coerceAtLeast(0.0)), curE)
                                TrimHandle.END -> applyBounds(curS, target.coerceIn(minOf(curS + minGap, dur), dur))
                            }
                        }
                    }
                    .pointerInput(dur, totalWidthPx) {
                        detectDragGestures(
                            onDragStart = { offset ->
                                val (curS, curE) = latestBounds.value
                                val sx = secsToX(curS)
                                val ex = secsToX(curE)
                                val chosen = if (abs(offset.x - sx) <= abs(offset.x - ex)) {
                                    TrimHandle.START
                                } else {
                                    TrimHandle.END
                                }
                                activeHandle = chosen
                                draggingHandle = chosen
                                val target = xToSecs(offset.x)
                                when (chosen) {
                                    TrimHandle.START -> applyBounds(target.coerceIn(0.0, (curE - minGap).coerceAtLeast(0.0)), curE)
                                    TrimHandle.END -> applyBounds(curS, target.coerceIn(minOf(curS + minGap, dur), dur))
                                }
                            },
                            onDrag = { change, _ ->
                                change.consume()
                                val handle = draggingHandle ?: return@detectDragGestures
                                val (curS, curE) = latestBounds.value
                                val target = xToSecs(change.position.x)
                                when (handle) {
                                    TrimHandle.START -> applyBounds(target.coerceIn(0.0, (curE - minGap).coerceAtLeast(0.0)), curE)
                                    TrimHandle.END -> applyBounds(curS, target.coerceIn(minOf(curS + minGap, dur), dur))
                                }
                            },
                            onDragEnd = { draggingHandle = null },
                            onDragCancel = { draggingHandle = null }
                        )
                    }
            ) {
                val cy = size.height / 2f
                val trackTop = cy - trackBarHPx / 2f
                val trackRadius = trackBarHPx / 2f

                // Track background pill
                drawRoundRect(
                    color = TrackBackground,
                    topLeft = Offset(0f, trackTop),
                    size = Size(size.width, trackBarHPx),
                    cornerRadius = CornerRadius(trackRadius, trackRadius)
                )
                drawRoundRect(
                    color = BorderHover,
                    topLeft = Offset(0f, trackTop),
                    size = Size(size.width, trackBarHPx),
                    cornerRadius = CornerRadius(trackRadius, trackRadius),
                    style = Stroke(width = 1.dp.toPx())
                )

                // Active green range fill
                val sx = secsToX(startS)
                val ex = secsToX(endS)
                val selLeft = (sx - handleRPx).coerceAtLeast(0f)
                val selRight = (ex + handleRPx).coerceAtMost(size.width)
                drawRoundRect(
                    color = AccentGreen,
                    topLeft = Offset(selLeft, trackTop),
                    size = Size((selRight - selLeft).coerceAtLeast(trackBarHPx), trackBarHPx),
                    cornerRadius = CornerRadius(trackRadius, trackRadius)
                )

                // Start & End circular handles
                listOf(TrimHandle.START to sx, TrimHandle.END to ex).forEach { (handle, hx) ->
                    val center = Offset(hx, cy)
                    val isSelected = activeHandle == handle
                    val isDragged = draggingHandle == handle
                    val outerR = if (isDragged) handleRPx + 2f else handleRPx
                    drawCircle(color = HandleCenter, radius = outerR, center = center)
                    if (isSelected) {
                        drawCircle(
                            color = HandleRing,
                            radius = outerR + 1.5f,
                            center = center,
                            style = Stroke(width = 1.4.dp.toPx())
                        )
                    }
                    drawCircle(color = AccentGreen, radius = outerR - 2.2f, center = center)
                    drawCircle(color = BgCanvas, radius = (outerR - 6.5f).coerceAtLeast(2.5f), center = center)
                }
            }
        }

        // Row 3: Precise timestamps + "Reset selection" + precision nudge buttons
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(2.dp)
            ) {
                Text(
                    text = "${formatTrimPrecise(startS)} → ${formatTrimPrecise(endS)}",
                    style = TelemetryTextStyle,
                    color = TextMuted,
                    fontSize = 12.5.sp,
                    maxLines = 1
                )
                ConsoleSecondaryButton(
                    text = "Reset selection",
                    onClick = {
                        onStartHmsChange("")
                        onEndHmsChange("")
                        draggingHandle = null
                    },
                    textColor = AccentGreen,
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp)
                )
            }

            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                NudgeKeycapButton(label = "←", onClick = { nudgeActive(-clickStep) })
                NudgeKeycapButton(label = "→", onClick = { nudgeActive(clickStep) })
            }
        }
    }
}

@Composable
private fun TrimTimePill(
    secs: Double,
    isActive: Boolean,
    onClick: () -> Unit
) {
    val (hh, mm, ss) = formatTrimHmsParts(secs)
    val text = buildAnnotatedString {
        withStyle(SpanStyle(color = TextPrimary)) { append(hh) }
        withStyle(SpanStyle(color = TextMuted)) { append(" : ") }
        withStyle(SpanStyle(color = TextPrimary)) { append(mm) }
        withStyle(SpanStyle(color = TextMuted)) { append(" : ") }
        withStyle(SpanStyle(color = TextPrimary)) { append(ss) }
    }
    Box(
        modifier = Modifier
            .defaultMinSize(minHeight = 48.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(BgElevated)
            .border(1.dp, if (isActive) AccentGreen else BorderSubtle, RoundedCornerShape(8.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = text,
            style = TelemetryTextStyle,
            fontSize = 12.sp,
            fontWeight = FontWeight.Bold,
            maxLines = 1
        )
    }
}

@Composable
private fun NudgeKeycapButton(
    label: String,
    onClick: () -> Unit
) {
    Box(
        modifier = Modifier
            .defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
            .clip(RoundedCornerShape(6.dp))
            .background(BgElevated)
            .border(1.dp, BorderHover, RoundedCornerShape(6.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = label,
            style = TelemetryTextStyle,
            color = TextPrimary,
            fontSize = 13.sp,
            fontWeight = FontWeight.Bold
        )
    }
}
