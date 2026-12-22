package com.mediadrop.music.ui

import android.app.Application
import android.content.IntentSender
import android.net.Uri
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.mediadrop.music.MusicApp
import com.mediadrop.music.data.ALBUM_PREFIX
import com.mediadrop.music.data.ALL_SONGS_ID
import com.mediadrop.music.data.ARTIST_PREFIX
import com.mediadrop.music.data.Backup
import com.mediadrop.music.data.DownloadItem
import com.mediadrop.music.data.LIKED_ID
import com.mediadrop.music.data.Library
import com.mediadrop.music.data.Lyrics
import com.mediadrop.music.data.MOST_PLAYED_ID
import com.mediadrop.music.data.Period
import com.mediadrop.music.data.Prefs
import com.mediadrop.music.data.RECENT_ADDED_ID
import com.mediadrop.music.data.SongResult
import com.mediadrop.music.data.Track
import com.mediadrop.music.data.TrackDeleter
import com.mediadrop.music.data.USER_PREFIX
import com.mediadrop.music.data.UserPlaylist
import com.mediadrop.music.data.Wrapped
import com.mediadrop.music.data.normalize
import com.mediadrop.music.data.sameSong
import com.mediadrop.music.data.splitArtists
import com.mediadrop.music.download.DownloadTarget
import com.mediadrop.music.download.LinkContent
import com.mediadrop.music.download.LinkResolver
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** The stats page: the periods to pick from and the recap of the picked one. */
data class WrappedState(val periods: List<Period>, val wrapped: Wrapped)

/** How a playlist page orders its songs. */
enum class SortMode(val label: String) {
    Custom("Custom order"),
    Title("Title"),
    Artist("Artist"),
    Album("Album"),
    Added("Recently added");

    companion object {
        fun of(name: String?) = entries.firstOrNull { it.name == name } ?: Custom
    }
}

enum class ViewKind { Liked, All, Smart, Folder, User, Artist, Album }

/** A list of songs ready for display: a playlist, an artist, an album… */
data class PlaylistView(
    val id: String,
    val name: String,
    /** Every song, hidden ones included, in the chosen order. */
    val tracks: List<Track>,
    val kind: ViewKind,
    val hidden: Set<String> = emptySet(),
    val showHidden: Boolean = true,
    val sort: SortMode = SortMode.Custom,
    /** Under the name on artist and album pages. */
    val subtitle: String? = null,
) {
    /** Made by the app (Liked, All Songs, artists…), not a folder or a playlist of the user. */
    val virtual: Boolean get() = kind != ViewKind.Folder && kind != ViewKind.User

    /** The songs play and shuffle use. */
    val playable: List<Track> by lazy { tracks.filter { it.path !in hidden } }
    /** The songs listed on the playlist page. */
    val rows: List<Track> get() = if (showHidden) tracks else playable
    val hiddenCount: Int get() = tracks.size - playable.size
    val totalMs: Long get() = playable.sumOf { it.durationMs }
    val coverKeys: List<String> by lazy {
        playable.ifEmpty { tracks }.mapNotNull { it.coverKey }.distinct().take(4)
    }
}

/**
 * The queue for tapping [index] in [rows]: hidden songs are left out, except a tapped hidden
 * song, which plays first and is followed by the visible songs listed after it.
 * Returns the queue and the start index in it.
 */
fun queueFor(rows: List<Track>, index: Int, hidden: Set<String>): Pair<List<Track>, Int> {
    val tapped = rows[index]
    if (tapped.path in hidden) {
        return (listOf(tapped) + rows.drop(index + 1).filter { it.path !in hidden }) to 0
    }
    val queue = rows.filter { it.path !in hidden }
    return queue to queue.indexOf(tapped)
}

fun sortTracks(tracks: List<Track>, mode: SortMode): List<Track> = when (mode) {
    SortMode.Custom -> tracks
    SortMode.Title -> tracks.sortedBy { normalize(it.title) }
    SortMode.Artist -> tracks.sortedWith(compareBy({ normalize(it.artist) }, { normalize(it.album) }, { normalize(it.title) }))
    SortMode.Album -> tracks.sortedWith(compareBy({ normalize(it.album).ifEmpty { "￿" } }, { normalize(it.title) }))
    SortMode.Added -> tracks.sortedByDescending { it.modified }
}

enum class Tab { Home, Search, Library }

sealed interface Route {
    data class PlaylistRoute(val id: String) : Route
    data object Settings : Route
    data object Stats : Route
    data object WifiSync : Route
}

/** What the download popup shows above the downloads list. */
sealed interface DlPreview {
    data object None : DlPreview
    data class Reading(val url: String) : DlPreview
    data class LinkFailed(val reason: String) : DlPreview
    data class Song(val item: DownloadItem, val fromLink: Boolean) : DlPreview
    data class Collection(val content: LinkContent.Collection) : DlPreview
}

private data class Base(
    val lib: Library,
    val liked: List<String>,
    val hidden: Set<String>,
    val show: Boolean,
    val sorts: Map<String, String>,
)

class MainViewModel(app: Application) : AndroidViewModel(app) {
    private val music = app as MusicApp
    private val repo = music.repository
    private val prefs = music.prefs
    private val marks = music.marks
    private val userPlaylists = music.userPlaylists
    val player = music.player

    val library = repo.library
    val scanning = repo.scanning
    val ready = repo.ready
    val problem = repo.problem
    val root = prefs.root
    val playerState = player.state
    val sleepTimer = music.sleepTimer.state
    val normalize = prefs.normalize
    val fewerRepeats = prefs.fewerRepeats
    val stats = music.stats.data
    val jobs = music.downloads.jobs

    /** Id of the period the stats page shows; null is the current year. */
    private val statsPeriod = MutableStateFlow<String?>(null)

    /** Computed from the listening history, only while the stats page is open. */
    val wrapped: StateFlow<WrappedState?> =
        combine(music.stats.history, music.stats.open, statsPeriod, repo.library, music.stats.data) { done, open, id, lib, totals ->
            val events = if (open == null) done else done + open
            val zone = java.time.ZoneId.systemDefault()
            val periods = Period.list(events, System.currentTimeMillis(), zone)
            val period = periods.firstOrNull { it.id == id } ?: periods.first()
            WrappedState(
                periods,
                Wrapped.compute(
                    events, period, zone,
                    track = { key -> lib.byKey[key]?.firstOrNull()?.let { lib.tracks[it] } },
                    base = totals.songs, baseMs = totals.months.values.sum(),
                ),
            )
        }.conflate().flowOn(Dispatchers.Default)
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    fun selectStatsPeriod(id: String) {
        statsPeriod.value = id
    }

    fun openArtist(name: String) = open(Route.PlaylistRoute(ARTIST_PREFIX + normalize(name)))
    val syncStatus = music.syncServer.status

    /** Paths of liked songs (every copy). */
    val liked: StateFlow<Set<String>> = marks.likedPaths
    val hidden: StateFlow<Set<String>> = marks.hidden
    val showHidden: StateFlow<Boolean> = prefs.showHidden
    val users: StateFlow<List<UserPlaylist>> = userPlaylists.all

    private val base: StateFlow<Base> =
        combine(repo.library, marks.liked, marks.hidden, prefs.showHidden, prefs.sorts, ::Base)
            .stateIn(viewModelScope, SharingStarted.Eagerly, Base(Library.EMPTY, emptyList(), emptySet(), true, emptyMap()))

    /** Play counts only: the playlists don't change with every second listened. */
    private val plays = music.stats.data.map { d -> d.songs.mapValues { it.value.plays } }.distinctUntilChanged()

    val playlists: StateFlow<List<PlaylistView>> =
        combine(base, userPlaylists.all, plays) { b, users, plays -> buildPlaylists(b, users, plays) }
            .stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    val artists: StateFlow<List<PlaylistView>> = base.map(::buildArtists)
        .stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    val albums: StateFlow<List<PlaylistView>> = base.map(::buildAlbums)
        .stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    private fun view(b: Base, id: String, name: String, tracks: List<Track>, kind: ViewKind, subtitle: String? = null): PlaylistView {
        val sort = SortMode.of(b.sorts[id])
        return PlaylistView(id, name, sortTracks(tracks, sort), kind, b.hidden, b.show, sort, subtitle)
    }

    private fun buildPlaylists(b: Base, users: List<UserPlaylist>, plays: Map<String, Int>): List<PlaylistView> {
        val lib = b.lib
        fun first(key: String) = lib.byKey[key]?.firstOrNull()?.let { lib.tracks[it] }
        // Songs in a playlist made in the app are no longer "Unsorted".
        val inUser = users.flatMapTo(HashSet()) { it.keys }
        return buildList {
            add(view(b, LIKED_ID, "Liked Songs", b.liked.mapNotNull { lib.tracks[it] }, ViewKind.Liked))
            add(view(b, ALL_SONGS_ID, "All Songs", lib.allTracks, ViewKind.All))
            add(view(b, RECENT_ADDED_ID, "Latest songs",
                lib.allTracks.sortedByDescending { it.modified }.distinctBy { it.key }.take(50), ViewKind.Smart))
            add(view(b, MOST_PLAYED_ID, "Most played",
                plays.entries.filter { it.value > 0 }.sortedByDescending { it.value }.mapNotNull { first(it.key) }.take(50),
                ViewKind.Smart))
            users.forEach { u -> add(view(b, u.id, u.name, u.keys.mapNotNull(::first), ViewKind.User)) }
            lib.playlists.forEach { p ->
                var tracks = lib.tracksOf(p)
                if (p.id.endsWith("#unsorted")) {
                    tracks = tracks.filter { it.key !in inUser }
                    if (tracks.isEmpty()) return@forEach
                }
                add(view(b, p.id, p.name, tracks, ViewKind.Folder))
            }
        }
    }

    private fun buildArtists(b: Base): List<PlaylistView> {
        val groups = LinkedHashMap<String, Pair<String, MutableList<Track>>>()
        b.lib.allTracks.distinctBy { it.key }.forEach { t ->
            splitArtists(t.artist).ifEmpty { listOf("Unknown artist") }.forEach { a ->
                val id = ARTIST_PREFIX + normalize(a)
                groups.getOrPut(id) { a to ArrayList() }.second.add(t)
            }
        }
        return groups.map { (id, g) ->
            view(b, id, g.first, sortTracks(g.second, SortMode.Album), ViewKind.Artist, "Artist")
        }.sortedBy { normalize(it.name) }
    }

    private fun buildAlbums(b: Base): List<PlaylistView> {
        val groups = LinkedHashMap<String, Pair<String, MutableList<Track>>>()
        b.lib.allTracks.distinctBy { it.key }.filter { it.album.isNotBlank() }.forEach { t ->
            val id = ALBUM_PREFIX + normalize(t.album)
            groups.getOrPut(id) { t.album to ArrayList() }.second.add(t)
        }
        return groups.map { (id, g) ->
            val artist = g.second.groupingBy { splitArtists(it.artist).firstOrNull() ?: it.artist }.eachCount()
                .maxByOrNull { it.value }?.key.orEmpty()
            view(b, id, g.first, g.second, ViewKind.Album, listOf("Album", artist).filter { it.isNotBlank() }.joinToString(" • "))
        }.sortedBy { normalize(it.name) }
    }

    /** Any page by id: playlist, artist or album. */
    fun find(id: String): PlaylistView? = when {
        id.startsWith(ARTIST_PREFIX) -> artists.value.firstOrNull { it.id == id }
        id.startsWith(ALBUM_PREFIX) -> albums.value.firstOrNull { it.id == id }
        else -> playlists.value.firstOrNull { it.id == id }
    }

    val recent: StateFlow<List<String>> = prefs.recent

    val query = MutableStateFlow("")
    val searchResults: StateFlow<List<Track>> =
        combine(repo.library, query, marks.hidden, prefs.showHidden) { lib, q, hidden, show ->
            val terms = normalize(q).split(' ').filter { it.isNotEmpty() }
            if (terms.isEmpty()) emptyList()
            else lib.allTracks.filter { t ->
                val hay = normalize("${t.title} ${t.artist} ${t.album}")
                terms.all { it in hay } && (show || t.path !in hidden)
            }
        }.stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    /** Artists matching the search, shown as chips above the songs. */
    val searchArtists: StateFlow<List<PlaylistView>> = combine(artists, query) { all, q ->
        val n = normalize(q)
        if (n.length < 2) emptyList() else all.filter { n in normalize(it.name) }.take(8)
    }.stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    // Navigation (kept here so it survives configuration changes).
    val tab = mutableStateOf(Tab.Home)
    val stack = mutableStateListOf<Route>()
    val nowPlayingOpen = mutableStateOf(false)

    /** Song whose "..." menu is open, and the page it was opened from. */
    val menuTrack = mutableStateOf<Track?>(null)
    val menuFrom = mutableStateOf<String?>(null)
    /** Songs waiting for the "Add to playlist" picker. */
    val addToPlaylist = mutableStateOf<List<Track>?>(null)
    /** Android 10 and older: the app's own "Delete?" dialog is showing for this song. */
    val confirmDelete = mutableStateOf<Track?>(null)
    /** System delete confirmation waiting to be launched by the UI. */
    val deleteRequest = mutableStateOf<IntentSender?>(null)

    private val _messages = MutableSharedFlow<String>(extraBufferCapacity = 4)
    /** Short messages for a snackbar. */
    val messages: SharedFlow<String> = _messages.asSharedFlow()

    private fun say(text: String) {
        _messages.tryEmit(text)
    }

    private val deleter: TrackDeleter = music.deleter

    private var started = false
    private var lastScanAt = 0L

    fun start() {
        player.connect()
        if (started) return
        started = true
        viewModelScope.launch {
            repo.loadCache(root.value)
            lastScanAt = System.currentTimeMillis()
            repo.rescan(root.value)
            // The process may have died while the system delete dialog was open.
            finishPendingDelete()
            // New albums and covers that waited for a song to end, or a write cut by a crash.
            music.tagFixer.applyWaiting()
        }
    }

    fun rescan() {
        lastScanAt = System.currentTimeMillis()
        viewModelScope.launch { repo.rescan(root.value) }
    }

    /** Back in the foreground: pick up music synced meanwhile (throttled, runs in background). */
    fun onResume() {
        if (started && !scanning.value && System.currentTimeMillis() - lastScanAt > 30_000) rescan()
    }

    fun setRoot(path: String) {
        prefs.setRoot(path)
        rescan()
    }

    fun resetRoot() = setRoot(Prefs.DEFAULT_ROOT)

    fun toggleLike(path: String) = marks.toggleLike(path)

    fun setHidden(path: String, hide: Boolean) = marks.setHidden(path, hide)

    fun setShowHidden(show: Boolean) = prefs.setShowHidden(show)

    fun setNormalize(on: Boolean) = prefs.setNormalize(on)
    val albumLookup = prefs.albumLookup
    fun setAlbumLookup(on: Boolean) = prefs.setAlbumLookup(on)
    fun setFewerRepeats(on: Boolean) = prefs.setFewerRepeats(on)

    fun setSort(id: String, mode: SortMode) = prefs.setSort(id, mode.name)

    fun playNext(t: Track) = player.playNext(t)

    fun addToQueue(t: Track) = player.addToQueue(t)

    // ---- Sleep timer ---------------------------------------------------------------------------

    fun sleepIn(minutes: Int) {
        music.sleepTimer.inMinutes(minutes)
        say("Music stops in $minutes min")
    }

    fun sleepAtEndOfSong() {
        music.sleepTimer.endOfSong()
        say("Music stops after this song")
    }

    fun cancelSleep() = music.sleepTimer.cancel()

    // ---- Lyrics --------------------------------------------------------------------------------

    suspend fun lyrics(t: Track): Lyrics = music.lyrics.get(t)

    // ---- Playlists made in the app -------------------------------------------------------------

    fun createPlaylist(name: String, tracks: List<Track> = emptyList()): String {
        val id = userPlaylists.create(name, tracks.map { it.key })
        say(if (tracks.isEmpty()) "Playlist created" else "Added to ${userPlaylists.get(id)?.name}")
        return id
    }

    fun addTo(playlistId: String, tracks: List<Track>) {
        val name = userPlaylists.get(playlistId)?.name ?: return
        val added = userPlaylists.add(playlistId, tracks.map { it.key })
        say(
            when {
                added == 0 -> "Already in $name"
                tracks.size == 1 -> "Added to $name"
                else -> "$added songs added to $name"
            }
        )
    }

    fun removeFrom(playlistId: String, t: Track) {
        userPlaylists.remove(playlistId, t.key)
        say("Removed from ${userPlaylists.get(playlistId)?.name}")
    }

    fun renamePlaylist(id: String, name: String) = userPlaylists.rename(id, name)

    fun deletePlaylist(id: String) {
        val name = userPlaylists.get(id)?.name
        stack.removeAll { it is Route.PlaylistRoute && it.id == id }
        userPlaylists.delete(id)
        say("Deleted $name")
    }

    /** Drag and drop on a playlist page (by song key: the page may hide some songs). */
    fun moveInPlaylist(id: String, fromKey: String, toKey: String) {
        val keys = userPlaylists.get(id)?.keys ?: return
        userPlaylists.move(id, keys.indexOf(fromKey), keys.indexOf(toKey))
    }

    fun openArtistOf(t: Track) {
        val a = splitArtists(t.artist).firstOrNull() ?: return
        nowPlayingOpen.value = false
        open(Route.PlaylistRoute(ARTIST_PREFIX + normalize(a)))
    }

    fun openAlbumOf(t: Track) {
        if (t.album.isBlank()) return
        nowPlayingOpen.value = false
        open(Route.PlaylistRoute(ALBUM_PREFIX + normalize(t.album)))
    }

    // ---- Deleting ------------------------------------------------------------------------------

    /** "Delete from phone": the system confirms on Android 11+, the app asks on older versions. */
    fun requestDelete(t: Track) {
        if (deleter.systemConfirms) startDelete(t) else confirmDelete.value = t
    }

    /** The user agreed in the app's own dialog (Android 10 and older). */
    fun confirmAppDelete() {
        val t = confirmDelete.value ?: return
        confirmDelete.value = null
        startDelete(t)
    }

    private fun startDelete(t: Track) {
        viewModelScope.launch { handle(t.path, deleter.start(t.path)) }
    }

    /** Result of the system confirmation launched from [deleteRequest]. */
    fun onDeleteConfirmed(ok: Boolean) {
        val path = prefs.pendingDelete ?: return
        prefs.pendingDelete = null
        if (ok) viewModelScope.launch { handle(path, deleter.afterConfirm(path)) }
    }

    /** A deletion confirmed while the app process was gone: finish it if the file is gone. */
    private suspend fun finishPendingDelete() {
        val path = prefs.pendingDelete ?: return
        if (deleter.isGone(path)) {
            prefs.pendingDelete = null
            handle(path, TrackDeleter.Step.Done)
        }
    }

    private fun titleOf(path: String) =
        library.value.tracks[path]?.title ?: path.substringAfterLast('/').substringBeforeLast('.')

    private suspend fun handle(path: String, step: TrackDeleter.Step) {
        val title = titleOf(path)
        when (step) {
            is TrackDeleter.Step.Confirm -> {
                prefs.pendingDelete = path
                deleteRequest.value = step.intentSender
            }
            is TrackDeleter.Step.Failed -> _messages.emit("Couldn't delete $title: ${step.reason}")
            TrackDeleter.Step.Done -> {
                val key = library.value.tracks[path]?.key
                player.removeFromQueue(path)
                if (key != null) marks.forget(path, key)
                repo.removeTrack(path)
                deleter.record(library.value.root.ifEmpty { root.value }, path)
                _messages.emit("Deleted $title")
            }
        }
    }

    // ---- Backup --------------------------------------------------------------------------------

    fun exportBackup(uri: Uri) = viewModelScope.launch {
        try {
            val json = Backup.export(prefs, library.value, userPlaylists, music.stats)
            withContext(Dispatchers.IO) {
                music.contentResolver.openOutputStream(uri, "wt")!!.use { it.write(json.toString(1).toByteArray()) }
            }
            say("Backup saved")
        } catch (e: Exception) {
            say("Backup failed: ${e.message}")
        }
    }

    fun importBackup(uri: Uri) = viewModelScope.launch {
        try {
            val text = withContext(Dispatchers.IO) {
                music.contentResolver.openInputStream(uri)!!.use { it.readBytes().toString(Charsets.UTF_8) }
            }
            val r = Backup.restore(JSONObject(text), prefs, userPlaylists, music.stats)
            say("Restored ${r.liked} liked songs and ${r.playlists} playlists")
        } catch (e: Exception) {
            say("Restore failed: ${e.message}")
        }
    }

    // ---- Wi-Fi sync ----------------------------------------------------------------------------

    fun startSync() = music.syncServer.start()

    fun stopSync() = music.syncServer.stop()

    /** Albums and covers fixed on the PC that wait here, and Android's question about them. */
    val pendingTags = music.tagFixer.pending
    val tagQuestion = music.tagFixer.question

    fun allowTags() = viewModelScope.launch { music.tagFixer.ask() }

    /** The user answered Android's question. A no leaves the songs waiting. */
    fun onTagsAnswered(ok: Boolean) {
        if (!ok) return
        viewModelScope.launch {
            // Goes on even if the screen closes meanwhile.
            val n = music.scope.async { music.tagFixer.applyWaiting() }.await()
            if (n > 0) say("New album and cover: $n ${if (n == 1) "song" else "songs"}")
        }
    }

    /** The PC this phone is paired with, if any. */
    val pairing = music.prefs.pairing

    /** "Sync with PC now" (starts the phone's sync server if needed). */
    fun askPc() = music.syncServer.askPc()

    fun forgetPc() = music.prefs.setPairing(null)

    // ---- Download popup ------------------------------------------------------------------------

    private val downloader = music.downloader
    private val resolver = LinkResolver(downloader)
    val downloadOpen = mutableStateOf(false)
    val dlQuery = mutableStateOf("")
    val dlResults = mutableStateOf<List<SongResult>>(emptyList())
    val dlPreview = mutableStateOf<DlPreview>(DlPreview.None)
    val dlSearching = mutableStateOf(false)
    val dlSearchError = mutableStateOf<String?>(null)
    /** Key of the chosen target ([targetKey]); null = the default. */
    val dlTarget = mutableStateOf<String?>(null)
    private var searchJob: Job? = null

    fun openDownload(shared: String? = null) {
        downloadOpen.value = true
        if (shared != null) setDownloadQuery(LinkResolver.findUrl(shared) ?: shared.trim(), now = true)
    }

    fun closeDownload() {
        downloadOpen.value = false
        music.downloads.clearFinished()
    }

    /** Typing searches after a short pause; [now] searches at once (keyboard Search key, links). */
    fun setDownloadQuery(q: String, now: Boolean = false) {
        dlQuery.value = q
        searchJob?.cancel()
        val text = q.trim()
        val url = LinkResolver.findUrl(text)
        if (url == null && text.length < 2) {
            dlSearching.value = false
            return
        }
        searchJob = viewModelScope.launch {
            if (!now && url == null) delay(500)
            dlSearching.value = true
            dlSearchError.value = null
            try {
                if (url != null) {
                    dlResults.value = emptyList()
                    dlPreview.value = DlPreview.Reading(url)
                    dlPreview.value = when (val c = resolver.resolve(url)) {
                        is LinkContent.Single -> DlPreview.Song(c.item, fromLink = true)
                        is LinkContent.Collection -> DlPreview.Collection(c)
                    }
                    dlTarget.value = null
                } else {
                    val found = downloader.search(text)
                    dlResults.value = found
                    dlPreview.value = found.firstOrNull()?.let { DlPreview.Song(it.toItem(), false) } ?: DlPreview.None
                    if (found.isEmpty()) dlSearchError.value = "Nothing found for “$text”"
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                android.util.Log.w("Download", "Lookup failed", e)
                if (url != null) dlPreview.value = DlPreview.LinkFailed(e.message ?: "This link can't be read")
                else dlSearchError.value = "Search failed. Check the internet connection."
            } finally {
                dlSearching.value = false
            }
        }
    }

    fun selectDownload(song: SongResult) {
        dlPreview.value = DlPreview.Song(song.toItem(), false)
    }

    /** "Unsorted", every folder playlist, every app playlist; for a list, a new playlist named after it. */
    fun downloadTargets(newName: String?): List<DownloadTarget> {
        val lib = library.value
        val rootPath = lib.root.ifEmpty { root.value }
        return buildList {
            if (newName != null) add(DownloadTarget.NewAppPlaylist(newName))
            add(DownloadTarget.Folder("Unsorted", rootPath))
            userPlaylists.all.value.forEach { add(DownloadTarget.AppPlaylist(it.name, it.id)) }
            lib.playlists.filter { !it.id.endsWith("#unsorted") }.forEach { add(DownloadTarget.Folder(it.name, it.id)) }
        }
    }

    fun targetKey(t: DownloadTarget) = when (t) {
        is DownloadTarget.Folder -> "f:" + t.path
        is DownloadTarget.AppPlaylist -> t.id
        is DownloadTarget.NewAppPlaylist -> "new"
        is DownloadTarget.NewFolder -> "nf:" + t.name
    }

    fun chosenTarget(targets: List<DownloadTarget>): DownloadTarget =
        targets.firstOrNull { targetKey(it) == dlTarget.value } ?: targets.first()

    /**
     * Where a song already is: the names of the playlists (folders and app playlists) holding the
     * same song (versions in brackets and "feat." ignored). Empty when the library doesn't have it.
     */
    fun alreadyIn(title: String, artist: String): List<String> {
        val lib = library.value
        val matches = lib.tracks.values.filter { sameSong(title, artist, it) }
        if (matches.isEmpty()) return emptyList()
        val paths = matches.mapTo(HashSet()) { it.path }
        val keys = matches.mapTo(HashSet()) { it.key }
        val names = userPlaylists.all.value.filter { p -> p.keys.any { it in keys } }.map { it.name } +
                lib.playlists.filter { p -> p.trackPaths.any { it in paths } }.map { it.name }
        return names.distinct().ifEmpty { listOf("your library") }
    }

    fun startDownload() {
        val preview = dlPreview.value
        val collection = (preview as? DlPreview.Collection)?.content
        val target = chosenTarget(downloadTargets(collection?.name))
        when (preview) {
            is DlPreview.Song -> {
                val item = preview.item
                // An app playlist takes the library's copy; elsewhere the user said "Download anyway".
                val force = target !is DownloadTarget.AppPlaylist && alreadyIn(item.title, item.artist).isNotEmpty()
                music.downloads.enqueue(listOf(item), target, force)
                say("Downloading ${item.title}")
            }
            is DlPreview.Collection -> {
                music.downloads.enqueue(preview.content.items, target)
                say("Downloading ${preview.content.items.size} songs")
            }
            else -> return
        }
        // Ready for the next song; the downloads list shows the progress.
        searchJob?.cancel()
        dlQuery.value = ""
        dlResults.value = emptyList()
        dlPreview.value = DlPreview.None
        dlSearchError.value = null
    }

    fun cancelJob(id: Long) = music.downloads.cancel(id)
    fun retryJob(id: Long) = music.downloads.retry(id)
    fun cancelAllJobs() = music.downloads.cancelAll()
    fun clearFinishedJobs() = music.downloads.clearFinished()

    // ---- Playing -------------------------------------------------------------------------------

    fun playlist(id: String): PlaylistView? = find(id)

    /** Play button: the playlist's visible songs, from the top or (shuffle) a random one. */
    fun playAll(playlist: PlaylistView, random: Boolean) {
        prefs.markRecent(playlist.id)
        player.playTracks(playlist.playable, if (random) -1 else 0, playlist.id)
    }

    /** A tapped row of the playlist page. */
    fun play(playlist: PlaylistView, index: Int) {
        prefs.markRecent(playlist.id)
        val (queue, start) = queueFor(playlist.rows, index, hidden.value)
        player.playTracks(queue, start, playlist.id)
    }

    fun playSearch(tracks: List<Track>, index: Int) {
        val (queue, start) = queueFor(tracks, index, hidden.value)
        player.playTracks(queue, start, null)
    }

    fun open(route: Route) {
        stack.add(route)
    }

    fun selectTab(t: Tab) {
        tab.value = t
        stack.clear()
    }

    /** Returns true when the back press was consumed. */
    fun back(): Boolean = when {
        nowPlayingOpen.value -> { nowPlayingOpen.value = false; true }
        stack.isNotEmpty() -> { stack.removeAt(stack.lastIndex); true }
        tab.value != Tab.Home -> { tab.value = Tab.Home; true }
        else -> false
    }

    override fun onCleared() {
        music.syncServer.stop()
    }

    companion object {
        fun isUserPlaylist(id: String?) = id?.startsWith(USER_PREFIX) == true
    }
}
