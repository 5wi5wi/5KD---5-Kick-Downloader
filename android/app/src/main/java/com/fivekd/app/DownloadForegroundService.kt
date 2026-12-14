package com.fivekd.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import androidx.core.app.NotificationCompat
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

class DownloadForegroundService : Service() {

    companion object {
        const val CHANNEL_ID = "fivekd_downloads"
        const val NOTIF_ID = 5001
        const val NOTIFY_THROTTLE_MS = 500L

        const val ACTION_START = "com.fivekd.app.action.START"
        const val ACTION_PAUSE = "com.fivekd.app.action.PAUSE"
        const val ACTION_RESUME = "com.fivekd.app.action.RESUME"
        const val ACTION_CANCEL = "com.fivekd.app.action.CANCEL"

        const val EXTRA_ID = "id"
        const val EXTRA_TITLE = "title"
        const val EXTRA_URL = "url"
        const val EXTRA_STREAM_URL = "stream_url"
        const val EXTRA_RESOLUTION = "resolution"
        const val EXTRA_CONTAINER = "container"
        const val EXTRA_START_SECS = "start_secs"
        const val EXTRA_END_SECS = "end_secs"

        fun enqueueDownload(
            context: Context,
            title: String,
            url: String,
            streamUrl: String,
            resolution: String,
            containerExt: String,
            startSecs: Double,
            endSecs: Double
        ): Long {
            val id = DownloadRepository.allocateId()
            val item = DownloadTaskItem(
                id = id,
                title = title,
                url = url,
                streamUrl = streamUrl,
                resolution = resolution,
                containerExt = containerExt,
                startSecs = startSecs,
                endSecs = endSecs,
                statusText = "Starting HLS download..."
            )
            DownloadRepository.addActive(item)

            val intent = Intent(context, DownloadForegroundService::class.java).apply {
                action = ACTION_START
                putExtra(EXTRA_ID, id)
                putExtra(EXTRA_TITLE, title)
                putExtra(EXTRA_URL, url)
                putExtra(EXTRA_STREAM_URL, streamUrl)
                putExtra(EXTRA_RESOLUTION, resolution)
                putExtra(EXTRA_CONTAINER, containerExt)
                putExtra(EXTRA_START_SECS, startSecs)
                putExtra(EXTRA_END_SECS, endSecs)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
            return id
        }

        fun sendControlAction(context: Context, action: String, id: Long) {
            val intent = Intent(context, DownloadForegroundService::class.java).apply {
                this.action = action
                putExtra(EXTRA_ID, id)
            }
            context.startService(intent)
        }
    }

    private val executor = Executors.newFixedThreadPool(2)
    private val runningCount = AtomicInteger(0)
    private val mainHandler = Handler(Looper.getMainLooper())
    private val lastNotifyAt = ConcurrentHashMap<Long, Long>()
    // Written and read on the main thread only.
    private var lastStartId = 0
    private lateinit var notifManager: NotificationManager

    override fun onCreate() {
        super.onCreate()
        RustBridge.init(applicationContext)
        // The service can be restarted from a notification with no Activity in the
        // process; init() is what loads safTreeUri and download_history.json.
        DownloadRepository.init(applicationContext)
        notifManager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        ensureChannel()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        when (intent?.action) {
            ACTION_START -> {
                val id = intent.getLongExtra(EXTRA_ID, -1L)
                val title = intent.getStringExtra(EXTRA_TITLE) ?: "Kick VOD"
                val streamUrl = intent.getStringExtra(EXTRA_STREAM_URL)
                val resolution = intent.getStringExtra(EXTRA_RESOLUTION) ?: "1080p60"
                val container = intent.getStringExtra(EXTRA_CONTAINER) ?: "mp4"
                val startSecs = intent.getDoubleExtra(EXTRA_START_SECS, -1.0)
                val endSecs = intent.getDoubleExtra(EXTRA_END_SECS, -1.0)

                promoteForeground("Downloading $title")
                if (id <= 0L || streamUrl.isNullOrBlank()) {
                    stopIfIdle()
                    return START_NOT_STICKY
                }
                runningCount.incrementAndGet()
                lastNotifyAt.remove(id)

                executor.execute {
                    runDownloadTask(id, title, streamUrl, resolution, container, startSecs, endSecs)
                }
            }
            ACTION_PAUSE -> {
                val id = intent.getLongExtra(EXTRA_ID, -1L)
                if (id > 0L) {
                    RustBridge.pauseDownload(id)
                    DownloadRepository.setPaused(id, true)
                    DownloadRepository.addLog("[pause] Download #$id paused")
                }
            }
            ACTION_RESUME -> {
                val id = intent.getLongExtra(EXTRA_ID, -1L)
                if (id > 0L) {
                    RustBridge.resumeDownload(id)
                    DownloadRepository.setPaused(id, false)
                    DownloadRepository.addLog("[resume] Download #$id resumed")
                }
            }
            ACTION_CANCEL -> {
                val id = intent.getLongExtra(EXTRA_ID, -1L)
                if (id > 0L) {
                    RustBridge.cancelDownload(id)
                    DownloadRepository.addLog("[cancel] Cancel requested for #$id")
                }
            }
        }
        // Stale notification actions must not keep an idle service alive.
        if (runningCount.get() == 0) {
            stopIfIdle()
        }
        return START_NOT_STICKY
    }

    private fun runDownloadTask(
        id: Long,
        title: String,
        streamUrl: String,
        resolution: String,
        container: String,
        startSecs: Double,
        endSecs: Double
    ) {
        val cacheDir = File(cacheDir, "downloads").apply { mkdirs() }
        val baseName = DownloadRepository.sanitizeFilename(title)
        val isDirectMp4Stream = streamUrl.substringBefore('?').endsWith(".mp4", ignoreCase = true)
        val tempTsFile = File(cacheDir, "${baseName}_$id.ts")
        val tempAudioFile = File(cacheDir, "${baseName}_$id.audio.ts")
        val tempMp4File = File(cacheDir, "${baseName}_$id.mp4")
        val tempMkvFile = File(cacheDir, "${baseName}_$id.mkv")
        var finishedCalled = false

        val callback = object : DownloadCallback {
            override fun onProgress(id: Long, progress: Float, statusText: String) {
                DownloadRepository.updateProgress(id, progress, statusText)
                val pct = (progress * 100f).toInt().coerceIn(0, 100)
                notifyProgress(title, statusText, pct, indeterminate = false, id = id)
            }

            override fun onLog(line: String) {
                DownloadRepository.addLog(line)
            }

            override fun onFinished(id: Long, success: Boolean, message: String, filePath: String) {
                finishedCalled = true
                if (!success) {
                    tempTsFile.delete()
                    tempAudioFile.delete()
                    tempMp4File.delete()
                    tempMkvFile.delete()
                    val status = if (message.contains("Canceled", ignoreCase = true)) {
                        DownloadStatus.CANCELED
                    } else {
                        DownloadStatus.FAILED
                    }
                    DownloadRepository.finishItem(id, status, message, null)
                    DownloadRepository.addLog("[error] #$id: $message")
                    return
                }

                try {
                    val wantsMp4 = container.equals("mp4", ignoreCase = true)
                    val wantsMkv = container.equals("mkv", ignoreCase = true)
                    val audioOpt = tempAudioFile.takeIf { it.exists() && it.length() > 0L }
                    val (finalFile, finalExt, mime) = if (wantsMp4 && isDirectMp4Stream) {
                        // Progressive .mp4 payload: it is not MPEG-TS, so remuxing would corrupt it.
                        tempAudioFile.delete()
                        Triple(tempTsFile, "mp4", "video/mp4")
                    } else if (wantsMp4 && DownloadRepository.tryRemuxTsToMp4(tempTsFile, audioOpt, tempMp4File)) {
                        tempTsFile.delete()
                        tempAudioFile.delete()
                        Triple(tempMp4File, "mp4", "video/mp4")
                    } else if (wantsMkv && DownloadRepository.tryRemuxTsToMkv(tempTsFile, audioOpt, tempMkvFile)) {
                        tempTsFile.delete()
                        tempAudioFile.delete()
                        Triple(tempMkvFile, "mkv", "video/x-matroska")
                    } else {
                        // A direct .mp4 payload is never MPEG-TS: keep the real container.
                        val rawExt = if (isDirectMp4Stream) "mp4" else "ts"
                        val rawMime = if (isDirectMp4Stream) "video/mp4" else "video/mp2t"
                        if (audioOpt != null) {
                            DownloadRepository.addLog(
                                "[warn] Remux to ${container.uppercase()} failed; saved as .$rawExt and the separate audio track was dropped."
                            )
                        }
                        tempAudioFile.delete()
                        tempMkvFile.delete()
                        Triple(tempTsFile, rawExt, rawMime)
                    }

                    val displayName = "$baseName.$finalExt"
                    val exported = DownloadRepository.exportToScopedStorage(
                        applicationContext,
                        finalFile,
                        displayName,
                        mime
                    )
                    finalFile.delete()

                    DownloadRepository.finishItem(
                        id = id,
                        status = DownloadStatus.COMPLETED,
                        message = "Saved to ${exported.displayLocation}",
                        savedLocation = exported.displayLocation,
                        savedUri = exported.contentUri,
                        savedMimeType = exported.mimeType
                    )
                    DownloadRepository.addLog("[done] #$id saved to ${exported.displayLocation}")
                } catch (e: Exception) {
                    tempTsFile.delete()
                    tempAudioFile.delete()
                    tempMp4File.delete()
                    tempMkvFile.delete()
                    val err = "Save failed: ${e.message}"
                    DownloadRepository.finishItem(id, DownloadStatus.FAILED, err, null)
                    DownloadRepository.addLog("[error] #$id: $err")
                }
            }
        }

        try {
            val started = RustBridge.startDownload(
                id = id,
                streamUrl = streamUrl,
                resolution = resolution,
                startSecs = startSecs,
                endSecs = endSecs,
                outputPath = tempTsFile.absolutePath,
                callback = callback
            )
            if (!started && !finishedCalled) {
                tempTsFile.delete()
                tempAudioFile.delete()
                tempMp4File.delete()
                tempMkvFile.delete()
                val err = "Download failed unexpectedly"
                DownloadRepository.finishItem(id, DownloadStatus.FAILED, err, null)
                DownloadRepository.addLog("[error] #$id: $err")
            }
        } catch (t: Throwable) {
            tempTsFile.delete()
            tempAudioFile.delete()
            tempMp4File.delete()
            tempMkvFile.delete()
            val err = "Download crashed: ${t.message ?: t.javaClass.simpleName}"
            DownloadRepository.finishItem(id, DownloadStatus.FAILED, err, null)
            DownloadRepository.addLog("[error] #$id: $err")
        } finally {
            runningCount.decrementAndGet()
            clearDownloadNotification(id)
            stopIfIdle()
        }
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                "5KD Downloads",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "Active Kick VOD and clip downloads"
            }
            notifManager.createNotificationChannel(channel)
        }
    }

    private fun notificationIdFor(id: Long): Int = NOTIF_ID + id.toInt()

    private fun buildNotification(
        title: String,
        text: String,
        progress: Int,
        indeterminate: Boolean,
        id: Long
    ): Notification {
        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val builder = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_launcher_5kd)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(openIntent)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .setProgress(100, progress, indeterminate)

        if (id > 0L) {
            val cancelIntent = PendingIntent.getService(
                this,
                id.toInt(),
                Intent(this, DownloadForegroundService::class.java).apply {
                    action = ACTION_CANCEL
                    putExtra(EXTRA_ID, id)
                },
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
            builder.addAction(android.R.drawable.ic_menu_close_clear_cancel, "Cancel", cancelIntent)
        }
        return builder.build()
    }

    /** One foreground summary notification; each download gets its own notification (and Cancel). */
    private fun promoteForeground(text: String) {
        val notif = buildNotification("5KD", text, 0, indeterminate = true, id = 0L)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIF_ID, notif)
        }
    }

    private fun notifyProgress(
        title: String,
        text: String,
        progress: Int,
        indeterminate: Boolean,
        id: Long
    ) {
        if (id <= 0L) return
        val now = SystemClock.elapsedRealtime()
        val last = lastNotifyAt[id] ?: 0L
        if (now - last < NOTIFY_THROTTLE_MS) return
        lastNotifyAt[id] = now
        notifManager.notify(
            notificationIdFor(id),
            buildNotification(title, text, progress, indeterminate, id)
        )
        updateSummary()
    }

    private fun updateSummary() {
        val active = DownloadRepository.activeDownloads.value
        val count = active.size
        val avg = if (count == 0) {
            0
        } else {
            (active.sumOf { it.progress.toDouble() } / count * 100.0).toInt().coerceIn(0, 100)
        }
        notifManager.notify(
            NOTIF_ID,
            buildNotification(
                "5KD",
                if (count == 0) "Finishing up..." else "$count download${if (count == 1) "" else "s"} active",
                avg,
                indeterminate = count == 0,
                id = 0L
            )
        )
    }

    private fun clearDownloadNotification(id: Long) {
        if (id <= 0L) return
        lastNotifyAt.remove(id)
        notifManager.cancel(notificationIdFor(id))
        updateSummary()
    }

    /** Stops the service only when no work remains and no newer start request is pending. */
    private fun stopIfIdle() {
        if (runningCount.get() > 0) return
        mainHandler.post {
            if (runningCount.get() != 0) return@post
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelfResult(lastStartId)
        }
    }

    /**
     * Cancels every active download and leaves no queue card stuck in ACTIVE/PAUSED.
     * Safe to call from any thread; repository updates are atomic.
     */
    private fun cancelAllActiveDownloads(message: String) {
        DownloadRepository.activeDownloads.value.forEach { item ->
            runCatching { RustBridge.cancelDownload(item.id) }
            DownloadRepository.finishItem(item.id, DownloadStatus.CANCELED, message, null)
            lastNotifyAt.remove(item.id)
            notifManager.cancel(notificationIdFor(item.id))
        }
    }

    /**
     * API 35+ caps dataSync foreground services at ~6 hours and kills the process if the
     * service is still running afterwards. stopSelf() is unconditional on purpose: a newer
     * startId would make stopSelfResult(startId) a no-op and leave the timeout fatal.
     */
    override fun onTimeout(startId: Int, fgsType: Int) {
        DownloadRepository.addLog("[timeout] Android background dataSync limit reached; stopping service")
        cancelAllActiveDownloads("Canceled: Android background time limit")
        notifManager.cancel(NOTIF_ID)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } else {
            @Suppress("DEPRECATION")
            stopForeground(true)
        }
        stopSelf()
    }

    override fun onDestroy() {
        cancelAllActiveDownloads("Canceled: service stopped")
        executor.shutdownNow()
        super.onDestroy()
    }
}
