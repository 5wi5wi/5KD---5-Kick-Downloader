package com.fivekd.downloader.core

import java.util.Locale
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToLong

object TimeUtils {

    fun parseHmsToSecs(raw: String): Double? {
        val s = raw.trim()
        if (s.isEmpty() || s.equals("N/A", ignoreCase = true) || s.startsWith("-")) {
            return null
        }
        val parts = s.split(":")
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

    fun formatSecsHms(secs: Double): String {
        val total = max(0.0, secs).roundToLong()
        val h = total / 3600L
        val m = (total % 3600L) / 60L
        val s = total % 60L
        return String.format(Locale.US, "%02d:%02d:%02d", h, m, s)
    }

    fun formatHmsInput(secs: Double): String {
        val clamped = max(0.0, secs)
        val roundedMs = (clamped * 1000.0).roundToLong()
        val ms = roundedMs % 1000L
        val totalS = roundedMs / 1000L
        val h = totalS / 3600L
        val m = (totalS % 3600L) / 60L
        val s = totalS % 60L
        return if (ms !in 50L..950L) {
            val whole = clamped.roundToLong()
            String.format(Locale.US, "%02d:%02d:%02d", whole / 3600L, (whole % 3600L) / 60L, whole % 60L)
        } else {
            String.format(Locale.US, "%02d:%02d:%02d.%03d", h, m, s, ms)
        }
    }

    fun formatTrimHmsParts(secs: Double): Triple<String, String, String> {
        val total = ((max(0.0, secs) * 1000.0).roundToLong()) / 1000L
        return Triple(
            String.format(Locale.US, "%02d", total / 3600L),
            String.format(Locale.US, "%02d", (total % 3600L) / 60L),
            String.format(Locale.US, "%02d", total % 60L),
        )
    }

    fun computeEffectiveSliceSecs(
        fullSecs: Double?,
        startT: String,
        endT: String,
    ): Pair<Double?, Boolean> {
        val startSecs = parseHmsToSecs(startT)
        val endSecs = parseHmsToSecs(endT)
        val isSliced = startSecs != null || endSecs != null
        val effective = when {
            startSecs != null && endSecs != null && endSecs > startSecs -> endSecs - startSecs
            startSecs == null && endSecs != null && fullSecs != null && endSecs > 0.0 -> min(endSecs, fullSecs)
            startSecs == null && endSecs != null && fullSecs == null && endSecs > 0.0 -> endSecs
            startSecs != null && endSecs == null && fullSecs != null && fullSecs > startSecs -> fullSecs - startSecs
            startSecs == null && endSecs == null && fullSecs != null && fullSecs > 0.0 -> fullSecs
            else -> fullSecs?.takeIf { it > 0.0 }
        }
        return effective to isSliced
    }

    fun estimateDownloadSizeBytes(
        meta: ExtractedVodMeta,
        res: Resolution,
        startT: String,
        endT: String,
    ): Long? {
        val (effectiveSecs, _) = computeEffectiveSliceSecs(meta.durationSecs, startT, endT)
        val dur = effectiveSecs?.takeIf { it > 0.0 } ?: return null
        val bandwidthBps = if (res == Resolution.AUDIO_ONLY) {
            128_000L
        } else {
            if (meta.variants.isEmpty()) return null
            val chosen = meta.variants.firstOrNull { v ->
                val hOk = res.maxHeight?.let { mh -> v.height == 0 || v.height <= mh } ?: true
                val fOk = if (res.maxFps != null && v.fps != null) v.fps <= res.maxFps else true
                hOk && fOk
            } ?: meta.variants.first()
            if (chosen.bandwidthBps <= 0L) return null
            chosen.bandwidthBps
        }
        return ((bandwidthBps.toDouble() / 8.0) * dur).roundToLong()
    }

    fun formatBytes(bytes: Long): String = when {
        bytes >= 1_073_741_824L -> String.format(Locale.US, "%.2f GB", bytes.toDouble() / 1_073_741_824.0)
        bytes >= 1_048_576L -> String.format(Locale.US, "%.1f MB", bytes.toDouble() / 1_048_576.0)
        bytes >= 1024L -> String.format(Locale.US, "%.0f KB", bytes.toDouble() / 1024.0)
        else -> "$bytes B"
    }

    fun formatSpeed(bytesPerSec: Double): String = when {
        bytesPerSec >= 1_048_576.0 -> String.format(Locale.US, "%.1f MB/s", bytesPerSec / 1_048_576.0)
        bytesPerSec >= 1024.0 -> String.format(Locale.US, "%.0f KB/s", bytesPerSec / 1024.0)
        else -> "${bytesPerSec.roundToLong()} B/s"
    }

    fun formatWithCommas(n: Long): String = String.format(Locale.US, "%,d", n)
}
