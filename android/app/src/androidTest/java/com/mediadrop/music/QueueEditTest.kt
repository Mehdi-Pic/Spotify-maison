package com.mediadrop.music

import android.content.ComponentName
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import androidx.media3.common.C
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import androidx.media3.session.SessionToken
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.mediadrop.music.data.TrackDeleter
import com.mediadrop.music.playback.PlaybackService
import com.mediadrop.music.playback.toMediaItem
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Service-side queue edits (play next, add to queue, hide, delete) and the MediaStore delete request. */
@RunWith(AndroidJUnit4::class)
class QueueEditTest {
    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val app = ctx.applicationContext as MusicApp
    private val thread = HandlerThread("ctl").apply { start() }
    private val handler = Handler(thread.looper)
    private lateinit var c: MediaController
    private val hiddenBefore = app.marks.hidden.value

    private fun <T> on(block: () -> T): T {
        var r: Result<T>? = null
        val l = CountDownLatch(1)
        handler.post { r = runCatching(block); l.countDown() }
        l.await(10, TimeUnit.SECONDS)
        return r!!.getOrThrow()
    }

    /** Main-thread call (prefs flows are collected by the service on the main thread). */
    private fun onMain(block: () -> Unit) = InstrumentationRegistry.getInstrumentation().runOnMainSync(block)

    private val tracks by lazy {
        runBlocking { app.repository.rescan(app.prefs.root.value) }
        app.repository.library.value.allTracks.filter { it.path !in hiddenBefore }.take(10)
    }

    @Before
    fun setUp() {
        assertEquals(10, tracks.size)
        val token = SessionToken(ctx, ComponentName(ctx, PlaybackService::class.java))
        c = on { MediaController.Builder(ctx, token).setApplicationLooper(thread.looper).buildAsync() }
            .get(10, TimeUnit.SECONDS)
    }

    @After
    fun tearDown() {
        onMain { tracks.forEach { if (it.path !in hiddenBefore) app.marks.setHidden(it.path, false) } }
        on { c.shuffleModeEnabled = false; c.clearMediaItems(); c.stop(); c.volume = 1f; c.release() }
    }

    private fun startQueue(shuffle: Boolean, start: Int = 0) {
        on {
            c.volume = 0f
            c.shuffleModeEnabled = shuffle
            c.repeatMode = Player.REPEAT_MODE_OFF
            c.playlistMetadata = MediaMetadata.Builder().setDescription("mediadrop:from:test")
                .setSubtitle(System.nanoTime().toString()).build()
            c.setMediaItems(tracks.map { it.toMediaItem() }, start, 0)
            c.prepare()
        }
        Thread.sleep(800)
    }

    private fun ids() = on { (0 until c.mediaItemCount).map { c.getMediaItemAt(it).mediaId } }

    /** Paths in play order, starting with the current item. */
    private fun playOrder() = on {
        val tl = c.currentTimeline
        val out = ArrayList<String>()
        var i = c.currentMediaItemIndex
        while (i != C.INDEX_UNSET) {
            out.add(c.getMediaItemAt(i).mediaId)
            i = tl.getNextWindowIndex(i, Player.REPEAT_MODE_OFF, c.shuffleModeEnabled)
        }
        out
    }

    private fun command(action: String, path: String, next: Boolean = false): Int = on {
        c.sendCustomCommand(
            SessionCommand(action, Bundle.EMPTY),
            Bundle().apply {
                putString(PlaybackService.KEY_PATH, path)
                putBoolean(PlaybackService.KEY_NEXT, next)
            }
        )
    }.get(10, TimeUnit.SECONDS).resultCode.also { Thread.sleep(400) }

    @Test
    fun playNextAndAddToQueueWithShuffle() {
        startQueue(shuffle = true, start = 3)
        val before = playOrder()
        assertEquals(tracks[3].path, before.first())
        val x = tracks[7].path
        assertEquals(SessionResult.RESULT_SUCCESS, command(PlaybackService.ACTION_ENQUEUE, x, next = true))
        val afterNext = playOrder()
        assertEquals("current unchanged", before.first(), afterNext[0])
        assertEquals("plays next", x, afterNext[1])
        assertEquals("rest of the shuffle order kept", before.drop(1), afterNext.drop(2))
        val y = tracks[1].path
        command(PlaybackService.ACTION_ENQUEUE, y, next = false)
        val afterAdd = playOrder()
        assertEquals("added last", y, afterAdd.last())
        assertEquals(afterNext, afterAdd.dropLast(1))
        assertEquals(12, ids().size)
    }

    @Test
    fun playNextWithoutShuffleAndEmptyQueue() {
        on { c.clearMediaItems() }
        Thread.sleep(300)
        command(PlaybackService.ACTION_ENQUEUE, tracks[5].path, next = true)
        assertEquals("empty queue: plays it now", listOf(tracks[5].path), ids())
        on { c.pause() }
        startQueue(shuffle = false, start = 2)
        command(PlaybackService.ACTION_ENQUEUE, tracks[8].path, next = true)
        assertEquals(tracks[8].path, ids()[3])
    }

    @Test
    fun hidingRemovesFromQueueButKeepsCurrentUntilItEnds() {
        startQueue(shuffle = true, start = 0)
        val before = playOrder()
        val other = before[4]
        val current = before[0]
        onMain { app.marks.setHidden(other, true) }
        Thread.sleep(400)
        assertFalse("hidden song left the queue", other in ids())
        assertEquals("shuffle order kept", before - other, playOrder())
        onMain { app.marks.setHidden(current, true) }
        Thread.sleep(400)
        assertTrue("playing song stays", current in ids())
        assertEquals(current, on { c.currentMediaItem?.mediaId })
        on { c.seekToNextMediaItem() }
        Thread.sleep(800)
        assertFalse("removed once skipped", current in ids())
        assertEquals(8, ids().size)
    }

    @Test
    fun tappedHiddenSongLeavesQueueAfterItButExplicitCopyStays() {
        val h = tracks[0].path
        onMain { app.marks.setHidden(h, true) }
        Thread.sleep(300)
        on {
            c.volume = 0f
            c.shuffleModeEnabled = false
            c.repeatMode = Player.REPEAT_MODE_ALL
            c.playlistMetadata = MediaMetadata.Builder().setDescription("mediadrop:from:test")
                .setSubtitle(System.nanoTime().toString()).build()
            c.setMediaItems(tracks.take(4).map { it.toMediaItem() }, 0, 0)
            c.prepare()
        }
        Thread.sleep(800)
        // The user explicitly adds the same (hidden) song at the end: that copy must stay.
        command(PlaybackService.ACTION_ENQUEUE, h, next = false)
        assertEquals(listOf(h) + tracks.subList(1, 4).map { it.path } + h, ids())
        on { c.seekToNextMediaItem() }
        Thread.sleep(800)
        assertEquals("tapped hidden copy gone, explicit copy kept",
            tracks.subList(1, 4).map { it.path } + h, ids())
        on { c.repeatMode = Player.REPEAT_MODE_OFF }
    }

    @Test
    fun playNextAfterFinishedShuffledQueuePlaysOnlyIt() {
        startQueue(shuffle = true, start = 0)
        val last = playOrder().last()
        on {
            val idx = (0 until c.mediaItemCount).first { c.getMediaItemAt(it).mediaId == last }
            c.seekTo(idx, 0)
        }
        Thread.sleep(1500)
        on { c.seekTo(c.duration - 300); c.play() }
        var ended = false
        repeat(40) { if (!ended) { Thread.sleep(250); ended = on { c.playbackState } == Player.STATE_ENDED } }
        assertTrue("queue finished", ended)
        val x = tracks[5].path
        command(PlaybackService.ACTION_ENQUEUE, x, next = true)
        assertEquals("plays it alone", listOf(x), playOrder())
        on { c.pause() }
    }

    @Test
    fun removeDeletedCurrentSkipsToNext() {
        startQueue(shuffle = true, start = 2)
        val order = playOrder()
        command(PlaybackService.ACTION_REMOVE, order[0])
        assertFalse(order[0] in ids())
        assertEquals("moved to the next song", order[1], on { c.currentMediaItem?.mediaId })
        assertEquals(order.drop(1), playOrder())
    }

    @Test
    fun deletingAnAlreadyMissingFileJustCleansUp() {
        val gone = File(app.prefs.root.value, "_MDTEST/not here.mp3").path
        assertEquals(TrackDeleter.Step.Done, runBlocking { TrackDeleter(ctx).start(gone) })
    }

    @Test
    fun mediaStoreFindsTestFileAndBuildsDeleteRequest() {
        val f = File(app.prefs.root.value, "_MDTEST/Test Three.mp3")
        org.junit.Assume.assumeTrue("needs the _MDTEST copy", f.exists())
        val deleter = TrackDeleter(ctx)
        val uri = runBlocking { deleter.findUri(f.path) }
        assertNotNull("MediaStore URI", uri)
        val step = runBlocking { deleter.start(f.path) }
        assertTrue("system confirmation requested: $step", step is TrackDeleter.Step.Confirm)
        assertTrue("file untouched until confirmed", f.exists())
    }
}
