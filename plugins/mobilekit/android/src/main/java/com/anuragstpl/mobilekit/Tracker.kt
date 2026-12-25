package com.anuragstpl.mobilekit

import android.annotation.SuppressLint
import android.content.Context
import android.hardware.GeomagneticField
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Build
import android.os.Bundle
import android.os.Looper
import java.util.concurrent.CopyOnWriteArrayList

/**
 * GPS for the whole app: fixes while the map is on screen ("watching"), and the points of
 * a hike while recording, which carries on with the screen off thanks to [TrackService].
 * Lives as long as the app's process, so a reopened screen picks the recording up again.
 */
object Tracker {
    class Point(val lat: Double, val lon: Double, val ele: Double, val t: Long, val acc: Double)

    val points = ArrayList<Point>()
    @Volatile var recording = false
    var startedMs = 0L
    var title = ""
    var distanceM = 0.0
    var lastFix: Location? = null
    var heading = -1.0
    var trueNorth = false

    val fixListeners = CopyOnWriteArrayList<(Location) -> Unit>()
    val headingListeners = CopyOnWriteArrayList<(Double, Boolean) -> Unit>()
    val providerListeners = CopyOnWriteArrayList<() -> Unit>()

    private var watching = false
    private var lm: LocationManager? = null
    private var sm: SensorManager? = null
    private var listeningGps = false
    private var listeningNet = false
    private var listeningSensor = false
    private val rotation = FloatArray(9)
    private val orient = FloatArray(3)
    private var lastHeadingAt = 0L

    private val listener = object : LocationListener {
        override fun onLocationChanged(l: Location) = onFix(l)

        @Deprecated("Deprecated in Android")
        override fun onStatusChanged(provider: String?, status: Int, extras: Bundle?) {}
        override fun onProviderEnabled(provider: String) = providerListeners.forEach { it() }
        override fun onProviderDisabled(provider: String) = providerListeners.forEach { it() }
    }

    private val sensorListener = object : SensorEventListener {
        override fun onSensorChanged(e: SensorEvent) {
            val now = System.currentTimeMillis()
            if (now - lastHeadingAt < 150) return
            SensorManager.getRotationMatrixFromVector(rotation, e.values)
            SensorManager.getOrientation(rotation, orient)
            var deg = Math.toDegrees(orient[0].toDouble())
            val fix = lastFix
            if (fix != null) {
                deg += GeomagneticField(fix.latitude.toFloat(), fix.longitude.toFloat(), fix.altitude.toFloat(), now).declination
            }
            deg = ((deg % 360) + 360) % 360
            if (heading >= 0 && Math.abs(((deg - heading + 540) % 360) - 180) < 1.0) return
            lastHeadingAt = now
            heading = deg
            trueNorth = fix != null
            headingListeners.forEach { it(deg, trueNorth) }
        }

        override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}
    }

    fun gpsOn(ctx: Context): Boolean = (ctx.getSystemService(Context.LOCATION_SERVICE) as LocationManager)
        .let { runCatching { it.isProviderEnabled(LocationManager.GPS_PROVIDER) }.getOrDefault(false) }

    fun netOn(ctx: Context): Boolean = (ctx.getSystemService(Context.LOCATION_SERVICE) as LocationManager)
        .let { runCatching { it.isProviderEnabled(LocationManager.NETWORK_PROVIDER) }.getOrDefault(false) }

    /** Turns GPS, network fixes and the compass on or off to match what is needed. Main thread. */
    @SuppressLint("MissingPermission")
    private fun update(ctx: Context) {
        val m = lm ?: (ctx.applicationContext.getSystemService(Context.LOCATION_SERVICE) as LocationManager).also { lm = it }
        val needGps = watching || recording
        val needNet = watching && !recording
        try {
            if (needGps && !listeningGps && m.allProviders.contains(LocationManager.GPS_PROVIDER)) {
                m.requestLocationUpdates(LocationManager.GPS_PROVIDER, 1000L, 0f, listener, Looper.getMainLooper())
                listeningGps = true
                m.getLastKnownLocation(LocationManager.GPS_PROVIDER)?.let { if (lastFix == null || it.time > lastFix!!.time) lastFix = it }
            }
            if (needNet && !listeningNet && m.allProviders.contains(LocationManager.NETWORK_PROVIDER)) {
                m.requestLocationUpdates(LocationManager.NETWORK_PROVIDER, 2000L, 0f, listener, Looper.getMainLooper())
                listeningNet = true
                m.getLastKnownLocation(LocationManager.NETWORK_PROVIDER)?.let { if (lastFix == null || it.time > lastFix!!.time) lastFix = it }
            }
        } catch (_: SecurityException) {
        } catch (_: IllegalArgumentException) {
        }
        if (!needGps && !needNet) {
            m.removeUpdates(listener)
            listeningGps = false
            listeningNet = false
        } else if (!needNet && listeningNet) {
            // network fixes are too rough for a recorded track: GPS only while recording
            m.removeUpdates(listener)
            listeningGps = false
            listeningNet = false
            update(ctx)
            return
        }
        val s = sm ?: (ctx.applicationContext.getSystemService(Context.SENSOR_SERVICE) as SensorManager).also { sm = it }
        if (watching && !listeningSensor) {
            val rv = s.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR) ?: s.getDefaultSensor(Sensor.TYPE_GEOMAGNETIC_ROTATION_VECTOR)
            if (rv != null) {
                s.registerListener(sensorListener, rv, SensorManager.SENSOR_DELAY_UI)
                listeningSensor = true
            }
        } else if (!watching && listeningSensor) {
            s.unregisterListener(sensorListener)
            listeningSensor = false
        }
    }

    fun hasCompass(ctx: Context): Boolean {
        val s = ctx.getSystemService(Context.SENSOR_SERVICE) as SensorManager
        return s.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR) != null || s.getDefaultSensor(Sensor.TYPE_GEOMAGNETIC_ROTATION_VECTOR) != null
    }

    fun setWatching(ctx: Context, on: Boolean) {
        watching = on
        update(ctx)
    }

    fun start(ctx: Context, name: String, resume: Boolean) {
        if (!resume || !recording) {
            synchronized(points) { points.clear() }
            distanceM = 0.0
            startedMs = System.currentTimeMillis()
        }
        title = name
        recording = true
        update(ctx)
    }

    fun stop(ctx: Context) {
        recording = false
        update(ctx)
    }

    private fun elevation(l: Location): Double {
        if (Build.VERSION.SDK_INT >= 34 && l.hasMslAltitude()) return l.mslAltitudeMeters
        return if (l.hasAltitude()) l.altitude else Double.NaN
    }

    private fun onFix(l: Location) {
        // a fresh GPS fix wins over an older or rougher one
        val prev = lastFix
        if (prev != null && l.provider != LocationManager.GPS_PROVIDER && prev.provider == LocationManager.GPS_PROVIDER &&
            l.time - prev.time < 10_000
        ) return
        lastFix = l
        if (recording && l.provider == LocationManager.GPS_PROVIDER && (!l.hasAccuracy() || l.accuracy <= 35f)) {
            synchronized(points) {
                val last = points.lastOrNull()
                val d = if (last == null) Double.MAX_VALUE else {
                    val r = FloatArray(1)
                    Location.distanceBetween(last.lat, last.lon, l.latitude, l.longitude, r)
                    r[0].toDouble()
                }
                val dt = if (last == null) Long.MAX_VALUE else l.time - last.t
                val minMove = Math.max(4.0, (if (l.hasAccuracy()) l.accuracy.toDouble() else 10.0) * 0.6)
                if (last == null || (d >= minMove && d / Math.max(dt / 1000.0, 0.5) < 14.0) || dt >= 60_000) {
                    if (last != null && d >= minMove) distanceM += d
                    points.add(Point(l.latitude, l.longitude, elevation(l), l.time, if (l.hasAccuracy()) l.accuracy.toDouble() else 9999.0))
                }
            }
        }
        fixListeners.forEach { it(l) }
    }
}
