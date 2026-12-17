package com.mediadrop.music.download

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import com.mediadrop.music.MainActivity
import com.mediadrop.music.MusicApp
import com.mediadrop.music.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Keeps downloads going while the app is in the background, with a progress notification. */
class DownloadService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val app get() = application as MusicApp
    private var worker: Job? = null
    private val nm get() = getSystemService(NotificationManager::class.java)

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Songs being downloaded"
            }
        )
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_CANCEL_ALL) {
            app.downloads.cancelAll()
            return START_NOT_STICKY
        }
        ServiceCompat.startForeground(
            this, NOTIF_PROGRESS, progressNotification(),
            if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0,
        )
        if (worker?.isActive != true) {
            worker = scope.launch {
                // At most two notification updates a second (a StateFlow skips the states in between).
                val watcher = launch {
                    app.downloads.jobs.collect {
                        nm.notify(NOTIF_PROGRESS, progressNotification())
                        delay(500)
                    }
                }
                app.downloads.runAll()
                watcher.cancel()
                finished()
            }
        }
        return START_NOT_STICKY
    }

    private fun openApp() = PendingIntent.getActivity(
        this, 1, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(MainActivity.EXTRA_OPEN_DOWNLOADS, true),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    private fun progressNotification(): android.app.Notification {
        val jobs = app.downloads.jobs.value
        val batch = jobs.filter { it.state !is JobState.Cancelled }
        val done = batch.count { it.finished }
        val running = jobs.firstOrNull { it.state is JobState.Running }
        val p = (running?.state as? JobState.Running)?.progress ?: 0f
        val cancel = PendingIntent.getService(
            this, 2, Intent(this, DownloadService::class.java).setAction(ACTION_CANCEL_ALL),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(if (batch.size > 1) "Downloading ${minOf(done + 1, batch.size)} of ${batch.size}" else "Downloading")
            .setContentText(running?.let { "${it.item.title} • ${it.item.artist}" } ?: "Preparing…")
            .setProgress(1000, ((done + p) / batch.size.coerceAtLeast(1) * 1000).toInt(), running == null)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(openApp())
            .addAction(0, "Cancel all", cancel)
            .build()
    }

    private fun finished() {
        val jobs = app.downloads.jobs.value
        val ok = jobs.count { it.state is JobState.Done }
        val failed = jobs.count { it.state is JobState.Failed }
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        if (ok + failed > 0) {
            val text = buildList {
                if (ok > 0) add(if (ok == 1) "1 song downloaded" else "$ok songs downloaded")
                if (failed > 0) add("$failed failed")
            }.joinToString(" • ")
            nm.notify(
                NOTIF_DONE,
                NotificationCompat.Builder(this, CHANNEL)
                    .setSmallIcon(R.drawable.ic_notification)
                    .setContentTitle("Downloads finished")
                    .setContentText(text)
                    .setContentIntent(openApp())
                    .setAutoCancel(true)
                    .build()
            )
        }
        stopSelf()
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        private const val CHANNEL = "downloads"
        private const val NOTIF_PROGRESS = 2001
        private const val NOTIF_DONE = 2002
        private const val ACTION_CANCEL_ALL = "com.mediadrop.music.CANCEL_DOWNLOADS"
    }
}
