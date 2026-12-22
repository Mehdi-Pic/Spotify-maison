package com.mediadrop.music

import android.app.Application
import com.mediadrop.music.data.AlbumLookup
import com.mediadrop.music.data.CoverStore
import com.mediadrop.music.data.Downloader
import com.mediadrop.music.data.LibraryRepository
import com.mediadrop.music.data.Loudness
import com.mediadrop.music.data.LyricsRepository
import com.mediadrop.music.data.Marks
import com.mediadrop.music.data.Prefs
import com.mediadrop.music.data.Stats
import com.mediadrop.music.data.Track
import com.mediadrop.music.playback.Shuffle
import kotlin.random.Random
import com.mediadrop.music.data.TrackDeleter
import com.mediadrop.music.data.UserPlaylists
import com.mediadrop.music.download.DownloadQueue
import com.mediadrop.music.playback.PlayerConnection
import com.mediadrop.music.playback.SleepTimer
import com.mediadrop.music.sync.SyncServer
import com.mediadrop.music.sync.TagFixer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

class MusicApp : Application() {
    /** Work that outlives screens (downloads, measuring loudness); lives as long as the process. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    val prefs by lazy { Prefs(this) }
    val covers by lazy { CoverStore(this) }
    val repository by lazy { LibraryRepository(this, covers) }
    val marks by lazy { Marks(prefs, repository, scope) }
    val userPlaylists by lazy { UserPlaylists(this) }
    val stats by lazy { Stats(this) }
    val loudness by lazy { Loudness(this, scope) }
    val sleepTimer by lazy { SleepTimer() }
    val player by lazy { PlayerConnection(this, covers) { tracks -> shuffleOrder(tracks, null).first() } }
    val deleter by lazy { TrackDeleter(this) }
    val downloader by lazy { Downloader(this) }
    val downloads by lazy { DownloadQueue(this) }
    val albums by lazy { AlbumLookup(this) }
    val lyrics by lazy { LyricsRepository(this) }
    val syncServer by lazy { SyncServer(this) }
    val tagFixer by lazy { TagFixer(this) }

    /** Files the player has open (the current song and the next one): not to be rewritten now. */
    @Volatile
    var songsInPlayer: Set<String> = emptySet()
        private set

    /** Set by the playback service, for the widget. */
    @Volatile
    var playing = false

    fun setSongsInPlayer(paths: Set<String>) {
        if (paths == songsInPlayer) return
        songsInPlayer = paths
        // A song that just ended may have a new album and cover waiting.
        if (tagFixer.pending.value.songs > 0) scope.launch { tagFixer.applyWaiting() }
    }

    /**
     * The order a queue of [tracks] plays in with shuffle on, [first] (an index) played first:
     * the "fewer repeats" order, or a purely random one when that setting is off.
     */
    fun shuffleOrder(tracks: List<Track?>, first: Int?): IntArray {
        if (!prefs.fewerRepeats.value) return Shuffle.plain(tracks.size, first, Random)
        val songs = stats.data.value.songs
        return Shuffle.fewerRepeats(
            tracks.map { t -> Shuffle.Song.of(t, t?.let { songs[it.key]?.lastPlayed } ?: 0L) },
            first, System.currentTimeMillis(), Random,
        )
    }

    override fun onCreate() {
        super.onCreate()
        scope.launch { albums.finishLate() }
        // Measure the loudness of new songs after each scan, while normalization is on.
        scope.launch {
            combine(repository.library, prefs.normalize) { lib, on -> lib to on }.collect { (lib, on) ->
                if (on && lib.tracks.isNotEmpty()) loudness.measureLibrary(lib)
            }
        }
    }
}
