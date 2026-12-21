package com.mediadrop.music.data

import android.content.Context
import android.util.Log
import com.mediadrop.music.sync.StateMerge
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID

/** A playlist made in the app: an ordered list of song keys, no files of its own. */
data class UserPlaylist(
    val id: String,
    val name: String,
    val keys: List<String>,
    val created: Long,
    /** When its name or songs last changed (ms); 0: not known (from before a sync used it). */
    val modified: Long = 0,
)

/**
 * Playlists made in the app. Unlike folder playlists, a song can be in several of them and
 * nothing is copied: they only list song keys ([Track.key]).
 */
class UserPlaylists(context: Context) {
    private val file = File(context.filesDir, "playlists.json")
    private val deletedFile = File(context.filesDir, "playlists_deleted.json")
    /** Deleted playlists (id -> ms), so that a sync deletes them on the other side too. */
    private var deleted: Map<String, Long> = loadDeleted()
    private val _all = MutableStateFlow(load())
    val all: StateFlow<List<UserPlaylist>> = _all.asStateFlow()

    fun get(id: String) = _all.value.firstOrNull { it.id == id }

    fun create(name: String, keys: List<String> = emptyList()): String {
        val id = USER_PREFIX + UUID.randomUUID().toString().take(12)
        val clean = name.trim().ifEmpty { "My playlist" }
        update { it + UserPlaylist(id, clean, keys.distinct(), System.currentTimeMillis()) }
        return id
    }

    fun rename(id: String, name: String) = edit(id) { it.copy(name = name.trim().ifEmpty { it.name }) }

    fun delete(id: String) = update { list -> list.filter { it.id != id } }

    /** Adds songs at the end; songs already in the playlist are left where they are. */
    fun add(id: String, keys: List<String>): Int {
        var added = 0
        edit(id) { p ->
            val fresh = keys.distinct().filter { it !in p.keys }
            added = fresh.size
            p.copy(keys = p.keys + fresh)
        }
        return added
    }

    fun remove(id: String, key: String) = edit(id) { p -> p.copy(keys = p.keys - key) }

    fun move(id: String, from: Int, to: Int) = edit(id) { p ->
        if (from !in p.keys.indices || to !in p.keys.indices) return@edit p
        val l = p.keys.toMutableList()
        l.add(to, l.removeAt(from))
        p.copy(keys = l)
    }

    /** The playlists and the deleted ones, with their times (StateMerge). */
    @Synchronized
    fun lists() = StateMerge.Lists(_all.value, deleted)

    /** Changes them all, times included (a sync or a restored backup). */
    @Synchronized
    fun change(block: (StateMerge.Lists) -> StateMerge.Lists) {
        val next = block(lists())
        if (next == lists()) return
        deleted = next.off
        _all.value = next.on
        try {
            deletedFile.writeText(JSONObject(next.off).toString())
            file.writeText(encode(next.on).toString())
        } catch (e: Exception) {
            Log.w(TAG, "Could not save playlists", e)
        }
    }

    private fun edit(id: String, block: (UserPlaylist) -> UserPlaylist) =
        update { list -> list.map { if (it.id == id) block(it) else it } }

    @Synchronized
    private fun update(block: (List<UserPlaylist>) -> List<UserPlaylist>) {
        val next = block(_all.value)
        if (next != _all.value) change { StateMerge.changeLists(it, next, System.currentTimeMillis()) }
    }

    private fun loadDeleted(): Map<String, Long> = try {
        if (deletedFile.exists()) times(JSONObject(deletedFile.readText())) else emptyMap()
    } catch (e: Exception) {
        Log.w(TAG, "Deleted playlists unreadable", e)
        emptyMap()
    }

    private fun load(): List<UserPlaylist> = try {
        if (file.exists()) decode(JSONArray(file.readText())) else emptyList()
    } catch (e: Exception) {
        Log.w(TAG, "Playlists unreadable", e)
        emptyList()
    }

    companion object {
        private const val TAG = "UserPlaylists"

        fun encode(list: List<UserPlaylist>) = JSONArray().apply {
            list.forEach { p ->
                put(JSONObject().apply {
                    put("id", p.id); put("name", p.name); put("created", p.created); put("modified", p.modified)
                    put("keys", JSONArray(p.keys))
                })
            }
        }

        fun decode(arr: JSONArray): List<UserPlaylist> = List(arr.length()) { i ->
            val o = arr.getJSONObject(i)
            val k = o.getJSONArray("keys")
            UserPlaylist(
                o.getString("id"), o.getString("name"),
                List(k.length()) { k.getString(it) }, o.optLong("created"), o.optLong("modified"),
            )
        }

        /** {name: ms} as a map. */
        fun times(o: JSONObject?): Map<String, Long> = o?.keys()?.asSequence()?.associateWith { o.optLong(it) }.orEmpty()
    }
}
