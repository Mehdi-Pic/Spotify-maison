package com.mediadrop.music.data

import kotlin.math.abs

/**
 * Finds a song's own record in MusicBrainz's answers, for "Find the album and cover of downloaded
 * songs". Same rules as "Fix metadata" on the PC (`pc/core/src/fixmeta.rs`): the two apps' tests
 * run the same cases (`pc/core/src/fixmeta/cases.json`), so change both together.
 *
 * Answers are plain maps and lists (no Android class here: checked by JVM tests).
 */
object AlbumMatch {
    class Song(val title: String, val artist: String, val durationMs: Long)

    data class Found(
        val album: String,
        val year: Int?,
        val track: Int?,
        val release: String,
        val group: String,
        /** Why this may not be the song's own record; null when it surely is. */
        val doubt: String?,
    )

    /** A match must be this close in length. */
    const val MAX_LENGTH_GAP_MS = 3_000L

    // ---- Reading the answers ----

    private operator fun Any?.get(name: String): Any? = (this as? Map<*, *>)?.entries?.firstOrNull { it.key == name }?.value
    private val Any?.str: String? get() = this as? String
    private val Any?.list: List<Any?> get() = (this as? List<*>).orEmpty()
    private val Any?.num: Long? get() = (this as? Number)?.toLong()

    // ---- Titles and artists ----

    private fun noThe(s: String) = s.removePrefix("the ")

    private fun sameTitle(a: String, b: String): Boolean {
        val x = noThe(baseTitle(a))
        return x.isNotEmpty() && x == noThe(baseTitle(b))
    }

    /** Normalised, without a leading "The": some files say "Black Eyed Peas". */
    private fun artistName(a: String) = noThe(normalize(a))

    /**
     * The file's first artist is one of the credited artists (or the whole credit reads the
     * same). A name with a comma ("Tyler, The Creator") is known by the start of the file's artists.
     */
    private fun sameArtist(fileArtist: String, credit: Any?): Boolean {
        val names = credit.list.mapNotNull { it["name"].str ?: it["artist"]["name"].str }.map(::artistName)
        val joined = credit.list.joinToString("") { it["name"].str.orEmpty() + it["joinphrase"].str.orEmpty() }
        val first = artistName(splitArtists(fileArtist).firstOrNull() ?: return false)
        val whole = artistName(fileArtist)
        fun starts(n: String) = n.length > first.length && (whole == n || whole.startsWith("$n "))
        return first.isNotEmpty() && (names.any { it == first || starts(it) } || artistName(joined) == whole)
    }

    /** Release groups that are not the song's own record. */
    private val NOT_ORIGINAL =
        setOf("Compilation", "Live", "DJ-mix", "Mixtape/Street", "Remix", "Demo", "Interview", "Audiobook", "Spokenword")

    /** Words that make another recording of a song; the file's title must have them too. */
    private val OTHER_VERSION =
        listOf("instrumental", "karaoke", "acappella", "cappella", "sped", "slowed", "live", "remix", "dub")

    private fun otherVersion(fileTitle: String, found: String): Boolean {
        val file = normalize(fileTitle).split(' ')
        val other = normalize(found).split(' ')
        return OTHER_VERSION.any { it in other && it !in file }
    }

    private fun creditsAny(fileArtist: String, credit: Any?) = splitArtists(fileArtist).any { sameArtist(it, credit) }

    /** A record of several artists, one of them not on the song. */
    private fun shared(fileArtist: String, credit: Any?): Boolean {
        val whole = " ${normalize(fileArtist)} "
        return credit.list.size > 1 && !credit.list.all { c -> c["name"].str?.let { " ${artistName(it)} " in whole } ?: true }
    }

    private fun yearOf(date: String): Int? = date.take(4).takeIf { it.length == 4 }?.toIntOrNull()?.takeIf { it > 1000 }

    /** A song this much later (years) than its first release is on a reissue or a later record. */
    private const val LATE_YEARS = 1

    private class Edition(val album: String, val release: String, val date: String)
    private class Place(val date: String, val disc: Long, val track: Int)

    /** An album in all its editions, holding the song. */
    private class Group(
        val id: String, var album: String, var release: String,
        /** Of its earliest edition; without its day or month it comes last in its year ("2021-99-99"). */
        var date: String,
        /** 0 album, 1 EP, 2 single, 3 soundtrack. */
        val kind: Int,
        /** 0: the song's artist; 1: another artist of the song; 2: someone else. */
        var credit: Int, val by: String, var official: Boolean,
    ) {
        val editions = ArrayList<Edition>()
        val tracks = ArrayList<Place>()
    }

    /** The same song, whatever its length, and not another version of it. */
    private fun sameSong(s: Song, rec: Any?, medley: Boolean): Boolean {
        var name = rec["title"].str.orEmpty()
        // An album may run it into the next piece: "Enjoy the Silence / Interlude #2".
        if (medley && " / " !in s.title) name = name.substringBefore(" / ")
        return sameTitle(name, s.title) && sameArtist(s.artist, rec["artist-credit"]) &&
            !otherVersion(s.title, name) && !otherVersion(s.title, rec["disambiguation"].str.orEmpty())
    }

    /** The records of [answer] that hold the song at this length, and the year it first came out. */
    private fun groups(s: Song, answer: Any?, details: Any?): Pair<List<Group>, Int?> {
        val near = answer["recordings"].list
            .filter { sameSong(s, it, false) && it["length"].num?.let { l -> abs(l - s.durationMs) <= MAX_LENGTH_GAP_MS } == true }
        val more = details["recordings"].list.filter { sameSong(s, it, true) }
        val first = (near + more).mapNotNull { yearOf(it["first-release-date"].str.orEmpty()) }.minOrNull()
        val all = ArrayList<Group>()
        // Only a recording of this length makes a record a candidate; its other editions (same
        // album, other lengths) then tell when it came out and where the song is on it.
        for ((rec, new) in near.map { it to true } + more.map { it to false }) for (rel in rec["releases"].list) {
            val g = rel["release-group"]
            val gid = g["id"].str ?: continue
            val id = rel["id"].str ?: continue
            val album = rel["title"].str ?: continue
            val secondary = g["secondary-types"].list.mapNotNull { it.str }
            val status = rel["status"].str
            if (secondary.any { it in NOT_ORIGINAL } || (status != null && status != "Official") ||
                (otherVersion(s.title, album) && !sameTitle(album, s.title))
            ) continue
            val kind = if ("Soundtrack" in secondary) 3 else when (g["primary-type"].str) {
                "Album" -> 0
                "EP" -> 1
                "Single" -> 2
                else -> continue
            }
            val by = rel["artist-credit"]
            val credit = if (by == null || (sameArtist(s.artist, by) && !shared(s.artist, by))) 0 else if (creditsAny(s.artist, by)) 1 else 2
            val date = rel["date"].str?.takeIf { yearOf(it) != null }?.let { it + "-99-99".drop(minOf(it.length, 10) - 4) } ?: "9999"
            // Someone else's record (a film's soundtrack, a set of hits) counts only when the
            // song came out on it.
            if (credit == 2 && (yearOf(date) != yearOf(rec["first-release-date"].str.orEmpty()) || date == "9999")) continue
            val official = status != null
            val x = all.firstOrNull { it.id == gid } ?: if (!new) continue else
                Group(gid, album.trim(), id, date, kind, credit, by.list.mapNotNull { it["name"].str }.joinToString(", "), official).also(all::add)
            // The earliest edition names the album; one marked official before any other.
            if (if (official != x.official) official else date < x.date) {
                x.album = album.trim()
                x.release = id
                x.official = official
                x.date = date
            }
            x.credit = minOf(x.credit, credit)
            if (x.editions.none { it.release == id }) x.editions.add(Edition(album.trim(), id, date))
            val m = rel["media"].list.firstOrNull() ?: continue
            val n = m["track-offset"].num?.let { it.toInt() + 1 } ?: m["track"].list.firstOrNull()["number"].str?.toIntOrNull() ?: continue
            x.tracks.add(Place(date, m["position"].num ?: 1, n))
        }
        // The name most editions have, not a "(special UK edition)" that happens to be the first.
        for (g in all) {
            var best: Edition? = null
            var uses = 0
            for (e in g.editions) {
                val n = g.editions.count { it.album == e.album }
                // On a tie the earliest, the last seen of the same day.
                if (best == null || n > uses || (n == uses && e.date <= best.date)) {
                    best = e
                    uses = n
                }
            }
            best?.let { g.album = it.album; g.release = it.release }
        }
        fun late(g: Group) = first != null && yearOf(g.date)?.let { it < 9999 && it > first + LATE_YEARS } == true
        return all.sortedWith(compareBy<Group>({ !it.official }, { it.credit }, { late(it) }, { it.kind }, { it.date })) to first
    }

    /**
     * The song's track number on the original edition: what most first-disc editions of the
     * earliest year say. A second disc counts only when there is nothing else.
     */
    private fun originalTrack(tracks: List<Place>): Int? {
        val disc = tracks.minOfOrNull { it.disc } ?: return null
        val here = tracks.filter { it.disc == disc }
        val year = here.minOf { it.date.take(4) }
        val votes = here.filter { it.date.take(4) == year }.groupingBy { it.track }.eachCount()
        val most = votes.values.max()
        return votes.filterValues { it == most }.keys.min()
    }

    /**
     * The song's record from [answer], or null when nothing matches; [details] (see
     * [detailClause]) holds the other editions of the candidates. What is not surely the song's
     * own record says why in [Found.doubt].
     */
    fun choose(s: Song, answer: Any?, details: Any?): Found? {
        val (all, first) = groups(s, answer, details)
        val g = all.firstOrNull() ?: return null
        val year = yearOf(g.date)?.takeIf { it < 9999 }
        val name = normalize(g.album)
        val rival = all.drop(1).firstOrNull { x ->
            val a = normalize(x.album)
            g.kind == 0 && x.kind == 0 && x.official && x.credit == 0 && year != null && yearOf(x.date) == year &&
                !a.startsWith(name) && !name.startsWith(a)
        }
        val doubt = when {
            !g.official -> "not marked as an official release"
            g.credit > 0 -> "a record by ${g.by.ifEmpty { "someone else" }}"
            g.kind == 3 -> "a soundtrack"
            year != null && first != null && year > first + LATE_YEARS -> "the song first came out in $first"
            year == null -> "no release date"
            g.kind == 2 && !normalize(s.title).startsWith(baseTitle(g.album)) -> "a single named after another song"
            normalize(s.title).split(' ').any { it == "mix" || it == "remix" } -> "this file is a mix, the album may hold another version"
            else -> rival?.let { "also on “${it.album}” the same year" }
        }
        return Found(g.album, year, originalTrack(g.tracks), g.release, g.id, doubt)
    }

    /** Sure enough to be written without asking: no doubt, and no other album name replaced. */
    fun sure(oldAlbum: String, f: Found) = f.doubt == null && (oldAlbum.isBlank() || normalize(oldAlbum) == normalize(f.album))

    // ---- Questions ----

    /** A Lucene phrase: drop what would end it or escape it. */
    private fun quoted(s: String) = "\"" + s.replace('"', ' ').replace('\\', ' ').trim() + "\""

    /** What to ask about a song, or null when it cannot be searched. */
    fun clause(s: Song, gap: Long = MAX_LENGTH_GAP_MS): String? {
        val first = splitArtists(s.artist).firstOrNull().orEmpty()
        // As written: MusicBrainz reads "can't" as one word, and would not find "can t".
        val title = bareTitle(s.title)
        if (baseTitle(title).isEmpty() || first.isBlank() || first == "Unknown artist") return null
        return "(recording:${quoted(title)} AND artist:${quoted(first)} AND dur:[${maxOf(0, s.durationMs - gap)} TO ${s.durationMs + gap}])"
    }

    /** Asks for every edition of the song's likeliest records, whatever its length on them. */
    fun detailClause(s: Song, answer: Any?): String? {
        val ids = groups(s, answer, null).first.take(4).map { it.id }
        return if (ids.isEmpty()) null else "(recording:${quoted(bareTitle(s.title))} AND rgid:(${ids.joinToString(" OR ")}))"
    }
}
