package com.mediadrop.music.playback

import com.mediadrop.music.data.Track
import com.mediadrop.music.data.normalize
import com.mediadrop.music.data.splitArtists
import kotlin.math.pow
import kotlin.random.Random

/**
 * The order songs play in when shuffle is on, after what Spotify has published about its own:
 *
 * - "Standard": a purely random order, every song with the same chance ([plain]).
 * - Songs by the same artist spread over the whole queue instead of landing next to each other
 *   by chance (Spotify's 2014 change, after Martin Fiedler's balanced shuffle): [spread].
 * - "Fewer repeats" (Spotify's default since 2025): several random orders are made, each loses
 *   points for songs heard recently placed early, and the freshest one is kept: [fewerRepeats].
 *
 * Spotify gives no figures (how many orders, how the score is weighted): those here are ours.
 */
object Shuffle {
    /** A song of the queue: the artist its spacing goes by, and when it was last played (0: never). */
    class Song(val artist: String, val lastPlayed: Long) {
        companion object {
            /** A song with several artists goes by the first; one without any stands alone. */
            fun of(track: Track?, lastPlayed: Long) =
                Song(track?.let { t -> splitArtists(t.artist).firstOrNull()?.let(::normalize) }.orEmpty(), lastPlayed)
        }
    }

    /** Orders compared by [fewerRepeats]. */
    const val CANDIDATES = 10

    /** A song heard this long ago weighs half of one heard just now. */
    const val HALF_LIFE_MS = 48 * 3_600_000L

    /** Each song is moved by up to this share of the gap between two songs of its artist. */
    private const val JITTER = 0.2

    /** A random order of 0 until [n]; [first], if given, plays first. */
    fun plain(n: Int, first: Int?, random: Random): IntArray {
        val rest = (0 until n).filter { it != first }.shuffled(random)
        return (listOfNotNull(first?.takeIf { it in 0 until n }) + rest).toIntArray()
    }

    /**
     * A random order where the k songs of an artist are about 1/k of the queue apart: they are
     * laid at even gaps from a random start, each nudged a little, then all artists are merged
     * by position. The artist of [first] is laid out from the start of the queue.
     */
    fun spread(songs: List<Song>, first: Int?, random: Random): IntArray {
        val n = songs.size
        val position = DoubleArray(n)
        val groups = LinkedHashMap<String, MutableList<Int>>()
        songs.forEachIndexed { i, s -> groups.getOrPut(s.artist.ifEmpty { "\u0000$i" }) { ArrayList(1) }.add(i) }
        groups.values.forEach { group ->
            group.shuffle(random)
            val gap = 1.0 / group.size
            val leads = first != null && group.remove(first)
            if (leads) group.add(0, first!!)
            val start = if (leads) 0.0 else random.nextDouble() * gap
            group.forEachIndexed { i, song ->
                position[song] = start + i * gap + (random.nextDouble() - 0.5) * 2 * JITTER * gap
            }
        }
        if (first != null && first in 0 until n) position[first] = -1.0
        return (0 until n).sortedBy { position[it] }.toIntArray()
    }

    /** How stale an order feels: songs heard recently count, the more the earlier they come. */
    fun staleness(order: IntArray, songs: List<Song>, now: Long): Double {
        val n = order.size
        var sum = 0.0
        order.forEachIndexed { pos, song ->
            val last = songs[song].lastPlayed
            if (last > 0) sum += 0.5.pow((now - last).coerceAtLeast(0).toDouble() / HALF_LIFE_MS) * (1.0 - pos.toDouble() / n)
        }
        return sum
    }

    /** The freshest of [candidates] artist-spread orders. */
    fun fewerRepeats(songs: List<Song>, first: Int?, now: Long, random: Random, candidates: Int = CANDIDATES): IntArray =
        (1..candidates.coerceAtLeast(1)).map { spread(songs, first, random) }.minBy { staleness(it, songs, now) }
}
