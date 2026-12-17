package com.mediadrop.music.data

import java.time.Instant
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId

/**
 * One listening of a song: when it started, how long was heard, and whether it counts as a play
 * (30 seconds heard, see [Stats]). The dated history is what the recap of a year or of the last
 * weeks is computed from.
 */
data class Listen(val start: Long, val key: String, val ms: Long, val counted: Boolean) {
    /** One line of the history file (a song key never holds a tab or a line break). */
    fun line(): String = "$start\t$ms\t${if (counted) 1 else 0}\t$key"

    companion object {
        fun parse(line: String): Listen? {
            val p = line.split('\t', limit = 4)
            if (p.size < 4 || p[3].isEmpty()) return null
            return Listen(p[0].toLongOrNull() ?: return null, p[3], p[1].toLongOrNull() ?: return null, p[2] == "1")
        }

        /** Both histories as one, by date; a listening found in both is kept once. */
        fun merge(a: List<Listen>, b: List<Listen>): List<Listen> {
            val all = LinkedHashMap<Pair<Long, String>, Listen>()
            (a + b).forEach { e ->
                val id = e.start to e.key
                val old = all[id]
                all[id] = if (old == null) e else Listen(e.start, e.key, maxOf(old.ms, e.ms), old.counted || e.counted)
            }
            return all.values.sortedBy { it.start }
        }
    }
}

/** A span of time a recap is made for: [from, to). */
data class Period(val id: String, val label: String, val from: Long, val to: Long) {
    val allTime get() = id == ALL_TIME

    companion object {
        const val ALL_TIME = "all"

        /** This year first, then the last weeks and months, the earlier years, and everything. */
        fun list(events: List<Listen>, now: Long, zone: ZoneId): List<Period> {
            val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
            fun at(d: LocalDate) = d.atStartOfDay(zone).toInstant().toEpochMilli()
            fun year(y: Int) = Period("y$y", "$y", at(LocalDate.of(y, 1, 1)), at(LocalDate.of(y + 1, 1, 1)))
            val end = at(today.plusDays(1))
            val firstYear = events.minOfOrNull { it.start }
                ?.let { Instant.ofEpochMilli(it).atZone(zone).year }?.coerceAtMost(today.year) ?: today.year
            return buildList {
                add(year(today.year))
                add(Period("w4", "Last 4 weeks", at(today.minusDays(27)), end))
                add(Period("m6", "Last 6 months", at(today.minusMonths(6).plusDays(1)), end))
                for (y in today.year - 1 downTo firstYear) add(year(y))
                add(Period(ALL_TIME, "All time", 0, Long.MAX_VALUE))
            }
        }
    }
}

data class SongRank(
    val key: String,
    /** Null when the song is no longer in the library. */
    val track: Track?,
    val title: String,
    val artist: String,
    val plays: Int,
    val ms: Long,
    val firstDay: LocalDate?,
    /** The day it was played the most. */
    val peakDay: LocalDate?,
    val peakPlays: Int,
)

data class ArtistRank(val name: String, val plays: Int, val ms: Long, val songs: Int)

data class AlbumRank(val name: String, val artist: String, val track: Track?, val plays: Int, val ms: Long)

data class MonthRank(val month: YearMonth, val ms: Long, val topArtist: String?, val topSong: String?)

/** The recap of a period, in the spirit of a streaming service's yearly summary. */
data class Wrapped(
    val period: Period,
    val totalMs: Long,
    val plays: Int,
    /** Different songs, artists and albums played at least once. */
    val songs: Int,
    val artists: Int,
    val albums: Int,
    /** Songs played for the first time in the period; null where that means nothing (all time). */
    val discoveries: Int?,
    val activeDays: Int,
    /** Longest run of days in a row with music. */
    val streak: Int,
    val bestDay: LocalDate?,
    val bestDayMs: Long,
    /** Listening time by hour of the day (24) and by day of the week (Monday first). */
    val hours: List<Long>,
    val weekdays: List<Long>,
    val topSongs: List<SongRank>,
    val topArtists: List<ArtistRank>,
    val topAlbums: List<AlbumRank>,
    val months: List<MonthRank>,
    /** Share of the listening time that went to the five most heard artists, 0..1. */
    val top5Share: Float,
    /** Start of the dated history, null when it is empty. */
    val since: Long?,
) {
    val empty get() = totalMs <= 0 && plays == 0

    /** 0 night (0-6 h), 1 morning, 2 afternoon, 3 evening; null without data. */
    val dayPart: Int?
        get() = (0..3).map { p -> hours.subList(p * 6, p * 6 + 6).sum() }
            .withIndex().maxByOrNull { it.value }?.takeIf { it.value > 0 }?.index

    companion object {
        /**
         * @param track the library's song of a key, if it is still there
         * @param base all-time totals per song kept from before the dated history existed: the
         *   all-time recap uses them where they are larger
         * @param baseMs all-time listening time, same idea
         */
        fun compute(
            events: List<Listen>,
            period: Period,
            zone: ZoneId,
            track: (String) -> Track?,
            base: Map<String, SongStats> = emptyMap(),
            baseMs: Long = 0,
            topSongs: Int = 50,
            topArtists: Int = 20,
            topAlbums: Int = 10,
        ): Wrapped {
            class Meta(val track: Track?, val title: String, val artist: String, val artists: List<String>, val album: String)
            class Song { var plays = 0; var ms = 0L; var first = Long.MAX_VALUE; val days = HashMap<Long, Int>() }
            class Month { var ms = 0L; val artists = HashMap<String, Long>(); val songs = HashMap<String, Int>() }

            val metas = HashMap<String, Meta>()
            fun meta(key: String) = metas.getOrPut(key) {
                val t = track(key)
                if (t != null) Meta(t, t.title, t.artist, splitArtists(t.artist), t.album)
                else {
                    // A deleted song: its key still tells artist and title, in lower case.
                    val p = key.split('|')
                    Meta(null, p.getOrElse(1) { key }, p[0], listOf(p[0]).filter { it.isNotBlank() }, "")
                }
            }
            // The name of an artist as first written, by lower-case name.
            val names = HashMap<String, String>()
            fun artistId(name: String) = name.lowercase().also { names.putIfAbsent(it, name) }

            val songs = HashMap<String, Song>()
            val firstEver = HashMap<String, Long>()
            val playsEver = HashMap<String, Int>()
            val dayMs = HashMap<Long, Long>()
            val hours = LongArray(24)
            val weekdays = LongArray(7)
            val months = HashMap<YearMonth, Month>()
            var eventMs = 0L

            for (e in events) {
                firstEver[e.key] = minOf(firstEver[e.key] ?: Long.MAX_VALUE, e.start)
                if (e.counted) playsEver[e.key] = (playsEver[e.key] ?: 0) + 1
                if (e.start < period.from || e.start >= period.to) continue
                val at = Instant.ofEpochMilli(e.start).atZone(zone)
                val day = at.toLocalDate().toEpochDay()
                val s = songs.getOrPut(e.key) { Song() }
                s.ms += e.ms
                s.first = minOf(s.first, e.start)
                eventMs += e.ms
                dayMs[day] = (dayMs[day] ?: 0L) + e.ms
                hours[at.hour] += e.ms
                weekdays[at.dayOfWeek.value - 1] += e.ms
                val m = months.getOrPut(YearMonth.from(at)) { Month() }
                m.ms += e.ms
                meta(e.key).artists.forEach { a -> artistId(a).let { m.artists[it] = (m.artists[it] ?: 0L) + e.ms } }
                if (e.counted) {
                    s.plays++
                    s.days[day] = (s.days[day] ?: 0) + 1
                    m.songs[e.key] = (m.songs[e.key] ?: 0) + 1
                }
            }

            // Song totals; for all time, what was counted before the dated history is included.
            class Total(val key: String, val plays: Int, val ms: Long)
            val totals = if (period.allTime) (songs.keys + base.keys).map { k ->
                Total(k, maxOf(songs[k]?.plays ?: 0, base[k]?.plays ?: 0), maxOf(songs[k]?.ms ?: 0L, base[k]?.listenedMs ?: 0L))
            } else songs.map { (k, s) -> Total(k, s.plays, s.ms) }
            val totalMs = if (period.allTime) maxOf(eventMs, baseMs, totals.sumOf { it.ms }) else eventMs

            val songRanks = totals.filter { it.plays > 0 }
                .sortedWith(compareByDescending<Total> { it.plays }.thenByDescending { it.ms }.thenBy { it.key })
                .take(topSongs).map { t ->
                    val m = meta(t.key)
                    val s = songs[t.key]
                    val peak = s?.days?.entries?.maxWithOrNull(compareBy<Map.Entry<Long, Int>> { it.value }.thenBy { -it.key })
                    SongRank(
                        t.key, m.track, m.title, m.artist, t.plays, t.ms,
                        s?.first?.takeIf { it != Long.MAX_VALUE }?.let { Instant.ofEpochMilli(it).atZone(zone).toLocalDate() },
                        peak?.let { LocalDate.ofEpochDay(it.key) }, peak?.value ?: 0,
                    )
                }

            class Group { var plays = 0; var ms = 0L; var songs = 0; var track: Track? = null; var artist = "" }
            val artists = HashMap<String, Group>()
            val albums = HashMap<String, Group>()
            totals.forEach { t ->
                val m = meta(t.key)
                m.artists.forEach { a ->
                    val g = artists.getOrPut(artistId(a)) { Group() }
                    g.plays += t.plays; g.ms += t.ms
                    if (t.plays > 0) g.songs++
                }
                if (m.album.isNotBlank()) {
                    val g = albums.getOrPut(normalize(m.album)) { Group().apply { this.track = m.track; artist = m.artists.firstOrNull() ?: m.artist } }
                    g.plays += t.plays; g.ms += t.ms
                }
            }
            val artistRanks = artists.entries.filter { it.value.ms > 0 || it.value.plays > 0 }
                .sortedWith(compareByDescending<Map.Entry<String, Group>> { it.value.ms }.thenByDescending { it.value.plays }.thenBy { it.key })
                .map { (id, g) -> ArtistRank(names[id] ?: id, g.plays, g.ms, g.songs) }
            val albumRanks = albums.values.filter { it.plays > 0 }
                .sortedWith(compareByDescending<Group> { it.ms }.thenByDescending { it.plays })
                .map { g -> AlbumRank(g.track?.album ?: "", g.artist, g.track, g.plays, g.ms) }

            var streak = 0
            var run = 0
            var prev = Long.MIN_VALUE
            dayMs.keys.sorted().forEach { d ->
                run = if (d == prev + 1) run + 1 else 1
                prev = d
                streak = maxOf(streak, run)
            }
            val best = dayMs.entries.maxWithOrNull(compareBy<Map.Entry<Long, Long>> { it.value }.thenBy { -it.key })

            return Wrapped(
                period = period,
                totalMs = totalMs,
                plays = totals.sumOf { it.plays },
                songs = totals.count { it.plays > 0 },
                artists = artists.values.count { it.plays > 0 },
                albums = albumRanks.size,
                discoveries = if (period.allTime) null else songs.count { (k, s) ->
                    // Not new if it had more plays than the history knows: it was heard before.
                    s.plays > 0 && (firstEver[k] ?: 0L) >= period.from && (base[k]?.plays ?: 0) <= (playsEver[k] ?: 0)
                },
                activeDays = dayMs.size,
                streak = streak,
                bestDay = best?.let { LocalDate.ofEpochDay(it.key) },
                bestDayMs = best?.value ?: 0L,
                hours = hours.toList(),
                weekdays = weekdays.toList(),
                topSongs = songRanks,
                topArtists = artistRanks.take(topArtists),
                topAlbums = albumRanks.take(topAlbums),
                months = months.entries.sortedBy { it.key }.map { (ym, m) ->
                    MonthRank(
                        ym, m.ms,
                        m.artists.entries.maxWithOrNull(compareBy<Map.Entry<String, Long>> { it.value }.thenBy { it.key })?.let { names[it.key] },
                        m.songs.entries.maxWithOrNull(compareBy<Map.Entry<String, Int>> { it.value }.thenBy { it.key })?.let { meta(it.key).title },
                    )
                },
                // A song by two of them counts once.
                top5Share = artistRanks.take(5).map { it.name.lowercase() }.toSet().let { top ->
                    val ms = totals.sumOf { t -> if (meta(t.key).artists.any { it.lowercase() in top }) t.ms else 0L }
                    if (totalMs > 0) (ms.toFloat() / totalMs).coerceIn(0f, 1f) else 0f
                },
                since = events.minOfOrNull { it.start },
            )
        }
    }
}
