package com.mediadrop.music.data

import android.content.Context
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.security.MessageDigest

data class LyricLine(val timeMs: Long, val text: String)

sealed interface Lyrics {
    /** Lines with their time: the player highlights the current one. */
    data class Synced(val lines: List<LyricLine>) : Lyrics
    data class Plain(val text: String) : Lyrics
    data object Instrumental : Lyrics
    data object NotFound : Lyrics
    data class Failed(val reason: String) : Lyrics
}

/**
 * Lyrics from LRCLIB (lrclib.net, free, no account), kept on the phone once found so they
 * show offline afterwards. "Not found" is remembered for a week.
 */
class LyricsRepository(context: Context) {
    private val dir = File(context.filesDir, "lyrics").apply { mkdirs() }

    suspend fun get(track: Track): Lyrics = withContext(Dispatchers.IO) {
        val file = File(dir, hash(track.key) + ".json")
        cached(file)?.let { return@withContext it }
        try {
            val found = fetch(track)
            val o = JSONObject().put("at", System.currentTimeMillis())
            if (found == null) o.put("none", true)
            else {
                o.put("synced", found.optString("syncedLyrics").takeIf { it != "null" }.orEmpty())
                o.put("plain", found.optString("plainLyrics").takeIf { it != "null" }.orEmpty())
                o.put("instrumental", found.optBoolean("instrumental"))
            }
            file.writeText(o.toString())
            parse(o)
        } catch (e: Exception) {
            Log.w(TAG, "Lyrics lookup failed for ${track.title}", e)
            Lyrics.Failed("No connection")
        }
    }

    private fun cached(file: File): Lyrics? = try {
        if (!file.exists()) null
        else {
            val o = JSONObject(file.readText())
            if (o.optBoolean("none") && System.currentTimeMillis() - o.optLong("at") > RETRY_MS) null else parse(o)
        }
    } catch (_: Exception) {
        null
    }

    private fun parse(o: JSONObject): Lyrics {
        if (o.optBoolean("none")) return Lyrics.NotFound
        val synced = o.optString("synced")
        if (synced.isNotBlank()) {
            val lines = parseLrc(synced)
            if (lines.isNotEmpty()) return Lyrics.Synced(lines)
        }
        val plain = o.optString("plain")
        if (plain.isNotBlank()) return Lyrics.Plain(plain.trim())
        return if (o.optBoolean("instrumental")) Lyrics.Instrumental else Lyrics.NotFound
    }

    /** Exact match first (artist, title, album, length), then a search close to the length. */
    private fun fetch(t: Track): JSONObject? {
        val artist = splitArtists(t.artist).firstOrNull() ?: t.artist
        val title = t.title.replace(Regex("""\s*[(\[][^)\]]*(remaster|version|edit|live|mono|stereo)[^)\]]*[)\]]""", RegexOption.IGNORE_CASE), "").trim()
        val secs = t.durationMs / 1000
        val exact = buildString {
            append("$API/get?artist_name=").append(enc(artist)).append("&track_name=").append(enc(title))
            if (t.album.isNotBlank()) append("&album_name=").append(enc(t.album))
            if (secs > 0) append("&duration=").append(secs)
        }
        http(exact)?.let { return JSONObject(it) }
        val search = http("$API/search?track_name=${enc(title)}&artist_name=${enc(artist)}") ?: return null
        val arr = JSONArray(search)
        var best: JSONObject? = null
        var bestScore = Double.MAX_VALUE
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            val diff = if (secs > 0) kotlin.math.abs(o.optDouble("duration", 0.0) - secs) else 0.0
            if (diff > 8) continue
            // Synced lyrics first, then the closest length.
            val score = diff + if (o.optString("syncedLyrics").let { it.isBlank() || it == "null" }) 100 else 0
            if (score < bestScore) { best = o; bestScore = score }
        }
        return best
    }

    /** The body, or null on 404; other errors throw. */
    private fun http(url: String): String? {
        val conn = URL(url).openConnection() as HttpURLConnection
        conn.connectTimeout = 10_000
        conn.readTimeout = 15_000
        conn.setRequestProperty("User-Agent", "MediaDropMusic/1.0 (personal music player)")
        try {
            val code = conn.responseCode
            if (code == 404) return null
            if (code !in 200..299) throw IllegalStateException("LRCLIB answered $code")
            return conn.inputStream.bufferedReader().readText()
        } finally {
            conn.disconnect()
        }
    }

    companion object {
        private const val TAG = "Lyrics"
        private const val API = "https://lrclib.net/api"
        private const val RETRY_MS = 7L * 24 * 3600 * 1000
        private val TIME = Regex("""\[(\d+):(\d+(?:[.:]\d+)?)]""")

        private fun enc(s: String) = URLEncoder.encode(s, "UTF-8")

        private fun hash(s: String) = MessageDigest.getInstance("SHA-1").digest(s.toByteArray())
            .joinToString("") { "%02x".format(it) }.take(24)

        /** "[01:02.34] text" lines (several times per line allowed), sorted by time. */
        fun parseLrc(lrc: String): List<LyricLine> {
            val out = ArrayList<LyricLine>()
            lrc.lineSequence().forEach { line ->
                val times = TIME.findAll(line).toList()
                if (times.isEmpty()) return@forEach
                val text = line.substring(times.last().range.last + 1).trim()
                times.forEach { m ->
                    val min = m.groupValues[1].toLong()
                    val sec = m.groupValues[2].replace(':', '.').toDouble()
                    out.add(LyricLine(min * 60_000 + (sec * 1000).toLong(), text))
                }
            }
            return out.sortedBy { it.timeMs }
        }
    }
}
