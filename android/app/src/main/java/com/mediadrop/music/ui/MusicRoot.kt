package com.mediadrop.music.ui

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.mediadrop.music.MainActivity
import com.mediadrop.music.data.Prefs
import com.mediadrop.music.data.ScanProblem
import com.mediadrop.music.ui.components.DownloadDialog
import com.mediadrop.music.ui.components.NameDialog
import com.mediadrop.music.ui.components.PlaylistPicker
import com.mediadrop.music.ui.screens.LibraryFilter
import com.mediadrop.music.ui.screens.StatsScreen
import com.mediadrop.music.ui.screens.WifiSyncScreen
import androidx.compose.runtime.saveable.rememberSaveable
import com.mediadrop.music.ui.components.EmptyLibrary
import com.mediadrop.music.ui.components.MiniPlayer
import com.mediadrop.music.ui.components.TrackMenu
import com.mediadrop.music.ui.screens.HomeScreen
import com.mediadrop.music.ui.screens.LibraryScreen
import com.mediadrop.music.ui.screens.NowPlayingScreen
import com.mediadrop.music.ui.screens.PermissionScreen
import com.mediadrop.music.ui.screens.PlaylistScreen
import com.mediadrop.music.ui.screens.SearchScreen
import com.mediadrop.music.ui.screens.SettingsScreen
import com.mediadrop.music.ui.theme.Accent
import com.mediadrop.music.ui.theme.TextSecondary

@Composable
fun MusicRoot(hasAudioPermission: () -> Boolean, openAppSettings: () -> Unit) {
    val vm: MainViewModel = viewModel()
    var granted by remember { mutableStateOf(hasAudioPermission()) }
    var asked by remember { mutableStateOf(false) }

    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        asked = true
        granted = hasAudioPermission()
    }
    LaunchedEffect(Unit) {
        // Audio + notifications; already-granted permissions return immediately without UI.
        launcher.launch(MainActivity.requestedPermissions)
    }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        val now = hasAudioPermission()
        if (now && !granted) vm.rescan() else if (now) vm.onResume()
        granted = now
    }
    LaunchedEffect(granted) {
        if (granted) vm.start()
    }

    Surface(Modifier.fillMaxSize(), color = Color(0xFF0B0B0F), contentColor = Color.White) {
        if (!granted) {
            if (asked) PermissionScreen(
                onRequest = { launcher.launch(MainActivity.requestedPermissions) },
                onOpenSettings = openAppSettings,
            )
        } else {
            MainScaffold(vm)
        }
    }
}

@Composable
private fun MainScaffold(vm: MainViewModel) {
    val library by vm.library.collectAsStateWithLifecycle()
    val playlists by vm.playlists.collectAsStateWithLifecycle()
    val scanning by vm.scanning.collectAsStateWithLifecycle()
    val ready by vm.ready.collectAsStateWithLifecycle()
    val problem by vm.problem.collectAsStateWithLifecycle()
    val root by vm.root.collectAsStateWithLifecycle()
    val player by vm.playerState.collectAsStateWithLifecycle()
    val liked by vm.liked.collectAsStateWithLifecycle()
    val hidden by vm.hidden.collectAsStateWithLifecycle()
    val showHidden by vm.showHidden.collectAsStateWithLifecycle()
    val recent by vm.recent.collectAsStateWithLifecycle()
    val query by vm.query.collectAsStateWithLifecycle()
    val results by vm.searchResults.collectAsStateWithLifecycle()
    val searchArtists by vm.searchArtists.collectAsStateWithLifecycle()
    val artists by vm.artists.collectAsStateWithLifecycle()
    val albums by vm.albums.collectAsStateWithLifecycle()
    val sleep by vm.sleepTimer.collectAsStateWithLifecycle()
    val normalize by vm.normalize.collectAsStateWithLifecycle()
    val albumLookup by vm.albumLookup.collectAsStateWithLifecycle()
    val fewerRepeats by vm.fewerRepeats.collectAsStateWithLifecycle()
    val jobs by vm.jobs.collectAsStateWithLifecycle()
    val stats by vm.stats.collectAsStateWithLifecycle()
    val syncStatus by vm.syncStatus.collectAsStateWithLifecycle()
    val pairing by vm.pairing.collectAsStateWithLifecycle()
    var libraryFilter by rememberSaveable { mutableStateOf(LibraryFilter.Playlists) }
    var newPlaylist by remember { mutableStateOf(false) }
    fun findView(id: String) = (playlists.firstOrNull { it.id == id }
        ?: artists.firstOrNull { it.id == id } ?: albums.firstOrNull { it.id == id })
    val tab by vm.tab
    val nowPlayingOpen by vm.nowPlayingOpen
    val playingFrom = player.playingFrom

    val currentTrack = player.currentPath?.let { library.tracks[it] }
    BackHandler(enabled = nowPlayingOpen || vm.stack.isNotEmpty() || tab != Tab.Home) { vm.back() }

    val snackbar = remember { SnackbarHostState() }
    LaunchedEffect(Unit) { vm.messages.collect { snackbar.showSnackbar(it) } }
    var bottomInset by remember { mutableStateOf(0.dp) }
    val openMenu: (com.mediadrop.music.data.Track) -> Unit = {
        // The page it was opened from: "Remove from this playlist" needs it.
        vm.menuFrom.value = if (nowPlayingOpen) null else (vm.stack.lastOrNull() as? Route.PlaylistRoute)?.id
        vm.menuTrack.value = it
    }

    // The system's own "Allow MediaDrop Music to delete this audio file?" dialog.
    val deleteLauncher = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) {
        vm.onDeleteConfirmed(it.resultCode == Activity.RESULT_OK)
    }
    val deleteRequest by vm.deleteRequest
    LaunchedEffect(deleteRequest) {
        val sender = deleteRequest ?: return@LaunchedEffect
        vm.deleteRequest.value = null
        deleteLauncher.launch(IntentSenderRequest.Builder(sender).build())
    }

    // Android's one question for every song whose album and cover were fixed on the PC.
    val tagLauncher = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) {
        vm.onTagsAnswered(it.resultCode == Activity.RESULT_OK)
    }
    val tagQuestion by vm.tagQuestion.collectAsStateWithLifecycle()
    LaunchedEffect(tagQuestion) {
        val sender = tagQuestion ?: return@LaunchedEffect
        vm.tagQuestion.value = null
        tagLauncher.launch(IntentSenderRequest.Builder(sender).build())
    }
    val pendingTags by vm.pendingTags.collectAsStateWithLifecycle()

    // Backup file: saved and opened through the system file picker (Drive, Downloads…).
    val exportLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri ->
        uri?.let(vm::exportBackup)
    }
    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let(vm::importBackup)
    }

    Box(Modifier.fillMaxSize()) {
        Scaffold(
            containerColor = Color(0xFF0B0B0F),
            bottomBar = {
                Column {
                    // Short fade above the mini player; the navigation bar itself is opaque.
                    Box(
                        Modifier.fillMaxWidth().height(12.dp).background(
                            Brush.verticalGradient(listOf(Color.Transparent, Color(0xE60B0B0F)))
                        )
                    )
                    Column(Modifier.background(Color(0xE60B0B0F))) {
                    MiniPlayer(
                        state = player, track = currentTrack,
                        onOpen = { vm.nowPlayingOpen.value = true },
                        onToggle = vm.player::togglePlay,
                        liked = currentTrack?.path in liked,
                        onLike = { currentTrack?.let { vm.toggleLike(it.path) } },
                    )
                    }
                    NavigationBar(containerColor = Color.Black, tonalElevation = 0.dp) {
                        listOf(
                            Triple(Tab.Home, Icons.Rounded.Home, "Home"),
                            Triple(Tab.Search, Icons.Rounded.Search, "Search"),
                            Triple(Tab.Library, Icons.Rounded.LibraryMusic, "Your Library"),
                        ).forEach { (t, icon, label) ->
                            val selected = tab == t && vm.stack.isEmpty()
                            NavigationBarItem(
                                selected = tab == t,
                                onClick = { vm.selectTab(t) },
                                icon = { Icon(icon, label) },
                                label = { Text(label, fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal) },
                                colors = NavigationBarItemDefaults.colors(
                                    selectedIconColor = Color.White, selectedTextColor = Color.White,
                                    unselectedIconColor = TextSecondary, unselectedTextColor = TextSecondary,
                                    indicatorColor = Color.Transparent,
                                )
                            )
                        }
                    }
                }
            }
        ) { inner ->
            val pad = PaddingValues(bottom = inner.calculateBottomPadding())
            bottomInset = inner.calculateBottomPadding()
            val route = vm.stack.lastOrNull()
            // Before the cache or the first scan answers, the library is only "not loaded yet".
            val loading = library.tracks.isEmpty() && (!ready || scanning)
            val emptyLibrary = library.tracks.isEmpty() && ready && !scanning
            Box(Modifier.fillMaxSize()) {
                when {
                    route is Route.Settings -> SettingsScreen(
                        root = root, defaultRoot = Prefs.DEFAULT_ROOT,
                        playlistCount = library.playlists.size, trackCount = library.tracks.size - hidden.count { it in library.tracks },
                        likedCount = liked.size, hiddenCount = hidden.count { it in library.tracks },
                        showHidden = showHidden, onShowHidden = vm::setShowHidden,
                        normalize = normalize, onNormalize = vm::setNormalize,
                        albumLookup = albumLookup, onAlbumLookup = vm::setAlbumLookup,
                        fewerRepeats = fewerRepeats, onFewerRepeats = vm::setFewerRepeats,
                        onExport = {
                            val day = java.text.SimpleDateFormat("yyyy-MM-dd", java.util.Locale.ROOT).format(java.util.Date())
                            exportLauncher.launch("mediadrop-music-backup-$day.json")
                        },
                        onImport = { importLauncher.launch(arrayOf("application/json", "application/octet-stream", "text/plain")) },
                        onStats = { vm.open(Route.Stats) },
                        onWifiSync = { vm.open(Route.WifiSync) },
                        pendingTags = pendingTags.songs,
                        pairedWith = pairing?.pcName,
                        onSyncNow = { vm.askPc(); vm.open(Route.WifiSync) },
                        onForgetPc = vm::forgetPc,
                        scanning = scanning,
                        onSave = vm::setRoot, onReset = vm::resetRoot, onRescan = vm::rescan,
                        onBack = { vm.back() }, contentPadding = pad,
                    )
                    route is Route.Stats -> StatsScreen(
                        stats = stats,
                        state = vm.wrapped.collectAsStateWithLifecycle().value,
                        onPeriod = vm::selectStatsPeriod,
                        onPlay = { t -> vm.playSearch(listOf(t), 0) },
                        onArtist = { name -> if (artists.any { it.id == com.mediadrop.music.data.ARTIST_PREFIX + com.mediadrop.music.data.normalize(name) }) vm.openArtist(name) },
                        onBack = { vm.back() }, contentPadding = pad,
                    )
                    route is Route.WifiSync -> WifiSyncScreen(
                        status = syncStatus, pairedWith = pairing?.pcName,
                        pendingTags = pendingTags, onAllowTags = { vm.allowTags() },
                        onStart = vm::startSync, onStop = vm::stopSync, onAskPc = vm::askPc, onForget = vm::forgetPc,
                        onBack = { vm.back() }, contentPadding = pad,
                    )
                    route is Route.PlaylistRoute -> {
                        val p = findView(route.id)
                        val user = MainViewModel.isUserPlaylist(route.id)
                        if (p == null) LaunchedEffect(route) { vm.back() }
                        else PlaylistScreen(
                            playlist = p, player = player,
                            isPlayingThis = playingFrom == p.id && player.currentPath != null,
                            liked = liked, shuffle = player.shuffle,
                            onShuffle = vm.player::toggleShuffle,
                            onPlayAll = { random -> vm.playAll(p, random) },
                            onPlay = { i -> vm.play(p, i) },
                            onMore = openMenu,
                            onTogglePlay = vm.player::togglePlay,
                            onBack = { vm.back() }, contentPadding = pad,
                            onSort = { vm.setSort(p.id, it) },
                            onRename = if (user) { name -> vm.renamePlaylist(p.id, name) } else null,
                            onDelete = if (user) { { vm.deletePlaylist(p.id) } } else null,
                            onReorder = if (user) { a, b -> vm.moveInPlaylist(p.id, a, b) } else null,
                        )
                    }
                    tab == Tab.Search -> SearchScreen(
                        query = query, onQuery = { vm.query.value = it }, results = results,
                        player = player, liked = liked, hidden = hidden, onPlay = vm::playSearch,
                        onMore = openMenu, contentPadding = pad,
                        artists = searchArtists, onArtist = { vm.open(Route.PlaylistRoute(it.id)) },
                    )
                    loading -> Box(Modifier.fillMaxSize().padding(pad), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator(color = Accent, strokeWidth = 3.dp, modifier = Modifier.size(36.dp))
                    }
                    emptyLibrary -> Box(Modifier.padding(pad)) {
                        EmptyLibrary(
                            root = root, problem = problem,
                            onRescan = vm::rescan, onSettings = { vm.open(Route.Settings) },
                            onDownload = { vm.openDownload() },
                        )
                    }
                    tab == Tab.Home -> HomeScreen(
                        playlists = playlists, recent = recent, scanning = scanning, playingFrom = playingFrom,
                        onRefresh = vm::rescan, onOpen = { vm.open(Route.PlaylistRoute(it.id)) },
                        onSettings = { vm.open(Route.Settings) }, onDownload = { vm.openDownload() },
                        contentPadding = pad,
                    )
                    else -> LibraryScreen(
                        playlists = playlists.filter { it.kind != ViewKind.Smart || it.tracks.isNotEmpty() },
                        artists = artists, albums = albums,
                        filter = libraryFilter, onFilter = { libraryFilter = it },
                        scanning = scanning, playingFrom = playingFrom,
                        onRefresh = vm::rescan, onOpen = { vm.open(Route.PlaylistRoute(it.id)) },
                        onSettings = { vm.open(Route.Settings) }, onDownload = { vm.openDownload() },
                        onNewPlaylist = { newPlaylist = true },
                        contentPadding = pad,
                    )
                }
            }
        }

        AnimatedVisibility(
            visible = nowPlayingOpen && currentTrack != null,
            enter = slideInVertically { it },
            exit = slideOutVertically { it },
        ) {
            val t = currentTrack ?: return@AnimatedVisibility
            NowPlayingScreen(
                state = player, track = t,
                contextName = playingFrom?.let { id -> playlists.firstOrNull { it.id == id }?.name },
                liked = t.path in liked, tracks = library.tracks,
                onClose = { vm.nowPlayingOpen.value = false },
                onLike = { vm.toggleLike(t.path) },
                onToggle = vm.player::togglePlay,
                onNext = vm.player::next,
                onPrevious = vm.player::previous,
                onSeek = vm.player::seekTo,
                onShuffle = vm.player::toggleShuffle,
                onRepeat = vm.player::cycleRepeat,
                onQueueItem = vm.player::playQueueItem,
                onMore = { openMenu(t) },
                onArtist = { vm.openArtistOf(t) },
                sleep = sleep,
                onSleepIn = vm::sleepIn,
                onSleepEndOfSong = vm::sleepAtEndOfSong,
                onSleepCancel = vm::cancelSleep,
                loadLyrics = vm::lyrics,
                onQueueMove = vm.player::moveUpcoming,
                onQueueRemove = vm.player::removeUpcoming,
                onQueueClear = vm.player::clearUpcoming,
            )
        }

        SnackbarHost(
            snackbar,
            Modifier.align(Alignment.BottomCenter)
                .then(if (nowPlayingOpen) Modifier.navigationBarsPadding() else Modifier)
                .padding(bottom = if (nowPlayingOpen) Dp(8f) else bottomInset)
        )
    }

    if (vm.downloadOpen.value) {
        val preview = vm.dlPreview.value
        val users by vm.users.collectAsStateWithLifecycle()
        val newName = (preview as? DlPreview.Collection)?.content?.name
        val targets = remember(library, users, newName) { vm.downloadTargets(newName) }
        DownloadDialog(
            query = vm.dlQuery.value,
            onQuery = vm::setDownloadQuery,
            searching = vm.dlSearching.value,
            searchError = vm.dlSearchError.value,
            results = vm.dlResults.value,
            preview = preview,
            existing = { title, artist -> vm.alreadyIn(title, artist) },
            onSelect = vm::selectDownload,
            targets = targets,
            target = vm.chosenTarget(targets),
            onTarget = { vm.dlTarget.value = vm.targetKey(it) },
            jobs = jobs,
            onDownload = vm::startDownload,
            onCancelJob = vm::cancelJob,
            onRetryJob = vm::retryJob,
            onCancelAll = vm::cancelAllJobs,
            onClearFinished = vm::clearFinishedJobs,
            onDismiss = vm::closeDownload,
        )
    }

    val menuTrack by vm.menuTrack
    menuTrack?.let { t ->
        val from = vm.menuFrom.value
        TrackMenu(
            track = t,
            liked = t.path in liked,
            hidden = t.path in hidden,
            onDismiss = { vm.menuTrack.value = null },
            onLike = { vm.toggleLike(t.path) },
            onPlayNext = { vm.playNext(t) },
            onAddToQueue = { vm.addToQueue(t) },
            onHide = { hide -> vm.setHidden(t.path, hide) },
            onDelete = { vm.requestDelete(t) },
            onAddToPlaylist = { vm.addToPlaylist.value = listOf(t) },
            onRemoveFromPlaylist = if (MainViewModel.isUserPlaylist(from)) { { vm.removeFrom(from!!, t) } } else null,
            onGoToArtist = if (t.artist.isNotBlank() && from?.startsWith(com.mediadrop.music.data.ARTIST_PREFIX) != true) { { vm.openArtistOf(t) } } else null,
            onGoToAlbum = if (t.album.isNotBlank() && from?.startsWith(com.mediadrop.music.data.ALBUM_PREFIX) != true) { { vm.openAlbumOf(t) } } else null,
        )
    }

    vm.addToPlaylist.value?.let { tracks ->
        PlaylistPicker(
            count = tracks.size,
            playlists = playlists.filter { it.kind == ViewKind.User },
            onDismiss = { vm.addToPlaylist.value = null },
            onPick = { id -> vm.addTo(id, tracks) },
            onNew = { name -> vm.createPlaylist(name, tracks) },
        )
    }

    if (newPlaylist) NameDialog(
        title = "New playlist", initial = "", confirm = "Create",
        onDismiss = { newPlaylist = false },
        onConfirm = { name ->
            newPlaylist = false
            val id = vm.createPlaylist(name)
            vm.open(Route.PlaylistRoute(id))
        },
    )

    vm.confirmDelete.value?.let { t ->
        AlertDialog(
            onDismissRequest = { vm.confirmDelete.value = null },
            title = { Text("Delete from phone?") },
            text = { Text("\u201c${t.title}\u201d will be deleted from this phone. This can't be undone.") },
            confirmButton = {
                TextButton(onClick = vm::confirmAppDelete) { Text("Delete", color = Color(0xFFF15E6C)) }
            },
            dismissButton = {
                TextButton(onClick = { vm.confirmDelete.value = null }) { Text("Cancel", color = Color.White) }
            },
        )
    }
}
