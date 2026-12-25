package com.anuragstpl.mobilekit

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.location.Location
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import java.util.Locale

/**
 * Keeps GPS recording a hike with the screen off or another app open, and shows the
 * "Recording your hike" notification with the distance so far.
 */
class TrackService : Service() {
    companion object {
        private const val CHANNEL = "recording"
        private const val ID = 4201
    }

    private var wake: PowerManager.WakeLock? = null
    private var lastNotified = 0L
    private val fixListener: (Location) -> Unit = {
        val now = System.currentTimeMillis()
        if (now - lastNotified > 20_000) {
            lastNotified = now
            runCatching { (getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager).notify(ID, build()) }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (!Tracker.recording) {
            finish()
            return START_NOT_STICKY
        }
        try {
            val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION else 0
            ServiceCompat.startForeground(this, ID, build(), type)
        } catch (e: Exception) {
            // recording carries on while the app is open; it just can't run in the background
        }
        if (wake == null) {
            wake = (getSystemService(Context.POWER_SERVICE) as PowerManager)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "trailkeeper:recording")
                .apply { setReferenceCounted(false); acquire(16 * 60 * 60 * 1000L) }
        }
        if (!Tracker.fixListeners.contains(fixListener)) Tracker.fixListeners.add(fixListener)
        return START_NOT_STICKY
    }

    private fun build(): Notification {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && nm.getNotificationChannel(CHANNEL) == null) {
            nm.createNotificationChannel(NotificationChannel(CHANNEL, "Recording a hike", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Shown while Trailkeeper records your hike"
                setShowBadge(false)
            })
        }
        val open = packageManager.getLaunchIntentForPackage(packageName)?.apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT
        }
        val km = Tracker.distanceM / 1000.0
        val b = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_trail)
            .setContentTitle(if (Tracker.title.isBlank()) "Recording your hike" else "Recording · ${Tracker.title}")
            .setContentText(String.format(Locale.getDefault(), "%.1f km so far · GPS works without signal", km))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setColor(0xFFD9481C.toInt())
            .setWhen(Tracker.startedMs)
            .setUsesChronometer(true)
            .setShowWhen(true)
        if (open != null) {
            b.setContentIntent(PendingIntent.getActivity(this, 1, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
        }
        return b.build()
    }

    private fun finish() {
        Tracker.fixListeners.remove(fixListener)
        runCatching { wake?.release() }
        wake = null
        runCatching { ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE) }
        stopSelf()
    }

    override fun onDestroy() {
        Tracker.fixListeners.remove(fixListener)
        runCatching { wake?.release() }
        super.onDestroy()
    }
}
