package com.mediadrop.music.sync

import android.content.IntentSender
import android.media.MediaMetadataRetriever
import android.media.MediaScannerConnection
import android.os.Build
import android.provider.MediaStore
import android.util.Log
import com.mediadrop.music.MusicApp
import com.mediadrop.music.data.AlbumLookup
import com.mediadrop.music.data.AlbumMatch
import com.mediadrop.music.data.LibraryScanner
import com.mediadrop.music.data.trackKey
import com.mediadrop.music.widget.MusicWidget
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

/**
 * Albums and covers fixed on the PC ("Fix metadata"), written into this phone's own files. The PC
 * sends the tags only (POST /tags). Title, artist, file name, date and audio never change: a copy
 * is written and checked first, the original is kept until the song itself is checked, and the
 * old tag is kept so an undo on the PC puts it back here.
 *
 * Android lets an app change the songs it saved itself; for the others (copied by cable) the user
 * must agree once per batch. Until then, and while a song is in the player, its tags wait here.
 */
class TagFixer(private val app: MusicApp) {
    enum class Result { WRITTEN, SAME, WAITING }

    /** What the PC sent for one song. */
    private class Message(val raw: ByteArray) {
        private val nl = raw.indexOf('\n'.code.toByte()).also { require(it > 0) { "bad tags" } }
        private val o = JSONObject(String(raw, 0, nl, Charsets.UTF_8))
        val rev: String = o.getString("rev")
        val undo: Boolean = o.getBoolean("undo")
        val key: String = o.getString("key")
        private fun text(name: String) = if (o.isNull(name)) null else o.getString(name)
        val edit = TagWriter.Edit(
            text("album"), text("date"), if (o.isNull("track")) null else o.getInt("track"),
            text("cover_mime"), raw.copyOfRange(nl + 1, raw.size).takeIf { it.isNotEmpty() },
            clearMissing = undo,
        )
    }

    private val dir = File(app.filesDir, "tagfix").apply { mkdirs() }
    private val stateFile = File(dir, "state.json")
    private val journal = File(dir, "journal.json")
    private val original = File(dir, "original.bak")
    private val mutex = Mutex()

    /** Path under the music folder -> the fix it has. */
    private val songs = HashMap<String, String>()
    /** Path -> the fix waiting; its message is in [waitingFile]. */
    private val waiting = LinkedHashMap<String, String>()

    /** Songs whose new album and cover wait: how many, and how many of them for the user's yes. */
    data class Pending(val songs: Int = 0, val toAllow: Int = 0, val writing: Boolean = false)

    private val _pending = MutableStateFlow(Pending())
    val pending: StateFlow<Pending> = _pending.asStateFlow()

    /** The system's question, to be shown by the UI. */
    val question = MutableStateFlow<IntentSender?>(null)

    init {
        runCatching {
            val o = JSONObject(stateFile.readText())
            o.getJSONObject("songs").let { s -> s.keys().forEach { songs[it] = s.getString(it) } }
            o.getJSONObject("waiting").let { s -> s.keys().forEach { waiting[it] = s.getString(it) } }
        }
        _pending.value = Pending(waiting.size)
    }

    private val root get() = File(app.repository.library.value.root.ifEmpty { app.prefs.root.value })

    private fun save() {
        val tmp = File(dir, "state.tmp")
        tmp.writeText(JSONObject().put("songs", JSONObject(songs as Map<*, *>)).put("waiting", JSONObject(waiting as Map<*, *>)).toString())
        tmp.renameTo(stateFile)
    }

    private fun id(rel: String) =
        MessageDigest.getInstance("SHA-1").digest(rel.toByteArray()).joinToString("") { "%02x".format(it) }.take(24)

    private fun oldTag(rel: String) = File(dir, "${id(rel)}.old")
    private fun waitingFile(rel: String) = File(dir, "${id(rel)}.new")

    private fun forget(rel: String) {
        songs.remove(rel)
        waiting.remove(rel)
        oldTag(rel).delete()
        waitingFile(rel).delete()
    }

    /** GET /tags: which fix each song has, or waits for. */
    suspend fun list(): JSONObject = locked {
        val gone = (songs.keys + waiting.keys).filter { !File(root, it).exists() }
        if (gone.isNotEmpty() && root.exists()) {
            gone.forEach(::forget)
            save()
        }
        JSONObject().put("songs", JSONObject(songs as Map<*, *>)).put("waiting", JSONObject(waiting as Map<*, *>))
    }

    /** POST /tags for [rel], a file of the music folder. Throws with the reason when refused. */
    suspend fun receive(rel: String, body: ByteArray): Result = locked {
        val m = Message(body)
        val file = File(root, rel)
        val here = song(read(file, file.name).key)
        check(here == song(m.key)) { "the phone has another song under this name" }
        check(file.extension.lowercase() == "mp3") { "only MP3 files can be updated on the phone" }
        check(Build.VERSION.SDK_INT != 29) { "Android 10 does not let the app change this song" }
        if (m.undo && rel !in songs) {
            // The fix never got past waiting: nothing to put back.
            forget(rel)
            save()
            return@locked Result.SAME
        }
        if (file.path in app.songsInPlayer || !writable(file)) {
            waitingFile(rel).writeBytes(body)
            waiting[rel] = m.rev
            save()
            return@locked Result.WAITING
        }
        apply(rel, file, m)
    }

    /**
     * Writes what waits and can be written now, then refreshes the library. Called after a sync,
     * when the user agreed, when another song starts, and when the app starts.
     */
    suspend fun applyWaiting(): Int {
        val done = locked {
            recover()
            var n = 0
            for (rel in waiting.keys.toList()) {
                if (n > 0) _pending.value = Pending(waiting.size, writing = true)
                val file = File(root, rel)
                if (!file.exists()) {
                    // The music folder may only be unreadable for now.
                    if (root.list()?.isNotEmpty() == true) forget(rel)
                    continue
                }
                if (file.path in app.songsInPlayer || !writable(file)) continue
                try {
                    val m = Message(waitingFile(rel).readBytes())
                    if (apply(rel, file, m) == Result.WRITTEN) n++
                } catch (e: Exception) {
                    // Refused for good (another song now, a damaged file): the next sync says why.
                    Log.w(TAG, "Waiting tags dropped for $rel", e)
                    waiting.remove(rel)
                    waitingFile(rel).delete()
                }
            }
            save()
            n
        }
        if (done > 0) {
            app.repository.rescan(app.prefs.root.value)
            MusicWidget.refresh(app)
        }
        return done
    }

    /**
     * The album found after a song was downloaded and saved ([AlbumLookup]); the app saved it, so
     * Android allows it. False when it is not sure for this file or changes nothing; throws when
     * it cannot be written now (the song is in the player…).
     */
    suspend fun applyDownloaded(file: File, m: AlbumLookup.Match): Boolean = locked {
        val now = TagWriter.readTag(file)
        val frames = TagWriter.frames(now)
        if (!AlbumMatch.sure(TagWriter.text(frames, "TALB").orEmpty(), m.found) || TagWriter.has(frames, m.edit())) return@locked false
        check(file.path !in app.songsInPlayer) { "the song is in the player" }
        check(writable(file)) { "Android does not allow it" }
        val before = read(file, file.name)
        replace(file, TagWriter.edit(now, m.edit(), before.title, before.artist), before.key)
        true
    }

    /** Asks the user, once, for every waiting song Android protects. */
    suspend fun ask() {
        if (Build.VERSION.SDK_INT < 30) return
        val uris = locked { toAllow().mapNotNull { app.deleter.findUri(it.path) } }
        if (uris.isNotEmpty()) question.value = MediaStore.createWriteRequest(app.contentResolver, uris).intentSender
    }

    private fun toAllow(): List<File> {
        val files = waiting.keys.map { File(root, it) }.filter { it.exists() }
        val cut = journaled()?.first
        return (files + listOfNotNull(cut)).distinct().filter { !writable(it) }
    }

    private suspend fun <T> locked(block: suspend () -> T): T = withContext(Dispatchers.IO) {
        mutex.withLock {
            try {
                block()
            } finally {
                _pending.value = Pending(waiting.size, toAllow().size)
            }
        }
    }

    /** Setting the date a file already has changes nothing, and works only where writing does. */
    private fun writable(file: File) = file.setLastModified(file.lastModified())

    /** A key without its length: phone and PC may round it differently. */
    private fun song(key: String) = key.substringBeforeLast('|')

    private class Names(val title: String?, val artist: String?, val key: String)

    private fun read(file: File, name: String): Names {
        val mmr = MediaMetadataRetriever()
        try {
            mmr.setDataSource(file.path)
            val (title, artist) = LibraryScanner.names(mmr, file, name)
            val ms = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0L
            return Names(
                mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_TITLE),
                mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ARTIST),
                trackKey(artist, title, ms),
            )
        } finally {
            runCatching { mmr.release() }
        }
    }

    private fun apply(rel: String, file: File, m: Message): Result {
        val now = TagWriter.readTag(file)
        val before = read(file, file.name)
        // A second fix starts from the first old tag, so each fix stands alone.
        val old = oldTag(rel).takeIf { it.exists() }?.readBytes()
            ?.takeIf { it.isEmpty() || (now.isNotEmpty() && sameNames(it, now)) }
        val tag = if (m.undo && old != null) old
        else TagWriter.edit(old ?: now, m.edit, before.title, before.artist)
        // Already so (a song sent whole with its fix): there is no older tag to keep, and an undo
        // will write what the PC says then.
        val changed = if (m.undo) !tag.contentEquals(now) else !TagWriter.has(TagWriter.frames(now), m.edit)
        if (changed) {
            // Kept before writing: a crash in between leaves at most an old tag nobody needs.
            if (!m.undo && old == null) oldTag(rel).writeBytes(now)
            try {
                replace(file, tag, before.key)
            } catch (e: Throwable) {
                if (rel !in songs && old == null) oldTag(rel).delete()
                throw e
            }
        }
        waiting.remove(rel)
        waitingFile(rel).delete()
        if (m.undo) forget(rel) else songs[rel] = m.rev
        save()
        return if (changed) Result.WRITTEN else Result.SAME
    }

    private fun sameNames(a: ByteArray, b: ByteArray): Boolean {
        val (x, y) = TagWriter.frames(a) to TagWriter.frames(b)
        return listOf("TIT2", "TPE1").all { TagWriter.text(x, it) == TagWriter.text(y, it) }
    }

    /**
     * Android gives no way to swap a shared file in one step, so the song is written over in
     * place, with its original kept in the app's own folder until the result is checked
     * ([recover] puts it back after a crash).
     */
    private fun replace(file: File, tag: ByteArray, key: String) {
        recover()
        check(!journal.exists()) { "another song must be repaired first: open the sync screen on the phone" }
        val need = 2 * (file.length() + tag.size) + SPARE
        check(dir.usableSpace > need && (file.parentFile?.usableSpace ?: 0) > tag.size + SPARE) { "not enough free space on the phone" }
        val date = file.lastModified()
        val copy = File(dir, "copy.mp3")
        try {
            TagWriter.write(file, tag, copy)
            check(TagWriter.sameAudio(file, copy)) { "the copy's sound differs" }
            val after = read(copy, file.name).key
            check(after == key) { "left alone: the song would change identity ($key → $after)" }
            file.copyTo(original, overwrite = true)
            check(TagWriter.sameFile(file, original)) { "could not keep the original" }
            journal.writeText(JSONObject().put("path", file.path).put("date", date).toString())
            try {
                overwrite(file, copy)
                check(TagWriter.sameFile(copy, file)) { "the song was not written whole" }
                check(file.setLastModified(date) && file.lastModified() / 1000 == date / 1000) { "the song's date could not be kept" }
            } catch (e: Throwable) {
                recover()
                throw e
            }
            journal.delete()
            original.delete()
        } finally {
            copy.delete()
        }
        MediaScannerConnection.scanFile(app, arrayOf(file.path), null, null)
    }

    private fun overwrite(file: File, from: File) = file.outputStream().use { out ->
        from.inputStream().use { it.copyTo(out) }
        out.fd.sync()
    }

    private fun journaled(): Pair<File, Long>? =
        runCatching { JSONObject(journal.readText()).let { File(it.getString("path")) to it.getLong("date") } }.getOrNull()

    /** A song left half written: its original goes back (once Android allows it again). */
    private fun recover() {
        val (file, date) = journaled() ?: return
        if (!file.exists() || !original.exists()) {
            // Deleted since: nothing to repair.
            journal.delete()
            original.delete()
            return
        }
        try {
            overwrite(file, original)
            check(TagWriter.sameFile(original, file)) { "not written whole" }
            file.setLastModified(date)
            journal.delete()
            original.delete()
            Log.w(TAG, "Put back the original of $file")
        } catch (e: Exception) {
            Log.e(TAG, "Original of $file still to put back", e)
        }
    }

    companion object {
        private const val TAG = "TagFixer"
        private const val SPARE = 20_000_000L
        const val MAX_BODY = 32_000_000
    }
}
