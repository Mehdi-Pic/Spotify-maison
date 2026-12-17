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
 *
 * Besides these totals, every listening is written with its date to a history file (one line
 * each, see [Listen]): the recap of any period is computed from it.
 */
class Stats(context: Context) {
    private val file = File(context.filesDir, "stats.json")
    private val _data = MutableStateFlow(load())
    val data: StateFlow<StatsData> = _data.asStateFlow()

    private val historyFile = File(context.filesDir, "history.log")
    /** The listening going on, rewritten as it grows; it joins the history file when it ends. */
    private val openFile = File(context.filesDir, "history.open")
    private val _history = MutableStateFlow(loadHistory())
    /** Finished listenings, oldest first. */
    val history: StateFlow<List<Listen>> = _history.asStateFlow()
    private val _open = MutableStateFlow<Listen?>(null)
    /** The listening going on, not yet in [history]. */
    val open: StateFlow<Listen?> = _open.asStateFlow()
    private var openSession = 0L
    private var openTouched = 0L

    /**
     * @param session changes with each queue item played: what is heard of one item, without a
     *   long break, is one listening in the history
     */
    @Synchronized
    fun record(key: String, listenedMs: Long, countPlay: Boolean, session: Long = 0) {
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
        log(key, listenedMs, countPlay, session, now)
    }

    private fun log(key: String, ms: Long, counted: Boolean, session: Long, now: Long) {
        val o = _open.value
        val e = if (o != null && o.key == key && session == openSession && now - openTouched < SAME_LISTEN_MS) {
            Listen(o.start, key, o.ms + ms, o.counted || counted)
        } else {
            closeOpen()
            openSession = session
            Listen(now - ms, key, ms, counted)
        }
        openTouched = now
        _open.value = e
        try {
            openFile.writeText(e.line())
        } catch (ex: Exception) {
            Log.w(TAG, "Could not save the current listening", ex)
        }
    }

    private fun closeOpen() {
        val o = _open.value ?: return
        _open.value = null
        try {
            historyFile.appendText(o.line() + "\n")
            openFile.delete()
        } catch (ex: Exception) {
            Log.w(TAG, "Could not save history", ex)
        }
        _history.value = _history.value + o
    }

    /** Every listening, the current one included, as lines for a backup. */
    @Synchronized
    fun historyLines(): List<String> = (_history.value + listOfNotNull(_open.value)).map { it.line() }

    /** A backup being restored: its listenings are added, those already here stay once. */
    @Synchronized
    fun mergeHistory(lines: List<String>) {
        val other = lines.mapNotNull(Listen::parse)
        if (other.isEmpty()) return
        closeOpen()
        val all = Listen.merge(_history.value, other)
        try {
            val tmp = File(historyFile.path + ".tmp")
            tmp.bufferedWriter().use { w -> all.forEach { w.write(it.line()); w.newLine() } }
            if (!tmp.renameTo(historyFile)) tmp.copyTo(historyFile, overwrite = true).also { tmp.delete() }
        } catch (ex: Exception) {
            Log.w(TAG, "Could not save history", ex)
        }
        _history.value = all
    }

    private fun loadHistory(): List<Listen> = try {
        val list = ArrayList<Listen>()
        if (historyFile.exists()) historyFile.forEachLine { l -> Listen.parse(l)?.let(list::add) }
        // The listening that was going on when the app last stopped.
        if (openFile.exists()) {
            Listen.parse(openFile.readText().trim())?.let { o ->
                if (list.none { it.start == o.start && it.key == o.key }) {
                    historyFile.appendText(o.line() + "\n")
                    list.add(o)
                }
            }
            openFile.delete()
        }
        list
    } catch (e: Exception) {
        Log.w(TAG, "History unreadable", e)
        emptyList()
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
        /** Resuming a song after a longer pause than this starts a new listening. */
        private const val SAME_LISTEN_MS = 30 * 60_000L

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
