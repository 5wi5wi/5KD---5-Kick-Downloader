package com.fivekd.app

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.webkit.CookieManager
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import org.json.JSONTokener
import java.io.ByteArrayInputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

interface DownloadCallback {
    fun onProgress(id: Long, progress: Float, statusText: String)
    fun onLog(line: String)
    fun onFinished(id: Long, success: Boolean, message: String, filePath: String)
}

object RustBridge {
    init {
        System.loadLibrary("five_kd")
    }

    private const val CHROME_UA =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"

    @Volatile
    private var appContext: Context? = null

    @Volatile
    private var browserUa: String = CHROME_UA

    private val okHttpClient: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .connectTimeout(12, TimeUnit.SECONDS)
            .readTimeout(12, TimeUnit.SECONDS)
            .followRedirects(true)
            .build()
    }

    fun init(context: Context) {
        val app = context.applicationContext
        appContext = app
        try {
            browserUa = WebSettings.getDefaultUserAgent(app)
        } catch (_: Throwable) {
        }
    }

    /**
     * Fetches text/JSON from Kick API or HLS playlist using Android's BoringSSL/HTTP2 (OkHttp)
     * first, falling back to Chromium WebView if Cloudflare blocks non-browser TLS/headers.
     */
    @JvmStatic
    fun httpGetText(url: String): String? {
        val cookieHeader = try {
            CookieManager.getInstance().getCookie(url)
        } catch (_: Throwable) {
            null
        }

        val reqBuilder = Request.Builder()
            .url(url)
            .header("User-Agent", browserUa)
            .header("Accept", "application/json, text/plain, */*")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Origin", "https://kick.com")
            .header("Referer", "https://kick.com/")
        if (!cookieHeader.isNullOrBlank()) {
            reqBuilder.header("Cookie", cookieHeader)
        }

        try {
            okHttpClient.newCall(reqBuilder.build()).execute().use { resp ->
                if (resp.isSuccessful) {
                    val body = resp.body?.string()?.trim()
                    if (!body.isNullOrEmpty()) {
                        return body
                    }
                }
            }
        } catch (_: Exception) {
        }

        val ctx = appContext ?: return null
        if (url.startsWith("https://kick.com/", ignoreCase = true)) {
            return fetchViaWebView(ctx, url)
        }
        return null
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun fetchViaWebView(context: Context, url: String): String? {
        val mainHandler = Handler(Looper.getMainLooper())
        val resultRef = AtomicReference<String?>(null)
        val latch = CountDownLatch(1)

        mainHandler.post {
            var webView: WebView? = null
            var finished = false
            var timeout: Runnable? = null

            fun complete(value: String?) {
                if (finished) return
                finished = true
                timeout?.let { mainHandler.removeCallbacks(it) }
                resultRef.set(value)
                try {
                    CookieManager.getInstance().flush()
                } catch (_: Throwable) {
                }
                try {
                    webView?.stopLoading()
                    webView?.destroy()
                } catch (_: Throwable) {
                }
                latch.countDown()
            }

            try {
                val wv = WebView(context)
                webView = wv
                CookieManager.getInstance().setAcceptCookie(true)
                CookieManager.getInstance().setAcceptThirdPartyCookies(wv, true)
                wv.settings.javaScriptEnabled = true
                wv.settings.domStorageEnabled = true

                var attempts = 0
                fun pollDom() {
                    if (finished) return
                    attempts++
                    wv.evaluateJavascript("(function(){return document.body ? document.body.innerText : '';})()") { raw ->
                        if (finished) return@evaluateJavascript
                        val text = try {
                            if (raw != null && raw != "null") {
                                JSONTokener(raw).nextValue()?.toString()?.trim() ?: ""
                            } else {
                                ""
                            }
                        } catch (_: Throwable) {
                            ""
                        }
                        val lower = text.lowercase()
                        if (lower.contains("verify you are human") || lower.contains("cf-turnstile")) {
                            complete(null)
                            return@evaluateJavascript
                        }
                        if (text.startsWith("{") || text.startsWith("[") || text.contains("#EXTM3U")) {
                            complete(text)
                            return@evaluateJavascript
                        }
                        if (attempts < 28) {
                            mainHandler.postDelayed({ pollDom() }, 300)
                        } else {
                            complete(null)
                        }
                    }
                }

                wv.webViewClient = object : WebViewClient() {
                    override fun onPageFinished(view: WebView?, pageUrl: String?) {
                        if (!finished && attempts == 0) {
                            pollDom()
                        }
                    }
                }

                val timeoutRunnable = Runnable { complete(null) }
                timeout = timeoutRunnable
                mainHandler.postDelayed(timeoutRunnable, 10_000)
                wv.loadUrl(
                    url,
                    mapOf(
                        "Accept" to "application/json, text/plain, */*",
                        "Referer" to "https://kick.com/"
                    )
                )
            } catch (_: Throwable) {
                complete(null)
            }
        }

        try {
            latch.await(11, TimeUnit.SECONDS)
        } catch (_: InterruptedException) {
        }
        return resultRef.get()
    }

    /**
     * Loads a Kick VOD page in an offscreen WebView and intercepts `/api/v1/stream/vod_session`
     * (or `master.m3u8`) to extract the signed HLS `manifestUrl`.
     */
    @JvmStatic
    @SuppressLint("SetJavaScriptEnabled")
    fun extractVodManifest(pageUrl: String): String? {
        if (!pageUrl.startsWith("https://kick.com/", ignoreCase = true)) return null
        val ctx = appContext ?: return null
        val mainHandler = Handler(Looper.getMainLooper())
        val resultRef = AtomicReference<String?>(null)
        val latch = CountDownLatch(1)

        mainHandler.post {
            var webView: WebView? = null
            val finished = AtomicBoolean(false)
            var timeout: Runnable? = null

            fun complete(value: String?) {
                if (!finished.compareAndSet(false, true)) return
                timeout?.let { mainHandler.removeCallbacks(it) }
                resultRef.set(value)
                try {
                    CookieManager.getInstance().flush()
                } catch (_: Throwable) {
                }
                try {
                    webView?.stopLoading()
                    webView?.destroy()
                } catch (_: Throwable) {
                }
                latch.countDown()
            }

            try {
                val wv = WebView(ctx)
                webView = wv
                CookieManager.getInstance().setAcceptCookie(true)
                CookieManager.getInstance().setAcceptThirdPartyCookies(wv, true)
                wv.settings.javaScriptEnabled = true
                wv.settings.domStorageEnabled = true
                wv.settings.mediaPlaybackRequiresUserGesture = true

                wv.webViewClient = object : WebViewClient() {
                    override fun shouldInterceptRequest(
                        view: WebView?,
                        request: WebResourceRequest?
                    ): WebResourceResponse? {
                        val reqUrl = request?.url?.toString() ?: return null
                        if (finished.get()) return null

                        if (reqUrl.contains("/api/v1/stream/vod_session")) {
                            try {
                                val rb = Request.Builder().url(reqUrl)
                                request.requestHeaders?.forEach { (k, v) ->
                                    if (!k.equals("Accept-Encoding", ignoreCase = true)) {
                                        rb.header(k, v)
                                    }
                                }
                                val cookies = CookieManager.getInstance().getCookie(reqUrl)
                                if (!cookies.isNullOrBlank()) {
                                    rb.header("Cookie", cookies)
                                }
                                okHttpClient.newCall(rb.build()).execute().use { resp ->
                                    val body = resp.body?.string() ?: ""
                                    if (resp.isSuccessful && body.isNotEmpty()) {
                                        val obj = JSONObject(body)
                                        val manifest = obj.optString("manifestUrl", "")
                                            .ifBlank { obj.optJSONObject("data")?.optString("manifestUrl", "") ?: "" }
                                        if (manifest.startsWith("http")) {
                                            mainHandler.post { complete(manifest) }
                                        }
                                        return WebResourceResponse(
                                            "application/json",
                                            "utf-8",
                                            ByteArrayInputStream(body.toByteArray(Charsets.UTF_8))
                                        )
                                    }
                                }
                            } catch (_: Throwable) {
                            }
                        } else if (reqUrl.contains("master.m3u8")) {
                            mainHandler.post { complete(reqUrl) }
                        }
                        return null
                    }
                }

                val timeoutRunnable = Runnable { complete(null) }
                timeout = timeoutRunnable
                mainHandler.postDelayed(timeoutRunnable, 15_000)
                wv.loadUrl(pageUrl)
            } catch (_: Throwable) {
                complete(null)
            }
        }

        try {
            latch.await(16, TimeUnit.SECONDS)
        } catch (_: InterruptedException) {
        }
        return resultRef.get()
    }

    @JvmStatic
    external fun getAppVersion(): String

    @JvmStatic
    external fun getGithubRepo(): String

    data class ReleaseUpdateInfo(
        val tagName: String,
        val htmlUrl: String,
        val assetName: String?,
        val assetDownloadUrl: String?,
        val assetSize: Long,
        val releaseNotes: String
    )

    fun fetchLatestGithubRelease(repo: String, currentVersion: String): Result<ReleaseUpdateInfo?> {
        val cleanRepo = repo.trim().trim('/')
        if (cleanRepo.isEmpty() || !cleanRepo.contains('/')) {
            return Result.failure(IllegalArgumentException("GitHub repository is not configured."))
        }
        val apiUrl = "https://api.github.com/repos/$cleanRepo/releases/latest"
        return try {
            val req = Request.Builder()
                .url(apiUrl)
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "5KD-Android/$currentVersion")
                .build()
            okHttpClient.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) {
                    return Result.failure(IllegalStateException("GitHub returned HTTP ${resp.code}"))
                }
                val body = resp.body?.string().orEmpty()
                if (body.isBlank()) {
                    return Result.failure(IllegalStateException("Empty response from GitHub"))
                }
                val obj = JSONObject(body)
                val tag = obj.optString("tag_name", "").trim()
                if (tag.isEmpty()) return Result.success(null)
                if (!isNewerVersion(tag, currentVersion)) {
                    return Result.success(null)
                }
                val htmlUrl = obj.optString("html_url", "https://github.com/$cleanRepo/releases/latest")
                val notes = obj.optString("body", "").trim()
                var apkName: String? = null
                var apkUrl: String? = null
                var apkSize = 0L
                val assets = obj.optJSONArray("assets")
                if (assets != null) {
                    for (i in 0 until assets.length()) {
                        val a = assets.optJSONObject(i) ?: continue
                        val name = a.optString("name", "")
                        if (name.endsWith(".apk", ignoreCase = true)) {
                            apkName = name
                            apkUrl = a.optString("browser_download_url", "").ifBlank { null }
                            apkSize = a.optLong("size", 0L)
                            break
                        }
                    }
                }
                Result.success(
                    ReleaseUpdateInfo(
                        tagName = tag,
                        htmlUrl = htmlUrl,
                        assetName = apkName,
                        assetDownloadUrl = apkUrl,
                        assetSize = apkSize,
                        releaseNotes = notes
                    )
                )
            }
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    @JvmStatic
    external fun extractVodInfo(url: String): String

    @JvmStatic
    external fun startDownload(
        id: Long,
        streamUrl: String,
        resolution: String,
        startSecs: Double,
        endSecs: Double,
        outputPath: String,
        callback: DownloadCallback
    ): Boolean

    @JvmStatic
    external fun pauseDownload(id: Long)

    @JvmStatic
    external fun resumeDownload(id: Long)

    @JvmStatic
    external fun cancelDownload(id: Long)
}

/**
 * Mirrors Rust's `updater::is_newer_version`: a leading or trailing `v` is ignored, numeric
 * components compare left to right, and a prerelease (`-beta`, `-rc`) sorts older than the
 * matching stable release. Kept top-level so unit tests never load the native library.
 */
internal fun isNewerVersion(remoteTag: String, localVersion: String): Boolean {
    val (remoteNums, remotePre) = splitVersionTag(remoteTag)
    val (localNums, localPre) = splitVersionTag(localVersion)
    val maxLen = maxOf(remoteNums.size, localNums.size)
    for (i in 0 until maxLen) {
        val r = remoteNums.getOrElse(i) { 0 }
        val l = localNums.getOrElse(i) { 0 }
        if (r != l) return r > l
    }
    return when {
        remotePre == null && localPre == null -> false
        remotePre == null -> true
        localPre == null -> false
        else -> comparePrerelease(remotePre, localPre) > 0
    }
}

/** Splits `v2.0.0-beta.1` into `[2, 0, 0]` and `beta.1`; the suffix is never numeric input. */
private fun splitVersionTag(tag: String): Pair<List<Int>, String?> {
    val trimmed = tag.trim().trimStart('v', 'V').trimEnd('v', 'V')
    val sep = trimmed.indexOfFirst { it == '-' || it == '+' }
    val core = if (sep >= 0) trimmed.substring(0, sep) else trimmed
    val pre = if (sep >= 0) trimmed.substring(sep + 1).ifEmpty { null } else null
    return core.split('.').map { it.toIntOrNull() ?: 0 } to pre
}

/** Semver prerelease ordering: numeric identifiers numerically, others lexically, shorter first. */
private fun comparePrerelease(a: String, b: String): Int {
    val aParts = a.split('.', '-', '_').filter { it.isNotEmpty() }
    val bParts = b.split('.', '-', '_').filter { it.isNotEmpty() }
    for (i in 0 until maxOf(aParts.size, bParts.size)) {
        val x = aParts.getOrNull(i) ?: return -1
        val y = bParts.getOrNull(i) ?: return 1
        val nx = x.toLongOrNull()
        val ny = y.toLongOrNull()
        val cmp = if (nx != null && ny != null) nx.compareTo(ny) else x.compareTo(y)
        if (cmp != 0) return cmp
    }
    return 0
}
