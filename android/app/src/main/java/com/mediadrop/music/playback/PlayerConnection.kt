package com.mediadrop.music.playback

import android.content.ComponentName
import android.content.Context
import android.os.Bundle
import android.util.Log
import androidx.core.net.toUri
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.common.Timeline
import androidx.media3.session.MediaController
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionToken
import com.mediadrop.music.data.CoverProvider
import com.mediadrop.music.data.CoverStore
import com.mediadrop.music.data.Track
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.guava.await
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.File

data class PlayerState(
    val currentPath: String? = null,
    val isPlaying: Boolean = false,
    val playWhenReady: Boolean = false,
    val positionMs: Long = 0,
    val durationMs: Long = 0,
    val shuffle: Boolean = false,
    val repeatMode: Int = Player.REPEAT_MODE_OFF,
    /** Media IDs (file paths) of the upcoming items, in play order, after the current one. */
    val upNext: List<String> = emptyList(),
    /** Queue index of each [upNext] item (a stable id while the queue is not edited). */
    val upNextIndices: List<Int> = emptyList(),
    val queueIds: List<String> = emptyList(),
    /** Playlist id the queue was started from (kept in the session, so it survives the UI). */
    val playingFrom: String? = null,
)

/** App-side handle on the [PlaybackService] through a MediaController. */
class PlayerConnection(
    private val context: Context,
    private val covers: CoverStore,
    /** The song a shuffled queue starts with when the user picked none. */
    private val shuffleStart: (List<Track>) -> Int = { it.indices.random() },
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var controller: MediaController? = null
    private val pending = ArrayList<(MediaController) -> Unit>()
    private var connecting = false
    /** True while the UI is visible; the controller is released when the app goes to background. */
    private var wanted = false
    private var pollJob: kotlinx.coroutines.Job? = null

    private val _state = MutableStateFlow(PlayerState())
    val state: StateFlow<PlayerState> = _state.asStateFlow()

    private val listener = object : Player.Listener {
        override fun onEvents(player: Player, events: Player.Events) = refresh()
    }

    fun connect() {
        wanted = true
        if (controller != null || connecting) return
        connecting = true
        scope.launch {
            try {
                val token = SessionToken(context, ComponentName(context, PlaybackService::class.java))
                val c = MediaController.Builder(context, token)
                    .setListener(object : MediaController.Listener {
                        override fun onDisconnected(controller: MediaController) {
                            if (this@PlayerConnection.controller === controller) {
                                this@PlayerConnection.controller = null
                            }
                        }
                    })
                    .buildAsync().await()
                if (!wanted && pending.isEmpty()) {
                    c.release()
                    return@launch
                }
                controller = c
                c.addListener(listener)
                refresh()
                pending.forEach { it(c) }
                pending.clear()
                pollJob?.cancel()
                pollJob = pollPosition()
            } catch (e: Exception) {
                Log.e(TAG, "Controller connection failed", e)
            } finally {
                connecting = false
            }
        }
    }

    /** Releases the controller so the service can stop when nothing is playing. */
    fun disconnect() {
        wanted = false
        pollJob?.cancel()
        pollJob = null
        val c = controller ?: return
        controller = null
        c.removeListener(listener)
        c.release()
    }

    private fun withController(block: (MediaController) -> Unit) {
        val c = controller
        if (c != null) block(c) else {
            pending.add(block)
            connect()
        }
    }

    private fun pollPosition() = scope.launch {
        while (isActive) {
            val c = controller ?: break
            if (c.isPlaying) {
                _state.value = _state.value.copy(
                    positionMs = c.currentPosition.coerceAtLeast(0),
                    durationMs = c.duration.takeIf { it != C.TIME_UNSET } ?: _state.value.durationMs,
                )
            }
            delay(400)
        }
    }

    private fun refresh() {
        val c = controller ?: return
        val timeline = c.currentTimeline
        val ids = ArrayList<String>(timeline.windowCount)
        val window = Timeline.Window()
        for (i in 0 until timeline.windowCount) ids.add(timeline.getWindow(i, window).mediaItem.mediaId)
        val upNext = ArrayList<String>()
        val upNextIdx = ArrayList<Int>()
        if (!timeline.isEmpty) {
            var idx = timeline.getNextWindowIndex(
                c.currentMediaItemIndex, Player.REPEAT_MODE_OFF, c.shuffleModeEnabled
            )
            while (idx != C.INDEX_UNSET && upNext.size < 500) {
                upNext.add(ids[idx])
                upNextIdx.add(idx)
                idx = timeline.getNextWindowIndex(idx, Player.REPEAT_MODE_OFF, c.shuffleModeEnabled)
            }
        }
        _state.value = PlayerState(
            currentPath = c.currentMediaItem?.mediaId,
            isPlaying = c.isPlaying,
            playWhenReady = c.playWhenReady,
            positionMs = c.currentPosition.coerceAtLeast(0),
            durationMs = c.duration.takeIf { it != C.TIME_UNSET && it > 0 } ?: 0,
            shuffle = c.shuffleModeEnabled,
            repeatMode = c.repeatMode,
            upNext = upNext,
            upNextIndices = upNextIdx,
            queueIds = ids,
            playingFrom = if (ids.isEmpty()) null
            else c.playlistMetadata.description?.toString()
                ?.takeIf { it.startsWith(FROM_PREFIX) }?.removePrefix(FROM_PREFIX)?.ifEmpty { null },
        )
    }

    /**
     * Replaces the queue with [tracks]. The player's own shuffle setting is kept; with shuffle on,
     * the service puts the start track first and shuffles the rest (startIndex < 0 = random start).
     */
    fun playTracks(tracks: List<Track>, startIndex: Int, fromId: String?) {
        if (tracks.isEmpty()) return
        withController { c ->
            val items = tracks.map { it.toMediaItem() }
            val start = if (startIndex < 0) shuffleStart(tracks).coerceIn(tracks.indices) else startIndex.coerceIn(tracks.indices)
            // MediaMetadata.equals() ignores extras, so the id goes in a compared field. The
            // subtitle changes every time: it tells the service a new queue follows.
            c.playlistMetadata = MediaMetadata.Builder()
                .setDescription(FROM_PREFIX + (fromId ?: ""))
                .setSubtitle(System.nanoTime().toString())
                .build()
            c.setMediaItems(items, start, 0L)
            c.prepare()
            c.play()
        }
    }

    fun togglePlay() = withController { c ->
        if (c.playbackState == Player.STATE_IDLE) c.prepare()
        if (c.playbackState == Player.STATE_ENDED) c.seekTo(c.currentMediaItemIndex, 0)
        if (c.playWhenReady) c.pause() else c.play()
    }

    fun pause() = withController { it.pause() }
    fun next() = withController { it.seekToNext() }
    fun previous() = withController { it.seekToPrevious() }
    fun seekTo(ms: Long) = withController {
        // With the item: a plain seek is refused, silently, until the song has been prepared.
        it.seekTo(it.currentMediaItemIndex, ms)
        _state.value = _state.value.copy(positionMs = ms)
    }

    fun toggleShuffle() = withController { it.shuffleModeEnabled = !it.shuffleModeEnabled }

    fun cycleRepeat() = withController {
        it.repeatMode = when (it.repeatMode) {
            Player.REPEAT_MODE_OFF -> Player.REPEAT_MODE_ALL
            Player.REPEAT_MODE_ALL -> Player.REPEAT_MODE_ONE
            else -> Player.REPEAT_MODE_OFF
        }
    }

    /** Jumps to the queue item with this media ID. */
    fun playQueueItem(path: String) = withController { c ->
        val idx = _state.value.queueIds.indexOf(path)
        if (idx >= 0) {
            c.seekTo(idx, 0)
            c.play()
        }
    }

    /** Inserts [track] after the current song, or plays it now when nothing is queued. */
    fun playNext(track: Track) = enqueue(track, next = true)

    /** Appends [track] to the queue, or plays it now when nothing is queued. */
    fun addToQueue(track: Track) = enqueue(track, next = false)

    private fun enqueue(track: Track, next: Boolean) = withController { c ->
        c.sendCustomCommand(
            SessionCommand(PlaybackService.ACTION_ENQUEUE, Bundle.EMPTY),
            Bundle().apply {
                putString(PlaybackService.KEY_PATH, track.path)
                putBoolean(PlaybackService.KEY_NEXT, next)
            }
        )
    }

    /** Moves an upcoming song; positions count from the song after the current one. */
    fun moveUpcoming(from: Int, to: Int) = custom(PlaybackService.ACTION_QUEUE_MOVE) {
        putInt(PlaybackService.KEY_FROM, from)
        putInt(PlaybackService.KEY_TO, to)
    }

    fun removeUpcoming(pos: Int) = custom(PlaybackService.ACTION_QUEUE_REMOVE) {
        putInt(PlaybackService.KEY_FROM, pos)
    }

    fun clearUpcoming() = custom(PlaybackService.ACTION_QUEUE_CLEAR) {}

    private fun custom(action: String, args: Bundle.() -> Unit) = withController { c ->
        c.sendCustomCommand(SessionCommand(action, Bundle.EMPTY), Bundle().apply(args))
    }

    /** Takes a deleted file out of the queue (skipping to the next song if it is playing). */
    fun removeFromQueue(path: String) = withController { c ->
        c.sendCustomCommand(
            SessionCommand(PlaybackService.ACTION_REMOVE, Bundle.EMPTY),
            Bundle().apply { putString(PlaybackService.KEY_PATH, path) }
        )
    }

    companion object {
        private const val TAG = "PlayerConnection"
        private const val FROM_PREFIX = "mediadrop:from:"
    }
}

/** Queue item for a track; the media ID is the file path. */
fun Track.toMediaItem(): MediaItem {
    val meta = MediaMetadata.Builder()
        .setTitle(title)
        .setArtist(artist)
        .setAlbumTitle(album.ifEmpty { null })
        .setArtworkUri(coverKey?.let { CoverProvider.uri(it) })
        .setDurationMs(durationMs.takeIf { it > 0 })
        .setIsPlayable(true)
        .setIsBrowsable(false)
        .setExtras(Bundle())
        .build()
    return MediaItem.Builder()
        .setMediaId(path)
        .setUri(File(path).toUri())
        .setMediaMetadata(meta)
        .build()
}
