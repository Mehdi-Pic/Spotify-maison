package com.mediadrop.music.data

data class Track(
    val path: String,
    val title: String,
    val artist: String,
    val album: String,
    val durationMs: Long,
    /** Key of the cached cover file (content hash), or null when the file has no artwork. */
    val coverKey: String?,
    val size: Long,
    val modified: Long,
) {
    /**
     * Identity that survives moving or renaming the file (artist, title and length): likes,
     * hidden songs, app playlists and play counts are stored with it.
     */
    val key: String by lazy { trackKey(artist, title, durationMs) }
}

data class Playlist(
    val id: String,
    val name: String,
    val trackPaths: List<String>,
)

data class Library(
    val root: String,
    val tracks: Map<String, Track>,
    val playlists: List<Playlist>,
) {
    val allTracks: List<Track> by lazy {
        val seen = LinkedHashSet<String>()
        playlists.forEach { seen.addAll(it.trackPaths) }
        seen.mapNotNull { tracks[it] }
    }

    /** Paths of the files of each song key (a song copied in two folders has two paths). */
    val byKey: Map<String, List<String>> by lazy {
        val m = LinkedHashMap<String, MutableList<String>>()
        allTracks.forEach { m.getOrPut(it.key) { ArrayList(1) }.add(it.path) }
        tracks.values.forEach { t -> m.getOrPut(t.key) { ArrayList(1) }.let { if (t.path !in it) it.add(t.path) } }
        m
    }

    fun tracksOf(playlist: Playlist): List<Track> = playlist.trackPaths.mapNotNull { tracks[it] }

    /** This library without the given files (playlists left empty are dropped). */
    fun without(paths: Set<String>): Library {
        if (paths.none { it in tracks }) return this
        return Library(
            root,
            tracks - paths,
            playlists.mapNotNull { p ->
                val left = p.trackPaths.filter { it !in paths }
                if (left.isEmpty()) null else p.copy(trackPaths = left)
            },
        )
    }

    companion object {
        val EMPTY = Library("", emptyMap(), emptyList())
    }
}

enum class ScanProblem { NONE, FOLDER_MISSING, FOLDER_UNREADABLE }

const val ALL_SONGS_ID = "__all__"
const val LIKED_ID = "__liked__"

/** Prefix of the ids of playlists made in the app (not folders). */
const val USER_PREFIX = "u:"
const val RECENT_ADDED_ID = "__recent_added__"
const val MOST_PLAYED_ID = "__most_played__"
const val ARTIST_PREFIX = "artist:"
const val ALBUM_PREFIX = "album:"
