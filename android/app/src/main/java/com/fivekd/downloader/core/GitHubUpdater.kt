package com.fivekd.downloader.core

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.Settings
import androidx.core.content.FileProvider
import com.fivekd.downloader.BuildConfig
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.security.MessageDigest
import java.util.Locale
import java.util.concurrent.TimeUnit

object GitHubUpdater {

    fun parseVersionNumbers(tag: String): List<Int> {
        val trimmed = tag.trim().trimStart('v', 'V').trimEnd('v', 'V')
        if (trimmed.isEmpty()) return emptyList()
        return trimmed.split('.', '-', '_').mapNotNull { part ->
            val digits = part.takeWhile { it.isDigit() }
            if (digits.isEmpty()) null else digits.toIntOrNull()
        }
    }

    fun isNewerVersion(latest: String, current: String): Boolean {
        val a = parseVersionNumbers(latest)
        val b = parseVersionNumbers(current)
        if (a.isEmpty() || b.isEmpty()) return false
        val len = maxOf(a.size, b.size)
        for (i in 0 until len) {
            val av = a.getOrElse(i) { 0 }
            val bv = b.getOrElse(i) { 0 }
            if (av != bv) return av > bv
        }
        return false
    }

    fun isAllowedGitHubDownloadUrl(url: String): Boolean =
        url.startsWith("https://github.com/") ||
            url.startsWith("https://objects.githubusercontent.com/") ||
            url.startsWith("https://release-assets.githubusercontent.com/")

    fun isValidSha256Hex(s: String): Boolean {
        val t = s.trim()
        return t.length == 64 && t.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }
    }

    private fun constantTimeEqHex(a: String, b: String): Boolean {
        if (a.length != b.length) return false
        var diff = 0
        for (i in a.indices) {
            diff = diff or (a[i].lowercaseChar().code xor b[i].lowercaseChar().code)
        }
        return diff == 0
    }

    fun parseSha256Manifest(manifestText: String, assetName: String): String? {
        val target = assetName.trim()
        for (rawLine in manifestText.lineSequence()) {
            val line = rawLine.trim()
            if (line.isEmpty() || line.startsWith("#")) continue
            val parts = line.split(Regex("\\s+"))
            if (parts.size < 2) continue
            val hash = parts[0]
            if (!isValidSha256Hex(hash)) continue
            val cleaned = parts[1]
                .removePrefix("*")
                .removePrefix("./")
                .substringAfterLast('/')
                .substringAfterLast('\\')
            if (cleaned.equals(target, ignoreCase = true)) {
                return hash.lowercase(Locale.US)
            }
        }
        return null
    }

    private fun parseAssetDigest(asset: JSONObject): String? {
        val raw = asset.optString("digest", "").trim()
        val hex = when {
            raw.startsWith("sha256:", ignoreCase = true) -> raw.substring(7)
            else -> return null
        }
        return if (isValidSha256Hex(hex)) hex.lowercase(Locale.US) else null
    }

    private fun fetchManifestSha256(
        ua: String,
        assets: JSONArray,
        assetName: String,
    ): Result<String?> {
        val perAssetSha = "$assetName.sha256"
        var manifestAsset: JSONObject? = null
        for (i in 0 until assets.length()) {
            val a = assets.optJSONObject(i) ?: continue
            val n = a.optString("name", "").trim()
            if (n.equals("SHA256SUMS.txt", ignoreCase = true) ||
                n.equals("SHA256SUMS", ignoreCase = true) ||
                n.equals(perAssetSha, ignoreCase = true)
            ) {
                manifestAsset = a
                break
            }
        }
        if (manifestAsset == null) return Result.success(null)

        val manifestUrl = manifestAsset.optString("browser_download_url", "").trim()
        if (manifestUrl.isEmpty()) {
            return Result.failure(IllegalStateException("Checksum manifest asset is missing download URL"))
        }
        if (!isAllowedGitHubDownloadUrl(manifestUrl)) {
            return Result.failure(IllegalStateException("Refused untrusted checksum manifest URL"))
        }

        return try {
            val req = Request.Builder().url(manifestUrl).header("User-Agent", ua).build()
            KickExtractor.sharedHttpClient.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) {
                    return Result.failure(IllegalStateException("Failed downloading SHA256SUMS manifest: HTTP ${resp.code}"))
                }
                val text = resp.body?.string().orEmpty()
                Result.success(parseSha256Manifest(text, assetName))
            }
        } catch (e: Exception) {
            Result.failure(IllegalStateException("Failed downloading SHA256SUMS manifest: ${e.message}"))
        }
    }

    fun checkLatestRelease(
        repo: String,
        currentVersion: String = BuildConfig.APP_VERSION_TAG,
        expectedAssetName: String = BuildConfig.APK_ASSET_NAME,
    ): Result<UpdateReleaseInfo?> {
        val cleanRepo = repo.trim().trim('/')
        if (cleanRepo.isEmpty() || !cleanRepo.contains('/')) {
            return Result.failure(
                IllegalStateException("GitHub repository is not configured (set owner/repo in About tab).")
            )
        }

        val ua = "5KD-Android-Updater/$currentVersion"
        val releaseObj = try {
            val latestReq = Request.Builder()
                .url("https://api.github.com/repos/$cleanRepo/releases/latest")
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", ua)
                .build()
            KickExtractor.sharedHttpClient.newCall(latestReq).execute().use { resp ->
                when {
                    resp.isSuccessful -> JSONObject(resp.body?.string().orEmpty())
                    resp.code == 404 -> {
                        val listReq = Request.Builder()
                            .url("https://api.github.com/repos/$cleanRepo/releases?per_page=1")
                            .header("Accept", "application/vnd.github+json")
                            .header("User-Agent", ua)
                            .build()
                        KickExtractor.sharedHttpClient.newCall(listReq).execute().use { listResp ->
                            if (!listResp.isSuccessful) {
                                return Result.failure(IllegalStateException("GitHub API returned HTTP ${listResp.code}"))
                            }
                            val arr = JSONArray(listResp.body?.string().orEmpty())
                            if (arr.length() == 0) {
                                return Result.failure(IllegalStateException("No GitHub releases found for this repository"))
                            }
                            arr.getJSONObject(0)
                        }
                    }
                    else -> return Result.failure(IllegalStateException("GitHub API returned HTTP ${resp.code}"))
                }
            }
        } catch (e: Exception) {
            return Result.failure(IllegalStateException("Network error checking GitHub: ${e.message}"))
        }

        val tagName = releaseObj.optString("tag_name", "").trim()
        if (tagName.isEmpty()) {
            return Result.failure(IllegalStateException("GitHub release missing tag_name"))
        }
        if (!isNewerVersion(tagName, currentVersion)) {
            return Result.success(null)
        }

        val assets = releaseObj.optJSONArray("assets")
            ?: return Result.failure(IllegalStateException("Release $tagName has no downloadable assets"))

        var matchedAsset: JSONObject? = null
        for (i in 0 until assets.length()) {
            val a = assets.optJSONObject(i) ?: continue
            val n = a.optString("name", "").trim()
            if (n.equals(expectedAssetName, ignoreCase = true)) {
                matchedAsset = a
                break
            }
        }
        if (matchedAsset == null) {
            return Result.failure(
                IllegalStateException("Release $tagName does not contain '$expectedAssetName'")
            )
        }

        val assetName = matchedAsset.optString("name", expectedAssetName).trim()
        val downloadUrl = matchedAsset.optString("browser_download_url", "").trim()
        if (!isAllowedGitHubDownloadUrl(downloadUrl)) {
            return Result.failure(IllegalStateException("Refused untrusted update download URL"))
        }

        val apiDigest = parseAssetDigest(matchedAsset)
        val manifestDigest = fetchManifestSha256(ua, assets, assetName).getOrElse {
            return Result.failure(it)
        }

        val expectedSha256 = when {
            manifestDigest != null && apiDigest != null -> {
                if (!constantTimeEqHex(manifestDigest, apiDigest)) {
                    return Result.failure(
                        IllegalStateException("Release $tagName checksum mismatch between SHA256SUMS.txt and asset digest; refusing update.")
                    )
                }
                manifestDigest
            }
            manifestDigest != null -> manifestDigest
            apiDigest != null -> apiDigest
            else -> return Result.failure(
                IllegalStateException("Release $tagName is missing a SHA-256 checksum for '$assetName'; refusing unverified update.")
            )
        }

        val assetSize = matchedAsset.optLong("size", 0L)
        val notes = releaseObj.optString("body", "")
            .lineSequence()
            .take(6)
            .joinToString("\n")
            .trim()

        return Result.success(
            UpdateReleaseInfo(
                tagName = tagName,
                assetName = assetName,
                downloadUrl = downloadUrl,
                expectedSha256 = expectedSha256,
                assetSize = assetSize,
                releaseNotes = notes,
            )
        )
    }

    fun downloadVerifiedApk(
        context: Context,
        info: UpdateReleaseInfo,
        onProgress: (downloaded: Long, total: Long) -> Unit,
    ): Result<File> {
        if (!isAllowedGitHubDownloadUrl(info.downloadUrl)) {
            return Result.failure(IllegalStateException("Refused untrusted download URL"))
        }
        if (!isValidSha256Hex(info.expectedSha256)) {
            return Result.failure(IllegalStateException("Refused update with malformed SHA-256 checksum"))
        }

        val updatesDir = File(context.cacheDir, "updates").apply { mkdirs() }
        updatesDir.listFiles()?.forEach { it.delete() }

        val safeName = KickExtractor.sanitizeFilename(info.assetName.removeSuffix(".apk"), "5KD-update") + ".apk"
        val partFile = File(updatesDir, "$safeName.part")
        val finalFile = File(updatesDir, safeName)

        val dlClient = OkHttpClient.Builder()
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(180, TimeUnit.SECONDS)
            .followRedirects(false)
            .followSslRedirects(false)
            .build()

        return try {
            var currentUrl = info.downloadUrl
            var redirects = 0
            var response = dlClient.newCall(
                Request.Builder()
                    .url(currentUrl)
                    .header("User-Agent", "5KD-Android-Updater/${BuildConfig.APP_VERSION_TAG}")
                    .header("Accept", "application/octet-stream")
                    .build()
            ).execute()

            while (response.isRedirect && redirects < 10) {
                val loc = response.header("Location")?.trim().orEmpty()
                response.close()
                if (!isAllowedGitHubDownloadUrl(loc)) {
                    return Result.failure(IllegalStateException("Refused redirect to untrusted host during APK download"))
                }
                currentUrl = loc
                redirects++
                response = dlClient.newCall(
                    Request.Builder()
                        .url(currentUrl)
                        .header("User-Agent", "5KD-Android-Updater/${BuildConfig.APP_VERSION_TAG}")
                        .header("Accept", "application/octet-stream")
                        .build()
                ).execute()
            }

            response.use { resp ->
                if (!resp.isSuccessful) {
                    return Result.failure(IllegalStateException("APK download failed with HTTP ${resp.code}"))
                }
                val body = resp.body ?: return Result.failure(IllegalStateException("Empty APK response body"))
                val total = body.contentLength().takeIf { it > 0L } ?: info.assetSize
                val digest = MessageDigest.getInstance("SHA-256")
                var downloaded = 0L
                var lastEmit = 0L

                body.byteStream().use { input ->
                    FileOutputStream(partFile).use { output ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n <= 0) break
                            digest.update(buf, 0, n)
                            output.write(buf, 0, n)
                            downloaded += n.toLong()
                            val now = System.currentTimeMillis()
                            if (now - lastEmit >= 80L || (total > 0L && downloaded >= total)) {
                                lastEmit = now
                                onProgress(downloaded, total)
                            }
                        }
                    }
                }

                val actualSha = digest.digest().joinToString("") { "%02x".format(it) }
                if (!constantTimeEqHex(actualSha, info.expectedSha256)) {
                    partFile.delete()
                    return Result.failure(
                        IllegalStateException("APK SHA-256 mismatch: expected ${info.expectedSha256}, got $actualSha")
                    )
                }

                if (!partFile.renameTo(finalFile)) {
                    partFile.copyTo(finalFile, overwrite = true)
                    partFile.delete()
                }
                Result.success(finalFile)
            }
        } catch (e: Exception) {
            partFile.delete()
            Result.failure(e)
        }
    }

    @Suppress("DEPRECATION")
    private fun extractCertSha256Set(pkgInfo: PackageInfo?): Set<String> {
        if (pkgInfo == null) return emptySet()
        val sigs = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val signingInfo = pkgInfo.signingInfo ?: return emptySet()
            if (signingInfo.hasMultipleSigners()) {
                signingInfo.apkContentsSigners
            } else {
                signingInfo.signingCertificateHistory
            }
        } else {
            pkgInfo.signatures
        } ?: return emptySet()

        val md = MessageDigest.getInstance("SHA-256")
        return sigs.map { sig ->
            md.reset()
            md.digest(sig.toByteArray()).joinToString("") { "%02x".format(it) }
        }.toSet()
    }

    @Suppress("DEPRECATION")
    private fun hasMatchingSigningCert(context: Context, apkFile: File): Boolean? {
        return try {
            val pm = context.packageManager
            val installedInfo: PackageInfo = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.getPackageInfo(
                    context.packageName,
                    PackageManager.PackageInfoFlags.of(PackageManager.GET_SIGNING_CERTIFICATES.toLong()),
                )
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                pm.getPackageInfo(context.packageName, PackageManager.GET_SIGNING_CERTIFICATES)
            } else {
                pm.getPackageInfo(context.packageName, PackageManager.GET_SIGNATURES)
            }

            val archiveInfo: PackageInfo? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.getPackageArchiveInfo(
                    apkFile.absolutePath,
                    PackageManager.PackageInfoFlags.of(PackageManager.GET_SIGNING_CERTIFICATES.toLong()),
                )
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                pm.getPackageArchiveInfo(apkFile.absolutePath, PackageManager.GET_SIGNING_CERTIFICATES)
            } else {
                pm.getPackageArchiveInfo(apkFile.absolutePath, PackageManager.GET_SIGNATURES)
            }

            if (archiveInfo == null) return null
            if (archiveInfo.packageName != context.packageName) return false

            val installedCerts = extractCertSha256Set(installedInfo)
            val archiveCerts = extractCertSha256Set(archiveInfo)
            if (installedCerts.isEmpty() || archiveCerts.isEmpty()) return null
            installedCerts.intersect(archiveCerts).isNotEmpty()
        } catch (_: Exception) {
            null
        }
    }

    private fun exportApkToDownloads(context: Context, apkFile: File, tagName: String?): String? {
        val cleanTag = tagName?.trim()?.takeIf { it.isNotEmpty() }
            ?.let { KickExtractor.sanitizeFilename(it, "update") }
        val displayName = if (cleanTag != null) "5KD-$cleanTag.apk" else "5KD-update.apk"

        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, displayName)
                    put(MediaStore.Downloads.MIME_TYPE, "application/vnd.android.package-archive")
                    put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val resolver = context.contentResolver
                val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return null
                try {
                    resolver.openOutputStream(uri)?.use { out ->
                        FileInputStream(apkFile).use { input -> input.copyTo(out) }
                    } ?: return null
                    values.clear()
                    values.put(MediaStore.Downloads.IS_PENDING, 0)
                    resolver.update(uri, values, null, null)
                    "Downloads/$displayName"
                } catch (e: Exception) {
                    resolver.delete(uri, null, null)
                    null
                }
            } else {
                @Suppress("DEPRECATION")
                val dlDir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
                if (!dlDir.exists()) dlDir.mkdirs()
                val dest = File(dlDir, displayName)
                apkFile.copyTo(dest, overwrite = true)
                "Downloads/$displayName"
            }
        } catch (_: Exception) {
            null
        }
    }

    fun launchApkInstaller(context: Context, apkFile: File, tagName: String? = null): Result<Unit> {
        return try {
            val certsMatch = hasMatchingSigningCert(context, apkFile)
            if (certsMatch == false) {
                val savedPath = exportApkToDownloads(context, apkFile, tagName)
                val msg = if (savedPath != null) {
                    "New APK uses a different signing key, so Android blocks direct upgrade. Saved verified APK to $savedPath — uninstall 5KD first, then install it from Files."
                } else {
                    "New APK uses a different signing key, so Android blocks direct upgrade. Uninstall 5KD first and install the release APK from GitHub."
                }
                return Result.failure(IllegalStateException(msg))
            }

            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
                !context.packageManager.canRequestPackageInstalls()
            ) {
                val settingsIntent = Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:${context.packageName}"),
                ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                context.startActivity(settingsIntent)
                return Result.failure(
                    IllegalStateException("Allow 'Install unknown apps' for 5KD in Settings, then tap Install APK again.")
                )
            }
            val apkUri = FileProvider.getUriForFile(
                context,
                "${context.packageName}.fileprovider",
                apkFile,
            )
            val installIntent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(apkUri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            context.startActivity(installIntent)
            Result.success(Unit)
        } catch (e: Exception) {
            Result.failure(e)
        }
    }
}
