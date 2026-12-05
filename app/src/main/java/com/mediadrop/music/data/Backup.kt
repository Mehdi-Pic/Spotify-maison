package com.mediadrop.music.data

import org.json.JSONArray
import org.json.JSONObject

/**
 * What the music files themselves don't hold: likes, hidden songs, playlists made in the app,
 * listening stats. Saved as one JSON file the user keeps (Drive, PC…) and restores on a new phone.
 * Songs are identified by their key (artist, title, length), so the backup works whatever the
 * file names and folders are.
 */
object Backup {
    private const val FORMAT = "mediadrop-music-backup"

    fun export(prefs: Prefs, library: Library, playlists: UserPlaylists, stats: Stats): JSONObject {
        // Lists may still hold a few old path entries: store keys only.
        fun key(ref: String) = if (ref.startsWith("/")) library.tracks[ref]?.key else ref
        return JSONObject().apply {
            put("format", FORMAT)
            put("version", 1)
            put("created", System.currentTimeMillis())
            put("liked", JSONArray(prefs.liked.value.mapNotNull(::key)))
            put("hidden", JSONArray(prefs.hidden.value.mapNotNull(::key)))
            put("playlists", UserPlaylists.encode(playlists.all.value))
            put("stats", Stats.encode(stats.data.value))
            put("history", JSONArray(stats.historyLines()))
            put("sorts", JSONObject(prefs.sorts.value))
        }
    }

    data class Restored(val liked: Int, val playlists: Int)

    /** Adds the backup to what the phone has (nothing is removed). */
    fun restore(o: JSONObject, prefs: Prefs, playlists: UserPlaylists, stats: Stats): Restored {
        require(o.optString("format") == FORMAT) { "This file is not a MediaDrop Music backup" }
        fun list(name: String): List<String> {
            val a = o.optJSONArray(name) ?: return emptyList()
            return List(a.length()) { a.getString(it) }
        }
        val liked = list("liked")
        prefs.setLiked((prefs.liked.value + liked).distinct())
        prefs.setHiddenRefs(prefs.hidden.value + list("hidden"))
        val lists = o.optJSONArray("playlists")?.let(UserPlaylists::decode).orEmpty()
        playlists.merge(lists)
        o.optJSONObject("stats")?.let { stats.merge(Stats.decode(it)) }
        stats.mergeHistory(list("history"))
        o.optJSONObject("sorts")?.let { s -> s.keys().forEach { k -> prefs.setSort(k, s.getString(k)) } }
        return Restored(liked.size, lists.size)
    }
}
