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
import android.os.IBinder
import androidx.core.app.NotificationCompat
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

class DownloadForegroundService : Service() {

    companion object {
        const val CHANNEL_ID = "fivekd_downloads"
        const val NOTIF_ID = 5001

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
    private lateinit var notifManager: NotificationManager

    override fun onCreate() {
        super.onCreate()
        RustBridge.init(applicationContext)
        notifManager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        ensureChannel()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START -> {
                val id = intent.getLongExtra(EXTRA_ID, -1L)
                val title = intent.getStringExtra(EXTRA_TITLE) ?: "Kick VOD"
                val streamUrl = intent.getStringExtra(EXTRA_STREAM_URL)
                val resolution = intent.getStringExtra(EXTRA_RESOLUTION) ?: "1080p60"
                val container = intent.getStringExtra(EXTRA_CONTAINER) ?: "mp4"
                val startSecs = intent.getDoubleExtra(EXTRA_START_SECS, -1.0)
                val endSecs = intent.getDoubleExtra(EXTRA_END_SECS, -1.0)

                promoteForeground("Downloading $title", "Starting...", 0, indeterminate = true, id = id.coerceAtLeast(1L))
                if (id <= 0L || streamUrl.isNullOrBlank()) {
                    if (runningCount.get() <= 0) {
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                            stopForeground(STOP_FOREGROUND_REMOVE)
                        } else {
                            @Suppress("DEPRECATION")
                            stopForeground(true)
                        }
                        stopSelf()
                    }
                    return START_NOT_STICKY
                }
                runningCount.incrementAndGet()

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
        val tempTsFile = File(cacheDir, "${baseName}_$id.ts")
        val tempAudioFile = File(cacheDir, "${baseName}_$id.audio.ts")
        val tempMp4File = File(cacheDir, "${baseName}_$id.mp4")
        val tempMkvFile = File(cacheDir, "${baseName}_$id.mkv")

        val callback = object : DownloadCallback {
            override fun onProgress(id: Long, progress: Float, statusText: String) {
                DownloadRepository.updateProgress(id, progress, statusText)
                val pct = (progress * 100f).toInt().coerceIn(0, 100)
                updateNotification(title, statusText, pct, indeterminate = false, id = id)
            }

            override fun onLog(line: String) {
                DownloadRepository.addLog(line)
            }

            override fun onFinished(id: Long, success: Boolean, message: String, filePath: String) {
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
                    val (finalFile, finalExt, mime) = if (wantsMp4 && DownloadRepository.tryRemuxTsToMp4(tempTsFile, audioOpt, tempMp4File)) {
                        tempTsFile.delete()
                        tempAudioFile.delete()
                        Triple(tempMp4File, "mp4", "video/mp4")
                    } else if (wantsMkv && DownloadRepository.tryRemuxTsToMkv(tempTsFile, audioOpt, tempMkvFile)) {
                        tempTsFile.delete()
                        tempAudioFile.delete()
                        Triple(tempMkvFile, "mkv", "video/x-matroska")
                    } else {
                        tempAudioFile.delete()
                        tempMkvFile.delete()
                        Triple(tempTsFile, "ts", "video/mp2t")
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
                    tempMp4File.delete()
                    tempMkvFile.delete()
                    val err = "Save failed: ${e.message}"
                    DownloadRepository.finishItem(id, DownloadStatus.FAILED, err, null)
                    DownloadRepository.addLog("[error] #$id: $err")
                }
            }
        }

        try {
            RustBridge.startDownload(
                id = id,
                streamUrl = streamUrl,
                resolution = resolution,
                startSecs = startSecs,
                endSecs = endSecs,
                outputPath = tempTsFile.absolutePath,
                callback = callback
            )
        } catch (t: Throwable) {
            tempTsFile.delete()
            tempMp4File.delete()
            tempMkvFile.delete()
            val err = "Download crashed: ${t.message ?: t.javaClass.simpleName}"
            DownloadRepository.finishItem(id, DownloadStatus.FAILED, err, null)
            DownloadRepository.addLog("[error] #$id: $err")
        } finally {
            val remaining = runningCount.decrementAndGet()
            if (remaining <= 0) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                    stopForeground(STOP_FOREGROUND_REMOVE)
                } else {
                    @Suppress("DEPRECATION")
                    stopForeground(true)
                }
                stopSelf()
            }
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

        val cancelIntent = PendingIntent.getService(
            this,
            id.toInt(),
            Intent(this, DownloadForegroundService::class.java).apply {
                action = ACTION_CANCEL
                putExtra(EXTRA_ID, id)
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_launcher_5kd)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(openIntent)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .setProgress(100, progress, indeterminate)
            .addAction(android.R.drawable.ic_menu_close_clear_cancel, "Cancel", cancelIntent)
            .build()
    }

    private fun promoteForeground(
        title: String,
        text: String,
        progress: Int,
        indeterminate: Boolean,
        id: Long
    ) {
        val notif = buildNotification(title, text, progress, indeterminate, id)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIF_ID, notif)
        }
    }

    private fun updateNotification(
        title: String,
        text: String,
        progress: Int,
        indeterminate: Boolean,
        id: Long
    ) {
        notifManager.notify(NOTIF_ID, buildNotification(title, text, progress, indeterminate, id))
    }

    override fun onDestroy() {
        executor.shutdownNow()
        super.onDestroy()
    }
}
