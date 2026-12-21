package com.mediadrop.music.data

import com.mediadrop.music.sync.StateMerge
import org.json.JSONArray
import org.json.JSONObject

/**
 * What the music files themselves don't hold: likes, hidden songs, playlists made in the app,
 * listening stats. Saved as one JSON file the user keeps (Drive, PCâ€¦) and restores on a new phone.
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
            // 2: the times of likes and playlists, and what was removed. An app from before them
            // reads the rest and ignores these.
            put("version", 2)
            put("created", System.currentTimeMillis())
            put("liked", JSONArray(prefs.liked.value.mapNotNull(::key)))
            put("hidden", JSONArray(prefs.hidden.value.mapNotNull(::key)))
            put("liked_at", times(prefs.likedMarks.on))
            put("unliked_at", times(prefs.likedMarks.off))
            put("hidden_at", times(prefs.hiddenMarks.on))
            put("unhidden_at", times(prefs.hiddenMarks.off))
            put("deleted_playlists", JSONObject(playlists.lists().off))
            put("playlists", UserPlaylists.encode(playlists.all.value))
            put("stats", Stats.encode(stats.data.value))
            put("history", JSONArray(stats.historyLines()))
            put("sorts", JSONObject(prefs.sorts.value))
        }
    }

    data class Restored(val liked: Int, val playlists: Int)

    private fun times(m: Map<String, Long>) = JSONObject(m.filter { (k, t) -> t > 0 && !k.startsWith("/") })

    /**
     * A backup file: adds it to what the phone has (nothing is removed). Its likes and playlists
     * come back even if they were removed here since.
     */
    fun restore(o: JSONObject, prefs: Prefs, playlists: UserPlaylists, stats: Stats): Restored {
        val s = State(o)
        val now = System.currentTimeMillis()
        prefs.setLikedMarks(StateMerge.restoreMarks(prefs.likedMarks, s.liked, now))
        prefs.setHiddenMarks(StateMerge.restoreMarks(prefs.hiddenMarks, s.hidden, now))
        playlists.change { StateMerge.restoreLists(it, s.lists, now) }
        return addTheRest(o, s, prefs, stats)
    }

    /**
     * The PC's state in a sync: of each like, hidden song and playlist, the newest change of the
     * two sides wins, removals included. Stats and history add up as before.
     */
    fun sync(o: JSONObject, prefs: Prefs, playlists: UserPlaylists, stats: Stats): Restored {
        val s = State(o)
        val by = StateMerge.clockShift(o.optLong("created"), System.currentTimeMillis())
        prefs.setLikedMarks(StateMerge.mergeMarks(prefs.likedMarks, StateMerge.shift(s.liked, by)))
        prefs.setHiddenMarks(StateMerge.mergeMarks(prefs.hiddenMarks, StateMerge.shift(s.hidden, by)))
        playlists.change { StateMerge.mergeLists(it, StateMerge.shift(s.lists, by)) }
        return addTheRest(o, s, prefs, stats)
    }

    /** Likes, hidden songs and playlists of a state; without times (version 1) they count as older than anything. */
    private class State(o: JSONObject) {
        init {
            require(o.optString("format") == FORMAT) { "This file is not a MediaDrop Music backup" }
        }

        val liked = marks(o, "liked", "liked_at", "unliked_at")
        val hidden = marks(o, "hidden", "hidden_at", "unhidden_at")
        val lists = StateMerge.Lists(
            o.optJSONArray("playlists")?.let(UserPlaylists::decode).orEmpty(),
            UserPlaylists.times(o.optJSONObject("deleted_playlists")),
        )

        private fun marks(o: JSONObject, name: String, at: String, off: String): StateMerge.Marks {
            val times = UserPlaylists.times(o.optJSONObject(at))
            return StateMerge.Marks(list(o, name).associateWith { times[it] ?: 0L }, UserPlaylists.times(o.optJSONObject(off)))
        }
    }

    private fun list(o: JSONObject, name: String): List<String> {
        val a = o.optJSONArray(name) ?: return emptyList()
        return List(a.length()) { a.getString(it) }
    }

    private fun addTheRest(o: JSONObject, s: State, prefs: Prefs, stats: Stats): Restored {
        o.optJSONObject("stats")?.let { stats.merge(Stats.decode(it)) }
        stats.mergeHistory(list(o, "history"))
        o.optJSONObject("sorts")?.let { m -> m.keys().forEach { k -> prefs.setSort(k, m.getString(k)) } }
        return Restored(s.liked.on.size, s.lists.on.size)
    }
}
