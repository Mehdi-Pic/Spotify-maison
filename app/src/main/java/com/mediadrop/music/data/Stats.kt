package com.mediadrop.music.data

import android.content.Context
import android.util.Log
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONObject
import java.io.File
import java.util.Calendar

/** Listening of one song. */
data class SongStats(val plays: Int, val listenedMs: Long, val lastPlayed: Long)

data class StatsData(
    /** Per song key. */
    val songs: Map<String, SongStats> = emptyMap(),
    /** Listening time per month, "2026-12" -> ms. */
    val months: Map<String, Long> = emptyMap(),
)

/**
 * Play counts and listening time. A play counts once 30 seconds (or half of a shorter song)
 * have been heard; the time listened always counts.
 */
class Stats(context: Context) {
    private val file = File(context.filesDir, "stats.json")
    private val _data = MutableStateFlow(load())
    val data: StateFlow<StatsData> = _data.asStateFlow()

    @Synchronized
    fun record(key: String, listenedMs: Long, countPlay: Boolean) {
        if (listenedMs <= 0 && !countPlay) return
        val cur = _data.value
        val old = cur.songs[key] ?: SongStats(0, 0, 0)
        val now = System.currentTimeMillis()
        val song = SongStats(old.plays + if (countPlay) 1 else 0, old.listenedMs + listenedMs, if (countPlay) now else old.lastPlayed)
        val month = monthKey(now)
        _data.value = StatsData(
            cur.songs + (key to song),
            cur.months + (month to ((cur.months[month] ?: 0L) + listenedMs)),
        )
        save()
    }

    /** A backup being restored: each count keeps the larger value, so restoring twice changes nothing. */
    @Synchronized
    fun merge(other: StatsData) {
        val cur = _data.value
        val songs = HashMap(cur.songs)
        other.songs.forEach { (k, s) ->
            val o = songs[k]
            songs[k] = if (o == null) s else SongStats(maxOf(o.plays, s.plays), maxOf(o.listenedMs, s.listenedMs), maxOf(o.lastPlayed, s.lastPlayed))
        }
        val months = HashMap(cur.months)
        other.months.forEach { (m, ms) -> months[m] = maxOf(months[m] ?: 0L, ms) }
        _data.value = StatsData(songs, months)
        save()
    }

    private fun save() {
        try {
            file.writeText(encode(_data.value).toString())
        } catch (e: Exception) {
            Log.w(TAG, "Could not save stats", e)
        }
    }

    private fun load(): StatsData = try {
        if (file.exists()) decode(JSONObject(file.readText())) else StatsData()
    } catch (e: Exception) {
        Log.w(TAG, "Stats unreadable", e)
        StatsData()
    }

    companion object {
        private const val TAG = "Stats"

        fun monthKey(time: Long): String {
            val c = Calendar.getInstance().apply { timeInMillis = time }
            return "%04d-%02d".format(c.get(Calendar.YEAR), c.get(Calendar.MONTH) + 1)
        }

        fun encode(d: StatsData) = JSONObject().apply {
            put("songs", JSONObject().apply {
                d.songs.forEach { (k, s) ->
                    put(k, JSONObject().put("p", s.plays).put("ms", s.listenedMs).put("last", s.lastPlayed))
                }
            })
            put("months", JSONObject(d.months as Map<*, *>))
        }

        fun decode(o: JSONObject): StatsData {
            val songs = HashMap<String, SongStats>()
            o.optJSONObject("songs")?.let { s ->
                s.keys().forEach { k ->
                    val e = s.getJSONObject(k)
                    songs[k] = SongStats(e.optInt("p"), e.optLong("ms"), e.optLong("last"))
                }
            }
            val months = HashMap<String, Long>()
            o.optJSONObject("months")?.let { m -> m.keys().forEach { months[it] = m.getLong(it) } }
            return StatsData(songs, months)
        }
    }
}
