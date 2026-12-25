package com.anuragstpl.mobilekit

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.content.pm.PackageManager
import android.location.Location
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.JSArray
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.google.android.gms.ads.AdRequest
import com.google.android.gms.ads.AdSize
import com.google.android.gms.ads.AdView
import com.google.android.gms.ads.MobileAds
import com.google.android.play.core.review.ReviewManagerFactory
import java.io.File

@InvokeArg
class BannerArgs {
    var adUnitId: String = ""
    var background: String? = null
}

@InvokeArg
class BarsArgs {
    var dark: Boolean = false
}

@InvokeArg
class AwakeArgs {
    var on: Boolean = false
}

@InvokeArg
class TrackArgs {
    var title: String = ""
    var resume: Boolean = false
}

@InvokeArg
class SinceArgs {
    var since: Int = 0
}

@InvokeArg
class ShareArgs {
    var paths: Array<String> = arrayOf()
    var uris: Array<String> = arrayOf()
    var mime: String = "*/*"
    var title: String = ""
}

/**
 * Native helpers for the app's web screens.
 *
 * Layout and banner: the app draws edge to edge, so the screens need to know how much
 * room the status bar, navigation bar and banner take: that is the `layout` object
 * (`top`, `bottom`, `banner`, in CSS pixels), sent as an event whenever it changes.
 */
@TauriPlugin(
    permissions = [
        Permission(strings = [Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION], alias = "location"),
        Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications")
    ]
)
class MobileKitPlugin(private val activity: Activity) : Plugin(activity) {
    private var bannerBox: FrameLayout? = null
    private var adView: AdView? = null
    private var adsStarted = false
    private var insetTop = 0
    private var insetBottom = 0
    private var bannerHeight = 0

    private val density: Float
        get() = activity.resources.displayMetrics.density

    override fun load(webView: WebView) {
        super.load(webView)
        ViewCompat.setOnApplyWindowInsetsListener(webView) { _, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
            )
            insetTop = bars.top
            insetBottom = bars.bottom
            bannerBox?.let { box ->
                (box.layoutParams as? FrameLayout.LayoutParams)?.let {
                    it.bottomMargin = insetBottom
                    box.layoutParams = it
                }
            }
            sendLayout()
            insets
        }
        webView.post { ViewCompat.requestApplyInsets(webView) }
    }

    // ---- Layout and banner ----------------------------------------------------------

    private fun layout(): JSObject {
        val d = density
        val showing = bannerBox?.visibility == View.VISIBLE
        return JSObject().apply {
            put("top", insetTop / d)
            put("bottom", insetBottom / d)
            put("banner", if (showing) bannerHeight / d else 0f)
        }
    }

    private fun sendLayout() = trigger("layout", layout())

    @Command
    fun getLayout(invoke: Invoke) {
        activity.runOnUiThread { invoke.resolve(layout()) }
    }

    @Command
    fun showBanner(invoke: Invoke) {
        val args = invoke.parseArgs(BannerArgs::class.java)
        activity.runOnUiThread {
            try {
                if (!adsStarted) {
                    MobileAds.initialize(activity) {}
                    adsStarted = true
                }
                var box = bannerBox
                if (box == null) {
                    box = FrameLayout(activity)
                    val lp = FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        Gravity.BOTTOM
                    )
                    lp.bottomMargin = insetBottom
                    activity.findViewById<ViewGroup>(android.R.id.content).addView(box, lp)

                    val widthDp = (activity.resources.displayMetrics.widthPixels / density).toInt()
                    val size = AdSize.getCurrentOrientationAnchoredAdaptiveBannerAdSize(activity, widthDp)
                    val ad = AdView(activity)
                    ad.adUnitId = args.adUnitId
                    ad.setAdSize(size)
                    box.addView(
                        ad,
                        FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            Gravity.CENTER_HORIZONTAL
                        )
                    )
                    bannerHeight = size.getHeightInPixels(activity)
                    box.minimumHeight = bannerHeight
                    ad.loadAd(AdRequest.Builder().build())
                    bannerBox = box
                    adView = ad
                }
                args.background?.let { c -> runCatching { box.setBackgroundColor(Color.parseColor(c)) } }
                box.visibility = View.VISIBLE
                adView?.resume()
                sendLayout()
                invoke.resolve(layout())
            } catch (e: Exception) {
                invoke.reject(e.message ?: "Could not show the banner")
            }
        }
    }

    @Command
    fun hideBanner(invoke: Invoke) {
        activity.runOnUiThread {
            bannerBox?.visibility = View.GONE
            adView?.pause()
            sendLayout()
            invoke.resolve(layout())
        }
    }

    @Command
    fun setSystemBars(invoke: Invoke) {
        val args = invoke.parseArgs(BarsArgs::class.java)
        activity.runOnUiThread {
            val c = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
            c.isAppearanceLightStatusBars = !args.dark
            c.isAppearanceLightNavigationBars = !args.dark
            invoke.resolve()
        }
    }

    /**
     * Google Play's in-app review card. Google decides whether it actually appears
     * (it caps how often a person sees it), so this always resolves, shown or not.
     */
    @Command
    fun requestReview(invoke: Invoke) {
        activity.runOnUiThread {
            try {
                val manager = ReviewManagerFactory.create(activity)
                manager.requestReviewFlow().addOnCompleteListener { request ->
                    if (request.isSuccessful) {
                        manager.launchReviewFlow(activity, request.result)
                            .addOnCompleteListener { invoke.resolve() }
                    } else {
                        invoke.resolve()
                    }
                }
            } catch (e: Exception) {
                invoke.resolve()
            }
        }
    }

    @Command
    fun keepAwake(invoke: Invoke) {
        val args = invoke.parseArgs(AwakeArgs::class.java)
        activity.runOnUiThread {
            if (args.on) {
                activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            } else {
                activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
            invoke.resolve()
        }
    }

    @Command
    fun deviceInfo(invoke: Invoke) {
        invoke.resolve(JSObject().apply {
            put("sdk", Build.VERSION.SDK_INT)
            put("model", "${Build.MANUFACTURER} ${Build.MODEL}")
        })
    }

    /** Opens the share sheet for files in the app's folders and/or content URIs. */
    @Command
    fun shareFiles(invoke: Invoke) {
        val args = invoke.parseArgs(ShareArgs::class.java)
        activity.runOnUiThread {
            try {
                val list = ArrayList<Uri>()
                val authority = activity.packageName + ".fileprovider"
                for (p in args.paths) list.add(FileProvider.getUriForFile(activity, authority, File(p)))
                for (u in args.uris) list.add(Uri.parse(u))
                if (list.isEmpty()) {
                    invoke.reject("Nothing to share")
                    return@runOnUiThread
                }
                val intent = if (list.size == 1) {
                    Intent(Intent.ACTION_SEND).apply { putExtra(Intent.EXTRA_STREAM, list[0]) }
                } else {
                    Intent(Intent.ACTION_SEND_MULTIPLE).apply { putParcelableArrayListExtra(Intent.EXTRA_STREAM, list) }
                }
                intent.type = args.mime
                val clip = ClipData.newUri(activity.contentResolver, "files", list[0])
                list.drop(1).forEach { clip.addItem(ClipData.Item(it)) }
                intent.clipData = clip
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                activity.startActivity(Intent.createChooser(intent, args.title.ifBlank { null }))
                invoke.resolve()
            } catch (e: Exception) {
                invoke.reject(e.message ?: "Could not share")
            }
        }
    }

    /** Opens this app's page in the phone's settings. */
    @Command
    fun openSettings(invoke: Invoke) {
        activity.runOnUiThread {
            val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", activity.packageName, null))
            try {
                activity.startActivity(intent)
                invoke.resolve()
            } catch (e: Exception) {
                invoke.reject(e.message ?: "Could not open settings")
            }
        }
    }

    // ---- GPS, compass and recording a hike ---------------------------------------------

    private var watchWanted = false
    private val fixListener: (Location) -> Unit = { l -> trigger("location", fixObject(l, false)) }
    private val headingListener: (Double, Boolean) -> Unit = { deg, tn ->
        trigger("heading", JSObject().apply { put("deg", deg); put("trueNorth", tn) })
    }
    private val providerListener: () -> Unit = { trigger("providers", providers()) }

    private fun hasLocation(): Boolean =
        ContextCompat.checkSelfPermission(activity, Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED ||
            ContextCompat.checkSelfPermission(activity, Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED

    private fun fixObject(l: Location, stale: Boolean): JSObject = JSObject().apply {
        put("lat", l.latitude)
        put("lon", l.longitude)
        put("accuracy", if (l.hasAccuracy()) l.accuracy.toDouble() else 9999.0)
        if (l.hasAltitude()) put("alt", l.altitude)
        if (l.hasSpeed()) put("speed", l.speed.toDouble())
        if (l.hasBearing()) put("course", l.bearing.toDouble())
        put("time", l.time)
        put("provider", l.provider ?: "")
        put("stale", stale)
        put("count", Tracker.points.size)
    }

    private fun providers(): JSObject = JSObject().apply {
        put("gps", Tracker.gpsOn(activity))
        put("network", Tracker.netOn(activity))
        put("compass", Tracker.hasCompass(activity))
        put("permission", hasLocation())
    }

    private fun listen() {
        if (!Tracker.fixListeners.contains(fixListener)) Tracker.fixListeners.add(fixListener)
        if (!Tracker.headingListeners.contains(headingListener)) Tracker.headingListeners.add(headingListener)
        if (!Tracker.providerListeners.contains(providerListener)) Tracker.providerListeners.add(providerListener)
    }

    /** GPS fixes and the compass while the map is on screen. */
    @Command
    fun locationStart(invoke: Invoke) {
        activity.runOnUiThread {
            if (!hasLocation()) {
                invoke.reject("permission")
                return@runOnUiThread
            }
            listen()
            watchWanted = true
            Tracker.setWatching(activity, true)
            Tracker.lastFix?.let { trigger("location", fixObject(it, true)) }
            invoke.resolve(providers())
        }
    }

    @Command
    fun locationStop(invoke: Invoke) {
        activity.runOnUiThread {
            watchWanted = false
            Tracker.setWatching(activity, false)
            invoke.resolve()
        }
    }

    private fun trackState(): JSObject = JSObject().apply {
        put("recording", Tracker.recording)
        put("startedMs", Tracker.startedMs)
        put("count", Tracker.points.size)
        put("distance", Tracker.distanceM)
        put("title", Tracker.title)
    }

    /** Starts recording a hike (keeps going with the screen off). */
    @Command
    fun trackStart(invoke: Invoke) {
        val args = invoke.parseArgs(TrackArgs::class.java)
        activity.runOnUiThread {
            if (!hasLocation()) {
                invoke.reject("permission")
                return@runOnUiThread
            }
            listen()
            Tracker.start(activity, args.title, args.resume)
            try {
                ContextCompat.startForegroundService(activity, Intent(activity, TrackService::class.java))
            } catch (e: Exception) {
                // still records while the app is open
            }
            invoke.resolve(trackState())
        }
    }

    @Command
    fun trackStop(invoke: Invoke) {
        activity.runOnUiThread {
            Tracker.stop(activity)
            runCatching { activity.stopService(Intent(activity, TrackService::class.java)) }
            if (watchWanted) Tracker.setWatching(activity, true)
            invoke.resolve(trackState().apply { put("points", pointsFrom(0)) })
        }
    }

    private fun pointsFrom(since: Int): JSArray {
        val arr = JSArray()
        synchronized(Tracker.points) {
            for (i in since.coerceAtLeast(0) until Tracker.points.size) {
                val p = Tracker.points[i]
                arr.put(JSArray().apply {
                    put(p.lat); put(p.lon); put(if (p.ele.isNaN()) org.json.JSONObject.NULL else p.ele); put(p.t); put(p.acc)
                })
            }
        }
        return arr
    }

    /** The recorded points from index `since` on: [lat, lon, ele|null, time ms, accuracy]. */
    @Command
    fun trackPoints(invoke: Invoke) {
        val args = invoke.parseArgs(SinceArgs::class.java)
        invoke.resolve(trackState().apply { put("points", pointsFrom(args.since)) })
    }

    @Command
    fun trackStatus(invoke: Invoke) {
        invoke.resolve(trackState().apply { put("providers", providers()) })
    }

    override fun onPause() {
        adView?.pause()
        // the map is off screen: save battery unless a hike is being recorded
        if (watchWanted) Tracker.setWatching(activity, false)
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        if (bannerBox?.visibility == View.VISIBLE) adView?.resume()
        if (watchWanted && hasLocation()) Tracker.setWatching(activity, true)
        trigger("resumed", trackState())
    }

    override fun onDestroy() {
        adView?.destroy()
        Tracker.fixListeners.remove(fixListener)
        Tracker.headingListeners.remove(headingListener)
        Tracker.providerListeners.remove(providerListener)
        super.onDestroy()
    }
}
