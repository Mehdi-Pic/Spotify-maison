package com.mediadrop.music.data

import android.content.Context
import android.os.Environment
import com.mediadrop.music.sync.StateMerge
import com.mediadrop.music.sync.SyncAuth
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * Small persisted settings: music folder, liked and hidden songs, recently played playlists,
 * playback options.
 *
 * Liked and hidden songs are stored as song keys ([Track.key]); lists saved by older versions
 * hold file paths, which [Marks] turns into keys once the library is scanned.
 */
class Prefs(context: Context) {
    private val sp = context.getSharedPreferences("mediadrop_music", Context.MODE_PRIVATE)

    private val _root = MutableStateFlow(sp.getString(KEY_ROOT, null) ?: DEFAULT_ROOT)
    val root: StateFlow<String> = _root.asStateFlow()

    private val _liked = MutableStateFlow(readList(KEY_LIKED))
    /** Liked songs (keys, or paths from older versions), most recently liked first. */
    val liked: StateFlow<List<String>> = _liked.asStateFlow()

    private val _hidden = MutableStateFlow(readList(KEY_HIDDEN).toSet())
    /** Hidden songs (keys or old paths): listed (dimmed) but never put in a queue the app builds. */
    val hidden: StateFlow<Set<String>> = _hidden.asStateFlow()

    private val _showHidden = MutableStateFlow(sp.getBoolean(KEY_SHOW_HIDDEN, true))
    /** Whether hidden songs are listed at all. */
    val showHidden: StateFlow<Boolean> = _showHidden.asStateFlow()

    private val _recent = MutableStateFlow(readList(KEY_RECENT))
    val recent: StateFlow<List<String>> = _recent.asStateFlow()

    private val _normalize = MutableStateFlow(sp.getBoolean(KEY_NORMALIZE, true))
    /** Same loudness for every song (see Loudness). */
    val normalize: StateFlow<Boolean> = _normalize.asStateFlow()

    private val _albumLookup = MutableStateFlow(sp.getBoolean(KEY_ALBUM_LOOKUP, true))
    /** Downloaded songs get their album, year and cover from MusicBrainz when the match is sure. */
    val albumLookup: StateFlow<Boolean> = _albumLookup.asStateFlow()

    private val _fewerRepeats = MutableStateFlow(sp.getBoolean(KEY_FEWER_REPEATS, true))
    /** Shuffle spreads artists and plays recently heard songs later (see Shuffle); off: purely random. */
    val fewerRepeats: StateFlow<Boolean> = _fewerRepeats.asStateFlow()

    private val _sorts = MutableStateFlow(readMap(KEY_SORTS))
    /** Sort chosen on each playlist page (playlist id -> SortMode name). */
    val sorts: StateFlow<Map<String, String>> = _sorts.asStateFlow()

    fun setRoot(path: String) {
        val trimmed = path.trim().trimEnd('/').ifEmpty { DEFAULT_ROOT }
        // Canonical form (/sdcard -> /storage/emulated/0) so paths keep matching.
        val clean = runCatching { File(trimmed).canonicalPath }.getOrDefault(trimmed)
        sp.edit().putString(KEY_ROOT, clean).apply()
        _root.value = clean
    }

    // When songs were liked, un-liked, hidden and shown again (keys -> ms): a sync keeps the
    // newest change of the two sides (StateMerge). Likes from before these have no time.
    private var likedAt = readTimes(KEY_LIKED_AT)
    private var unlikedAt = readTimes(KEY_UNLIKED_AT)
    private var hiddenAt = readTimes(KEY_HIDDEN_AT)
    private var unhiddenAt = readTimes(KEY_UNHIDDEN_AT)

    val likedMarks: StateMerge.Marks
        @Synchronized get() = StateMerge.Marks(_liked.value.associateWith { likedAt[it] ?: 0L }, unlikedAt)

    val hiddenMarks: StateMerge.Marks
        @Synchronized get() = StateMerge.Marks(_hidden.value.associateWith { hiddenAt[it] ?: 0L }, unhiddenAt)

    /** The user's change: what is added and removed is dated. */
    @Synchronized
    fun setLiked(list: List<String>) {
        if (list.distinct() != _liked.value) setLikedMarks(StateMerge.changeMarks(likedMarks, list, System.currentTimeMillis()))
    }

    /** The user's change, like [setLiked]. */
    @Synchronized
    fun setHiddenRefs(set: Set<String>) {
        if (set != _hidden.value) setHiddenMarks(StateMerge.changeMarks(hiddenMarks, set, System.currentTimeMillis()))
    }

    @Synchronized
    fun setLikedMarks(m: StateMerge.Marks) {
        likedAt = m.on.filterValues { it > 0 }
        unlikedAt = m.off.filterKeys { !it.startsWith("/") }
        sp.edit().putString(KEY_LIKED, JSONArray(m.on.keys.toList()).toString())
            .putString(KEY_LIKED_AT, JSONObject(likedAt).toString()).putString(KEY_UNLIKED_AT, JSONObject(unlikedAt).toString()).apply()
        _liked.value = m.on.keys.toList()
    }

    @Synchronized
    fun setHiddenMarks(m: StateMerge.Marks) {
        hiddenAt = m.on.filterValues { it > 0 }
        unhiddenAt = m.off.filterKeys { !it.startsWith("/") }
        sp.edit().putString(KEY_HIDDEN, JSONArray(m.on.keys.toList()).toString())
            .putString(KEY_HIDDEN_AT, JSONObject(hiddenAt).toString()).putString(KEY_UNHIDDEN_AT, JSONObject(unhiddenAt).toString()).apply()
        _hidden.value = LinkedHashSet(m.on.keys)
    }

    /** Old path entries renamed to song keys: not a change by the user, no time. */
    @Synchronized
    fun rekey(conv: (String) -> String) {
        val l = likedMarks
        val h = hiddenMarks
        val liked = StateMerge.Marks(l.on.keys.map(conv).distinct().associateWith { l.on[it] ?: 0L }, l.off)
        val hidden = StateMerge.Marks(h.on.keys.map(conv).distinct().associateWith { h.on[it] ?: 0L }, h.off)
        if (liked != l) setLikedMarks(liked)
        if (hidden != h) setHiddenMarks(hidden)
    }

    /**
     * Drops a song from both lists without noting an un-like: its file is gone here, which says
     * nothing about the other device's copy.
     */
    @Synchronized
    fun forget(refs: Set<String>) {
        val l = likedMarks
        val h = hiddenMarks
        if (l.on.keys.any { it in refs }) setLikedMarks(l.copy(on = l.on - refs))
        if (h.on.keys.any { it in refs }) setHiddenMarks(h.copy(on = h.on - refs))
    }

    fun setShowHidden(show: Boolean) {
        sp.edit().putBoolean(KEY_SHOW_HIDDEN, show).apply()
        _showHidden.value = show
    }

    fun setFewerRepeats(on: Boolean) {
        sp.edit().putBoolean(KEY_FEWER_REPEATS, on).apply()
        _fewerRepeats.value = on
    }

    private val _pairing = MutableStateFlow(readPairing())
    /** The PC this phone is paired with (it can then be asked to sync from here), or null. */
    val pairing: StateFlow<SyncAuth.Pairing?> = _pairing.asStateFlow()

    /** This phone's id for the PC, made once. */
    val phoneId: String = sp.getString(KEY_PHONE_ID, null) ?: SyncAuth.randomHex(8).also { sp.edit().putString(KEY_PHONE_ID, it).apply() }

    private fun readPairing(): SyncAuth.Pairing? {
        val token = sp.getString(KEY_PAIR_TOKEN, null) ?: return null
        val id = sp.getString(KEY_PAIR_PC_ID, null) ?: return null
        return SyncAuth.Pairing(token, id, sp.getString(KEY_PAIR_PC_NAME, null) ?: "PC", sp.getString(KEY_PAIR_PC_ADDRESS, null) ?: "")
    }

    fun setPairing(p: SyncAuth.Pairing?) {
        sp.edit().apply {
            if (p == null) listOf(KEY_PAIR_TOKEN, KEY_PAIR_PC_ID, KEY_PAIR_PC_NAME, KEY_PAIR_PC_ADDRESS).forEach { remove(it) }
            else putString(KEY_PAIR_TOKEN, p.token).putString(KEY_PAIR_PC_ID, p.pcId).putString(KEY_PAIR_PC_NAME, p.pcName).putString(KEY_PAIR_PC_ADDRESS, p.pcAddress)
        }.apply()
        _pairing.value = p
    }

    fun setAlbumLookup(on: Boolean) {
        sp.edit().putBoolean(KEY_ALBUM_LOOKUP, on).apply()
        _albumLookup.value = on
    }

    fun setNormalize(on: Boolean) {
        sp.edit().putBoolean(KEY_NORMALIZE, on).apply()
        _normalize.value = on
    }

    fun setSort(playlistId: String, mode: String) {
        val next = _sorts.value + (playlistId to mode)
        _sorts.value = next
        sp.edit().putString(KEY_SORTS, JSONObject(next).toString()).apply()
    }

    /**
     * File whose deletion waits for the system confirmation. Saved (commit) so the deletion is
     * still finished if the app process dies while the system dialog is open.
     */
    var pendingDelete: String?
        get() = sp.getString(KEY_PENDING_DELETE, null)
        set(value) { sp.edit().putString(KEY_PENDING_DELETE, value).commit() }

    fun markRecent(playlistId: String) {
        val next = (listOf(playlistId) + _recent.value.filter { it != playlistId }).take(12)
        _recent.value = next
        writeList(KEY_RECENT, next)
    }

    private fun readList(key: String): List<String> = try {
        val arr = JSONArray(sp.getString(key, "[]"))
        List(arr.length()) { arr.getString(it) }
    } catch (_: Exception) {
        emptyList()
    }

    private fun writeList(key: String, list: List<String>) {
        sp.edit().putString(key, JSONArray(list).toString()).apply()
    }

    private fun readMap(key: String): Map<String, String> = try {
        val o = JSONObject(sp.getString(key, "{}")!!)
        o.keys().asSequence().associateWith { o.getString(it) }
    } catch (_: Exception) {
        emptyMap()
    }

    private fun readTimes(key: String): Map<String, Long> = try {
        val o = JSONObject(sp.getString(key, "{}")!!)
        o.keys().asSequence().associateWith { o.getLong(it) }
    } catch (_: Exception) {
        emptyMap()
    }

    companion object {
        private const val KEY_ROOT = "root"
        private const val KEY_LIKED = "liked"
        private const val KEY_LIKED_AT = "liked_at"
        private const val KEY_UNLIKED_AT = "unliked_at"
        private const val KEY_HIDDEN_AT = "hidden_at"
        private const val KEY_UNHIDDEN_AT = "unhidden_at"
        private const val KEY_RECENT = "recent"
        private const val KEY_HIDDEN = "hidden"
        private const val KEY_SHOW_HIDDEN = "show_hidden"
        private const val KEY_PENDING_DELETE = "pending_delete"
        private const val KEY_NORMALIZE = "normalize"
        private const val KEY_ALBUM_LOOKUP = "album_lookup"
        private const val KEY_FEWER_REPEATS = "fewer_repeats"
        private const val KEY_SORTS = "sorts"
        private const val KEY_PHONE_ID = "phone_id"
        private const val KEY_PAIR_TOKEN = "pair_token"
        private const val KEY_PAIR_PC_ID = "pair_pc_id"
        private const val KEY_PAIR_PC_NAME = "pair_pc_name"
        private const val KEY_PAIR_PC_ADDRESS = "pair_pc_address"

        @Suppress("DEPRECATION")
        val DEFAULT_ROOT: String = File(
            Environment.getExternalStorageDirectory(), "Music/MediaDrop"
        ).absolutePath
    }
}
