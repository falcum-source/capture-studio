package com.destinovacall.app

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import android.widget.Toast
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import com.pedro.common.ConnectChecker
import com.pedro.encoder.input.sources.video.ScreenSource
import com.pedro.library.base.recording.RecordController
import com.pedro.library.rtmp.RtmpStream
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodChannel

/// Streaming your phone's screen to Twitch, YouTube or another RTMP server (lib/stream_out.dart), straight from the
/// phone: Destinova's server isn't involved, and the stream key stays on the phone. The picture is the screen, the
/// sound is StreamSound.kt (the phone's sound, the call's voices and your voice).
///
/// Android asks "Start recording or casting?" (MainActivity hands the answer to [consent]); capturing may then only
/// start inside a foreground service of the "media projection" kind: this one, with a "Live on Twitch" notification
/// and a Stop button. With the replay buffer or the full recording on (ReplayRecorder.kt) it also keeps the video on
/// the phone, and "Replay only" records without streaming at all. It uses its own MediaProjection, so it can't run while you share your screen in a call (one
/// projection at a time; the Dart side keeps them apart).
class StreamService : Service(), ConnectChecker {
    private var stream: RtmpStream? = null
    private var scene: StreamScene? = null
    private var projection: MediaProjection? = null
    // The video bitrate follows the connection, not the picture. The library's own adapter set it from the bitrate
    // just measured, so a calm scene (a menu, a loading screen) pulled it down and the next busy one stayed blurry for
    // up to a minute. Here it only goes down while the connection can't keep up, and back up 25% every 5 seconds.
    private var rateMax = 0
    private var rateNow = 0
    private var rateSum = 0L
    private var rateCount = 0
    private var connected = false
    private var stopping = false
    private var where = "Twitch"
    private var local = false
    private var replay: ReplayRecorder? = null
    private var note: String? = null
    private var bubble: ClipBubble? = null
    private val main = Handler(Looper.getMainLooper())

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            finish(null)
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_SAVE) {
            val ok = saveReplay()
            Toast.makeText(this, if (ok) "Saving replay…" else "Replay buffer is not ready yet.", Toast.LENGTH_SHORT).show()
            return START_NOT_STICKY
        }
        val settings = pending
        val answer = granted
        pending = null
        granted = null
        if (settings == null || answer == null || stream != null) {
            if (stream == null) stopSelf()
            return START_NOT_STICKY
        }
        where = settings.where
        local = settings.url.isEmpty()
        // Before the projection is asked for (Android 14 and newer insist).
        goForeground(if (local) "Starting local capture…" else "Going live on $where…")
        try {
            val manager = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
            val made = manager.getMediaProjection(Activity.RESULT_OK, answer)
                ?: throw IllegalStateException("Android didn't allow recording the screen")
            projection = made
            begin(made, settings)
            service = this
            reply("started")
        } catch (e: Exception) {
            Log.w(TAG, "Couldn't start the stream", e)
            reply("error: ${e.message ?: e.javaClass.simpleName}")
            finish(null, quiet = true)
        }
        return START_NOT_STICKY
    }

    private fun begin(made: MediaProjection, settings: Settings) {
        // The person (or another app) stopping the recording from Android's own controls.
        val ended = object : MediaProjection.Callback() {
            override fun onStop() {
                main.post { finish(null) }
            }
        }
        val s = RtmpStream(this, this, ScreenSource(this, made, ended), StreamSound(this, made))
        stream = s
        s.getStreamClient().setReTries(10)
        // Replay only asks for 1440p60 as the iPhone does; a phone that can't encode it records at the next size down.
        val sizes = if (local) listOf(
            Triple(settings.width, settings.height, settings.bitrate),
            Triple(1920, 1080, 16_000_000),
            Triple(1280, 720, 8_000_000),
        ).filter { it.second <= settings.height }.distinct() else listOf(Triple(settings.width, settings.height, settings.bitrate))
        val size = sizes.firstOrNull { s.prepareVideo(it.first, it.second, it.third, settings.fps, 2, 0) }
            ?: throw IllegalStateException("This phone can't encode ${settings.height}p at ${settings.fps} fps")
        if (!s.prepareAudio(StreamSound.RATE, true, 160_000)) throw IllegalStateException("The sound encoder didn't start")
        connected = false
        if (settings.replaySeconds > 0 || settings.full) {
            val recorder = ReplayRecorder(this, settings.replaySeconds, settings.full, size.third) { text, _ ->
                main.post {
                    note = text
                    send(mapOf("replay" to replayStatus()), "replay")
                }
            }
            replay = recorder
            s.setRecordController(recorder)
        }
        if (local) {
            rateMax = 0
            s.startRecord(cacheDir.path, null, RecordController.Listener { })
            connected = true
            goForeground("Local capture")
            send(mapOf("state" to "local"))
        } else {
            rateMax = size.third
            rateNow = size.third
            rateSum = 0
            rateCount = 0
            send(mapOf("state" to "connecting"))
            s.startStream(settings.url)
            replay?.let { s.startRecord(cacheDir.path, null, RecordController.Listener { }) }
        }
        scene = StreamScene(this, s.getGlInterface(), size.first, size.second)
        scene?.applyScene(settings.layers)
        if (replay != null) main.post(tick)
        if (settings.replaySeconds > 0 && settings.bubble) showBubble(true)
    }

    /// The floating clip button over your game (ClipBubble.kt), while the replay buffer runs.
    private fun showBubble(on: Boolean) {
        if (on && (replay?.seconds ?: 0) > 0) {
            val b = bubble ?: ClipBubble(this) { saveReplay() }.also { bubble = it }
            b.show()
        } else {
            bubble?.hide()
            bubble = null
        }
    }

    /// What the replay buffer holds, for the app (every second while it runs).
    private fun replayStatus(): Map<String, Any?> {
        val r = replay
        return mapOf(
            "seconds" to (r?.seconds ?: 0),
            "full" to (r?.full == true),
            "buffered" to (r?.buffered ?: 0),
            "message" to note,
            "failed" to (r?.failed == true),
        )
    }

    private val tick = object : Runnable {
        override fun run() {
            if (stream == null || replay == null) return
            send(mapOf("replay" to replayStatus()), "replay")
            main.postDelayed(this, 1000)
        }
    }

    /// Save Replay (from the app or the notification).
    private fun saveReplay(): Boolean {
        val ok = replay?.save() == true
        if (ok) {
            note = "Saving replay…"
            send(mapOf("replay" to replayStatus()), "replay")
        }
        return ok
    }

    /// Stops streaming. [error]: why, for the app to show (null when you stopped it).
    private fun finish(error: String?, quiet: Boolean = false) {
        if (stopping) return
        stopping = true
        main.removeCallbacks(tick)
        showBubble(false)
        scene?.close()
        scene = null
        val s = stream
        stream = null
        try {
            if (s?.isRecording == true) s.stopRecord()
            if (s?.isStreaming == true) s.stopStream()
            s?.release()
        } catch (e: Exception) {
            Log.w(TAG, "Stopping the stream", e)
        }
        try {
            projection?.stop()
        } catch (_: Exception) {
        }
        projection = null
        if (service === this) service = null
        if (!quiet) send(mapOf("state" to "off", "error" to error))
        // The full recording finishes in the background; its message still reaches the app (onNote).
        replay = null
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        finish(null, quiet = stream == null)
        super.onDestroy()
    }

    // The app closing ends the stream.
    override fun onTaskRemoved(rootIntent: Intent?) {
        finish(null)
        super.onTaskRemoved(rootIntent)
    }

    // ConnectChecker: called on the stream's own threads.

    override fun onConnectionStarted(url: String) {}

    override fun onConnectionSuccess() {
        main.post {
            if (stream == null) return@post
            connected = true
            goForeground("Live on $where")
            send(mapOf("state" to "live"))
        }
    }

    override fun onConnectionFailed(reason: String) {
        main.post {
            val s = stream ?: return@post
            // Never got through: a wrong key or address; trying again won't help.
            if (connected && s.getStreamClient().reTry(5000, reason)) {
                goForeground("Reconnecting to $where…")
                send(mapOf("state" to "reconnecting"))
            } else {
                finish(if (connected) "The connection to $where was lost ($reason)." else "$where didn't accept the stream ($reason). Check the stream key.")
            }
        }
    }

    override fun onDisconnect() {}

    override fun onAuthError() {
        main.post { finish("$where didn't accept the stream key.") }
    }

    override fun onAuthSuccess() {}

    override fun onNewBitrate(bitrate: Long) {
        main.post {
            val s = stream ?: return@post
            if (rateMax > 0) {
                rateSum += bitrate
                if (++rateCount >= 5) {
                    val measured = (rateSum / rateCount).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
                    rateSum = 0
                    rateCount = 0
                    val next = if (s.getStreamClient().hasCongestion()) {
                        (minOf(rateNow, maxOf(measured, 1)) * 0.8).toInt().coerceAtLeast((rateMax * 0.15).toInt())
                    } else {
                        (rateNow * 1.25).toInt().coerceAtMost(rateMax)
                    }
                    if (next != rateNow) {
                        rateNow = next
                        s.setVideoBitrateOnFly(next)
                    }
                }
            }
            send(mapOf("state" to "live", "bitrate" to bitrate))
        }
    }

    private fun goForeground(text: String) {
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL, "Streaming to Twitch or YouTube", NotificationManager.IMPORTANCE_LOW).apply {
                    description = "Shown while you stream your screen to Twitch, YouTube or another site."
                }
            )
        }
        val open = PendingIntent.getActivity(
            this, 0,
            packageManager.getLaunchIntentForPackage(packageName),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getService(
            this, 2,
            Intent(this, StreamService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification: Notification = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(applicationInfo.icon)
            .setContentTitle(text)
            .setContentText(if (local) "Your screen and sound are being recorded on this phone" else "Your screen and sound are being streamed")
            .setContentIntent(open)
            .apply {
                if ((replay?.seconds ?: 0) > 0) {
                    val save = PendingIntent.getService(
                        this@StreamService, 3,
                        Intent(this@StreamService, StreamService::class.java).setAction(ACTION_SAVE),
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                    )
                    addAction(0, "Save replay", save)
                }
            }
            .addAction(0, if (local) "Stop capture" else "Stop streaming", stop)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .build()
        var type = 0
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            type = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
            // The microphone, for your voice when you're not in a voice room.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
            ) {
                type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            }
        }
        ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, type)
    }

    private class Settings(
        val url: String, val where: String, val width: Int, val height: Int, val fps: Int, val bitrate: Int, val layers: StreamScene.Layers,
        val replaySeconds: Int, val full: Boolean, val bubble: Boolean,
    )

    companion object {
        private const val TAG = "StreamService"
        private const val CHANNEL = "stream_out"
        private const val NOTIFICATION_ID = 4243
        private const val ACTION_STOP = "com.destinovacall.app.STOP_STREAM"
        private const val ACTION_SAVE = "com.destinovacall.app.SAVE_REPLAY"
        const val REQUEST_CODE = 4243
        private val REPLAY_LENGTHS = setOf(15, 30, 60, 120, 180, 300, 600)

        private var channel: MethodChannel? = null
        private var pending: Settings? = null
        private var granted: Intent? = null
        private var waiting: MethodChannel.Result? = null
        private var service: StreamService? = null

        private fun send(state: Map<String, Any?>, method: String = "state") {
            Handler(Looper.getMainLooper()).post { channel?.invokeMethod(method, state) }
        }

        private fun reply(answer: String) {
            val result = waiting
            waiting = null
            Handler(Looper.getMainLooper()).post { result?.success(answer) }
        }

        /** "destinova/stream": start (asks Android first; answers "started", "declined" or "error: …"), stop, mic. */
        fun register(activity: Activity, messenger: BinaryMessenger) {
            channel = MethodChannel(messenger, "destinova/stream").apply {
                setMethodCallHandler { call, result ->
                    try {
                        when (call.method) {
                            "start" -> {
                                if (service != null || waiting != null) return@setMethodCallHandler result.success("busy")
                                pending = Settings(
                                    layers = StreamScene.Layers(call),
                                    url = call.argument<String>("url") ?: "",
                                    where = call.argument<String>("where") ?: "the stream",
                                    width = call.argument<Int>("width") ?: 1280,
                                    height = call.argument<Int>("height") ?: 720,
                                    fps = call.argument<Int>("fps") ?: 30,
                                    bitrate = call.argument<Int>("bitrate") ?: 4_000_000,
                                    replaySeconds = (call.argument<Int>("replaySeconds") ?: 0).takeIf { it in REPLAY_LENGTHS } ?: 0,
                                    full = call.argument<Boolean>("fullRecording") == true,
                                    bubble = call.argument<Boolean>("clipBubble") == true,
                                )
                                if (pending!!.url.isEmpty() && pending!!.replaySeconds == 0 && !pending!!.full) {
                                    pending = null
                                    return@setMethodCallHandler result.success("error: Enable replay or full recording first.")
                                }
                                StreamSound.micOn = call.argument<Boolean>("mic") != false
                                waiting = result
                                val manager = activity.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
                                activity.startActivityForResult(manager.createScreenCaptureIntent(), REQUEST_CODE)
                            }
                            "scene" -> {
                                val scene = checkNotNull(service?.scene) { "Stream ended" }
                                scene.applyScene(StreamScene.Layers(call))
                                result.success(null)
                            }
                            "stop" -> {
                                service?.finish(null)
                                result.success(null)
                            }
                            "mic" -> {
                                StreamSound.micOn = call.arguments != false
                                result.success(null)
                            }
                            "streaming" -> result.success(service != null)
                            "local" -> result.success(service?.local == true)
                            "saveReplay" -> result.success(service?.saveReplay() == true)
                            // The floating clip button: whether Android lets the app draw over other apps, asking for
                            // it (Android's own settings page) with true; and showing or hiding it while capturing.
                            "bubbleAllowed" -> {
                                val allowed = ClipBubble.allowed(activity)
                                if (!allowed && call.arguments == true && Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                                    activity.startActivity(
                                        Intent(android.provider.Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:${activity.packageName}"))
                                    )
                                }
                                result.success(allowed)
                            }
                            "bubble" -> {
                                service?.showBubble(call.arguments == true)
                                result.success(service?.bubble?.showing == true)
                            }
                            else -> result.notImplemented()
                        }
                    } catch (e: Exception) {
                        waiting = null
                        pending = null
                        result.error("stream", e.message, null)
                    }
                }
            }
        }

        /** Android's answer to "Start recording or casting?" (MainActivity.onActivityResult). */
        fun consent(context: Context, resultCode: Int, data: Intent?) {
            if (resultCode != Activity.RESULT_OK || data == null) {
                pending = null
                reply("declined")
                return
            }
            granted = data
            val intent = Intent(context, StreamService::class.java)
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) context.startForegroundService(intent)
                else context.startService(intent)
            } catch (e: Exception) {
                pending = null
                granted = null
                reply("error: ${e.message}")
            }
        }
    }
}
