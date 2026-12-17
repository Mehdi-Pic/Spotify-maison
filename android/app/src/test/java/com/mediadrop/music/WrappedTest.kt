package com.mediadrop.music

import com.mediadrop.music.data.Listen
import com.mediadrop.music.data.Period
import com.mediadrop.music.data.SongStats
import com.mediadrop.music.data.Track
import com.mediadrop.music.data.Wrapped
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneOffset

class WrappedTest {
    private val zone = ZoneOffset.UTC
    private fun at(y: Int, m: Int, d: Int, h: Int = 12) = LocalDateTime.of(y, m, d, h, 0).toInstant(zone).toEpochMilli()
    private fun t(title: String, artist: String, album: String = "") =
        Track("/m/$title.mp3", title, artist, album, 200_000, null, 1, 1)

    private val a = t("Alpha", "Daft Punk", "Discovery")
    private val b = t("Beta", "Daft Punk & Stromae")
    private val c = t("Gamma", "Angèle", "Brol")
    private val lib = listOf(a, b, c).associateBy { it.key }
    private val min = 60_000L

    private val events = listOf(
        Listen(at(2025, 12, 30), c.key, 3 * min, true),
        Listen(at(2026, 1, 5, 9), a.key, 3 * min, true),
        Listen(at(2026, 1, 5, 21), a.key, 3 * min, true),
        Listen(at(2026, 1, 6, 21), b.key, 2 * min, true),
        Listen(at(2026, 1, 7, 21), a.key, 1000, false),
        Listen(at(2026, 1, 9, 21), c.key, 3 * min, true),
        Listen(at(2026, 3, 1, 22), "gone|lost song|100", 4 * min, true),
    )

    private fun year(y: Int) = Period.list(events, at(2026, 6, 1), zone).first { it.id == "y$y" }

    @Test
    fun historyLinesRoundTrip() {
        events.forEach { assertEquals(it, Listen.parse(it.line())) }
        assertNull(Listen.parse("garbage"))
    }

    @Test
    fun mergingKeepsEachListeningOnce() {
        val longer = events[1].copy(ms = 5 * min)
        val merged = Listen.merge(events, listOf(longer, Listen(at(2024, 1, 1), a.key, min, true)))
        assertEquals(events.size + 1, merged.size)
        assertEquals(at(2024, 1, 1), merged.first().start)
        assertEquals(5 * min, merged.first { it.start == longer.start }.ms)
    }

    @Test
    fun periods() {
        assertEquals(listOf("y2026", "w4", "m6", "y2025", "all"), Period.list(events, at(2026, 6, 1), zone).map { it.id })
    }

    @Test
    fun recapOfAYear() {
        val w = Wrapped.compute(events, year(2026), zone, lib::get)
        assertEquals(15 * min + 1000, w.totalMs)
        assertEquals(5, w.plays)
        assertEquals(4, w.songs)
        // One play each after Alpha: the longest listened first.
        assertEquals(listOf("Alpha", "lost song", "Gamma", "Beta"), w.topSongs.map { it.title })
        val top = w.topSongs.first()
        assertEquals(2, top.plays)
        assertEquals(LocalDate.of(2026, 1, 5), top.firstDay)
        assertEquals(LocalDate.of(2026, 1, 5), top.peakDay)
        assertEquals(2, top.peakPlays)
        // Daft Punk: Alpha (6 min 1 s) and Beta (2 min).
        assertEquals("Daft Punk", w.topArtists.first().name)
        assertEquals(8 * min + 1000, w.topArtists.first().ms)
        assertEquals(3, w.topArtists.first().plays)
        assertEquals(setOf("Daft Punk", "Stromae", "Angèle", "gone"), w.topArtists.map { it.name }.toSet())
        // Four artists only: every song is by one of the top five, Beta (two of them) counted once.
        assertEquals(1f, w.top5Share, 0.001f)
        assertEquals(listOf("Discovery", "Brol"), w.topAlbums.map { it.name })
        // 5, 6, 7 January in a row, then the 9th and 1 March.
        assertEquals(5, w.activeDays)
        assertEquals(3, w.streak)
        assertEquals(LocalDate.of(2026, 1, 5), w.bestDay)
        assertEquals(6 * min, w.bestDayMs)
        assertEquals(3 * min, w.hours[9])
        assertEquals(3, w.dayPart)
        // 5 January 2026 is a Monday.
        assertEquals(listOf(6 * min, 2 * min), w.weekdays.take(2))
        assertEquals(listOf(1, 3), w.months.map { it.month.monthValue })
        assertEquals("Daft Punk", w.months[0].topArtist)
        assertEquals("Alpha", w.months[0].topSong)
        // Gamma was already played in 2025.
        assertEquals(3, w.discoveries)
    }

    @Test
    fun allTimeIncludesOlderTotals() {
        val all = Period.list(events, at(2026, 6, 1), zone).last()
        val base = mapOf(a.key to SongStats(40, 120 * min, 0), "old|song|10" to SongStats(7, 20 * min, 0))
        val w = Wrapped.compute(events, all, zone, lib::get, base, baseMs = 500 * min)
        assertEquals(500 * min, w.totalMs)
        assertEquals(40, w.topSongs.first().plays)
        assertEquals("song", w.topSongs[1].title)
        assertNull(w.discoveries)
        // With older plays than the history knows, Alpha is not a discovery of 2026.
        assertEquals(2, Wrapped.compute(events, year(2026), zone, lib::get, base).discoveries)
    }

    @Test
    fun emptyPeriod() {
        val w = Wrapped.compute(events, year(2026).copy(from = at(2030, 1, 1), to = at(2031, 1, 1)), zone, lib::get)
        assertEquals(true, w.empty)
        assertNull(w.dayPart)
        assertNull(w.bestDay)
    }
}
