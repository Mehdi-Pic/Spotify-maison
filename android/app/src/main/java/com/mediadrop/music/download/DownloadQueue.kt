package com.mediadrop.music.download

import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.content.ContextCompat
import com.mediadrop.music.MusicApp
import com.mediadrop.music.data.DownloadItem
import com.mediadrop.music.data.Track
import com.mediadrop.music.data.sameSong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File

/** Where downloaded songs go. */
sealed interface DownloadTarget {
    val name: String

    /** An existing folder: the music folder itself ("Unsorted") or a folder playlist. */
    data class Folder(override val name: String, val path: String) : DownloadTarget

    /** A new folder playlist, created in the music folder. */
    data class NewFolder(override val name: String) : DownloadTarget

    /** A playlist made in the app: the file goes in the music folder and joins the playlist. */
    data class AppPlaylist(override val name: String, val id: String) : DownloadTarget

    /** A playlist made in the app, created when the downloads are queued (the popup's choice). */
    data class NewAppPlaylist(override val name: String) : DownloadTarget
}

sealed interface JobState {
    data object Queued : JobState
    data class Running(val progress: Float, val stage: String) : JobState
    data class Done(val path: String) : JobState
    /** Not downloaded because the library already has it (and maybe added to the playlist). */
    data class Skipped(val reason: String) : JobState
    data class Failed(val reason: String) : JobState
    data object Cancelled : JobState
}

/** Where the lookup of a song's album stands ("Find the album and cover of downloaded songs"). */
sealed interface Look {
    /** Switched off, or nothing sure: the album and picture of the source stay. */
    data object Off : Look
    data object Looking : Look
    /** Saved without it: the lookup goes on. */
    data object Later : Look
    data class Written(val what: String) : Look
}

data class DownloadJob(
    val id: Long,
    val item: DownloadItem,
    val target: DownloadTarget,
    /** Download even when the library already has the song (the user said "Download anyway"). */
    val force: Boolean,
    val state: JobState = JobState.Queued,
    val album: Look = Look.Off,
) {
    val finished get() = state !is JobState.Queued && state !is JobState.Running
}

/**
 * Downloads, one after another, in [DownloadService] so they go on when the app is closed.
 * Songs the target already has are skipped (or, for an app playlist, added from the library).
 */
class DownloadQueue(private val app: MusicApp) {
    private val _jobs = MutableStateFlow<List<DownloadJob>>(emptyList())
    val jobs: StateFlow<List<DownloadJob>> = _jobs.asStateFlow()
    private var nextId = 1L
    @Volatile private var runningId = -1L

    fun enqueue(items: List<DownloadItem>, target: DownloadTarget, force: Boolean = false) {
        if (items.isEmpty()) return
        if (target is DownloadTarget.NewAppPlaylist) {
            val id = app.userPlaylists.create(target.name)
            return enqueue(items, DownloadTarget.AppPlaylist(app.userPlaylists.get(id)!!.name, id), force)
        }
        synchronized(this) {
            _jobs.value = _jobs.value + items.map { DownloadJob(nextId++, it, target, force) }
        }
        ContextCompat.startForegroundService(app, Intent(app, DownloadService::class.java))
    }

    fun cancel(id: Long) {
        update(id) { if (it.finished) it else it.copy(state = JobState.Cancelled) }
        if (runningId == id) app.downloader.cancel(processId(id))
    }

    fun cancelAll() = _jobs.value.filter { !it.finished }.forEach { cancel(it.id) }

    fun clearFinished() {
        synchronized(this) { _jobs.value = _jobs.value.filter { !it.finished } }
    }

    /** Tries a failed download again. */
    fun retry(id: Long) {
        update(id) { if (it.state is JobState.Failed) it.copy(state = JobState.Queued) else it }
        ContextCompat.startForegroundService(app, Intent(app, DownloadService::class.java))
    }

    private fun processId(id: Long) = "dl$id"

    private fun update(id: Long, block: (DownloadJob) -> DownloadJob) = synchronized(this) {
        _jobs.value = _jobs.value.map { if (it.id == id) block(it) else it }
    }

    /** The lookup of a song saved without its album ended: [what] was written, "" for nothing. */
    fun albumDone(path: String, what: String) = synchronized(this) {
        _jobs.value = _jobs.value.map {
            if ((it.state as? JobState.Done)?.path == path) it.copy(album = if (what.isEmpty()) Look.Off else Look.Written(what)) else it
        }
    }

    private fun state(id: Long) = _jobs.value.firstOrNull { it.id == id }?.state

    /** Runs queued jobs until none is left (called by [DownloadService]). */
    suspend fun runAll() {
        while (true) {
            val job = synchronized(this) { _jobs.value.firstOrNull { it.state == JobState.Queued } } ?: return
            run(job)
        }
    }

    private suspend fun run(job: DownloadJob) {
        val repo = app.repository
        val root = repo.library.value.root.ifEmpty { app.prefs.root.value }
        val item = job.item
        val folder = when (val t = job.target) {
            is DownloadTarget.Folder -> t.path
            is DownloadTarget.NewFolder -> File(root, safeName(t.name)).path
            is DownloadTarget.AppPlaylist, is DownloadTarget.NewAppPlaylist -> root
        }
        // Already there?
        if (!job.force) {
            val lib = repo.library.value
            val inFolder = { tr: Track -> File(tr.path).parent == folder }
            val match = lib.tracks.values.firstOrNull { tr ->
                sameSong(item.title, item.artist, tr) && (job.target is DownloadTarget.AppPlaylist || inFolder(tr))
            }
            if (match != null) {
                val t = job.target
                val reason = if (t is DownloadTarget.AppPlaylist) {
                    app.userPlaylists.add(t.id, listOf(match.key))
                    "Already in your library: added to ${t.name}"
                } else "Already in ${t.name}"
                update(job.id) { it.copy(state = JobState.Skipped(reason)) }
                return
            }
        }
        runningId = job.id
        val album = if (app.prefs.albumLookup.value) app.albums.start(item.title, item.artist, item.durationMs) else null
        update(job.id) { it.copy(state = JobState.Running(0f, "Preparing…"), album = if (album != null) Look.Looking else Look.Off) }
        var goesOn = false
        try {
            val saved = app.downloader.download(item, folder, processId(job.id), album, { state(job.id) == JobState.Cancelled }) { p, stage ->
                if (state(job.id) is JobState.Running) update(job.id) { it.copy(state = JobState.Running(p, stage)) }
            }
            val path = saved.path
            goesOn = saved.late
            update(job.id) { it.copy(album = saved.album?.let { a -> Look.Written(a) } ?: if (saved.late) Look.Later else Look.Off) }
            if (state(job.id) == JobState.Cancelled) return
            repo.rescan(app.prefs.root.value)
            (job.target as? DownloadTarget.AppPlaylist)?.let { t ->
                repo.library.value.tracks[path]?.let { app.userPlaylists.add(t.id, listOf(it.key)) }
            }
            update(job.id) { it.copy(state = JobState.Done(path)) }
        } catch (e: CancellationException) {
            update(job.id) { it.copy(state = JobState.Cancelled) }
            throw e
        } catch (e: Exception) {
            if (state(job.id) == JobState.Cancelled) return
            Log.e(TAG, "Download failed: ${item.title}", e)
            update(job.id) { it.copy(state = JobState.Failed(reasonOf(e))) }
        } finally {
            if (!goesOn) album?.cancel()
            runningId = -1
        }
    }

    companion object {
        private const val TAG = "DownloadQueue"

        /** A folder name without characters file systems refuse. */
        fun safeName(name: String) =
            name.replace(Regex("[\\\\/:*?\"<>|\\p{Cntrl}]"), "_").trim().trimEnd('.').take(100).ifEmpty { "Playlist" }

        /** The useful line of a yt-dlp error ("ERROR: … Video unavailable"). */
        fun reasonOf(e: Exception): String =
            e.message?.lineSequence()?.lastOrNull { it.contains("ERROR") }?.substringAfter("ERROR:")?.trim()?.take(200)
                ?: e.message?.take(200) ?: e.javaClass.simpleName

        fun start(context: Context) =
            ContextCompat.startForegroundService(context, Intent(context, DownloadService::class.java))
    }
}
