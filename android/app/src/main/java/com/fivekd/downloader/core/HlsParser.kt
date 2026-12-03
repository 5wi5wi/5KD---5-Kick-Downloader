package com.fivekd.downloader.core

import okhttp3.Request
import java.util.Locale
import kotlin.math.roundToInt

object HlsParser {

    data class HlsPreviewProbe(
        val variants: List<StreamVariantMeta>,
        val durationSecs: Double?,
        val previewStreamUrl: String?,
        val previewSegments: List<HlsSegmentEntry>,
    )

    data class ResolvedMediaPlaylist(
        val mediaPlaylistUrl: String,
        val initSegmentUrl: String?,
        val segments: List<HlsSegmentEntry>,
        val totalDurationSecs: Double,
        val selectedVariantLabel: String,
        val fps: Double?,
    )

    fun resolveRelativeUrl(baseUrl: String, relative: String): String {
        val rel = relative.trim()
        if (rel.startsWith("http://") || rel.startsWith("https://")) {
            return rel
        }
        val baseNoQ = baseUrl.substringBefore('?').substringBefore('#')
        if (rel.startsWith("/")) {
            val schemePos = baseNoQ.indexOf("://")
            if (schemePos >= 0) {
                val afterScheme = baseNoQ.substring(schemePos + 3)
                val hostEnd = afterScheme.indexOf('/').let { if (it < 0) afterScheme.length else it }
                val origin = baseNoQ.substring(0, schemePos + 3 + hostEnd)
                return "$origin$rel"
            }
        }
        val lastSlash = baseNoQ.lastIndexOf('/')
        return if (lastSlash >= 0) {
            baseNoQ.substring(0, lastSlash + 1) + rel
        } else {
            rel
        }
    }

    fun parseM3u8Attr(attrs: String, key: String): String? {
        val needle = "$key="
        var startIdx = 0
        while (startIdx < attrs.length) {
            val pos = attrs.indexOf(needle, startIdx)
            if (pos < 0) return null
            val boundaryOk = pos == 0 || attrs[pos - 1] in charArrayOf(',', ' ', ':')
            val valStart = pos + needle.length
            if (boundaryOk) {
                val rest = attrs.substring(valStart)
                return if (rest.startsWith("\"")) {
                    val end = rest.indexOf('"', 1).let { if (it < 0) rest.length else it }
                    rest.substring(1, end)
                } else {
                    val end = rest.indexOf(',').let { if (it < 0) rest.length else it }
                    rest.substring(0, end).trim()
                }
            }
            startIdx = valStart
        }
        return null
    }

    fun inferFpsFromVariantUri(uri: String): Double? {
        val lower = uri.lowercase(Locale.US)
        return when {
            lower.contains("p60") || lower.contains("60fps") -> 60.0
            lower.contains("p50") || lower.contains("50fps") -> 50.0
            lower.contains("p30") || lower.contains("30fps") -> 30.0
            else -> null
        }
    }

    fun fetchTextWithKickHeaders(url: String): String? {
        try {
            val req = Request.Builder()
                .url(url)
                .header("Origin", "https://kick.com")
                .header("Referer", "https://kick.com/")
                .build()
            KickExtractor.sharedHttpClient.newCall(req).execute().use { resp ->
                if (resp.isSuccessful) {
                    val body = resp.body?.string().orEmpty()
                    if (body.isNotBlank()) return body
                }
            }
        } catch (_: Exception) {
        }

        return try {
            val proxied = "${KickExtractor.VIDDASTRAGE_PROXY}${KickExtractor.encodeUriComponent(url)}"
            val req = Request.Builder().url(proxied).build()
            KickExtractor.sharedHttpClient.newCall(req).execute().use { resp ->
                if (resp.isSuccessful) {
                    resp.body?.string()?.takeIf { it.isNotBlank() }
                } else {
                    null
                }
            }
        } catch (_: Exception) {
            null
        }
    }

    fun parseMasterVariants(masterText: String): List<StreamVariantMeta> {
        val variants = mutableListOf<StreamVariantMeta>()
        var pending: Triple<Int, Double?, Long>? = null

        for (rawLine in masterText.lineSequence()) {
            val line = rawLine.trim()
            if (line.isEmpty()) continue
            if (line.startsWith("#EXT-X-STREAM-INF:")) {
                val attrs = line.removePrefix("#EXT-X-STREAM-INF:")
                val height = parseM3u8Attr(attrs, "RESOLUTION")
                    ?.split('x')?.getOrNull(1)?.toIntOrNull() ?: 0
                val fps = parseM3u8Attr(attrs, "FRAME-RATE")
                    ?.toDoubleOrNull()?.takeIf { it.isFinite() && it > 0.5 && it <= 240.0 }
                val bw = parseM3u8Attr(attrs, "BANDWIDTH")?.toLongOrNull() ?: 0L
                pending = Triple(height, fps, bw)
            } else if (!line.startsWith("#")) {
                val p = pending
                pending = null
                if (p != null) {
                    val (height, fpsAttr, bw) = p
                    val fps = fpsAttr ?: inferFpsFromVariantUri(line)
                    val label = when {
                        height > 0 && fps != null && fps >= 48.0 -> "${height}p${fps.roundToInt()}"
                        height > 0 -> "${height}p"
                        bw > 0L -> "Source"
                        else -> "Stream"
                    }
                    variants.add(StreamVariantMeta(label, height, fps, bw, line))
                }
            }
        }

        return variants.sortedWith(
            compareByDescending<StreamVariantMeta> { it.height }
                .thenByDescending { ((it.fps ?: 0.0) * 100.0).toLong() }
                .thenByDescending { it.bandwidthBps }
        )
    }

    fun parseMediaSegments(
        mediaBaseUrl: String,
        mediaText: String,
    ): Pair<String?, List<HlsSegmentEntry>> {
        var initSegmentUrl: String? = null
        var currentKeyUri: String? = null
        var currentKeyIv: String? = null
        var mediaSequence = 0L
        var pendingDur: Double? = null
        var totalDur = 0.0
        val segments = mutableListOf<HlsSegmentEntry>()

        for (rawLine in mediaText.lineSequence()) {
            val line = rawLine.trim()
            if (line.isEmpty()) continue
            when {
                line.startsWith("#EXT-X-MEDIA-SEQUENCE:") -> {
                    mediaSequence = line.removePrefix("#EXT-X-MEDIA-SEQUENCE:").trim().toLongOrNull() ?: 0L
                }
                line.startsWith("#EXT-X-MAP:") -> {
                    val uri = parseM3u8Attr(line.removePrefix("#EXT-X-MAP:"), "URI")
                    if (!uri.isNullOrEmpty()) {
                        initSegmentUrl = resolveRelativeUrl(mediaBaseUrl, uri)
                    }
                }
                line.startsWith("#EXT-X-KEY:") -> {
                    val attrs = line.removePrefix("#EXT-X-KEY:")
                    val method = parseM3u8Attr(attrs, "METHOD").orEmpty()
                    if (method.equals("AES-128", ignoreCase = true)) {
                        val uri = parseM3u8Attr(attrs, "URI")
                        currentKeyUri = uri?.let { resolveRelativeUrl(mediaBaseUrl, it) }
                        currentKeyIv = parseM3u8Attr(attrs, "IV")
                    } else if (method.equals("NONE", ignoreCase = true)) {
                        currentKeyUri = null
                        currentKeyIv = null
                    }
                }
                line.startsWith("#EXTINF:") -> {
                    val numPart = line.removePrefix("#EXTINF:").substringBefore(',').trim()
                    val sec = numPart.toDoubleOrNull()
                    if (sec != null && sec.isFinite() && sec > 0.0) {
                        pendingDur = sec
                    }
                }
                !line.startsWith("#") -> {
                    val sec = pendingDur
                    pendingDur = null
                    if (sec != null) {
                        val segIdx = segments.size
                        segments.add(
                            HlsSegmentEntry(
                                index = segIdx,
                                startSecs = totalDur,
                                durationSecs = sec,
                                url = resolveRelativeUrl(mediaBaseUrl, line),
                                keyUri = currentKeyUri,
                                keyIvHex = currentKeyIv,
                                mediaSequence = mediaSequence + segIdx.toLong(),
                            )
                        )
                        totalDur += sec
                    }
                }
            }
        }
        return initSegmentUrl to segments
    }

    fun probeHlsVariantsForPreview(m3u8Url: String): HlsPreviewProbe {
        if (!m3u8Url.lowercase(Locale.US).contains(".m3u8")) {
            return HlsPreviewProbe(emptyList(), null, null, emptyList())
        }
        val masterText = fetchTextWithKickHeaders(m3u8Url)
            ?: return HlsPreviewProbe(emptyList(), null, null, emptyList())
        if (!masterText.contains("#EXTM3U")) {
            return HlsPreviewProbe(emptyList(), null, null, emptyList())
        }

        val variants = if (masterText.contains("#EXT-X-STREAM-INF:")) {
            parseMasterVariants(masterText)
        } else {
            emptyList()
        }

        val dedupedVariants = mutableListOf<StreamVariantMeta>()
        for (v in variants) {
            val existing = dedupedVariants.indexOfFirst { it.label == v.label }
            if (existing >= 0) {
                if (v.bandwidthBps > dedupedVariants[existing].bandwidthBps) {
                    dedupedVariants[existing] = v
                }
            } else {
                dedupedVariants.add(v)
            }
        }

        // Lowest-bandwidth variant for quick preview probing
        val previewVariant = variants.minWithOrNull(
            compareBy<StreamVariantMeta> { if (it.height > 0) it.height else Int.MAX_VALUE }
                .thenBy { if (it.bandwidthBps > 0L) it.bandwidthBps else Long.MAX_VALUE }
        )

        val (mediaBaseUrl, mediaText) = if (previewVariant != null && previewVariant.uri.isNotEmpty()) {
            val resolved = resolveRelativeUrl(m3u8Url, previewVariant.uri)
            resolved to (fetchTextWithKickHeaders(resolved).orEmpty())
        } else {
            m3u8Url to masterText
        }

        val (_, segments) = parseMediaSegments(mediaBaseUrl, mediaText)
        val totalDur = segments.sumOf { it.durationSecs }.takeIf { it > 0.0 }
        return HlsPreviewProbe(
            variants = dedupedVariants,
            durationSecs = totalDur,
            previewStreamUrl = mediaBaseUrl,
            previewSegments = segments,
        )
    }

    fun resolveMediaPlaylist(m3u8Url: String, resolution: Resolution): Result<ResolvedMediaPlaylist> {
        val masterText = fetchTextWithKickHeaders(m3u8Url)
            ?: return Result.failure(IllegalStateException("Failed to fetch HLS playlist"))
        if (!masterText.contains("#EXTM3U")) {
            return Result.failure(IllegalStateException("Response is not a valid #EXTM3U playlist"))
        }

        val (mediaUrl, mediaText, variantLabel, fps) = if (masterText.contains("#EXT-X-STREAM-INF:")) {
            val variants = parseMasterVariants(masterText)
            if (variants.isEmpty()) {
                return Result.failure(IllegalStateException("Master playlist contains no playable variants"))
            }
            val chosen = if (resolution == Resolution.AUDIO_ONLY) {
                // Pick lowest-bandwidth variant so audio extraction downloads minimal video overhead
                variants.minWithOrNull(
                    compareBy<StreamVariantMeta> { if (it.height > 0) it.height else Int.MAX_VALUE }
                        .thenBy { if (it.bandwidthBps > 0L) it.bandwidthBps else Long.MAX_VALUE }
                ) ?: variants.last()
            } else {
                variants.firstOrNull { v ->
                    val hOk = resolution.maxHeight?.let { mh -> v.height == 0 || v.height <= mh } ?: true
                    val fOk = if (resolution.maxFps != null && v.fps != null) v.fps <= resolution.maxFps else true
                    hOk && fOk
                } ?: variants.first()
            }
            val resolvedUrl = resolveRelativeUrl(m3u8Url, chosen.uri)
            val txt = fetchTextWithKickHeaders(resolvedUrl)
                ?: return Result.failure(IllegalStateException("Failed to fetch variant playlist (${chosen.label})"))
            Quad(resolvedUrl, txt, chosen.label, chosen.fps)
        } else {
            Quad(m3u8Url, masterText, resolution.shortLabel, inferFpsFromVariantUri(m3u8Url))
        }

        val (initSeg, segments) = parseMediaSegments(mediaUrl, mediaText)
        if (segments.isEmpty()) {
            return Result.failure(IllegalStateException("Media playlist contains zero segments"))
        }
        val totalDur = segments.sumOf { it.durationSecs }
        return Result.success(
            ResolvedMediaPlaylist(
                mediaPlaylistUrl = mediaUrl,
                initSegmentUrl = initSeg,
                segments = segments,
                totalDurationSecs = totalDur,
                selectedVariantLabel = variantLabel,
                fps = fps,
            )
        )
    }

    private data class Quad<A, B, C, D>(val a: A, val b: B, val c: C, val d: D)
}
