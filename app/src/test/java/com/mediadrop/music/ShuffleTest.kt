package com.mediadrop.music

import com.mediadrop.music.playback.Shuffle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.random.Random

class ShuffleTest {
    private val now = 1_000L * 24 * 3_600_000

    /** 8 songs each by 3 artists, and 36 by artists with one song. */
    private val songs = List(60) { i -> Shuffle.Song(if (i < 24) "artist${i % 3}" else "", 0) }

    /** Pairs of songs by the same artist playing one right after the other. */
    private fun neighbours(order: IntArray, songs: List<Shuffle.Song>) =
        order.toList().zipWithNext().count { (a, b) -> songs[a].artist.isNotEmpty() && songs[a].artist == songs[b].artist }

    @Test
    fun everySongPlaysOnceAndTheChosenOneFirst() {
        repeat(50) { seed ->
            val r = Random(seed)
            listOf(Shuffle.plain(60, 17, r), Shuffle.spread(songs, 17, r), Shuffle.fewerRepeats(songs, 17, now, r)).forEach { o ->
                assertEquals((0 until 60).toList(), o.sorted())
                assertEquals(17, o.first())
            }
            assertEquals((0 until 60).toList(), Shuffle.fewerRepeats(songs, null, now, r).sorted())
        }
        assertEquals(listOf(0), Shuffle.fewerRepeats(songs.take(1), 0, now, Random(1)).toList())
        assertEquals(emptyList<Int>(), Shuffle.fewerRepeats(emptyList(), null, now, Random(1)).toList())
    }

    @Test
    fun songsOfAnArtistAreKeptApart() {
        var plain = 0
        var spread = 0
        repeat(200) { seed ->
            plain += neighbours(Shuffle.plain(60, null, Random(seed)), songs)
            spread += neighbours(Shuffle.spread(songs, null, Random(seed)), songs)
        }
        // By chance alone: about 2.8 such pairs per order.
        assertTrue("plain $plain", plain > 400)
        assertTrue("spread $spread, plain $plain", spread * 4 < plain)
    }

    @Test
    fun theArtistOfTheFirstSongDoesNotFollowIt() {
        repeat(200) { seed ->
            val o = Shuffle.spread(songs, 0, Random(seed))
            // Song 0 is by artist0, 8 songs: the next one is about an eighth of the queue away.
            val next = o.drop(1).indexOfFirst { songs[it].artist == "artist0" } + 1
            assertTrue("next at $next", next >= 3)
        }
    }

    @Test
    fun recentlyHeardSongsComeLater() {
        // The first 15 songs were heard an hour ago, the others long ago or never.
        val heard = List(60) { i -> Shuffle.Song("", if (i < 15) now - 3_600_000 else if (i < 30) now - 60L * 24 * 3_600_000 else 0) }
        fun meanPlace(order: IntArray) = order.withIndex().filter { it.value < 15 }.map { it.index }.average()
        var spread = 0.0
        var fresh = 0.0
        repeat(200) { seed ->
            spread += meanPlace(Shuffle.spread(heard, null, Random(seed)))
            fresh += meanPlace(Shuffle.fewerRepeats(heard, null, now, Random(seed)))
        }
        // Without the score they sit in the middle on average (29.5).
        assertEquals(29.5, spread / 200, 1.5)
        assertTrue("fresh ${fresh / 200}", fresh / 200 > 33)
        // A song heard long ago weighs almost nothing.
        assertTrue(Shuffle.staleness(intArrayOf(20), heard, now) < 1e-6)
        assertTrue(Shuffle.staleness(intArrayOf(0), heard, now) > 0.9)
    }
}
