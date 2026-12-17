package com.mediadrop.music

import android.content.ComponentName
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.mediadrop.music.playback.PlaybackService
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Checks the service-side shuffle order and the "playing from" round trip. */
@RunWith(AndroidJUnit4::class)
class PlaybackServiceTest {
    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val thread = HandlerThread("ctl").apply { start() }
    private val handler = Handler(thread.looper)

    private fun <T> on(block: () -> T): T {
        var r: Result<T>? = null
        val l = CountDownLatch(1)
        handler.post { r = runCatching(block); l.countDown() }
        l.await(10, TimeUnit.SECONDS)
        return r!!.getOrThrow()
    }

    @Test
    fun shuffleStartsWithChosenTrackAndCoversAll() {
        val n = 40
        val items = (0 until n).map {
            MediaItem.Builder().setMediaId("/nonexistent/t$it.mp3")
                .setMediaMetadata(MediaMetadata.Builder().setTitle("t$it").build()).build()
        }
        val token = SessionToken(ctx, ComponentName(ctx, PlaybackService::class.java))
        val c = on { MediaController.Builder(ctx, token).setApplicationLooper(thread.looper).buildAsync() }
            .get(10, TimeUnit.SECONDS)
        try {
            repeat(5) { round ->
                val start = (round * 7 + 3) % n
                on {
                    c.shuffleModeEnabled = true
                    c.repeatMode = Player.REPEAT_MODE_OFF
                    c.playlistMetadata = MediaMetadata.Builder()
                        .setDescription("mediadrop:from:pl$round").build()
                    c.setMediaItems(items, start, 0)
                }
                Thread.sleep(800)
                on {
                    val tl = c.currentTimeline
                    assertEquals(n, tl.windowCount)
                    assertEquals(start, c.currentMediaItemIndex)
                    assertEquals("first in shuffle order", start, tl.getFirstWindowIndex(true))
                    val seen = HashSet<Int>()
                    var i = tl.getFirstWindowIndex(true)
                    while (i != C.INDEX_UNSET) { seen.add(i); i = tl.getNextWindowIndex(i, Player.REPEAT_MODE_OFF, true) }
                    assertEquals("all tracks reachable", n, seen.size)
                    assertEquals("mediadrop:from:pl$round", c.playlistMetadata.description?.toString())
                }
            }
            // Toggling shuffle on mid-queue keeps the current track first too.
            on { c.shuffleModeEnabled = false; c.seekTo(25, 0) }
            Thread.sleep(400)
            on { c.shuffleModeEnabled = true }
            Thread.sleep(800)
            on { assertEquals(25, c.currentTimeline.getFirstWindowIndex(true)) }
        } finally {
            on { c.shuffleModeEnabled = false; c.clearMediaItems(); c.stop(); c.release() }
        }
        assertTrue(true)
    }

    /** Plays a real file muted for a moment, pauses, and disconnects (used for the task-removal check). */
    @Test
    fun playThenPause() {
        val dir = File("/storage/emulated/0/Music/MediaDrop/Dominic Fike Radio")
        val f = dir.listFiles { x -> x.name.endsWith(".mp3") }!!.sortedBy { it.name }.first()
        val token = SessionToken(ctx, ComponentName(ctx, PlaybackService::class.java))
        val c = on { MediaController.Builder(ctx, token).setApplicationLooper(thread.looper).buildAsync() }
            .get(10, TimeUnit.SECONDS)
        on {
            c.volume = 0f
            c.setMediaItem(MediaItem.Builder().setMediaId(f.path).build())
            c.prepare(); c.play()
        }
        Thread.sleep(2500)
        on { assertTrue(c.isPlaying); c.pause(); c.volume = 1f }
        Thread.sleep(500)
        on { c.release() }
    }

    /** Paused + task swiped away: the service must stop and its notification must go. */
    @Test
    fun taskRemovedWhilePausedStopsService() {
        val am = ctx.getSystemService(android.app.ActivityManager::class.java)
        val nm = ctx.getSystemService(android.app.NotificationManager::class.java)
        ctx.startActivity(
            android.content.Intent(ctx, MainActivity::class.java).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
        )
        Thread.sleep(2500)
        // Same process as the app, so this also holds a bound controller like the UI does.
        val app = ctx.applicationContext as MusicApp
        playThenPause()
        if (InstrumentationRegistry.getArguments().getString("bound") == "1") app.player.connect()
        Thread.sleep(1500)
        @Suppress("DEPRECATION")
        fun serviceStarted() = am.getRunningServices(50).any {
            it.service.className == PlaybackService::class.java.name && it.started
        }
        fun hasNotif() = nm.activeNotifications.any { it.id == 1001 }
        android.util.Log.i("PST", "before: started=${serviceStarted()} notif=${hasNotif()} tasks=${am.appTasks.size}")
        assertTrue("notification shown while paused", hasNotif())
        am.appTasks.forEach { it.finishAndRemoveTask() }
        Thread.sleep(8000)
        android.util.Log.i("PST", "after: started=${serviceStarted()} notif=${hasNotif()}")
        nm.activeNotifications.filter { it.id == 1001 }.forEach {
            android.util.Log.i("PST", "notif: title=${it.notification.extras.getCharSequence("android.title")} when=${it.postTime} now=${System.currentTimeMillis()} ongoing=${it.isOngoing}")
        }
        val c2 = on { MediaController.Builder(ctx, SessionToken(ctx, ComponentName(ctx, PlaybackService::class.java))).setApplicationLooper(thread.looper).buildAsync() }.get(10, TimeUnit.SECONDS)
        on { android.util.Log.i("PST", "player: state=${c2.playbackState} items=${c2.mediaItemCount} pwr=${c2.playWhenReady}"); c2.release() }
        assertTrue("notification removed", !hasNotif())
        assertTrue("service stopped", !serviceStarted())
    }
}
