package com.mediadrop.music.data

import android.content.Context
import android.os.Environment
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

    fun setLiked(list: List<String>) {
        val clean = list.distinct()
        if (clean == _liked.value) return
        _liked.value = clean
        writeList(KEY_LIKED, clean)
    }

    fun setHiddenRefs(set: Set<String>) {
        if (set == _hidden.value) return
        _hidden.value = set
        writeList(KEY_HIDDEN, set.toList())
    }

    fun setShowHidden(show: Boolean) {
        sp.edit().putBoolean(KEY_SHOW_HIDDEN, show).apply()
        _showHidden.value = show
    }

    fun setFewerRepeats(on: Boolean) {
        sp.edit().putBoolean(KEY_FEWER_REPEATS, on).apply()
        _fewerRepeats.value = on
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

    companion object {
        private const val KEY_ROOT = "root"
        private const val KEY_LIKED = "liked"
        private const val KEY_RECENT = "recent"
        private const val KEY_HIDDEN = "hidden"
        private const val KEY_SHOW_HIDDEN = "show_hidden"
        private const val KEY_PENDING_DELETE = "pending_delete"
        private const val KEY_NORMALIZE = "normalize"
        private const val KEY_FEWER_REPEATS = "fewer_repeats"
        private const val KEY_SORTS = "sorts"

        @Suppress("DEPRECATION")
        val DEFAULT_ROOT: String = File(
            Environment.getExternalStorageDirectory(), "Music/MediaDrop"
        ).absolutePath
    }
}
