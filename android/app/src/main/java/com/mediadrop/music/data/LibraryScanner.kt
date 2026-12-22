package com.mediadrop.music.data

import android.content.Context
import android.media.MediaMetadataRetriever
import android.provider.MediaStore
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import com.mediadrop.music.sync.TagWriter
import java.io.File

/** Walks the music folder and turns it into playlists with metadata. */
class LibraryScanner(
    private val context: Context,
    private val covers: CoverStore,
) {
    private data class Entry(val path: String, val size: Long, val modified: Long)

    /** Audio + playlist files per folder (relative folder name, "" = root). */
    private class Listing(
        val audio: Map<String, List<Entry>>,
        val playlistFiles: Map<String, File>,
    )

    data class Result(val library: Library, val problem: ScanProblem)

    suspend fun scan(rootPath: String, cache: Map<String, Track>): Result {
        val root = File(rootPath)
        val listing = listFiles(root)?.takeIf { it.audio.isNotEmpty() } ?: listFromMediaStore(root)
        if (listing == null || listing.audio.isEmpty()) {
            val problem = when {
                !root.exists() -> ScanProblem.FOLDER_MISSING
                root.listFiles() == null -> ScanProblem.FOLDER_UNREADABLE
                else -> ScanProblem.NONE
            }
            return Result(Library(rootPath, emptyMap(), emptyList()), problem)
        }

        val entries = listing.audio.values.flatten()
        val tracks = readMetadata(entries, cache)

        val playlists = listing.audio.keys
            .sortedWith(compareBy<String> { it.isEmpty() }.thenBy { it.lowercase() })
            .mapNotNull { folder ->
                val files = listing.audio[folder].orEmpty().filter { it.path in tracks }
                if (files.isEmpty()) return@mapNotNull null
                val ordered = order(File(root, folder), files, listing.playlistFiles[folder])
                Playlist(
                    id = if (folder.isEmpty()) "$rootPath#unsorted" else File(root, folder).path,
                    name = if (folder.isEmpty()) "Unsorted" else folder,
                    trackPaths = ordered,
                )
            }
        return Result(Library(rootPath, tracks, playlists), ScanProblem.NONE)
    }

    private fun listFiles(root: File): Listing? {
        val top = root.listFiles() ?: return null
        val audio = HashMap<String, MutableList<Entry>>()
        val lists = HashMap<String, File>()
        fun visit(children: Array<File>, folder: String, depth: Int) {
            for (f in children) {
                if (f.name.startsWith(".")) continue
                if (f.isDirectory) {
                    if (depth < 4) {
                        val sub = f.listFiles() ?: continue
                        visit(sub, if (folder.isEmpty()) f.name else folder, depth + 1)
                    }
                } else if (isAudio(f.name)) {
                    audio.getOrPut(folder) { mutableListOf() }
                        .add(Entry(f.path, f.length(), f.lastModified()))
                } else if (isPlaylistFile(f.name) && depth <= 1) {
                    val prev = lists[folder]
                    // Prefer a playlist file named like its folder.
                    if (prev == null || f.nameWithoutExtension == folder) lists[folder] = f
                }
            }
        }
        visit(top, "", 0)
        return Listing(audio, lists)
    }

    /** Fallback when the folder can't be listed directly: ask MediaStore. */
    private fun listFromMediaStore(root: File): Listing? = try {
        val prefix = root.path.trimEnd('/') + "/"
        val audio = HashMap<String, MutableList<Entry>>()
        @Suppress("DEPRECATION")
        val dataCol = MediaStore.Audio.Media.DATA
        context.contentResolver.query(
            MediaStore.Audio.Media.EXTERNAL_CONTENT_URI,
            arrayOf(dataCol, MediaStore.Audio.Media.SIZE, MediaStore.Audio.Media.DATE_MODIFIED),
            "$dataCol LIKE ?", arrayOf("$prefix%"), null
        )?.use { c ->
            while (c.moveToNext()) {
                val path = c.getString(0) ?: continue
                val rel = path.removePrefix(prefix)
                val folder = if ('/' in rel) rel.substringBefore('/') else ""
                audio.getOrPut(folder) { mutableListOf() }
                    .add(Entry(path, c.getLong(1), c.getLong(2) * 1000))
            }
        }
        if (audio.isEmpty()) null else Listing(audio, emptyMap())
    } catch (e: Exception) {
        Log.w(TAG, "MediaStore listing failed", e)
        null
    }

    private suspend fun readMetadata(entries: List<Entry>, cache: Map<String, Track>): Map<String, Track> =
        coroutineScope {
            val gate = Semaphore(4)
            entries.map { e ->
                async(Dispatchers.IO) {
                    val cached = cache[e.path]
                    if (cached != null && cached.size == e.size && cached.modified == e.modified &&
                        (cached.coverKey == null || covers.file(cached.coverKey).exists())
                    ) cached
                    else gate.withPermit { extract(e) }
                }
            }.awaitAll().filterNotNull().associateBy { it.path }
        }

    private fun extract(e: Entry): Track? {
        val mmr = MediaMetadataRetriever()
        return try {
            mmr.setDataSource(e.path)
            val (title, artist) = names(mmr, File(e.path))
            val album = TagWriter.sureText(tagOf(File(e.path)), "TALB").clean()
                ?: mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUM).clean()
            val duration = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)
                ?.toLongOrNull() ?: 0L
            val cover = mmr.embeddedPicture?.let { covers.save(it) }
            Track(
                path = e.path,
                title = title,
                artist = artist,
                album = album ?: "",
                durationMs = duration,
                coverKey = cover,
                size = e.size,
                modified = e.modified,
            )
        } catch (t: Throwable) {
            Log.w(TAG, "Skipping unreadable file ${e.path}: ${t.message}")
            null
        } finally {
            try { mmr.release() } catch (_: Throwable) {}
        }
    }

    /** Playlist file order first, then the rest by modification time (oldest first). */
    private fun order(folder: File, files: List<Entry>, playlistFile: File?): List<String> {
        val byKey = HashMap<String, Entry>()
        files.forEach { e ->
            byKey[File(e.path).relativeToOrSelf(folder).path.lowercase()] = e
            byKey.putIfAbsent(File(e.path).name.lowercase(), e)
        }
        val result = LinkedHashSet<String>()
        if (playlistFile != null) {
            readPlaylist(playlistFile).forEach { line ->
                val norm = line.replace('\\', '/')
                val hit = byKey[norm.lowercase()]
                    ?: byKey[norm.substringAfterLast('/').lowercase()]
                if (hit != null) result.add(hit.path)
            }
        }
        files.sortedWith(compareBy<Entry> { it.modified }.thenBy { it.path.lowercase() })
            .forEach { result.add(it.path) }
        return result.toList()
    }

    private fun readPlaylist(file: File): List<String> = try {
        file.readLines(Charsets.UTF_8)
            .map { it.trim().removePrefix("﻿") }
            .filter { it.isNotEmpty() && !it.startsWith("#") }
            .also { Log.i(TAG, "Read ${it.size} entries from ${file.name}") }
    } catch (t: Throwable) {
        // Scoped storage may hide non-audio files: fall back to mtime order.
        Log.i(TAG, "Playlist file not readable (${file.name}): ${t.message}")
        emptyList()
    }

    companion object {
        private const val TAG = "LibraryScanner"
        private val AUDIO_EXT = setOf("mp3", "m4a", "aac", "ogg", "opus", "flac", "wav")

        fun isAudio(name: String) = name.substringAfterLast('.', "").lowercase() in AUDIO_EXT
        fun isPlaylistFile(name: String) =
            name.substringAfterLast('.', "").lowercase().let { it == "m3u8" || it == "m3u" }

        /** "Artist - Title" -> (Artist, Title); otherwise (null, name). */
        fun parseFileName(name: String): Pair<String?, String> {
            val idx = name.indexOf(" - ")
            return if (idx > 0) name.substring(0, idx).trim() to name.substring(idx + 3).trim()
            else null to name
        }

        /**
         * The song's own tag, for the texts whose alphabet it states: [MediaMetadataRetriever]
         * guesses it, sometimes wrongly ("Baďla" for "Baïla", "Tryinâ€™" for "Tryin’").
         */
        private fun tagOf(file: File): List<TagWriter.Frame> =
            if (file.extension.lowercase() != "mp3") emptyList()
            else runCatching { TagWriter.frames(TagWriter.readTag(file)) }.getOrDefault(emptyList())

        /** (Title, artist) of [file] (open in [mmr]) from its tags, else from [fileName]. */
        fun names(mmr: MediaMetadataRetriever, file: File, fileName: String = file.name): Pair<String, String> {
            val tag = tagOf(file)
            val (fallbackArtist, fallbackTitle) = parseFileName(File(fileName).nameWithoutExtension)
            val title = TagWriter.sureText(tag, "TIT2").clean() ?: mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_TITLE).clean()
            val artist = TagWriter.sureText(tag, "TPE1").clean() ?: mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ARTIST).clean()
                ?: mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUMARTIST).clean()
            return (title ?: fallbackTitle) to (artist ?: fallbackArtist ?: "Unknown artist")
        }

        private fun String?.clean(): String? = this?.trim()?.takeIf { it.isNotEmpty() }
    }
}
