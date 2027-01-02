package com.artem.easyremote

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.BroadcastReceiver
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch
import android.media.VolumeProvider

/** What the player service needs from the app: set by [AppViewModel], which owns the connection. */
object RemoteHub {
    @Volatile var controller: RemoteController? = null
    @Volatile var settings: SettingsStore? = null
    @Volatile var pcName: String = ""

    /** Leaves the remote screen and closes the connection (the notification's "Disconnect"). */
    @Volatile var disconnect: (() -> Unit)? = null

    /** While the clock is before this, the player stays up without a connection (the Settings "test" button). */
    @Volatile var testUntil: Long = 0L

    /** The last few things the player did (shown in Settings): why a notification is, or is not, there. */
    private val _log = kotlinx.coroutines.flow.MutableStateFlow<List<String>>(emptyList())
    val log: kotlinx.coroutines.flow.StateFlow<List<String>> = _log

    fun note(msg: String) {
        val t = java.text.SimpleDateFormat("HH:mm:ss", java.util.Locale.US).format(java.util.Date())
        _log.value = (_log.value + "$t $msg").takeLast(8)
    }
}

/**
 * The "player" in the notification shade and on the lock screen while a PC is connected: rewind, play/pause,
 * forward and volume. It is a media-style notification backed by a media session, so it also shows in the
 * quick-settings media area, answers headset buttons, and, with "Phone volume buttons control the PC" on,
 * takes the phone's hardware volume keys even when the screen is off.
 *
 * It runs as a foreground service so that the connection survives while the app is in the background; it
 * stops itself when the connection is closed or lost for good.
 */
class PlayerService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var session: MediaSession? = null
    private var volumeProvider: VolumeProvider? = null
    private var remoteVolume = false
    private val silence = SilentAudio()
    private var art: Bitmap? = null
    private var screenReceiver: BroadcastReceiver? = null

    private var lastNotification: Notification? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val nm = getSystemService(NotificationManager::class.java)
        // the first version of the channel did not show on the lock screen; channel settings cannot be
        // changed after creation, so it was replaced by a new one
        for (old in OLD_CHANNELS) nm.deleteNotificationChannel(old)
        nm.createNotificationChannel(
            // IMPORTANCE_DEFAULT but silent: "low" notifications count as silent and many systems
            // (OriginOS, One UI) hide those on the lock screen, "default" ones are shown
            NotificationChannel(CHANNEL, "Remote player", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Controls for the connected PC"
                setShowBadge(false)
                setSound(null, null)
                enableVibration(false)
                enableLights(false)
                lockscreenVisibility = Notification.VISIBILITY_PUBLIC
            },
        )
        val hub = RemoteHub
        val controller = hub.controller
        val settings = hub.settings
        session = MediaSession(this, "EasyRemote").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() { RemoteHub.controller?.media(Proto.MEDIA_PLAY_PAUSE) }
                override fun onPause() { RemoteHub.controller?.media(Proto.MEDIA_PLAY_PAUSE) }
                override fun onSkipToNext() { RemoteHub.controller?.key(Proto.KEY_RIGHT) }
                override fun onSkipToPrevious() { RemoteHub.controller?.key(Proto.KEY_LEFT) }
                override fun onFastForward() { RemoteHub.controller?.key(Proto.KEY_RIGHT) }
                override fun onRewind() { RemoteHub.controller?.key(Proto.KEY_LEFT) }
                override fun onCustomAction(action: String, extras: Bundle?) { handleAction(action) }
            })
            setSessionActivity(
                PendingIntent.getActivity(
                    this@PlayerService,
                    0,
                    Intent(this@PlayerService, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                ),
            )
            setPlaybackState(playbackState(settings?.volumeKeys?.value ?: true, false))
            isActive = true
        }
        silence.start()
        registerScreenReceiver()
        RemoteHub.note("service created")
        // a foreground service must show its notification within seconds of being started
        try {
            startForegroundCompat(buildNotification(RemoteHub.pcName, ConnState.Connecting(1), null, settings?.volumeKeys?.value ?: true))
            RemoteHub.note("notification posted")
            scope.launch {
                delay(1_000)
                val mine = nm.activeNotifications.map { "#${it.id}" }
                RemoteHub.note("Android lists ${mine.size} notification(s) of this app: ${mine.joinToString()}; session active: ${session?.isActive}; ${silence.describe()}; playback state: ${session?.controller?.playbackState?.state}")
            }
        } catch (e: Exception) {
            RemoteHub.note("Android refused the foreground service: ${e.javaClass.simpleName}: ${e.message}")
            stopSelf()
            return
        }

        if (controller == null || settings == null) {
            RemoteHub.note("stopped: the app was restarted, nothing to control")
            stopSelf() // the app process was restarted: nothing to control any more
            return
        }
        scope.launch {
            // like a ride-hailing app's notification: if it is gone (swiped away, or the system dropped it) it is back within seconds
            var notReadySince = 0L
            while (true) {
                delay(2_000)
                val st = controller.state.value
                val testing = System.currentTimeMillis() < RemoteHub.testUntil
                if (!testing && (st is ConnState.Idle || st is ConnState.Failed)) {
                    RemoteHub.note("stopped by the watchdog: connection state is ${describe(st)}")
                    stopSelf()
                    return@launch
                }
                // a PC that stays unreachable for a minute: stop pretending to be connected
                if (st is ConnState.Ready || testing) {
                    notReadySince = 0L
                } else {
                    val now = android.os.SystemClock.elapsedRealtime()
                    if (notReadySince == 0L) notReadySince = now
                    if (now - notReadySince > 60_000) {
                        RemoteHub.note("stopped by the watchdog: no connection for a minute")
                        controller.stop()
                        stopSelf()
                        return@launch
                    }
                }
                repost()
            }
        }
        scope.launch {
            // a test with no connection: end it after the minute
            delay(61_000)
            val st = controller.state.value
            if (System.currentTimeMillis() >= RemoteHub.testUntil && (st is ConnState.Idle || st is ConnState.Failed)) stopSelf()
        }
        scope.launch {
            combine(controller.state, controller.volume, settings.volumeKeys) { st, vol, keys -> Triple(st, vol, keys) }
                .collect { (st, vol, keys) ->
                    if ((st is ConnState.Failed || st is ConnState.Idle) && System.currentTimeMillis() >= RemoteHub.testUntil) {
                        RemoteHub.note("stopped: connection state is ${describe(st)}")
                        stopSelf()
                        return@collect
                    }
                    applyVolumeRouting(keys, vol)
                    val status = statusText(st, vol)
                    session?.setPlaybackState(playbackState(keys, vol?.muted == true))
                    getSystemService(NotificationManager::class.java).notify(ID, buildNotification(RemoteHub.pcName, st, vol, keys))
                }
        }
    }

    /** With phone volume buttons on, the session is a remote-volume session: the hardware keys step the PC's volume. */
    private fun applyVolumeRouting(keys: Boolean, vol: VolumeInfo?) {
        val s = session ?: return
        if (keys) {
            val current = ((vol?.percent ?: 0) + 2) / STEP
            val p = volumeProvider
            if (!remoteVolume || p == null) {
                val provider = object : VolumeProvider(VOLUME_CONTROL_ABSOLUTE, MAX_STEPS, current) {
                    override fun onAdjustVolume(direction: Int) {
                        if (direction != 0) RemoteHub.controller?.volumeSteps(if (direction > 0) 1 else -1)
                    }

                    override fun onSetVolumeTo(volume: Int) {
                        val delta = volume - currentVolume
                        if (delta != 0) RemoteHub.controller?.volumeSteps(delta)
                    }
                }
                volumeProvider = provider
                s.setPlaybackToRemote(provider)
                remoteVolume = true
            } else {
                p.currentVolume = current
            }
        } else if (remoteVolume) {
            s.setPlaybackToLocal(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
            volumeProvider = null
            remoteVolume = false
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        intent?.action?.let { handleAction(it) }
        return START_NOT_STICKY
    }

    private fun handleAction(action: String) {
        val c = RemoteHub.controller
        when (action) {
            ACTION_REWIND -> c?.key(Proto.KEY_LEFT)
            ACTION_FORWARD -> c?.key(Proto.KEY_RIGHT)
            ACTION_PLAY_PAUSE -> c?.media(Proto.MEDIA_PLAY_PAUSE)
            ACTION_VOLUME_DOWN -> c?.volumeSteps(-1)
            ACTION_VOLUME_UP -> c?.volumeSteps(1)
            ACTION_MUTE -> c?.toggleMute()
            ACTION_DISCONNECT -> RemoteHub.disconnect?.invoke()
            // the notification was swiped away (some systems allow that for ongoing ones): put it back
            ACTION_REPOST -> repost(force = true)
        }
    }

    /** What the system's player card (lock screen, shade) offers: previous / play / next plus custom buttons. */
    private fun playbackState(phoneVolumeKeys: Boolean, muted: Boolean): PlaybackState {
        val b = PlaybackState.Builder()
            .setActions(
                PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
                    PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or
                    PlaybackState.ACTION_FAST_FORWARD or PlaybackState.ACTION_REWIND,
            )
            // "playing": the system treats this as the active player (lock-screen card, volume keys, no swipe-away)
            .setState(PlaybackState.STATE_PLAYING, PlaybackState.PLAYBACK_POSITION_UNKNOWN, 1f)
        if (phoneVolumeKeys) {
            b.addCustomAction(ACTION_MUTE, if (muted) "Unmute" else "Mute", R.drawable.ic_np_mute)
            b.addCustomAction(ACTION_DISCONNECT, "Disconnect", R.drawable.ic_np_close)
        } else {
            b.addCustomAction(ACTION_VOLUME_DOWN, "Volume down", R.drawable.ic_np_volume_down)
            b.addCustomAction(ACTION_VOLUME_UP, "Volume up", R.drawable.ic_np_volume_up)
            b.addCustomAction(ACTION_MUTE, if (muted) "Unmute" else "Mute", R.drawable.ic_np_mute)
        }
        return b.build()
    }

    /** The "album cover": the app glyph on a rounded tile. Drawn once. */
    private fun artwork(): Bitmap {
        art?.let { return it }
        val size = 256
        val bmp = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bmp)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.rgb(0x1F, 0x4E, 0x79) }
        canvas.drawRoundRect(RectF(0f, 0f, size.toFloat(), size.toFloat()), 48f, 48f, paint)
        ContextCompat.getDrawable(this, R.drawable.ic_stat_remote)?.let {
            val pad = size / 5
            it.setBounds(pad, pad, size - pad, size - pad)
            it.draw(canvas)
        }
        art = bmp
        return bmp
    }

    /** Puts the notification back if it is gone; checked whenever the screen turns on or off. */
    private fun repost(force: Boolean = false) {
        val n = lastNotification ?: return
        // never bring the notification back when there is no connection any more (and no test is running)
        val st = RemoteHub.controller?.state?.value
        if ((st == null || st is ConnState.Idle || st is ConnState.Failed) && System.currentTimeMillis() >= RemoteHub.testUntil) return
        val nm = getSystemService(NotificationManager::class.java)
        if (force || nm.activeNotifications.none { it.id == ID }) {
            try {
                startForegroundCompat(n)
                RemoteHub.note(if (force) "notification was dismissed: posted again" else "notification was missing: posted again")
            } catch (e: Exception) {
                RemoteHub.note("could not post it again: ${e.javaClass.simpleName}: ${e.message}")
            }
        }
    }

    private fun registerScreenReceiver() {
        val r = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) { repost() }
        }
        val f = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_USER_PRESENT)
        }
        ContextCompat.registerReceiver(this, r, f, ContextCompat.RECEIVER_NOT_EXPORTED)
        screenReceiver = r
    }

    override fun onDestroy() {
        RemoteHub.note("service destroyed")
        scope.cancel()
        silence.stop()
        screenReceiver?.let { unregisterReceiver(it) }
        screenReceiver = null
        session?.run {
            isActive = false
            release()
        }
        session = null
        super.onDestroy()
    }

    private fun describe(st: ConnState): String = when (st) {
        is ConnState.Idle -> "Idle (the connection was closed)"
        is ConnState.Connecting -> "Connecting"
        is ConnState.Ready -> "Ready"
        is ConnState.Failed -> "Failed: ${st.message}"
    }

    private fun statusText(st: ConnState, vol: VolumeInfo?): String = when (st) {
        is ConnState.Ready -> when {
            vol == null -> "● Connected"
            vol.muted -> "● 🔇 muted"
            else -> "● 🔊 ${vol.percent}%"
        }
        else -> "○ Reconnecting…"
    }

    private fun startForegroundCompat(n: Notification) {
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
        } else {
            startForeground(ID, n)
        }
    }

    private fun servicePending(act: String) = PendingIntent.getService(
        this,
        act.hashCode(),
        Intent(this, PlayerService::class.java).setAction(act),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    /** The notification's own layout: name, status and one big tap target per command. */
    private fun buttonsView(layout: Int, name: String, st: ConnState, vol: VolumeInfo?): android.widget.RemoteViews {
        val v = android.widget.RemoteViews(packageName, layout)
        v.setTextViewText(R.id.title, name.ifBlank { "EasyRemote" })
        v.setTextViewText(R.id.status, statusText(st, vol))
        val buttons = listOf(
            Triple(R.id.btn_rewind, ACTION_REWIND, "Rewind"),
            Triple(R.id.btn_play, ACTION_PLAY_PAUSE, "Play or pause"),
            Triple(R.id.btn_forward, ACTION_FORWARD, "Forward"),
            Triple(R.id.btn_close, ACTION_DISCONNECT, "Disconnect"),
            Triple(R.id.btn_vol_down, ACTION_VOLUME_DOWN, "Volume down"),
            Triple(R.id.btn_vol_up, ACTION_VOLUME_UP, "Volume up"),
            Triple(R.id.btn_mute, ACTION_MUTE, "Mute"),
        )
        for ((id, act, label) in buttons) {
            // not every button exists in both layouts
            try {
                v.setOnClickPendingIntent(id, servicePending(act))
                v.setContentDescription(id, label)
            } catch (_: Exception) {
            }
        }
        if (layout == R.layout.notif_expanded) {
            v.setTextViewText(R.id.btn_mute, if (vol?.muted == true) "🔈" else "🔇")
        }
        return v
    }

    private fun action(icon: Int, title: String, act: String): Notification.Action {
        val pi = PendingIntent.getService(
            this,
            act.hashCode(),
            Intent(this, PlayerService::class.java).setAction(act),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return Notification.Action.Builder(Icon.createWithResource(this, icon), title, pi).build()
    }

    private fun buildNotification(name: String, st: ConnState, vol: VolumeInfo?, phoneVolumeKeys: Boolean): Notification {
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val b = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_remote)
            .setContentTitle(name.ifBlank { "EasyRemote" })
            .setContentText(statusText(st, vol))
            .setContentIntent(open)
            .setLargeIcon(artwork())
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
        // big buttons in our own layout (a standard notification shows at most three small action buttons)
        b.setStyle(Notification.DecoratedCustomViewStyle())
        b.setCustomContentView(buttonsView(R.layout.notif_collapsed, name, st, vol))
        b.setCustomBigContentView(buttonsView(R.layout.notif_expanded, name, st, vol))
        if (Build.VERSION.SDK_INT >= 31) b.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        b.setCategory(Notification.CATEGORY_SERVICE)
        b.setDeleteIntent(
            PendingIntent.getService(
                this,
                ACTION_REPOST.hashCode(),
                Intent(this, PlayerService::class.java).setAction(ACTION_REPOST),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            ),
        )
        val n = b.build()
        n.flags = n.flags or Notification.FLAG_NO_CLEAR or Notification.FLAG_ONGOING_EVENT
        lastNotification = n
        return n
    }

    companion object {
        private const val CHANNEL = "player_v3"
        private val OLD_CHANNELS = listOf("player", "player_v2")
        private const val ID = 7
        private const val MAX_STEPS = 20
        private const val STEP = 5

        const val ACTION_REWIND = "com.artem.easyremote.REWIND"
        const val ACTION_FORWARD = "com.artem.easyremote.FORWARD"
        const val ACTION_PLAY_PAUSE = "com.artem.easyremote.PLAY_PAUSE"
        const val ACTION_VOLUME_DOWN = "com.artem.easyremote.VOLUME_DOWN"
        const val ACTION_VOLUME_UP = "com.artem.easyremote.VOLUME_UP"
        const val ACTION_MUTE = "com.artem.easyremote.MUTE"
        const val ACTION_DISCONNECT = "com.artem.easyremote.DISCONNECT"
        const val ACTION_REPOST = "com.artem.easyremote.REPOST"

        /** Starts (or refreshes) the player. Only from the foreground, and only if notifications are allowed. */
        fun start(context: Context): Boolean {
            if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) {
                RemoteHub.note("not started: notifications are blocked for the app")
                return false
            }
            return try {
                ContextCompat.startForegroundService(context, Intent(context, PlayerService::class.java))
                RemoteHub.note("start requested")
                true
            } catch (e: Exception) {
                RemoteHub.note("start refused: ${e.javaClass.simpleName}: ${e.message}")
                false
            }
        }

        /** Settings: shows the player for a minute with no PC connected, to see whether Android displays it. */
        fun startTest(context: Context): Boolean {
            RemoteHub.testUntil = System.currentTimeMillis() + 60_000
            RemoteHub.note("test: showing the player for 60 s")
            return start(context)
        }

        fun stop(context: Context) {
            RemoteHub.note("stop requested by the app")
            context.stopService(Intent(context, PlayerService::class.java))
        }
    }
}
