package com.mediadrop.music.data

import android.util.Log
import com.mediadrop.music.MusicApp
import com.mediadrop.music.data.AlbumMatch.Found
import com.mediadrop.music.data.AlbumMatch.Song
import com.mediadrop.music.sync.TagWriter
import com.mediadrop.music.widget.MusicWidget
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import kotlin.math.abs

/**
 * Album, year, track number and cover of downloaded songs, from MusicBrainz and the Cover Art
 * Archive: looked up while the audio comes in, written only when the match is sure
 * ([AlbumMatch]). A download never fails because of it and waits for it only a moment; what
 * comes later is written into the saved song ([finishLate]), also after the app was closed.
 */
class AlbumLookup(private val app: MusicApp) {
    /** A sure match and its cover. */
    class Match(val found: Found, val cover: ByteArray?) {
        /** "Violator, 1990". */
        val text get() = listOfNotNull(found.album, found.year).joinToString(", ")

        fun edit() = TagWriter.Edit(
            found.album.ifEmpty { null }, found.year?.toString(), found.track,
            cover?.let { if (it[0] == 0x89.toByte()) "image/png" else "image/jpeg" }, cover,
        )
    }

    /** A lookup going on. The file's own [length] decides, once the audio is there. */
    class Session(val length: CompletableDeferred<Long>, val answer: Deferred<Result<Match?>>) {
        fun cancel() = answer.cancel()
    }

    private class Asked(val song: Song, val answer: Any?, val more: String?, val details: Any?)

    /** [durationMs]: the length the source announces (0: unknown). */
    fun start(title: String, artist: String, durationMs: Long, scope: CoroutineScope = app.scope): Session {
        val length = CompletableDeferred<Long>()
        val announced = Song(title, artist, durationMs)
        return Session(length, scope.async(Dispatchers.IO) {
            runCatching {
                val early = if (durationMs > 0) runCatching { ask(announced, ANNOUNCED_GAP_MS) } else null
                val likely = early?.getOrNull()?.let { AlbumMatch.choose(announced, it.answer, it.details) }?.takeIf { it.doubt == null }
                val cover = likely?.let { cover(it) }
                val song = Song(title, artist, length.await())
                val found = if (early == null) ask(song).let { AlbumMatch.choose(song, it.answer, it.details) } else settle(early.getOrThrow(), song)
                found?.takeIf { it.doubt == null }?.let { Match(it, if (it.release == likely?.release) cover else cover(it)) }
            }
        })
    }

    private suspend fun ask(s: Song, extra: Long = 0): Asked {
        val answer = AlbumMatch.clause(s, AlbumMatch.MAX_LENGTH_GAP_MS + extra)?.let { search(it) }
        val more = AlbumMatch.detailClause(s, answer)
        return Asked(s, answer, more, more?.let { search(it) })
    }

    /** The song's record, now that its real length is known; asks again only when it must. */
    private suspend fun settle(a: Asked, s: Song): Found? {
        val m = a.answer as? Map<*, *>
        val cut = ((m?.get("count") as? Number)?.toInt() ?: 0) > ((m?.get("recordings") as? List<*>)?.size ?: 0)
        if (cut || abs(a.song.durationMs - s.durationMs) > ANNOUNCED_GAP_MS) return ask(s).let { AlbumMatch.choose(s, it.answer, it.details) }
        val more = AlbumMatch.detailClause(s, a.answer)
        return AlbumMatch.choose(s, a.answer, if (more == a.more) a.details else more?.let { search(it) })
    }

    // ---- Network ----

    private val turn = Mutex()
    private var lastAsked = 0L

    /** One question to MusicBrainz, at most one a second; asked again while it is overloaded. */
    private suspend fun search(query: String): Any? {
        val url = "https://musicbrainz.org/ws/2/recording/?fmt=json&limit=100&query=" + URLEncoder.encode(query, "UTF-8")
        var busy = 0
        var down = 0
        while (true) {
            turn.withLock {
                delay(lastAsked + MB_GAP_MS - android.os.SystemClock.elapsedRealtime())
                lastAsked = android.os.SystemClock.elapsedRealtime()
            }
            try {
                val (status, body) = get(url)
                if (status == 200) return plain(JSONObject(String(body)))
                if (status != 429 && status < 500) throw IllegalStateException("MusicBrainz answered $status")
                down = 0
                if (++busy >= MAX_BUSY) throw IllegalStateException("MusicBrainz is overloaded")
            } catch (e: IOException) {
                busy++
                if (++down >= MAX_DOWN) throw e
            }
            delay(minOf(1_000L + 500 * busy, 4_000L))
        }
    }

    /** The front cover of the release (else of its release group), as it is. */
    private suspend fun cover(f: Found): ByteArray? {
        val urls = listOf("release/${f.release}", "release-group/${f.group}")
        for (u in urls) for (attempt in 1..2) {
            val (status, body) = try {
                get("https://coverartarchive.org/$u/front-500")
            } catch (_: IOException) { 0 to ByteArray(0) }
            val jpeg = body.size > 3 && body[0] == 0xFF.toByte() && body[1] == 0xD8.toByte()
            val png = body.size > 3 && body[0] == 0x89.toByte() && body[1] == 'P'.code.toByte()
            if (status == 200 && (jpeg || png)) return body
            if (status == 404) break
            delay(1_000)
        }
        return null
    }

    private fun get(address: String): Pair<Int, ByteArray> {
        var url = URL(address)
        // The archive redirects from https to http and back, which Java does not follow by itself.
        repeat(6) {
            if (url.protocol == "http") url = URL("https" + url.toString().removePrefix("http"))
            val conn = (url.openConnection() as HttpURLConnection).apply {
                connectTimeout = 10_000
                readTimeout = 20_000
                instanceFollowRedirects = false
                setRequestProperty("User-Agent", USER_AGENT)
                setRequestProperty("Accept", if ("musicbrainz" in url.host) "application/json" else "*/*")
            }
            try {
                val status = conn.responseCode
                val next = conn.getHeaderField("Location")
                if (status in 300..399 && next != null) {
                    url = URL(url, next)
                    return@repeat
                }
                val body = if (status == 200) conn.inputStream.use { i -> ByteArrayOutputStream().also { i.copyTo(it) }.toByteArray() } else ByteArray(0)
                return status to body
            } finally {
                conn.disconnect()
            }
        }
        throw IOException("too many redirects")
    }

    private fun plain(v: Any?): Any? = when (v) {
        is JSONObject -> v.keys().asSequence().associateWith { plain(v.get(it)) }
        is JSONArray -> List(v.length()) { plain(v.get(it)) }
        JSONObject.NULL -> null
        else -> v
    }

    // ---- Songs saved before their album was found ----

    class Late(val path: String, val title: String, val artist: String, val durationMs: Long, val session: Session? = null)

    private val file = File(app.filesDir, "albums-later.json")
    private val late = ArrayList<Late>()
    private val wake = Channel<Unit>(Channel.CONFLATED)

    fun later(x: Late) {
        synchronized(late) { late.add(x); save() }
        wake.trySend(Unit)
    }

    private fun save() {
        if (late.isEmpty()) { file.delete(); return }
        val tmp = File(file.path + ".tmp")
        tmp.writeText(JSONArray(late.map { JSONObject().put("path", it.path).put("title", it.title).put("artist", it.artist).put("ms", it.durationMs) }).toString())
        tmp.renameTo(file)
    }

    /** Works through the list for as long as the app runs. */
    suspend fun finishLate() = withContext(Dispatchers.IO) {
        runCatching {
            val a = JSONArray(file.readText())
            synchronized(late) { for (i in 0 until a.length()) a.getJSONObject(i).let { late.add(Late(it.getString("path"), it.getString("title"), it.getString("artist"), it.getLong("ms"))) } }
        }
        while (true) {
            var written = false
            if (app.prefs.albumLookup.value) for (x in synchronized(late) { late.toList() }) {
                val r = runCatching { finish(x) }.onFailure { Log.w(TAG, "Album of ${x.path} later: $it") }
                synchronized(late) {
                    val at = late.indexOf(x)
                    // Without its session, which has given its answer.
                    if (r.isSuccess) late.removeAt(at) else late[at] = Late(x.path, x.title, x.artist, x.durationMs)
                    save()
                }
                r.getOrNull()?.let {
                    app.downloads.albumDone(x.path, it)
                    if (it.isNotEmpty()) written = true
                }
            }
            if (written) {
                app.repository.rescan(app.prefs.root.value)
                MusicWidget.refresh(app)
            }
            withTimeoutOrNull(if (synchronized(late) { late.isEmpty() }) Long.MAX_VALUE else AGAIN_MS) { wake.receive() }
        }
    }

    /** What was written, "" for nothing; throws to be tried again later. */
    private suspend fun finish(x: Late): String {
        val f = File(x.path)
        if (!f.exists()) return ""
        val session = x.session ?: start(x.title, x.artist, 0).also { it.length.complete(x.durationMs) }
        val m = session.answer.await().getOrThrow() ?: return ""
        if (!f.exists()) return ""
        return if (app.tagFixer.applyDownloaded(f, m)) m.text else ""
    }

    companion object {
        private const val TAG = "AlbumLookup"
        /** The app and its public project page, as MusicBrainz asks; nothing about who uses it. */
        private const val USER_AGENT = "MediaDropMusic/0.1 ( https://github.com/Mehdi-Pic/Spotify-maison )"
        private const val MB_GAP_MS = 1_100L
        /** "Busy" answers in a row before giving up (about two and a half minutes). */
        private const val MAX_BUSY = 40
        private const val MAX_DOWN = 5
        /** How far the real length may be from the announced one for its answers to still tell. */
        private const val ANNOUNCED_GAP_MS = 2_000L
        private const val AGAIN_MS = 10 * 60_000L
        /** How long a downloaded song waits for its album before it is saved as it is. */
        const val SHORT_WAIT_MS = 4_000L
    }
}
