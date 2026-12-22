package com.mediadrop.music.data

import android.content.ContentValues
import android.content.Context
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.util.Log
import com.mediadrop.music.MusicApp
import com.mediadrop.music.sync.TagWriter
import com.yausername.ffmpeg.FFmpeg
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.URL

/** A song found by [Downloader.search]. */
data class SongResult(
    val videoId: String,
    val title: String,
    val artist: String,
    val album: String,
    val duration: String,
    /** Square cover, ~544 px. */
    val coverUrl: String,
) {
    val durationMs: Long get() = parseDuration(duration)

    fun toItem() = DownloadItem(
        source = "https://music.youtube.com/watch?v=$videoId",
        title = title, artist = artist, album = album, coverUrl = coverUrl, durationMs = durationMs,
    )
}

/** "3:28" or "1:02:03" -> ms (0 when unreadable). */
fun parseDuration(s: String): Long =
    s.trim().split(':').map { it.toLongOrNull() ?: return 0 }.fold(0L) { acc, v -> acc * 60 + v } * 1000

/**
 * One song to download. [source] is what yt-dlp downloads; null means "find it on YouTube
 * Music" from the artist, title and length (Spotify links).
 */
data class DownloadItem(
    val source: String?,
    val title: String,
    val artist: String,
    val album: String = "",
    val coverUrl: String = "",
    val durationMs: Long = 0,
)

/**
 * Searches YouTube Music and downloads a song as a tagged MP3 into the music folder, with
 * yt-dlp and ffmpeg running on the phone (youtubedl-android).
 */
class Downloader(private val app: MusicApp) {
    private val context: Context = app
    private val initLock = Mutex()
    private var initialized = false
    private val sp = context.getSharedPreferences("downloader", Context.MODE_PRIVATE)

    /** Songs matching [query], best match first. */
    suspend fun search(query: String): List<SongResult> = withContext(Dispatchers.IO) {
        val body = JSONObject().apply {
            put("context", JSONObject().put("client", JSONObject().apply {
                put("clientName", "WEB_REMIX")
                put("clientVersion", "1.20251124.01.00")
                put("hl", "en")
            }))
            put("query", query)
            put("params", SONGS_FILTER)
        }
        val conn = (URL("https://music.youtube.com/youtubei/v1/search?prettyPrint=false").openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            connectTimeout = 15_000
            readTimeout = 20_000
            doOutput = true
            setRequestProperty("Content-Type", "application/json")
            setRequestProperty("User-Agent", USER_AGENT)
            setRequestProperty("Origin", "https://music.youtube.com")
        }
        try {
            conn.outputStream.use { it.write(body.toString().toByteArray()) }
            if (conn.responseCode != 200) throw IllegalStateException("search answered ${conn.responseCode}")
            val json = JSONObject(conn.inputStream.bufferedReader().readText())
            buildList { collectSongs(json, this) }.distinctBy { it.videoId }.take(8)
        } finally {
            conn.disconnect()
        }
    }

    private fun collectSongs(node: Any?, out: MutableList<SongResult>) {
        when (node) {
            is JSONObject -> {
                node.optJSONObject("musicResponsiveListItemRenderer")?.let { r ->
                    parseSong(r)?.let(out::add)
                    return
                }
                node.keys().forEach { collectSongs(node.opt(it), out) }
            }
            is JSONArray -> for (i in 0 until node.length()) collectSongs(node.opt(i), out)
        }
    }

    private fun parseSong(r: JSONObject): SongResult? = runCatching {
        val videoId = r.optJSONObject("playlistItemData")?.optString("videoId").orEmpty()
        if (videoId.isEmpty()) return null
        val cols = r.getJSONArray("flexColumns")
        fun runs(i: Int): List<String> {
            val arr = cols.optJSONObject(i)?.optJSONObject("musicResponsiveListItemFlexColumnRenderer")
                ?.optJSONObject("text")?.optJSONArray("runs") ?: return emptyList()
            return List(arr.length()) { arr.getJSONObject(it).optString("text") }
        }
        val title = runs(0).joinToString("")
        // "Artist[, Artist & Artist] • Album • 3:28"
        val parts = runs(1).joinToString("").split(" • ")
        val thumbs = r.getJSONObject("thumbnail").getJSONObject("musicThumbnailRenderer")
            .getJSONObject("thumbnail").getJSONArray("thumbnails")
        val thumb = thumbs.getJSONObject(thumbs.length() - 1).getString("url")
        SongResult(
            videoId = videoId,
            title = title,
            artist = parts.getOrElse(0) { "" },
            album = if (parts.size >= 3) parts[1] else "",
            duration = if (parts.size >= 2) parts.last() else "",
            coverUrl = thumb.replace(Regex("=w\\d+-h\\d+.*$"), "=w544-h544-l90-rj"),
        )
    }.getOrNull()

    private suspend fun ensureInit() = initLock.withLock {
        if (initialized) return@withLock
        withContext(Dispatchers.IO) {
            YoutubeDL.getInstance().init(context)
            FFmpeg.getInstance().init(context)
            initialized = true
            // YouTube changes often: keep yt-dlp current (at most once a day, failures ignored).
            val last = sp.getLong(KEY_UPDATED, 0)
            if (System.currentTimeMillis() - last > 24 * 3600_000L) {
                runCatching {
                    YoutubeDL.getInstance().updateYoutubeDL(context, YoutubeDL.UpdateChannel._STABLE)
                    sp.edit().putLong(KEY_UPDATED, System.currentTimeMillis()).apply()
                }.onFailure { Log.w(TAG, "yt-dlp update failed", it) }
            }
            Log.i(TAG, "yt-dlp ${YoutubeDL.getInstance().versionName(context)}")
        }
    }

    /**
     * Downloads [song] as `Artist - Title.mp3` into [folder] (an absolute path in shared
     * storage) and returns the saved file's path. [onProgress] gets 0..1 and a stage label.
     * [album]: its album being looked up meanwhile; written into the file when the answer is
     * there (or comes within a moment), else left to [AlbumLookup.later].
     */
    suspend fun download(
        item: DownloadItem,
        folder: String,
        processId: String,
        album: AlbumLookup.Session?,
        cancelled: () -> Boolean,
        onProgress: (Float, String) -> Unit,
    ): Saved {
        onProgress(0f, "Preparing…")
        var song = item
        if (song.source == null) {
            onProgress(0f, "Finding it on YouTube Music…")
            val match = bestMatch(song) ?: throw IllegalStateException("not found on YouTube Music")
            song = song.copy(
                source = "https://music.youtube.com/watch?v=${match.videoId}",
                coverUrl = song.coverUrl.ifBlank { match.coverUrl },
                album = song.album.ifBlank { match.album },
            )
        }
        ensureInit()
        return withContext(Dispatchers.IO) {
            val work = File(context.cacheDir, "download/$processId").apply { deleteRecursively(); mkdirs() }
            try {
                val req = YoutubeDLRequest(song.source!!).apply {
                    addOption("--no-playlist")
                    addOption("-f", "bestaudio/best")
                    addOption("-x")
                    addOption("--audio-format", "mp3")
                    addOption("--audio-quality", "0")
                    addOption("--no-mtime")
                    addOption("-o", File(work, "audio.%(ext)s").path)
                }
                onProgress(0f, "Downloading…")
                YoutubeDL.getInstance().execute(req, processId) { p, _, _ ->
                    // yt-dlp reports -1 before the download starts; 100% is followed by the conversion.
                    if (p >= 0) onProgress((p / 100f) * 0.9f, if (p >= 100f) "Converting…" else "Downloading…")
                }
                val mp3 = work.listFiles()?.firstOrNull { it.extension.equals("mp3", true) }
                    ?: throw IllegalStateException("yt-dlp produced no MP3")
                val length = album?.let { lengthOf(mp3) }
                if (length != null) album.length.complete(length)
                onProgress(0.92f, "Adding cover…")
                val cover = squareCover(song.coverUrl)
                val tagged = File(work, "tagged.mp3")
                Id3.write(mp3, tagged, song.title, song.artist, song.album, cover)
                val answer = if (length == null) null else withTimeoutOrNull(AlbumLookup.SHORT_WAIT_MS) {
                    while (!album.answer.isCompleted && !cancelled()) delay(50)
                    if (album.answer.isCompleted) album.answer.await() else null
                }
                if (cancelled()) throw IllegalStateException("Cancelled")
                val match = answer?.getOrNull()
                val full = match?.let { m -> runCatching { withAlbum(tagged, m, song.album) }.onFailure { Log.w(TAG, "Album not written", it) }.getOrNull() }
                onProgress(0.97f, "Saving…")
                val path = save(full ?: tagged, folder, fileName(song))
                onProgress(1f, "Done")
                if (length != null && (answer == null || answer.isFailure))
                    app.albums.later(AlbumLookup.Late(path, song.title, song.artist, length, album.takeIf { answer == null }))
                Saved(path, if (full != null) match.text else null, late = length != null && (answer == null || answer.isFailure))
            } finally {
                work.deleteRecursively()
            }
        }
    }

    /** [album]: "Violator, 1990" when it was written; [late]: still being looked up. */
    class Saved(val path: String, val album: String?, val late: Boolean)

    private fun lengthOf(mp3: File): Long? {
        val mmr = android.media.MediaMetadataRetriever()
        return try {
            mmr.setDataSource(mp3.path)
            mmr.extractMetadata(android.media.MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull()
        } catch (_: RuntimeException) {
            null
        } finally {
            runCatching { mmr.release() }
        }
    }

    /** A copy of [song] with [m] in its tag, or null when it is not sure for it. */
    private fun withAlbum(song: File, m: AlbumLookup.Match, sourceAlbum: String): File? {
        if (!AlbumMatch.sure(sourceAlbum, m.found)) return null
        val old = TagWriter.readTag(song)
        val tag = TagWriter.edit(old, m.edit())
        val (a, b) = TagWriter.frames(old) to TagWriter.frames(tag)
        check(listOf("TIT2", "TPE1").all { TagWriter.text(a, it) == TagWriter.text(b, it) }) { "title or artist would change" }
        return File(song.path + ".album").also {
            TagWriter.write(song, tag, it)
            check(TagWriter.sameAudio(song, it)) { "the sound differs" }
        }
    }

    /**
     * The YouTube Music song for a Spotify track: the best ranked result whose length is
     * within 7 seconds, else the first result (like the PC engine).
     */
    suspend fun bestMatch(item: DownloadItem): SongResult? {
        val results = search("${item.artist} ${item.title}".trim())
        if (results.isEmpty()) return null
        val want = item.durationMs
        val close = if (want > 0) results.filter { kotlin.math.abs(it.durationMs - want) <= 7_000 } else emptyList()
        return close.firstOrNull() ?: results.first()
    }

    /**
     * Raw output of `yt-dlp -J --flat-playlist` for a link (a video, a playlist, a SoundCloud
     * set…), without downloading anything.
     */
    suspend fun probe(url: String): JSONObject {
        ensureInit()
        return withContext(Dispatchers.IO) {
            val req = YoutubeDLRequest(url).apply {
                addOption("-J")
                addOption("--flat-playlist")
                addOption("--no-warnings")
            }
            JSONObject(YoutubeDL.getInstance().execute(req, null).out)
        }
    }

    /** The cover as a square JPEG (YouTube thumbnails are 16:9 or letterboxed 4:3), ≤ 600 px. */
    private fun squareCover(url: String): ByteArray? {
        if (url.isBlank()) return null
        val candidates = if ("ytimg.com/vi/" in url && "maxresdefault" in url)
            listOf(url, url.replace("maxresdefault", "hqdefault")) else listOf(url)
        for (u in candidates) {
            val bytes = runCatching { httpBytes(u) }.getOrNull() ?: continue
            val bmp = android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: continue
            var w = bmp.width
            var h = bmp.height
            var top = 0
            // hqdefault is 4:3 with black bars around a 16:9 picture.
            if ("hqdefault" in u && w * 3 == h * 4) {
                val inner = w * 9 / 16
                top = (h - inner) / 2
                h = inner
            }
            val side = minOf(w, h)
            val left = (w - side) / 2
            val y = top + (h - side) / 2
            var square = android.graphics.Bitmap.createBitmap(bmp, left, y, side, side)
            if (side > 600) square = android.graphics.Bitmap.createScaledBitmap(square, 600, 600, true)
            val out = ByteArrayOutputStream()
            square.compress(android.graphics.Bitmap.CompressFormat.JPEG, 90, out)
            return out.toByteArray()
        }
        return null
    }

    fun cancel(processId: String) {
        runCatching { YoutubeDL.getInstance().destroyProcessById(processId) }
    }

    /**
     * Copies [file] into [folder] under a free name; returns the saved path. [name] keeps its
     * extension (".mp3" when it has none); Wi-Fi sync uses this for every audio format.
     */
    fun save(file: File, folder: String, name: String): String {
        val dir = File(folder)
        val ext = name.substringAfterLast('.', "").lowercase().takeIf { it.length in 2..4 } ?: "mp3"
        val base = if (name.lowercase().endsWith(".$ext")) name.dropLast(ext.length + 1) else name
        val free = generateSequence(1) { it + 1 }
            .map { if (it == 1) "$base.$ext" else "$base ($it).$ext" }
            .first { !File(dir, it).exists() }
        val mime = android.webkit.MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "audio/mpeg"
        val external = Environment.getExternalStorageDirectory().absolutePath
        if (Build.VERSION.SDK_INT >= 29 && dir.absolutePath.startsWith("$external/")) {
            // Android 10+: shared storage is written through MediaStore (no storage permission).
            val relative = dir.absolutePath.removePrefix("$external/") + "/"
            val values = ContentValues().apply {
                put(MediaStore.Audio.Media.DISPLAY_NAME, free)
                put(MediaStore.Audio.Media.MIME_TYPE, mime)
                put(MediaStore.Audio.Media.RELATIVE_PATH, relative)
                put(MediaStore.Audio.Media.IS_PENDING, 1)
            }
            val collection = if (relative.startsWith(Environment.DIRECTORY_DOWNLOADS + "/"))
                MediaStore.Downloads.EXTERNAL_CONTENT_URI
            else MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
            val resolver = context.contentResolver
            val uri = resolver.insert(collection, values)
                ?: throw IllegalStateException("Android refused to create the file in $relative")
            try {
                resolver.openOutputStream(uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
                resolver.update(uri, ContentValues().apply { put(MediaStore.Audio.Media.IS_PENDING, 0) }, null, null)
            } catch (t: Throwable) {
                resolver.delete(uri, null, null)
                throw t
            }
            // MediaStore may have picked another name; find what it wrote.
            resolver.query(uri, arrayOf(MediaStore.Audio.Media.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) return File(dir, c.getString(0)).path
            }
            return File(dir, free).path
        }
        dir.mkdirs()
        val target = File(dir, free)
        file.copyTo(target)
        android.media.MediaScannerConnection.scanFile(context, arrayOf(target.path), null, null)
        return target.path
    }

    private fun httpBytes(url: String): ByteArray {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000; readTimeout = 20_000
            setRequestProperty("User-Agent", USER_AGENT)
        }
        try {
            return conn.inputStream.use { input -> ByteArrayOutputStream().also { input.copyTo(it) }.toByteArray() }
        } finally {
            conn.disconnect()
        }
    }

    companion object {
        private const val TAG = "Downloader"
        private const val KEY_UPDATED = "ytdlp_updated"
        /** YouTube Music search filter "Songs" (official audio with album covers, no videos). */
        private const val SONGS_FILTER = "EgWKAQIIAWoKEAkQBRAKEAMQBA=="
        private const val USER_AGENT =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36"

        /** "Artist - Title.mp3", like the PC downloads, without characters file systems refuse. */
        fun fileName(song: DownloadItem): String {
            val raw = if (song.artist.isBlank()) song.title else "${song.artist} - ${song.title}"
            val clean = raw.replace(Regex("[\\\\/:*?\"<>|\\p{Cntrl}]"), "_").trim().trimEnd('.').take(150)
            return clean.ifEmpty { "Song" } + ".mp3"
        }
    }
}

/** Minimal ID3v2.3 writer: replaces the file's ID3v2 tag with title, artist, album and cover. */
object Id3 {
    fun write(src: File, dst: File, title: String, artist: String, album: String, cover: ByteArray?) {
        val bytes = src.readBytes()
        var start = 0
        // Skip every existing ID3v2 tag at the start.
        while (bytes.size >= start + 10 && bytes[start] == 'I'.code.toByte() &&
            bytes[start + 1] == 'D'.code.toByte() && bytes[start + 2] == '3'.code.toByte()
        ) {
            val size = (bytes[start + 6].toInt() and 0x7f shl 21) or (bytes[start + 7].toInt() and 0x7f shl 14) or
                    (bytes[start + 8].toInt() and 0x7f shl 7) or (bytes[start + 9].toInt() and 0x7f)
            val footer = if (bytes[start + 5].toInt() and 0x10 != 0) 10 else 0
            start += 10 + size + footer
        }
        val frames = ByteArrayOutputStream()
        fun frame(id: String, data: ByteArray) {
            frames.write(id.toByteArray(Charsets.ISO_8859_1))
            frames.write(byteArrayOf((data.size ushr 24).toByte(), (data.size ushr 16).toByte(), (data.size ushr 8).toByte(), data.size.toByte()))
            frames.write(byteArrayOf(0, 0))
            frames.write(data)
        }
        // Encoding 1 = UTF-16 with BOM.
        fun text(s: String) = byteArrayOf(1) + byteArrayOf(0xFF.toByte(), 0xFE.toByte()) + s.toByteArray(Charsets.UTF_16LE)
        if (title.isNotBlank()) frame("TIT2", text(title))
        if (artist.isNotBlank()) frame("TPE1", text(artist))
        if (album.isNotBlank()) frame("TALB", text(album))
        if (cover != null && cover.isNotEmpty()) {
            val mime = if (cover.size > 3 && cover[0] == 0x89.toByte() && cover[1] == 'P'.code.toByte()) "image/png" else "image/jpeg"
            // Encoding 0, MIME, picture type 3 (front cover), empty description.
            frame("APIC", byteArrayOf(0) + mime.toByteArray(Charsets.ISO_8859_1) + byteArrayOf(0, 3, 0) + cover)
        }
        val body = frames.toByteArray()
        val n = body.size
        val header = byteArrayOf(
            'I'.code.toByte(), 'D'.code.toByte(), '3'.code.toByte(), 3, 0, 0,
            (n ushr 21 and 0x7f).toByte(), (n ushr 14 and 0x7f).toByte(), (n ushr 7 and 0x7f).toByte(), (n and 0x7f).toByte(),
        )
        dst.outputStream().buffered().use { out ->
            out.write(header)
            out.write(body)
            out.write(bytes, start, bytes.size - start)
        }
    }
}
