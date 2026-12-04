package com.fivekd.downloader.core

import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import java.util.Locale
import java.util.concurrent.TimeUnit
import kotlin.math.abs

object KickExtractor {

    private const val AWS_ID = "196233775518"
    const val VIDDASTRAGE_PROXY = "https://cors.viddastrage.workers.dev/corsproxy/?apiurl="
    private const val CORS_LOL_PROXY = "https://api.cors.lol/?url="
    private const val PREFIXES_URL =
        "https://raw.githubusercontent.com/mortyobnoxious/kickvod-extractor/refs/heads/main/prefixes.json"

    @Volatile
    private var cachedPrefixes: List<String>? = null

    val sharedHttpClient: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .connectTimeout(12, TimeUnit.SECONDS)
            .readTimeout(20, TimeUnit.SECONDS)
            .writeTimeout(15, TimeUnit.SECONDS)
            .followRedirects(true)
            .followSslRedirects(true)
            .addInterceptor { chain ->
                val req = chain.request().newBuilder()
                    .header("User-Agent", CHROME_UA)
                    .build()
                chain.proceed(req)
            }
            .build()
    }

    data class ParsedUtc(
        val year: Int,
        val month: Int,
        val day: Int,
        val hour: Int,
        val minute: Int,
        val timestampMs: Long,
    ) {
        fun ivsTimePath(): String = "$year/$month/$day/$hour/$minute"
    }

    sealed interface ParsedKickUrl {
        data class DirectMedia(val url: String, val isMp4: Boolean) : ParsedKickUrl
        data class Clip(val user: String, val clipId: String) : ParsedKickUrl
        data class Vod(val user: String, val uuid: String) : ParsedKickUrl
        data object Unknown : ParsedKickUrl
    }

    fun encodeUriComponent(s: String): String {
        val hex = "0123456789ABCDEF"
        val out = StringBuilder(s.length + 32)
        for (b in s.toByteArray(Charsets.UTF_8)) {
            val ub = b.toInt() and 0xFF
            val isUnreserved = (ub in 'A'.code..'Z'.code) ||
                (ub in 'a'.code..'z'.code) ||
                (ub in '0'.code..'9'.code) ||
                ub == '-'.code || ub == '_'.code || ub == '.'.code || ub == '~'.code
            if (isUnreserved) {
                out.append(ub.toChar())
            } else {
                out.append('%')
                out.append(hex[(ub shr 4) and 0x0F])
                out.append(hex[ub and 0x0F])
            }
        }
        return out.toString()
    }

    fun isTrustedKickStreamUrl(url: String): Boolean {
        val trimmed = url.trim()
        if (!trimmed.startsWith("https://")) return false
        val rest = trimmed.removePrefix("https://")
        val authority = rest.substringBefore('/').substringBefore('?').substringBefore('#')
        if (authority.isEmpty() || authority.contains('@')) return false
        val host = authority.substringBefore(':').lowercase(Locale.US)
        return host == "kick.com" ||
            host.endsWith(".kick.com") ||
            host.endsWith(".live-video.net") ||
            host.endsWith(".cloudfront.net") ||
            host.endsWith(".amazonaws.com")
    }

    private fun daysFromCivil(yIn: Int, m: Int, d: Int): Long {
        val y = yIn.toLong() - if (m <= 2) 1L else 0L
        val era = (if (y >= 0L) y else y - 399L) / 400L
        val yoe = (y - era * 400L)
        val mp = if (m > 2) m - 3 else m + 9
        val doy = (153L * mp + 2L) / 5L + d - 1L
        val doe = yoe * 365L + yoe / 4L - yoe / 100L + doy
        return era * 146097L + doe - 719468L
    }

    fun parseKickUtc(s: String): ParsedUtc? {
        val t = s.trim()
        if (t.length < 19) return null
        if (t[4] != '-' || t[7] != '-' || (t[10] != ' ' && t[10] != 'T' && t[10] != 't')) return null
        if (t[13] != ':' || t[16] != ':') return null

        val year = t.substring(0, 4).toIntOrNull() ?: return null
        val month = t.substring(5, 7).toIntOrNull() ?: return null
        val day = t.substring(8, 10).toIntOrNull() ?: return null
        val hour = t.substring(11, 13).toIntOrNull() ?: return null
        val minute = t.substring(14, 16).toIntOrNull() ?: return null
        val second = t.substring(17, 19).toIntOrNull() ?: return null

        if (month !in 1..12 || day !in 1..31 || hour !in 0..23 || minute !in 0..59 || second !in 0..60) {
            return null
        }
        val days = daysFromCivil(year, month, day)
        val secs = days * 86_400L + hour * 3_600L + minute * 60L + second
        return ParsedUtc(year, month, day, hour, minute, secs * 1000L)
    }

    fun uuidPrefixTimestampMs(uuid: String): Long {
        var acc = 0L
        var digits = 0
        for (ch in uuid) {
            if (ch == '-') continue
            val v = when (ch) {
                in '0'..'9' -> (ch - '0').toLong()
                in 'a'..'f' -> (ch - 'a' + 10).toLong()
                in 'A'..'F' -> (ch - 'A' + 10).toLong()
                else -> return 0L
            }
            acc = (acc shl 4) or v
            digits++
            if (digits == 12) return acc
        }
        return 0L
    }

    fun sanitizeFilename(rawTitle: String, fallback: String): String {
        val cleaned = StringBuilder(rawTitle.length)
        var lastWasSpace = false
        for (ch in rawTitle) {
            val forbidden = ch.isISOControl() || ch.isWhitespace() ||
                ch == '/' || ch == '\\' || ch == ':' || ch == '*' ||
                ch == '?' || ch == '"' || ch == '<' || ch == '>' || ch == '|'
            if (forbidden) {
                if (!lastWasSpace && cleaned.isNotEmpty()) {
                    cleaned.append(' ')
                    lastWasSpace = true
                }
            } else {
                cleaned.append(ch)
                lastWasSpace = false
            }
        }
        val trimmed = cleaned.toString().trim { it.isWhitespace() || it == '.' }
        val chosen = if (trimmed.isEmpty()) {
            fallback.trim { it.isWhitespace() || it == '.' }
        } else {
            trimmed
        }
        var finalStem = chosen.take(150).trimEnd('.', ' ')
        val upper = finalStem.uppercase(Locale.US)
        val reserved = setOf(
            "", "CON", "PRN", "AUX", "NUL",
            "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
            "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
        )
        if (upper in reserved) {
            finalStem = "Kick_VOD"
        }
        return finalStem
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
        val isDirectMedia = (lower.startsWith("http://") || lower.startsWith("https://")) &&
            (lower.contains(".m3u8") || lower.contains(".mp4"))
        return isKick || isDirectMedia
    }

    fun parseKickUrl(rawUrl: String): ParsedKickUrl {
        val trimmed = rawUrl.trim()
        val lower = trimmed.lowercase(Locale.US)
        if (lower.contains(".m3u8") || lower.contains(".mp4")) {
            val isMp4 = lower.contains(".mp4") && !lower.contains(".m3u8")
            return ParsedKickUrl.DirectMedia(trimmed, isMp4)
        }

        var user = ""
        var uuid = ""
        var clipId = ""

        val qIdx = trimmed.indexOf("clip=")
        if (qIdx >= 0) {
            clipId = trimmed.substring(qIdx + 5).substringBefore('&').substringBefore('#')
        }

        val kickIdx = lower.indexOf("kick.com/")
        if (kickIdx >= 0) {
            val rest = trimmed.substring(kickIdx + "kick.com/".length)
            val parts = rest.split('/')
            val p0 = parts.getOrNull(0)?.substringBefore('?')?.substringBefore('#').orEmpty()
            val p1 = parts.getOrNull(1)?.substringBefore('?')?.substringBefore('#')
            val p2 = parts.getOrNull(2)?.substringBefore('?')?.substringBefore('#').orEmpty()

            if (p1 != null) {
                when {
                    p1 == "videos" -> {
                        user = p0
                        uuid = p2
                    }
                    p0 == "video" -> {
                        uuid = p1
                    }
                    p1 == "clips" -> {
                        user = p0
                        clipId = p2
                    }
                    p0 == "clips" || p0 == "clip" -> {
                        clipId = p1
                    }
                }
            } else if (p0.isNotEmpty()) {
                user = p0
            }
        }

        return when {
            clipId.isNotEmpty() -> ParsedKickUrl.Clip(user, clipId)
            uuid.isNotEmpty() -> ParsedKickUrl.Vod(user, uuid)
            else -> ParsedKickUrl.Unknown
        }
    }

    private fun isValidKickPayload(parsed: Any?): Boolean = when (parsed) {
        is JSONArray -> true
        is JSONObject -> {
            if (parsed.has("error") && !parsed.isNull("error")) {
                false
            } else {
                val msg = parsed.optString("message", "")
                !(msg.contains("No query results") || msg.contains("Not Found"))
            }
        }
        else -> false
    }

    private fun fetchJsonViaOkHttp(
        url: String,
        label: String,
        errors: MutableList<String>,
    ): Any? {
        return try {
            val req = Request.Builder()
                .url(url)
                .header("Accept", "application/json, text/plain, */*")
                .header("Accept-Language", "en-US,en;q=0.9")
                .header("Referer", "https://kick.com/")
                .build()
            sharedHttpClient.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) {
                    errors.add("$label: HTTP ${resp.code}")
                    return null
                }
                val body = resp.body?.string()?.trim().orEmpty()
                if (body.isEmpty()) {
                    errors.add("$label: empty body")
                    return null
                }
                val parsed = JSONTokener(body).nextValue()
                if (isValidKickPayload(parsed)) {
                    parsed
                } else {
                    errors.add("$label: API error payload")
                    null
                }
            }
        } catch (e: Exception) {
            errors.add("$label: ${e.message ?: e.javaClass.simpleName}")
            null
        }
    }

    private fun getKickJson(
        targetUrl: String,
        onLog: ((String) -> Unit)? = null,
    ): Result<Pair<Any, Boolean>> {
        val errors = mutableListOf<String>()

        fetchJsonViaOkHttp(targetUrl, "direct", errors)?.let {
            return Result.success(it to false)
        }

        val encoded = encodeUriComponent(targetUrl)
        val proxies = listOf(
            "viddastrage" to "$VIDDASTRAGE_PROXY$encoded",
            "cors.lol" to "$CORS_LOL_PROXY$encoded",
        )
        for ((label, candidate) in proxies) {
            fetchJsonViaOkHttp(candidate, label, errors)?.let {
                onLog?.invoke("[extractor] Direct Kick API blocked; used fallback proxy ($label)")
                return Result.success(it to true)
            }
        }

        val summary = if (errors.isEmpty()) {
            "No response from Kick API ($targetUrl)"
        } else {
            errors.joinToString(" | ")
        }
        return Result.failure(IllegalStateException(summary))
    }

    private fun testM3u8Url(m3u8Url: String): Boolean {
        try {
            val req = Request.Builder()
                .url(m3u8Url)
                .header("Range", "bytes=0-511")
                .header("Origin", "https://kick.com")
                .header("Referer", "https://kick.com/")
                .build()
            sharedHttpClient.newCall(req).execute().use { resp ->
                if (resp.isSuccessful) {
                    val body = resp.body?.string().orEmpty()
                    if (body.contains("#EXTM3U")) return true
                }
            }
        } catch (_: Exception) {
        }

        return try {
            val proxied = "$VIDDASTRAGE_PROXY${encodeUriComponent(m3u8Url)}"
            val req = Request.Builder().url(proxied).head().build()
            sharedHttpClient.newCall(req).execute().use { it.isSuccessful }
        } catch (_: Exception) {
            false
        }
    }

    private fun getCachedPrefixes(onLog: (String) -> Unit): List<String> {
        cachedPrefixes?.let { return it }
        onLog("[extractor] Fetching CDN prefixes list from kickvod-extractor...")
        val res = getKickJson(PREFIXES_URL, onLog).getOrNull()?.first as? JSONArray ?: return emptyList()
        val list = buildList {
            for (i in 0 until res.length()) {
                val s = res.optString(i, "")
                if (s.isNotEmpty()) add(s)
            }
        }
        cachedPrefixes = list
        return list
    }

    private fun nonEmpty(obj: JSONObject?, key: String): String? {
        if (obj == null || !obj.has(key) || obj.isNull(key)) return null
        val raw = obj.opt(key)
        if (raw !is String) return null
        val s = raw.trim()
        return s.ifEmpty { null }
    }

    private fun formatKickDate(raw: String): String? {
        val s = raw.trim()
        if (s.length == 8 && s.all { it.isDigit() }) {
            return "${s.substring(0, 4)}-${s.substring(4, 6)}-${s.substring(6, 8)}"
        }
        if (s.length >= 10 && s[4] == '-' && s[7] == '-' &&
            s.substring(0, 4).all { it.isDigit() } &&
            s.substring(5, 7).all { it.isDigit() } &&
            s.substring(8, 10).all { it.isDigit() }
        ) {
            return s.substring(0, 10)
        }
        return null
    }

    private fun extractCategoryName(obj: JSONObject?): String? {
        if (obj == null) return null
        val cats = obj.optJSONArray("categories")
        if (cats != null && cats.length() > 0) {
            nonEmpty(cats.optJSONObject(0), "name")?.let { return it }
        }
        nonEmpty(obj.optJSONObject("category"), "name")?.let { return it }
        return nonEmpty(obj, "category")
    }

    private fun extractUrlsFromSrcset(raw: String?): List<String> {
        if (raw.isNullOrBlank()) return emptyList()
        return raw.split(',')
            .mapNotNull { entry ->
                val url = entry.trim().substringBefore(' ').trim()
                if (url.startsWith("http://") || url.startsWith("https://")) url else null
            }
    }

    internal fun collectThumbnailUrls(vararg objs: JSONObject?): List<String> {
        val out = LinkedHashSet<String>()
        fun addIfUrl(candidate: String?) {
            val t = candidate?.trim().orEmpty()
            if (t.startsWith("http://") || t.startsWith("https://")) {
                out.add(t)
            }
        }
        fun visit(obj: JSONObject?, depth: Int) {
            if (obj == null || depth > 2) return
            addIfUrl(nonEmpty(obj, "thumbnail_url"))
            addIfUrl(nonEmpty(obj, "thumb"))
            addIfUrl(nonEmpty(obj, "thumb_url"))
            val thumbObj = obj.optJSONObject("thumbnail")
            if (thumbObj != null) {
                addIfUrl(nonEmpty(thumbObj, "src"))
                addIfUrl(nonEmpty(thumbObj, "url"))
                extractUrlsFromSrcset(nonEmpty(thumbObj, "srcset")).forEach(::addIfUrl)
                extractUrlsFromSrcset(nonEmpty(thumbObj, "responsive")).forEach(::addIfUrl)
            } else {
                addIfUrl(nonEmpty(obj, "thumbnail"))
            }
            if (depth < 2) {
                visit(obj.optJSONObject("livestream"), depth + 1)
                visit(obj.optJSONObject("video"), depth + 1)
            }
        }
        for (o in objs) visit(o, 0)
        return out.toList()
    }

    private fun extractThumbnailUrl(obj: JSONObject?): String? =
        collectThumbnailUrls(obj).firstOrNull()

    internal fun extractDirectSourceUrl(vararg objs: JSONObject?): String? {
        fun findIn(obj: JSONObject?, depth: Int): String? {
            if (obj == null || depth > 2) return null
            for (key in listOf("source", "playback_url", "stream_url", "m3u8_url")) {
                val value = nonEmpty(obj, key)
                if (value != null && (value.startsWith("https://") || value.startsWith("http://"))) {
                    return value
                }
            }
            if (depth < 2) {
                findIn(obj.optJSONObject("video"), depth + 1)?.let { return it }
                findIn(obj.optJSONObject("livestream"), depth + 1)?.let { return it }
            }
            return null
        }
        for (o in objs) {
            findIn(o, 0)?.let { return it }
        }
        return null
    }

    private fun extractViews(obj: JSONObject?): Long? {
        if (obj == null) return null
        for (key in listOf("views", "view_count", "viewer_count")) {
            if (!obj.has(key) || obj.isNull(key)) continue
            val raw = obj.opt(key)
            val parsed = when (raw) {
                is Number -> raw.toLong()
                is String -> raw.trim().toLongOrNull()
                else -> null
            }
            if (parsed != null && parsed > 0L) return parsed
        }
        return null
    }

    internal fun extractThumbIds(thumb: String): Pair<String, String>? {
        val normalized = thumb
            .replace("\\/", "/")
            .replace("%2F", "/", ignoreCase = true)
        val marker = "video_thumbnails/"
        val idx = normalized.indexOf(marker)
        if (idx < 0) return null
        val rest = normalized.substring(idx + marker.length)
            .substringBefore('?')
            .substringBefore('#')
            .substringBefore(' ')
            .substringBefore(',')
            .substringBefore('"')
        val parts = rest.split('/')
        val session = parts.getOrNull(0)?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        val segment = parts.getOrNull(1)?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        return session to segment
    }

    private fun extractVideoArray(payload: Any?): JSONArray {
        return when (payload) {
            is JSONArray -> payload
            is JSONObject -> payload.optJSONArray("data")
                ?: payload.optJSONArray("videos")
                ?: payload.optJSONArray("previous_livestreams")
                ?: JSONArray()
            else -> JSONArray()
        }
    }

    private fun findMatchingVideoItem(videoItems: JSONArray, uuid: String): JSONObject? {
        val uuidTimeMs = uuidPrefixTimestampMs(uuid)
        var timeFallback: JSONObject? = null
        for (i in 0 until videoItems.length()) {
            val v = videoItems.optJSONObject(i) ?: continue
            val innerVid = v.optJSONObject("video")
            val idMatch = nonEmpty(v, "vod_id").equals(uuid, ignoreCase = true) ||
                nonEmpty(v, "uuid").equals(uuid, ignoreCase = true) ||
                nonEmpty(innerVid, "uuid").equals(uuid, ignoreCase = true) ||
                nonEmpty(innerVid, "vod_id").equals(uuid, ignoreCase = true)
            if (idMatch) return v

            if (timeFallback == null && uuidTimeMs > 0L) {
                val dateCandidates = listOfNotNull(
                    nonEmpty(innerVid, "created_at"),
                    nonEmpty(v, "created_at"),
                    nonEmpty(v, "start_time"),
                )
                for (dateStr in dateCandidates) {
                    val dt = parseKickUtc(dateStr)
                    if (dt != null && abs(dt.timestampMs - uuidTimeMs) < 30_000L) {
                        timeFallback = v
                        break
                    }
                }
            }
        }
        return timeFallback
    }

    private fun extractKickClip(
        userHint: String,
        clipId: String,
        onLog: (String) -> Unit,
    ): Result<ExtractedVodMeta> {
        onLog("[extractor] Fetching Kick clip metadata for '$clipId'...")
        val clipApi = "https://kick.com/api/v2/clips/$clipId"
        val (payload, viaProxy) = getKickJson(clipApi, onLog).getOrElse {
            return Result.failure(IllegalStateException("Could not extract Kick clip '$clipId': ${it.message}"))
        }
        val root = payload as? JSONObject
            ?: return Result.failure(IllegalStateException("Unexpected clip API response"))
        val clipObj = root.optJSONObject("clip") ?: root
        val streamUrl = nonEmpty(clipObj, "clip_url")
            ?: nonEmpty(clipObj, "video_url")
            ?: nonEmpty(clipObj, "source")
            ?: return Result.failure(IllegalStateException("Clip '$clipId' has no stream URL"))

        if (viaProxy && !isTrustedKickStreamUrl(streamUrl)) {
            onLog("[extractor error] Refused untrusted clip stream URL returned by fallback proxy.")
            return Result.failure(IllegalStateException("Refused untrusted clip stream URL from proxy"))
        }

        val chObj = clipObj.optJSONObject("channel")
        val channelSlug = nonEmpty(chObj, "username")
            ?: nonEmpty(chObj, "slug")
            ?: userHint.ifEmpty { "kick_clip" }
        val title = nonEmpty(clipObj, "title") ?: clipId
        val durSecs = clipObj.optDouble("duration", Double.NaN).takeIf { it.isFinite() && it > 0.0 }
        val durFmt = durSecs?.let { TimeUtils.formatSecsHms(it) } ?: "Clip"
        val publishedAt = (nonEmpty(clipObj, "created_at") ?: nonEmpty(clipObj, "started_at"))
            ?.let(::formatKickDate)

        return Result.success(
            ExtractedVodMeta(
                m3u8Url = streamUrl,
                channelSlug = channelSlug,
                sessionTitle = title,
                durationFormatted = durFmt,
                durationSecs = durSecs,
                sourceType = "Kick Clip API",
                thumbnailUrl = extractThumbnailUrl(clipObj),
                publishedAt = publishedAt,
                category = extractCategoryName(clipObj),
                views = extractViews(clipObj),
                isClip = true,
            )
        )
    }

    fun extractKickVod(
        rawUrl: String,
        onLog: (String) -> Unit = {},
    ): Result<ExtractedVodMeta> {
        val trimmed = rawUrl.trim()
        val (user, uuid) = when (val parsed = parseKickUrl(trimmed)) {
            is ParsedKickUrl.DirectMedia -> {
                val stem = parsed.url.substringAfterLast('/')
                    .substringBefore('?').substringBefore('#')
                    .removeSuffix(".m3u8").removeSuffix(".mp4")
                    .takeIf { it.isNotEmpty() && it != "master" && it != "playlist" }
                    ?: if (parsed.isMp4) "Kick_Clip" else "Kick_HLS_Stream"
                return Result.success(
                    ExtractedVodMeta(
                        m3u8Url = parsed.url,
                        channelSlug = "kick_stream",
                        sessionTitle = stem,
                        durationFormatted = if (parsed.isMp4) "Clip" else "Live/VOD",
                        durationSecs = null,
                        sourceType = if (parsed.isMp4) "Direct MP4 URL" else "Direct M3U8 URL",
                        isClip = parsed.isMp4,
                    )
                )
            }
            is ParsedKickUrl.Clip -> return extractKickClip(parsed.user, parsed.clipId, onLog)
            is ParsedKickUrl.Vod -> parsed.user to parsed.uuid
            ParsedKickUrl.Unknown -> {
                return Result.failure(
                    IllegalArgumentException("Invalid Kick VOD/Clip URL (expected https://kick.com/{channel}/videos/{uuid})")
                )
            }
        }

        val v1Url = "https://kick.com/api/v1/video/$uuid"
        var vodViaProxy = false
        var vodObj: JSONObject? = null
        getKickJson(v1Url, null).onSuccess { (v, usedProxy) ->
            if (v is JSONObject) {
                vodViaProxy = usedProxy
                vodObj = v
            }
        }

        var v2MatchedObj: JSONObject? = null
        var v1ChannelMatchedObj: JSONObject? = null
        var apiErr: String? = null

        val needChannelLookup = user.isNotEmpty() && (
            vodObj == null ||
                (extractDirectSourceUrl(vodObj) == null &&
                    collectThumbnailUrls(vodObj).none { extractThumbIds(it) != null })
            )

        if (needChannelLookup) {
            onLog("[extractor] Querying v2 channel videos for '$user' (UUIDv7 lookup)...")
            val v2Url = "https://kick.com/api/v2/channels/$user/videos"
            val v2Res = getKickJson(v2Url, onLog)
            if (v2Res.isSuccess) {
                val (payload, usedProxy) = v2Res.getOrThrow()
                vodViaProxy = vodViaProxy || usedProxy
                v2MatchedObj = findMatchingVideoItem(extractVideoArray(payload), uuid)
            } else {
                apiErr = v2Res.exceptionOrNull()?.message
            }

            fun resolveInnerV1(matched: JSONObject?) {
                if (matched == null || extractDirectSourceUrl(vodObj, matched) != null) return
                val innerVid = matched.optJSONObject("video")
                val candidateIds = LinkedHashSet<String>().apply {
                    nonEmpty(innerVid, "uuid")?.let(::add)
                    nonEmpty(matched, "vod_id")?.let(::add)
                    nonEmpty(matched, "uuid")?.let(::add)
                }
                candidateIds.remove(uuid)
                for (innerUuid in candidateIds) {
                    onLog("[extractor] Resolving inner VOD metadata via v1/video/$innerUuid...")
                    val innerRes = getKickJson("https://kick.com/api/v1/video/$innerUuid", onLog)
                    if (innerRes.isSuccess) {
                        val (v1Res, usedProxy) = innerRes.getOrThrow()
                        if (v1Res is JSONObject) {
                            vodViaProxy = vodViaProxy || usedProxy
                            vodObj = v1Res
                            break
                        }
                    }
                }
            }

            resolveInnerV1(v2MatchedObj)

            val needChannelFallback = (vodObj == null && v2MatchedObj == null) ||
                (extractDirectSourceUrl(vodObj, v2MatchedObj) == null &&
                    collectThumbnailUrls(vodObj, v2MatchedObj).none { extractThumbIds(it) != null })

            if (needChannelFallback) {
                onLog("[extractor] Checking v1 channel previous livestreams for '$user'...")
                val v1ChUrl = "https://kick.com/api/v1/channels/$user"
                getKickJson(v1ChUrl, onLog).onSuccess { (payload, usedProxy) ->
                    vodViaProxy = vodViaProxy || usedProxy
                    if (payload is JSONObject) {
                        val prev = payload.optJSONArray("previous_livestreams") ?: JSONArray()
                        v1ChannelMatchedObj = findMatchingVideoItem(prev, uuid)
                        resolveInnerV1(v1ChannelMatchedObj)
                    }
                }
            }
        }

        val vod = vodObj ?: v2MatchedObj ?: v1ChannelMatchedObj
            ?: return Result.failure(IllegalStateException(apiErr ?: "VOD not found in Kick database"))

        val ls = vod.optJSONObject("livestream") ?: v2MatchedObj ?: v1ChannelMatchedObj
        val channelSlug = nonEmpty(ls?.optJSONObject("channel"), "slug")
            ?: nonEmpty(vod.optJSONObject("channel"), "slug")
            ?: user.ifEmpty { "kick_vod" }

        val sessionTitle = nonEmpty(ls, "session_title")
            ?: nonEmpty(ls, "title")
            ?: nonEmpty(vod, "session_title")
            ?: nonEmpty(vod, "title")
            ?: nonEmpty(v2MatchedObj, "session_title")
            ?: nonEmpty(v2MatchedObj, "title")
            ?: nonEmpty(v1ChannelMatchedObj, "session_title")
            ?: nonEmpty(v1ChannelMatchedObj, "title")
            ?: nonEmpty(vod.optJSONObject("video"), "session_title")
            ?: nonEmpty(vod.optJSONObject("video"), "title")
            ?: "$channelSlug - $uuid"

        val durationRaw = ls?.optLong("duration", 0L)?.takeIf { it > 0L }
            ?: vod.optLong("duration", 0L).takeIf { it > 0L }
            ?: v2MatchedObj?.optLong("duration", 0L)
            ?: 0L
        val totalSecs = if (durationRaw > 100_000L) durationRaw / 1000L else durationRaw
        val durationFormatted = if (totalSecs > 0L) TimeUtils.formatSecsHms(totalSecs.toDouble()) else "Full VOD"
        val durationSecsOpt = if (totalSecs > 0L) totalSecs.toDouble() else null

        val allThumbUrls = collectThumbnailUrls(ls, vod, v2MatchedObj, v1ChannelMatchedObj)
        val thumbnailUrl = allThumbUrls.firstOrNull()

        val publishedAt = listOfNotNull(
            nonEmpty(ls, "start_time"),
            nonEmpty(ls, "created_at"),
            nonEmpty(vod, "start_time"),
            nonEmpty(vod, "created_at"),
            nonEmpty(v2MatchedObj, "start_time"),
            nonEmpty(v2MatchedObj, "created_at"),
            nonEmpty(v1ChannelMatchedObj, "start_time"),
            nonEmpty(v1ChannelMatchedObj, "created_at"),
        ).firstNotNullOfOrNull(::formatKickDate)

        val category = extractCategoryName(ls)
            ?: extractCategoryName(vod)
            ?: extractCategoryName(v2MatchedObj)
            ?: extractCategoryName(v1ChannelMatchedObj)

        val views = extractViews(vod)
            ?: extractViews(ls)
            ?: extractViews(v2MatchedObj)
            ?: extractViews(v1ChannelMatchedObj)

        val directSource = extractDirectSourceUrl(vod, ls, v2MatchedObj, v1ChannelMatchedObj)
        if (directSource != null) {
            if (vodViaProxy && !isTrustedKickStreamUrl(directSource)) {
                onLog("[extractor error] Refused untrusted stream URL returned by fallback proxy.")
            } else {
                return Result.success(
                    ExtractedVodMeta(
                        m3u8Url = directSource,
                        channelSlug = channelSlug,
                        sessionTitle = sessionTitle,
                        durationFormatted = durationFormatted,
                        durationSecs = durationSecsOpt,
                        sourceType = "Source URL from API",
                        thumbnailUrl = thumbnailUrl,
                        publishedAt = publishedAt,
                        category = category,
                        views = views,
                        isClip = false,
                    )
                )
            }
        }

        val innerVideo = vod.optJSONObject("video") ?: v2MatchedObj?.optJSONObject("video")
        if (vod.optBoolean("is_pruned", false) || innerVideo?.optBoolean("is_pruned", false) == true) {
            return Result.failure(IllegalStateException("This Kick VOD has been pruned or removed by Kick"))
        }

        // Reconstruct AWS IVS stream path from thumbnail & UTC timestamp when API omits source
        val thumbIds = allThumbUrls.firstNotNullOfOrNull(::extractThumbIds)
        if (thumbIds == null) {
            val diagThumb = thumbnailUrl?.take(120) ?: "none"
            onLog("[extractor] No direct 'source' URL in Kick API; thumbnail='$diagThumb' has no video_thumbnails ID.")
            return Result.failure(
                IllegalStateException(
                    "Kick API returned no stream source URL and thumbnail has no video_thumbnails ID (VOD may be processing, private/restricted, or use a custom thumbnail)"
                )
            )
        }
        val (session, segment) = thumbIds

        val candidatePaths = LinkedHashSet<String>()
        for (rawTs in listOfNotNull(
            nonEmpty(ls, "start_time"),
            nonEmpty(ls, "created_at"),
            nonEmpty(vod, "start_time"),
            nonEmpty(vod, "created_at"),
            nonEmpty(v2MatchedObj, "start_time"),
            nonEmpty(v2MatchedObj, "created_at"),
            nonEmpty(v1ChannelMatchedObj, "start_time"),
            nonEmpty(v1ChannelMatchedObj, "created_at"),
        )) {
            val dt = parseKickUtc(rawTs) ?: continue
            candidatePaths.add("ivs/v1/$AWS_ID/$session/${dt.ivsTimePath()}/$segment/media/hls/master.m3u8")
        }

        if (candidatePaths.isEmpty()) {
            return Result.failure(IllegalStateException("Could not parse VOD creation timestamp"))
        }

        onLog("[extractor] Testing direct AWS IVS stream URL...")
        for (ivsPath in candidatePaths) {
            val directUrl = "https://stream.kick.com/$ivsPath"
            if (testM3u8Url(directUrl)) {
                return Result.success(
                    ExtractedVodMeta(
                        m3u8Url = directUrl,
                        channelSlug = channelSlug,
                        sessionTitle = sessionTitle,
                        durationFormatted = durationFormatted,
                        durationSecs = durationSecsOpt,
                        sourceType = "Direct URL (no prefix)",
                        thumbnailUrl = thumbnailUrl,
                        publishedAt = publishedAt,
                        category = category,
                        views = views,
                        isClip = false,
                    )
                )
            }
        }

        val prefixes = getCachedPrefixes(onLog)
        for (prefix in prefixes) {
            for (ivsPath in candidatePaths) {
                val candidateUrl = if (prefix.isEmpty()) {
                    "https://stream.kick.com/$ivsPath"
                } else {
                    "https://stream.kick.com/$prefix/$ivsPath"
                }
                if (testM3u8Url(candidateUrl)) {
                    return Result.success(
                        ExtractedVodMeta(
                            m3u8Url = candidateUrl,
                            channelSlug = channelSlug,
                            sessionTitle = sessionTitle,
                            durationFormatted = durationFormatted,
                            durationSecs = durationSecsOpt,
                            sourceType = "Found with prefix: $prefix",
                            thumbnailUrl = thumbnailUrl,
                            publishedAt = publishedAt,
                            category = category,
                            views = views,
                            isClip = false,
                        )
                    )
                }
            }
        }

        return Result.failure(IllegalStateException("No working M3U8 URL found with available prefixes"))
    }
}
