package com.mediadrop.music.data

import android.content.Context
import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** Holds the current library, backed by a JSON cache so startup is instant. */
class LibraryRepository(context: Context, val covers: CoverStore) {
    private val scanner = LibraryScanner(context, covers)
    private val cacheFile = File(context.filesDir, "library.json")
    private val mutex = Mutex()

    private val _library = MutableStateFlow(Library.EMPTY)
    val library: StateFlow<Library> = _library.asStateFlow()

    private val _scanning = MutableStateFlow(false)
    val scanning: StateFlow<Boolean> = _scanning.asStateFlow()

    private val _problem = MutableStateFlow(ScanProblem.NONE)
    val problem: StateFlow<ScanProblem> = _problem.asStateFlow()

    private val _ready = MutableStateFlow(false)
    /** False until the cache or a first scan has filled the library: "No music yet" waits for it. */
    val ready: StateFlow<Boolean> = _ready.asStateFlow()

    private var loadedCache = false

    /** Files deleted from the app; a scan that started before the deletion may still list them. */
    private val deleted = HashSet<String>()

    suspend fun loadCache(root: String) = withContext(Dispatchers.IO) {
        if (loadedCache) return@withContext
        loadedCache = true
        val lib = try {
            if (cacheFile.exists()) decode(JSONObject(cacheFile.readText())) else null
        } catch (e: Exception) {
            Log.w(TAG, "Cache unreadable", e)
            null
        }
        if (lib != null && lib.root == root && _library.value.tracks.isEmpty()) {
            _library.value = lib
            if (lib.tracks.isNotEmpty()) _ready.value = true
        }
    }

    suspend fun rescan(root: String) = mutex.withLock {
        _scanning.value = true
        try {
            withContext(Dispatchers.IO) {
                val result = scanner.scan(root, _library.value.tracks).let { r ->
                    // A file synced back since it was deleted is listed again.
                    val gone = synchronized(deleted) { deleted.filterTo(HashSet()) { !File(it).exists() } }
                    r.copy(library = r.library.without(gone))
                }
                _library.value = result.library
                _problem.value = result.problem
                if (result.problem == ScanProblem.NONE && result.library.tracks.isNotEmpty()) {
                    pruneCovers(result.library)
                }
                writeCache(result.library)
                Log.i(
                    TAG, "Scan done: ${result.library.tracks.size} tracks, " +
                            "${result.library.playlists.size} playlists, problem=${result.problem}"
                )
            }
        } catch (t: Throwable) {
            if (t is CancellationException) throw t
            Log.e(TAG, "Scan failed", t)
            _problem.value = ScanProblem.FOLDER_UNREADABLE
        } finally {
            _scanning.value = false
            _ready.value = true
        }
    }

    /** Drops a file deleted from the app from the library, without a rescan. */
    suspend fun removeTrack(path: String) = withContext(Dispatchers.IO) {
        synchronized(deleted) { deleted.add(path) }
        val next = _library.value.without(setOf(path))
        _library.value = next
        writeCache(next)
    }

    private fun writeCache(lib: Library) {
        try {
            synchronized(cacheFile) { cacheFile.writeText(encode(lib).toString()) }
        } catch (e: Exception) {
            Log.w(TAG, "Cache write failed", e)
        }
    }

    /** Deletes cached covers no track uses any more. */
    private fun pruneCovers(lib: Library) {
        val used = lib.tracks.values.mapNotNullTo(HashSet()) { it.coverKey?.let { k -> "$k.jpg" } }
        covers.dir.listFiles()?.forEach { f ->
            if (f.isFile && f.name !in used) f.delete()
        }
    }

    private fun encode(lib: Library) = JSONObject().apply {
        put("root", lib.root)
        put("v", CACHE_VERSION)
        put("tracks", JSONArray().apply {
            lib.tracks.values.forEach { t ->
                put(JSONObject().apply {
                    put("p", t.path); put("t", t.title); put("a", t.artist); put("al", t.album)
                    put("d", t.durationMs); put("c", t.coverKey ?: ""); put("s", t.size)
                    put("m", t.modified)
                })
            }
        })
        put("playlists", JSONArray().apply {
            lib.playlists.forEach { p ->
                put(JSONObject().apply {
                    put("id", p.id); put("n", p.name); put("t", JSONArray(p.trackPaths))
                })
            }
        })
    }

    private fun decode(o: JSONObject): Library {
        val tracks = HashMap<String, Track>()
        val ta = o.getJSONArray("tracks")
        // Read by an older version: shown as it is, and read again at the next scan.
        val old = o.optInt("v") < CACHE_VERSION
        for (i in 0 until ta.length()) {
            val t = ta.getJSONObject(i)
            val track = Track(
                path = t.getString("p"), title = t.getString("t"), artist = t.getString("a"),
                album = t.optString("al"), durationMs = t.getLong("d"),
                coverKey = t.optString("c").ifEmpty { null }, size = if (old) -1 else t.getLong("s"),
                modified = t.getLong("m"),
            )
            tracks[track.path] = track
        }
        val pa = o.getJSONArray("playlists")
        val playlists = List(pa.length()) { i ->
            val p = pa.getJSONObject(i)
            val arr = p.getJSONArray("t")
            Playlist(p.getString("id"), p.getString("n"), List(arr.length()) { arr.getString(it) })
        }
        return Library(o.getString("root"), tracks, playlists)
    }

    companion object {
        private const val TAG = "LibraryRepository"
        /** 2: accented tags no longer guessed by Android (see LibraryScanner). */
        private const val CACHE_VERSION = 2
    }
}
