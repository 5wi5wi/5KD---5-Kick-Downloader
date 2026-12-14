package com.fivekd.app

import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.util.Locale
import java.util.concurrent.TimeUnit
import kotlin.math.roundToLong

// DESIGN.md Palette: "The Broadcast Console"
val BgCanvas = Color(0xFF000000)
val BgSurface = Color(0xFF0D0E10)
val BgElevated = Color(0xFF15171A)
val BorderSubtle = Color(0xFF1F2328)
val BorderHover = Color(0xFF2E343C)
val AccentGreen = Color(0xFF00E701)
val AccentGreenHover = Color(0xFF26FF27)
val AccentTint = Color(0xFF001603)
val AccentHoverBg = Color(0xFF061A08)
val TextPrimary = Color(0xFFF4F6F8)
val TextMuted = Color(0xFF8B949E)
val LogTextNormal = Color(0xFFC6CCD4)
val StatusFailed = Color(0xFFF87171)
val StatusCanceled = Color(0xFFFBBF24)

// Non-semantic surface details that used to be inline hex in the trim canvas.
val TrackBackground = Color(0xFF2A2E34)
val HandleCenter = Color(0xFF080A0C)
val HandleRing = Color(0x8CF4F6F8)
val ThumbBadgeBg = Color(0xD8000000)
val PrimaryBorder = Color(0xFF82FF83)

val RadiusTrack = 4.dp
val RadiusControl = 7.dp
val RadiusCard = 10.dp

val TelemetryTextStyle = TextStyle(
    fontFamily = FontFamily.Monospace,
    fontFeatureSettings = "tnum"
)

val FiveKdColorScheme = darkColorScheme(
    primary = AccentGreen,
    onPrimary = Color.Black,
    secondary = BgElevated,
    onSecondary = TextPrimary,
    background = BgCanvas,
    onBackground = TextPrimary,
    surface = BgSurface,
    onSurface = TextPrimary,
    surfaceVariant = BgElevated,
    onSurfaceVariant = TextMuted,
    outline = BorderSubtle,
    outlineVariant = BorderHover,
    error = StatusFailed,
    onError = Color.Black
)

enum class AppTab(val label: String) {
    DOWNLOADS("Downloads"),
    TERMINAL("Logs"),
    COMPLETED("Completed"),
    ABOUT("About")
}

data class ResolutionOption(
    val shortLabel: String,
    val displayLabel: String
)

val ResolutionOptions = listOf(
    ResolutionOption("1080p60", "1080p60 (best)"),
    ResolutionOption("1080p", "1080p"),
    ResolutionOption("720p60", "720p60"),
    ResolutionOption("720p", "720p"),
    ResolutionOption("480p", "480p"),
    ResolutionOption("360p", "360p"),
    ResolutionOption("Audio", "Audio Only")
)

fun resolutionDisplayLabel(shortLabel: String): String =
    ResolutionOptions.firstOrNull { it.shortLabel == shortLabel }?.displayLabel ?: shortLabel

data class VariantMetaUi(
    val label: String,
    val height: Int,
    val fps: Double?,
    val bandwidthBps: Long
)

data class VodMetaUi(
    val m3u8Url: String,
    val channelSlug: String,
    val sessionTitle: String,
    val durationFormatted: String,
    val durationSecs: Double?,
    val sourceType: String,
    val thumbnailUrl: String?,
    val publishedAt: String?,
    val category: String?,
    val views: Long?,
    val isClip: Boolean,
    val variants: List<VariantMetaUi>
)

sealed interface VodPreviewState {
    data object Idle : VodPreviewState
    data class Loading(val url: String) : VodPreviewState
    data class Error(val url: String, val message: String) : VodPreviewState
    data class Ready(
        val sourceUrl: String,
        val meta: VodMetaUi,
        val thumbnail: ImageBitmap?
    ) : VodPreviewState
}

sealed interface UpdateCheckState {
    data object Idle : UpdateCheckState
    data object Checking : UpdateCheckState
    data class UpToDate(val version: String) : UpdateCheckState
    data class Available(val info: RustBridge.ReleaseUpdateInfo) : UpdateCheckState
    data class Error(val message: String) : UpdateCheckState
}

@Composable
fun BrandFiveMark(modifier: Modifier = Modifier) {
    Canvas(modifier = modifier) {
        val w = size.width
        val h = size.height
        val strokeW = (w * 0.042f).coerceAtLeast(1.5f)
        drawRoundRect(
            color = BgSurface,
            topLeft = Offset.Zero,
            size = Size(w, h),
            cornerRadius = CornerRadius(w * 0.22f, w * 0.22f)
        )
        drawRoundRect(
            color = AccentGreen,
            topLeft = Offset(strokeW / 2f, strokeW / 2f),
            size = Size(w - strokeW, h - strokeW),
            cornerRadius = CornerRadius(w * 0.22f, w * 0.22f),
            style = Stroke(width = strokeW)
        )
        val path = Path().apply {
            moveTo(0.69f * w, 0.27f * h)
            lineTo(0.34f * w, 0.27f * h)
            lineTo(0.34f * w, 0.49f * h)
            lineTo(0.61f * w, 0.49f * h)
            lineTo(0.69f * w, 0.56f * h)
            lineTo(0.69f * w, 0.68f * h)
            lineTo(0.61f * w, 0.74f * h)
            lineTo(0.33f * w, 0.74f * h)
        }
        drawPath(
            path = path,
            color = AccentGreen,
            style = Stroke(width = w * 0.105f, cap = StrokeCap.Square, join = StrokeJoin.Miter)
        )
    }
}

/**
 * Geometric navigation icons matching desktop `draw_nav_icon` in `src/ui/widgets.rs`.
 */
@Composable
fun DesktopNavIcon(
    tab: AppTab,
    color: Color,
    size: Dp = 18.dp,
    modifier: Modifier = Modifier
) {
    Canvas(modifier = modifier.size(size)) {
        val s = this.size.width
        val strokeW = (s * 0.095f).coerceAtLeast(1.6f)
        val stroke = Stroke(width = strokeW, cap = StrokeCap.Round, join = StrokeJoin.Round)
        when (tab) {
            AppTab.DOWNLOADS -> {
                drawLine(
                    color = color,
                    start = Offset(s * 0.50f, s * 0.16f),
                    end = Offset(s * 0.50f, s * 0.62f),
                    strokeWidth = strokeW,
                    cap = StrokeCap.Round
                )
                val arrow = Path().apply {
                    moveTo(s * 0.31f, s * 0.44f)
                    lineTo(s * 0.50f, s * 0.64f)
                    lineTo(s * 0.69f, s * 0.44f)
                }
                drawPath(arrow, color = color, style = stroke)
                val tray = Path().apply {
                    moveTo(s * 0.18f, s * 0.68f)
                    lineTo(s * 0.18f, s * 0.84f)
                    lineTo(s * 0.82f, s * 0.84f)
                    lineTo(s * 0.82f, s * 0.68f)
                }
                drawPath(tray, color = color, style = stroke)
            }
            AppTab.TERMINAL -> {
                drawRoundRect(
                    color = color,
                    topLeft = Offset(s * 0.12f, s * 0.18f),
                    size = Size(s * 0.76f, s * 0.64f),
                    cornerRadius = CornerRadius(s * 0.16f, s * 0.16f),
                    style = stroke
                )
                val prompt = Path().apply {
                    moveTo(s * 0.28f, s * 0.38f)
                    lineTo(s * 0.44f, s * 0.50f)
                    lineTo(s * 0.28f, s * 0.62f)
                }
                drawPath(prompt, color = color, style = stroke)
                drawLine(
                    color = color,
                    start = Offset(s * 0.52f, s * 0.62f),
                    end = Offset(s * 0.72f, s * 0.62f),
                    strokeWidth = strokeW,
                    cap = StrokeCap.Round
                )
            }
            AppTab.COMPLETED -> {
                drawCircle(
                    color = color,
                    radius = s * 0.38f,
                    center = Offset(s * 0.5f, s * 0.5f),
                    style = stroke
                )
                val check = Path().apply {
                    moveTo(s * 0.33f, s * 0.51f)
                    lineTo(s * 0.45f, s * 0.63f)
                    lineTo(s * 0.69f, s * 0.39f)
                }
                drawPath(check, color = color, style = stroke)
            }
            AppTab.ABOUT -> {
                drawCircle(
                    color = color,
                    radius = s * 0.38f,
                    center = Offset(s * 0.5f, s * 0.5f),
                    style = stroke
                )
                drawCircle(
                    color = color,
                    radius = s * 0.06f,
                    center = Offset(s * 0.50f, s * 0.34f)
                )
                drawLine(
                    color = color,
                    start = Offset(s * 0.50f, s * 0.47f),
                    end = Offset(s * 0.50f, s * 0.69f),
                    strokeWidth = strokeW,
                    cap = StrokeCap.Round
                )
            }
        }
    }
}

@Composable
fun ConsoleCard(
    modifier: Modifier = Modifier,
    backgroundColor: Color = BgSurface,
    borderColor: Color = BorderSubtle,
    contentPadding: PaddingValues = PaddingValues(14.dp),
    content: @Composable ColumnScope.() -> Unit
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = backgroundColor,
        shape = RoundedCornerShape(RadiusCard),
        border = BorderStroke(1.dp, borderColor),
        shadowElevation = 0.dp,
        tonalElevation = 0.dp
    ) {
        Column(
            modifier = Modifier.padding(contentPadding),
            content = content
        )
    }
}

@Composable
fun ConsoleSecondaryButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    textColor: Color = TextPrimary,
    borderColor: Color = BorderHover,
    contentPadding: PaddingValues = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
    leadingIcon: (@Composable () -> Unit)? = null
) {
    OutlinedButton(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier.defaultMinSize(minHeight = 48.dp),
        shape = RoundedCornerShape(RadiusControl),
        border = BorderStroke(1.dp, if (enabled) borderColor else BorderSubtle),
        colors = ButtonDefaults.outlinedButtonColors(
            containerColor = BgElevated,
            contentColor = textColor,
            disabledContainerColor = BgElevated,
            disabledContentColor = TextMuted
        ),
        contentPadding = contentPadding
    ) {
        if (leadingIcon != null) {
            leadingIcon()
            Spacer(Modifier.width(6.dp))
        }
        Text(
            text = text,
            fontSize = 12.5.sp,
            fontWeight = FontWeight.Bold,
            maxLines = 1,
            softWrap = false,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
fun TelemetryProgressRow(
    progress: Float,
    fillColor: Color = AccentGreen,
    modifier: Modifier = Modifier
) {
    val clamped = progress.coerceIn(0f, 1f)
    val pctVal = clamped * 100f
    val pctLabel = if (pctVal >= 99.95f) {
        "100%"
    } else {
        String.format(Locale.US, "%5.1f%%", pctVal)
    }
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Box(
            modifier = Modifier
                .weight(1f)
                .height(8.dp)
                .clip(RoundedCornerShape(RadiusTrack))
                .background(BgElevated)
                .border(1.dp, BorderSubtle, RoundedCornerShape(RadiusTrack))
        ) {
            if (clamped > 0f) {
                Box(
                    modifier = Modifier
                        .fillMaxHeight()
                        .fillMaxWidth(clamped.coerceAtLeast(0.02f))
                        .clip(RoundedCornerShape(RadiusTrack))
                        .background(fillColor)
                )
            }
        }
        Text(
            text = pctLabel,
            style = TelemetryTextStyle,
            fontSize = 12.sp,
            fontWeight = FontWeight.Bold,
            color = TextPrimary,
            maxLines = 1
        )
    }
}

@Composable
fun ConfirmDialog(
    title: String,
    message: String,
    confirmLabel: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    destructive: Boolean = false,
    dismissLabel: String = "Cancel"
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = BgSurface,
        titleContentColor = TextPrimary,
        textContentColor = TextMuted,
        title = {
            Text(text = title, color = TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.Bold)
        },
        text = {
            Text(text = message, color = TextMuted, fontSize = 13.sp, lineHeight = 19.sp)
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(); onDismiss() }) {
                Text(
                    text = confirmLabel,
                    color = if (destructive) StatusFailed else AccentGreen,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Bold
                )
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(text = dismissLabel, color = TextMuted, fontSize = 13.sp, fontWeight = FontWeight.Bold)
            }
        }
    )
}

@Composable
fun QualityPickerDialog(
    selected: String,
    onSelect: (String) -> Unit,
    onDismiss: () -> Unit
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = BgSurface,
        titleContentColor = TextPrimary,
        title = {
            Text(text = "Quality", color = TextPrimary, fontSize = 16.sp, fontWeight = FontWeight.Bold)
        },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(2.dp)
            ) {
                ResolutionOptions.forEach { opt ->
                    val isSel = opt.shortLabel == selected
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .defaultMinSize(minHeight = 48.dp)
                            .clip(RoundedCornerShape(RadiusControl))
                            .background(if (isSel) AccentTint else Color.Transparent)
                            .clickable {
                                onSelect(opt.shortLabel)
                                onDismiss()
                            }
                            .padding(horizontal = 12.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = opt.displayLabel,
                            style = TelemetryTextStyle,
                            color = if (isSel) AccentGreen else TextPrimary,
                            fontSize = 13.sp,
                            fontWeight = if (isSel) FontWeight.Bold else FontWeight.Normal,
                            modifier = Modifier.weight(1f)
                        )
                        if (isSel) {
                            Text(text = "Selected", color = AccentGreen, fontSize = 11.sp)
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text(text = "Close", color = TextMuted, fontSize = 13.sp, fontWeight = FontWeight.Bold)
            }
        }
    )
}

/** Engine status already carries percent and specs; the card shows both separately. */
fun cleanDownloadStatus(statusText: String, resolution: String, containerExt: String): String {
    var text = statusText
    val prefix = "$resolution · $containerExt"
    if (text.startsWith(prefix)) text = text.removePrefix(prefix).trimStart(' ', '·')
    text = text.replace(Regex("""\d+(?:\.\d+)?%"""), "")
    return text.replace(Regex("""·\s*·"""), "·").trim(' ', '·')
}

@Composable
fun HistoryDownloadCard(
    item: DownloadTaskItem,
    onOpen: ((DownloadTaskItem) -> Unit)? = null,
    onRetry: ((DownloadTaskItem) -> Unit)? = null,
    retrying: Boolean = false
) {
    val statusColor = when (item.status) {
        DownloadStatus.COMPLETED -> AccentGreen
        DownloadStatus.FAILED -> StatusFailed
        DownloadStatus.CANCELED -> StatusCanceled
        else -> TextMuted
    }
    val statusLabel = when (item.status) {
        DownloadStatus.COMPLETED -> "Completed"
        DownloadStatus.FAILED -> "Failed"
        DownloadStatus.CANCELED -> "Canceled"
        DownloadStatus.PAUSED -> "Paused"
        DownloadStatus.ACTIVE -> "Downloading"
    }

    ConsoleCard(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(3.dp)
            ) {
                Text(
                    text = item.title,
                    color = TextPrimary,
                    fontSize = 13.5.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    Text(
                        text = statusLabel,
                        color = statusColor,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Bold
                    )
                    Text("·", color = TextMuted, fontSize = 12.sp)
                    Text(
                        text = "${item.resolution} · ${item.containerExt}",
                        style = TelemetryTextStyle,
                        color = TextMuted,
                        fontSize = 12.5.sp,
                        maxLines = 1
                    )
                }
                Text(
                    text = item.statusText,
                    style = TelemetryTextStyle,
                    color = TextMuted,
                    fontSize = 12.5.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }

            if (item.status == DownloadStatus.FAILED) {
                ConsoleSecondaryButton(
                    text = if (retrying) "Retrying..." else "Retry",
                    onClick = { onRetry?.invoke(item) },
                    enabled = !retrying && onRetry != null,
                    textColor = AccentGreen,
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
                )
            } else if (item.status == DownloadStatus.COMPLETED && !item.savedUri.isNullOrBlank() && onOpen != null) {
                ConsoleSecondaryButton(
                    text = "Open",
                    onClick = { onOpen(item) },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)
                )
            }
        }
    }
}

fun openSavedDownload(context: Context, item: DownloadTaskItem): Boolean {
    val uriStr = item.savedUri ?: return false
    return try {
        val uri = Uri.parse(uriStr)
        val mime = item.savedMimeType ?: when {
            item.containerExt.equals("MP4", true) -> "video/mp4"
            item.containerExt.equals("MKV", true) -> "video/x-matroska"
            else -> "video/mp2t"
        }
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(Intent.createChooser(intent, "Open ${item.title}"))
        true
    } catch (_: Exception) {
        false
    }
}

fun openExternalUrl(context: Context, url: String) {
    try {
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(intent)
    } catch (_: Exception) {
    }
}

fun looksLikeSupportedPreviewUrl(raw: String): Boolean {
    val trimmed = raw.trim()
    if (trimmed.length < 12) return false
    val lower = trimmed.lowercase(Locale.US)
    val isKick = lower.contains("kick.com/") && (
        lower.contains("/videos/") ||
            lower.contains("/video/") ||
            lower.contains("/clips/") ||
            lower.contains("/clip/") ||
            lower.contains("clip=")
        )
    val isDirect = (lower.startsWith("http://") || lower.startsWith("https://")) &&
        (lower.contains(".m3u8") || lower.contains(".mp4"))
    return isKick || isDirect
}

private fun JSONObject.optStringOrNull(key: String): String? {
    if (isNull(key)) return null
    return optString(key, "").trim().takeIf { it.isNotEmpty() && !it.equals("null", ignoreCase = true) }
}

fun parseVodMetaJson(root: JSONObject): VodMetaUi {
    val m = root.getJSONObject("meta")
    val variantsArr = m.optJSONArray("variants")
    val variants = buildList {
        if (variantsArr != null) {
            for (i in 0 until variantsArr.length()) {
                val v = variantsArr.optJSONObject(i) ?: continue
                add(
                    VariantMetaUi(
                        label = v.optString("label", ""),
                        height = v.optInt("height", 0),
                        fps = if (v.isNull("fps")) null else v.optDouble("fps"),
                        bandwidthBps = v.optLong("bandwidth_bps", 0L)
                    )
                )
            }
        }
    }
    return VodMetaUi(
        m3u8Url = m.getString("m3u8_url"),
        channelSlug = m.optStringOrNull("channel_slug") ?: "kick",
        sessionTitle = m.optStringOrNull("session_title") ?: "Kick VOD",
        durationFormatted = m.optStringOrNull("duration_formatted")
            ?.takeUnless { it.equals("Live/VOD", ignoreCase = true) }
            ?: "Full VOD",
        durationSecs = if (m.isNull("duration_secs")) null else m.optDouble("duration_secs"),
        sourceType = m.optStringOrNull("source_type") ?: "Kick API",
        thumbnailUrl = m.optStringOrNull("thumbnail_url"),
        publishedAt = m.optStringOrNull("published_at"),
        category = m.optStringOrNull("category"),
        views = if (m.isNull("views")) null else m.optLong("views").takeIf { it > 0L },
        isClip = m.optBoolean("is_clip", false),
        variants = variants
    )
}

private const val MAX_THUMBNAIL_BYTES = 6L * 1024 * 1024

private val thumbnailHttpClient: OkHttpClient by lazy {
    OkHttpClient.Builder()
        .connectTimeout(7, TimeUnit.SECONDS)
        .readTimeout(7, TimeUnit.SECONDS)
        .followRedirects(true)
        .build()
}

private class CappedStream(input: InputStream, private val maxBytes: Long) : FilterInputStream(input) {
    private var bytesRead = 0L

    override fun read(): Int {
        val b = super.read()
        if (b >= 0 && ++bytesRead > maxBytes) throw IOException("Thumbnail exceeded $maxBytes bytes")
        return b
    }

    override fun read(b: ByteArray, off: Int, len: Int): Int {
        val n = super.read(b, off, len)
        if (n > 0) {
            bytesRead += n
            if (bytesRead > maxBytes) throw IOException("Thumbnail exceeded $maxBytes bytes")
        }
        return n
    }
}

fun fetchThumbnailBitmap(url: String): ImageBitmap? {
    return try {
        val request = Request.Builder()
            .url(url)
            .header("User-Agent", "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36")
            .header("Origin", "https://kick.com")
            .header("Referer", "https://kick.com/")
            .build()
        thumbnailHttpClient.newCall(request).execute().use { resp ->
            if (!resp.isSuccessful) return null
            val body = resp.body ?: return null
            if (body.contentLength() > MAX_THUMBNAIL_BYTES) return null
            body.byteStream().use { stream ->
                CappedStream(stream, MAX_THUMBNAIL_BYTES).use { capped ->
                    BitmapFactory.decodeStream(capped)?.asImageBitmap()
                }
            }
        }
    } catch (_: Exception) {
        null
    }
}

fun parseHmsToSecs(input: String): Double? {
    val s = input.trim()
    if (s.isEmpty() || s.equals("N/A", ignoreCase = true) || s.startsWith("-")) return null
    val parts = s.split(':')
    val secs = when (parts.size) {
        3 -> {
            val h = parts[0].toDoubleOrNull() ?: return null
            val m = parts[1].toDoubleOrNull() ?: return null
            val sec = parts[2].toDoubleOrNull() ?: return null
            h * 3600.0 + m * 60.0 + sec
        }
        2 -> {
            val m = parts[0].toDoubleOrNull() ?: return null
            val sec = parts[1].toDoubleOrNull() ?: return null
            m * 60.0 + sec
        }
        1 -> parts[0].toDoubleOrNull() ?: return null
        else -> return null
    }
    return if (secs.isFinite() && secs >= 0.0) secs else null
}

fun displayReleaseVersion(tag: String): String {
    val cleaned = tag.trim().trimStart('v', 'V').trimEnd('v', 'V').trim()
    return if (cleaned.isEmpty()) tag.trim() else "v$cleaned"
}

fun formatSecsToHms(secs: Double): String {
    val total = secs.coerceAtLeast(0.0).roundToLong()
    val h = total / 3600L
    val m = (total % 3600L) / 60L
    val s = total % 60L
    return String.format(Locale.US, "%02d:%02d:%02d", h, m, s)
}

fun formatHmsInput(secs: Double): String {
    val clamped = secs.coerceAtLeast(0.0)
    val roundedMs = (clamped * 1000.0).roundToLong()
    val ms = roundedMs % 1000L
    val totalS = roundedMs / 1000L
    val h = totalS / 3600L
    val m = (totalS % 3600L) / 60L
    val s = totalS % 60L
    return if (ms !in 50..950) {
        val whole = clamped.roundToLong()
        String.format(Locale.US, "%02d:%02d:%02d", whole / 3600L, (whole % 3600L) / 60L, whole % 60L)
    } else {
        String.format(Locale.US, "%02d:%02d:%02d.%03d", h, m, s, ms)
    }
}

fun formatTrimPrecise(secs: Double): String {
    val clamped = secs.coerceAtLeast(0.0)
    val totalMs = (clamped * 1000.0).roundToLong()
    val ms = totalMs % 1000L
    val totalS = totalMs / 1000L
    val s = totalS % 60L
    val m = (totalS / 60L) % 60L
    val h = totalS / 3600L
    return if (h > 0L) {
        String.format(Locale.US, "%d:%02d:%02d.%03d", h, m, s, ms)
    } else {
        String.format(Locale.US, "%02d:%02d.%03d", m, s, ms)
    }
}

fun formatTrimHmsParts(secs: Double): Triple<String, String, String> {
    val total = ((secs.coerceAtLeast(0.0) * 1000.0).roundToLong()) / 1000L
    return Triple(
        String.format(Locale.US, "%02d", total / 3600L),
        String.format(Locale.US, "%02d", (total % 3600L) / 60L),
        String.format(Locale.US, "%02d", total % 60L)
    )
}

fun formatWithCommas(n: Long): String {
    val s = n.toString()
    val sb = StringBuilder(s.length + s.length / 3)
    for (i in s.indices) {
        if (i > 0 && (s.length - i) % 3 == 0) sb.append(',')
        sb.append(s[i])
    }
    return sb.toString()
}

fun formatBytes(bytes: Long): String {
    val kb = 1024.0
    val mb = kb * 1024.0
    val gb = mb * 1024.0
    return when {
        bytes >= gb -> String.format(Locale.US, "%.2f GB", bytes / gb)
        bytes >= mb -> String.format(Locale.US, "%.1f MB", bytes / mb)
        bytes >= kb -> String.format(Locale.US, "%.0f KB", bytes / kb)
        else -> "$bytes B"
    }
}

fun computeEffectiveSliceSecs(
    fullSecs: Double?,
    startText: String,
    endText: String
): Pair<Double?, Boolean> {
    val start = parseHmsToSecs(startText)
    val end = parseHmsToSecs(endText)
    val isSliced = start != null || end != null
    val effective = when {
        start != null && end != null && fullSecs != null && minOf(end, fullSecs) > start ->
            minOf(end, fullSecs) - start
        start != null && end != null && end > start -> end - start
        start == null && end != null && end > 0.0 -> fullSecs?.let { minOf(end, it) } ?: end
        start != null && end == null && fullSecs != null && fullSecs > start -> fullSecs - start
        start == null && end == null && fullSecs != null && fullSecs > 0.0 -> fullSecs
        else -> fullSecs?.takeIf { it > 0.0 }
    }
    return effective to isSliced
}

fun estimateDownloadSizeBytes(
    meta: VodMetaUi,
    resShortLabel: String,
    startText: String,
    endText: String
): Long? {
    val (effectiveSecs, _) = computeEffectiveSliceSecs(meta.durationSecs, startText, endText)
    val dur = effectiveSecs?.takeIf { it > 0.0 } ?: return null
    val bandwidthBps = if (resShortLabel == "Audio") {
        128_000L
    } else {
        if (meta.variants.isEmpty()) return null
        val (maxH, maxFps) = when (resShortLabel) {
            "1080p60" -> 1080 to 60.5
            "1080p" -> 1080 to null
            "720p60" -> 720 to 60.5
            "720p" -> 720 to null
            "480p" -> 480 to null
            "360p" -> 360 to null
            else -> null to null
        }
        val chosen = meta.variants.firstOrNull { v ->
            val hOk = maxH?.let { v.height == 0 || v.height <= it } ?: true
            val fOk = if (maxFps != null && v.fps != null) v.fps <= maxFps else true
            hOk && fOk
        } ?: meta.variants.firstOrNull() ?: return null
        if (chosen.bandwidthBps <= 0L) return null
        chosen.bandwidthBps
    }
    return ((bandwidthBps / 8.0) * dur).roundToLong()
}
