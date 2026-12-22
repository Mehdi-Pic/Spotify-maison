package com.mediadrop.music.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.foundation.clickable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.BarChart
import androidx.compose.material.icons.rounded.Sync
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mediadrop.music.data.Track
import com.mediadrop.music.playback.PlayerState
import com.mediadrop.music.ui.PlaylistView
import com.mediadrop.music.ui.components.songCount
import com.mediadrop.music.ui.components.TrackRow
import com.mediadrop.music.ui.components.formatTotal
import com.mediadrop.music.ui.theme.Accent
import com.mediadrop.music.ui.theme.Surface2
import com.mediadrop.music.ui.theme.TextSecondary

@Composable
fun SearchScreen(
    query: String,
    onQuery: (String) -> Unit,
    results: List<Track>,
    player: PlayerState,
    liked: Set<String>,
    hidden: Set<String>,
    onPlay: (List<Track>, Int) -> Unit,
    onMore: (Track) -> Unit,
    contentPadding: PaddingValues,
    artists: List<PlaylistView> = emptyList(),
    onArtist: (PlaylistView) -> Unit = {},
) {
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    // Keep the last results above the keyboard while typing.
    val imeBottom = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
    val listPadding = PaddingValues(
        bottom = maxOf(contentPadding.calculateBottomPadding(), imeBottom)
    )
    Column(Modifier.fillMaxSize()) {
        Text(
            "Search", style = MaterialTheme.typography.headlineMedium,
            modifier = Modifier.statusBarsPadding().padding(start = 16.dp, top = 16.dp, bottom = 12.dp)
        )
        TextField(
            value = query,
            onValueChange = onQuery,
            placeholder = { Text("Songs, artists or albums", color = Color(0xFF555555)) },
            leadingIcon = { Icon(Icons.Rounded.Search, null, tint = Color.Black) },
            trailingIcon = {
                if (query.isNotEmpty()) IconButton(onClick = { onQuery("") }) {
                    Icon(Icons.Rounded.Close, "Clear", tint = Color.Black)
                }
            },
            singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = {
                focusManager.clearFocus()
                keyboard?.hide()
            }),
            shape = RoundedCornerShape(8.dp),
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Color.White, unfocusedContainerColor = Color.White,
                focusedTextColor = Color.Black, unfocusedTextColor = Color.Black,
                focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
                cursorColor = Color.Black,
            ),
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp)
        )
        Spacer(Modifier.height(8.dp))
        if (artists.isNotEmpty()) LazyRow(
            contentPadding = PaddingValues(horizontal = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.padding(bottom = 4.dp),
        ) {
            items(artists, key = { it.id }) { a ->
                Row(
                    Modifier.clip(RoundedCornerShape(20.dp)).background(Surface2).clickable {
                        focusManager.clearFocus(); keyboard?.hide(); onArtist(a)
                    }.padding(end = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    PlaylistCover(a, Modifier.size(36.dp).clip(RoundedCornerShape(18.dp)), corner = 18.dp)
                    Spacer(Modifier.width(8.dp))
                    Text(a.name, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
                }
            }
        }
        when {
            query.isBlank() -> Hint("Find songs across your whole library.")
            results.isEmpty() -> if (artists.isEmpty()) Hint("No results for “$query”")
            else -> LazyColumn(Modifier.fillMaxSize(), contentPadding = listPadding) {
                itemsIndexed(results, key = { _, t -> t.path }) { i, t ->
                    TrackRow(
                        t, t.path == player.currentPath, player.isPlaying, t.path in liked,
                        onClick = { onPlay(results, i) },
                        hidden = t.path in hidden,
                        onMore = {
                            // Otherwise the keyboard comes back when the sheet closes.
                            focusManager.clearFocus()
                            keyboard?.hide()
                            onMore(t)
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun Hint(text: String) {
    Text(
        text, color = TextSecondary, textAlign = TextAlign.Center,
        modifier = Modifier.fillMaxWidth().padding(top = 48.dp, start = 24.dp, end = 24.dp)
    )
}

enum class LibraryFilter(val label: String) { Playlists("Playlists"), Artists("Artists"), Albums("Albums") }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LibraryScreen(
    playlists: List<PlaylistView>,
    artists: List<PlaylistView>,
    albums: List<PlaylistView>,
    filter: LibraryFilter,
    onFilter: (LibraryFilter) -> Unit,
    scanning: Boolean,
    playingFrom: String?,
    onRefresh: () -> Unit,
    onOpen: (PlaylistView) -> Unit,
    onSettings: () -> Unit,
    onDownload: () -> Unit,
    onNewPlaylist: () -> Unit,
    contentPadding: PaddingValues,
) {
    val shown = when (filter) {
        LibraryFilter.Playlists -> playlists
        LibraryFilter.Artists -> artists
        LibraryFilter.Albums -> albums
    }
    PullToRefreshBox(isRefreshing = scanning, onRefresh = onRefresh, modifier = Modifier.fillMaxSize()) {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = contentPadding) {
            item {
                Row(
                    Modifier.statusBarsPadding().padding(start = 16.dp, end = 4.dp, top = 12.dp, bottom = 8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Box(
                        Modifier.size(36.dp).clip(RoundedCornerShape(18.dp)).background(Accent),
                        contentAlignment = Alignment.Center
                    ) { Icon(Icons.Rounded.LibraryMusic, null, tint = Color.Black, modifier = Modifier.size(20.dp)) }
                    Spacer(Modifier.width(12.dp))
                    Text("Your Library", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.weight(1f))
                    IconButton(onClick = onNewPlaylist) { Icon(Icons.Rounded.Add, "New playlist") }
                    IconButton(onClick = onDownload) { Icon(Icons.Rounded.Download, "Download music") }
                    IconButton(onClick = onSettings) { Icon(Icons.Rounded.Settings, "Settings") }
                }
            }
            item {
                Row(
                    Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    LibraryFilter.entries.forEach { f ->
                        val on = f == filter
                        Text(
                            f.label,
                            color = if (on) Color.Black else Color.White,
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.clip(RoundedCornerShape(16.dp))
                                .background(if (on) Accent else Surface2)
                                .clickable { onFilter(f) }
                                .padding(horizontal = 14.dp, vertical = 7.dp),
                        )
                    }
                }
            }
            items(shown, key = { it.id }) { p ->
                Row(
                    Modifier.fillMaxWidth().clickable { onOpen(p) }.padding(horizontal = 16.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    val round = filter == LibraryFilter.Artists
                    PlaylistCover(
                        p, Modifier.size(64.dp).then(if (round) Modifier.clip(RoundedCornerShape(32.dp)) else Modifier),
                        corner = if (round) 32.dp else 4.dp,
                    )
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            p.name, style = MaterialTheme.typography.titleMedium,
                            color = if (p.id == playingFrom) Accent else Color.White,
                            maxLines = 1, overflow = TextOverflow.Ellipsis
                        )
                        Text(
                            when (filter) {
                                LibraryFilter.Playlists -> "Playlist • ${songCount(p.playable.size)}" +
                                        if (p.totalMs > 0) " • ${formatTotal(p.totalMs)}" else ""
                                LibraryFilter.Artists -> songCount(p.playable.size)
                                LibraryFilter.Albums -> (p.subtitle?.removePrefix("Album • ") ?: "") .let {
                                    if (it.isBlank()) songCount(p.playable.size) else "$it • ${songCount(p.playable.size)}"
                                }
                            },
                            style = MaterialTheme.typography.bodySmall, color = TextSecondary,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}

@Composable
fun SettingsScreen(
    root: String,
    defaultRoot: String,
    playlistCount: Int,
    trackCount: Int,
    likedCount: Int,
    hiddenCount: Int,
    showHidden: Boolean,
    onShowHidden: (Boolean) -> Unit,
    normalize: Boolean,
    onNormalize: (Boolean) -> Unit,
    albumLookup: Boolean,
    onAlbumLookup: (Boolean) -> Unit,
    fewerRepeats: Boolean,
    onFewerRepeats: (Boolean) -> Unit,
    onExport: () -> Unit,
    onImport: () -> Unit,
    onStats: () -> Unit,
    onWifiSync: () -> Unit,
    pendingTags: Int,
    pairedWith: String?,
    onSyncNow: () -> Unit,
    onForgetPc: () -> Unit,
    scanning: Boolean,
    onSave: (String) -> Unit,
    onReset: () -> Unit,
    onRescan: () -> Unit,
    onBack: () -> Unit,
    contentPadding: PaddingValues,
) {
    var text by remember(root) { mutableStateOf(root) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = contentPadding) {
        item {
            Row(Modifier.statusBarsPadding().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Back") }
                Text("Settings", style = MaterialTheme.typography.headlineSmall)
            }
        }
        item {
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Music folder", style = MaterialTheme.typography.titleMedium)
                Text(
                    "Each subfolder is a playlist. A .m3u8 file inside a folder sets the order; " +
                            "other songs follow by date added.",
                    style = MaterialTheme.typography.bodySmall, color = TextSecondary
                )
                OutlinedTextField(
                    value = text, onValueChange = { text = it }, singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                    colors = OutlinedTextFieldDefaults.colors(focusedBorderColor = Accent, cursorColor = Accent),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = { onSave(text) }, enabled = text.trim() != root,
                        colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Color.Black)
                    ) { Text("Save", fontWeight = FontWeight.Bold) }
                    val canReset = root != defaultRoot
                    OutlinedButton(
                        onClick = onReset, enabled = canReset,
                        colors = ButtonDefaults.outlinedButtonColors(
                            contentColor = Color.White, disabledContentColor = Color.White.copy(alpha = 0.38f)
                        ),
                        border = BorderStroke(1.dp, Color.White.copy(alpha = if (canReset) 0.6f else 0.15f)),
                    ) {
                        Text("Reset to default")
                    }
                }
            }
        }
        item {
            Column(
                Modifier.padding(16.dp).fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(Surface2)
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text("Library", style = MaterialTheme.typography.titleMedium)
                Text(
                    "$playlistCount playlists • $trackCount songs • $likedCount liked" +
                            if (hiddenCount > 0) " • $hiddenCount hidden" else "",
                    color = TextSecondary
                )
                if (scanning) LinearProgressIndicator(Modifier.fillMaxWidth().padding(vertical = 6.dp), color = Accent)
                Spacer(Modifier.height(4.dp))
                Button(
                    onClick = onRescan, enabled = !scanning,
                    colors = ButtonDefaults.buttonColors(containerColor = Color.White, contentColor = Color.Black)
                ) { Text(if (scanning) "Scanning…" else "Rescan", fontWeight = FontWeight.Bold) }
            }
        }
        item {
            Row(
                Modifier.fillMaxWidth()
                    .toggleable(value = showHidden, role = Role.Switch, onValueChange = onShowHidden)
                    .padding(16.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(Modifier.weight(1f)) {
                    Text("Show hidden songs", style = MaterialTheme.typography.titleMedium)
                    Text(
                        "Hidden songs are never picked by play or shuffle. When shown, they are " +
                                "dimmed and their \u201c\u2026\u201d menu can show them again.",
                        style = MaterialTheme.typography.bodySmall, color = TextSecondary
                    )
                }
                Spacer(Modifier.width(12.dp))
                Switch(
                    checked = showHidden, onCheckedChange = null,
                    colors = SwitchDefaults.colors(checkedTrackColor = Accent, checkedThumbColor = Color.Black)
                )
            }
        }
        item {
            SwitchRow(
                "Same volume for every song",
                "Loud songs are turned down to match the others (measured once per song, on the phone).",
                normalize, onNormalize,
            )
        }
        item {
            SwitchRow(
                "Fewer repeats in shuffle",
                "Shuffle keeps songs by the same artist apart and plays the songs you heard recently later. Off: purely random.",
                fewerRepeats, onFewerRepeats,
            )
        }
        item {
            SwitchRow(
                "Find the album and cover of downloaded songs",
                "Looked up on MusicBrainz while a song downloads, and written only when the match is sure. Title and artist never change.",
                albumLookup, onAlbumLookup,
            )
        }
        item { SettingsLink(Icons.Rounded.BarChart, "Listening stats", "Your recap by year or period: top songs and artists, time listened", onStats) }
        item { SettingsLink(Icons.Rounded.Wifi, "Sync with PC over Wi-Fi", if (pendingTags > 0) "New album and cover waiting: $pendingTags ${if (pendingTags == 1) "song" else "songs"}" else "Send and receive songs without a cable", onWifiSync) }
        if (pairedWith != null) {
            item { SettingsLink(Icons.Rounded.Sync, "Sync with PC now", "Paired with $pairedWith: MediaDrop Music must be open on the PC", onSyncNow) }
            item {
                Row(Modifier.fillMaxWidth().padding(start = 58.dp, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Paired with $pairedWith", style = MaterialTheme.typography.bodySmall, color = TextSecondary, modifier = Modifier.weight(1f))
                    OutlinedButton(onClick = onForgetPc) { Text("Forget", color = TextSecondary) }
                }
            }
        }
        item {
            Column(
                Modifier.padding(16.dp).fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(Surface2).padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text("Backup", style = MaterialTheme.typography.titleMedium)
                Text(
                    "Liked and hidden songs, your playlists and listening stats, in one file. " +
                            "Restoring adds them to what is here; songs are matched by artist, title and length.",
                    style = MaterialTheme.typography.bodySmall, color = TextSecondary
                )
                Spacer(Modifier.height(4.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = onExport,
                        colors = ButtonDefaults.buttonColors(containerColor = Color.White, contentColor = Color.Black)
                    ) { Text("Save backup", fontWeight = FontWeight.Bold) }
                    OutlinedButton(onClick = onImport, border = BorderStroke(1.dp, Color.White.copy(alpha = 0.6f))) {
                        Text("Restore", color = Color.White)
                    }
                }
            }
        }
    }
}

@Composable
private fun SwitchRow(title: String, text: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().toggleable(value = checked, role = Role.Switch, onValueChange = onChange).padding(16.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(text, style = MaterialTheme.typography.bodySmall, color = TextSecondary)
        }
        Spacer(Modifier.width(12.dp))
        Switch(
            checked = checked, onCheckedChange = null,
            colors = SwitchDefaults.colors(checkedTrackColor = Accent, checkedThumbColor = Color.Black)
        )
    }
}

@Composable
private fun SettingsLink(icon: androidx.compose.ui.graphics.vector.ImageVector, title: String, text: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(16.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Icon(icon, null, tint = Accent, modifier = Modifier.size(26.dp))
        Spacer(Modifier.width(16.dp))
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(text, style = MaterialTheme.typography.bodySmall, color = TextSecondary)
        }
        Icon(Icons.AutoMirrored.Rounded.KeyboardArrowRight, null, tint = TextSecondary)
    }
}

@Composable
fun PermissionScreen(onRequest: () -> Unit, onOpenSettings: () -> Unit) {
    Column(
        Modifier.fillMaxSize().padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center
    ) {
        Box(
            Modifier.size(96.dp).clip(RoundedCornerShape(48.dp)).background(Accent),
            contentAlignment = Alignment.Center
        ) { Icon(Icons.Rounded.LibraryMusic, null, tint = Color.Black, modifier = Modifier.size(48.dp)) }
        Spacer(Modifier.height(24.dp))
        Text("Allow access to your music", style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center)
        Spacer(Modifier.height(12.dp))
        Text(
            "MediaDrop Music plays the audio files stored on this phone. " +
                    "It needs permission to read them. Nothing leaves your device.",
            color = TextSecondary, textAlign = TextAlign.Center
        )
        Spacer(Modifier.height(24.dp))
        Button(
            onClick = onRequest,
            colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Color.Black)
        ) { Text("Grant access", fontWeight = FontWeight.Bold) }
        Spacer(Modifier.height(8.dp))
        OutlinedButton(onClick = onOpenSettings) { Text("Open app settings", color = Color.White) }
    }
}
