package com.mediadrop.music

import com.mediadrop.music.data.Library
import com.mediadrop.music.data.Playlist
import com.mediadrop.music.data.Track
import com.mediadrop.music.ui.PlaylistView
import com.mediadrop.music.ui.ViewKind
import com.mediadrop.music.ui.queueFor
import org.junit.Assert.assertEquals
import org.junit.Test

/** Hidden songs and queues: what play and shuffle pick. */
class QueueTest {
    private fun t(n: Int) = Track("/m/p/$n.mp3", "t$n", "a", "", 1000L * n, null, 1, 1)
    private val rows = (0 until 6).map(::t)
    private fun paths(l: List<Track>) = l.map { it.path.substringAfterLast('/').removeSuffix(".mp3") }

    @Test
    fun visibleTapSkipsHiddenSongs() {
        val hidden = setOf(rows[1].path, rows[4].path)
        val (q, start) = queueFor(rows, 3, hidden)
        assertEquals(listOf("0", "2", "3", "5"), paths(q))
        assertEquals(2, start)
    }

    @Test
    fun hiddenTapPlaysItThenVisibleSongsAfterIt() {
        val hidden = setOf(rows[1].path, rows[4].path)
        val (q, start) = queueFor(rows, 1, hidden)
        assertEquals(listOf("1", "2", "3", "5"), paths(q))
        assertEquals(0, start)
    }

    @Test
    fun playlistViewCountsAndRows() {
        val hidden = setOf(rows[0].path, rows[5].path)
        val shown = PlaylistView("p", "P", rows, ViewKind.Folder, hidden = hidden, showHidden = true)
        assertEquals(6, shown.rows.size)
        assertEquals(4, shown.playable.size)
        assertEquals(2, shown.hiddenCount)
        assertEquals((1..4).sumOf { 1000L * it }, shown.totalMs)
        val notShown = shown.copy(showHidden = false)
        assertEquals(listOf("1", "2", "3", "4"), paths(notShown.rows))
        assertEquals(2, notShown.hiddenCount)
    }

    @Test
    fun libraryWithoutDeletedFile() {
        val lib = Library(
            "/m", rows.associateBy { it.path },
            listOf(Playlist("p", "p", rows.map { it.path }), Playlist("q", "q", listOf(rows[2].path)))
        )
        val after = lib.without(setOf(rows[2].path))
        assertEquals(5, after.tracks.size)
        assertEquals(listOf("p"), after.playlists.map { it.id })
        assertEquals(5, after.allTracks.size)
    }
}
