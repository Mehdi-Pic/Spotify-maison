package com.mediadrop.music.playback

import android.app.PendingIntent
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.annotation.OptIn
import androidx.core.net.toUri
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.Timeline
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.ShuffleOrder.DefaultShuffleOrder
import androidx.media3.session.DefaultMediaNotificationProvider
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.mediadrop.music.MainActivity
import com.mediadrop.music.MusicApp
import com.mediadrop.music.R
import com.mediadrop.music.data.Track
import com.mediadrop.music.widget.MusicWidget
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.guava.future
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import kotlin.random.Random

/** Background playback: ExoPlayer wrapped in a MediaSession (notification, lock screen, headset). */
@OptIn(UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private var session: MediaSession? = null
    private lateinit var player: ExoPlayer
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val app get() = application as MusicApp
    private val handler = Handler(Looper.getMainLooper())
    private val queueFile by lazy { File(filesDir, "queue.json") }

    /** Set when the app starts a new queue: only then is the shuffle order rebuilt. */
    private var freshQueue = false
    /** True while the saved queue is being put back: no reshuffle, no save. */
    private var restoring = false
    /**
     * Hidden songs that are playing (newly hidden, or a tapped hidden song that starts a queue):
     * these exact queue items leave the queue once they are no longer the current item. Items,
     * not paths, so a copy the user adds with Play next / Add to queue is not dropped with them.
     */
    private val removeAfterCurrent = ArrayList<MediaItem>()
    private var knownHidden: Set<String>? = null

    // Same loudness for every song, times the sleep timer's fade-out.
    private var normVolume = 1f
    private var fade = 1f

    // Play counts: time heard of the current item.
    private var itemPath: String? = null
    private var itemHeard = 0L
    private var itemCounted = false
    /** Changes with each item played: one entry of the listening history each. */
    private var itemSession = 0L
    private var pendingMs = 0L
    private var playingSince = 0L

    private val tick = object : Runnable {
        override fun run() {
            commitStats()
            saveQueue()
            if (player.isPlaying) handler.postDelayed(this, 15_000)
        }
    }

    override fun onCreate() {
        super.onCreate()
        player = ExoPlayer.Builder(this)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(C.USAGE_MEDIA)
                    .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
                    .build(),
                /* handleAudioFocus = */ true
            )
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_LOCAL)
            .build()
        player.addListener(object : Player.Listener {
            override fun onEvents(player: Player, events: Player.Events) = updateSongsInPlayer()

            override fun onPlayerError(error: PlaybackException) {
                // Skip unplayable (corrupt or missing) files instead of stopping.
                Log.w(TAG, "Playback error on ${player.currentMediaItem?.mediaId}", error)
                if (player.hasNextMediaItem()) {
                    player.seekToNextMediaItem()
                    player.prepare()
                    player.play()
                }
            }

            override fun onShuffleModeEnabledChanged(shuffleModeEnabled: Boolean) {
                if (shuffleModeEnabled && !restoring) shuffleFromCurrent(player)
                saveQueue()
            }

            override fun onRepeatModeChanged(repeatMode: Int) = saveQueue()

            /** A place picked while paused is kept too: no other event follows it. */
            override fun onPositionDiscontinuity(old: Player.PositionInfo, new: Player.PositionInfo, reason: Int) {
                if (reason == Player.DISCONTINUITY_REASON_SEEK) saveQueue()
            }

            override fun onPlaylistMetadataChanged(mediaMetadata: MediaMetadata) {
                // The app sets new playlist metadata right before each new queue.
                if (!restoring) freshQueue = true
            }

            override fun onTimelineChanged(timeline: Timeline, reason: Int) {
                if (reason != Player.TIMELINE_CHANGE_REASON_PLAYLIST_CHANGED) return
                saveQueue()
                // A new queue was set while shuffle is on: make the start track first in the
                // shuffle order so no song is skipped when repeat is off. Edits to the current
                // queue (play next, hide, delete) keep their order.
                val fresh = freshQueue
                freshQueue = false
                if (!fresh) return
                removeAfterCurrent.clear()
                // A tapped hidden song plays first, once: it leaves the queue when it ends, so
                // repeat and shuffle never pick it again.
                val hidden = knownHidden ?: app.marks.hidden.value
                player.currentMediaItem?.takeIf { it.mediaId in hidden }?.let { removeAfterCurrent.add(it) }
                if (player.shuffleModeEnabled && !timeline.isEmpty &&
                    timeline.getFirstWindowIndex(true) != player.currentMediaItemIndex
                ) shuffleFromCurrent(player)
            }

            override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
                if (removeAfterCurrent.isNotEmpty()) handler.post { dropFinishedHidden(player) }
                commitStats()
                itemPath = mediaItem?.mediaId
                itemHeard = 0
                itemCounted = false
                itemSession++
                updateVolume()
                saveQueue()
                updateWidget()
            }

            override fun onIsPlayingChanged(isPlaying: Boolean) {
                commitStats()
                playingSince = if (isPlaying) SystemClock.elapsedRealtime() else 0
                if (itemPath == null) itemPath = player.currentMediaItem?.mediaId
                handler.removeCallbacks(tick)
                if (isPlaying) handler.postDelayed(tick, 15_000)
                saveQueue()
                updateWidget()
            }

            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                // "End of song" sleep timer: the player paused at the end of the song.
                if (!playWhenReady && reason == Player.PLAY_WHEN_READY_CHANGE_REASON_END_OF_MEDIA_ITEM &&
                    app.sleepTimer.state.value == SleepTimer.State.EndOfSong
                ) app.sleepTimer.cancel()
                updateWidget()
            }
        })
        scope.launch {
            // Wait for the library: before it is read, every song looks "not hidden".
            app.repository.ready.first { it }
            app.marks.hidden.collect { hidden -> onHiddenChanged(player, hidden) }
        }
        scope.launch { app.repository.library.collect { refreshQueue() } }
        scope.launch { app.sleepTimer.state.collect(::applySleep) }
        scope.launch { app.prefs.normalize.collect { updateVolume() } }

        val openApp = PendingIntent.getActivity(
            this, 0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        session = MediaSession.Builder(this, player)
            .setSessionActivity(openApp)
            .setCallback(object : MediaSession.Callback {
                override fun onAddMediaItems(
                    mediaSession: MediaSession,
                    controller: MediaSession.ControllerInfo,
                    mediaItems: MutableList<MediaItem>,
                ): ListenableFuture<MutableList<MediaItem>> =
                    Futures.immediateFuture(mediaItems.map(::resolve).toMutableList())

                override fun onConnect(
                    session: MediaSession,
                    controller: MediaSession.ControllerInfo,
                ): MediaSession.ConnectionResult {
                    val base = super.onConnect(session, controller)
                    // Queue edits are offered to this app's own controllers only.
                    if (controller.packageName != packageName || !base.isAccepted) return base
                    return MediaSession.ConnectionResult.accept(
                        base.availableSessionCommands.buildUpon().apply {
                            CUSTOM_ACTIONS.forEach { add(SessionCommand(it, Bundle.EMPTY)) }
                        }.build(),
                        base.availablePlayerCommands,
                    )
                }

                override fun onCustomCommand(
                    session: MediaSession,
                    controller: MediaSession.ControllerInfo,
                    customCommand: SessionCommand,
                    args: Bundle,
                ): ListenableFuture<SessionResult> {
                    val path = args.getString(KEY_PATH)
                    val ok = when (customCommand.customAction) {
                        ACTION_ENQUEUE -> path != null && enqueue(player, path, args.getBoolean(KEY_NEXT))
                        ACTION_REMOVE -> path != null && run { remove(player, path); true }
                        ACTION_QUEUE_MOVE -> moveUpcoming(args.getInt(KEY_FROM), args.getInt(KEY_TO))
                        ACTION_QUEUE_REMOVE -> removeUpcoming(args.getInt(KEY_FROM))
                        ACTION_QUEUE_CLEAR -> { clearUpcoming(); true }
                        else -> false
                    }
                    return Futures.immediateFuture(
                        SessionResult(if (ok) SessionResult.RESULT_SUCCESS else SessionResult.RESULT_ERROR_BAD_VALUE)
                    )
                }

                /** Headset or Bluetooth "play" while nothing is loaded: the last queue. */
                override fun onPlaybackResumption(
                    mediaSession: MediaSession,
                    controller: MediaSession.ControllerInfo,
                ): ListenableFuture<MediaSession.MediaItemsWithStartPosition> = scope.future {
                    if (player.mediaItemCount == 0) restore()
                    if (player.mediaItemCount == 0) throw UnsupportedOperationException("Nothing to resume")
                    MediaSession.MediaItemsWithStartPosition(
                        (0 until player.mediaItemCount).map { player.getMediaItemAt(it) },
                        player.currentMediaItemIndex, player.currentPosition,
                    )
                }
            })
            .build()

        // An idle (stopped) player has nothing to control: no notification for it.
        setShowNotificationForIdlePlayer(SHOW_NOTIFICATION_FOR_IDLE_PLAYER_NEVER)
        setMediaNotificationProvider(
            DefaultMediaNotificationProvider.Builder(this).build().apply {
                setSmallIcon(R.drawable.ic_notification)
            }
        )
        // The last queue comes back, paused (idle: no notification until play).
        scope.launch { restore() }
    }

    // ---- Saved queue -------------------------------------------------------------------------

    private fun saveQueue() {
        if (restoring || !::player.isInitialized) return
        val n = player.mediaItemCount
        // An empty player keeps the last queue on disk, for the next start.
        if (n == 0) return
        try {
            val o = JSONObject()
            o.put("ids", JSONArray((0 until n).map { player.getMediaItemAt(it).mediaId }))
            o.put("index", player.currentMediaItemIndex)
            o.put("pos", player.currentPosition.coerceAtLeast(0))
            o.put("shuffle", player.shuffleModeEnabled)
            o.put("repeat", player.repeatMode)
            o.put("order", JSONArray(shuffleOrderOf(player)))
            o.put("from", player.playlistMetadata.description?.toString() ?: "")
            queueFile.writeText(o.toString())
        } catch (e: Exception) {
            Log.w(TAG, "Could not save the queue", e)
        }
    }

    /** Puts the saved queue back (paused), unless something is already playing. */
    private suspend fun restore() {
        val saved = withContext(Dispatchers.IO) {
            runCatching { JSONObject(queueFile.readText()) }.getOrNull()
        } ?: return
        app.repository.loadCache(app.prefs.root.value)
        if (player.mediaItemCount > 0) return
        val lib = app.repository.library.value
        val ids = saved.getJSONArray("ids").let { a -> List(a.length()) { a.getString(it) } }
        val kept = ids.indices.filter { ids[it] in lib.tracks || File(ids[it]).exists() }
        if (kept.isEmpty()) return
        val items = kept.map { i -> lib.tracks[ids[i]]?.toMediaItem() ?: resolve(MediaItem.Builder().setMediaId(ids[i]).build()) }
        val oldIndex = saved.optInt("index")
        val index = kept.indexOf(oldIndex).let { if (it < 0) 0 else it }
        val pos = if (kept.indexOf(oldIndex) >= 0) saved.optLong("pos") else 0L
        restoring = true
        try {
            player.playlistMetadata = MediaMetadata.Builder()
                .setDescription(saved.optString("from")).setSubtitle("restored").build()
            player.setMediaItems(items, index, pos)
            player.repeatMode = saved.optInt("repeat", Player.REPEAT_MODE_OFF)
            player.shuffleModeEnabled = saved.optBoolean("shuffle")
            if (player.shuffleModeEnabled) {
                val order = saved.optJSONArray("order")?.let { a -> List(a.length()) { a.getInt(it) } }
                // Same items as saved: same order. Otherwise a fresh order from the current song.
                if (order != null && kept.size == ids.size && order.size == ids.size) {
                    player.setShuffleOrder(DefaultShuffleOrder(order.toIntArray(), Random.nextLong()))
                } else shuffleFromCurrent(player)
            }
        } finally {
            restoring = false
        }
        itemPath = player.currentMediaItem?.mediaId
        updateVolume()
        updateWidget()
        Log.i(TAG, "Queue restored: ${items.size} songs, item $index at ${pos / 1000}s")
    }

    private fun updateSongsInPlayer() {
        val open = if (player.playbackState == Player.STATE_IDLE || player.mediaItemCount == 0) emptySet()
        else listOf(player.currentMediaItemIndex, player.nextMediaItemIndex)
            .filter { it in 0 until player.mediaItemCount }
            .mapTo(HashSet()) { player.getMediaItemAt(it).mediaId }
        app.setSongsInPlayer(open)
    }

    /** Queued songs show the album and cover the library has now (the sound goes on). */
    private fun refreshQueue() {
        for (i in 0 until player.mediaItemCount) {
            val item = player.getMediaItemAt(i)
            val now = track(item.mediaId)?.toMediaItem() ?: continue
            val (a, b) = item.mediaMetadata to now.mediaMetadata
            if (a.artworkUri == b.artworkUri && a.albumTitle?.toString() == b.albumTitle?.toString()) continue
            if (removeAfterCurrent.any { it === item }) continue
            player.replaceMediaItem(i, item.buildUpon().setMediaMetadata(b).build())
        }
    }

    // ---- Queue edits -------------------------------------------------------------------------

    /** Shuffle order = current item first, then every other item shuffled (see [Shuffle]). */
    private fun shuffleFromCurrent(player: ExoPlayer) {
        val n = player.mediaItemCount
        if (n < 2) return
        val cur = player.currentMediaItemIndex.coerceIn(0, n - 1)
        val order = app.shuffleOrder((0 until n).map { track(player.getMediaItemAt(it).mediaId) }, cur)
        player.setShuffleOrder(DefaultShuffleOrder(order, Random.nextLong()))
    }

    /**
     * Play next ([next]) or add to queue. With nothing to continue (empty or finished queue)
     * the song plays now. With shuffle on it is placed right after the current song (play next)
     * or last (add to queue) in the shuffle order too.
     */
    private fun enqueue(player: ExoPlayer, path: String, next: Boolean): Boolean {
        val track = app.repository.library.value.tracks[path] ?: return false
        val item = resolve(track.toMediaItem())
        if (player.mediaItemCount == 0 || player.playbackState == Player.STATE_ENDED) {
            // Nothing to continue: this song alone becomes the queue, so a finished (shuffled)
            // queue does not resume after it.
            player.playlistMetadata = MediaMetadata.EMPTY
            player.setMediaItem(item)
            player.prepare()
            player.play()
            return true
        }
        val idx = if (next) player.currentMediaItemIndex + 1 else player.mediaItemCount
        player.addMediaItem(idx, item)
        if (player.shuffleModeEnabled) {
            val order = shuffleOrderOf(player).filter { it != idx }.toMutableList()
            val pos = if (next) order.indexOf(player.currentMediaItemIndex) + 1 else order.size
            order.add(pos.coerceIn(0, order.size), idx)
            player.setShuffleOrder(DefaultShuffleOrder(order.toIntArray(), Random.nextLong()))
        }
        return true
    }

    private fun shuffleOrderOf(player: Player): List<Int> {
        val tl = player.currentTimeline
        val order = ArrayList<Int>(tl.windowCount)
        var i = tl.getFirstWindowIndex(true)
        while (i != C.INDEX_UNSET) {
            order.add(i)
            i = tl.getNextWindowIndex(i, Player.REPEAT_MODE_OFF, true)
        }
        return order
    }

    /** Item indices in the order they play (the shuffle order when shuffle is on). */
    private fun playOrder(): List<Int> =
        if (player.shuffleModeEnabled) shuffleOrderOf(player) else (0 until player.mediaItemCount).toList()

    /** Moves the song at [from] to [to]; both count from the song after the current one. */
    private fun moveUpcoming(from: Int, to: Int): Boolean {
        val order = playOrder()
        val c = order.indexOf(player.currentMediaItemIndex)
        val a = c + 1 + from
        val b = c + 1 + to
        if (c < 0 || a !in order.indices || b !in order.indices || a == b) return a == b
        if (!player.shuffleModeEnabled) {
            player.moveMediaItem(a, b)
        } else {
            val l = order.toMutableList()
            l.add(b, l.removeAt(a))
            player.setShuffleOrder(DefaultShuffleOrder(l.toIntArray(), Random.nextLong()))
        }
        return true
    }

    private fun removeUpcoming(pos: Int): Boolean {
        val order = playOrder()
        val c = order.indexOf(player.currentMediaItemIndex)
        val idx = order.getOrNull(c + 1 + pos) ?: return false
        player.removeMediaItem(idx)
        return true
    }

    private fun clearUpcoming() {
        val order = playOrder()
        val c = order.indexOf(player.currentMediaItemIndex)
        order.drop(c + 1).sortedDescending().forEach { player.removeMediaItem(it) }
    }

    /** A deleted file: goes out of the queue now, skipping ahead first when it is playing. */
    private fun remove(player: Player, path: String) {
        removeAfterCurrent.removeAll { it.mediaId == path }
        if (player.currentMediaItem?.mediaId == path && player.hasNextMediaItem()) player.seekToNextMediaItem()
        removeItems(player, keepCurrent = false) { it == path }
        if (player.mediaItemCount == 0) player.stop()
    }

    /** Newly hidden songs leave the queue; the one playing stays until it ends or is skipped. */
    private fun onHiddenChanged(player: Player, hidden: Set<String>) {
        val before = knownHidden
        knownHidden = hidden
        removeAfterCurrent.retainAll { it.mediaId in hidden }
        if (before == null) return
        val added = hidden - before
        if (added.isEmpty()) return
        removeItems(player, keepCurrent = true) { it in added }
        player.currentMediaItem?.takeIf { it.mediaId in added && removeAfterCurrent.none { c -> c === it } }
            ?.let { removeAfterCurrent.add(it) }
    }

    private fun dropFinishedHidden(player: Player) {
        val current = player.currentMediaItem
        val drop = removeAfterCurrent.filter { it !== current }
        if (drop.isEmpty()) return
        removeAfterCurrent.removeAll { it !== current }
        for (i in player.mediaItemCount - 1 downTo 0) {
            if (i == player.currentMediaItemIndex) continue
            val item = player.getMediaItemAt(i)
            if (drop.any { it === item }) player.removeMediaItem(i)
        }
    }

    private fun removeItems(player: Player, keepCurrent: Boolean, match: (String) -> Boolean) {
        for (i in player.mediaItemCount - 1 downTo 0) {
            if (keepCurrent && i == player.currentMediaItemIndex) continue
            if (match(player.getMediaItemAt(i).mediaId)) player.removeMediaItem(i)
        }
    }

    /** Media IDs are file paths; rebuild the playable URI on the session side. */
    private fun resolve(item: MediaItem): MediaItem =
        if (item.localConfiguration != null) item
        else item.buildUpon().setUri(File(item.mediaId).toUri()).build()

    private fun track(path: String?): Track? = path?.let { app.repository.library.value.tracks[it] }

    // ---- Volume: normalization and sleep fade ------------------------------------------------

    private fun applyVolume() {
        player.volume = (normVolume * fade).coerceIn(0f, 1f)
    }

    /** Turns loud songs down to the common level; a song not measured yet is measured now. */
    private fun updateVolume() {
        if (!::player.isInitialized) return
        val t = track(player.currentMediaItem?.mediaId)
        if (!app.prefs.normalize.value || t == null) {
            normVolume = 1f
            applyVolume()
            return
        }
        val v = app.loudness.volumeFor(t)
        if (v != null) {
            normVolume = v
            applyVolume()
        } else {
            app.loudness.measureNow(t) { if (player.currentMediaItem?.mediaId == t.path) updateVolume() }
        }
        // Have the next song ready too.
        val next = player.nextMediaItemIndex.takeIf { it != C.INDEX_UNSET }
            ?.let { track(player.getMediaItemAt(it).mediaId) }
        if (next != null && app.loudness.volumeFor(next) == null) app.loudness.measureNow(next) {}
    }

    private var fadeRunnable: Runnable? = null
    private val sleepRunnable = Runnable { fadeOutAndPause() }

    private fun applySleep(state: SleepTimer.State?) {
        handler.removeCallbacks(sleepRunnable)
        fadeRunnable?.let { handler.removeCallbacks(it) }
        fadeRunnable = null
        if (fade != 1f) { fade = 1f; applyVolume() }
        player.pauseAtEndOfMediaItems = state == SleepTimer.State.EndOfSong
        if (state is SleepTimer.State.At) {
            handler.postDelayed(sleepRunnable, (state.endsAt - System.currentTimeMillis()).coerceAtLeast(0))
        }
    }

    /** The sleep timer ran out: the music fades out over 8 seconds, then pauses. */
    private fun fadeOutAndPause() {
        var step = 0
        val r = object : Runnable {
            override fun run() {
                step++
                fade = 1f - step / 16f
                applyVolume()
                if (step >= 16) {
                    player.pause()
                    app.sleepTimer.cancel()
                } else handler.postDelayed(this, 500)
            }
        }
        fadeRunnable = r
        handler.post(r)
    }

    // ---- Play counts -------------------------------------------------------------------------

    private fun commitStats() {
        if (playingSince > 0) {
            val now = SystemClock.elapsedRealtime()
            val d = now - playingSince
            playingSince = now
            itemHeard += d
            pendingMs += d
        }
        val t = track(itemPath) ?: run { pendingMs = 0; return }
        val needed = minOf(30_000L, t.durationMs / 2).coerceAtLeast(5_000L)
        val count = !itemCounted && itemHeard >= needed
        if (count) itemCounted = true
        if (pendingMs > 0 || count) {
            val ms = pendingMs
            pendingMs = 0
            val key = t.key
            val session = itemSession
            scope.launch(Dispatchers.IO) { app.stats.record(key, ms, count, session) }
        }
    }

    // ---- Widget ------------------------------------------------------------------------------

    private fun updateWidget() {
        if (!::player.isInitialized) return
        app.playing = player.playWhenReady
        MusicWidget.update(this, track(player.currentMediaItem?.mediaId), player.playWhenReady)
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    override fun onTaskRemoved(rootIntent: Intent?) {
        val player = session?.player
        Log.i(TAG, "Task removed: playWhenReady=${player?.playWhenReady} items=${player?.mediaItemCount}")
        saveQueue()
        commitStats()
        if (player == null || !player.playWhenReady || player.mediaItemCount == 0) {
            // Swiped away while paused/idle: end the session's playback like closing the app.
            // An empty player never shows a notification, even while a controller is still bound.
            // The queue stays saved: it comes back next time.
            player?.stop()
            player?.clearMediaItems()
            pauseAllPlayersAndStopSelf()
            // If a controller is still bound the service lives on and Media3 can leave a blank
            // notification behind; remove it once the player is confirmed empty.
            handler.postDelayed({
                if (session?.player?.mediaItemCount ?: 0 == 0) {
                    getSystemService(android.app.NotificationManager::class.java)
                        ?.cancel(DefaultMediaNotificationProvider.DEFAULT_NOTIFICATION_ID)
                }
            }, 1500)
        }
    }

    override fun onDestroy() {
        if (::player.isInitialized) {
            saveQueue()
            commitStats()
        }
        handler.removeCallbacksAndMessages(null)
        scope.cancel()
        session?.run {
            player.release()
            release()
        }
        session = null
        app.playing = false
        app.setSongsInPlayer(emptySet())
        MusicWidget.update(this, null, false)
        super.onDestroy()
    }

    companion object {
        private const val TAG = "PlaybackService"
        const val ACTION_ENQUEUE = "com.mediadrop.music.ENQUEUE"
        const val ACTION_REMOVE = "com.mediadrop.music.REMOVE"
        const val ACTION_QUEUE_MOVE = "com.mediadrop.music.QUEUE_MOVE"
        const val ACTION_QUEUE_REMOVE = "com.mediadrop.music.QUEUE_REMOVE"
        const val ACTION_QUEUE_CLEAR = "com.mediadrop.music.QUEUE_CLEAR"
        private val CUSTOM_ACTIONS = listOf(ACTION_ENQUEUE, ACTION_REMOVE, ACTION_QUEUE_MOVE, ACTION_QUEUE_REMOVE, ACTION_QUEUE_CLEAR)
        const val KEY_PATH = "path"
        const val KEY_NEXT = "next"
        const val KEY_FROM = "from"
        const val KEY_TO = "to"
    }
}
